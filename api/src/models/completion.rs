use super::{
    ModelCheck, ModelResolver,
    library::{Library, split},
    provenance, transfers,
};
use crate::{
    AppState,
    assets::multipart,
    data::*,
    error::{Error, Result},
    instances::{
        connection, http_url,
        storage::{remote_link, symlink},
    },
    workflows::link_command,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::HeaderMap,
    routing::post,
};
use reqwest::Method;
use serde_json::json;
use std::{fs, path::Path as FsPath};
fn destination(lib: &Library, f: &Value) -> Result<Option<Value>> {
    if f["voice_version"].is_string() {
        if lib.roots.is_some() && f["storage"].is_object() {
            return Ok(Some(f["storage"].clone()));
        }
        return Err(Error::conflict(
            "Enable the model management plugin and check that the model folder is writable.",
        ));
    }
    let path = format!("{}/{}", json_str(&f["directory"]), json_str(&f["path"]));
    lib.destination(path.rsplit_once('/').unwrap().0, None)
}
fn archive(lib: &Library, f: &Value) -> Result<Value> {
    if !f["voice_version"].is_string() {
        return Err(Error::invalid("Choose the voice model to install."));
    }
    if f["exists"] == true {
        return Err(Error::conflict("This model is ready."));
    }
    let mut dest = destination(lib, f)?.ok_or_else(plugin_required)?;
    dest["kind"] = "install".into();
    dest["core"] = f["required_files"].clone();
    Ok(dest)
}
fn preferences(f: &Value, dest: &mut Value) {
    let dirs = array(&f["download_urls"])
        .iter()
        .filter_map(|o| o["subdirectory"].as_str())
        .collect::<Vec<_>>();
    if !dirs.is_empty() {
        dest["preferred_subdirectories"] = json!(dirs);
    }
}
fn plugin_required() -> Error {
    Error::conflict("Enable the model management plugin to continue.")
}
async fn completion(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<ModelCheck>,
) -> Result<Json<Value>> {
    let e = connection(&state, Some(&id), true).await?;
    let mut resolver = ModelResolver::new(&state, &e);
    let lib = Library::open(&resolver.inventory, None).await?;
    let mut f = resolver.selected(&b).await?;
    let is_voice = f["voice_version"].is_string();
    let mut root = None;
    if !is_voice && f["public_path"].is_string() {
        root = if let Some(p) = &lib.disk {
            Some(p.to_string_lossy().into_owned())
        } else if lib.roots.is_some() {
            e.read("studio-manager/roots").await.and_then(|v| {
                array(&v["roots"])
                    .iter()
                    .find(|r| r["id"] == "models")
                    .and_then(|r| r["path"].as_str())
                    .filter(|p| p.starts_with('/'))
                    .map(String::from)
            })
        } else if e.profile.ssh.is_some() && e.profile.directory.starts_with('/') {
            Some(format!(
                "{}/models",
                e.profile.directory.trim_end_matches('/')
            ))
        } else {
            None
        };
        if let Some(r) = &root {
            f["public_link_command"] = link_command(
                json_str(&f["public_path"]),
                json_str(&f["directory"]),
                json_str(&f["path"]),
                r,
            )
            .into();
        }
    }
    let exists = f["exists"].as_bool();
    let location = destination(&lib, &f);
    let writable = location.is_ok();
    let location = location.ok().flatten();
    let can_download = location.is_some() && lib.roots.is_some();
    let mut task = None;
    let mut error = None;
    if let Some(mut target) = location.filter(|_| can_download && exists != Some(true)) {
        if !is_voice {
            target["name"] = base(json_str(&f["path"])).into();
        }
        match transfers::current(&e, &target).await {
            Ok(current) => task = current,
            Err(_) => error = Some("Could not load job progress from the instance."),
        }
    }
    Ok(Json(json!({
        "file": f,
        "exists": exists,
        "revision": lib.revision,
        "can_upload": writable,
        "can_download": can_download,
        "download_error": error,
        "link_root": root,
        "task": task,
    })))
}
fn mirror_base(value: &str) -> Result<String> {
    let value = value.trim();
    let url = http_url(value)?;
    let authority = value
        .split_once("://")
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case(url.scheme()));
    if authority.is_none_or(|(_, rest)| rest.starts_with('/')) {
        return Err(Error::invalid(
            "Enter a full HTTP or HTTPS address without credentials.",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(Error::invalid(
            "Enter a mirror address without a query or fragment.",
        ));
    }
    if value.len() > 16384 {
        return Err(Error::invalid("Enter a shorter mirror address."));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn mirror_file(base: &str, original: &str) -> Result<String> {
    let original = http_url(original)?;
    if !matches!(original.host_str(), Some("huggingface.co" | "hf.co")) || original.port().is_some()
    {
        return Err(Error::invalid(
            "Choose a Hugging Face source for this mirror.",
        ));
    }
    // Joining an absolute path would discard the mirror's own path prefix.
    let suffix = &original[url::Position::BeforePath..url::Position::AfterQuery];
    let address = format!("{base}{suffix}");
    if address.len() > 16384 {
        return Err(Error::invalid("Enter a shorter mirror address."));
    }
    Ok(address)
}

fn catalog_links(source: &Value, mirror: Option<&str>) -> Result<Value> {
    let mut links = if source["files"].is_object() {
        json!({"files": source["files"]})
    } else {
        json!({"url": source["url"]})
    };
    if let Some(hash) = source.get("sha256") {
        links["sha256"] = hash.clone();
    }
    if let Some(base) = mirror {
        links["anonymous"] = true.into();
        if let Some(files) = links.get_mut("files").and_then(Value::as_object_mut) {
            for link in files.values_mut() {
                *link = mirror_file(base, json_str(link))?.into();
            }
        } else {
            links["url"] = mirror_file(base, json_str(&links["url"]))?.into();
        }
    }
    Ok(links)
}

fn automatic_sources(sources: &[Value], mirrors: &[String]) -> Result<Vec<Value>> {
    let first = sources
        .first()
        .ok_or_else(|| Error::invalid("Choose a download source for this model."))?;
    let mut choices = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // All choices must install the same artifact. Each file URL keeps its own digest.
    for source in sources {
        if source["hashes"] != first["hashes"]
            || source["subdirectory"] != first["subdirectory"]
            || source["files"].is_object() != first["files"].is_object()
        {
            return Err(Error::invalid(
                "Choose a file for the selected voice model.",
            ));
        }
        if seen.insert(json_str(&source["url"]).to_owned()) {
            choices.push(catalog_links(source, None)?);
        }
    }
    for mirror in mirrors {
        let base = mirror_base(mirror)?;
        for source in sources {
            let Ok(url) = mirror_file(&base, json_str(&source["url"])) else {
                continue;
            };
            if seen.insert(url) {
                choices.push(catalog_links(source, Some(&base))?);
            }
        }
    }
    Ok(choices)
}

async fn download(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(mut b): Json<Value>,
) -> Result<Json<Value>> {
    let fields = b
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Check the model download settings."))?;
    let automatic = fields
        .shift_remove("automatic")
        .map(serde_json::from_value::<bool>)
        .transpose()?
        .unwrap_or(false);
    let mirrors = fields
        .shift_remove("mirror_bases")
        .map(serde_json::from_value::<Vec<String>>)
        .transpose()?;
    let manual_fields = [
        "url",
        "custom",
        "mirror_base",
        "single_file",
        "subdirectory",
    ];
    if (automatic && manual_fields.iter().any(|k| fields.contains_key(*k)))
        || (!automatic && mirrors.is_some())
    {
        return Err(Error::invalid("Check the model download settings."));
    }
    let custom = fields
        .shift_remove("custom")
        .map(serde_json::from_value::<bool>)
        .transpose()?
        .unwrap_or(false);
    let custom_mirror = fields
        .shift_remove("mirror_base")
        .map(serde_json::from_value::<String>)
        .transpose()?
        .as_deref()
        .map(mirror_base)
        .transpose()?;
    let single_file = fields
        .shift_remove("single_file")
        .map(serde_json::from_value::<bool>)
        .transpose()?
        .unwrap_or(false);
    let subdirectory = fields
        .shift_remove("subdirectory")
        .map(serde_json::from_value::<String>)
        .transpose()?
        .filter(|s| !s.is_empty());
    let url = fields
        .shift_remove("url")
        .map(serde_json::from_value::<String>)
        .transpose()?;
    let url = url.as_deref().unwrap_or_default().trim();
    if !automatic && (url.is_empty() || url.len() > 16384) {
        return Err(Error::invalid("Enter the complete file URL."));
    }
    if custom {
        http_url(url)?;
    }
    let body: ModelCheck = serde_json::from_value(b)?;
    let e = connection(&state, Some(&id), false).await?;
    let _guard = e.live.files.lock().await;
    let mut resolver = ModelResolver::new(&state, &e);
    let lib = Library::open(&resolver.inventory, Some(&headers)).await?;
    if lib.roots.is_none() {
        return Err(plugin_required());
    }
    let file = resolver.selected(&body).await?;
    let sources = array(&file["download_urls"]);
    let source = if automatic {
        sources.first()
    } else {
        sources.iter().find(|o| o["url"] == url)
    };
    if custom && custom_mirror.is_some() {
        return Err(Error::invalid(
            "Choose a Hugging Face source for this mirror.",
        ));
    }
    if (single_file || subdirectory.is_some()) && (!custom || !file["voice_version"].is_string()) {
        return Err(Error::invalid("Choose a custom model source."));
    }
    let mut target = if file["voice_version"].is_string() {
        let mut t = archive(&lib, &file)?;
        if single_file {
            let core = array(&file["required_files"]);
            let name = core
                .first()
                .and_then(|g| g.get(0))
                .and_then(Value::as_str)
                .filter(|_| core.len() == 1 && array(&core[0]).len() == 1)
                .ok_or_else(|| {
                    Error::invalid(
                        "This model needs several files. Choose a source with the complete model.",
                    )
                })?;
            if subdirectory.is_some() {
                return Err(Error::invalid(
                    "Only archives can specify a folder to extract.",
                ));
            }
            t["files"] = json!({(name): url});
        } else if let Some(bundle) = source.filter(|s| !custom && s["files"].is_object()) {
            if let Some(hashes) = bundle.get("hashes") {
                t["hashes"] = hashes.clone();
                t["size_bytes"] = bundle["size_bytes"].clone();
            }
        } else if let Some(dir) = subdirectory {
            t["subdirectory"] = dir.into();
        } else if let Some(dir) = source.and_then(|s| s.get("subdirectory")) {
            t["subdirectory"] = dir.clone();
        } else if custom {
            preferences(&file, &mut t);
        }
        t
    } else {
        let mut t = destination(&lib, &file)?.ok_or_else(plugin_required)?;
        t["kind"] = "download".into();
        t["name"] = base(json_str(&file["path"])).into();
        t
    };
    let unverified = if custom {
        if !single_file {
            target["url"] = url.into();
        }
        true
    } else {
        let choices = if automatic {
            automatic_sources(sources, mirrors.as_deref().unwrap_or_default())?
        } else {
            let source =
                source.ok_or_else(|| Error::invalid("Choose a download source for this model."))?;
            vec![catalog_links(source, custom_mirror.as_deref())?]
        };
        // The transfer can switch sources after submission. Keep the warning
        // whenever a mirror could supply a file without a catalog checksum.
        let unverified = !target["hashes"].is_object()
            && choices
                .iter()
                .any(|s| s["anonymous"] == true && !s["sha256"].is_string());
        merge(&mut target, &choices[0]);
        if choices.len() > 1 {
            target["alternatives"] = choices.into_iter().skip(1).collect();
        }
        unverified
    };
    let task = transfers::start(&e, &target).await?;
    provenance::install(&state, &id, &file, unverified)?;
    Ok(Json(task))
}
async fn extract(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<ModelCheck>,
) -> Result<Json<Value>> {
    let e = connection(&state, Some(&id), false).await?;
    let _guard = e.live.files.lock().await;
    let mut resolver = ModelResolver::new(&state, &e);
    let lib = Library::open(&resolver.inventory, Some(&headers)).await?;
    if lib.roots.is_none() {
        return Err(plugin_required());
    }
    let f = resolver.selected(&b).await?;
    let mut dest = archive(&lib, &f)?;
    dest["public_path"] = f
        .get("public_path")
        .filter(|v| v.is_string())
        .cloned()
        .ok_or_else(|| {
            Error::conflict("The AutoDL public library has no archive for this model.")
        })?;
    for key in ["subdirectory", "sha256"] {
        if let Some(value) = f["public_source"].get(key) {
            dest[key] = value.clone();
        }
    }
    let task = transfers::start(&e, &dest).await?;
    provenance::install(&state, &id, &f, false)?;
    Ok(Json(task))
}
async fn upload(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Multipart,
) -> Result<Json<Value>> {
    let (fields, file) = multipart(body, &state.config.data_dir, u64::MAX).await?;
    let b: ModelCheck = serde_json::from_value(json!(fields))?;
    let e = connection(&state, Some(&id), false).await?;
    let mut resolver = ModelResolver::new(&state, &e);
    let lib = Library::open(&resolver.inventory, Some(&headers)).await?;
    let f = resolver.selected(&b).await?;
    let mut target = archive(&lib, &f)?;
    preferences(&f, &mut target);
    let task = transfers::upload(&e, &target, file).await?;
    provenance::install(&state, &id, &f, true)?;
    Ok(Json(task))
}
fn link_local(root: &FsPath, relative: &str, source: &str) -> Result<Value> {
    let parts = split(relative)?;
    let mut parent = root.to_path_buf();
    let mounted = FsPath::new(source).is_file();
    for p in &parts[..parts.len() - 1] {
        parent.push(p);
        if mounted && !parent.exists() && !parent.is_symlink() {
            match fs::create_dir(&parent) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
                _ => {}
            }
        }
        if parent.is_symlink() || parent.exists() && !parent.is_dir() {
            return Err(Error::conflict(
                "Choose a regular folder in the model library.",
            ));
        }
    }
    let target = root.join(relative);
    let mut result = json!({"existing":[],"linked":[],"unavailable":[]});
    let key = if target.is_file() {
        "existing"
    } else if target.symlink_metadata().is_ok() {
        return Err(Error::conflict("The destination file is already in use."));
    } else if !mounted {
        "unavailable"
    } else {
        match symlink(FsPath::new(source), &target) {
            Ok(_) => "linked",
            Err(_) if target.is_file() => "existing",
            Err(e) => return Err(e.into()),
        }
    };
    result[key] = json!([relative]);
    Ok(result)
}
async fn link(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<ModelCheck>,
) -> Result<Json<Value>> {
    let e = connection(&state, Some(&id), false).await?;
    let _guard = e.live.files.lock().await;
    if !strings(&state.catalog.scene(&e.profile.scene)?["providers"]).any(|p| p == "autodl") {
        return Err(Error::invalid(
            "The public model library is available on AutoDL instances.",
        ));
    }
    let mut resolver = ModelResolver::new(&state, &e);
    let f = resolver.selected(&b).await?;
    if f["voice_version"].is_string() {
        return Err(Error::invalid(
            "Select an archive from the public library and extract it to install.",
        ));
    }
    let source = f["public_path"]
        .as_str()
        .ok_or_else(|| Error::conflict("The public library does not contain this model."))?;
    let relative = format!("{}/{}", json_str(&f["directory"]), json_str(&f["path"]));
    split(&relative)?;
    let result = if resolver.inventory.roots().await.is_some() {
        e.call(Method::POST,"studio-manager/public-links",Some(&json!({"files":[{"target":relative,"source":source.trim_start_matches("/.autodl/")}]}))).await?
    } else if let Some(root) = resolver.inventory.local().await {
        link_local(root, &relative, source)?
    } else if e.profile.ssh.is_some()
        && crate::instances::loopback(&http_url(&e.profile.url)?)
        && e.profile.directory.starts_with('/')
    {
        remote_link(&e, &relative, source).await?
    } else {
        return Err(Error::invalid(
            "Set the installation folder for this instance or run the link command on the ComfyUI host.",
        ));
    };
    let mut count = 0;
    for k in ["existing", "linked", "unavailable"] {
        let items = result[k]
            .as_array()
            .ok_or_else(|| Error::upstream("Could not read the link result."))?;
        if items.iter().any(|x| x != &relative) {
            return Err(Error::upstream("Could not read the link result."));
        }
        count += items.len();
    }
    if count != 1 {
        return Err(Error::upstream("Could not read the link result."));
    }
    if !array(&result["linked"]).is_empty() {
        provenance::record(&state.db()?, &id, &relative, false)?;
    }
    Ok(Json(result))
}
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/instances/{id}/public-models", post(link))
        .nest(
            "/api/instances/{id}/model-files",
            Router::new()
                .route("/completion", post(completion))
                .route("/download", post(download))
                .route("/extract-public", post(extract))
                .route("/upload", post(upload))
                .nest("/transfers", transfers::routes()),
        )
        .layer(DefaultBodyLimit::disable())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrors_preserve_subpaths_and_encoded_file_queries() {
        let suffix = "/Org/Model/resolve/v2/audio%20codec/a%2Fb.json?download=1&key=a%2Bb";
        for prefix in [
            "https://mirror.example",
            "https://hf-mirroe.dev.com/hg",
            "http://localhost:9000/api/hf",
            "https://mirror.example/https://huggingface.co",
        ] {
            let base = mirror_base(&format!(" {prefix}/// ")).unwrap();
            assert_eq!(
                mirror_file(&base, &format!("https://huggingface.co{suffix}#ignored")).unwrap(),
                format!("{prefix}{suffix}")
            );
            assert_eq!(
                mirror_file(
                    &base,
                    "https://huggingface.co/org/repo/resolve/main/config.json"
                )
                .unwrap(),
                format!("{prefix}/org/repo/resolve/main/config.json")
            );
        }
        for invalid in [
            "",
            "https://",
            "file:///models",
            "https:///path",
            "https://user:pass@host",
            "https://host/hg?token=private",
            "https://host/hg#anchor",
        ] {
            assert!(mirror_base(invalid).is_err(), "{invalid}");
        }
    }
}
