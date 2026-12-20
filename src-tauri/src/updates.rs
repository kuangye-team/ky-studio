use axum::{Json, Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use studio_api::error::{Error, Result};
use tauri::{
    App, AppHandle, Emitter, Manager, Wry,
    menu::{HELP_SUBMENU_ID, MenuItem},
};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};
use tokio::sync::{Mutex as AsyncMutex, RwLock, RwLockReadGuard, RwLockWriteGuard};

pub const PATH: &str = "/api/desktop/update";
const CHECK: &str = "check-update";
const BUSY: &str = "Wait for active tasks to finish before updating.";

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Idle,
    Checking,
    Current,
    Available,
    Downloading,
    Installing,
    Error,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
enum Action {
    Check,
    Install { version: String },
    Auto { enabled: bool },
}

struct Status {
    phase: Phase,
    available: Option<Update>,
    automatic: bool,
    progress: Option<u8>,
    downloaded: u64,
}

impl Status {
    fn confirmed_update(&self, version: &str) -> Result<Update> {
        self.available
            .as_ref()
            .filter(|update| matches!(self.phase, Phase::Available) && update.version == version)
            .cloned()
            .ok_or_else(|| Error::invalid("Check for updates first."))
    }
}

struct Desktop {
    app: AppHandle,
    item: Option<MenuItem<Wry>>,
}

pub struct Updates {
    desktop: Option<Desktop>,
    version: String,
    opt_out: PathBuf,
    status: Mutex<Status>,
    // Only one check or installation may run at a time.
    operation: Arc<AsyncMutex<()>>,
    writes: RwLock<()>,
}

pub fn setup(app: &App) -> tauri::Result<Arc<Updates>> {
    let enabled = app
        .config()
        .plugins
        .0
        .get("updater")
        .is_some_and(|c| c["pubkey"].as_str().is_some_and(|s| !s.trim().is_empty()));
    let item = if let Some(help) = app
        .menu()
        .and_then(|menu| menu.get(HELP_SUBMENU_ID))
        .and_then(|m| m.as_submenu().cloned())
    {
        let item = MenuItem::with_id(app, CHECK, "Check for Updates…", enabled, None::<&str>)?;
        help.append(&item)?;
        Some(item)
    } else {
        None
    };
    let mut updates = Updates::new(
        app.package_info().version.to_string(),
        app.path().app_data_dir()?,
    );
    if enabled {
        updates.desktop = Some(Desktop {
            app: app.handle().clone(),
            item,
        });
    }
    let updates = Arc::new(updates);
    app.on_menu_event(|app, event| {
        if event.id() == CHECK {
            crate::window::show(app);
            let _ = app.emit("desktop-update", "check");
        }
    });
    Ok(updates)
}

impl Updates {
    pub fn new(version: String, data: PathBuf) -> Self {
        let opt_out = data.join("disable-update-checks");
        Self {
            desktop: None,
            version,
            status: Mutex::new(Status {
                phase: Phase::Idle,
                available: None,
                automatic: !opt_out.exists(),
                progress: None,
                downloaded: 0,
            }),
            opt_out,
            operation: Arc::default(),
            writes: RwLock::default(),
        }
    }

    pub fn routes(self: &Arc<Self>) -> Router {
        Router::new()
            .route(
                PATH,
                get(|State(u): State<Arc<Self>>| async move { u.snapshot() }).post(action),
            )
            .with_state(self.clone())
    }

    fn snapshot(&self) -> Json<Value> {
        let status = self.status.lock().unwrap();
        Json(json!({
            "version": self.version,
            "enabled": self.desktop.is_some(),
            "status": status.phase,
            "available_version": status.available.as_ref().map(|u| &u.version),
            "automatic": self.desktop.is_some() && status.automatic,
            "progress": status.progress,
            "downloaded": status.downloaded,
        }))
    }

    fn set_automatic(&self, enabled: bool) -> Result<()> {
        let mut status = self.status.lock().unwrap();
        if enabled != status.automatic {
            if enabled {
                fs::remove_file(&self.opt_out)?;
            } else {
                fs::write(&self.opt_out, [])?;
            }
            status.automatic = enabled;
        }
        Ok(())
    }

    fn phase(&self, phase: Phase) {
        {
            let mut status = self.status.lock().unwrap();
            status.phase = phase;
            status.progress = None;
            status.downloaded = 0;
        }
        if let Some(item) = self.desktop.as_ref().and_then(|host| host.item.as_ref()) {
            let label = match phase {
                Phase::Checking => Some("Checking for Updates…"),
                Phase::Downloading => Some("Downloading Update…"),
                Phase::Installing => Some("Installing Update…"),
                _ => None,
            };
            let _ = item.set_enabled(label.is_none());
            let _ = item.set_text(label.unwrap_or("Check for Updates…"));
        }
    }

    pub fn check_on_startup(self: &Arc<Self>) {
        if self.status.lock().unwrap().automatic {
            drop(self.check());
        }
    }

    fn check(self: &Arc<Self>) -> Option<tauri::async_runtime::JoinHandle<()>> {
        let app = self.desktop.as_ref()?.app.clone();
        let permit = self.operation.clone().try_lock_owned().ok()?;
        let updates = self.clone();
        self.phase(Phase::Checking);
        Some(tauri::async_runtime::spawn(async move {
            let phase = match check_for_update(&app).await {
                Ok(update) => {
                    let available = update.is_some();
                    updates.status.lock().unwrap().available = update;
                    if available {
                        Phase::Available
                    } else {
                        Phase::Current
                    }
                }
                Err(error) => {
                    eprintln!("Could not check for updates: {error}");
                    Phase::Error
                }
            };
            updates.phase(phase);
            drop(permit);
            let _ = app.emit("desktop-update", "changed");
        }))
    }

    pub fn begin_write(&self) -> Option<RwLockReadGuard<'_, ()>> {
        self.writes.try_read().ok()
    }

    pub fn restart_guard(
        &self,
        service: &crate::workspace::Service,
    ) -> Result<RwLockWriteGuard<'_, ()>> {
        let permit = self.writes.try_write().map_err(|_| Error::conflict(BUSY))?;
        if !service.can_restart() {
            return Err(Error::conflict(BUSY));
        }
        Ok(permit)
    }

    fn install(self: &Arc<Self>, version: &str) -> Result<()> {
        let Some(host) = &self.desktop else {
            return Ok(());
        };
        let Ok(permit) = self.operation.clone().try_lock_owned() else {
            return Ok(());
        };
        let app = host.app.clone();
        let update = self.status.lock().unwrap().confirmed_update(version)?;
        drop(self.restart_guard(&app.state())?);
        self.phase(Phase::Downloading);
        let updates = self.clone();
        tauri::async_runtime::spawn(async move {
            let _permit = permit;
            // Observe task failures too. A panic in the downloader must not
            // leave the menu and workspace stuck in the downloading phase.
            let worker = updates.clone();
            let handle = app.clone();
            match tokio::spawn(async move { worker.download_and_restart(&handle, update).await })
                .await
            {
                Ok(Ok(())) => return,
                Ok(Err(error)) => eprintln!("Could not install update: {error}"),
                Err(error) => eprintln!("Update task failed: {error}"),
            }
            updates.phase(Phase::Error);
            let _ = app.emit("desktop-update", "failed");
        });
        Ok(())
    }

    async fn download(&self, update: &Update) -> tauri_plugin_updater::Result<Vec<u8>> {
        // restore_update skips the plugin's check(), which normally installs
        // its rustls provider. Keep any provider already set by the host.
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            #[allow(deprecated)] // Use the same ring backend as tauri-plugin-updater.
            let _ = rustls::crypto::ring::default_provider().install_default();
        }
        update
            .download(
                |size, total| {
                    let mut status = self.status.lock().unwrap();
                    let first = status.downloaded == 0;
                    status.downloaded += size as u64;
                    status.progress = total
                        .filter(|n| *n > 0)
                        .map(|n| (status.downloaded * 100 / n).min(100) as u8);
                    drop(status);
                    if first && let Some(host) = &self.desktop {
                        let _ = host.app.emit("desktop-update", "changed");
                    }
                },
                || {},
            )
            .await
    }

    async fn download_and_restart(
        &self,
        app: &AppHandle,
        update: Update,
    ) -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let bytes = self.download(&update).await?;
        // Work may have started while downloading. Recheck and hold the gate until restart.
        let Ok(_permit) = self.restart_guard(&app.state()) else {
            self.phase(Phase::Available);
            let _ = app.emit("desktop-update", "busy");
            return Ok(());
        };
        self.phase(Phase::Installing);
        let _ = app.emit("desktop-update", "changed");
        tokio::task::spawn_blocking(move || update.install(bytes)).await??;
        app.restart();
    }
}

async fn check_for_update(
    app: &AppHandle,
) -> std::result::Result<Option<Update>, Box<dyn std::error::Error + Send + Sync>> {
    let state = app
        .try_state::<crate::workspace::Service>()
        .and_then(|service| service.app_state())
        .ok_or("Workspace unavailable")?;
    let urls = &state.config.latest_json_urls;
    if urls.iter().any(|url| url.scheme() != "https") {
        return Err("Desktop updates require HTTPS.".into());
    }
    let handle = app.clone();
    let updater = app
        .updater_builder()
        .endpoints(urls.clone())?
        .configure_client(|client| {
            client
                .https_only(true)
                .connect_timeout(Duration::from_secs(6))
                .read_timeout(Duration::from_secs(15))
        })
        .on_before_exit(move || {
            crate::workspace::shutdown(&handle);
            handle.cleanup_before_exit();
        })
        .build()?;
    Ok(select_update(&state, &updater).await?)
}

async fn select_update(state: &studio_api::AppState, updater: &Updater) -> Result<Option<Update>> {
    // A current version stops the search. A missing platform or malformed
    // release lets the workspace try the next source.
    state
        .latest_release(|manifest| updater.restore_update(manifest).ok())
        .await
}

async fn action(
    State(updates): State<Arc<Updates>>,
    Json(action): Json<Action>,
) -> Result<Json<Value>> {
    if updates.desktop.is_some() {
        match action {
            Action::Auto { enabled } => updates.set_automatic(enabled)?,
            Action::Check => {
                // Return the completed check in this response. In particular, a
                // cache hit can finish before a "checking" response reaches the UI.
                if let Some(check) = updates.check()
                    && let Err(error) = check.await
                {
                    eprintln!("Update check failed: {error}");
                    updates.phase(Phase::Error);
                }
            }
            Action::Install { version } => updates.install(&version)?,
        }
    }
    Ok(updates.snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
        let mut context = mock_context(noop_assets());
        context.config_mut().plugins.0.insert(
            "updater".into(),
            json!({"pubkey":"test", "requireSignedVersion":true}),
        );
        mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap()
    }

    #[tokio::test]
    async fn restored_update_downloads_before_signature_verification_without_plugin_check() {
        use axum::body::Body;
        let router = Router::new()
            .route("/known", get(|| async { "package" }))
            .route(
                "/stream",
                get(|| async { Body::from_stream(Body::from("package").into_data_stream()) }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let app = mock_app();
        let updater = app
            .updater_builder()
            .target("windows-x86_64")
            .no_proxy()
            .endpoints(vec!["https://unused.invalid/latest".parse().unwrap()])
            .unwrap()
            .build()
            .unwrap();
        let data = tempfile::tempdir().unwrap();
        let updates = Updates::new("1.0.0".into(), data.path().into());
        for (path, percent) in [("known", Some(100)), ("stream", None)] {
            let update = updater.restore_update(json!({"version":"9.1.0","platforms":{
                "windows-x86_64":{"url":format!("http://{address}/{path}"),"signature":"invalid"}
            }})).unwrap().unwrap();
            updates.phase(Phase::Downloading);
            // The test package must reach the verifier but must never be accepted.
            assert!(updates.download(&update).await.is_err());
            let snapshot = updates.snapshot().0;
            assert_eq!(snapshot["downloaded"], 7);
            assert_eq!(snapshot["progress"], json!(percent));
        }
        server.abort();
    }

    #[tokio::test]
    async fn desktop_uses_workspace_manifests_and_stops_when_current() {
        use axum::extract::Path;
        let app = mock_app();
        let updater = app
            .updater_builder()
            .target("windows-x86_64")
            .endpoints(vec!["https://unused.invalid/latest".parse().unwrap()])
            .unwrap()
            .build()
            .unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let current = app.package_info().version.to_string();
        let router = Router::new().route(
            "/{source}",
            get(move |Path(source): Path<String>| {
                seen.lock().unwrap().push(source.clone());
                let target = if source == "mac" {
                    "darwin-aarch64"
                } else {
                    "windows-x86_64"
                };
                let version = if source == "current" {
                    current.clone()
                } else {
                    "9.1.0".into()
                };
                async move {
                    Json(json!({"version":version,"platforms":{
                        (target):{"url":"https://example.org/update","signature":"signed"}
                    }}))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let workspace = |sources: &[&str]| {
            let data = tempfile::tempdir().unwrap();
            let state = studio_api::AppState::open(studio_api::Config {
                data_dir: data.path().into(),
                resource_dir: crate::workspace::desktop_resources().join("resources.pak"),
                latest_json_urls: sources
                    .iter()
                    .map(|name| format!("http://{address}/{name}").parse().unwrap())
                    .collect(),
                ..studio_api::Config::from_env().unwrap()
            })
            .unwrap();
            (data, state)
        };
        let (_data, state) = workspace(&["mac", "win", "unused"]);
        // A browser may already have cached a valid release for a different platform.
        state.latest_release(Some).await.unwrap();
        let update = select_update(&state, &updater).await.unwrap().unwrap();
        assert_eq!(update.version, "9.1.0");
        assert_eq!(update.download_url.as_str(), "https://example.org/update");
        let mut status = Status {
            phase: Phase::Available,
            available: Some(update),
            automatic: false,
            progress: None,
            downloaded: 0,
        };
        assert!(status.confirmed_update("9.1.0").is_ok());
        assert!(status.confirmed_update("9.0.0").is_err());
        status.phase = Phase::Checking;
        assert!(status.confirmed_update("9.1.0").is_err());
        let (_data, state) = workspace(&["current", "unused"]);
        assert!(select_update(&state, &updater).await.unwrap().is_none());
        assert_eq!(*calls.lock().unwrap(), ["mac", "win", "current"]);
        server.abort();
    }

    #[test]
    fn install_requires_the_confirmed_version() {
        assert!(serde_json::from_value::<Action>(json!({"action": "install"})).is_err());
        let request = json!({"action": "install", "version": "1.0.1"});
        assert!(
            matches!(serde_json::from_value(request), Ok(Action::Install { version }) if version == "1.0.1")
        );
    }

    #[test]
    fn automatic_preference_survives_a_restart() {
        let data = tempfile::tempdir().unwrap();
        let open = || Updates::new("1.0.0".into(), data.path().into());
        let first = open();
        assert!(first.status.lock().unwrap().automatic);
        first.set_automatic(false).unwrap();
        let second = open();
        assert!(!second.status.lock().unwrap().automatic);
        second.set_automatic(true).unwrap();
        assert!(open().status.lock().unwrap().automatic);
    }
}
