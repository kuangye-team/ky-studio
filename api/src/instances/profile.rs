use super::{engine, setup};
use crate::{
    AppState,
    data::Paths,
    error::{Error, Result},
};
use serde::{Deserialize, Serialize};
use url::Url;

fn standard() -> String {
    "standard".into()
}

fn ssh_port() -> u16 {
    22
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ssh {
    pub host: String,
    #[serde(default = "ssh_port")]
    pub port: u16,
    pub username: String,
    #[serde(default, skip_serializing)]
    pub password: Option<String>,
    #[serde(default)]
    pub auth: String,
    #[serde(default, skip_serializing)]
    pub private_key: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub kind: String,
    #[serde(default = "standard")]
    pub scene: String,
    pub url: String,
    #[serde(default)]
    pub directory: String,
    #[serde(default)]
    pub launch_args: String,
    #[serde(default)]
    pub ssh: Option<Ssh>,
    #[serde(default)]
    pub setup: Option<setup::Settings>,
    #[serde(default)]
    pub file_paths: Paths,
}

pub fn loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

pub fn http_url(value: &str) -> Result<Url> {
    let url = Url::parse(value)
        .ok()
        .filter(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
                && u.port() != Some(0)
                && !value.contains('\\')
                && !value.chars().any(|c| c.is_control() || c.is_whitespace())
        })
        .ok_or_else(|| Error::invalid("Enter a full HTTP or HTTPS address without credentials."))?;
    Ok(url)
}

impl Profile {
    pub(super) fn validate(&mut self, state: &AppState) -> Result<()> {
        self.name = self.name.trim().into();
        self.directory = self.directory.trim().into();
        self.url = self.url.trim().trim_end_matches('/').into();
        let u = http_url(&self.url)?;
        if self.name.is_empty()
            || self.name.chars().count() > 100
            || !matches!(self.kind.as_str(), "local" | "remote")
            || u.query().is_some()
            || u.fragment().is_some()
            || self.url.len() > 2048
            || self.directory.len() > 4096
        {
            return Err(Error::invalid(
                "Check the instance name, setup type, and service address.",
            ));
        }
        if !self.launch_args.is_empty() {
            if self.kind != "local"
                || self.launch_args.len() > 4096
                || self.launch_args.contains('\0')
            {
                return Err(Error::invalid(
                    "Check the launch arguments for the local instance.",
                ));
            }
            let args = engine::split_args(&self.launch_args)?;
            if args
                .iter()
                .any(|s| matches!(s.split('=').next(), Some("--port" | "--listen")))
            {
                return Err(Error::invalid(
                    "Set the host and port in the service address.",
                ));
            }
        }
        // The instance reports its own model sources. Never accept a client-selected scene.
        self.scene = standard();
        self.file_paths = state.catalog.validate_paths(&self.file_paths)?;
        if self.kind == "local" && (!loopback(&u) || self.ssh.is_some()) {
            return Err(Error::invalid(
                "Use a loopback address for local instances.",
            ));
        }
        if let Some(settings) = &self.setup {
            settings.validate(self)?;
        }
        if let Some(v) = self.ssh.as_mut() {
            if v.auth.is_empty() && v.password.is_some() {
                v.auth = "password".into();
            }
            if !matches!(v.auth.as_str(), "password" | "key") {
                return Err(Error::invalid(
                    "Enter your password or choose a private key.",
                ));
            }
            if v.private_key.as_ref().is_some_and(|key| {
                v.auth != "key"
                    || key.len() > 65536
                    || !key.starts_with("-----BEGIN ")
                    || !key.contains("PRIVATE KEY-----")
                    || !key.contains("-----END ")
            }) {
                return Err(Error::invalid("Choose an OpenSSH or PEM private key file."));
            }
            v.username = v.username.trim().into();
            if v.host.is_empty()
                || v.host.starts_with('-')
                || v.host.len() > 253
                || !v
                    .host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
                || v.port == 0
                || v.username.is_empty()
                || v.username.chars().any(char::is_control)
                || v.username.len() > 255
                || v.password.as_ref().is_some_and(|p| p.len() > 2048)
            {
                return Err(Error::invalid("Check the SSH address and username."));
            }
        }
        Ok(())
    }
}
