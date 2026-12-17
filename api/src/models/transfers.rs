//! Workspace access to the instance's model transfer queue.

use crate::{
    AppState,
    assets::Incoming,
    data::*,
    error::{Error, Result},
    instances::{Engine, connection, storage::stream},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use reqwest::Method;

const TRANSFERS: &str = "studio-manager/transfers";

fn task(mut response: Value) -> Result<Value> {
    if json_str(&response["task"]["id"]).is_empty() {
        return Err(Error::upstream(
            "The instance did not confirm the request. Check progress again.",
        ));
    }
    Ok(response["task"].take())
}

pub(super) async fn start(e: &Engine, target: &Value) -> Result<Value> {
    task(e.call(Method::POST, TRANSFERS, Some(target)).await?)
}

pub(super) async fn upload(e: &Engine, target: &Value, input: Incoming) -> Result<Value> {
    let response = stream(e, "transfers", target, input).await?;
    // A file is published before the response. An archive still needs to be installed.
    if response["ok"] != true
        || (target["kind"] == "upload" && response["task"]["status"] != "completed")
    {
        return Err(Error::upstream(
            "The instance did not confirm the action. Refresh the model list.",
        ));
    }
    task(response)
}

pub(crate) fn transfer_active(task: &Value) -> bool {
    matches!(json_str(&task["status"]), "queued" | "running" | "stopping")
}

// Discover a transfer by destination only when opening the form. Track by ID thereafter.
pub(super) async fn current(e: &Engine, target: &Value) -> Result<Option<Value>> {
    let response = e.call(Method::GET, TRANSFERS, None).await?;
    let tasks = response["tasks"]
        .as_array()
        .ok_or_else(|| Error::upstream("Could not read job progress. Try again."))?;
    let mut matching = tasks.iter().filter(|t| {
        t["root"] == target["root"]
            && t["path"] == target["path"]
            && match json_str(&t["kind"]) {
                "install" => target["name"].is_null(),
                "download" | "upload" => target["name"].is_string() && t["name"] == target["name"],
                _ => false,
            }
    });
    Ok(matching
        .clone()
        .find(|t| transfer_active(t))
        .or_else(|| {
            matching.find(|t| {
                matches!(json_str(&t["status"]), "stopped" | "failed")
                    && strings(&t["actions"]).any(|a| a == "retry")
            })
        })
        .cloned())
}

fn missing() -> Error {
    Error::missing("Could not find this job. Check the model files again.")
}

fn task_path(id: &str) -> Result<String> {
    let id = uuid::Uuid::parse_str(id).map_err(|_| missing())?;
    Ok(format!("{TRANSFERS}/{}", id.simple()))
}

async fn status(
    State(state): State<AppState>,
    Path((id, transfer)): Path<(String, String)>,
) -> Result<Json<Value>> {
    transfer_snapshot(&state, &id, &transfer).await.map(Json)
}

pub(crate) async fn transfer_snapshot(state: &AppState, id: &str, transfer: &str) -> Result<Value> {
    let path = task_path(transfer)?;
    let e = connection(state, Some(id), true).await?;
    let snapshot = task(e.call(Method::GET, &path, None).await?)?;
    if !task_path(json_str(&snapshot["id"])).is_ok_and(|actual| actual == path) {
        return Err(Error::upstream("Could not read job progress. Try again."));
    }
    Ok(snapshot)
}

async fn control(
    State(state): State<AppState>,
    Path((id, transfer, action)): Path<(String, String, String)>,
) -> Result<Json<Value>> {
    if !matches!(action.as_str(), "stop" | "retry") {
        return Err(missing());
    }
    let path = task_path(&transfer)?;
    let e = connection(&state, Some(&id), false).await?;
    let result = task(
        e.call(Method::POST, &format!("{path}/{action}"), None)
            .await?,
    )?;
    state.events.transfer_changed(&id, &transfer);
    Ok(Json(result))
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/{task}", get(status))
        .route("/{task}/{action}", post(control))
}
