use super::{Engine, ssh};
use crate::{
    assets::Incoming,
    data::*,
    error::{Error, Result},
};
use axum::http::header;
use reqwest::Method;
use std::{
    fs,
    path::{Path as FsPath, PathBuf},
};
const COLLISION: &str = "A file with that name already exists in this folder.";
pub fn component(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && !s.ends_with([' ', '.'])
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}
fn io_error(e: std::io::Error) -> Error {
    if e.kind() == std::io::ErrorKind::AlreadyExists {
        Error::conflict(COLLISION)
    } else {
        e.into()
    }
}
pub async fn stream(e: &Engine, route: &str, target: &Value, input: Incoming) -> Result<Value> {
    let query: Vec<_> = object(target)
        .iter()
        .map(|(k, v)| {
            (
                k,
                if v.is_string() {
                    json_str(v).into()
                } else {
                    v.to_string()
                },
            )
        })
        .collect();
    let file = tokio::fs::File::from_std(input.file.reopen()?);
    // The request timeout includes the entire body, which can be several GiB.
    // Allow 256 KiB/s on a remote connection plus time to queue and publish.
    let timeout = std::time::Duration::from_secs(120 + input.size.div_ceil(256 * 1024));
    let res = e
        .request(Method::POST, &format!("studio-manager/{route}"))
        .await?
        .timeout(timeout)
        .query(&query)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, input.size)
        .body(reqwest::Body::wrap_stream(
            tokio_util::io::ReaderStream::new(file),
        ))
        .send()
        .await?;
    crate::instances::reply(res).await
}

pub async fn persist(parent: PathBuf, input: Incoming) -> Result<()> {
    tokio::task::spawn_blocking(move || -> Result<()> {
        let mut stage = tempfile::NamedTempFile::new_in(&parent)?;
        std::io::copy(&mut input.file.reopen()?, stage.as_file_mut())?;
        stage
            .persist_noclobber(parent.join(input.name))
            .map_err(|e| io_error(e.error))?;
        Ok(())
    })
    .await?
}
pub fn change_file(source: &FsPath, new_name: Option<String>) -> Result<()> {
    if let Some(new) = new_name {
        let target = source.with_file_name(new);
        if source.is_symlink() {
            symlink(&fs::read_link(source)?, &target).map_err(io_error)?;
        } else {
            fs::hard_link(source, &target).map_err(io_error)?;
        }
        if let Err(err) = fs::remove_file(source) {
            let _ = fs::remove_file(target);
            return Err(err.into());
        }
    } else {
        fs::remove_file(source)?;
    }
    Ok(())
}
pub fn symlink(src: &FsPath, dest: &FsPath) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(src, dest)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(src, dest)
    }
}

pub async fn remote_link(e: &Engine, path: &str, source: &str) -> Result<Value> {
    let code = include_str!("public_link.py");
    let args = ssh::python(
        &e.profile,
        &["-I", "-c", code, &e.profile.directory, path, source],
    );
    let out = ssh::helper(e, &args, vec![], 650).await?;
    if !out.status.success() {
        return Err(Error::conflict(
            "Could not link the model. Check the instance directory and write permissions.",
        ));
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}
