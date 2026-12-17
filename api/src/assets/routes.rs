use super::{Filter, Incoming, multipart, path, poster, service};
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use tower::ServiceExt;
use tower_http::services::ServeFile;

#[derive(Deserialize)]
struct AssetQuery {
    #[serde(flatten)]
    filter: Filter,
    limit: Option<u32>,
    offset: Option<u32>,
}

async fn list(State(state): State<AppState>, Query(q): Query<AssetQuery>) -> Result<Json<Value>> {
    let page = tokio::task::spawn_blocking(move || {
        q.filter
            .page(&state, q.limit.unwrap_or(30), q.offset.unwrap_or(0))
    })
    .await??;
    Ok(Json(page))
}

async fn detail(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(service::public(service::get(&state, &id)?)))
}

pub(crate) async fn read_upload(state: &AppState, body: Multipart) -> Result<Incoming> {
    let (_, input) = multipart(
        body,
        &state.config.data_dir.join("media"),
        state.config.max_file_bytes,
    )
    .await?;
    Ok(input)
}

async fn upload(
    State(state): State<AppState>,
    body: Multipart,
) -> Result<(StatusCode, Json<Value>)> {
    let input = read_upload(&state, body).await?;
    Ok((
        StatusCode::CREATED,
        Json(service::upload(&state, input).await?),
    ))
}

async fn delete(State(state): State<AppState>, Path(id): Path<String>) -> Result<StatusCode> {
    service::delete(&state, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn poster(State(state): State<AppState>, Path(id): Path<String>) -> Result<Response> {
    let bytes = poster::generate(&state, &id).await?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response())
}

#[derive(Deserialize)]
pub(crate) struct Download {
    #[serde(default)]
    pub(crate) download: bool,
}

async fn file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<Download>,
    req: Request,
) -> Result<Response> {
    serve_file(&state, &id, q.download, req).await
}

pub(crate) async fn serve_file(
    state: &AppState,
    id: &str,
    download: bool,
    req: Request,
) -> Result<Response> {
    let a = service::get(state, id)?;
    let p = path(state, &a);
    if !p.is_file() {
        return Err(Error::missing("This media file has been removed."));
    }
    let mut response = ServeFile::new(p)
        .oneshot(req)
        .await
        .unwrap()
        .into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, json_str(&a["mime"]).parse().unwrap());
    if a["kind"] == "document" {
        response.headers_mut().insert(
            header::X_CONTENT_TYPE_OPTIONS,
            header::HeaderValue::from_static("nosniff"),
        );
    }
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        format!(
            "{}; filename*=UTF-8''{}",
            if download { "attachment" } else { "inline" },
            segment(json_str(&a["name"]))
        )
        .parse()
        .unwrap(),
    );
    Ok(response)
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/assets", get(list).post(upload))
        .route("/api/assets/{id}", get(detail).delete(delete))
        .route("/api/assets/{id}/file", get(file))
        .route("/api/assets/{id}/poster", get(poster))
        .layer(DefaultBodyLimit::disable())
}
