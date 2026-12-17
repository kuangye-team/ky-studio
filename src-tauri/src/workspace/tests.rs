use super::*;
use reqwest::{Client, redirect::Policy};
use serde_json::{Value, json};

fn desktop_resources() -> PathBuf {
    PathBuf::from(env!("KY_STUDIO_DESKTOP_RESOURCES"))
}

#[test]
fn desktop_resources_are_packed() {
    assert!(desktop_resources().join("resources.pak").is_file());
}

#[tokio::test]
async fn desktop_resources_account_and_restart() {
    // tauri-build copies these files using the same mappings as the installers.
    let resources = desktop_resources();
    let data = tempfile::tempdir().unwrap();
    let open = || {
        start(
            resources.clone(),
            data.path().into(),
            Arc::new(Updates::new("1.2.3".into(), data.path().into())),
        )
    };
    let (service, entry) = open().await.unwrap();
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .unwrap();
    let bootstrap = async |entry: &Url| {
        let response = client.get(entry.clone()).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        response.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    };
    let cookie = bootstrap(&entry).await;
    let session_url = entry.join("/api/auth/session").unwrap();
    let session = |cookie| {
        client
            .get(session_url.clone())
            .header(header::COOKIE, cookie)
    };
    assert_eq!(
        client
            .get(session_url.clone())
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        session(cookie.clone())
            .header(header::HOST, "example.com")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert!(
        client
            .get(entry.join("/").unwrap())
            .header(header::COOKIE, &cookie)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
            .contains("id=\"root\"")
    );
    let setup = client
        .post(entry.join("/api/auth/setup").unwrap())
        .header(header::COOKIE, &cookie)
        .json(&json!({"username": "desktop-test", "password": "desktop-test-password"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let account = setup.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let combined = format!("{cookie}; {account}");
    let created: Value = client
        .post(entry.join("/api/tokens").unwrap())
        .header(header::COOKIE, &combined)
        .json(&json!({"name":"script","access":"read"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let jobs = entry.join("/api/v1/jobs").unwrap();
    assert_eq!(
        client.get(jobs.clone()).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let script = || {
        client
            .get(jobs.clone())
            .bearer_auth(created["token"].as_str().unwrap())
    };
    assert!(script().send().await.unwrap().status().is_success());
    assert_eq!(
        script()
            .header(header::HOST, "example.com")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    let workflows: Value = client
        .get(entry.join("/api/workflows").unwrap())
        .header(header::COOKIE, combined)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(workflows.as_array().is_some_and(|items| !items.is_empty()));
    service.stop().await;

    let (service, next) = open().await.unwrap();
    assert_eq!(entry.origin(), next.origin());
    assert_eq!(
        session(cookie).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let combined = format!("{}; {account}", bootstrap(&next).await);
    let user: Value = session(combined)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(user["username"], "desktop-test");
    service.stop().await;
}

#[tokio::test]
async fn updater_is_local_only_and_can_reserve_a_restart() {
    let data = tempfile::tempdir().unwrap();
    let updates = Arc::new(Updates::new("2.1.0".into(), data.path().into()));
    let (service, entry) = start(desktop_resources(), data.path().into(), updates.clone())
        .await
        .unwrap();
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .unwrap();
    let bootstrap = client.get(entry.clone()).send().await.unwrap();
    let cookie = bootstrap.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let url = entry.join(updates::PATH).unwrap();
    let origin = entry.origin().ascii_serialization();
    let post = || {
        client
            .post(url.clone())
            .header(header::COOKIE, cookie)
            .json(&json!({"action":"check"}))
    };
    assert_eq!(
        client.get(url.clone()).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(post().send().await.unwrap().status(), StatusCode::FORBIDDEN);
    assert_eq!(
        post()
            .header(header::ORIGIN, "https://example.org")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );

    let read = client
        .get(url.clone())
        .header(header::COOKIE, cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(read.headers()[header::CACHE_CONTROL], "no-store");
    let expected = json!({"version": "2.1.0", "enabled": false, "status":"idle", "automatic":false, "available_version":null, "progress":null, "downloaded":0});
    assert_eq!(read.json::<Value>().await.unwrap(), expected);
    assert_eq!(
        post()
            .header(header::ORIGIN, &origin)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap(),
        expected
    );
    assert_eq!(
        client
            .post(url)
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, &origin)
            .json(&json!({"action":"auto"}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let write = updates.begin_write().unwrap();
    assert_eq!(
        updates.restart_guard(&service).unwrap_err().0,
        StatusCode::CONFLICT
    );
    drop(write);
    let restarting = updates.restart_guard(&service).unwrap();
    let sign_out = || {
        client
            .post(entry.join("/api/auth/logout").unwrap())
            .header(header::COOKIE, cookie)
    };
    assert_eq!(
        sign_out().send().await.unwrap().status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    drop(restarting);
    assert!(sign_out().send().await.unwrap().status().is_success());
    service.stop().await;
    assert!(updates.restart_guard(&service).is_err());
}
