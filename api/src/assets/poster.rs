use super::{asset, path, probe::FORMATS};
use crate::{
    AppState,
    components::{MediaTool, media_command},
    error::{Error, Result},
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::Path, process::Stdio, time::Duration};

fn cached_poster(state: &AppState, id: &str) -> Result<Option<Vec<u8>>> {
    Ok(state
        .db()?
        .query_row(
            "SELECT jpeg FROM asset_posters WHERE asset_id=?",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(super) fn save(db: &Connection, id: &str, jpeg: &[u8]) -> Result<()> {
    let saved = db.execute(
        "INSERT OR REPLACE INTO asset_posters(asset_id,jpeg) SELECT id,?2 FROM assets WHERE id=?1",
        params![id, jpeg],
    )?;
    if saved == 0 {
        return Err(Error::missing("This media file is no longer available."));
    }
    Ok(())
}

pub(super) async fn generate(state: &AppState, id: &str) -> Result<Vec<u8>> {
    if let Some(bytes) = cached_poster(state, id)? {
        return Ok(bytes);
    }
    // A grid can request many covers at once. Only cache misses need the decoder.
    let _guard = state.poster_generation.lock().await;
    if let Some(bytes) = cached_poster(state, id)? {
        return Ok(bytes);
    }
    let media = asset(&state.db()?, id)?;
    let image = media["kind"] == "image";
    if !image && media["kind"] != "video" {
        return Err(Error::missing("This file cannot be previewed."));
    }
    let bytes = decode(state, &path(state, &media), image).await?;
    save(&state.db()?, id, &bytes)?;
    Ok(bytes)
}

pub(super) async fn decode(state: &AppState, path: &Path, image: bool) -> Result<Vec<u8>> {
    let unavailable = || {
        Error::invalid(if image {
            "Could not read this image. Choose a complete image file."
        } else {
            "Could not create a cover for this video."
        })
    };
    let mut command = media_command(state, MediaTool::Ffmpeg).await?;
    if image {
        command.arg("-xerror");
    }
    let filter = if image {
        "scale='min(480,iw)':'min(480,ih)':force_original_aspect_ratio=decrease"
    } else {
        "scale='min(640,iw)':'min(640,ih)':force_original_aspect_ratio=decrease,thumbnail=12"
    };
    command
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-format_whitelist",
            FORMATS,
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:V:0",
            "-vf",
            filter,
            "-frames:v",
            "1",
            "-c:v",
            "mjpeg",
            "-threads",
            "1",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let timeout = Duration::from_secs(if image { 30 } else { 15 });
    let output = tokio::time::timeout(timeout, command.output())
        .await
        .map_err(|_| unavailable())??;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(unavailable());
    }
    Ok(output.stdout)
}
