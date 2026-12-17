use super::{Engine, connection, engine};
use crate::{AppState, data::*, error::Result};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use serde_json::json;
use std::path::PathBuf;
fn clean(s: &str) -> String {
    s.replace('\\', "/")
}
fn absolute(s: &str) -> bool {
    s.starts_with('/')
        || s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && s.as_bytes().get(1..3) == Some(b":/")
}
fn valid_root(path: &str) -> bool {
    absolute(path)
        && path.len() <= 4096
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| matches!(part, "." | ".."))
}
fn installation_hint(info: &Value, stats: &Value) -> Option<String> {
    let directory = clean(json_str(&info["directory"]));
    if valid_root(&directory) {
        return Some(directory);
    }
    let script = clean(json_str(&stats["system"]["argv"][0]));
    let root = script.strip_suffix("/main.py")?;
    valid_root(root).then(|| root.to_owned())
}
fn nodes_base(folders: &Value) -> Option<String> {
    let mut roots = strings(&folders["custom_nodes"])
        .map(clean)
        .filter_map(|path| path.strip_suffix("/custom_nodes").map(str::to_owned))
        .filter(|root| valid_root(root));
    let first = roots.next()?;
    roots.all(|other| other == first).then_some(first)
}
pub(super) async fn detect_root(
    info: &Value,
    stats: &Value,
    folders: impl Future<Output = Option<Value>>,
) -> Option<String> {
    if let Some(root) = installation_hint(info, stats) {
        return Some(root);
    }
    // A custom data directory says nothing about the location of main.py.
    if strings(&stats["system"]["argv"])
        .any(|arg| arg == "--base-directory" || arg.starts_with("--base-directory="))
    {
        return None;
    }
    nodes_base(&folders.await?)
}
pub(super) fn format_path(path: String, stats: &Value) -> String {
    if matches!(json_str(&stats["system"]["os"]), "win32" | "nt")
        || path.as_bytes().get(1) == Some(&b':')
    {
        path.replace('/', "\\")
    } else {
        path
    }
}
fn join(base: &str, rel: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), rel)
}
async fn paths(e: &Engine, stats: Option<&Value>, info: &Value) -> Value {
    let system = stats.map(|s| &s["system"]).unwrap_or(&Value::Null);
    let args = if stats.is_none() && e.directory().is_some() {
        e.launch_args().unwrap_or_default()
    } else {
        strings(&system["argv"]).map(String::from).collect()
    };
    let mut options = Paths::new();
    for (i, arg) in args.iter().enumerate() {
        let (flag, value) = arg
            .split_once('=')
            .map(|(a, b)| (a, Some(b)))
            .unwrap_or((arg, args.get(i + 1).map(String::as_str)));
        if let Some(key) = flag
            .strip_prefix("--")
            .and_then(|s| s.strip_suffix("-directory"))
            && let Some(v) = value.filter(|v| !v.starts_with("--") && !v.is_empty())
        {
            options.insert(key.into(), clean(v));
        }
    }
    let script = args.first().map(|s| clean(s)).unwrap_or_default();
    let configured = clean(
        &e.directory()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| e.profile.directory.clone()),
    );
    let mut root = stats
        .and_then(|s| installation_hint(info, s))
        .or_else(|| absolute(&configured).then_some(configured));
    let known_cwd =
        stats.is_none() || script == "main.py" || engine::managed(&e.live).await.unwrap_or(false);
    let resolve = |v: &str, root: Option<&str>| {
        if absolute(v) {
            Some(v.into())
        } else {
            root.filter(|_| known_cwd).map(|r| join(r, v))
        }
    };
    let mut base = options
        .get("base")
        .map(|v| resolve(v, root.as_deref()))
        .unwrap_or_else(|| root.clone());
    if base.is_none()
        && stats.is_some()
        && let Some(f) = e.read("internal/folder_paths").await
    {
        base = nodes_base(&f);
        if !options.contains_key("base") && root.is_none() {
            root = base.clone();
        }
    }
    if stats.is_some()
        && !options.contains_key("models")
        && let Some(set) = &e.profile.setup
        && !set.models.is_empty()
        && e.directory().is_some()
        && let Some(f) = e.read("internal/folder_paths").await
        && strings(&f["checkpoints"]).next().is_some_and(|v| {
            std::path::Path::new(v) == PathBuf::from(&set.models).join("checkpoints")
        })
    {
        options.insert("models".into(), clean(&set.models));
    }
    let fmt = |p: String| format_path(p, stats.unwrap_or(&Value::Null));
    let mut out = json!({"root":root.clone().map(fmt)});
    for key in ["input", "output", "models", "user", "temp", "custom_nodes"] {
        let path = if let Some(v) = options.get(key) {
            resolve(v, root.as_deref()).map(|p| if key == "temp" { join(&p, "temp") } else { p })
        } else {
            base.as_ref().map(|v| join(v, key))
        };
        out[key] = json!(path.map(fmt));
    }
    out
}
pub async fn local_model_root(e: &Engine) -> Option<PathBuf> {
    local_root(e, "models").await
}
pub(super) async fn local_root(e: &Engine, key: &str) -> Option<PathBuf> {
    let dir = e.directory()?;
    if !dir.join("main.py").is_file() {
        return None;
    }
    let local = paths(e, None, &Value::Null).await;
    let stats = e.stats().await;
    let actual = paths(e, stats.as_ref(), &Value::Null).await;
    let path = PathBuf::from(actual[key].as_str()?);
    if actual[key] != local[key] {
        if !matches!(key, "input" | "output") || actual["root"] != local["root"] {
            return None;
        }
        // External launchers can share a ComfyUI data directory across installs.
        // Never open an arbitrary path from a service's launch arguments.
        let parent = path.parent()?;
        if !parent.is_absolute() || !parent.join("models").is_dir() {
            return None;
        }
        for name in ["input", "output"] {
            let folder = parent.join(name);
            if folder != std::path::Path::new(actual[name].as_str()?)
                || !folder.symlink_metadata().ok()?.is_dir()
            {
                return None;
            }
        }
        let registered = e.read("internal/folder_paths").await?;
        let nodes = dir.join("custom_nodes").canonicalize().ok()?;
        if !strings(&registered["custom_nodes"])
            .any(|p| PathBuf::from(p).canonicalize().ok().as_ref() == Some(&nodes))
        {
            return None;
        }
    }
    path.is_dir().then(|| path.canonicalize().ok()).flatten()
}
fn fields(v: &Value, text: &[&str], numbers: &[&str]) -> Value {
    let mut out = json!({});
    for &k in text {
        out[k] = json!(v[k].as_str());
    }
    for &k in numbers {
        out[k] = json!(v[k].as_u64());
    }
    out
}
async fn details(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    let e = connection(&state, Some(&id), true).await?;
    let stats = e.stats().await;
    let runtime = stats.as_ref().map(|v| {
        let mut r = fields(
            &v["system"],
            &["os", "comfyui_version", "python_version", "pytorch_version"],
            &["ram_free", "ram_total"],
        );
        r["devices"] = json!(
            array(&v["devices"])
                .iter()
                .filter(|v| v.is_object())
                .map(|d| fields(d, &["name", "type"], &["vram_free", "vram_total"]))
                .collect::<Vec<_>>()
        );
        r
    });
    let launch = if let Some(stats) = &stats {
        stats["system"]["argv"].as_array().map(|argv| {
            let args: Vec<_> = argv.iter().skip(1).filter_map(Value::as_str).collect();
            json!({"source":"running","args":args})
        })
    } else if e.directory().is_some() {
        Some(json!({"source":"configured","args":e.launch_args()?}))
    } else {
        None
    };
    let info = if stats.is_some() {
        e.studio_info().await
    } else {
        Value::Null
    };
    Ok(Json(
        json!({"instance_id":id,"paths":paths(&e,stats.as_ref(),&info).await,"runtime":runtime,"launch":launch}),
    ))
}
pub fn routes() -> Router<AppState> {
    Router::new().route("/api/instances/{id}/details", get(details))
}
