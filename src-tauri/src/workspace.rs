use crate::updates::{self, Updates};
use axum::{
    extract::Request,
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect},
};
use std::{
    io,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use studio_api::{AppState, Config};
use tauri::{AppHandle, Manager, Url};
use tokio::{net::TcpListener, sync::oneshot, task::JoinHandle};
use uuid::Uuid;

type Error = Box<dyn std::error::Error>;

// Reuse the origin so WebView preferences survive restarts. If another process
// owns the saved port, bind a fresh one before opening the window.
async fn listen(data_dir: &Path) -> io::Result<TcpListener> {
    let file = data_dir.join("workspace-port");
    if let Some(port) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        && port != 0
        && let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await
    {
        return Ok(listener);
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    std::fs::write(file, listener.local_addr()?.port().to_string())?;
    Ok(listener)
}

pub struct Service(Mutex<Option<Running>>);

struct Running {
    stop: oneshot::Sender<()>,
    server: JoinHandle<io::Result<()>>,
    worker: studio_api::jobs::Worker,
    state: AppState,
}

pub async fn start(
    resources: PathBuf,
    data_dir: PathBuf,
    updates: Arc<Updates>,
) -> Result<(Service, Url), Error> {
    std::fs::create_dir_all(&data_dir)?;
    let listener = listen(&data_dir).await?;
    let address = listener.local_addr()?;
    let mut config = Config::from_env()?;
    config.bind_addr = address;
    config.data_dir = data_dir;
    config.resource_dir = resources.join("resources.pak");
    let state = AppState::open(config)?;
    let worker = state.start_worker()?;
    let entry = format!("/desktop/{}", Uuid::new_v4());
    let url = Url::parse(&format!("http://{address}{entry}"))?;
    let cookie = format!("studio_desktop={}", Uuid::new_v4());
    let host = address.to_string();
    let origin = url.origin().ascii_serialization();
    let app = studio_api::router(state.clone())
        .merge(updates.routes())
        .layer(middleware::from_fn(move |req: Request, next: Next| {
            let correct_host = req
                .headers()
                .get(header::HOST)
                .is_some_and(|h| h == host.as_str());
            let entry_request = req.uri().path() == entry;
            let authorized = req
                .headers()
                .get(header::COOKIE)
                .and_then(|h| h.to_str().ok())
                .is_some_and(|v| v.split(';').any(|c| c.trim() == cookie));
            let cookie = cookie.clone();
            let update = req.uri().path() == updates::PATH;
            let write = !req.method().is_safe();
            let same_origin = req
                .headers()
                .get(header::ORIGIN)
                .is_some_and(|h| h == origin.as_str());
            let updates = updates.clone();
            async move {
                if correct_host && entry_request {
                    return (
                        [
                            (
                                header::SET_COOKIE,
                                format!("{cookie}; Path=/; HttpOnly; SameSite=Strict"),
                            ),
                            (header::CACHE_CONTROL, "no-store".into()),
                            (header::REFERRER_POLICY, "no-referrer".into()),
                        ],
                        Redirect::to("/"),
                    )
                        .into_response();
                }
                let open_api = req.uri().path().starts_with("/api/v1/");
                if !correct_host || (!authorized && !open_api) || (update && write && !same_origin)
                {
                    return StatusCode::FORBIDDEN.into_response();
                }
                // Keep new uploads and job submissions out during the final restart check.
                let _write = if write && !update {
                    let Some(permit) = updates.begin_write() else {
                        return StatusCode::SERVICE_UNAVAILABLE.into_response();
                    };
                    Some(permit)
                } else {
                    None
                };
                let mut response = next.run(req).await;
                if update {
                    response.headers_mut().insert(
                        header::CACHE_CONTROL,
                        header::HeaderValue::from_static("no-store"),
                    );
                }
                response
            }
        }));
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
    });
    let running = Running {
        stop,
        server,
        worker,
        state,
    };
    Ok((Service(Mutex::new(Some(running))), url))
}

impl Service {
    pub fn app_state(&self) -> Option<AppState> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .map(|running| running.state.clone())
    }

    pub fn can_restart(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|running| matches!(running.state.has_active_jobs(), Ok(false)))
    }

    async fn stop(&self) {
        let running = self.0.lock().unwrap().take();
        if let Some(mut running) = running {
            running.state.stop_events();
            let _ = running.stop.send(());
            // Finish in-flight requests, including media streams, within the exit window.
            if tokio::time::timeout(std::time::Duration::from_secs(3), &mut running.server)
                .await
                .is_err()
            {
                running.server.abort();
            }
            running.worker.stop().await;
            running.state.close().await;
        }
    }
}

pub fn shutdown(app: &AppHandle) {
    if let Some(service) = app.try_state::<Service>() {
        tauri::async_runtime::block_on(service.stop());
    }
}

#[cfg(test)]
pub(crate) fn desktop_resources() -> PathBuf {
    PathBuf::from(env!("KY_STUDIO_DESKTOP_RESOURCES"))
}

#[cfg(test)]
mod tests;
