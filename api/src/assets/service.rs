use super::{Incoming, media_info, poster, probe::probe, store};
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
};
use rusqlite::{Connection, TransactionBehavior};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

#[derive(Default, Deserialize)]
pub(crate) struct Filter {
    pub(super) kind: Option<String>,
    pub(super) origin: Option<String>,
    #[serde(default)]
    pub(super) q: String,
    #[serde(default)]
    pub(super) exclude: String,
}

impl Filter {
    pub(crate) fn new(kind: Option<String>, origin: Option<String>) -> Self {
        Self {
            kind,
            origin,
            ..Default::default()
        }
    }

    pub(crate) fn valid(&self) -> bool {
        self.kind
            .as_deref()
            .is_none_or(|k| matches!(k, "image" | "audio" | "video" | "document"))
            && self
                .origin
                .as_deref()
                .is_none_or(|o| matches!(o, "input" | "generated"))
    }

    pub(crate) fn list(
        &self,
        state: &AppState,
        limit: Option<u32>,
        offset: u32,
    ) -> Result<Vec<Value>> {
        store::Listing::new(self).list(
            &state.db()?,
            limit.unwrap_or(30),
            offset,
            store::Projection::Full,
        )
    }

    pub(super) fn page(&self, state: &AppState, limit: u32, offset: u32) -> Result<Value> {
        if !(1..=100).contains(&limit) || !self.valid() {
            return Err(Error::invalid("Check the media filters and page size."));
        }
        let mut db = state.db()?;
        let tx = db.transaction()?;
        let listing = store::Listing::new(self);
        let total = listing.count(&tx)?;
        let items = listing
            .list(&tx, limit, offset, store::Projection::Summary)?
            .into_iter()
            .map(public)
            .collect::<Vec<_>>();
        tx.commit()?;
        let end = i64::from(offset) + i64::from(limit);
        Ok(json!({"items": items, "total": total, "next_offset": (end < total).then_some(end)}))
    }
}

pub(crate) fn get(state: &AppState, id: &str) -> Result<Value> {
    store::asset(&state.db()?, id)
}

pub(super) fn public(mut out: Value) -> Value {
    if out["license"].is_null() {
        out.as_object_mut().unwrap().shift_remove("license");
    }
    out.as_object_mut().unwrap().shift_remove("filename");
    out["url"] = format!("/api/assets/{}/file", json_str(&out["id"])).into();
    out
}

pub fn path(state: &AppState, v: &Value) -> PathBuf {
    state
        .config
        .data_dir
        .join("media")
        .join(json_str(&v["filename"]))
}

pub struct Staged {
    value: Value,
    guard: Option<tempfile::TempPath>,
    preview: Option<Vec<u8>>,
}

impl Staged {
    pub(crate) fn insert(&self, db: &Connection) -> Result<()> {
        store::insert(db, &self.value)?;
        if let Some(bytes) = &self.preview {
            poster::save(db, json_str(&self.value["id"]), bytes)?;
        }
        Ok(())
    }

    pub fn commit(mut self) -> Result<()> {
        self.guard.take().unwrap().keep().map_err(|e| e.error)?;
        Ok(())
    }
}

pub async fn stage(state: &AppState, upload: Incoming, job: Option<&str>) -> Result<Staged> {
    let name = upload
        .name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(255)
        .collect::<String>();
    let (kind, mut mime) = media_info(&name)?;
    let preview = if kind == "image" {
        let v = probe(
            state,
            upload.file.path(),
            &[
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=codec_name,width,height:format=format_name",
            ],
        )
        .await?;
        let stream = &v["streams"][0];
        mime = match json_str(&stream["codec_name"]) {
            "png" | "apng" => "image/png",
            "mjpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "av1" if mime == "image/avif" => "image/avif",
            "bmp" => "image/bmp",
            "tiff" => "image/tiff",
            _ => {
                return Err(Error::invalid(
                    "Could not read this image. Choose a complete image file.",
                ));
            }
        };
        if stream["width"].as_u64().unwrap_or(0) * stream["height"].as_u64().unwrap_or(0)
            > 178_956_970
            || number(&stream["width"]) <= 0.
        {
            return Err(Error::invalid("Check the image size and format."));
        }
        // Validate the image and make its preview with one decode, before opening the transaction.
        Some(poster::decode(state, upload.file.path(), true).await?)
    } else {
        None
    };
    let id = id();
    let filename = format!("{id}.{}", name.rsplit('.').next().unwrap().to_lowercase());
    let path = state.config.data_dir.join("media").join(&filename);
    let guard = upload.file.into_temp_path();
    guard.persist_noclobber(&path).map_err(|e| e.error)?;
    Ok(Staged {
        preview,
        guard: Some(tempfile::TempPath::try_from_path(path)?),
        value: json!({
            "id": id,
            "name": name,
            "filename": filename,
            "kind": kind,
            "origin": if job.is_some(){"generated"}else{"input"},
            "mime": mime,
            "size": upload.size,
            "created_at": now(),
            "job_id": job,
        }),
    })
}

pub(crate) async fn upload(state: &AppState, input: Incoming) -> Result<Value> {
    let a = stage(state, input, None).await?;
    let mut db = state.db()?;
    let tx = db.transaction()?;
    a.insert(&tx)?;
    tx.commit()?;
    let out = public(a.value.clone());
    a.commit()?;
    Ok(out)
}

pub(crate) fn delete(state: &AppState, id: &str) -> Result<()> {
    let mut db = state.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let a = store::asset(&tx, id)?;
    if crate::jobs::uses_asset(&tx, id)? {
        return Err(Error::conflict(
            "An active job is using this file. You can delete it when the job finishes.",
        ));
    }
    tx.execute("DELETE FROM assets WHERE id=?", [id])?;
    tx.commit()?;
    match std::fs::remove_file(path(state, &a)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    Ok(())
}
