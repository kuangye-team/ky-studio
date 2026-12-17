use super::{
    Engine, Live,
    config::{self, COMFY},
    discovery, setup,
};
use crate::{
    downloads::fastest_gzip,
    error::{Error, Result},
};
use axum::http::StatusCode;
use config::PythonBuild;
use flate2::read::GzDecoder;
use setup::Activity;
use std::fs;
use std::{
    path::{Path as FsPath, PathBuf},
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex as AsyncMutex;

// Multiple instances may request the same runtime and resume the same transfer.
static INSTALL: AsyncMutex<()> = AsyncMutex::const_new(());

fn interpreter(dir: &FsPath) -> PathBuf {
    dir.join(if cfg!(windows) {
        "python.exe"
    } else {
        "bin/python3"
    })
}

pub(super) fn executable(data: &FsPath, build: &PythonBuild) -> PathBuf {
    interpreter(&data.join("python").join(&build.name))
}

async fn download(client: &reqwest::Client, url: &str, part: &FsPath, live: &Live) -> Result<bool> {
    const LIMIT: u64 = 120_000_000;
    live.setup.lock().unwrap().activity = Activity::new("download", url);
    let size = part.metadata().map(|m| m.len()).unwrap_or_default();
    let mut req = client.get(url);
    if size > 0 && size < LIMIT {
        req = req.header("Range", format!("bytes={size}-"));
    }
    let Ok(mut response) = req.send().await else {
        return Ok(false);
    };
    if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        fs::remove_file(part).ok();
        return Ok(false);
    }
    if !response.status().is_success() {
        return Ok(false);
    }
    let append = response.status() == StatusCode::PARTIAL_CONTENT;
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(part)
        .await?;
    let mut count = if append { size } else { 0 };
    let total = response
        .content_length()
        .map_or(0, |len| len.saturating_add(count));
    loop {
        match response.chunk().await {
            Ok(Some(bytes)) => {
                count += bytes.len() as u64;
                if count > LIMIT {
                    drop(file);
                    tokio::fs::remove_file(part).await?;
                    return Ok(false);
                }
                file.write_all(&bytes).await?;
                let mut p = live.setup.lock().unwrap();
                p.activity.downloaded = count;
                p.activity.total = total;
            }
            Ok(None) => {
                file.flush().await?;
                return Ok(true);
            }
            Err(_) => return Ok(false),
        }
    }
}

async fn prepare(data: &FsPath, build: &PythonBuild, live: &Live) -> Result<PathBuf> {
    let _lock = INSTALL.lock().await;
    let python = executable(data, build);
    if python.is_file() && discovery::version(&python).await.as_ref() == Some(&COMFY.python.version)
    {
        return Ok(python);
    }
    let dir = data.join("python");
    fs::create_dir_all(&dir)?;
    let client = reqwest::Client::builder()
        .user_agent("ky-studio")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .build()?;
    let mut urls: Vec<_> = build.urls.iter().map(String::as_str).collect();
    if build.automatic && build.urls.len() > 1 {
        live.setup.lock().unwrap().activity = Activity::new("testing", "");
        if let Some(index) = fastest_gzip(&client, &build.urls).await {
            urls[..=index].rotate_right(1);
        }
    }
    for url in urls {
        let key = hex::encode(ring::digest::digest(&ring::digest::SHA256, url.as_bytes()));
        let part = dir.join(format!("{key}.part"));
        if !download(&client, url, &part, live).await? {
            continue;
        }
        live.setup.lock().unwrap().activity = Activity::new("unpack", url);
        let archive = tokio::fs::read(&part).await?;
        tokio::fs::remove_file(part).await?;
        // Only unpack bytes matching the digest pinned from the upstream SHA256SUMS.
        if hex::encode(ring::digest::digest(&ring::digest::SHA256, &archive)) != build.sha256 {
            continue;
        }
        let stage = tempfile::tempdir_in(&dir)?;
        let stage = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
            tar::Archive::new(GzDecoder::new(archive.as_slice())).unpack(stage.path())?;
            Ok(stage)
        })
        .await??;
        let source = stage.path().join("python");
        if discovery::version(&interpreter(&source)).await.as_ref() != Some(&COMFY.python.version) {
            return Err(Error::conflict("Python could not start on this computer."));
        }
        fs::rename(source, dir.join(&build.name))?;
        return Ok(python);
    }
    Err(Error::conflict(
        "Could not download or verify Python. Try another source.",
    ))
}

pub(super) async fn install(e: &Engine, source: &str) -> Result<PathBuf> {
    let build = COMFY
        .python
        .local_build(source)
        .ok_or_else(|| Error::invalid(COMFY.python.required_message()))?;
    e.live.setup.lock().unwrap().stage = "runtime".into();
    prepare(&e.data, &build, &e.live).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::process::Command;

    #[tokio::test]
    #[ignore = "Downloads the pinned standalone build into a temporary workspace"]
    async fn standalone_creates_an_isolated_environment() {
        let dir = tempfile::tempdir().unwrap();
        let mut build = COMFY.python.local_build("auto").unwrap();
        let live = Live::default();
        let python = prepare(dir.path(), &build, &live).await.unwrap();
        build.urls.clear();
        assert_eq!(prepare(dir.path(), &build, &live).await.unwrap(), python);
        let venv = dir.path().join("example venv");
        let status = Command::new(python)
            .args(["-I", "-m", "venv"])
            .arg(&venv)
            .status()
            .await
            .unwrap();
        assert!(status.success());
        let status = Command::new(discovery::venv(&venv))
            .args([
                "-I",
                "-c",
                "import pip,ssl,sys; assert sys.prefix != sys.base_prefix",
            ])
            .status()
            .await
            .unwrap();
        assert!(status.success());
    }
}
