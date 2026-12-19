//! Release archives are read once. Only the public dist subtree survives catalog loading.
use crate::error::{Error, Result};
use axum::{
    body::{Body, Bytes},
    extract::Request,
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub(crate) enum Resources {
    Directory(PathBuf),
    Pack(HashMap<String, Bytes>, HashMap<String, String>),
}

#[derive(Deserialize)]
struct Manifest {
    format: u32,
    version: String,
    files: HashMap<String, String>,
}

fn invalid() -> Error {
    Error::invalid(
        "The workspace resource pack is damaged or incompatible. Reinstall the workspace.",
    )
}

impl Resources {
    pub fn open(path: &Path) -> Result<Self> {
        if path.extension().is_none_or(|ext| ext != "pak") {
            return Ok(Self::Directory(path.to_owned()));
        }
        let file = fs::File::open(path).map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => Error::missing(
                "Could not find resources.pak. Extract the complete release archive and try again.",
            ),
            _ => Error::from(err),
        })?;
        let mut archive = tar::Archive::new(GzDecoder::new(file));
        let mut files = HashMap::new();
        let mut remaining = 256 * 1024 * 1024;
        for item in archive.entries()? {
            let mut entry = item?;
            if entry.header().entry_type().is_dir() {
                continue;
            }
            let name = String::from_utf8(entry.path_bytes().into_owned()).map_err(|_| invalid())?;
            if !entry.header().entry_type().is_file()
                || name.contains('\\')
                || name.split('/').any(|s| matches!(s, "" | "." | ".."))
                || entry.size() > remaining
            {
                return Err(invalid());
            }
            remaining -= entry.size();
            let mut bytes = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut bytes)?;
            if files.insert(name, Bytes::from(bytes)).is_some() {
                return Err(invalid());
            }
        }
        // Finish the gzip member, including its checksum, after the tar end markers.
        std::io::copy(
            &mut archive.into_inner().take(1024 * 1024),
            &mut std::io::sink(),
        )?;
        let manifest: Manifest =
            serde_json::from_slice(&files.remove("manifest.json").ok_or_else(invalid)?)?;
        let release = option_env!("RELEASE_VERSION")
            .unwrap_or("")
            .trim_start_matches('v');
        if manifest.format != 1
            || manifest.files.len() != files.len()
            || (!release.is_empty() && release != manifest.version)
        {
            return Err(invalid());
        }
        for (key, bytes) in &files {
            let hash = ring::digest::digest(&ring::digest::SHA256, bytes);
            if manifest.files.get(key) != Some(&hex::encode(hash)) {
                return Err(invalid());
            }
        }
        let web: Value =
            serde_json::from_slice(files.get("dist/version.json").ok_or_else(invalid)?)?;
        if web["version"] != manifest.version
            || !files.contains_key("dist/index.html")
            || ["entry", "style"].iter().any(|field| {
                !web[*field]
                    .as_str()
                    .is_some_and(|path| files.contains_key(&format!("dist{path}")))
            })
        {
            return Err(invalid());
        }
        Ok(Self::Pack(files, manifest.files))
    }

    pub fn json(&self, path: impl AsRef<Path>) -> Result<Value> {
        let path = path.as_ref();
        match self {
            Self::Directory(root) => crate::data::read(root.join(path)),
            Self::Pack(files, _) => Ok(serde_json::from_slice(
                files.get(&key(path)).ok_or_else(invalid)?,
            )?),
        }
    }

    pub fn text(&self, path: &Path) -> Result<String> {
        match self {
            Self::Directory(root) => Ok(fs::read_to_string(root.join(path))?),
            Self::Pack(files, _) => {
                String::from_utf8(files.get(&key(path)).ok_or_else(invalid)?.to_vec())
                    .map_err(|_| invalid())
            }
        }
    }

    pub fn list(&self, path: &Path) -> Result<Vec<PathBuf>> {
        match self {
            Self::Directory(root) => fs::read_dir(root.join(path))?
                .map(|item| Ok(path.join(item?.file_name())))
                .collect(),
            Self::Pack(files, _) => Ok(files
                .keys()
                .map(Path::new)
                .filter(|item| item.parent() == Some(path))
                .map(Path::to_owned)
                .collect()),
        }
    }

    pub fn into_web(self) -> Option<Web> {
        let Self::Pack(files, hashes) = self else {
            return None;
        };
        Some(Web(files
            .into_iter()
            .filter_map(|(key, file)| {
                let path = key.strip_prefix("dist/")?;
                let etag = format!("W/\"{}\"", hashes[&key]);
                Some((path.to_owned(), (file, etag)))
            })
            .collect()))
    }
}

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub(crate) struct Web(HashMap<String, (Bytes, String)>);

fn wants_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|item| {
            let mut parts = item.split(';');
            parts
                .next()
                .is_some_and(|name| name.trim().eq_ignore_ascii_case("gzip"))
                && parts.all(|part| {
                    part.trim()
                        .strip_prefix("q=")
                        .and_then(|q| q.parse::<f32>().ok())
                        .is_some_and(|q| q > 0.)
                })
        })
}

impl Web {
    pub fn serve(&self, req: &Request) -> Response {
        if !matches!(*req.method(), Method::GET | Method::HEAD) {
            return (
                StatusCode::METHOD_NOT_ALLOWED,
                [(header::ALLOW, "GET, HEAD")],
            )
                .into_response();
        }
        let Ok(decoded) = percent_encoding::percent_decode_str(req.uri().path()).decode_utf8()
        else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let path = if Path::new(decoded.as_ref()).extension().is_none() {
            "index.html"
        } else {
            decoded.trim_start_matches('/')
        };
        let Some((original, etag)) = self.0.get(path) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        if req
            .headers()
            .get_all(header::IF_NONE_MATCH)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .any(|value| {
                value.trim() == "*"
                    || value.trim().trim_start_matches("W/") == etag.trim_start_matches("W/")
            })
        {
            return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
        }
        let mut response = Response::builder().header(header::ETAG, etag).header(
            header::CONTENT_TYPE,
            mime_guess::from_path(path).first_or_octet_stream().as_ref(),
        );
        let mut data = original.clone();
        if let Some(range) = req.headers().get(header::RANGE) {
            let length = data.len() as u64;
            let ranges = range
                .to_str()
                .ok()
                .filter(|_| length > 0)
                .and_then(|s| http_range_header::parse_range_header(s).ok())
                .and_then(|parsed| parsed.validate(length).ok());
            let Some([range]) = ranges.as_deref() else {
                return (
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{length}"))],
                )
                    .into_response();
            };
            let (start, end) = (*range.start() as usize, *range.end() as usize);
            response = response.status(StatusCode::PARTIAL_CONTENT).header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{length}"),
            );
            data = data.slice(start..=end);
        } else if wants_gzip(req.headers())
            && let Some((gzip, _)) = self.0.get(&format!("{path}.gz"))
        {
            response = response.header(header::CONTENT_ENCODING, "gzip");
            data = gzip.clone();
        }
        response
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, data.len())
            .body(if req.method() == Method::HEAD {
                Body::empty()
            } else {
                Body::from(data)
            })
            .unwrap()
    }
}
