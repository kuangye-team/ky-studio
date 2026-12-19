use super::*;
use crate::{Config, instances::registry};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use std::{
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};
use tokio::sync::Notify;
use tower::ServiceExt;

async fn workspace(app: Router) -> (tempfile::TempDir, AppState) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let data = tempfile::tempdir().unwrap();
    let state = AppState::open(Config {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: data.path().into(),
        web_dir: data.path().join("web"),
        resource_dir: Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .into(),
        max_file_bytes: 1024,
        latest_json_urls: crate::release::sources("").unwrap(),
        engine_url: url,
        engine_dir: String::new(),
    })
    .unwrap();
    (data, state)
}

async fn get_json(s: &AppState, uri: &str) -> Value {
    let req = Request::get(uri).body(Body::empty()).unwrap();
    let res = routes().with_state(s.clone()).oneshot(req).await.unwrap();
    assert!(res.status().is_success());
    serde_json::from_slice(&to_bytes(res.into_body(), 65536).await.unwrap()).unwrap()
}

#[tokio::test]
async fn unreachable_remote_service_is_not_reported_as_stopped() {
    let (_data, s) = workspace(Router::new()).await;
    let uri = "/api/instances/default/status?refresh=true";
    assert_eq!(get_json(&s, uri).await["status"], "stopped");
    s.db()
        .unwrap()
        .execute(
            "UPDATE instances SET profile=json_set(profile,'$.kind','remote')",
            [],
        )
        .unwrap();
    let remote = get_json(&s, uri).await;
    assert_eq!(remote["status"], "error");
    assert_eq!(remote["can_start"], false);
}

#[tokio::test]
async fn shares_probes_between_batch_stream_and_manual_checks_and_refreshes_metadata() {
    let counters = Arc::new([
        AtomicUsize::new(0),
        AtomicUsize::new(0),
        AtomicUsize::new(0),
    ]);
    let (stats, manager, info) = (counters.clone(), counters.clone(), counters.clone());
    let (_data, s) = workspace(
        Router::new()
            .route(
                "/system_stats",
                get(move || async move {
                    stats[0].fetch_add(1, Ordering::SeqCst);
                    Json(json!({"system":{}}))
                }),
            )
            .route(
                "/v2/manager/version",
                get(move || async move {
                    manager[1].fetch_add(1, Ordering::SeqCst);
                    "v4.1"
                }),
            )
            .route(
                "/studio-manager/instance",
                get(move || async move {
                    info[2].fetch_add(1, Ordering::SeqCst);
                    Json(json!({"scene":"autodl-app"}))
                }),
            ),
    )
    .await;
    s.db()
        .unwrap()
        .execute(
            "UPDATE instances SET profile=json_set(profile,'$.kind','remote')",
            [],
        )
        .unwrap();
    let counts = || counters.each_ref().map(|n| n.load(Ordering::SeqCst));
    let ids = ["default".to_string()];
    let (batch, stream) = tokio::join!(
        get_json(&s, "/api/instances/statuses?ids=default,unknown,default"),
        status_snapshot(&s, &ids),
    );
    assert_eq!(batch["statuses"], stream["statuses"]);
    assert_eq!(batch["statuses"]["default"]["can_restart"], true);
    assert_eq!(batch["statuses"]["default"]["scene"], "autodl-app");
    assert!(batch["errors"]["unknown"].is_string());
    assert_eq!(batch["pending"], json!([]));
    assert_eq!(counts(), [1, 1, 1]);

    let current = s.instances.get("default").probes.0.lock().unwrap().clone();
    current.lock().await.status.as_mut().unwrap().0 -= STATUS_TTL;
    assert_eq!(status_snapshot(&s, &ids).await, stream);
    assert_eq!(counts(), [2, 1, 1]);
    let (left, right) = tokio::join!(
        get_json(&s, "/api/instances/default/status?refresh=true"),
        get_json(&s, "/api/instances/statuses?ids=default&refresh=true"),
    );
    assert_eq!(left, right["statuses"]["default"]);
    assert_eq!(counts(), [3, 2, 2]);
    registry::save(
        s.clone(),
        json!({"name":"Edited", "kind":"local", "url":s.config.engine_url}),
        Some("default".to_string()),
    )
    .await
    .unwrap();
    let after = get_json(&s, "/api/instances/statuses?ids=default").await;
    assert_eq!(after["statuses"]["default"]["name"], "Edited");
    assert_eq!(after["statuses"]["default"]["scene"], "autodl-app");
    assert_eq!(after["statuses"]["default"]["can_restart"], true);
    assert_eq!(counts(), [4, 2, 4]);
}

#[tokio::test]
async fn local_refresh_updates_the_saved_scene_and_keeps_it_when_the_plugin_is_unavailable() {
    let available = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let plugin = available.clone();
    let (_data, s) = workspace(
        Router::new()
            .route(
                "/system_stats",
                get(|| async { Json(json!({"system":{}})) }),
            )
            .route(
                "/studio-manager/instance",
                get(move || async move {
                    if plugin.load(Ordering::SeqCst) {
                        Ok(Json(json!({"scene":"autodl-app"})))
                    } else {
                        Err(axum::http::StatusCode::NOT_FOUND)
                    }
                }),
            ),
    )
    .await;
    for (online, expected) in [
        (false, "standard"),
        (true, "autodl-app"),
        (false, "autodl-app"),
    ] {
        available.store(online, Ordering::SeqCst);
        let status = get_json(&s, "/api/instances/default/status?refresh=true").await;
        assert_eq!(status["status"], "running");
        let saved = registry::profile(&s, None).unwrap();
        assert_eq!(saved.kind, "local");
        assert_eq!(saved.scene, expected);
    }
}

#[tokio::test]
async fn batch_returns_healthy_instances_while_slow_probes_continue() {
    let released = Arc::new(Notify::new());
    let wait = released.clone();
    let slow = Arc::new(AtomicUsize::new(0));
    let calls = slow.clone();
    let (_data, s) = workspace(
        Router::new()
            .route(
                "/system_stats",
                get(|| async { Json(json!({"system":{}})) }),
            )
            .route(
                "/slow/system_stats",
                get(move || async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    wait.notified().await;
                    Json(json!({"system":{}}))
                }),
            ),
    )
    .await;
    let profile =
        json!({"name":"Slow", "kind":"local", "url":format!("{}/slow",s.config.engine_url)});
    s.db()
        .unwrap()
        .execute("INSERT INTO instances VALUES('slow',?,NULL,0)", [profile])
        .unwrap();
    let first = get_json(&s, "/api/instances/statuses?ids=slow%2Cdefault").await;
    assert_eq!(first["pending"], json!(["slow"]));
    assert_eq!(first["errors"], json!({}));
    assert_eq!(first["statuses"]["default"]["status"], "running");
    released.notify_one();
    let result = get_json(&s, "/api/instances/default/status?refresh=false").await;
    assert_eq!(result, first["statuses"]["default"]);
    let second = get_json(&s, "/api/instances/statuses?ids=slow").await;
    assert_eq!(second["statuses"]["slow"]["status"], "running");
    assert_eq!(slow.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn editing_an_instance_replaces_in_flight_results_for_existing_subscribers() {
    let started = Arc::new(Notify::new());
    let released = Arc::new(Notify::new());
    let (signal, wait) = (started.clone(), released.clone());
    let (_data, s) = workspace(
        Router::new()
            .route(
                "/system_stats",
                get(move || async move {
                    signal.notify_one();
                    wait.notified().await;
                    Json(json!({"system":{}}))
                }),
            )
            .route(
                "/new/system_stats",
                get(|| async { Json(json!({"system":{}})) }),
            ),
    )
    .await;
    let state = s.clone();
    let old = tokio::spawn(async move { check(&state, Some("default"), false).await.unwrap() });
    tokio::time::timeout(Duration::from_secs(2), started.notified())
        .await
        .unwrap();
    registry::save(
        s.clone(),
        json!({"name":"New", "kind":"local", "url":format!("{}/new",s.config.engine_url)}),
        Some("default".to_string()),
    )
    .await
    .unwrap();
    let current = tokio::time::timeout(Duration::from_secs(2), check(&s, Some("default"), false))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current["name"], "New");
    released.notify_one();
    assert_eq!(old.await.unwrap(), current);
}

#[tokio::test]
async fn setup_snapshots_preserve_interrupted_installations_and_current_progress() {
    let (data, s) = workspace(Router::new()).await;
    let read = || crate::instances::setup_snapshot(&s, "default");
    assert_eq!(read().await.unwrap()["state"], "");
    std::fs::write(data.path().join("setup-default.pending"), b"install").unwrap();
    assert_eq!(read().await.unwrap()["state"], "interrupted");
    s.instances.get("default").setup.lock().unwrap().state = "install".into();
    assert_eq!(read().await.unwrap()["state"], "install");
}
