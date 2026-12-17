use crate::{
    AppState, assets,
    data::*,
    error::{Error, Result},
};
use axum::{
    Json,
    extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State},
    http::StatusCode,
    response::Response,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{
    router::{OpenApiRouter, UtoipaMethodRouterExt},
    routes,
};

#[derive(Deserialize, Serialize, ToSchema)]
pub(super) struct Asset {
    id: String,
    name: String,
    kind: String,
    origin: String,
    mime: String,
    size: u64,
    created_at: String,
    job_id: Option<String>,
    /// Original model license terms for generated media, even after job deletion.
    #[schema(value_type=Object)]
    license: Option<Value>,
    url: String,
}

impl Asset {
    fn from_record(mut v: Value) -> Result<Self> {
        v["url"] = format!("/api/v1/assets/{}/file", json_str(&v["id"])).into();
        Ok(serde_json::from_value(v)?)
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct AssetQuery {
    /// Filter by image, audio, video, or document.
    kind: Option<String>,
    /// Filter by input or generated.
    origin: Option<String>,
    /// Page size, from 1 to 100. Defaults to 30.
    limit: Option<u32>,
    /// Start at next_offset from the preceding page.
    offset: Option<u32>,
}

#[derive(Serialize, ToSchema)]
struct AssetPage {
    items: Vec<Asset>,
    next_offset: Option<u64>,
}

/// Browse the media library
#[utoipa::path(get,path="/assets",tag="Media",params(AssetQuery),responses((status=200, body=AssetPage)))]
async fn list_assets(
    State(s): State<AppState>,
    Query(q): Query<AssetQuery>,
) -> Result<Json<AssetPage>> {
    let limit = q.limit.unwrap_or(30);
    let offset = q.offset.unwrap_or(0);
    let filter = assets::Filter::new(q.kind, q.origin);
    if !(1..=100).contains(&limit) || !filter.valid() {
        return Err(Error::invalid("Check the media filters and page size."));
    }
    let mut items = filter
        .list(&s, Some(limit + 1), offset)?
        .into_iter()
        .map(Asset::from_record)
        .collect::<Result<Vec<_>>>()?;
    let next_offset =
        (items.len() > limit as usize).then_some(u64::from(offset) + u64::from(limit));
    items.truncate(limit as usize);
    Ok(Json(AssetPage { items, next_offset }))
}

#[allow(dead_code)]
#[derive(ToSchema)]
struct Upload {
    #[schema(format=Binary)]
    file: String,
}

/// Upload a media file
///
/// Requires a full-access token.
#[utoipa::path(post,path="/assets",tag="Media", request_body(content=Upload,content_type="multipart/form-data"),responses((status=201,body=Asset)))]
async fn upload(State(s): State<AppState>, body: Multipart) -> Result<(StatusCode, Json<Asset>)> {
    let input = assets::read_upload(&s, body).await?;
    let v = assets::upload(&s, input).await?;
    Ok((StatusCode::CREATED, Json(Asset::from_record(v)?)))
}

/// Get media details
#[utoipa::path(get,path="/assets/{id}",tag="Media",params(("id"=String, Path)),responses((status=200,body=Asset)))]
async fn get_asset(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Asset>> {
    Ok(Json(Asset::from_record(assets::get(&s, &id)?)?))
}

/// Delete a media file
///
/// Requires a full-access token.
#[utoipa::path(delete,path="/assets/{id}",tag="Media",params(("id"=String, Path)),responses((status=204,description="Deleted"),(status=409,description="An active job uses the asset")))]
async fn delete_asset(s: State<AppState>, id: Path<String>) -> Result<StatusCode> {
    assets::delete(&s, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Read or download a media file
#[utoipa::path(get,path="/assets/{id}/file",tag="Media",params(("id"=String,Path),("download"=Option<bool>,Query)),responses((status=200,description="Media bytes"),(status=206,description="Requested byte range")))]
async fn file(
    s: State<AppState>,
    id: Path<String>,
    q: Query<assets::Download>,
    req: Request,
) -> Result<Response> {
    assets::serve_file(&s, &id, q.download, req).await
}

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(
            routes!(list_assets, upload)
                .layer::<_, std::convert::Infallible>(DefaultBodyLimit::disable()),
        )
        .routes(routes!(get_asset, delete_asset))
        .routes(routes!(file))
}
