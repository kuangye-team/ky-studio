use crate::{
    error::{Error, Result},
    instances,
};
use std::{env, net::SocketAddr, path::PathBuf};

fn default_resources() -> Result<PathBuf> {
    let pack = env::current_exe()?.with_file_name("resources.pak");
    // A release in bin/ must never silently use a checkout in the working directory.
    if pack.ends_with("bin/resources.pak") || pack.is_file() {
        return Ok(pack);
    }

    // Source builds can run from the repository root or the api crate.
    let mut root = env::current_dir()?;
    if root.ends_with("api") {
        root.pop();
    }
    if root.join("shared/meta.json").is_file() {
        return Ok(root);
    }
    Ok(pack)
}

fn workspace_paths(dir: Option<PathBuf>, pack: Option<PathBuf>) -> Result<(PathBuf, PathBuf)> {
    if let Some(root) = dir {
        return Ok((root.clone(), pack.unwrap_or(root)));
    }
    let resources = match pack {
        Some(path) => path,
        None => default_resources()?,
    };
    let mut root = resources.clone();
    if root.extension().is_some_and(|ext| ext == "pak") {
        root.pop();
        if root.ends_with("bin") {
            root.pop();
        }
    }
    Ok((root, resources))
}

#[derive(Clone)]
pub struct Config {
    pub bind_addr: SocketAddr,
    pub data_dir: PathBuf,
    pub web_dir: PathBuf,
    pub resource_dir: PathBuf,
    pub max_file_bytes: u64,
    pub latest_json_urls: Vec<url::Url>,
    pub engine_url: String,
    pub engine_dir: String,
}
impl Config {
    pub fn from_env() -> Result<Self> {
        let env_path = |name: &str| {
            env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let (root, resource_dir) = workspace_paths(
            env_path("STUDIO_RESOURCE_DIR"),
            env_path("STUDIO_RESOURCE_PACK"),
        )?;
        let host = env::var("STUDIO_HOST").unwrap_or_else(|_| "127.0.0.1".into());
        let port = env::var("STUDIO_API_PORT").unwrap_or_else(|_| "8000".into());
        // Only explicitly configured installations get an address before onboarding.
        let mut engine_url = env::var("COMFYUI_URL").unwrap_or_default();
        let engine_dir = env::var("COMFYUI_DIR").unwrap_or_default();
        if engine_url.is_empty() && !engine_dir.is_empty() {
            engine_url = instances::default_url();
        }
        Ok(Self {
            bind_addr: format!("{host}:{port}")
                .parse()
                .map_err(|_| Error::invalid("Check the workspace address and port."))?,
            data_dir: env_path("STUDIO_DATA_DIR").unwrap_or_else(|| root.join("data")),
            web_dir: env_path("STUDIO_WEB_DIR").unwrap_or_else(|| root.join("ssg/dist")),
            resource_dir,
            latest_json_urls: crate::release::sources(
                &env::var("LATEST_JSON_URLS").unwrap_or_default(),
            )?,
            max_file_bytes: env::var("STUDIO_MAX_FILE_BYTES")
                .unwrap_or_else(|_| "1073741824".into())
                .parse()
                .ok()
                .filter(|&n| n > 0)
                .ok_or_else(|| Error::invalid("Check the file size limit."))?,
            engine_url,
            engine_dir,
        })
    }
}
