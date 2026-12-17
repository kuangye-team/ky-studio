mod download;
mod tools;

use crate::{
    AppState,
    error::{Error, Result},
};
use axum::{Json, Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tokio::sync::Mutex as AsyncMutex;
use tools::Installation;
pub(crate) use tools::{MediaTool, media_command, require_ffmpeg};

const BUSY: &str = "Wait for FFmpeg setup to finish.";
const MISSING: &str = "FFmpeg is unavailable. Choose a copy in Settings → Components.";

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    System,
    Downloaded,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Source {
    #[default]
    Auto,
    Direct,
    Mirror,
    Huawei,
    Tencent,
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Settings {
    mode: Mode,
    directory: String,
    source: Source,
}

#[derive(Clone, Default, Serialize)]
struct Status {
    #[serde(flatten)]
    settings: Settings,
    system: Installation,
    downloaded: Installation,
    download: download::Progress,
}

pub(crate) struct Runtime {
    current: Mutex<Status>,
    edit: AsyncMutex<()>,
    verified: AsyncMutex<Option<download::FileStamps>>,
}

fn folder(data: &Path) -> PathBuf {
    data.join("components/ffmpeg")
}

impl Runtime {
    pub(crate) fn open(data: &Path) -> Self {
        // A damaged optional preference must not prevent opening the workspace.
        let settings = fs::read(folder(data).join("settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
            .filter(|s| s.directory.is_empty() || tools::local_folder(Path::new(&s.directory)))
            .unwrap_or_default();
        Self {
            current: Mutex::new(Status {
                settings,
                ..Status::default()
            }),
            edit: AsyncMutex::new(()),
            verified: AsyncMutex::new(None),
        }
    }
}

// Save the selection atomically. Only publish it to media readers after the write succeeds.
fn save(data: &Path, settings: &Settings) -> Result<()> {
    let dir = folder(data);
    fs::create_dir_all(&dir)?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(&mut file, settings)?;
    file.persist(dir.join("settings.json"))
        .map_err(|e| e.error)?;
    Ok(())
}

impl Status {
    async fn inspect(&mut self, state: &AppState) {
        let directory = Path::new(&self.settings.directory);
        (self.system, self.downloaded) = tokio::join!(tools::inspect(directory), async {
            match download::verified_bin(state).await {
                Some(bin) => tools::inspect(&bin).await,
                None => Installation::default(),
            }
        });
    }
}

async fn status(State(state): State<AppState>) -> Json<Status> {
    let mut snapshot = state.components.current.lock().unwrap().clone();
    // During a transfer return the last checks without starting processes on every poll.
    if !snapshot.download.busy() {
        snapshot.inspect(&state).await;
    }
    Json(snapshot)
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    System {
        directory: String,
    },
    Downloaded,
    Download {
        #[serde(default)]
        source: Source,
    },
}

async fn update(State(state): State<AppState>, Json(action): Json<Action>) -> Result<Json<Status>> {
    let runtime = &state.components;
    let _guard = runtime.edit.try_lock().map_err(|_| Error::conflict(BUSY))?;
    let mut next = runtime.current.lock().unwrap().clone();
    if next.download.busy() {
        return Err(Error::conflict(BUSY));
    }

    let data = &state.config.data_dir;
    if let Action::System { directory } = &action {
        let directory = directory.trim();
        if !directory.is_empty() && !tools::local_folder(Path::new(directory)) {
            return Err(Error::invalid("Choose a folder on the workspace computer."));
        }
        next.settings.directory = directory.to_owned();
    }
    next.inspect(&state).await;
    next.download = Default::default();
    match action {
        Action::System { .. } => {
            if !next.system.ready() {
                return Err(Error::invalid(
                    "Could not start both tools. Choose a folder containing ffmpeg and ffprobe or download the workspace copy.",
                ));
            }
            next.settings.mode = Mode::System;
        }
        Action::Downloaded => {
            if !next.downloaded.ready() {
                return Err(Error::invalid(
                    "Download FFmpeg before using the workspace copy.",
                ));
            }
            next.settings.mode = Mode::Downloaded;
        }
        Action::Download { source } => {
            next.settings.source = source;
            if next.downloaded.ready() {
                next.settings.mode = Mode::Downloaded;
            } else {
                next.download.start(source)?;
            }
        }
    }
    save(data, &next.settings)?;
    *runtime.current.lock().unwrap() = next.clone();
    if next.download.busy() {
        tokio::spawn(download::run(state.clone(), next.settings.clone()));
    }
    Ok(Json(next))
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/components/ffmpeg", get(status).post(update))
}
