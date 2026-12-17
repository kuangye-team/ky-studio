use crate::{
    AppState,
    error::{Error, Result},
};
use fernet::Fernet;
use std::{fs, io::Write};

fn cipher(s: &AppState, create: bool) -> Result<Fernet> {
    let path = s.config.data_dir.join(".instance-key");
    if create && !path.exists() {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        opts.open(&path)?
            .write_all(Fernet::generate_key().as_bytes())?;
    }
    fs::read_to_string(path)
        .ok()
        .and_then(|s| Fernet::new(s.trim()))
        .ok_or_else(|| {
            Error::conflict(
                "Could not read the SSH credentials. Check the workspace data directory.",
            )
        })
}

pub(super) fn encrypt(s: &AppState, secret: &str) -> Result<Vec<u8>> {
    Ok(cipher(s, true)?.encrypt(secret.as_bytes()).into_bytes())
}

pub(super) fn decrypt(s: &AppState, bytes: &[u8]) -> Result<String> {
    let token = std::str::from_utf8(bytes).unwrap_or_default();
    cipher(s, false)?
        .decrypt(token)
        .ok()
        .and_then(|v| String::from_utf8(v).ok())
        .ok_or_else(|| Error::conflict("Re-enter the SSH password for this instance."))
}
