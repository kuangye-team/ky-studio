use super::{details, discovery, engine, media, plugins, registry, setup, status};
use crate::{AppState, data::Value, error::Result};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
};

async fn list(State(s): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(registry::list(&s)?))
}

async fn create(
    State(s): State<AppState>,
    Json(v): Json<Value>,
) -> Result<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(registry::save(s, v, None).await?)))
}

async fn edit(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> Result<Json<Value>> {
    Ok(Json(registry::save(s, v, Some(id)).await?))
}

async fn activate(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(registry::activate(&s, &id)?))
}

async fn delete(State(s): State<AppState>, Path(id): Path<String>) -> Result<StatusCode> {
    registry::delete(&s, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/instances", get(list).post(create))
        .route("/api/instances/{id}", put(edit).delete(delete))
        .route("/api/instances/{id}/activate", post(activate))
        .merge(discovery::routes())
        .merge(setup::routes())
        .merge(engine::routes())
        .merge(status::routes())
        .merge(details::routes())
        .merge(media::routes())
        .merge(plugins::routes())
}
