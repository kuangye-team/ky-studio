use super::{
    Engine, Profile, bootstrap, config::COMFY, connection, details, engine, http_url, loopback,
    registry::listed, setup, ssh,
};
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use std::{fs, sync::Arc};
use std::{
    net::TcpListener,
    path::{Path as FsPath, PathBuf},
    time::Duration,
};
use tokio::process::Command;

pub(super) fn home() -> Result<PathBuf> {
    std::env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| Error::invalid("Choose an installation folder."))
}

struct DesktopPaths {
    installs: PathBuf,
    shared: PathBuf,
}

impl DesktopPaths {
    fn current(home: &FsPath) -> Self {
        Self::new(
            home,
            cfg!(windows),
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        )
    }

    fn new(home: &FsPath, windows: bool, local_app_data: Option<PathBuf>) -> Self {
        let root = if windows {
            local_app_data
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join("AppData").join("Local"))
                .join("Comfy-Desktop")
        } else {
            home.to_owned()
        };
        Self {
            installs: root.join("ComfyUI-Installs"),
            shared: root.join("ComfyUI-Shared"),
        }
    }

    fn defaults(&self) -> setup::Settings {
        setup::Settings {
            pip: COMFY.pip.default.clone(),
            models: self.shared.join("models").to_string_lossy().into(),
            input: self.shared.join("input").to_string_lossy().into(),
            output: self.shared.join("output").to_string_lossy().into(),
            ..Default::default()
        }
    }
}

pub(super) fn desktop_settings(dir: &str) -> Option<setup::Settings> {
    let desktop = DesktopPaths::current(&home().ok()?);
    FsPath::new(dir)
        .starts_with(&desktop.installs)
        .then(|| desktop.defaults())
}

// Check only known locations and ComfyUI-named folders, never a recursive disk scan.
fn search_dirs(home: &FsPath, desktop: &DesktopPaths) -> Vec<PathBuf> {
    let mut roots = vec![
        home.to_owned(),
        home.join("Documents"),
        home.join("Desktop"),
        home.join("Downloads"),
    ];
    #[cfg(windows)]
    for letter in b'C'..=b'Z' {
        let drive = PathBuf::from(format!("{}:\\", letter as char));
        if drive.is_dir() {
            roots.push(drive);
        }
    }
    let mut dirs = vec![];
    roots.push(desktop.installs.clone());
    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for item in entries.flatten().take(512) {
            if root != desktop.installs
                && !item
                    .file_name()
                    .to_string_lossy()
                    .to_lowercase()
                    .contains("comfyui")
            {
                continue;
            }
            let folder = item.path();
            for path in [folder.join("ComfyUI"), folder] {
                // A downloaded Python project may also have a main.py.
                if root == desktop.installs
                    || (path.join("comfy").is_dir() && path.join("nodes.py").is_file())
                {
                    dirs.push(path);
                }
            }
        }
    }
    if let Some(value) = std::env::var_os("COMFYUI_SEARCH_PATHS") {
        for folder in std::env::split_paths(&value) {
            dirs.extend([folder.join("ComfyUI"), folder]);
        }
    }
    dirs.retain(|p| p.is_absolute() && p.join("main.py").is_file());
    dirs.sort();
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|dir| seen.insert(dir.canonicalize().unwrap_or_else(|_| dir.clone())));
    dirs
}

pub(super) fn known_dirs() -> Vec<PathBuf> {
    let Ok(home) = home() else { return vec![] };
    search_dirs(&home, &DesktopPaths::current(&home))
}
pub(super) fn venv(dir: &FsPath) -> PathBuf {
    dir.join(if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    })
}
pub(super) fn candidates(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = vec![];
    for dir in dirs {
        paths.extend([
            venv(&dir.join(".venv")),
            venv(&dir.join("venv")),
            dir.join("../python_embeded/python.exe"),
        ]);
    }
    if let Some(p) = std::env::var_os("COMFYUI_PYTHON") {
        paths.push(p.into());
    }
    if let Ok(h) = home() {
        if let Ok(text) = fs::read_to_string(h.join(".conda/environments.txt")) {
            for line in text.lines().take(25) {
                paths.push(PathBuf::from(line).join(if cfg!(windows) {
                    "python.exe"
                } else {
                    "bin/python"
                }));
            }
        }
        for series in &COMFY.python.supported {
            let version = series.replace('.', "");
            paths.push(h.join(format!(
                "AppData/Local/Programs/Python/Python{version}/python.exe"
            )));
        }
    }
    let mut folders = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    let mut names = vec![];
    if cfg!(windows) {
        names.push("python.exe".to_owned());
    } else {
        for series in &COMFY.python.supported {
            folders.push(PathBuf::from(format!(
                "/Library/Frameworks/Python.framework/Versions/{series}/bin"
            )));
            names.push(format!("python{series}"));
        }
        names.push("python3".to_owned());
    }
    for folder in
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).chain(folders)
    {
        if folder.ends_with("WindowsApps") {
            continue;
        }
        for name in &names {
            paths.push(folder.join(name));
        }
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|p| p.is_absolute() && p.is_file() && seen.insert(p.clone()));
    paths
}
pub(super) async fn version(path: &FsPath) -> Option<String> {
    let out = tokio::time::timeout(
        Duration::from_secs(4),
        Command::new(path)
            .args([
                "-I",
                "-S",
                "-c",
                "import sys; print('.'.join(map(str,sys.version_info[:3])))",
            ])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success()
        && v.rsplit_once('.')
            .is_some_and(|(series, _)| COMFY.python.supported.iter().any(|s| s == series)))
    .then_some(v)
}
fn local_installations(s: &AppState) -> Vec<PathBuf> {
    let mut dirs = known_dirs();
    let configured = PathBuf::from(&s.config.engine_dir);
    if configured.is_absolute()
        && configured.join("main.py").is_file()
        && !dirs.contains(&configured)
    {
        dirs.insert(0, configured);
    }
    dirs
}

async fn find_installations(s: &AppState) -> Result<Vec<PathBuf>> {
    let state = s.clone();
    Ok(tokio::task::spawn_blocking(move || local_installations(&state)).await?)
}

fn discovery_ports(list: &Value, available: impl Fn(u16) -> bool) -> (u16, Vec<u16>) {
    let default = COMFY.comfyui.default_port;
    let mut ports = vec![];
    for profile in array(&list["instances"]) {
        if profile["kind"] == "local"
            && let Ok(url) = http_url(json_str(&profile["url"]))
            && let Some(p) = url.port()
        {
            ports.push(p);
        }
    }
    let port = (default..=u16::MAX)
        .find(|p| !ports.contains(p) && available(*p))
        .unwrap_or(default);
    // Probe the development service too, but offer the standard endpoint first.
    ports.extend([default, 8180]);
    ports.sort_unstable_by_key(|p| (*p != default, *p));
    ports.dedup();
    (port, ports)
}

#[derive(Deserialize)]
struct Discovery {
    #[serde(default)]
    quick: bool,
}

async fn local_service(
    client: &reqwest::Client,
    port: u16,
    dirs: &[PathBuf],
) -> (Option<Value>, bool) {
    let url = format!("http://127.0.0.1:{port}");
    let read = |route: &'static str| {
        let req = client
            .get(format!("{url}/{route}"))
            .timeout(Duration::from_millis(900));
        async move { req.send().await?.error_for_status()?.json::<Value>().await }
    };
    let stats = match read("system_stats").await {
        Ok(stats) if stats["system"].is_object() => stats,
        Err(error) if error.is_timeout() => return (None, true),
        _ => return (None, false),
    };
    let info = read("studio-manager/instance").await.unwrap_or_default();
    let folders = async { read("internal/folder_paths").await.ok() };
    let root = details::detect_root(&info, &stats, folders).await;
    // Allow local file access only for a directory already known on this host.
    let directory = root.and_then(|root| dirs.iter().find(|d| **d == FsPath::new(&root)));
    let device = &stats["devices"][0];
    let verified = stats["system"]["comfyui_version"].is_string()
        || (stats["devices"].is_array()
            && stats["system"]["argv"][0]
                .as_str()
                .is_some_and(|s| s.ends_with("main.py")));
    let service = json!({
        "url":url, "directory":directory, "device":device["name"],
        "vram_total":device["vram_total"], "verified":verified
    });
    (Some(service), false)
}

async fn local_services(ports: Vec<u16>, dirs: &[PathBuf]) -> Result<(Vec<Value>, bool)> {
    use futures_util::{StreamExt, stream};
    let client = engine::client().build()?;
    let checks = stream::iter(ports.into_iter().take(16))
        .map(|port| local_service(&client, port, dirs))
        .buffered(6)
        .collect::<Vec<_>>()
        .await;
    let incomplete = checks.iter().any(|(_, timed_out)| *timed_out);
    Ok((
        checks
            .into_iter()
            .filter_map(|(service, _)| service)
            .collect(),
        incomplete,
    ))
}

#[derive(Deserialize)]
struct Choice {
    name: String,
    url: Option<String>,
    directory: Option<PathBuf>,
    #[serde(default)]
    automatic: bool,
}

// Recheck a recommendation at save time. Never trust a browser-provided association
// between a running service and a directory or launch an installation during discovery.
async fn adopt(State(s): State<AppState>, Json(choice): Json<Choice>) -> Result<Json<Value>> {
    let dirs = find_installations(&s).await?;
    let list = listed(&s.db()?)?;
    let (port, ports) = discovery_ports(&list, |p| TcpListener::bind(("127.0.0.1", p)).is_ok());
    let (services, incomplete) = local_services(ports, &dirs).await?;
    let changed = || Error::conflict("The available environments changed. Search again.");
    use super::registry::{self, Origin};
    let (url, directory, origin) = if let Some(url) = choice.url {
        let service = services
            .iter()
            .find(|service| service["url"] == url)
            .ok_or_else(changed)?;
        if choice.automatic && (incomplete || services.len() != 1 || service["verified"] != true) {
            return Err(changed());
        }
        let origin = if choice.automatic {
            Origin::Automatic
        } else {
            Origin::Service
        };
        (url, json_str(&service["directory"]).to_owned(), origin)
    } else {
        let dir = choice
            .directory
            .filter(|path| dirs.contains(path))
            .ok_or_else(changed)?;
        let directory = dir.to_string_lossy().into_owned();
        if choice.automatic
            || incomplete
            || services
                .iter()
                .any(|service| service["directory"] == directory)
        {
            return Err(changed());
        }
        (
            format!("http://127.0.0.1:{port}"),
            directory,
            Origin::Installation,
        )
    };
    let setup = (!directory.is_empty()).then(|| desktop_settings(&directory).unwrap_or_default());
    let profile = json!({"kind":"local", "name":choice.name, "url":url, "directory":directory, "setup":setup});
    Ok(Json(registry::store(s, profile, None, origin).await?))
}

async fn discover(
    State(s): State<AppState>,
    Query(query): Query<Discovery>,
) -> Result<Json<Value>> {
    let h = home()?;
    let dirs = find_installations(&s).await?;
    let list = listed(&s.db()?)?;
    let (port, ports) = discovery_ports(&list, |p| {
        query.quick || TcpListener::bind(("127.0.0.1", p)).is_ok()
    });
    let (services, incomplete) = local_services(ports, &dirs).await?;
    let desktop = DesktopPaths::current(&h);
    let desktop_dirs: Vec<_> = dirs
        .iter()
        .filter(|dir| dir.starts_with(&desktop.installs))
        .collect();
    let mut result = json!({
        "services":services, "incomplete":incomplete, "directories":dirs,
        "desktop_directories":desktop_dirs, "defaults":desktop.defaults()
    });
    // Only the environment editor needs to launch Python and inspect the GPU.
    if query.quick {
        return Ok(Json(result));
    }
    let mut pythons = vec![];
    let build = COMFY.python.local_build("auto");
    let bundled = build
        .as_ref()
        .map(|b| bootstrap::executable(&s.config.data_dir, b));
    for p in bundled.into_iter().chain(candidates(&dirs)).take(24) {
        if let Some(v) = version(&p).await {
            pythons.push(json!({"path":p,"version":v}));
        }
    }
    let new_dir = (1..)
        .map(|n| desktop.installs.join(format!("Studio-{n}")).join("ComfyUI"))
        .find(|d| {
            !d.exists()
                && !array(&list["instances"])
                    .iter()
                    .any(|v| v["directory"] == d.to_string_lossy().as_ref())
        })
        .unwrap();
    let mut gpu = String::new();
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        gpu = "Apple Silicon".into();
    } else if let Ok(Ok(out)) = tokio::time::timeout(
        Duration::from_secs(3),
        Command::new("nvidia-smi")
            .args(["--query-gpu=name,memory.total", "--format=csv,noheader"])
            .kill_on_drop(true)
            .output(),
    )
    .await
        && out.status.success()
    {
        gpu = String::from_utf8_lossy(&out.stdout).trim().to_string();
    }
    merge(
        &mut result,
        &json!({
            "new_directory":new_dir,"pythons":pythons,"port":port,"gpu":gpu,"home":h,
            "python_download":build.is_some(),"free":fs2::available_space(&h).ok()
        }),
    );
    Ok(Json(result))
}
#[derive(Deserialize)]
struct Folder {
    path: String,
    #[serde(default)]
    ancestors: bool,
}

fn folder_tree(input: Folder) -> Result<Json<Value>> {
    let mut selected = PathBuf::from(input.path);
    if input.ancestors {
        if !selected.is_absolute() {
            selected = home()?;
        }
        // The suggested installation folder may not exist yet.
        while !selected.is_dir() && selected.pop() {}
    }
    if !selected.is_absolute() || !selected.is_dir() {
        return Err(Error::invalid("Select a valid folder."));
    }
    selected = selected.components().collect();
    if selected
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        selected = if cfg!(windows) {
            std::path::absolute(&selected)?
        } else {
            selected.canonicalize()?
        };
    }
    let mut roots = vec![selected.ancestors().last().unwrap().to_path_buf()];
    #[cfg(windows)]
    if input.ancestors {
        for letter in b'A'..=b'Z' {
            let drive = PathBuf::from(format!("{}:\\", letter as char));
            if drive != roots[0] && drive.is_dir() {
                roots.push(drive);
            }
        }
    }
    roots.sort();

    let mut branches = Vec::new();
    let mut child: Option<&FsPath> = None;
    for path in selected.ancestors() {
        let mut directories = match fs::read_dir(path) {
            Ok(entries) => entries
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|name| !name.starts_with('.'))
                })
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .take(500)
                .collect::<Vec<_>>(),
            Err(_) if child.is_some() => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        // Keep the selected path connected even across hidden or unlistable ancestors.
        if let Some(next) = child
            && !directories.iter().any(|p| p == next)
        {
            directories.push(next.to_path_buf());
        }
        directories.sort();
        branches.push(json!({"path": path, "directories": directories}));
        if !input.ancestors {
            break;
        }
        child = Some(path);
    }
    branches.reverse();
    Ok(Json(
        json!({"path": selected, "roots": roots, "branches": branches}),
    ))
}
async fn folders(Json(input): Json<Folder>) -> Result<Json<Value>> {
    tokio::task::spawn_blocking(move || folder_tree(input)).await?
}
pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/instances/discover", get(discover))
        .route("/api/instances/discovered", post(adopt))
        .route("/api/instances/probe", post(probe))
        .route("/api/instances/folders", post(folders))
}

#[derive(Deserialize)]
struct Probe {
    profile: Profile,
    id: Option<String>,
}

pub(super) async fn preview(s: &AppState, p: Profile, id: Option<&str>) -> Result<Engine> {
    let mut secret = None;
    if let Some(ssh) = p.ssh.as_ref() {
        secret = ssh::credentials(ssh)?;
        if secret.is_none()
            && let Some(id) = id
        {
            let old = connection(s, Some(id), true).await?;
            if serde_json::to_value(&p.ssh)? == serde_json::to_value(&old.profile.ssh)? {
                secret = old.secret;
            }
        }
        if secret.is_none() {
            return Err(Error::invalid(
                "Enter your password or choose a private key.",
            ));
        }
    }
    Ok(Engine::new(
        crate::data::id(),
        p,
        secret,
        Arc::default(),
        None,
        s.config.data_dir.clone(),
        Arc::new(engine::Transport::new()?),
    ))
}

pub(super) async fn directory(e: &Engine, info: &Value, stats: &Value) -> Option<String> {
    let path = details::detect_root(info, stats, e.read("internal/folder_paths")).await?;
    if e.profile.ssh.is_some() && loopback(&http_url(&e.profile.url).ok()?) {
        // A container can report a path that is absent on the SSH host.
        let check = ["test".into(), "-f".into(), format!("{path}/main.py")];
        if !path.starts_with('/')
            || !ssh::helper(e, &check, vec![], 12)
                .await
                .ok()?
                .status
                .success()
        {
            return None;
        }
    }
    Some(details::format_path(path, stats))
}

async fn probe(State(s): State<AppState>, Json(mut input): Json<Probe>) -> Result<Json<Value>> {
    input.profile.validate(&s)?;
    let e = preview(&s, input.profile, input.id.as_deref()).await?;
    if let Some(stats) = e.stats().await {
        let info = e.studio_info().await;
        let scene = if e.profile.kind == "remote" {
            Engine::scene(&s, &info)
        } else {
            None
        };
        let mut directory = directory(&e, &info, &stats).await;
        if e.profile.kind == "local" && directory.is_some() {
            let known = find_installations(&s).await?;
            directory = directory.filter(|dir| known.contains(&PathBuf::from(dir)));
        }
        return Ok(Json(
            json!({"online":true,"directory":directory,"scene":scene}),
        ));
    }
    if e.profile.ssh.is_none() || !loopback(&http_url(&e.profile.url)?) {
        return Err(Error::conflict("Could not reach ComfyUI at this address."));
    }
    // A stopped service has no API. Only suggest a unique installation on this host.
    let script = r#"
import os, sys
paths = [sys.argv[1]] if sys.argv[1] else [
    "/root/ComfyUI", "/root/autodl-tmp/ComfyUI", "/opt/ComfyUI", os.path.expanduser("~/ComfyUI")
]
found = {p for p in paths if os.path.isabs(p) and os.path.isfile(os.path.join(p, "main.py"))}
if len(found) == 1:
    print(found.pop())
"#;
    let args = ssh::python(&e.profile, &["-I", "-c", script, &e.profile.directory]);
    let result = ssh::helper(&e, &args, vec![], 12).await?;
    if !result.status.success() {
        return Err(Error::conflict(
            "SSH connection failed. Check the address, username, and sign-in settings.",
        ));
    }
    let output = String::from_utf8_lossy(&result.stdout);
    let directory = output.trim();
    Ok(Json(
        json!({"online":false,"directory":(!directory.is_empty()).then_some(directory),"scene":null}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_folders_follow_the_platform_data_root() {
        let user = tempfile::tempdir().unwrap();
        let home = user.path();
        let local = home.join("Local data");
        for (desktop, root) in [
            (
                DesktopPaths::new(home, false, Some(local.clone())),
                home.to_owned(),
            ),
            (
                DesktopPaths::new(home, true, Some(local.clone())),
                local.join("Comfy-Desktop"),
            ),
            (
                DesktopPaths::new(home, true, None),
                home.join("AppData/Local/Comfy-Desktop"),
            ),
        ] {
            let settings = desktop.defaults();
            let shared = root.join("ComfyUI-Shared");
            assert_eq!(FsPath::new(&settings.models), shared.join("models"));
            assert_eq!(FsPath::new(&settings.input), shared.join("input"));
            assert_eq!(FsPath::new(&settings.output), shared.join("output"));
            let dir = root.join("ComfyUI-Installs/ComfyUI/ComfyUI");
            fs::create_dir_all(&dir).unwrap();
            assert!(!search_dirs(home, &desktop).contains(&dir));
            fs::write(dir.join("main.py"), []).unwrap();
            assert!(search_dirs(home, &desktop).contains(&dir));
        }
    }

    #[test]
    fn named_portable_directories_require_an_actual_comfy_installation() {
        let user = tempfile::tempdir().unwrap();
        let home = user.path();
        let desktop = DesktopPaths::new(home, false, None);
        let folder = home.join("Downloads/ComfyUI_windows_portable/ComfyUI");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("main.py"), []).unwrap();
        assert!(!search_dirs(home, &desktop).contains(&folder));
        fs::create_dir(folder.join("comfy")).unwrap();
        fs::write(folder.join("nodes.py"), []).unwrap();
        assert!(search_dirs(home, &desktop).contains(&folder));
    }

    #[test]
    fn discovery_prefers_the_standard_port_and_skips_reserved_or_busy_ports() {
        let mut list = json!({"instances": [
            {"id":"remote", "kind":"remote", "url":"http://example.org:8189"},
            {"id":"custom", "kind":"local", "url":"http://localhost:7000"}
        ]});
        assert_eq!(
            discovery_ports(&list, |_| true),
            (8188, vec![8188, 7000, 8180])
        );
        assert_eq!(discovery_ports(&list, |p| p != 8188).0, 8189);
        list["instances"][0] = json!({"kind":"local","url":"http://127.0.0.1:8188"});
        assert_eq!(
            discovery_ports(&list, |p| p != 8189),
            (8190, vec![8188, 7000, 8180])
        );
    }
}
