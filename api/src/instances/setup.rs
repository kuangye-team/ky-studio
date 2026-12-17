use super::{
    Engine, Profile, bootstrap,
    config::{self, COMFY},
    connection, discovery, engine, http_url, loopback,
    registry::lock_error,
    ssh,
};
use crate::jobs::instance_busy as busy;
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::HashMap, fs, io::Write};
use std::{
    io::{Read, Seek, SeekFrom},
    path::{Path as FsPath, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Child;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
};
use url::Url;

#[derive(Default, Clone, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub models: String,
    pub input: String,
    pub output: String,
    pub python: String,
    pub venv: bool,
    pub python_source: String,
    pub torch_source: String,
    pub pip: String,
    pub network: String,
    pub lan: bool,
    pub managed: bool,
    pub auto_start: String,
    pub idle_minutes: u32,
}
impl Settings {
    fn package_indexes(&self, action: &str, cache: &FsPath) -> Vec<&str> {
        let mut indexes = COMFY.pip.indexes(&self.pip);
        // Launch Manager with the last working automatic source, without another speed test.
        if action == "launch"
            && COMFY.pip.sample_for(&self.pip).is_some()
            && let Ok(saved) = fs::read_to_string(cache)
            && let Some(i) = indexes.iter().position(|&source| source == saved)
        {
            indexes.swap(0, i);
        }
        indexes
    }

    pub(super) fn validate(&self, p: &Profile) -> Result<()> {
        if p.directory.is_empty()
            || p.kind == "remote"
                && (p.ssh.is_none()
                    || !loopback(&http_url(&p.url)?)
                    || !matches!(self.auto_start.as_str(), "" | "manual")
                    || self.idle_minutes != 0)
            || !matches!(
                self.network.as_str(),
                "" | "keep" | "offline" | "public" | "private" | "personal_cloud"
            )
            || !config::valid_source(&COMFY.pip.sources, &self.pip)
            || !config::valid_source(&COMFY.python.sources, &self.python_source)
            || !config::valid_source(&COMFY.torch.sources, &self.torch_source)
            || !matches!(
                self.auto_start.as_str(),
                "" | "manual" | "open" | "generate"
            )
            || self.idle_minutes > 1440
            || self.lan && p.kind != "local"
        {
            return Err(Error::invalid(
                "Check the startup settings and installation folder.",
            ));
        }
        for path in [
            &p.directory,
            &self.models,
            &self.input,
            &self.output,
            &self.python,
        ] {
            if !path.is_empty()
                && (path.len() > 4096
                    || path.chars().any(char::is_control)
                    || if p.kind == "remote" {
                        !path.starts_with('/')
                    } else {
                        !FsPath::new(path).is_absolute()
                    })
            {
                return Err(Error::invalid("Choose an absolute installation folder."));
            }
        }
        if engine::split_args(&p.launch_args)?.iter().any(|s| {
            matches!(
                s.split('=').next(),
                Some(
                    "--models-directory"
                        | "--input-directory"
                        | "--output-directory"
                        | "--base-directory"
                        | "--user-directory"
                )
            )
        }) {
            return Err(Error::invalid(
                "Use the folder settings to change data locations.",
            ));
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Activity {
    pub kind: String,
    pub source: String,
    pub downloaded: u64,
    pub total: u64,
    package: String,
}

impl Activity {
    pub fn new(kind: &str, url: &str) -> Self {
        Self {
            kind: kind.into(),
            source: Url::parse(url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_default(),
            ..Default::default()
        }
    }

    // Keep raw download counters out of the log. Only show package names, never signed URLs.
    fn pip_line(&mut self, line: &str) -> bool {
        let line = line.trim();
        if let Some((bytes, total)) = line
            .strip_prefix("Progress ")
            .and_then(|s| s.split_once(" of "))
            && let (Ok(bytes), Ok(total)) = (bytes.parse(), total.parse())
        {
            self.kind = "download".into();
            self.downloaded = bytes;
            self.total = total;
            return true;
        }
        let (kind, name) = if let Some(s) = line.strip_prefix("Downloading ") {
            ("download", s)
        } else if let Some(s) = line.strip_prefix("Collecting ") {
            ("resolve", s)
        } else if line.starts_with("Installing collected packages:") {
            ("install", "")
        } else if let Some(s) = line.strip_prefix("Using cached ") {
            ("cached", s)
        } else {
            return false;
        };
        self.kind = kind.into();
        let file = name
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .rsplit('/')
            .next()
            .unwrap_or_default();
        self.package = file
            .split_once(".whl")
            .map_or(file, |(name, _)| name.split('-').next().unwrap_or_default())
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .take(64)
            .collect();
        self.downloaded = 0;
        self.total = 0;
        false
    }
}

#[derive(Serialize, Default, Clone)]
pub(super) struct Progress {
    pub state: String,
    pub stage: String,
    pub installation: bool,
    pub activity: Activity,
    pub plugin: String,
    pub error: String,
    pub checks: Value,
    pub free: Option<u64>,
    pub paused: bool,
    pub waiting: bool,
    pub cancel: bool,
}
impl Progress {
    fn enter(&mut self, stage: &str) {
        self.stage = stage.into();
        self.plugin.clear();
        self.activity = Activity::default();
    }
    pub fn busy(&self) -> bool {
        matches!(self.state.as_str(), "install" | "check")
    }
}
impl Engine {
    pub(super) fn python(&self, dir: &FsPath) -> PathBuf {
        if let Some(set) = &self.profile.setup {
            if set.venv {
                return discovery::venv(&dir.join(".venv"));
            }
            if !set.python.is_empty() {
                return PathBuf::from(&set.python);
            }
            if let Ok(path) = fs::read_to_string(self.data.join(format!("python-{}", self.id))) {
                return PathBuf::from(path);
            }
        }
        engine::python(dir)
    }
    fn package_index(&self) -> PathBuf {
        self.data.join(format!("package-index-{}", self.id))
    }
    pub(super) fn log(&self) -> PathBuf {
        self.data.join(format!("comfyui-{}.log", self.id))
    }
    pub(super) fn host_access(&self) -> bool {
        self.profile.setup.is_some() && (self.directory().is_some() || self.profile.ssh.is_some())
    }
    async fn interpreter(&self, action: &str, set: &Settings) -> Result<PathBuf> {
        let Some(dir) = self.directory() else {
            return Ok("python3".into());
        };
        let py = self.python(&dir);
        if (action != "install" || set.venv || set.python_source.is_empty())
            && py.is_file()
            && discovery::version(&py).await.is_some()
        {
            return Ok(py);
        }
        if !set.python.is_empty() {
            if discovery::version(FsPath::new(&set.python)).await.is_none() {
                return Err(Error::invalid(COMFY.python.required_message()));
            }
            return Ok(set.python.clone().into());
        }
        if action == "install"
            && (!set.python_source.is_empty()
                || (set.managed && set.venv && COMFY.python.local_archive().is_some()))
        {
            return bootstrap::install(self, &set.python_source).await;
        }
        let dirs = if set.venv {
            discovery::known_dirs()
        } else {
            vec![]
        };
        for py in discovery::candidates(&dirs) {
            if discovery::version(&py).await.is_some() {
                return Ok(py);
            }
        }
        if action == "install" {
            return bootstrap::install(self, "auto").await;
        }
        Err(Error::invalid(
            "Install Python or choose an existing environment.",
        ))
    }
    pub(super) async fn host_process(&self, action: &str, args: Vec<String>) -> Result<Child> {
        let defaults = Settings::default();
        let set = self.profile.setup.as_ref().unwrap_or(&defaults);
        let indexes = set.package_indexes(action, &self.package_index());
        let python = if self.profile.setup.is_none() && action == "launch" {
            self.python(
                &self
                    .directory()
                    .ok_or_else(|| Error::conflict("Choose an installation folder."))?,
            )
        } else {
            self.interpreter(action, set).await?
        };
        if action == "install" && self.directory().is_some() && !set.venv {
            fs::write(
                self.data.join(format!("python-{}", self.id)),
                python.to_string_lossy().as_bytes(),
            )?;
        }
        let mut settings = serde_json::to_value(set)?;
        settings["indexes"] = json!(indexes);
        settings["plugins"] = json!(COMFY.plugins);
        if action == "install" {
            settings["comfyui"] = json!(COMFY.comfyui);
            settings["torch"] = json!(COMFY.torch);
            settings["pip_sample"] = json!(COMFY.pip.sample_for(&set.pip));
            if self.profile.ssh.is_some() && set.managed && set.venv && set.python.is_empty() {
                let builds: HashMap<_, _> = COMFY
                    .python
                    .archives
                    .iter()
                    .map(|(platform, archive)| {
                        (platform, COMFY.python.build(archive, &set.python_source))
                    })
                    .collect();
                settings["standalone"] = json!(builds);
            }
        }
        if !set.venv && self.directory().is_some() && python.is_absolute() {
            settings["python"] = json!(python);
        }
        let tmp = tempfile::tempdir()?;
        let runner = if self.profile.ssh.is_some() {
            "import json,sys;print('!',end='',flush=True);exec(json.loads(sys.stdin.readline()))"
        } else {
            "import json,sys;exec(json.loads(sys.stdin.readline()))"
        };
        let mut cmd = if let Some(ssh) = &self.profile.ssh {
            let mut cmd = ssh::command(ssh, self.secret.as_deref(), &self.data, tmp.path())?;
            let args = ssh::python(&self.profile, &["-I", "-u", "-c", runner]);
            cmd.arg("--")
                .arg(&ssh.host)
                .arg(shlex::try_join(args.iter().map(String::as_str)).unwrap());
            cmd
        } else {
            let mut cmd = Command::new(&python);
            cmd.args(["-I", "-u", "-c", runner]);
            cmd
        };
        let log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.log())?;
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(if action == "launch" && self.profile.ssh.is_none() {
                Stdio::from(log.try_clone()?)
            } else {
                Stdio::piped()
            })
            .stderr(log)
            .kill_on_drop(true)
            .spawn()?;
        if self.profile.ssh.is_some() {
            let ready = tokio::time::timeout(
                Duration::from_secs(14),
                child.stdout.as_mut().unwrap().read_u8(),
            )
            .await;
            if !matches!(ready, Ok(Ok(b'!'))) {
                return Err(Error::conflict(
                    "Check SSH sign-in and make sure Python 3 is installed on the server.",
                ));
            }
        }
        drop(tmp);
        let request = json!({
            "root": self.directory().unwrap_or_else(|| PathBuf::from(&self.profile.directory)),
            "settings": settings,
            "remote": self.profile.ssh.is_some(),
            "port": http_url(&self.profile.url)?.port_or_known_default(),
            "action": action,
            "args": args,
        });
        let data = host_input(request)?;
        child.stdin.as_mut().unwrap().write_all(&data).await?;
        Ok(child)
    }
}
pub(super) fn host_input(request: Value) -> Result<Vec<u8>> {
    Ok(format!(
        "{}\n{}\n",
        serde_json::to_string(include_str!("environment.py"))?,
        request
    )
    .into_bytes())
}

fn pending_setup(s: &AppState, id: &str) -> PathBuf {
    s.config.data_dir.join(format!("setup-{id}.pending"))
}

async fn perform(s: &AppState, e: &Engine, action: &str) -> Result<()> {
    let _lock = e.live.lifecycle.lock().await;
    let online = e.stats().await.is_some();
    let installing = action == "install";
    if installing && (online || engine::managed(&e.live).await? || busy(&s.db()?, &e.id)?) {
        return Err(Error::conflict(
            "Stop the service before installing or repairing it.",
        ));
    }
    if !e.host_access() {
        if installing {
            return Err(Error::invalid("Choose an installation folder."));
        }
        let studio = e.read("studio-manager/media/input/root").await.is_some();
        e.live.setup.lock().unwrap().checks = json!({"connection":online,"studio":studio});
        return Ok(());
    }
    if installing {
        fs::write(pending_setup(s, &e.id), b"install")?;
    }
    let mut child = e.host_process(action, vec![]).await?;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(e.log())?;
    while let Some(line) = lines.next_line().await? {
        if let Some(data) = line.strip_prefix("@studio ") {
            let v: Value = serde_json::from_str(data)?;
            if let Some(error) = v["error"].as_str() {
                return Err(Error::conflict(error));
            }
            if let Some(index) = v["package_index"].as_str() {
                if installing && COMFY.pip.sources.iter().any(|s| s.url == index) {
                    let _ = fs::write(e.package_index(), index);
                }
            } else if let Some(plugin) = v["plugin"].as_str() {
                let mut p = e.live.setup.lock().unwrap();
                p.plugin = plugin.into();
                p.activity = Activity::default();
            } else if let Some(activity) = v.get("activity") {
                e.live.setup.lock().unwrap().activity = serde_json::from_value(activity.clone())?;
            } else if let Some(stage) = v["stage"].as_str() {
                enter_stage(e, stage).await?;
                child
                    .stdin
                    .as_mut()
                    .unwrap()
                    .write_all(b"continue\n")
                    .await?;
            } else if v["checks"].is_object() {
                let mut progress = e.live.setup.lock().unwrap();
                progress.checks = v["checks"].clone();
                progress.checks["connection"] = json!(online);
                if online {
                    progress.checks["port"] = json!(true);
                }
                progress.free = v["free"].as_u64();
            }
        } else if !e.live.setup.lock().unwrap().activity.pip_line(&line) {
            writeln!(log, "{line}")?;
        }
    }
    if !child.wait().await?.success() {
        return Err(Error::conflict(
            "Setup stopped. Check the log and retry this step.",
        ));
    }
    Ok(())
}
async fn enter_stage(e: &Engine, stage: &str) -> Result<()> {
    loop {
        {
            let mut p = e.live.setup.lock().unwrap();
            if p.cancel {
                return Err(Error::conflict("Installation cancelled."));
            }
            p.waiting = p.paused;
            if !p.waiting {
                p.enter(stage);
                return Ok(());
            }
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
}
async fn run(
    State(s): State<AppState>,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<Progress>> {
    let e = connection(&s, Some(&id), false).await?;
    let response = {
        let mut p = e.live.setup.lock().unwrap();
        if p.busy() {
            match action.as_str() {
                _ if p.stage == "start" || p.state == "check" => return Err(lock_error()),
                "pause" => p.paused = true,
                "resume" => p.paused = false,
                "cancel" => p.cancel = true,
                _ => return Err(lock_error()),
            }
            s.events.setup_changed(&id);
            return Ok(Json(p.clone()));
        }
        if !matches!(action.as_str(), "install" | "check") {
            return Err(lock_error());
        }
        *p = Progress {
            state: action.clone(),
            installation: action == "install",
            stage: "python".into(),
            ..Default::default()
        };
        p.clone()
    };
    let installing = response.installation;
    e.live.probes.invalidate();
    s.events.setup_changed(&id);
    s.events.status_changed(&id);
    tokio::spawn(async move {
        let result: Result<()> = async {
            perform(&s, &e, &action).await?;
            if installing && e.profile.kind == "local" {
                enter_stage(&e, "start").await?;
                engine::start_and_wait(&e).await?;
            }
            Ok(())
        }
        .await;
        let mut p = e.live.setup.lock().unwrap();
        p.waiting = false;
        if installing && (result.is_ok() || p.cancel) {
            let _ = fs::remove_file(pending_setup(&s, &e.id));
        }
        p.state = if p.cancel {
            "cancelled"
        } else if result.is_ok() {
            "done"
        } else {
            "failed"
        }
        .into();
        if let Err(err) = result {
            p.error = json_str(&err.1).into();
        }
        e.live.probes.invalidate();
        s.events.setup_changed(&id);
        s.events.status_changed(&id);
    });
    Ok(Json(response))
}
pub(crate) async fn setup_snapshot(s: &AppState, id: &str) -> Result<Value> {
    let (id, live) = connection::resolve(s, Some(id))?;
    let mut p = live.setup.lock().unwrap().clone();
    if p.state.is_empty() && pending_setup(s, &id).is_file() {
        p.state = "interrupted".into();
        p.error = "Installation was interrupted. Choose Install or repair to continue.".into();
    }
    Ok(serde_json::to_value(p)?)
}
async fn progress(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    setup_snapshot(&s, &id).await.map(Json)
}
async fn log(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    let e = connection(&s, Some(&id), true).await?;
    let mut text = Vec::new();
    if e.log().exists() {
        let mut file = fs::File::open(e.log())?;
        file.seek(SeekFrom::Start(
            file.metadata()?.len().saturating_sub(32768),
        ))?;
        file.take(32768).read_to_end(&mut text)?;
    }
    Ok(Json(json!({"text":String::from_utf8_lossy(&text)})))
}
pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/instances/{id}/setup", get(progress))
        .route("/api/instances/{id}/setup/{action}", post(run))
        .route("/api/instances/{id}/log", get(log))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_source_is_first_with_all_backups_and_ignores_the_launch_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("index");
        let settings = Settings {
            pip: "huawei".into(),
            ..Default::default()
        };
        let selected = COMFY
            .pip
            .sources
            .iter()
            .find(|s| s.id == settings.pip)
            .unwrap();
        let indexes = settings.package_indexes("install", &cache);
        assert_eq!(indexes[0], selected.url);
        assert_eq!(indexes.len(), COMFY.pip.sources.len());
        assert!(
            COMFY
                .pip
                .sources
                .iter()
                .all(|s| indexes.contains(&s.url.as_str()))
        );
        fs::write(&cache, indexes[1]).unwrap();
        assert_eq!(settings.package_indexes("launch", &cache)[0], selected.url);
    }

    #[test]
    fn launch_reuses_only_an_allowed_automatic_package_source() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("index");
        let mut settings = Settings::default();
        let sources = &COMFY.pip.sources;
        fs::write(&cache, &sources[1].url).unwrap();
        assert_eq!(
            settings.package_indexes("launch", &cache)[0],
            sources[1].url
        );
        assert_eq!(
            settings.package_indexes("install", &cache)[0],
            sources[0].url
        );
        settings.pip = "auto".into();
        fs::write(&cache, "https://unlisted.invalid/").unwrap();
        assert_eq!(
            settings.package_indexes("launch", &cache)[0],
            sources[0].url
        );
    }

    #[test]
    fn package_progress_keeps_source_and_resets_between_steps() {
        let mut p = Progress::default();
        p.enter("torch");
        p.activity = Activity::new("resolve", "https://mirror.nju.edu.cn/pytorch/whl/cu128");
        let a = &mut p.activity;
        assert!(!a.pip_line(
            "  Downloading https://example.org/files/torch-2.10.0.whl?token=secret (750 MB)"
        ));
        assert!(a.pip_line("Progress 131072 of 750000000"));
        assert_eq!(a.source, "mirror.nju.edu.cn");
        assert_eq!(a.package, "torch");
        assert_eq!(a.downloaded, 131072);
        assert_eq!(a.total, 750000000);
        assert!(!a.pip_line("Collecting typing-extensions>=4.10.0"));
        assert_eq!(a.package, "typing-extensions");
        assert_eq!(a.downloaded, 0);
        a.pip_line("Installing collected packages: torch");
        assert_eq!(a.kind, "install");
        assert!(a.package.is_empty());
        p.enter("packages");
        assert!(p.activity.source.is_empty());
    }
}
