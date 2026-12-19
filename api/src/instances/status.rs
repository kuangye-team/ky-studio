use super::{Engine, connection, plugins};
use crate::{AppState, error::Result};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::get,
};
use futures_util::future::join_all;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Mutex as AsyncMutex, time::Instant};

const STATUS_TTL: Duration = Duration::from_secs(2);
const METADATA_TTL: Duration = Duration::from_secs(60);
const BATCH_WAIT: Duration = Duration::from_millis(1500);

struct Metadata {
    checked: Instant,
    manager: bool,
    scene: Option<String>,
}

#[derive(Default)]
struct Snapshot {
    status: Option<(Instant, Value)>,
    metadata: Option<Metadata>,
}

// Replace the entire slot on edits or lifecycle changes. A pending probe on the
// previous connection can finish without delaying or overwriting the new one.
#[derive(Default)]
pub(super) struct Probes(Mutex<Arc<AsyncMutex<Snapshot>>>);

impl Probes {
    pub(super) fn invalidate(&self) {
        *self.0.lock().unwrap() = Arc::default();
    }
}

async fn check(s: &AppState, id: Option<&str>, refresh: bool) -> Result<Value> {
    let requested = Instant::now();
    let (id, live) = connection::resolve(s, id)?;
    loop {
        let slot = live.probes.0.lock().unwrap().clone();
        let current = || Arc::ptr_eq(&slot, &live.probes.0.lock().unwrap());
        let mut snapshot = slot.lock().await;
        if !current() {
            continue;
        }
        if let Some((checked, value)) = &snapshot.status
            && (*checked >= requested || !refresh && checked.elapsed() < STATUS_TTL)
        {
            return Ok(value.clone());
        }
        // Limit actual network work across tabs, HTTP batches and stream subscribers.
        let _permit = s.instances.probe_slots.acquire().await.unwrap();
        let e = connection::open(s, id.clone(), live.clone(), None)?;
        let status = read(s, &e, &mut snapshot, refresh).await?;
        // A stream keyed by ID must never publish a late response for a previous address.
        if !current() {
            continue;
        }
        if let Some(scene) = status["scene"]
            .as_str()
            .filter(|scene| *scene != e.profile.scene)
        {
            save_scene(s, &e, scene)?;
            s.events.instances_changed();
        }
        snapshot.status = Some((Instant::now(), status.clone()));
        return Ok(status);
    }
}

async fn read(s: &AppState, e: &Engine, snapshot: &mut Snapshot, refresh: bool) -> Result<Value> {
    let stats = e.stats().await;
    if stats.is_none() {
        snapshot.metadata = None;
    } else if refresh
        || snapshot
            .metadata
            .as_ref()
            .is_none_or(|m| m.checked.elapsed() >= METADATA_TTL)
    {
        // Only remote restarts require ComfyUI-Manager. Any host can report its scene.
        let (manager, info) = tokio::join!(
            async { e.profile.kind == "remote" && plugins::manager_prefix(e).await.is_some() },
            e.studio_info()
        );
        snapshot.metadata = Some(Metadata {
            checked: Instant::now(),
            manager,
            scene: Engine::scene(s, &info),
        });
    }
    let metadata = snapshot.metadata.as_ref();
    let mut status = e
        .describe(stats.as_ref(), metadata.is_some_and(|m| m.manager))
        .await?;
    if let Some(scene) = metadata.and_then(|m| m.scene.as_ref()) {
        status["scene"] = json!(scene);
    }
    Ok(status)
}

fn save_scene(s: &AppState, e: &Engine, scene: &str) -> Result<()> {
    // The connection may change between the last check and this transaction.
    s.db()?.execute(
        "UPDATE instances SET profile=json_set(profile,'$.scene',?1)
         WHERE id=?2 AND json_extract(profile,'$.kind')=json_extract(?5,'$.kind')
         AND json_extract(profile,'$.url')=?3 AND json_extract(profile,'$.scene')=?4
         AND json_extract(profile,'$.ssh') IS json_extract(?5,'$.ssh')",
        params![
            scene,
            e.id,
            e.profile.url,
            e.profile.scene,
            serde_json::to_string(&e.profile)?
        ],
    )?;
    Ok(())
}

async fn collect(s: &AppState, ids: &[String], refresh: bool) -> Value {
    let mut seen = HashSet::new();
    let ids = ids.iter().filter(|id| seen.insert(*id)).collect::<Vec<_>>();
    let batch = ids.len() > 1;
    let results = join_all(ids.into_iter().map(|id| async move {
        if !batch {
            return (id, Some(check(s, Some(id), refresh).await));
        }
        // The join handle detaches on timeout. The single-instance follow-up
        // waits for that same probe and the stream can reuse its snapshot.
        let (state, key) = (s.clone(), id.clone());
        let task = tokio::spawn(async move { check(&state, Some(&key), refresh).await });
        let result = match tokio::time::timeout(BATCH_WAIT, task).await {
            Ok(Ok(result)) => Some(result),
            Ok(Err(err)) => Some(Err(err.into())),
            Err(_) => None,
        };
        (id, result)
    }))
    .await;

    let (mut statuses, mut errors, mut pending) = (json!({}), json!({}), Vec::new());
    for (id, result) in results {
        match result {
            Some(Ok(value)) => statuses[id] = value,
            Some(Err(err)) => {
                errors[id] = json!(err.1.as_str().unwrap_or("Could not check the instance."))
            }
            None => pending.push(id),
        }
    }
    json!({"statuses": statuses, "errors": errors, "pending": pending})
}

pub(crate) async fn status_snapshot(s: &AppState, ids: &[String]) -> Value {
    collect(s, ids, false).await
}

#[derive(Deserialize)]
struct StatusQuery {
    ids: String,
    #[serde(default)]
    refresh: bool,
}

async fn statuses(State(s): State<AppState>, Query(q): Query<StatusQuery>) -> Json<Value> {
    let ids = q
        .ids
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    Json(collect(&s, &ids, q.refresh).await)
}

#[derive(Deserialize)]
struct Refresh {
    refresh: Option<bool>,
}

// A single-instance GET is also the explicit connection check, including scene detection.
async fn status(State(s): State<AppState>, Query(q): Query<Refresh>) -> Result<Json<Value>> {
    check(&s, None, q.refresh.unwrap_or(true)).await.map(Json)
}

async fn specific(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<Refresh>,
) -> Result<Json<Value>> {
    let refresh = q.refresh.unwrap_or(true);
    let result = check(&s, Some(&id), refresh).await?;
    if refresh {
        s.events.status_changed(&id);
    }
    Ok(Json(result))
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/engine", get(status))
        .route("/api/instances/{id}/status", get(specific))
        .route("/api/instances/statuses", get(statuses))
}

#[cfg(test)]
mod tests;
