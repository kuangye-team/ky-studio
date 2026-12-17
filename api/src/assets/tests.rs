use super::*;
use crate::{AppState, Config, error::Result};
use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::StatusCode,
};
use serde_json::{Value, json};
use std::io::Write;
use tower::ServiceExt;

fn workspace() -> Result<(tempfile::TempDir, AppState)> {
    let dir = tempfile::tempdir()?;
    let state = AppState::open(Config {
        data_dir: dir.path().into(),
        engine_url: "http://127.0.0.1:1".into(),
        engine_dir: String::new(),
        ..Config::from_env()?
    })?;
    Ok((dir, state))
}

async fn request(state: &AppState, suffix: &str, status: StatusCode) -> Value {
    let request = Request::get(format!("/api/assets{suffix}"))
        .body(Body::empty())
        .unwrap();
    let response = routes()
        .with_state(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), status, "{suffix}");
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn pages_filter_before_count_and_resolve_off_page_media() -> Result<()> {
    let (_dir, state) = workspace()?;
    let db = state.db()?;
    let revision = || {
        db.query_row("SELECT assets_revision FROM activity", [], |row| {
            row.get::<_, i64>(0)
        })
    };
    for i in 0..36 {
        insert(
            &db,
            &json!({
                "id": i.to_string(), "filename": format!("{i}.png"),
                "name": if i < 30 { format!("Design_{i}%.png") } else { format!("test-{i}.png") },
                "mime":"image/png","size":17, "created_at":"2026-11-01",
                "origin":if i < 24 { "input" } else { "generated" },
                "kind":if i % 2 == 0 { "image" } else { "video" },
            }),
        )?;
    }
    assert_eq!(revision()?, 36);
    let terms = json!({"status":"conditional","policies":[{"version":"v1"}]});
    db.execute(
        "INSERT INTO retained_asset_licenses(asset_id,snapshot) VALUES('35',?)",
        [&terms],
    )?;
    let page = request(&state, "", StatusCode::OK).await;
    assert_eq!(page["total"], 36);
    assert_eq!(page["next_offset"], 30);
    assert_eq!(page["items"].as_array().unwrap().len(), 30);
    assert_eq!(page["items"][0]["id"], "35");
    assert!(page["items"][0].get("license").is_none());
    assert_eq!(
        request(&state, "/35", StatusCode::OK).await["license"],
        terms
    );
    assert_eq!(
        Filter::new(None, None).list(&state, Some(1), 0)?[0]["license"],
        terms
    );
    assert_eq!(page["items"][29]["id"], "6");
    let query = "?kind=image&origin=generated&q=%20DESIGN_%20&limit=1&exclude=26%2C5";
    let first = request(&state, query, StatusCode::OK).await;
    assert_eq!(first["total"], 2);
    assert_eq!(first["items"][0]["id"], "28");
    assert_eq!(first["next_offset"], 1);
    let second = request(&state, &format!("{query}&offset=1"), StatusCode::OK).await;
    assert_eq!(second["items"][0]["id"], "24");
    assert!(second["next_offset"].is_null());
    let empty = request(&state, "?offset=100&q=%25", StatusCode::OK).await;
    assert_eq!(empty, json!({"total":30, "items":[], "next_offset":null}));
    let detail = request(&state, "/1", StatusCode::OK).await;
    assert_eq!(detail["url"], "/api/assets/1/file");
    assert!(detail.get("filename").is_none());
    for query in ["?limit=0", "?limit=101", "?kind=invalid", "?origin=invalid"] {
        request(&state, query, StatusCode::UNPROCESSABLE_ENTITY).await;
    }
    db.execute("UPDATE assets SET name='changed.png' WHERE id='1'", [])?;
    delete(&state, "1")?;
    assert_eq!(revision()?, 38);
    request(&state, "/1", StatusCode::NOT_FOUND).await;
    Ok(())
}

#[tokio::test]
async fn image_preview_is_saved_on_upload_cached_and_deleted() -> Result<()> {
    let (_dir, state) = workspace()?;
    let mut file = tempfile::NamedTempFile::new_in(state.config.data_dir.join("media"))?;
    // A wide, solid-color BMP exercises resizing without another encoder in the test.
    let width = 960u32;
    let height = 240u32;
    let size = 54 + width * height * 3;
    let mut bmp = vec![0; size as usize];
    bmp[..2].copy_from_slice(b"BM");
    for (at, n) in [(2, size), (10, 54), (14, 40), (18, width), (22, height)] {
        bmp[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    bmp[26] = 1;
    bmp[28] = 24;
    file.write_all(&bmp)?;
    let media = upload(
        &state,
        Incoming {
            name: "sample.bmp".into(),
            file,
            size: u64::from(size),
        },
    )
    .await?;
    let id = media["id"].as_str().unwrap();
    let db = state.db()?;
    let count = || {
        db.query_row("SELECT count(*) FROM asset_posters", [], |row| {
            row.get::<_, i64>(0)
        })
    };
    assert_eq!(count()?, 1);
    let original = path(&state, &asset(&db, id)?);
    assert_eq!(std::fs::read(&original)?, bmp);
    let jpeg = poster::generate(&state, id).await?;
    assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]));
    let frame = jpeg.windows(2).position(|p| p == [0xff, 0xc0]).unwrap();
    assert_eq!(&jpeg[frame + 5..frame + 9], &[0, 120, 1, 224]); // 480 x 120
    db.execute("DELETE FROM asset_posters", [])?;
    assert_eq!(poster::generate(&state, id).await?, jpeg);
    std::fs::remove_file(original)?;
    assert_eq!(poster::generate(&state, id).await?, jpeg);
    delete(&state, id)?;
    assert_eq!(count()?, 0);
    assert_eq!(
        poster::generate(&state, id).await.unwrap_err().0,
        StatusCode::NOT_FOUND
    );
    Ok(())
}
