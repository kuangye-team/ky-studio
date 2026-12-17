use crate::{
    AppState,
    components::{MediaTool, media_command},
    data::*,
    error::{Error, Result},
};
use std::{path::Path as FsPath, process::Stdio, time::Duration};

pub fn media_info(name: &str) -> Result<(&'static str, &'static str)> {
    let ext = FsPath::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    Ok(match ext.as_str() {
        "png" => ("image", "image/png"),
        "jpg" | "jpeg" => ("image", "image/jpeg"),
        "webp" => ("image", "image/webp"),
        "gif" => ("image", "image/gif"),
        "avif" => ("image", "image/avif"),
        "bmp" => ("image", "image/bmp"),
        "tif" | "tiff" => ("image", "image/tiff"),
        "mp3" => ("audio", "audio/mpeg"),
        "wav" => ("audio", "audio/wav"),
        "flac" => ("audio", "audio/flac"),
        "ogg" | "oga" | "opus" => ("audio", "audio/ogg"),
        "m4a" => ("audio", "audio/mp4"),
        "aac" => ("audio", "audio/aac"),
        "aiff" => ("audio", "audio/aiff"),
        "weba" => ("audio", "audio/webm"),
        "mp4" | "m4v" => ("video", "video/mp4"),
        "mov" => ("video", "video/quicktime"),
        "webm" => ("video", "video/webm"),
        "mkv" => ("video", "video/x-matroska"),
        "avi" => ("video", "video/x-msvideo"),
        "mpeg" | "mpg" => ("video", "video/mpeg"),
        "txt" => ("document", "text/plain"),
        "md" => ("document", "text/markdown"),
        "docx" => (
            "document",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        _ => {
            return Err(Error::invalid(
                "Choose an image, audio, video, or a TXT, MD, or DOCX document.",
            ));
        }
    })
}

pub(super) const FORMATS: &str = "image2,image2pipe,png_pipe,jpeg_pipe,webp_pipe,gif,bmp_pipe,tiff_pipe,mov,matroska,webm,mp3,wav,flac,ogg,aac,aiff,avi,mpeg,mpegts,apng";

pub(super) async fn probe(state: &AppState, path: &FsPath, options: &[&str]) -> Result<Value> {
    let mut c = media_command(state, MediaTool::Ffprobe).await?;
    c.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-format_whitelist",
        FORMATS,
    ])
    .args(options)
    .args(["-of", "json"])
    .arg(path)
    .stdin(Stdio::null());
    let out = tokio::time::timeout(Duration::from_secs(30), c.output())
        .await
        .map_err(|_| Error::invalid("Reading the media file timed out."))??;
    if !out.status.success() {
        return Err(Error::invalid(
            "Could not read the media file. Choose a complete, playable file.",
        ));
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

pub(crate) async fn video_dimensions(state: &AppState, path: &FsPath) -> Result<(u64, u64)> {
    let info = probe(
        state,
        path,
        &[
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height:stream_side_data=rotation",
        ],
    )
    .await?;
    let video = &info["streams"][0];
    let side = |key: &str| {
        video[key]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::invalid("Could not read the video dimensions."))
    };
    let (width, height) = (side("width")?, side("height")?);
    let rotated = array(&video["side_data_list"]).iter().any(|d| {
        d["rotation"]
            .as_i64()
            .is_some_and(|n| n.rem_euclid(180) == 90)
    });
    Ok(if rotated {
        (height, width)
    } else {
        (width, height)
    })
}

pub async fn duration(state: &AppState, path: &FsPath, kind: &str, maximum: f64) -> Result<f64> {
    let track = if kind == "audio" { "a:0" } else { "v:0" };
    let v = probe(
        state,
        path,
        &[
            "-select_streams",
            track,
            "-show_entries",
            "stream=duration:format=duration",
        ],
    )
    .await?;
    if !array(&v["streams"]).is_empty() {
        for val in [&v["streams"][0]["duration"], &v["format"]["duration"]] {
            if let Ok(n) = json_str(val).parse::<f64>()
                && n.is_finite()
                && n > 0.
            {
                return Ok(n);
            }
        }
        let span = format!("%+{}", maximum.ceil() + 2.);
        let packets = probe(
            state,
            path,
            &[
                "-select_streams",
                track,
                "-read_intervals",
                &span,
                "-show_entries",
                "packet=pts_time,duration_time",
            ],
        )
        .await?;
        let (mut start, mut end) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in array(&packets["packets"]) {
            if let Ok(t) = json_str(&p["pts_time"]).parse::<f64>() {
                start = start.min(t);
                end = end.max(t + json_str(&p["duration_time"]).parse::<f64>().unwrap_or(0.));
            }
        }
        if end > start {
            return Ok(end - start);
        }
    }
    Err(Error::invalid(
        "Could not read the duration. Choose a playable video or audio file.",
    ))
}
