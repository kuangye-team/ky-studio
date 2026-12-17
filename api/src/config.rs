use crate::{
    error::{Error, Result},
    instances,
};
use std::{env, net::SocketAddr, path::PathBuf};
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
        let root = env_path("STUDIO_RESOURCE_DIR").unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .to_owned()
        });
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
            resource_dir: env_path("STUDIO_RESOURCE_PACK").unwrap_or(root),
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
