use super::{Inventory, inventory, provenance, transfers};
use crate::{
    AppState,
    assets::multipart,
    data::*,
    error::{Error, Result},
    instances::{
        connection,
        listing::{FileQuery, Listing},
        storage::{change_file, component, persist},
    },
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;
use std::{
    fs,
    path::{Path as FsPath, PathBuf},
};
const CHANGED: &str = "The file or folder changed. Refresh the model list.";
fn category(s: &str) -> bool {
    component(s)
        && !matches!(
            s.to_lowercase().as_str(),
            "custom_nodes" | "datasets" | "configs"
        )
}
fn model_name(name: &str, dir: &str) -> bool {
    component(name)
        && (name.contains('.')
            && (inventory::lora(name)
                || name.to_lowercase().ends_with(".onnx")
                || dir.eq_ignore_ascii_case("tts")
                    && matches!(
                        name.rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_lowercase()
                            .as_str(),
                        "json" | "txt" | "yaml" | "yml" | "model" | "jinja"
                    )))
}
pub fn split(path: &str) -> Result<Vec<&str>> {
    let parts: Vec<_> = path.split('/').collect();
    if !category(parts[0]) || !parts.iter().all(|p| component(p)) {
        return Err(Error::invalid("Choose a valid model folder."));
    }
    Ok(parts)
}
pub struct Library {
    pub roots: Option<Value>,
    pub disk: Option<PathBuf>,
    pub revision: String,
}
impl Library {
    pub async fn open(inv: &Inventory<'_>, headers: Option<&HeaderMap>) -> Result<Self> {
        let roots = inv.roots().await.cloned();
        let disk = if roots.is_none() {
            inv.local().await.cloned()
        } else {
            None
        };
        let mut identity = json!([
            inv.e.profile.url,
            inv.e.profile.ssh,
            if disk.is_some() {
                json!(disk)
            } else {
                roots.clone().unwrap_or_default()
            }
        ]);
        identity.sort_all_objects();
        let revision = format!(
            "\"{}\"",
            hex::encode(
                ring::digest::digest(&ring::digest::SHA256, identity.to_string().as_bytes())
                    .as_ref()
            )
        );
        if headers
            .and_then(|h| h.get(header::IF_MATCH))
            .is_some_and(|h| h != "*" && h != revision.as_str())
        {
            return Err(Error::new(
                StatusCode::PRECONDITION_FAILED,
                "The model library changed. Refresh the list and try again.",
            ));
        }
        Ok(Self {
            roots,
            disk,
            revision,
        })
    }
    fn folder(&self, parts: &[&str]) -> Result<PathBuf> {
        let root = self.disk.as_ref().ok_or_else(|| Error::conflict(CHANGED))?;
        let p = root.join(parts.join("/"));
        if !p.is_dir() || p.canonicalize().ok().as_ref() != Some(&p) {
            return Err(Error::conflict(CHANGED));
        }
        Ok(p)
    }
    pub fn destination(&self, folder: &str, index: Option<usize>) -> Result<Option<Value>> {
        let parts = split(folder)?;
        if self.disk.is_some() {
            self.folder(&parts)?;
            return Ok(None);
        }
        let roots = self
            .roots
            .as_ref()
            .ok_or_else(|| Error::conflict("Enable the model management plugin to continue."))?;
        let locations = array(&roots[parts[0]]);
        let loc = match index {
            Some(i) => locations.get(i),
            None => locations.iter().find(|v| v["writable"] == true),
        }
        .ok_or_else(|| Error::conflict(CHANGED))?;
        if loc["writable"] != true {
            return Err(Error::new(
                StatusCode::FORBIDDEN,
                "This model is in a read-only folder.",
            ));
        }
        let path = std::iter::once(json_str(&loc["path"]))
            .chain(parts[1..].iter().copied())
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        Ok(Some(json!({"root":loc["root"],"path":path})))
    }
    async fn catalog(&self, inv: &mut Inventory<'_>, query: FileQuery) -> Result<Value> {
        if !query.folder.is_empty() {
            split(&query.folder)?;
        }
        if let Some(root) = self.disk.clone() {
            let revision = self.revision.clone();
            return tokio::task::spawn_blocking(move || disk_catalog(&root, &query, &revision))
                .await?;
        }
        let mut out = Listing::new(&query);
        let groups = if let Some(roots) = &self.roots {
            object(roots).keys().cloned().collect()
        } else {
            let list = inv
                .read("models")
                .await
                .filter(Value::is_array)
                .ok_or_else(read_error)?;
            strings(&list).map(String::from).collect::<Vec<_>>()
        };
        let mut routes = Vec::new();
        let (chosen, subfolder) = query.folder.split_once('/').unwrap_or((&query.folder, ""));
        for group in groups.into_iter().filter(|g| category(g)) {
            let locs = self
                .roots
                .as_ref()
                .map(|v| array(&v[&group]))
                .unwrap_or_default();
            let first = locs.iter().position(|loc| loc["writable"] == true);
            if first.is_some() {
                out.editable = true;
                if out.destination.is_none() || chosen == group {
                    out.destination = Some(group.clone());
                }
            }
            if query.q.is_empty() {
                if chosen.is_empty() {
                    out.folder(&group, first.is_some());
                    continue;
                }
                if group != chosen {
                    continue;
                }
            }
            let route = if self.roots.is_some() {
                format!(
                    "studio-manager/catalog/{}?folder={}&q={}&folders_only={}",
                    segment(&group),
                    segment(subfolder),
                    segment(&query.q),
                    query.folders_only
                )
            } else {
                format!("models/{}", segment(&group))
            };
            routes.push((group, route, first));
        }
        if routes.len() > 1 {
            inv.prefetch(routes.iter().map(|(_, route, _)| route.clone()).collect())
                .await;
        }
        for (group, route, first) in routes {
            if self.roots.is_none() {
                // Standard ComfyUI exposes one flat list per category. Infer only
                // the immediate subfolders from the paths in that category.
                let entries = inv
                    .read(&route)
                    .await
                    .filter(Value::is_array)
                    .ok_or_else(read_error)?;
                for name in strings(&entries) {
                    let rel = name.replace('\\', "/");
                    if !rel.split('/').all(component) || !model_name(base(&rel), &group) {
                        continue;
                    }
                    let path = format!("{group}/{rel}");
                    if query.matches(&path, false) {
                        out.file(
                            &path,
                            0,
                            None,
                            || json!({"path":path,"path_index":0,"size":null,"read_only":true}),
                        );
                    } else if query.q.is_empty()
                        && let Some(tail) = path
                            .strip_prefix(&query.folder)
                            .and_then(|p| p.strip_prefix('/'))
                        && let Some((child, _)) = tail.split_once('/')
                    {
                        out.folder(&format!("{}/{child}", query.folder), false);
                    }
                }
                continue;
            }
            for entry in inv
                .entries_at(&group, &route)
                .await
                .ok_or_else(read_error)?
            {
                let rel = json_str(&entry["path"]);
                if !rel.split('/').all(component) {
                    continue;
                }
                let index = entry["index"].as_u64().unwrap_or(0) as usize;
                let writable = entry["writable"] == true;
                let path = format!("{group}/{rel}");
                if entry["directory"] == true {
                    let upload = writable && Some(index) == first;
                    if path == query.folder && upload {
                        out.destination = Some(path);
                    } else if query.matches(&path, true) {
                        out.folder(&path, upload);
                    }
                } else if query.matches(&path, false) && model_name(base(rel), &group) {
                    out.file(&path, index, None, || {
                        model_row(
                            &path,
                            index,
                            &entry["size"],
                            &entry["link_state"],
                            !writable,
                        )
                    });
                }
            }
        }
        Ok(out.response(&query, &self.revision, false))
    }
}

fn model_row(path: &str, index: usize, size: &Value, link: &Value, read_only: bool) -> Value {
    let mut row =
        json!({"path":path,"path_index":index,"size":if link=="broken"{&Value::Null}else{size}});
    if link.is_string() {
        row["link_state"] = link.clone();
    }
    if read_only {
        row["read_only"] = true.into();
    }
    row
}

fn read_error() -> Error {
    Error::unavailable(
        "Could not load the model list. Check the instance connection and try again.",
    )
}
fn disk_catalog(root: &FsPath, query: &FileQuery, revision: &str) -> Result<Value> {
    let folder = root.join(&query.folder);
    if !folder.is_dir() || folder.canonicalize().ok().as_ref() != Some(&folder) {
        return Err(Error::conflict(CHANGED));
    }
    let mut out = Listing::new(query);
    out.editable = true;
    if !query.folder.is_empty() {
        out.destination = Some(query.folder.clone());
    }
    let mut walk = walkdir::WalkDir::new(&folder).min_depth(1);
    if query.q.is_empty() {
        walk = walk.max_depth(1);
    }
    for e in walk.into_iter().filter_entry(|e| {
        let n = e.file_name().to_string_lossy();
        if e.depth() == 1 && query.folder.is_empty() {
            category(&n) && e.file_type().is_dir()
        } else {
            component(&n)
        }
    }) {
        let e = e.map_err(|_| read_error())?;
        let path = e.path();
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if e.file_type().is_dir() {
            if out.destination.is_none() {
                out.destination = Some(name.clone());
            }
            if query.matches(&name, true) {
                out.folder(&name, true);
            }
            continue;
        }
        if !query.matches(&name, false) || !model_name(base(&name), name.split('/').next().unwrap())
        {
            continue;
        }
        let stat = fs::metadata(path);
        let link = e.file_type().is_symlink();
        if stat.as_ref().is_ok_and(|m| !m.is_file()) || (!link && stat.is_err()) {
            continue;
        }
        out.file(&name, 0, None, || {
            let state = if link {
                json!(if stat.is_err() { "broken" } else { "linked" })
            } else {
                Value::Null
            };
            model_row(&name, 0, &json!(stat.ok().map(|m| m.len())), &state, false)
        });
    }
    Ok(out.response(query, revision, false))
}
async fn list(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<FileQuery>,
    headers: HeaderMap,
) -> Result<([(header::HeaderName, String); 1], Json<Value>)> {
    let query = query.checked()?;
    let e = connection(&state, Some(&id), true).await?;
    let mut inv = Inventory::new(&e);
    let lib = Library::open(&inv, Some(&headers)).await?;
    let catalog = lib.catalog(&mut inv, query).await?;
    Ok(([(header::ETAG, lib.revision)], Json(catalog)))
}
async fn upload(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Multipart,
) -> Result<StatusCode> {
    let (fields, input) = multipart(body, &state.config.data_dir, u64::MAX).await?;
    let folder = fields
        .get("folder")
        .ok_or_else(|| Error::invalid("Choose a model folder."))?;
    let parts = split(folder)?;
    if !model_name(&input.name, parts[0]) {
        return Err(Error::invalid("Choose a valid model file."));
    }
    let e = connection(&state, Some(&id), false).await?;
    let guard = e.live.files.lock().await;
    let lib = Library::open(&Inventory::new(&e), Some(&headers)).await?;
    let path = format!("{folder}/{}", input.name);
    if let Some(mut dest) = lib.destination(folder, None)? {
        // Studio Manager reserves the destination for the duration of the upload.
        drop(guard);
        dest["kind"] = "upload".into();
        dest["name"] = input.name.clone().into();
        transfers::upload(&e, &dest, input).await?;
    } else {
        persist(lib.folder(&parts)?, input).await?;
    }
    provenance::record(&state.db()?, &id, &path, true)?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    path: String,
    #[serde(default)]
    path_index: usize,
    new_name: Option<String>,
}
async fn change(
    state: &AppState,
    id: &str,
    headers: &HeaderMap,
    b: File,
    rename: bool,
) -> Result<StatusCode> {
    let (folder, name) = b
        .path
        .rsplit_once('/')
        .ok_or_else(|| Error::invalid("Choose a valid model file."))?;
    let parts = split(folder)?;
    if !model_name(name, parts[0]) {
        return Err(Error::invalid("Choose a valid model file."));
    }
    if rename != b.new_name.is_some()
        || b.new_name.as_ref().is_some_and(|new| {
            !model_name(new, parts[0])
                || new == name
                || !new
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .eq_ignore_ascii_case(name.rsplit('.').next().unwrap_or(""))
        })
    {
        return Err(Error::invalid(
            "Enter a new file name with the same extension.",
        ));
    }
    let e = connection(state, Some(id), false).await?;
    let _guard = e.live.files.lock().await;
    let lib = Library::open(&Inventory::new(&e), Some(headers)).await?;
    let renamed = b.new_name.as_ref().map(|new| format!("{folder}/{new}"));
    if let Some(mut dest) = lib.destination(folder, Some(b.path_index))? {
        dest["path"] = [json_str(&dest["path"]), name]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("/")
            .into();
        let route = if let Some(new) = b.new_name {
            dest["name"] = new.into();
            "files/rename"
        } else {
            "files/delete"
        };
        if e.call(
            Method::POST,
            &format!("studio-manager/{route}"),
            Some(&dest),
        )
        .await?["ok"]
            != true
        {
            return Err(Error::upstream(
                "The instance did not confirm the action. Refresh the model list.",
            ));
        }
    } else {
        let parent = lib.folder(&parts)?;
        let source = parent.join(name);
        if b.path_index != 0 || !source.is_file() && !(source.is_symlink() && !source.exists()) {
            return Err(Error::conflict(CHANGED));
        }
        change_file(&source, b.new_name)?;
    }
    if let Some(new) = renamed {
        provenance::rename(&state.db()?, id, &b.path, &new)?;
    } else {
        provenance::record(&state.db()?, id, &b.path, false)?;
    }
    Ok(StatusCode::NO_CONTENT)
}
async fn rename(
    State(s): State<AppState>,
    Path(id): Path<String>,
    h: HeaderMap,
    Json(b): Json<File>,
) -> Result<StatusCode> {
    change(&s, &id, &h, b, true).await
}
async fn delete(
    State(s): State<AppState>,
    Path(id): Path<String>,
    h: HeaderMap,
    Json(b): Json<File>,
) -> Result<StatusCode> {
    change(&s, &id, &h, b, false).await
}
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/instances/{id}/models",
            get(list).patch(rename).delete(delete),
        )
        .route("/api/instances/{id}/models/upload", post(upload))
        .layer(DefaultBodyLimit::disable())
}
