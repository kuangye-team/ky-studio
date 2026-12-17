use crate::{
    data::Paths,
    error::{Error, Result},
};
use axum::extract::Multipart;
use std::path::Path as FsPath;
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;

pub struct Incoming {
    pub name: String,
    pub file: NamedTempFile,
    pub size: u64,
}

pub async fn multipart(mut body: Multipart, dir: &FsPath, limit: u64) -> Result<(Paths, Incoming)> {
    let bad = || Error::invalid("Submit the complete file and its details.");
    let mut fields = Paths::new();
    let mut upload = None;
    while let Some(mut field) = body.next_field().await.map_err(|_| bad())? {
        let key = field.name().unwrap_or("").to_string();
        if key == "file" && upload.is_none() {
            let name = field.file_name().ok_or_else(bad)?.to_owned();
            let temp = NamedTempFile::new_in(dir)?;
            let mut writer = tokio::fs::File::from_std(temp.reopen()?);
            let mut size = 0u64;
            while let Some(chunk) = field.chunk().await.map_err(|_| bad())? {
                size += chunk.len() as u64;
                if size > limit {
                    return Err(Error::invalid(format!(
                        "The file exceeds the {} MB limit.",
                        limit / (1024 * 1024)
                    )));
                }
                writer.write_all(&chunk).await?;
            }
            writer.flush().await?;
            if size == 0 {
                return Err(Error::invalid("This file is empty."));
            }
            upload = Some(Incoming {
                name,
                file: temp,
                size,
            });
        } else {
            let mut value = vec![];
            while let Some(c) = field.chunk().await.map_err(|_| bad())? {
                if value.len() + c.len() > 16384 {
                    return Err(bad());
                }
                value.extend(c)
            }
            fields.insert(key, String::from_utf8(value).map_err(|_| bad())?);
        }
    }
    Ok((fields, upload.ok_or_else(bad)?))
}
