use super::plugins;
use super::{
    Live, Profile, connection, http_url,
    registry::{listed, lock_error},
    ssh,
};
use crate::jobs::instance_busy as busy;
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
};
use axum::extract::Query;
use axum::http::StatusCode;
use axum::{Json, Router, extract::State, routing::post};
use reqwest::{Client, Method, RequestBuilder};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use std::{
    path::{Path as FsPath, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;
use tokio::sync::{Mutex as AsyncMutex, OwnedRwLockReadGuard};
pub struct Engine {
    pub id: String,
    pub profile: Profile,
    pub data: PathBuf,
    pub(super) secret: Option<String>,
    pub live: Arc<Live>,
    _guard: Option<OwnedRwLockReadGuard<()>>,
    pub(super) transport: Arc<Transport>,
}
pub(super) struct Transport {
    http: Client,
    pub(super) bridge: AsyncMutex<Option<ssh::Bridge>>,
}
impl Transport {
    pub fn new() -> Result<Self> {
        Ok(Self {
            http: client().build()?,
            bridge: AsyncMutex::new(None),
        })
    }
}
pub fn client() -> reqwest::ClientBuilder {
    Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
}
pub async fn managed(l: &Live) -> Result<bool> {
    let mut process = l.process.lock().await;
    if let Some(c) = process.as_mut() {
        if c.try_wait()?.is_none() {
            return Ok(true);
        }
        *process = None;
        *l.last_error.lock().unwrap() = Some("The engine stopped. Check its startup log.".into());
    }
    Ok(false)
}
impl Engine {
    pub(super) fn new(
        id: String,
        p: Profile,
        secret: Option<String>,
        live: Arc<Live>,
        guard: Option<OwnedRwLockReadGuard<()>>,
        data: PathBuf,
        transport: Arc<Transport>,
    ) -> Self {
        Self {
            id,
            profile: p,
            secret,
            live,
            _guard: guard,
            data,
            transport,
        }
    }
    pub fn directory(&self) -> Option<PathBuf> {
        if self.profile.kind != "local" || self.profile.directory.is_empty() {
            return None;
        }
        let raw = &self.profile.directory;
        let path = if let Some(p) = raw.strip_prefix("~/") {
            PathBuf::from(std::env::var_os("HOME")?).join(p)
        } else {
            PathBuf::from(raw)
        };
        std::path::absolute(path).ok()
    }
    fn require_local_control(&self) -> Result<()> {
        if self.profile.kind != "local" {
            return Err(Error::conflict(
                "Start or stop ComfyUI on the remote server.",
            ));
        }
        Ok(())
    }
    pub(super) fn launch_args(&self) -> Result<Vec<String>> {
        let u = http_url(&self.profile.url)?;
        let mut args = vec![
            "--listen".into(),
            u.host_str().unwrap().trim_matches(['[', ']']).into(),
            "--port".into(),
            u.port_or_known_default().unwrap().to_string(),
        ];
        // Keep the bundled installation's storage paths when startup settings are saved.
        // Explicit folder choices below take precedence over the image defaults.
        let bundled = self.id == "default"
            && std::env::var("COMFYUI_DIR")
                .is_ok_and(|dir| !dir.is_empty() && dir == self.profile.directory);
        if bundled || (self.profile.setup.is_none() && self.profile.launch_args.trim().is_empty()) {
            args.extend(split_args(
                &std::env::var("COMFYUI_ARGS").unwrap_or_default(),
            )?);
        }
        if let Some(set) = &self.profile.setup {
            if set.lan {
                args[1] = "0.0.0.0".into();
            }
            for (flag, folder) in [
                ("models", &set.models),
                ("input", &set.input),
                ("output", &set.output),
            ] {
                if !folder.is_empty() {
                    args.extend([format!("--{flag}-directory"), folder.clone()]);
                }
            }
        }
        args.extend(split_args(&self.profile.launch_args)?);
        Ok(args)
    }
    pub async fn request(&self, m: Method, path: &str) -> Result<RequestBuilder> {
        let client = if let Some(settings) = &self.profile.ssh {
            let mut saved = self.transport.bridge.lock().await;
            if !saved.as_mut().is_some_and(|bridge| bridge.running()) {
                saved.take();
                *saved = Some(
                    ssh::connect(
                        settings,
                        self.secret.as_deref(),
                        &self.data,
                        &http_url(&self.profile.url)?,
                    )
                    .await?,
                );
            }
            saved.as_ref().unwrap().client.clone()
        } else {
            self.transport.http.clone()
        };
        Ok(client.request(m, format!("{}/{}", self.profile.url, path)))
    }
    pub async fn read(&self, path: &str) -> Option<Value> {
        self.request(Method::GET, path)
            .await
            .ok()?
            .timeout(Duration::from_secs(6))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()
    }
    pub async fn stats(&self) -> Option<Value> {
        self.read("system_stats")
            .await
            .filter(|v| v["system"].is_object())
    }
    pub(super) async fn studio_info(&self) -> Value {
        tokio::time::timeout(Duration::from_secs(4), self.read("studio-manager/instance"))
            .await
            .ok()
            .flatten()
            .unwrap_or_default()
    }
    pub(super) fn scene(s: &AppState, info: &Value) -> Option<String> {
        let scene = info["scene"].as_str()?;
        s.catalog.scene(scene).ok()?;
        Some(scene.to_owned())
    }
    pub async fn call(&self, m: Method, path: &str, body: Option<&Value>) -> Result<Value> {
        let mut req = self.request(m, path).await?;
        if let Some(v) = body {
            req = req.json(v);
        }
        super::engine::reply(req.send().await?).await
    }
    async fn status(&self) -> Result<Value> {
        let stats = self.stats().await;
        let manager = self.profile.kind == "remote"
            && stats.is_some()
            && plugins::manager_prefix(self).await.is_some();
        self.describe(stats.as_ref(), manager).await
    }
    pub(super) async fn describe(&self, stats: Option<&Value>, manager: bool) -> Result<Value> {
        let local = self.profile.kind == "local";
        let managed = local && managed(&self.live).await?;
        let installed = self
            .directory()
            .is_some_and(|d| d.join("main.py").is_file());
        let last_error = self.live.last_error.lock().unwrap().clone();
        let (status, msg) = if stats.is_some() {
            (
                "running",
                if managed {
                    "The engine is ready."
                } else {
                    "Connected to the running engine."
                },
            )
        } else if managed {
            ("starting", "The engine is starting.")
        } else if self.profile.ssh.is_some() {
            (
                "error",
                if self.transport.bridge.lock().await.is_none() {
                    "SSH connection failed. Check the address, username, and sign-in settings."
                } else {
                    "Signed in to the server, but could not reach ComfyUI. Check the service address and whether ComfyUI is running."
                },
            )
        } else if let Some(reason) = last_error.as_deref() {
            ("error", reason)
        } else {
            (
                if local { "stopped" } else { "error" },
                if installed {
                    "Start the engine to begin creating."
                } else {
                    "Could not connect to the instance. Check the service address and whether it is running."
                },
            )
        };
        let can_restart =
            stats.is_some() && !self.live.setup.lock().unwrap().busy() && (local || manager);
        let device = stats.map(|v| &v["devices"][0]);
        let gpu = device.filter(|d| d["type"] != "cpu");
        Ok(json!({
            "vram_total": gpu.and_then(|d| d["vram_total"].as_u64()),
            "vram_free": gpu.and_then(|d| d["vram_free"].as_u64()),
            "instance_id": self.id,
            "name": self.profile.name,
            "status": status,
            "message": msg,
            "url": self.profile.url,
            "managed": managed,
            "can_start": installed && !managed && stats.is_none() && !self.live.setup.lock().unwrap().busy(),
            "can_stop": managed,
            "can_restart": can_restart,
            "device": device.map(|d| &d["name"]),
        }))
    }
}
pub async fn reply(response: reqwest::Response) -> Result<Value> {
    let status = response.status();
    let v = response.json::<Value>().await.unwrap_or_default();
    if !status.is_success() {
        return Err(Error::new(
            if status.is_client_error() || status.is_server_error() {
                status
            } else {
                StatusCode::BAD_GATEWAY
            },
            v["error"]
                .as_str()
                .unwrap_or("The instance could not complete the action."),
        ));
    }
    if !v.is_object() {
        return Err(Error::upstream(
            "The instance did not confirm the action. Try again.",
        ));
    }
    Ok(v)
}
pub(super) fn split_args(value: &str) -> Result<Vec<String>> {
    shlex::split(value)
        .ok_or_else(|| Error::invalid("Check the quotes in the launch arguments before saving."))
}
pub(super) fn option<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter().enumerate().rev().find_map(|(i, arg)| {
        if arg == flag {
            args.get(i + 1).map(String::as_str)
        } else {
            arg.strip_prefix(flag)?.strip_prefix('=')
        }
    })
}
pub(super) fn python(dir: &FsPath) -> PathBuf {
    if let Some(p) = std::env::var_os("COMFYUI_PYTHON").filter(|s| !s.is_empty()) {
        return p.into();
    }
    for path in [
        ".venv/bin/python",
        "venv/bin/python",
        ".venv/Scripts/python.exe",
        "venv/Scripts/python.exe",
        "../python_embeded/python.exe",
    ] {
        let p = dir.join(path);
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("python3")
}
#[derive(Deserialize)]
struct Target {
    instance_id: Option<String>,
}
async fn start(State(s): State<AppState>, Query(q): Query<Target>) -> Result<Json<Value>> {
    let e = connection(&s, q.instance_id.as_deref(), false).await?;
    if e.live.setup.lock().unwrap().busy() {
        return Err(lock_error());
    }
    let result = launch(&e).await?;
    s.events.status_changed(&e.id);
    Ok(Json(result))
}
pub(super) async fn launch(e: &Engine) -> Result<Value> {
    let _lock = e.live.lifecycle.lock().await;
    let status = launch_locked(e).await;
    e.live.probes.invalidate();
    status
}

async fn launch_locked(e: &Engine) -> Result<Value> {
    e.require_local_control()?;
    if e.stats().await.is_some() || managed(&e.live).await? {
        return e.status().await;
    }
    let args = e.launch_args()?;
    if !e.host_access()
        && !e
            .directory()
            .is_some_and(|dir| dir.join("main.py").is_file())
    {
        return Err(Error::conflict(
            "Start ComfyUI on the engine host, or set its installation folder in the workspace.",
        ));
    }
    // Manager scans custom_nodes on startup, even on a fresh data volume.
    if let Some(base) = option(&args, "--base-directory")
        && let Some(root) = e.directory()
    {
        std::fs::create_dir_all(root.join(base).join("custom_nodes"))?;
    }
    let child = e.host_process("launch", args).await?;
    *e.live.process.lock().await = Some(child);
    *e.live.idle_since.lock().unwrap() = None;
    *e.live.last_error.lock().unwrap() = None;
    e.status().await
}
pub(crate) async fn ensure(e: &Engine) -> Result<()> {
    if e.profile.kind != "local"
        || !e
            .profile
            .setup
            .as_ref()
            .is_some_and(|v| v.auto_start == "generate")
        || e.stats().await.is_some()
    {
        return Ok(());
    }
    if e.live.setup.lock().unwrap().busy() {
        return Err(lock_error());
    }
    start_and_wait(e).await
}
pub(super) async fn start_and_wait(e: &Engine) -> Result<()> {
    launch(e).await?;
    for _ in 0..180 {
        if e.stats().await.is_some() {
            return Ok(());
        }
        if !managed(&e.live).await? {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    if managed(&e.live).await? {
        return Err(Error::unavailable(
            "Startup is taking longer than expected. Check the log.",
        ));
    }
    Err(Error::unavailable(
        "The engine stopped. Check its startup log.",
    ))
}
async fn stop(State(s): State<AppState>, Query(q): Query<Target>) -> Result<Json<Value>> {
    let e = connection(&s, q.instance_id.as_deref(), false).await?;
    halt(&s, &e).await?;
    Ok(Json(e.status().await?))
}
async fn halt(s: &AppState, e: &Engine) -> Result<()> {
    e.require_local_control()?;
    let _lock = e.live.lifecycle.lock().await;
    if busy(&s.db()?, &e.id)?
        || e.read("queue").await.is_some_and(|q| {
            !array(&q["queue_running"]).is_empty() || !array(&q["queue_pending"]).is_empty()
        })
    {
        return Err(Error::conflict(
            "Wait for the current jobs to finish before stopping.",
        ));
    }
    let result = stop_managed(e).await;
    e.live.probes.invalidate();
    s.events.status_changed(&e.id);
    result
}

async fn stop_managed(e: &Engine) -> Result<()> {
    let mut p = e.live.process.lock().await;
    let mut child = p
        .take()
        .ok_or_else(|| Error::conflict("Stop this engine from the application that started it."))?;
    if cfg!(windows) {
        child.stdin.take();
        let _ = tokio::time::timeout(Duration::from_secs(18), child.wait()).await;
    }
    terminate(&mut child).await?;
    *e.live.last_error.lock().unwrap() = None;
    Ok(())
}
async fn restart(State(s): State<AppState>, Query(q): Query<Target>) -> Result<Json<Value>> {
    let e = connection(&s, q.instance_id.as_deref(), false).await?;
    let _lock = e.live.lifecycle.try_lock().map_err(|_| lock_error())?;
    let result = restart_locked(&s, &e).await;
    e.live.probes.invalidate();
    s.events.status_changed(&e.id);
    result.map(Json)
}

async fn restart_locked(s: &AppState, e: &Engine) -> Result<Value> {
    if e.live.setup.lock().unwrap().busy() || busy(&s.db()?, &e.id)? {
        return Err(lock_error());
    }
    if e.stats().await.is_none() {
        return Err(Error::conflict("Start the instance before restarting it."));
    }
    let local = e.profile.kind == "local";
    let owned = local && managed(&e.live).await?;
    let manager = if owned {
        None
    } else {
        plugins::manager_prefix(e).await
    };
    if !local && manager.is_none() {
        return Err(Error::conflict(
            "Enable ComfyUI-Manager to restart this remote instance.",
        ));
    }
    let queue = e.read("queue").await;
    if !queue.is_some_and(|q| {
        ["queue_running", "queue_pending"]
            .iter()
            .all(|&k| q[k].as_array().is_some_and(Vec::is_empty))
    }) {
        return Err(Error::conflict(
            "Check that the queue is empty before restarting.",
        ));
    }
    if let Some(prefix) = manager {
        return restart_with_manager(e, prefix).await;
    }
    // Validate the saved launch arguments before stopping a working instance.
    e.launch_args()?;
    if owned {
        stop_managed(e).await?;
    } else {
        // An external launcher owns this local service. Never stop a process by port alone.
        let error = || {
            Error::conflict(
                "Could not verify the local service. Restart it from the app that started it.",
            )
        };
        let dir = e.directory().ok_or_else(error)?;
        let port = http_url(&e.profile.url)?.port_or_known_default().unwrap();
        let status = Command::new(e.python(&dir))
            .args(["-I", "-c", include_str!("stop_local.py")])
            .arg(dir)
            .arg(port.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status()
            .await
            .map_err(|_| error())?;
        if !status.success() {
            return Err(error());
        }
    }
    launch_locked(e).await
}

async fn restart_with_manager(e: &Engine, prefix: &str) -> Result<Value> {
    let response = e
        .request(Method::POST, &format!("{prefix}manager/reboot"))
        .await?
        .json(&json!({}))
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    // Manager normally replaces its own process, closing the HTTP connection mid-request.
    // Never retry a reboot. Confirm a disconnect by observing the service go down and return.
    let acknowledged = match response {
        Ok(r) if r.status().is_success() => true,
        Ok(r) if r.status().is_client_error() => {
            return Err(Error::conflict(
                "ComfyUI-Manager declined the restart. Restart ComfyUI on the server.",
            ));
        }
        Err(err) if err.is_connect() => return Err(err.into()),
        _ => false,
    };
    let start = tokio::time::Instant::now();
    let mut offline = false;
    loop {
        if e.stats().await.is_none() {
            offline = true;
        } else if offline || acknowledged && start.elapsed() >= Duration::from_secs(1) {
            return e.status().await;
        } else if start.elapsed() >= Duration::from_secs(6) {
            return Err(Error::upstream(
                "Could not confirm the restart. Check the instance status.",
            ));
        }
        if start.elapsed() >= Duration::from_secs(180) {
            return Err(Error::unavailable(
                "Startup is taking longer than expected. Check the log.",
            ));
        }
        tokio::time::sleep(Duration::from_millis(if offline { 1000 } else { 300 })).await;
    }
}

pub(crate) async fn automatic(s: &AppState, initial: bool) -> Result<()> {
    let list = listed(&s.db()?)?;
    for item in array(&list["instances"]) {
        if item["kind"] != "local" {
            continue;
        }
        let id = json_str(&item["id"]);
        let idle = item["setup"]["idle_minutes"].as_u64().unwrap_or(0);
        let start =
            initial && item["id"] == list["active_id"] && item["setup"]["auto_start"] == "open";
        if !start && idle == 0 {
            continue;
        }
        let e = connection(s, Some(id), false).await?;
        if start {
            let _ = launch(&e).await;
            continue;
        }
        if !managed(&e.live).await? {
            continue;
        }
        let empty = !busy(&s.db()?, id)?
            && e.read("queue").await.is_some_and(|q| {
                ["queue_running", "queue_pending"]
                    .iter()
                    .all(|&k| q[k].as_array().is_some_and(Vec::is_empty))
            });
        let expired = {
            let mut since = e.live.idle_since.lock().unwrap();
            if empty {
                since
                    .get_or_insert_with(std::time::Instant::now)
                    .elapsed()
                    .as_secs()
                    >= idle * 60
            } else {
                *since = None;
                false
            }
        };
        if expired {
            let _ = halt(s, &e).await;
        }
    }
    Ok(())
}
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/engine/start", post(start))
        .route("/api/engine/stop", post(stop))
        .route("/api/engine/restart", post(restart))
}

pub(super) async fn terminate(child: &mut tokio::process::Child) -> Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        use nix::sys::signal::{Signal, kill};
        use nix::unistd::Pid;
        if kill(Pid::from_raw(pid as i32), Signal::SIGTERM).is_ok()
            && tokio::time::timeout(Duration::from_secs(10), child.wait())
                .await
                .is_ok()
        {
            return Ok(());
        }
    }
    child.kill().await?;
    Ok(())
}
