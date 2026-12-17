mod completion;
mod inventory;
mod library;
mod provenance;
mod resolver;
mod transfers;
mod voice;
use crate::{AppState, data::*, error::Result, instances::connection};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, patch, post},
};
pub use inventory::Inventory;
pub(crate) use provenance::{mark_unverified, unverified_paths};
pub(crate) use resolver::{ModelResolver, loader_setting};
use serde::Deserialize;
use serde_json::json;
pub(crate) use transfers::{transfer_active, transfer_snapshot};
use voice::package;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelCheck {
    workflow_id: String,
    file_id: String,
    artifact_id: Option<String>,
    path: Option<String>,
}
#[derive(Deserialize)]
struct Workflow {
    workflow_id: String,
}
#[derive(Deserialize)]
struct VoiceQuery {
    workflow_id: String,
    version: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changes {
    file_paths: Paths,
}
async fn files(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<Workflow>,
) -> Result<Json<Value>> {
    let e = connection(&s, Some(&id), true).await?;
    let workflow = ModelResolver::new(&s, &e)
        .choices(s.catalog.template(&q.workflow_id)?)
        .await?;
    Ok(Json(workflow))
}
async fn paths(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<Changes>,
) -> Result<Json<Value>> {
    let e = connection(&s, Some(&id), false).await?;
    let changes = Inventory::new(&e).convert(&s.catalog, b.file_paths).await;
    Ok(Json(crate::instances::update_paths(&s, &id, changes)?))
}
async fn voice(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<VoiceQuery>,
) -> Result<Json<Value>> {
    let e = connection(&s, Some(&id), true).await?;
    Ok(Json(
        json!({"package":package(&s,s.catalog.template(&q.workflow_id)?,&q.version,None,&mut Inventory::new(&e)).await?}),
    ))
}
async fn check(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<ModelCheck>,
) -> Result<Json<Value>> {
    let e = connection(&s, Some(&id), true).await?;
    let mut file = ModelResolver::new(&s, &e).selected(&b).await?;
    let exists = file["exists"].as_bool();
    let has_public_source = file["public_path"].is_string();
    if let Some(fields) = file.as_object_mut() {
        fields.retain(|key, _| {
            matches!(
                key.as_str(),
                "id" | "label"
                    | "filename"
                    | "directory"
                    | "path"
                    | "exists"
                    | "size_bytes"
                    | "selected_recommendation"
                    | "voice_version"
                    | "artifact_id"
                    | "display_folder"
            )
        });
    }
    Ok(Json(json!({
        "file": file,
        "exists": exists,
        "has_public_source": has_public_source,
        "message": resolver::Availability::of(&file).message(),
    })))
}
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/instances/{id}/model-files", get(files))
        .route("/api/instances/{id}/model-paths", patch(paths))
        .route("/api/instances/{id}/model-files/voice", get(voice))
        .route("/api/instances/{id}/model-files/check", post(check))
        .merge(library::routes())
        .merge(completion::routes())
}
