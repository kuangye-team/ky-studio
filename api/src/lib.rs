//! Skiff services shared by the standalone HTTP server and native application hosts.
mod assets;
mod auth;
mod components;
mod config;
mod data;
mod docs;
mod downloads;
pub mod error;
mod events;
pub mod instances;
pub mod jobs;
pub mod models;
mod public_api;
mod release;
mod resources;
mod tokens;
pub mod workflows;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{Extensions, HeaderMap, StatusCode, Version, header},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
pub use config::Config;
use error::{Error, Result};
use rusqlite::Connection;
use serde_json::json;
use std::{path::Path, sync::Arc, time::Duration};
use tower::ServiceExt;
use tower_http::{
    compression::{
        CompressionLayer, CompressionLevel,
        predicate::{Predicate, SizeAbove},
    },
    services::{ServeDir, ServeFile},
};
#[derive(Clone)]
pub struct AppState(Arc<Studio>);
pub struct Studio {
    pub config: Config,
    pub catalog: workflows::Catalog,
    web: Option<resources::Web>,
    instances: instances::Runtime,
    jobs: jobs::Runtime,
    components: components::Runtime,
    events: events::Hub,
    poster_generation: tokio::sync::Mutex<()>,
    latest: release::Cache,
}
impl std::ops::Deref for AppState {
    type Target = Studio;
    fn deref(&self) -> &Studio {
        &self.0
    }
}
impl AppState {
    /// Opens storage and loads the workflow resources without starting a server or engine.
    pub fn open(config: Config) -> Result<Self> {
        let resources = resources::Resources::open(&config.resource_dir)?;
        let catalog = workflows::Catalog::from_resources(&resources)?;
        std::fs::create_dir_all(config.data_dir.join("media"))?;
        let state = Self(Arc::new(Studio {
            components: components::Runtime::open(&config.data_dir),
            config,
            catalog,
            web: resources.into_web(),
            instances: Default::default(),
            jobs: Default::default(),
            events: Default::default(),
            poster_generation: Default::default(),
            latest: Default::default(),
        }));
        let mut db = state.db()?;
        db.execute_batch(include_str!("schema.sql"))?;
        instances::initialize(&state, &mut db)?;
        Ok(state)
    }
    pub(crate) fn db(&self) -> Result<Connection> {
        let conn = Connection::open(self.config.data_dir.join("studio.sqlite3"))?;
        conn.busy_timeout(Duration::from_secs(15))?;
        conn.execute_batch("PRAGMA foreign_keys=ON")?;
        Ok(conn)
    }
    /// Start one result collector for this data directory and retain its shutdown handle.
    pub fn start_worker(&self) -> Result<jobs::Worker> {
        jobs::start(self.clone())
    }
    // Close long-lived responses before waiting for the HTTP server to drain.
    pub fn stop_events(&self) {
        self.events.stop.cancel();
    }
    pub async fn close(&self) {
        self.stop_events();
        self.instances.close().await
    }
}
async fn frontend(State(state): State<AppState>, mut req: Request) -> Response {
    // Byte ranges refer to the original file, never a slice of a gzip stream.
    if req.headers().contains_key(header::RANGE) {
        req.headers_mut().remove(header::ACCEPT_ENCODING);
    }
    let path = req.uri().path();
    if path == "/api" || path.starts_with("/api/") {
        return Error::missing("Endpoint not found.").into_response();
    }
    let dir = &state.config.web_dir;
    let mut response = if let Some(web) = &state.web {
        web.serve(&req)
    } else if Path::new(path).extension().is_none() {
        ServeFile::new(dir.join("index.html"))
            .precompressed_gzip()
            .oneshot(req)
            .await
            .unwrap()
            .into_response()
    } else {
        ServeDir::new(dir)
            .precompressed_gzip()
            .oneshot(req)
            .await
            .unwrap()
            .into_response()
    };
    // ServeDir negotiates precompressed files but does not set Vary.
    let headers = response.headers_mut();
    headers.append(header::VARY, header::ACCEPT_ENCODING.into());
    if headers.contains_key(header::CONTENT_ENCODING) {
        headers.remove(header::ACCEPT_RANGES);
    }
    response
}

fn compressible(_: StatusCode, _: Version, headers: &HeaderMap, _: &Extensions) -> bool {
    let Some(content_type) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let mime = content_type.split(';').next().unwrap_or_default().trim();
    (mime.starts_with("text/") && mime != "text/event-stream")
        || matches!(
            mime,
            "application/javascript" | "application/json" | "application/xml" | "application/wasm"
        )
        || mime.ends_with("+json")
        || mime.ends_with("+xml")
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route(
            "/api/health",
            get(|| async { Json(json!({"status":"ok"})) }),
        )
        .route("/api/latest", get(release::latest))
        .merge(docs::routes())
        .merge(auth::routes())
        .route("/api/events", get(events::subscribe))
        .merge(tokens::management())
        .merge(public_api::routes(state.clone()))
        .merge(instances::routes())
        .merge(models::routes())
        .merge(components::routes())
        .merge(assets::routes())
        .merge(jobs::routes())
        .merge(workflows::routes())
        .fallback(frontend)
        .layer(middleware::from_fn_with_state(state.clone(), auth::guard))
        .layer(
            CompressionLayer::new()
                .quality(CompressionLevel::Fastest)
                .compress_when(SizeAbove::new(128).and(compressible)),
        )
        .with_state(state)
}
