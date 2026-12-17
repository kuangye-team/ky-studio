use super::{MISSING, Mode, download};
use crate::{
    AppState,
    error::{Error, Result},
};
use serde::Serialize;
use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;

#[derive(Clone, Copy)]
pub(crate) enum MediaTool {
    Ffmpeg,
    Ffprobe,
}

impl MediaTool {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Ffmpeg => "ffmpeg",
            Self::Ffprobe => "ffprobe",
        }
    }

    pub(super) fn filename(self) -> String {
        format!("{}{}", self.name(), env::consts::EXE_SUFFIX)
    }

    fn path(self, directory: &Path) -> Option<PathBuf> {
        let name = self.filename();
        if !directory.as_os_str().is_empty() {
            let path = directory.join(name);
            return executable(&path).then_some(path);
        }
        let path = env::var_os("PATH").unwrap_or_default();
        let dirs = env::split_paths(&path);
        // Finder-launched apps do not inherit the shell's Homebrew paths.
        #[cfg(target_os = "macos")]
        let dirs = dirs.chain([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
        dirs.filter(|dir| local_folder(dir))
            .map(|dir| dir.join(&name))
            .find(|path| executable(path))
    }

    async fn inspect(self, directory: &Path) -> ToolStatus {
        let Some(path) = self.path(directory) else {
            return ToolStatus::default();
        };
        ToolStatus {
            version: version(self, &path).await,
            path: Some(path),
        }
    }
}

pub(super) fn local_folder(path: &Path) -> bool {
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return false;
    }
    path.is_absolute()
}

fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    meta.is_file()
}

fn command(path: &Path) -> Command {
    let mut command = Command::new(path);
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    command.kill_on_drop(true);
    command
}

async fn active_directory(state: &AppState) -> Result<PathBuf> {
    let settings = state.components.current.lock().unwrap().settings.clone();
    match settings.mode {
        Mode::System => Ok(PathBuf::from(settings.directory)),
        Mode::Downloaded => download::verified_bin(state)
            .await
            .ok_or_else(|| Error::conflict(MISSING)),
    }
}

pub(crate) async fn require_ffmpeg(state: &AppState) -> Result<()> {
    let directory = active_directory(state).await?;
    if !inspect(&directory).await.ready() {
        return Err(Error::conflict(MISSING));
    }
    Ok(())
}

pub(crate) async fn media_command(state: &AppState, tool: MediaTool) -> Result<Command> {
    let directory = active_directory(state).await?;
    let path = tool
        .path(&directory)
        .ok_or_else(|| Error::conflict(MISSING))?;
    Ok(command(&path))
}

#[derive(Clone, Default, Serialize)]
struct ToolStatus {
    version: Option<String>,
    path: Option<PathBuf>,
}

#[derive(Clone, Default, Serialize)]
pub(super) struct Installation {
    ffmpeg: ToolStatus,
    ffprobe: ToolStatus,
}

impl Installation {
    pub(super) fn ready(&self) -> bool {
        self.ffmpeg.version.is_some() && self.ffprobe.version.is_some()
    }
}

async fn version(tool: MediaTool, path: &Path) -> Option<String> {
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        command(path)
            .arg("-version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    let line = std::str::from_utf8(&output.stdout).ok()?.lines().next()?;
    let mut words = line.split_ascii_whitespace();
    if !output.status.success() || words.next()? != tool.name() || words.next()? != "version" {
        return None;
    }
    // Some builds append a distributor URL or build identifier to the release number.
    let version = words.next()?;
    let release = version.trim_start_matches('n').split('-').next()?;
    Some(
        if release.contains('.') && release.chars().all(|c| c.is_ascii_digit() || c == '.') {
            release
        } else {
            version
        }
        .to_owned(),
    )
}

pub(super) async fn inspect(directory: &Path) -> Installation {
    let (ffmpeg, ffprobe) = tokio::join!(
        MediaTool::Ffmpeg.inspect(directory),
        MediaTool::Ffprobe.inspect(directory)
    );
    Installation { ffmpeg, ffprobe }
}
