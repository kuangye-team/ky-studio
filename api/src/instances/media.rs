use super::{
    Engine, connection, details,
    listing::{FileQuery as BrowseQuery, Listing},
    storage,
};
use crate::{
    AppState, assets,
    data::*,
    error::{Error, Result},
};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    path::{Path as FsPath, PathBuf},
    time::Duration,
};
use tower::ServiceExt;
use tower_http::services::ServeFile;

const CHANGED: &str = "The file location changed. Refresh the list and try again.";
const INVALID: &str = "Choose a valid file or folder.";
const UNAVAILABLE: &str =
    "Could not read the files. Check the instance connection and folder settings.";

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Area {
    Input,
    Output,
}
impl Area {
    fn name(&self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
        }
    }
}

#[derive(Serialize)]
enum Storage {
    Disk(PathBuf),
    Manager(String),
    Standard,
}
impl Storage {
    async fn open(e: &Engine, area: &str) -> Self {
        if let Some(dir) = details::local_root(e, area).await {
            return Self::Disk(dir);
        }
        if let Some(info) = e.read(&format!("studio-manager/media/{area}/root")).await
            && let Some(root) = info["root"].as_str()
        {
            return Self::Manager(root.into());
        }
        Self::Standard
    }
    fn revision(&self, e: &Engine, area: &str) -> Result<String> {
        let bytes = serde_json::to_vec(&(&e.id, &e.profile.url, &e.profile.ssh, area, self))?;
        Ok(format!(
            "\"{}\"",
            hex::encode(ring::digest::digest(&ring::digest::SHA256, &bytes))
        ))
    }
    async fn for_write(e: &Engine, area: &str, headers: &HeaderMap) -> Result<Self> {
        let storage = Self::open(e, area).await;
        let revision = storage.revision(e, area)?;
        if headers
            .get(header::IF_MATCH)
            .is_none_or(|v| v != revision.as_str())
        {
            return Err(Error::new(StatusCode::PRECONDITION_FAILED, CHANGED));
        }
        Ok(storage)
    }
}

fn valid(path: &str) -> bool {
    path.split('/').all(storage::component)
}
fn local_path(root: &FsPath, path: &str, folder: bool) -> Result<PathBuf> {
    let p = root.join(path);
    if p.canonicalize().ok().as_ref() != Some(&p)
        || !(if folder { p.is_dir() } else { p.is_file() })
    {
        return Err(Error::missing(
            "Could not find this item, please refresh it and try again.",
        ));
    }
    Ok(p)
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    #[serde(default)]
    directory: bool,
    writable: bool,
    size: Option<u64>,
    mtime: Option<f64>,
}
impl Entry {
    fn add(self, out: &mut Listing, query: &BrowseQuery, input: bool) {
        let path = self.path;
        if !valid(&path) && !(self.directory && path.is_empty()) {
            return;
        }
        out.editable |= self.writable;
        if self.directory && (path.is_empty() || path == query.folder) {
            if self.writable && input {
                out.destination = Some(path);
            }
        } else if query.matches(&path, self.directory) {
            if self.directory {
                out.folder(&path, input && self.writable);
            } else {
                out.file(&path, 0, self.mtime, || {
                    let (kind, mime) = assets::media_info(&path).unwrap_or(("file", "application/octet-stream"));
                    json!({"path":path,"kind":kind,"mime":mime,"size":self.size,"mtime":self.mtime,"read_only":!self.writable})
                });
            }
        }
    }
}

fn scan(root: &FsPath, query: &BrowseQuery, input: bool) -> Result<Listing> {
    let mut out = Listing::new(query);
    let folder = local_path(root, &query.folder, true)?;
    let mut walk = walkdir::WalkDir::new(folder);
    if query.q.is_empty() {
        walk = walk.max_depth(1);
    }
    for item in walk.into_iter().filter_entry(|item| {
        item.depth() == 0 || item.file_name().to_str().is_some_and(storage::component)
    }) {
        let item = item.map_err(|_| Error::unavailable(UNAVAILABLE))?;
        let directory = item.file_type().is_dir();
        if !directory && !item.file_type().is_file() {
            continue;
        }
        let path = item
            .path()
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if !directory && !query.matches(&path, false) {
            continue;
        }
        let Ok(info) = item.metadata() else { continue };
        let writable = if directory {
            !info.permissions().readonly()
        } else {
            item.path()
                .parent()
                .unwrap()
                .metadata()
                .is_ok_and(|m| !m.permissions().readonly())
        };
        Entry {
            path,
            directory,
            writable,
            size: Some(info.len()),
            mtime: info
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64()),
        }
        .add(&mut out, query, input);
    }
    Ok(out)
}
async fn standard_files(e: &Engine, area: &str) -> Result<Vec<Entry>> {
    let names = e
        .read(&format!("internal/files/{area}"))
        .await
        .filter(Value::is_array)
        .ok_or_else(|| Error::unavailable(UNAVAILABLE))?;
    let suffix = format!(" [{area}]");
    Ok(strings(&names)
        .map(|v| v.strip_suffix(&suffix).unwrap_or(v))
        .filter(|v| storage::component(v))
        .map(|v| Entry {
            path: v.into(),
            directory: false,
            writable: false,
            size: None,
            mtime: None,
        })
        .collect())
}
async fn list(
    State(s): State<AppState>,
    Path((id, area)): Path<(String, Area)>,
    Query(query): Query<BrowseQuery>,
    headers: HeaderMap,
) -> Result<([(header::HeaderName, String); 1], Json<Value>)> {
    let query = query.checked()?;
    let e = connection(&s, Some(&id), true).await?;
    let area = area.name();
    let input = area == "input";
    let store = Storage::open(&e, area).await;
    let revision = store.revision(&e, area)?;
    if headers
        .get(header::IF_MATCH)
        .is_some_and(|h| h != "*" && h != revision.as_str())
    {
        return Err(Error::new(StatusCode::PRECONDITION_FAILED, CHANGED));
    }
    let limited = matches!(store, Storage::Standard);
    let catalog = match store {
        Storage::Disk(dir) => {
            let rev = revision.clone();
            tokio::task::spawn_blocking(move || {
                scan(&dir, &query, input).map(|out| out.response(&query, &rev, false))
            })
            .await??
        }
        remote => {
            let entries: Vec<Entry> = match remote {
                Storage::Manager(root) => {
                    let mut v = e.call(Method::GET, &format!(
                        "studio-manager/media/{area}/list?root={}&folder={}&q={}&folders_only={}",
                        segment(&root), segment(&query.folder), segment(&query.q), query.folders_only
                    ), None).await?;
                    serde_json::from_value(v["entries"].take())
                        .map_err(|_| Error::upstream(UNAVAILABLE))?
                }
                _ => standard_files(&e, area).await?,
            };
            let mut out = Listing::new(&query);
            if limited && input {
                out.destination = Some(String::new());
            }
            for entry in entries {
                entry.add(&mut out, &query, input);
            }
            out.response(&query, &revision, limited)
        }
    };
    Ok(([(header::ETAG, revision)], Json(catalog)))
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
    #[serde(default)]
    download: bool,
    revision: Option<String>,
}
async fn file(
    State(s): State<AppState>,
    Path((id, area)): Path<(String, Area)>,
    Query(q): Query<FileQuery>,
    req: Request,
) -> Result<Response> {
    let path = q.path;
    if !valid(&path) {
        return Err(Error::invalid(INVALID));
    }
    let e = connection(&s, Some(&id), true).await?;
    let area = area.name();
    let store = Storage::open(&e, area).await;
    if let Some(revision) = q.revision
        && revision != store.revision(&e, area)?
    {
        return Err(Error::new(StatusCode::PRECONDITION_FAILED, CHANGED));
    }
    let mut response = match store {
        Storage::Disk(dir) => ServeFile::new(local_path(&dir, &path, false)?)
            .oneshot(req)
            .await
            .unwrap()
            .into_response(),
        remote => {
            let mut request = match remote {
                Storage::Manager(root) => e
                    .request(Method::GET, &format!("studio-manager/media/{area}/file"))
                    .await?
                    .query(&[("root", root.as_str()), ("path", &path)]),
                Storage::Standard
                    if storage::component(&path)
                        && !["[input]", "[output]", "[temp]"]
                            .iter()
                            .any(|s| path.ends_with(s)) =>
                {
                    e.request(Method::GET, "view")
                        .await?
                        .query(&[("type", area), ("filename", &path)])
                }
                _ => return Err(Error::invalid(INVALID)),
            };
            if let Some(range) = req.headers().get(header::RANGE) {
                request = request.header(header::RANGE, range);
            }
            let res = request.timeout(Duration::from_secs(600)).send().await?;
            if !matches!(
                res.status(),
                StatusCode::OK | StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE
            ) {
                return Err(Error::missing(
                    "Could not find this item, please refresh it and try again.",
                ));
            }
            let mut out = Response::builder().status(res.status());
            for key in [
                header::CONTENT_LENGTH,
                header::ACCEPT_RANGES,
                header::CONTENT_RANGE,
            ] {
                if let Some(v) = res.headers().get(&key) {
                    out = out.header(key, v);
                }
            }
            out.body(Body::from_stream(res.bytes_stream())).unwrap()
        }
    };
    let mime = assets::media_info(&path)
        .map(|(_, m)| m)
        .unwrap_or("application/octet-stream");
    let disposition = if q.download || mime == "application/octet-stream" {
        "attachment"
    } else {
        "inline"
    };
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, mime.parse().unwrap());
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    h.insert(header::CACHE_CONTROL, "private, no-store".parse().unwrap());
    h.insert(
        header::CONTENT_DISPOSITION,
        format!("{disposition}; filename*=UTF-8''{}", segment(base(&path)))
            .parse()
            .unwrap(),
    );
    Ok(response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    path: String,
    new_name: Option<String>,
}
async fn change(
    State(s): State<AppState>,
    Path((id, area)): Path<(String, Area)>,
    method: Method,
    headers: HeaderMap,
    Json(b): Json<Change>,
) -> Result<StatusCode> {
    if !valid(&b.path) {
        return Err(Error::invalid(INVALID));
    }
    if (method == Method::PATCH) != b.new_name.is_some()
        || b.new_name.as_ref().is_some_and(|name| {
            !storage::component(name)
                || name == base(&b.path)
                || FsPath::new(name)
                    .extension()
                    .map(|v| v.to_ascii_lowercase())
                    != FsPath::new(&b.path)
                        .extension()
                        .map(|v| v.to_ascii_lowercase())
        })
    {
        return Err(Error::invalid(
            "Enter a new file name with the same extension.",
        ));
    }
    let e = connection(&s, Some(&id), false).await?;
    let _lock = e.live.files.lock().await;
    let area = area.name();
    match Storage::for_write(&e, area, &headers).await? {
        Storage::Disk(dir) => storage::change_file(&local_path(&dir, &b.path, false)?, b.new_name)?,
        Storage::Manager(root) => {
            let action = if b.new_name.is_some() {
                "rename"
            } else {
                "delete"
            };
            let dest = json!({"root":root,"path":b.path,"name":b.new_name});
            if e.call(
                Method::POST,
                &format!("studio-manager/media/{area}/{action}"),
                Some(&dest),
            )
            .await?["ok"]
                != true
            {
                return Err(Error::upstream(CHANGED));
            }
        }
        Storage::Standard => {
            return Err(Error::new(
                StatusCode::FORBIDDEN,
                "Enable Studio Manager to rename or delete files.",
            ));
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn upload(
    State(s): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Multipart,
) -> Result<StatusCode> {
    let (fields, input) =
        assets::multipart(body, &s.config.data_dir, s.config.max_file_bytes).await?;
    let folder = fields.get("folder").map(String::as_str).unwrap_or("");
    if !storage::component(&input.name) || !folder.is_empty() && !valid(folder) {
        return Err(Error::invalid(INVALID));
    }
    let (_, mime) = assets::media_info(&input.name)?;
    let e = connection(&s, Some(&id), false).await?;
    let _lock = e.live.files.lock().await;
    match Storage::for_write(&e, "input", &headers).await? {
        Storage::Disk(dir) => storage::persist(local_path(&dir, folder, true)?, input).await?,
        Storage::Manager(root) => {
            let dest = json!({"root":root,"path":folder,"name":input.name});
            if storage::stream(&e, "media/input/upload", &dest, input).await?["ok"] != true {
                return Err(Error::upstream(CHANGED));
            }
        }
        Storage::Standard => {
            if !folder.is_empty() {
                return Err(Error::invalid(INVALID));
            }
            if standard_files(&e, "input")
                .await?
                .iter()
                .any(|v| v.path == input.name)
            {
                return Err(Error::conflict(
                    "A file with that name already exists in this folder.",
                ));
            }
            let file = tokio::fs::File::from_std(input.file.reopen()?);
            let part = Part::stream_with_length(
                reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(file)),
                input.size,
            )
            .file_name(input.name.clone())
            .mime_str(mime)?;
            let form = Form::new().part("image", part).text("type", "input");
            let res = e
                .request(Method::POST, "upload/image")
                .await?
                .timeout(Duration::from_secs(180))
                .multipart(form)
                .send()
                .await?;
            if super::reply(res).await?["name"] != input.name {
                return Err(Error::upstream("The engine did not confirm the upload."));
            }
        }
    }
    Ok(StatusCode::NO_CONTENT)
}
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/instances/{id}/files/{area}",
            get(list).patch(change).delete(change),
        )
        .route("/api/instances/{id}/files/{area}/file", get(file))
        .route(
            "/api/instances/{id}/files/input/upload",
            post(upload).layer(DefaultBodyLimit::disable()),
        )
}
