use super::{JobQuery, JobRequest, history, submit, validate};
use crate::{AppState, data::Value, error::Result};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};

async fn list(
    State(state): State<AppState>,
    Query(query): Query<JobQuery>,
) -> Result<Json<history::JobPage>> {
    Ok(Json(history::list(&state, query)?))
}

async fn activity(State(state): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(history::activity(&state)?))
}

async fn one(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(super::job(&state, &id)?))
}

async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> Result<StatusCode> {
    super::remove(&state, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(super::cancel(&state, &id).await?))
}

async fn check(State(state): State<AppState>, Json(b): Json<JobRequest>) -> Result<Json<Value>> {
    Ok(Json(validate(&state, &b).await?))
}

async fn create(
    State(state): State<AppState>,
    Json(b): Json<JobRequest>,
) -> Result<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(tokio::spawn(async move { submit(&state, b).await }).await??),
    ))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/jobs", get(list).post(create))
        .route("/api/jobs/activity", get(activity))
        .route("/api/jobs/{id}", get(one).delete(remove))
        .route("/api/jobs/{id}/cancel", post(cancel))
        .route("/api/jobs/validate", post(check))
}
