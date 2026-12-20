use super::{MediaTool, Mode, Settings, Source, folder, save, tools};
use crate::{
    AppState,
    downloads::fastest_gzip,
    error::{Error, Result},
};
use flate2::read::GzDecoder;
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::io::AsyncWriteExt;

const FAILED: &str = "Could not download or verify FFmpeg. Try another download source.";
const INSTALL_FAILED: &str =
    "Could not install FFmpeg. Check the available space and folder permissions.";
const UNSUPPORTED: &str = "Downloads are unavailable for this computer. Use a system installation.";

// Pinned from the manifest.json files in @seankit/ffmpeg and @seankit/ffprobe.
// Every registry serves the same tarballs. Never trust checksums from the download host at runtime.
static MANIFEST: LazyLock<Manifest> = LazyLock::new(|| {
    serde_json::from_str(include_str!("ffmpeg.json")).expect("Invalid FFmpeg manifest")
});

#[derive(Deserialize)]
struct Manifest {
    version: String,
    builds: HashMap<String, Build>,
}

#[derive(Deserialize)]
struct Build {
    ffmpeg: Archive,
    ffprobe: Archive,
}

impl Build {
    fn verify(&self, bin: &Path) -> std::io::Result<bool> {
        let encoder = bin.join(MediaTool::Ffmpeg.filename());
        let probe = bin.join(MediaTool::Ffprobe.filename());
        Ok(matches_binary(&encoder, &self.ffmpeg.binary_sha256)?
            && matches_binary(&probe, &self.ffprobe.binary_sha256)?)
    }
}

#[derive(Deserialize)]
struct Archive {
    size: u64,
    sha256: String,
    binary_sha256: String,
}

pub(super) type FileStamps = [(u64, SystemTime); 2];

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = path.symlink_metadata().ok()?;
    meta.is_file()
        .then_some((meta.len(), meta.modified().ok()?))
}

fn matches_binary(path: &Path, expected: &str) -> std::io::Result<bool> {
    let mut file = fs::File::open(path)?;
    let mut hash = Context::new(&SHA256);
    let mut buffer = [0; 64 * 1024];
    loop {
        let len = file.read(&mut buffer)?;
        if len == 0 {
            break;
        }
        hash.update(&buffer[..len]);
    }
    Ok(hex::encode(hash.finish().as_ref()) == expected)
}

// Recheck the pair on first use and after file changes, before running even a version query.
pub(super) async fn verified_bin(state: &AppState) -> Option<PathBuf> {
    let (_, build) = build()?;
    let dir = folder(&state.config.data_dir).join("bin");
    let encoder = dir.join(MediaTool::Ffmpeg.filename());
    let probe = dir.join(MediaTool::Ffprobe.filename());
    let mut verified = state.components.verified.lock().await;
    let stamps = [stamp(&encoder)?, stamp(&probe)?];
    if *verified != Some(stamps) {
        let bin = dir.clone();
        let valid = tokio::task::spawn_blocking(move || build.verify(&bin))
            .await
            .ok()?
            .ok()?;
        if !valid {
            return None;
        }
        *verified = Some(stamps);
    }
    Some(dir)
}

fn platform(os: &str, arch: &str, has_loader: impl Fn(&str) -> bool) -> Option<&'static str> {
    Some(match (os, arch) {
        ("macos", "aarch64") => "darwin-arm64",
        ("macos", "x86_64") => "darwin-x64",
        ("windows", "x86_64" | "aarch64") => "win32-x64",
        // Studio ships as a musl binary. Check the host for the tools' ELF interpreter.
        ("linux", "x86_64") if has_loader("/lib64/ld-linux-x86-64.so.2") => "linux-x64",
        ("linux", "aarch64") if has_loader("/lib/ld-linux-aarch64.so.1") => "linux-arm64",
        _ => return None,
    })
}

fn build() -> Option<(&'static str, &'static Build)> {
    let platform = platform(std::env::consts::OS, std::env::consts::ARCH, |loader| {
        Path::new(loader).is_file()
    })?;
    MANIFEST.builds.get(platform).map(|build| (platform, build))
}

fn registries(selected: Source) -> Vec<(Source, &'static str)> {
    [
        (Source::Mirror, "https://registry.npmmirror.com"),
        (
            Source::Huawei,
            "https://repo.huaweicloud.com/repository/npm",
        ),
        (Source::Tencent, "https://mirrors.cloud.tencent.com/npm"),
        (Source::Direct, "https://registry.npmjs.org"),
    ]
    .into_iter()
    .filter(|(source, _)| selected == Source::Auto || selected == *source)
    .collect()
}

fn url(registry: &str, platform: &str, tool: MediaTool) -> String {
    let name = format!("{}-{platform}", tool.name());
    format!(
        "{registry}/@seankit/{name}/-/{name}-{}.tgz",
        MANIFEST.version
    )
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Idle,
    Testing,
    Downloading,
    Installing,
    Error,
}

#[derive(Clone, Serialize)]
pub(super) struct Progress {
    status: Phase,
    source: Option<Source>,
    downloaded: u64,
    total: u64,
    error: Option<&'static str>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            status: Phase::Idle,
            source: None,
            downloaded: 0,
            total: build().map_or(0, |(_, b)| b.ffmpeg.size + b.ffprobe.size),
            error: None,
        }
    }
}

impl Progress {
    pub(super) fn start(&mut self, selected: Source) -> Result<()> {
        if self.total == 0 {
            return Err(Error::invalid(UNSUPPORTED));
        }
        if selected == Source::Auto {
            self.status = Phase::Testing;
        } else {
            self.status = Phase::Downloading;
            self.source = Some(selected);
        }
        Ok(())
    }

    pub(super) fn busy(&self) -> bool {
        matches!(
            self.status,
            Phase::Testing | Phase::Downloading | Phase::Installing
        )
    }
}

async fn fetch(
    client: &reqwest::Client,
    url: String,
    archive: &Archive,
    path: &Path,
    progress: impl Fn(u64),
) -> Result<()> {
    // Only verified packages get a final name in this transfer's private staging directory.
    if path.is_file() {
        return Ok(());
    }
    let failed = |_| Error::upstream(FAILED);
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(failed)?
        .error_for_status()
        .map_err(failed)?;
    if response
        .content_length()
        .is_some_and(|size| size != archive.size)
    {
        return Err(Error::upstream(FAILED));
    }
    let (file, partial) = tempfile::NamedTempFile::new_in(path.parent().unwrap())?.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let mut digest = Context::new(&SHA256);
    let mut size = 0;
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        size += chunk.len() as u64;
        if size > archive.size {
            return Err(Error::upstream(FAILED));
        }
        digest.update(&chunk);
        file.write_all(&chunk).await?;
        progress(chunk.len() as u64);
    }
    file.flush().await?;
    drop(file);
    if size != archive.size || hex::encode(digest.finish().as_ref()) != archive.sha256 {
        return Err(Error::upstream(FAILED));
    }
    partial.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

async fn fetch_packages(
    client: &reqwest::Client,
    platform: &str,
    build: &Build,
    mut sources: Vec<(Source, &str)>,
    stage: &Path,
    report: impl Fn(Source, u64),
) -> Result<(PathBuf, PathBuf)> {
    let samples: Vec<_> = sources
        .iter()
        .map(|(_, base)| url(base, platform, MediaTool::Ffmpeg))
        .collect();
    if let Some(index) = fastest_gzip(client, &samples).await {
        sources[..=index].rotate_right(1);
    }
    let ffmpeg = stage.join("ffmpeg.tgz");
    let ffprobe = stage.join("ffprobe.tgz");
    for (source, base) in sources {
        // On failover keep any package that already passed its checksum, discarding partial bytes.
        let saved = [&ffmpeg, &ffprobe]
            .iter()
            .filter_map(|p| p.metadata().ok())
            .map(|m| m.len())
            .sum();
        let received = AtomicU64::new(saved);
        report(source, saved);
        let progress = |bytes| report(source, received.fetch_add(bytes, Ordering::Relaxed) + bytes);
        let result = tokio::try_join!(
            fetch(
                client,
                url(base, platform, MediaTool::Ffmpeg),
                &build.ffmpeg,
                &ffmpeg,
                progress
            ),
            fetch(
                client,
                url(base, platform, MediaTool::Ffprobe),
                &build.ffprobe,
                &ffprobe,
                progress
            ),
        );
        match result {
            Ok(_) => return Ok((ffmpeg, ffprobe)),
            Err(e) if e.0 == reqwest::StatusCode::BAD_GATEWAY => continue,
            Err(e) => return Err(e),
        }
    }
    Err(Error::upstream(FAILED))
}

// Copy only the expected regular file. Archive paths, links and package scripts are never installed.
fn extract(archive: &Path, bin: &Path, tool: MediaTool) -> Result<()> {
    let mut tar = tar::Archive::new(GzDecoder::new(fs::File::open(archive)?));
    let name = tool.filename();
    let expected = Path::new("package/bin").join(&name);
    for entry in tar.entries()? {
        let mut entry = entry?;
        if entry.path()? != expected || !entry.header().entry_type().is_file() {
            continue;
        }
        let mut file = fs::File::create_new(bin.join(name))?;
        std::io::copy(&mut entry, &mut file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        return Ok(());
    }
    Err(Error::upstream(FAILED))
}

async fn install(state: &AppState, source: Source) -> Result<()> {
    let (platform, build) = build().ok_or_else(|| Error::invalid(UNSUPPORTED))?;
    let dir = folder(&state.config.data_dir);
    let stage = tempfile::tempdir_in(&dir)?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .user_agent("ky-studio")
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|_| Error::upstream(FAILED))?;
    let (ffmpeg, ffprobe) = fetch_packages(
        &client,
        platform,
        build,
        registries(source),
        stage.path(),
        |source, bytes| {
            let mut current = state.components.current.lock().unwrap();
            current.download.status = Phase::Downloading;
            current.download.source = Some(source);
            current.download.downloaded = bytes;
        },
    )
    .await?;

    state.components.current.lock().unwrap().download.status = Phase::Installing;
    let stage = tokio::task::spawn_blocking(move || -> Result<_> {
        let bin = stage.path().join("bin");
        fs::create_dir(&bin)?;
        extract(&ffmpeg, &bin, MediaTool::Ffmpeg)?;
        extract(&ffprobe, &bin, MediaTool::Ffprobe)?;
        if !build.verify(&bin)? {
            return Err(Error::upstream(FAILED));
        }
        Ok(stage)
    })
    .await??;
    let bin = stage.path().join("bin");
    if !tools::inspect(&bin).await.ready() {
        return Err(Error::conflict(INSTALL_FAILED));
    }
    let target = dir.join("bin");
    // A previous incomplete installation can be repaired without touching system binaries.
    let previous = stage.path().join("previous");
    if target.exists() {
        fs::rename(&target, &previous)?;
    }
    if let Err(e) = fs::rename(bin, &target) {
        if previous.exists() {
            fs::rename(previous, target)?;
        }
        return Err(e.into());
    }
    Ok(())
}

pub(super) async fn run(state: AppState, mut settings: Settings) {
    let result = install(&state, settings.source).await.and_then(|_| {
        settings.mode = Mode::Downloaded;
        save(&state.config.data_dir, &settings)
    });
    let mut current = state.components.current.lock().unwrap();
    match result {
        Ok(()) => {
            current.settings = settings;
            current.download = Progress::default();
        }
        Err(e) => {
            current.download.status = Phase::Error;
            current.download.error = Some(if e.1 == FAILED {
                FAILED
            } else {
                INSTALL_FAILED
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};
    use flate2::{Compression, write::GzEncoder};

    #[test]
    fn linux_downloads_depend_on_the_host_loader() {
        for (arch, loader, key) in [
            ("x86_64", "/lib64/ld-linux-x86-64.so.2", "linux-x64"),
            ("aarch64", "/lib/ld-linux-aarch64.so.1", "linux-arm64"),
        ] {
            assert_eq!(platform("linux", arch, |path| path == loader), Some(key));
            assert!(MANIFEST.builds.contains_key(key));
            assert_eq!(platform("linux", arch, |_| false), None);
        }
    }

    #[test]
    fn manual_sources_are_exclusive_and_auto_checks_all_four() {
        let all = registries(Source::Auto);
        assert_eq!(all.len(), 4);
        for source in [
            Source::Direct,
            Source::Mirror,
            Source::Huawei,
            Source::Tencent,
        ] {
            let selected = registries(source);
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].0, source);
            assert!(selected[0].1.starts_with("https://"));
            assert!(all.contains(&selected[0]));
        }
    }

    #[tokio::test]
    async fn a_bad_checksum_switches_sources_and_keeps_verified_packages() {
        use axum::{extract::Path as RoutePath, http::HeaderMap};
        use std::sync::Mutex;
        let stage = tempfile::tempdir().unwrap();
        let saved = stage.path().join("ffmpeg.tgz");
        let app = Router::new().route(
            "/{origin}/@seankit/{package}/-/{file}",
            get(
                move |RoutePath((origin, package, _)): RoutePath<(String, String, String)>,
                      headers: HeaderMap| {
                    let saved = saved.clone();
                    async move {
                        if headers.contains_key("range") {
                            let mut sample = vec![0; 128 * 1024];
                            if origin == "fast" {
                                sample[..2].copy_from_slice(&[0x1f, 0x8b]);
                            }
                            return sample;
                        }
                        match (origin.as_str(), package.as_str()) {
                            ("fast", "ffmpeg-test") => b"video".to_vec(),
                            ("fast", "ffprobe-test") => {
                                while !saved.exists() {
                                    tokio::time::sleep(Duration::from_millis(5)).await;
                                }
                                b"wrong".to_vec()
                            }
                            ("backup", "ffprobe-test") => b"probe".to_vec(),
                            _ => panic!("Unexpected package request: {origin}/{package}"),
                        }
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let archive = |bytes: &[u8]| Archive {
            size: bytes.len() as u64,
            sha256: hex::encode(ring::digest::digest(&SHA256, bytes).as_ref()),
            binary_sha256: String::new(),
        };
        let build = Build {
            ffmpeg: archive(b"video"),
            ffprobe: archive(b"probe"),
        };
        let backup = format!("http://{address}/backup");
        let fast = format!("http://{address}/fast");
        let events = Mutex::new(Vec::new());
        let transfer = fetch_packages(
            &client,
            "test",
            &build,
            vec![(Source::Huawei, &backup), (Source::Tencent, &fast)],
            stage.path(),
            |s, n| events.lock().unwrap().push((s, n)),
        );
        let (encoder, probe) = tokio::time::timeout(Duration::from_secs(3), transfer)
            .await
            .unwrap()
            .unwrap();
        server.abort();
        let events = events.into_inner().unwrap();
        assert_eq!(events[0], (Source::Tencent, 0));
        assert_eq!(
            events.iter().find(|e| e.0 == Source::Huawei),
            Some(&(Source::Huawei, 5))
        );
        assert_eq!(events.last(), Some(&(Source::Huawei, 10)));
        assert_eq!(fs::read(encoder).unwrap(), b"video");
        assert_eq!(fs::read(probe).unwrap(), b"probe");
        assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn only_verified_packages_and_expected_programs_are_used() {
        let dir = tempfile::tempdir().unwrap();
        let tool = MediaTool::Ffmpeg;
        let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for name in ["unrelated".to_owned(), tool.filename()] {
            let mut header = tar::Header::new_gnu();
            header.set_size(4);
            header.set_cksum();
            tar.append_data(&mut header, format!("package/bin/{name}"), &b"test"[..])
                .unwrap();
        }
        let bytes = tar.into_inner().unwrap().finish().unwrap();
        let sha256 = |data: &[u8]| hex::encode(ring::digest::digest(&SHA256, data).as_ref());
        let archive = Archive {
            size: bytes.len() as u64,
            sha256: sha256(&bytes),
            binary_sha256: sha256(b"test"),
        };
        let mut damaged = bytes.clone();
        damaged[0] ^= 1;
        let mut oversized = bytes.clone();
        oversized.push(0);
        let app = Router::new()
            .route("/valid", get(|| async move { bytes }))
            .route("/damaged", get(|| async move { damaged }))
            .route("/oversized", get(|| async move { oversized }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for name in ["damaged", "oversized", "valid"] {
            let path = dir.path().join(name);
            let result = fetch(
                &client,
                format!("http://{address}/{name}"),
                &archive,
                &path,
                |_| {},
            )
            .await;
            assert_eq!(result.is_ok(), name == "valid");
        }
        server.abort();
        extract(&dir.path().join("valid"), dir.path(), tool).unwrap();
        assert!(!dir.path().join("unrelated").exists());
        let file = dir.path().join(tool.filename());
        assert!(matches_binary(&file, &archive.binary_sha256).unwrap());
        fs::write(&file, b"changed").unwrap();
        assert!(!matches_binary(&file, &archive.binary_sha256).unwrap());
    }
}
