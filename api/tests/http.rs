use axum::{
    Json, Router,
    extract::{Path as RoutePath, Query, State},
    routing::{get, post},
};
use reqwest::{
    Client, Method, Response, StatusCode, header,
    multipart::{Form, Part},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use studio_api::{AppState, Config, router};
use tempfile::TempDir;

struct Server {
    url: String,
    task: tokio::task::JoinHandle<()>,
}
impl Server {
    async fn start(router: Router) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { url, task }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
struct Studio {
    state: AppState,
    server: Server,
    client: Client,
    data: TempDir,
}
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned()
}
impl Studio {
    async fn new(engine: &str) -> Self {
        Self::with_sources(engine, vec![format!("{engine}/latest.json")]).await
    }
    async fn with_sources(engine: &str, sources: Vec<String>) -> Self {
        let data = tempfile::tempdir().unwrap();
        let config = Config {
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            data_dir: data.path().into(),
            web_dir: data.path().join("web"),
            resource_dir: root(),
            max_file_bytes: 1024 * 1024,
            latest_json_urls: sources.iter().map(|url| url.parse().unwrap()).collect(),
            engine_url: engine.into(),
            engine_dir: String::new(),
        };
        let state = AppState::open(config).unwrap();
        let server = Server::start(router(state.clone())).await;
        Self {
            state,
            server,
            client: Client::builder().no_proxy().build().unwrap(),
            data,
        }
    }
    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.server.url))
    }
    async fn setup(&self) -> String {
        let r = self
            .request(Method::POST, "/api/auth/setup")
            .json(&json!({"username":"creator-é","password":"abc-12345678"}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        r.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    }
    async fn call(
        &self,
        cookie: &str,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Response {
        let mut req = self.request(method, path).header(header::COOKIE, cookie);
        if let Some(v) = body {
            req = req.json(v)
        }
        req.send().await.unwrap()
    }
}
async fn body(r: Response) -> Value {
    let status = r.status();
    let bytes = r.bytes().await.unwrap();
    assert!(
        status.is_success(),
        "{status} {}",
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).unwrap()
}

async fn next_event(stream: &mut Response, name: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut buffer = Vec::new();
        loop {
            let chunk = stream.chunk().await.unwrap().expect("event stream closed");
            buffer.extend_from_slice(&chunk);
            while let Some(end) = buffer.windows(2).position(|pair| pair == b"\n\n") {
                let bytes: Vec<u8> = buffer.drain(..end + 2).collect();
                let frame = std::str::from_utf8(&bytes).unwrap();
                if frame.lines().any(|line| line == format!("event: {name}")) {
                    let data = frame
                        .lines()
                        .find_map(|line| line.strip_prefix("data: "))
                        .unwrap();
                    return serde_json::from_str(data).unwrap();
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {name}"))
}

#[tokio::test]
async fn workspace_stream_shares_snapshots_and_expires_with_the_session() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let checks = Arc::new(AtomicUsize::new(0));
    let counter = checks.clone();
    let engine = Server::start(Router::new().route(
        "/system_stats",
        get(move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Json(json!({"system":{}}))
        }),
    ))
    .await;
    let studio = Studio::new(&engine.url).await;
    let path = "/api/events";
    assert_eq!(studio.call("", Method::GET, path, None).await.status(), 401);
    let cookie = studio.setup().await;
    let open = || {
        studio
            .request(Method::GET, path)
            .header(header::COOKIE, &cookie)
            .header(header::ACCEPT_ENCODING, "gzip")
            .send()
    };
    let mut first = open().await.unwrap();
    assert_eq!(first.headers()[header::CONTENT_TYPE], "text/event-stream");
    assert_eq!(first.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(first.headers()["x-accel-buffering"], "no");
    assert!(!first.headers().contains_key(header::CONTENT_ENCODING));
    let snapshot = next_event(&mut first, "status").await;
    assert_eq!(snapshot["statuses"]["default"]["status"], "running");
    let mut second = open().await.unwrap();
    assert_eq!(next_event(&mut second, "status").await, snapshot);
    assert_eq!(checks.load(Ordering::SeqCst), 1);
    let logout = studio
        .call(&cookie, Method::POST, "/api/auth/logout", None)
        .await;
    assert_eq!(logout.status(), 204);
    for stream in [&mut first, &mut second] {
        tokio::time::timeout(Duration::from_secs(2), async {
            while stream.chunk().await.unwrap().is_some() {}
        })
        .await
        .expect("revoked session kept streaming");
    }
}

#[tokio::test]
async fn workspace_stream_publishes_registry_setup_and_media_changes() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let mut instances = studio.call(&cookie, Method::GET, "/api/events", None).await;
    let initial = next_event(&mut instances, "instances").await;
    assert_eq!(initial["instances"].as_array().unwrap().len(), 1);
    let profile = json!({"kind":"local", "name":"Second", "url":"http://127.0.0.1:2"});
    let saved = body(
        studio
            .call(&cookie, Method::POST, "/api/instances", Some(&profile))
            .await,
    )
    .await;
    let updated = next_event(&mut instances, "instances").await;
    assert_eq!(updated["instances"][1], saved);
    let mut setup = studio
        .call(
            &cookie,
            Method::GET,
            "/api/events?all=true&setup=default",
            None,
        )
        .await;
    let progress = next_event(&mut setup, "setup").await;
    assert_eq!(progress["instance_id"], "default");
    assert_eq!(progress["progress"]["state"], "");
    let mut activity = studio.call(&cookie, Method::GET, "/api/events", None).await;
    let before = next_event(&mut activity, "activity").await;
    let uploaded = studio
        .request(Method::POST, "/api/assets")
        .header(header::COOKIE, &cookie)
        .multipart(Form::new().part(
            "file",
            Part::bytes(b"test".to_vec()).file_name("sample.txt"),
        ))
        .send()
        .await
        .unwrap();
    let asset = body(uploaded).await;
    let after = next_event(&mut activity, "activity").await;
    assert_ne!(before["assets_revision"], after["assets_revision"]);
    assert_eq!(before["revision"], after["revision"]);
    let path = format!("/api/assets/{}", asset["id"].as_str().unwrap());
    assert_eq!(
        studio
            .call(&cookie, Method::DELETE, &path, None)
            .await
            .status(),
        204
    );
    assert_ne!(
        after["assets_revision"],
        next_event(&mut activity, "activity").await["assets_revision"]
    );
    studio.state.stop_events();
    tokio::time::timeout(Duration::from_secs(2), activity.bytes())
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn gzip_negotiates_static_files_and_json_without_changing_content() {
    use flate2::{Compression, read::GzDecoder, write::GzEncoder};
    use std::io::{Read, Write};

    let studio = Studio::new("http://127.0.0.1:1").await;
    let web = &studio.state.config.web_dir;
    fs::create_dir_all(web).unwrap();
    let source = "/* workspace */\n".repeat(64);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(source.as_bytes()).unwrap();
    let sidecar = encoder.finish().unwrap();
    for name in ["index.html", "app.js"] {
        fs::write(web.join(name), &source).unwrap();
        fs::write(web.join(format!("{name}.gz")), &sidecar).unwrap();
    }
    fs::write(web.join("app.css"), &source).unwrap();

    for path in ["/", "/app.js", "/app.css", "/api/v1/openapi.json"] {
        let request = |encoding| {
            studio
                .request(Method::GET, path)
                .header(header::ACCEPT_ENCODING, encoding)
                .send()
        };
        let plain = request("gzip;q=0").await.unwrap();
        let encoded = request("gzip").await.unwrap();
        for response in [&plain, &encoded] {
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(response.headers()[header::VARY], "accept-encoding");
        }
        assert!(!plain.headers().contains_key(header::CONTENT_ENCODING));
        assert_eq!(encoded.headers()[header::CONTENT_ENCODING], "gzip");
        let gzip = encoded.bytes().await.unwrap();
        if matches!(path, "/" | "/app.js") {
            assert_eq!(gzip, sidecar);
        }
        let mut decoded = Vec::new();
        GzDecoder::new(&gzip[..]).read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, plain.bytes().await.unwrap());
    }

    let range = studio
        .request(Method::GET, "/app.js")
        .header(header::ACCEPT_ENCODING, "gzip")
        .header(header::RANGE, "bytes=0-255")
        .send()
        .await
        .unwrap();
    assert_eq!(range.status(), StatusCode::PARTIAL_CONTENT);
    assert!(!range.headers().contains_key(header::CONTENT_ENCODING));
    assert_eq!(range.bytes().await.unwrap(), &source.as_bytes()[..256]);
}

#[tokio::test]
async fn gzip_skips_media_fonts_and_tiny_responses() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let web = &studio.state.config.web_dir;
    fs::create_dir_all(web).unwrap();
    for path in [
        "/cover.webp",
        "/clip.mp4",
        "/song.mp3",
        "/font.woff2",
        "/api/health",
    ] {
        if path != "/api/health" {
            fs::write(web.join(&path[1..]), [0; 1024]).unwrap();
        }
        let response = studio
            .request(Method::GET, path)
            .header(header::ACCEPT_ENCODING, "gzip")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert!(!response.headers().contains_key(header::CONTENT_ENCODING));
    }
}

#[tokio::test]
async fn latest_release_shares_checks_and_keeps_the_manifest_intact() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let manifest = json!({"version":"1.2.3","notes":"Release","platforms":{
        "darwin-aarch64":{"url":"https://example.org/update","signature":"signed"}
    }});
    let upstream = manifest.clone();
    let server = Server::start(Router::new().route(
        "/latest.json",
        get(move || {
            count.fetch_add(1, Ordering::SeqCst);
            let data = upstream.clone();
            async move { Json(data) }
        }),
    ))
    .await;
    let studio = Studio::new(&server.url).await;
    let check = || {
        studio
            .request(Method::GET, "/api/latest?url=http://127.0.0.1:1")
            .send()
    };
    let (a, b) = tokio::join!(check(), check());
    for response in [a, b] {
        let response = response.unwrap();
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(body(response).await, manifest);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn latest_release_tries_sources_in_order_and_caches_the_first_valid_manifest() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let server = Server::start(Router::new().route(
        "/{source}",
        get(move |RoutePath(source): RoutePath<String>| {
            seen.lock().unwrap().push(source.clone());
            async move {
                let mut manifest = json!({"version":"1.2.3","platforms":{
                    "windows-x86_64":{"url":"https://example.org/update","signature":"signed"}
                }});
                match source.as_str() {
                    "error" => return (StatusCode::BAD_GATEWAY, String::new()),
                    "empty" => return (StatusCode::NO_CONTENT, String::new()),
                    "html" => return (StatusCode::OK, "<html>Error</html>".into()),
                    "bad-version" => manifest["version"] = json!("latest"),
                    "bad-package" => {
                        manifest["platforms"]["windows-x86_64"]["signature"] = json!("")
                    }
                    "mirror" => manifest["notes"] = json!("mirror"),
                    "unused" => manifest["version"] = json!("9.0.0"),
                    _ => unreachable!(),
                }
                (StatusCode::OK, manifest.to_string())
            }
        }),
    ))
    .await;
    let paths = [
        "error",
        "empty",
        "html",
        "bad-version",
        "bad-package",
        "mirror",
        "unused",
    ];
    let sources = paths
        .iter()
        .map(|path| format!("{}/{path}", server.url))
        .collect();
    let studio = Studio::with_sources(&server.url, sources).await;
    for _ in 0..2 {
        let response = studio
            .request(Method::GET, "/api/latest")
            .send()
            .await
            .unwrap();
        assert_eq!(body(response).await["notes"], "mirror");
    }
    assert_eq!(*calls.lock().unwrap(), paths[..paths.len() - 1]);
}

#[tokio::test]
async fn latest_release_does_not_wait_for_a_stalled_primary() {
    let server = Server::start(Router::new().route(
        "/{source}",
        get(|RoutePath(source): RoutePath<String>| async move {
            if source == "primary" {
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            Json(json!({"version":"1.2.3","notes":source,"platforms":{
                "windows-x86_64":{"url":"https://example.org/update","signature":"signed"}
            }}))
        }),
    ))
    .await;
    let sources = ["primary", "mirror"].map(|name| format!("{}/{name}", server.url));
    let studio = Studio::with_sources(&server.url, sources.into()).await;
    let manifest = tokio::time::timeout(Duration::from_secs(2), studio.state.latest_release(Some))
        .await
        .expect("the mirror should win before the primary responds")
        .unwrap();
    assert_eq!(manifest["notes"], "mirror");
}

#[tokio::test]
async fn latest_release_rejects_invalid_or_excessive_upstream_data() {
    for value in [
        "<html>error</html>".to_owned(),
        r#"{"version":"1.2.3"}"#.into(),
        r#"{"version":"1.2.3","platforms":{}}"#.into(),
        json!({"version":"1.2.3","notes":"x".repeat(256*1024),"platforms":{
            "darwin-aarch64":{"url":"https://example.org/update","signature":"signed"}
        }})
        .to_string(),
    ] {
        let server =
            Server::start(Router::new().route("/latest.json", get(move || async move { value })))
                .await;
        let studio = Studio::new(&server.url).await;
        let response = studio
            .request(Method::GET, "/api/latest")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
}

#[tokio::test]
async fn setup_and_login_protect_all_documented_api_operations() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let spec = body(
        studio
            .request(Method::GET, "/openapi.json")
            .send()
            .await
            .unwrap(),
    )
    .await;
    let parameter = regex::Regex::new(r"\{[^}]+\}").unwrap();
    for (path, operations) in spec["paths"].as_object().unwrap() {
        for (method, op) in operations.as_object().unwrap() {
            if op.get("security").is_none() {
                continue;
            }
            let concrete = parameter.replace_all(path, "missing");
            let reply = studio
                .request(method.to_uppercase().parse().unwrap(), &concrete)
                .send()
                .await
                .unwrap();
            assert_eq!(reply.status(), 401, "{method} {path}");
        }
    }
    let creds = json!({"username":"creator-é","password":"abc-12345678"});
    let cross = studio
        .request(Method::POST, "/api/auth/setup")
        .header("sec-fetch-site", "cross-site")
        .json(&creds)
        .send()
        .await
        .unwrap();
    assert_eq!(cross.status(), 403);
    let send = || {
        studio
            .request(Method::POST, "/api/auth/setup")
            .json(&creds)
            .send()
    };
    let (a, b) = tokio::join!(send(), send());
    let (a, b) = (a.unwrap(), b.unwrap());
    let (winner, loser) = if a.status().is_success() {
        (a, b)
    } else {
        (b, a)
    };
    assert_eq!(loser.status(), 409);
    let cookie = winner.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let session = body(
        studio
            .call(cookie, Method::GET, "/api/auth/session", None)
            .await,
    )
    .await;
    assert_eq!(session["username"], "creator-é");
    assert_eq!(
        studio
            .call(cookie, Method::POST, "/api/auth/logout", None)
            .await
            .status(),
        204
    );
    assert_eq!(
        studio
            .call(cookie, Method::GET, "/api/jobs", None)
            .await
            .status(),
        401
    );
    assert_eq!(
        studio
            .call("", Method::POST, "/api/auth/login", Some(&creds))
            .await
            .status(),
        200
    );
}

#[tokio::test]
async fn account_changes_require_the_current_password_and_preserve_the_active_session() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let update = |data| {
        studio
            .request(Method::POST, "/api/auth/account")
            .header(header::COOKIE, &cookie)
            .json(&data)
            .send()
    };
    let login = |username, password| {
        studio
            .request(Method::POST, "/api/auth/login")
            .json(&json!({ "username": username, "password": password }))
            .send()
    };
    let original = "abc-12345678";
    let new = "changed-password";
    for change in [
        json!({"username":"renamed","current_password":"incorrect","new_password":new}),
        json!({"username":"  ","current_password":original}),
        json!({"username":"renamed","current_password":original,"new_password":"short"}),
    ] {
        assert_eq!(update(change).await.unwrap().status(), 422);
    }
    assert_eq!(
        body(
            update(json!({"username":" renamed ","current_password":original}))
                .await
                .unwrap()
        )
        .await["username"],
        "renamed"
    );
    assert_eq!(login("creator-é", original).await.unwrap().status(), 401);
    let other = login("renamed", original)
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let other_cookie = other.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_eq!(
        update(json!({"username":"renamed","current_password":original,"new_password":new}))
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        body(
            studio
                .call(&cookie, Method::GET, "/api/auth/session", None)
                .await
        )
        .await["username"],
        "renamed"
    );
    assert_eq!(
        studio
            .call(other_cookie, Method::GET, "/api/jobs", None)
            .await
            .status(),
        401
    );
    assert_eq!(login("renamed", original).await.unwrap().status(), 401);
    assert_eq!(login("renamed", new).await.unwrap().status(), 200);
}

#[tokio::test]
async fn library_documents_can_be_filtered_read_and_deleted() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    for (name, mime) in [
        ("notes.TXT", "text/plain"),
        ("draft.md", "text/markdown"),
        (
            "script.docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
    ] {
        let uploaded = studio
            .request(Method::POST, "/api/assets")
            .header(header::COOKIE, &cookie)
            .multipart(Form::new().part("file", Part::text("Sample").file_name(name)))
            .send()
            .await
            .unwrap();
        assert_eq!(uploaded.status(), 201);
        let asset = body(uploaded).await;
        assert_eq!(asset["kind"], "document");
        assert_eq!(asset["mime"], mime);
        let list = studio
            .call(&cookie, Method::GET, "/api/assets?kind=document", None)
            .await;
        assert_eq!(body(list).await["items"], json!([asset]));
        let file = studio
            .call(&cookie, Method::GET, asset["url"].as_str().unwrap(), None)
            .await;
        assert_eq!(file.headers()[header::CONTENT_TYPE], mime);
        assert_eq!(file.text().await.unwrap(), "Sample");
        let path = format!("/api/assets/{}", asset["id"].as_str().unwrap());
        assert_eq!(
            studio
                .call(&cookie, Method::DELETE, &path, None)
                .await
                .status(),
            204
        );
    }
}

const FFMPEG: &str = "/api/components/ffmpeg";

#[tokio::test]
async fn ffmpeg_settings_require_sign_in_and_reject_invalid_choices() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    for method in [Method::GET, Method::POST] {
        assert_eq!(studio.call("", method, FFMPEG, None).await.status(), 401);
    }
    for choice in [
        json!({"action":"system","directory":"relative/bin"}),
        json!({"action":"system","directory":studio.data.path().join("missing")}),
        json!({"action":"download","source":"https://example.invalid/ffmpeg"}),
        json!({"action":"downloaded"}),
    ] {
        let response = studio
            .call(&cookie, Method::POST, FFMPEG, Some(&choice))
            .await;
        assert!(response.status().is_client_error(), "{choice}");
    }
    let settings = body(studio.call(&cookie, Method::GET, FFMPEG, None).await).await;
    assert_eq!(settings["mode"], "system");
    assert_eq!(settings["source"], "auto");
    assert_eq!(settings["download"]["source"], Value::Null);
    assert_eq!(settings["directory"], "");
    assert_eq!(settings["download"]["status"], "idle");
    for tool in ["ffmpeg", "ffprobe"] {
        assert_eq!(
            settings["downloaded"][tool],
            json!({"path":null,"version":null})
        );
    }
}

#[tokio::test]
async fn missing_ffmpeg_blocks_image_and_video_jobs_but_not_audio() {
    let mut studio = Studio::new("http://127.0.0.1:1").await;
    let dir = studio.data.path().join("components/ffmpeg");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("settings.json"),
        json!({"mode":"downloaded","directory":"","source":"auto"}).to_string(),
    )
    .unwrap();
    studio.state = AppState::open(studio.state.config.clone()).unwrap();
    studio.server = Server::start(router(studio.state.clone())).await;
    let cookie = studio.setup().await;
    for (capability, operation) in [
        ("image.generate", "text_to_image"),
        ("video.generate", "text_to_video"),
    ] {
        let request = json!({"capability":capability,"operation":operation,"prompt":"A lake"});
        for path in ["/api/jobs/validate", "/api/jobs"] {
            let response = studio
                .call(&cookie, Method::POST, path, Some(&request))
                .await;
            assert_eq!(response.status(), StatusCode::CONFLICT);
            let detail = response.json::<Value>().await.unwrap();
            assert!(
                detail["detail"]
                    .as_str()
                    .unwrap()
                    .contains("Settings → Components")
            );
        }
    }
    let jobs = body(studio.call(&cookie, Method::GET, "/api/jobs", None).await).await;
    assert_eq!(jobs["total"], 0);
    let audio = json!({"capability":"audio.generate","operation":"text_to_speech",
        "prompt":"Hello there.","params":{"speaker":"Aiden"}});
    let check = studio
        .call(&cookie, Method::POST, "/api/jobs/validate", Some(&audio))
        .await;
    assert_eq!(body(check).await["valid"], true);
}

#[cfg(unix)]
#[tokio::test]
async fn ffmpeg_folder_is_verified_saved_and_used_until_auto_detection_is_restored() {
    let mut studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap().join("Media tools");
    fs::create_dir(&dir).unwrap();
    let choice = json!({"action":"system","directory":dir});
    let link_tool = |tool: &str| {
        let path = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|folder| folder.join(tool))
            .find(|path| path.is_file())
            .unwrap();
        std::os::unix::fs::symlink(path, dir.join(tool)).unwrap();
    };
    let save = || studio.call(&cookie, Method::POST, FFMPEG, Some(&choice));
    link_tool("ffmpeg");
    assert!(
        save().await.status().is_client_error(),
        "ffprobe is missing"
    );
    link_tool("ffprobe");
    assert_eq!(body(save().await).await["directory"], choice["directory"]);

    studio.state = AppState::open(studio.state.config.clone()).unwrap();
    studio.server = Server::start(router(studio.state.clone())).await;
    let settings = body(studio.call(&cookie, Method::GET, FFMPEG, None).await).await;
    assert_eq!(settings["directory"], choice["directory"]);
    for tool in ["ffmpeg", "ffprobe"] {
        assert_eq!(settings["system"][tool]["path"], json!(dir.join(tool)));
        assert!(
            settings["system"][tool]["version"]
                .as_str()
                .is_some_and(|v| !v.is_empty())
        );
    }

    let clip = upload_test_clip(&studio, &cookie).await;
    let poster = format!("/api/assets/{}/poster", clip["id"].as_str().unwrap());
    let cover = || studio.call(&cookie, Method::GET, &poster, None);
    fs::remove_file(dir.join("ffmpeg")).unwrap();
    let partial = body(studio.call(&cookie, Method::GET, FFMPEG, None).await).await;
    assert_eq!(
        partial["system"]["ffmpeg"],
        json!({"path":null,"version":null})
    );
    assert_eq!(partial["system"]["ffprobe"], settings["system"]["ffprobe"]);
    let incomplete = studio
        .call(&cookie, Method::POST, FFMPEG, Some(&choice))
        .await;
    assert_eq!(incomplete.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!cover().await.status().is_success());
    let image =
        json!({"capability":"image.generate","operation":"text_to_image","prompt":"A lake"});
    let check = || studio.call(&cookie, Method::POST, "/api/jobs/validate", Some(&image));
    assert_eq!(check().await.status(), StatusCode::CONFLICT);
    let auto = json!({"action":"system","directory":""});
    let reply = studio
        .call(&cookie, Method::POST, FFMPEG, Some(&auto))
        .await;
    let settings = body(reply).await;
    assert_eq!(settings["directory"], "");
    for tool in ["ffmpeg", "ffprobe"] {
        assert!(settings["system"][tool]["version"].is_string());
        assert!(Path::new(settings["system"][tool]["path"].as_str().unwrap()).is_file());
    }
    assert_eq!(cover().await.status(), 200);
    assert_eq!(body(check().await).await["valid"], true);
}

async fn upload_test_clip(studio: &Studio, cookie: &str) -> Value {
    let clip = tokio::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=48x32",
            "-frames:v",
            "1",
            "-c:v",
            "mpeg4",
            "-f",
            "matroska",
            "pipe:1",
        ])
        .output()
        .await
        .unwrap();
    assert!(clip.status.success());
    let uploaded = studio
        .request(Method::POST, "/api/assets")
        .header(header::COOKIE, cookie)
        .multipart(Form::new().part("file", Part::bytes(clip.stdout).file_name("frame.mkv")))
        .send()
        .await
        .unwrap();
    body(uploaded).await
}

#[tokio::test]
async fn custom_video_dimensions_are_checked_against_the_uploaded_clip() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let clip = upload_test_clip(&studio, &cookie).await;
    for (x, y, valid) in [
        (720, 480, true),
        (360, 240, true),
        (640, 360, false),
        (768, 512, true),
        (3240, 2160, true),
        (719, 480, false),
    ] {
        let request = json!({
            "workflow_id":"v2v/minimax-h3-redraw","capability":"video.edit","operation":"edit_video",
            "inputs":[{"role":"source_video","asset_id":clip["id"]}],"prompt":"Make it rain",
            "params":{"edit_size":"custom","edit_width":x,"edit_height":y}
        });
        let response = studio
            .call(&cookie, Method::POST, "/api/jobs/validate", Some(&request))
            .await;
        if valid {
            assert_eq!(body(response).await["valid"], true);
        } else {
            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        }
    }
}

#[tokio::test]
async fn video_edit_validation_chooses_a_recipe_with_the_supplied_inputs() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let asset = body(
        studio
            .request(Method::POST, "/api/assets")
            .header(header::COOKIE, &cookie)
            .multipart(Form::new().part("file", Part::text("source").file_name("source.mp4")))
            .send()
            .await
            .unwrap(),
    )
    .await;
    let mut request = json!({
        "capability":"video.edit","operation":"erase","prompt":"Remove the cone in @video1.",
        "inputs":[{"role":"source_video","asset_id":asset["id"]}]
    });
    let upscale = json!({
        "capability":"video.edit","operation":"upscale","prompt":"",
        "inputs":request["inputs"]
    });
    let checked = body(
        studio
            .call(&cookie, Method::POST, "/api/jobs/validate", Some(&upscale))
            .await,
    )
    .await;
    assert_eq!(checked["valid"], true);
    assert!(checked["workflow_id"].as_str().unwrap().starts_with("v2v/"));
    let mut removed = request.clone();
    removed["operation"] = "style_transfer".into();
    let response = studio
        .call(&cookie, Method::POST, "/api/jobs/validate", Some(&removed))
        .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    // Tracking derives its target from the description, including on automatic selection.
    let checked = body(
        studio
            .call(&cookie, Method::POST, "/api/jobs/validate", Some(&request))
            .await,
    )
    .await;
    assert!(
        checked["workflow_id"]
            .as_str()
            .unwrap()
            .starts_with("v2v/minimax-h3-erase")
    );
    request["workflow_id"] = "v2v/ltx-2.5-erase".into();
    let checked = body(
        studio
            .call(&cookie, Method::POST, "/api/jobs/validate", Some(&request))
            .await,
    )
    .await;
    assert_eq!(checked["valid"], true);
    let mut repair = request.clone();
    repair.as_object_mut().unwrap().remove("workflow_id");
    repair["operation"] = "restore".into();
    for (prompt, adapter) in [("faded film", "restore"), ("out of focus", "deblur")] {
        repair["prompt"] = prompt.into();
        let check = body(
            studio
                .call(&cookie, Method::POST, "/api/jobs/validate", Some(&repair))
                .await,
        )
        .await;
        assert!(
            check["workflow_id"]
                .as_str()
                .unwrap()
                .starts_with(&format!("v2v/ltx-2.5-{adapter}"))
        );
    }
    request["operation"] = "reference_edit".into();
    let unsupported = studio
        .call(&cookie, Method::POST, "/api/jobs/validate", Some(&request))
        .await;
    assert_eq!(unsupported.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn video_cover_is_generated_once_and_deleted_with_the_asset() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let asset = upload_test_clip(&studio, &cookie).await;
    let path = format!("/api/assets/{}", asset["id"].as_str().unwrap());
    let poster = format!("{path}/poster");
    let get = || studio.call(&cookie, Method::GET, &poster, None);
    let (first, second) = tokio::join!(get(), get());
    assert_eq!(first.status(), 200);
    assert_eq!(first.headers()[header::CONTENT_TYPE], "image/jpeg");
    let jpeg = first.bytes().await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]));
    assert_eq!(second.bytes().await.unwrap(), jpeg);
    let db = rusqlite::Connection::open(studio.data.path().join("studio.sqlite3")).unwrap();
    let count = || {
        db.query_row("SELECT COUNT(*) FROM asset_posters", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert_eq!(count(), 1);
    assert_eq!(
        studio
            .call(&cookie, Method::DELETE, &path, None)
            .await
            .status(),
        204
    );
    assert_eq!(get().await.status(), 404);
    assert_eq!(count(), 0);
}

#[tokio::test]
async fn local_model_edits_use_the_selected_instance_and_revision() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let install = studio.data.path().join("comfy");
    let folder = install.join("models/loras/style-é");
    fs::create_dir_all(&folder).unwrap();
    fs::write(install.join("main.py"), "").unwrap();
    let profile = json!({"kind":"local","name":"Offline instance","directory":install,"url":"http://127.0.0.1:1"});
    let instance = body(
        studio
            .call(&cookie, Method::POST, "/api/instances", Some(&profile))
            .await,
    )
    .await;
    let path = format!("/api/instances/{}", instance["id"].as_str().unwrap());
    let library = format!("{path}/models");
    let status = body(
        studio
            .call(&cookie, Method::GET, &format!("{path}/status"), None)
            .await,
    )
    .await;
    assert_eq!(status["can_start"], true);
    let catalog = body(studio.call(&cookie, Method::GET, &library, None).await).await;
    assert_eq!(catalog["destinations"], json!(["loras"]));
    assert_eq!(catalog["items"][0]["path"], "loras");
    let folders = format!("{library}?folder=loras&folders_only=true");
    let branch = body(studio.call(&cookie, Method::GET, &folders, None).await).await;
    assert_eq!(branch["destinations"], json!(["loras", "loras/style-é"]));
    assert_eq!(branch["revision"], catalog["revision"]);
    let revision = catalog["revision"].as_str().unwrap();
    let upload = |version: &str| {
        studio
            .request(Method::POST, &format!("{library}/upload"))
            .header(header::IF_MATCH, version)
            .header(header::COOKIE, &cookie)
            .multipart(
                Form::new()
                    .part("file", Part::bytes(b"model".to_vec()).file_name("test.pt"))
                    .text("folder", "loras/style-é"),
            )
            .send()
    };
    assert_eq!(upload("\"stale\"").await.unwrap().status(), 412);
    assert_eq!(upload(revision).await.unwrap().status(), 204);
    assert_eq!(upload(revision).await.unwrap().status(), 409);
    let from = json!({"path":"loras/style-é/test.pt","new_name":"new.pt"});
    assert_eq!(
        studio
            .call(&cookie, Method::PATCH, &library, Some(&from))
            .await
            .status(),
        204
    );
    let to = json!({"path":"loras/style-é/new.pt"});
    assert_eq!(fs::read(folder.join("new.pt")).unwrap(), b"model");
    assert_eq!(
        studio
            .call(&cookie, Method::DELETE, &library, Some(&to))
            .await
            .status(),
        204
    );
    let settings = json!({"file_paths":{"vae:flux2-vae:bf16":"/home/ComfyUI/models/vae/extra/test.safetensors"}});
    assert_eq!(
        studio
            .call(
                &cookie,
                Method::PATCH,
                &format!("{path}/model-paths"),
                Some(&settings)
            )
            .await
            .status(),
        200
    );
    let edited = body(
        studio
            .call(&cookie, Method::PUT, &path, Some(&profile))
            .await,
    )
    .await;
    assert_eq!(edited["file_paths"], settings["file_paths"]);
    let model = body(
        studio
            .call(
                &cookie,
                Method::GET,
                &format!("{path}/model-files?workflow_id=t2i/flux-2-klein-4b"),
                None,
            )
            .await,
    )
    .await;
    assert!(
        model["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == "extra/test.safetensors")
    );
    let active = body(
        studio
            .call(&cookie, Method::POST, &format!("{path}/activate"), None)
            .await,
    )
    .await;
    assert_eq!(active["active_id"], instance["id"]);
    assert_eq!(
        studio
            .call(&cookie, Method::DELETE, &path, None)
            .await
            .status(),
        409
    );
}

#[derive(Clone, Default)]
struct MockComfy {
    prompt: Arc<Mutex<Option<Value>>>,
}
#[tokio::test]
async fn accepted_job_can_be_collected_after_restart_without_resubmission() {
    submit_and_collect_job(None).await;
}

#[tokio::test]
async fn submission_uses_the_latest_connected_client_when_available() {
    submit_and_collect_job(Some(json!({"client_id": "comfy-browser"}))).await;
    submit_and_collect_job(Some(json!({"client_id": null}))).await;
}

async fn submit_and_collect_job(active: Option<Value>) {
    let remote = MockComfy::default();
    let mut app = Router::new();
    if let Some(reply) = active.clone() {
        app = app.route(
            "/studio-manager/active-client",
            get(async move || Json(reply)),
        );
    }
    let mock=Server::start(app
        .route("/system_stats",get(||async{Json(json!({"system":{"os":"linux"}}))}))
        .route("/object_info/{class}",get(|RoutePath(class):RoutePath<String>|async move{
            let signatures:Value=serde_json::from_str(include_str!("../resources/node_signatures.json")).unwrap();Json(json!({&class:signatures[&class]}))
        }))
        .route("/upload/image",post(|body: axum::body::Bytes| async move {
            assert!(!body.is_empty());
            Json(json!({"name":"reference.png","subfolder":"uploaded"}))
        }))
        .route("/prompt",post(|State(m):State<MockComfy>,Json(v):Json<Value>|async move{
            let mut prompt=m.prompt.lock().unwrap();assert!(prompt.is_none());let id=v["prompt_id"].clone();*prompt=Some(v);Json(json!({"prompt_id":id}))
        }))
        .route("/queue",get(||async{Json(json!({"queue_running":[],"queue_pending":[]}))}))
        .route("/history/{id}",get(|RoutePath(id):RoutePath<String>|async move{Json(json!({id:{"status":{"completed":true},"outputs":{"1":{"audio":[{"filename":"mix.wav","type":"output"}]}}}}))}))
        .route("/view",get(||async{b"RIFFsimulated export".as_slice()})).with_state(remote.clone())).await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let public = active.is_none();
    let token = body(
        studio
            .call(
                &cookie,
                Method::POST,
                "/api/tokens",
                Some(&json!({"name":"automation","access":"all"})),
            )
            .await,
    )
    .await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let call = |method: Method, path: &str| {
        if public {
            studio
                .request(method, &format!("/api/v1{path}"))
                .bearer_auth(&token)
        } else {
            studio
                .request(method, &format!("/api{path}"))
                .header(header::COOKIE, &cookie)
        }
    };
    let png=base64::Engine::decode(&base64::engine::general_purpose::STANDARD,"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/l9sAAAAASUVORK5CYII=").unwrap();
    let upload = call(Method::POST, "/assets")
        .multipart(Form::new().part("file", Part::bytes(png).file_name("image-é.png")))
        .send()
        .await
        .unwrap();
    let asset = body(upload).await;
    if public {
        let path = format!("/assets/{}", asset["id"].as_str().unwrap());
        assert_eq!(
            body(call(Method::GET, &path).send().await.unwrap()).await,
            asset
        );
        let page = body(
            call(Method::GET, "/assets?kind=image&origin=input&limit=1")
                .send()
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(page["items"][0]["id"], asset["id"]);
        assert_eq!(page["next_offset"], Value::Null);
        assert!(
            body(call(Method::GET, "/assets?offset=1").send().await.unwrap()).await["items"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    let mut request = json!({"workflow_id":"i2i/qwen-image-2.1","capability":"image.edit","operation":"edit_image","prompt":"Modify Image","inputs":[{"role":"source_image","asset_id":asset["id"]}],"params":{"seed":17}});
    let encoder = "text_encoders:qwen3vl:8b:int8_convrot";
    let alternate = "qwen/qwen3vl_8b_bf16.safetensors";
    if public {
        request["file_paths"] = json!({(encoder): "../qwen3vl_8b_bf16.safetensors"});
        let invalid = call(Method::POST, "/jobs/validate")
            .json(&request)
            .send()
            .await
            .unwrap();
        assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
        request["file_paths"] = json!({(encoder): alternate});
    }
    let check = body(
        call(Method::POST, "/jobs/validate")
            .json(&request)
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(check["engine_checked"], true);
    assert_eq!(check["license"]["status"], "restricted");
    assert_eq!(check["license"]["policies"][0]["id"], "qwen-research");
    request["reviewed_licenses"] = json!(["qwen-research@outdated"]);
    let changed = call(Method::POST, "/jobs")
        .json(&request)
        .send()
        .await
        .unwrap();
    assert_eq!(changed.status(), 409);
    let detail = changed.json::<Value>().await.unwrap();
    assert_eq!(detail["detail"]["code"], "license_review");
    assert_eq!(detail["detail"]["license"], check["license"]);
    assert_eq!(
        body(call(Method::GET, "/jobs").send().await.unwrap()).await,
        json!({"items":[],"total":0,"next_offset":null})
    );
    request["reviewed_licenses"] = check["license"]["review_keys"].clone();
    assert!(remote.prompt.lock().unwrap().is_none());
    let job = body(
        call(Method::POST, "/jobs")
            .header("Idempotency-Key", "first")
            .json(&request)
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(job["workflow_id"], "i2i/qwen-image-2.1@int8_convrot");
    assert_eq!(job["license"], check["license"]);
    assert_eq!(job["inputs"], request["inputs"]);
    assert_eq!(job["status"], "queued");
    assert_eq!(job.get("ended_at"), Some(&Value::Null));
    if public {
        let replay = body(
            call(Method::POST, "/jobs")
                .header("Idempotency-Key", "first")
                .json(&request)
                .send()
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(job["id"], replay["id"]);
        for (field, value) in [
            ("prompt", json!("Something else")),
            ("file_paths", json!({})),
        ] {
            let mut changed = request.clone();
            changed[field] = value;
            assert_eq!(
                call(Method::POST, "/jobs")
                    .header("Idempotency-Key", "first")
                    .json(&changed)
                    .send()
                    .await
                    .unwrap()
                    .status(),
                409
            );
        }
    }
    let graph = remote.prompt.lock().unwrap().clone().unwrap();
    assert_eq!(graph["prompt_id"], job["id"]);
    if public {
        assert_eq!(graph["prompt"]["453"]["inputs"]["clip_name"], alternate);
        assert_eq!(
            graph["prompt"]["454"]["inputs"]["vae_name"],
            "qwen_image_2.1_vae_bf16.safetensors"
        );
    }
    let expected_client = active.as_ref().and_then(|v| v["client_id"].as_str());
    assert_eq!(
        graph["client_id"].as_str(),
        expected_client.or(job["id"].as_str())
    );
    assert_eq!(
        graph["workflow_metadata"]["workflow_id"],
        job["workflow_id"]
    );
    assert_eq!(
        graph["extra_data"]["extra_pnginfo"]["studio_workflow_id"],
        job["workflow_id"]
    );
    assert!(
        graph["prompt"]
            .as_object()
            .unwrap()
            .values()
            .any(|n| n["inputs"]["image"] == "uploaded/reference.png")
    );
    assert_eq!(
        studio
            .call(
                &cookie,
                Method::DELETE,
                &format!("/api/assets/{}", asset["id"].as_str().unwrap()),
                None
            )
            .await
            .status(),
        409
    );
    let restored = AppState::open(studio.state.config.clone()).unwrap();
    let worker = restored.start_worker().unwrap();
    let service = Server::start(router(restored.clone())).await;
    let result = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let reply = studio
                .client
                .get(format!(
                    "{}/api{}/jobs/{}",
                    service.url,
                    if public { "/v1" } else { "" },
                    job["id"].as_str().unwrap()
                ))
                .bearer_auth(&token)
                .header(header::COOKIE, &cookie)
                .send()
                .await
                .unwrap();
            let job = body(reply).await;
            if job["status"] == "completed" {
                break job;
            }
            assert_ne!(job["status"], "failed", "{job}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert!(result["ended_at"].is_string());
    assert_eq!(result["ended_at"], result["updated_at"]);
    let output = &result["outputs"][0];
    let page = body(
        call(Method::GET, "/jobs?status=completed&limit=1")
            .send()
            .await
            .unwrap(),
    )
    .await;
    let summary = &page["items"][0];
    assert_eq!(summary["id"], job["id"]);
    assert_eq!(summary["outputs"][0]["url"], output["url"]);
    assert!(summary.get("license").is_none() && summary["outputs"][0].get("license").is_none());
    assert_eq!(output["license"], job["license"]);
    assert_eq!(output["job_id"], job["id"]);
    assert_eq!(output["origin"], "generated");
    let path = output["url"]
        .as_str()
        .unwrap()
        .strip_prefix(if public { "/api/v1" } else { "/api" })
        .unwrap();
    let file = call(Method::GET, path).send().await.unwrap();
    assert_eq!(file.status(), StatusCode::OK);
    assert_eq!(
        file.bytes().await.unwrap().as_ref(),
        b"RIFFsimulated export"
    );
    worker.stop().await;
}

#[tokio::test]
async fn deleting_job_history_keeps_media_and_rejects_active_jobs() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let db = rusqlite::Connection::open(studio.data.path().join("studio.sqlite3")).unwrap();
    for status in [
        "queued",
        "dispatching",
        "running",
        "cancelling",
        "completed",
        "cancelled",
        "failed",
    ] {
        db.execute(
            "INSERT INTO jobs VALUES(?1,'workflow','tts','','[]','{}',?1,NULL,NULL,'now','now')",
            [status],
        )
        .unwrap();
        db.execute("INSERT INTO job_instances VALUES(?,'default')", [status])
            .unwrap();
        db.execute(
            "INSERT INTO job_intents VALUES(?,'audio.generate','text_to_speech','[]')",
            [status],
        )
        .unwrap();
        db.execute("INSERT INTO job_model_paths VALUES(?,'{}')", [status])
            .unwrap();
    }
    db.execute("INSERT INTO assets VALUES('output','sample.wav','sample.wav','audio','generated','audio/wav',8,'now','completed')", []).unwrap();
    for status in ["queued", "dispatching", "running", "cancelling"] {
        assert_eq!(
            studio
                .call(
                    &cookie,
                    Method::DELETE,
                    &format!("/api/jobs/{status}"),
                    None
                )
                .await
                .status(),
            StatusCode::CONFLICT
        );
    }
    for status in ["completed", "failed", "cancelled"] {
        let path = format!("/api/jobs/{status}");
        assert_eq!(
            studio
                .call(&cookie, Method::DELETE, &path, None)
                .await
                .status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            studio
                .call(&cookie, Method::GET, &path, None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        for table in ["job_instances", "job_intents", "job_model_paths"] {
            assert_eq!(
                db.query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE job_id=?"),
                    [status],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
                0
            );
        }
    }
    let assets = body(studio.call(&cookie, Method::GET, "/api/assets", None).await).await;
    assert_eq!(assets["total"], 1);
    assert_eq!(assets["items"][0]["id"], "output");
    assert!(assets["items"][0]["job_id"].is_null());
}

#[tokio::test]
async fn manual_and_console_cancellations_sync_to_job_history() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mock = Server::start(Router::new()
        .route("/api/jobs/{id}/cancel", post(|State(calls): State<Arc<Mutex<Vec<String>>>>, RoutePath(id): RoutePath<String>| async move {
            calls.lock().unwrap().push(id.clone());
            match id.as_str() {
                "remote-pending" | "remote-running" => (StatusCode::OK, Json(json!({"cancelled":true}))),
                "remote-finished" => (StatusCode::OK, Json(json!({"cancelled":false}))),
                _ => (StatusCode::SERVICE_UNAVAILABLE, Json(json!({}))),
            }
        }))
        .route("/queue", get(|| async { Json(json!({"queue_running":[], "queue_pending":[[0,"remote-other"]]})) }))
        .route("/history/{id}", get(|RoutePath(id): RoutePath<String>| async move {
            let event = match id.as_str() {
                "remote-console-stop" | "remote-running" => "execution_interrupted",
                "remote-error" => "execution_error",
                "remote-finished" => return Json(json!({id: {"status":{"completed":true}, "outputs":{"1":{"audio":[{"filename":"mix.wav"}]}}}})),
                _ => return Json(json!({})),
            };
            Json(json!({id: {"status":{"status_str":"error","completed":false,"messages":[[event,{}]]}}}))
        }))
        .route("/view", get(|| async { b"RIFFsimulated export".as_slice() }))
        .with_state(calls.clone())).await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let db = rusqlite::Connection::open(studio.data.path().join("studio.sqlite3")).unwrap();
    for (id, status) in [
        ("upload", "queued"),
        ("pending", "queued"),
        ("running", "running"),
        ("console-stop", "running"),
        ("console-remove", "queued"),
        ("finished", "running"),
        ("error", "running"),
        ("other", "queued"),
        ("unacknowledged", "dispatching"),
    ] {
        let remote = (id != "upload").then(|| format!("remote-{id}"));
        db.execute("INSERT INTO jobs VALUES(?, 'workflow', 't2i', '', '[]', '{}', ?, ?, NULL, 'now', 'now')",
            rusqlite::params![id, status, remote]).unwrap();
        db.execute(
            "INSERT INTO job_instances SELECT ?,id FROM instances WHERE active=1",
            [id],
        )
        .unwrap();
    }
    for (id, expected) in [
        ("upload", "cancelled"),
        ("pending", "cancelling"),
        ("running", "cancelling"),
        ("running", "cancelling"),
    ] {
        let job = body(
            studio
                .call(
                    &cookie,
                    Method::POST,
                    &format!("/api/jobs/{id}/cancel"),
                    None,
                )
                .await,
        )
        .await;
        assert_eq!(job["status"], expected);
    }
    for (id, expected) in [
        ("finished", StatusCode::CONFLICT),
        ("other", StatusCode::SERVICE_UNAVAILABLE),
        ("unknown", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            studio
                .call(
                    &cookie,
                    Method::POST,
                    &format!("/api/jobs/{id}/cancel"),
                    None
                )
                .await
                .status(),
            expected
        );
    }
    let worker = studio.state.start_worker().unwrap();
    let jobs = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let jobs = body(studio.call(&cookie, Method::GET, "/api/jobs", None).await).await;
            if jobs["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|job| job["status"] == "cancelled")
                .count()
                == 5
            {
                break jobs;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    worker.stop().await;
    for job in jobs["items"].as_array().unwrap() {
        match job["id"].as_str().unwrap() {
            "finished" => assert_eq!(job["status"], "completed"),
            "other" | "unacknowledged" => assert_eq!(job["status"], "queued"),
            "error" => assert_eq!(job["status"], "failed"),
            _ => {
                assert_eq!(job["status"], "cancelled");
                assert!(job["ended_at"].is_string());
                assert!(job["error"].is_null());
                assert!(job["outputs"].as_array().unwrap().is_empty());
            }
        }
    }
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "remote-pending",
            "remote-running",
            "remote-finished",
            "remote-other"
        ]
    );
}

#[tokio::test]
async fn completion_uses_the_registered_destination_and_tracks_downloads() {
    const TASK_ID: &str = "b3f8ad102fb242cfa35685ac7339898e";
    let tasks = Arc::new(Mutex::new(Vec::<Value>::new()));
    let manager=Router::new()
        .route("/studio-manager/categories",get(||async{Json(json!({"categories":{"diffusion_models":[{"root":"extra","path":"weights","absolute":"/extra/weights","writable":true}]}}))}))
        .route("/studio-manager/catalog/diffusion_models",get(||async{Json(json!({"entries":[]}))}))
        .route("/models/diffusion_models",get(||async{Json(json!([]))}))
        .route("/studio-manager/transfers", get(|State(tasks): State<Arc<Mutex<Vec<Value>>>>| async move {
            Json(json!({"tasks": *tasks.lock().unwrap()}))
        }).post(|State(tasks): State<Arc<Mutex<Vec<Value>>>>, Json(mut target): Json<Value>| async move {
            target["id"] = TASK_ID.into();
            target["status"] = "queued".into();
            target["actions"] = json!(["stop", "discard"]);
            tasks.lock().unwrap().push(target.clone());
            Json(json!({"task":target}))
        }))
        .route("/studio-manager/transfers/{id}", get(|State(tasks): State<Arc<Mutex<Vec<Value>>>>, RoutePath(id): RoutePath<String>| async move {
            assert_eq!(id, TASK_ID);
            let mut task = tasks.lock().unwrap()[0].clone();
            task["received"] = 512.into();
            Json(json!({"task": task}))
        }))
        .route("/studio-manager/transfers/{id}/{action}", post(|State(tasks): State<Arc<Mutex<Vec<Value>>>>, RoutePath((id, action)): RoutePath<(String, String)>| async move {
            assert_eq!(id, TASK_ID);
            let mut tasks = tasks.lock().unwrap();
            let task = &mut tasks[0];
            let (status, next) = match action.as_str() {
                "stop" => ("stopped", "retry"),
                "retry" => ("running", "stop"),
                _ => panic!("Unexpected transfer command"),
            };
            task["status"] = status.into();
            task["actions"] = json!([next, "discard"]);
            Json(json!({"task": task}))
        })).with_state(tasks.clone());
    let engine = Server::start(Router::new().nest("/workspace", manager)).await;
    let studio = Studio::new(&format!("{}/workspace", engine.url)).await;
    let cookie = studio.setup().await;
    let endpoint = "/api/instances/default/model-files";
    let name = "qwen_image_2.1_int8_convrot.safetensors";
    let selection = json!({"workflow_id":"t2i/qwen-image-2.1","file_id":"diffusion_models:qwen-image-2.1:7b:int8_convrot","path":format!("/extra/weights/models/{name}")});
    let result = body(
        studio
            .call(
                &cookie,
                Method::POST,
                &format!("{endpoint}/completion"),
                Some(&selection),
            )
            .await,
    )
    .await;
    assert_eq!(result["exists"], false);
    assert_eq!(result["can_upload"], true);
    assert_eq!(result["can_download"], true);
    let mut download = selection.clone();
    download["url"] = "https://example.invalid/unlisted".into();
    assert_eq!(
        studio
            .call(
                &cookie,
                Method::POST,
                &format!("{endpoint}/download"),
                Some(&download)
            )
            .await
            .status(),
        422
    );
    let sources = result["file"]["download_urls"].as_array().unwrap();
    assert!(sources.iter().all(|s| s["label"] != "HF Mirror"));
    let original = sources[0]["url"].as_str().unwrap();
    assert!(original.starts_with("https://huggingface.co/"));
    let mut automatic = selection.clone();
    automatic["automatic"] = true.into();
    automatic["mirror_bases"] = json!(["https://mirror.example/hg/", "https://mirror.example/hg"]);
    let auto = body(
        studio
            .call(
                &cookie,
                Method::POST,
                &format!("{endpoint}/download"),
                Some(&automatic),
            )
            .await,
    )
    .await;
    assert_eq!(auto["url"], original);
    assert_eq!(auto["sha256"], sources[0]["sha256"]);
    assert_eq!(auto["name"], name);
    let choices = auto["alternatives"].as_array().unwrap();
    assert_eq!(choices.len(), sources.len());
    for (choice, source) in choices.iter().zip(&sources[1..]) {
        assert_eq!(choice["url"], source["url"]);
        assert_eq!(choice["sha256"], source["sha256"]);
        assert!(choice.get("anonymous").is_none());
    }
    assert_eq!(
        choices.last().unwrap(),
        &json!({
            "url": original.replacen("https://huggingface.co", "https://mirror.example/hg", 1),
            "anonymous": true, "sha256": sources[0]["sha256"],
        })
    );
    tasks.lock().unwrap().clear();
    download["url"] = original.into();
    download["mirror_base"] = "https://mirror.example/hg/".into();
    let response = studio
        .request(Method::POST, &format!("{endpoint}/download"))
        .header(header::COOKIE, &cookie)
        .header(header::IF_MATCH, result["revision"].as_str().unwrap())
        .json(&download)
        .send()
        .await
        .unwrap();
    let task = body(response).await;
    assert_eq!(task["kind"], "download");
    assert_eq!(
        task["url"],
        original.replacen("https://huggingface.co", "https://mirror.example/hg", 1)
    );
    assert_eq!(task["anonymous"], true);
    assert_eq!(task["sha256"], result["file"]["download_urls"][0]["sha256"]);
    assert!(task["sha256"].is_string());
    assert_eq!(task["root"], "extra");
    assert_eq!(task["path"], "weights/models");
    assert_eq!(task["name"], name);
    let result = body(
        studio
            .call(
                &cookie,
                Method::POST,
                &format!("{endpoint}/completion"),
                Some(&selection),
            )
            .await,
    )
    .await;
    assert_eq!(result["task"], task);
    let transfer = format!("{endpoint}/transfers/{TASK_ID}");
    let progress = body(studio.call(&cookie, Method::GET, &transfer, None).await).await;
    assert_eq!(progress["id"], TASK_ID);
    assert_eq!(progress["received"], 512);
    let events = format!("/api/events?transfer_instance=default&transfer={TASK_ID}");
    let mut stream = studio.call(&cookie, Method::GET, &events, None).await;
    assert_eq!(
        next_event(&mut stream, "transfer").await,
        json!({"instance_id":"default", "id":TASK_ID, "task":progress})
    );
    for (action, status) in [("stop", "stopped"), ("retry", "running")] {
        let result = body(
            studio
                .call(&cookie, Method::POST, &format!("{transfer}/{action}"), None)
                .await,
        )
        .await;
        assert_eq!(result["status"], status);
        assert_eq!(result["id"], TASK_ID);
        let update = next_event(&mut stream, "transfer").await;
        assert_eq!(update["task"]["status"], status);
        assert_eq!(update["task"]["id"], TASK_ID);
        let details = body(
            studio
                .call(
                    &cookie,
                    Method::POST,
                    &format!("{endpoint}/completion"),
                    Some(&selection),
                )
                .await,
        )
        .await;
        assert_eq!(details["task"], result);
    }
    drop(stream);
    // Unrelated package installs and cancelled uploads cannot mask an active file upload.
    *tasks.lock().unwrap() = ["install", "upload", "upload"]
        .into_iter()
        .enumerate()
        .map(|(i, kind)| {
            json!({
                "kind":kind,"root":"extra","path":"weights/models","name":name,"id":i.to_string(),
                "status":if i == 1 { "stopped" } else { "running" }, "actions": []
            })
        })
        .collect();
    let details = body(
        studio
            .call(
                &cookie,
                Method::POST,
                &format!("{endpoint}/completion"),
                Some(&selection),
            )
            .await,
    )
    .await;
    assert_eq!(details["task"]["id"], "2");
}

#[tokio::test]
async fn file_and_package_uploads_share_the_transfer_endpoint() {
    let manager = Router::new()
        .route(
            "/studio-manager/categories",
            get(|| async {
                Json(json!({"categories":{
                    "loras":[{"root":"shared","path":"styles","absolute":"/shared/styles","writable":true}],
                    "TTS":[{"root":"models","path":"TTS","absolute":"/models/TTS","writable":true}]
                }}))
            }),
        )
        .route(
            "/studio-manager/voice-package",
            get(|| async {
                Json(json!({"ready":false,"storage":{"root":"models","path":"TTS/VoxCPM2"}}))
            }),
        )
        .route(
            "/studio-manager/transfers",
            post(|Query(query): Query<Value>, headers: axum::http::HeaderMap, data: axum::body::Bytes| async move {
                assert_eq!(headers[header::CONTENT_TYPE], "application/octet-stream");
                let status = match query["kind"].as_str().unwrap() {
                    "upload" => {
                        assert_eq!(query["root"], "shared");
                        assert_eq!(query["path"], "styles/test");
                        assert_eq!(query["name"], "example.pt");
                        match data.as_ref() {
                            b"conflict" => return (StatusCode::CONFLICT, Json(json!({"error":"Busy"}))),
                            b"cancelled" => "stopped",
                            b"model" => "completed",
                            _ => panic!("Unexpected file"),
                        }
                    }
                    "install" => {
                        assert_eq!(query["root"], "models");
                        assert_eq!(query["path"], "TTS/VoxCPM2");
                        let core: Value = serde_json::from_str(query["core"].as_str().unwrap()).unwrap();
                        assert!(core.as_array().unwrap().contains(&json!(["model.safetensors"])));
                        assert_eq!(data.as_ref(), b"archive");
                        "queued"
                    }
                    _ => panic!("Unexpected transfer kind"),
                };
                (StatusCode::OK, Json(json!({"ok":true,"task":{"kind":query["kind"],"id":"example","status":status}})))
            }),
        );
    let engine = Server::start(manager).await;
    let studio = Studio::new(&engine.url).await;
    let cookie = studio.setup().await;
    let upload = |data: &str| {
        studio
            .request(Method::POST, "/api/instances/default/models/upload")
            .header(header::COOKIE, &cookie)
            .multipart(Form::new().text("folder", "loras/test").part(
                "file",
                Part::bytes(data.as_bytes().to_vec()).file_name("example.pt"),
            ))
            .send()
    };
    assert_eq!(
        upload("model").await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        upload("conflict").await.unwrap().status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        upload("cancelled").await.unwrap().status(),
        StatusCode::BAD_GATEWAY
    );
    let task = body(
        studio
            .request(Method::POST, "/api/instances/default/model-files/upload")
            .header(header::COOKIE, &cookie)
            .multipart(
                Form::new()
                    .text("workflow_id", "tts/voxcpm2")
                    .text("file_id", "voxcpm-model")
                    .text("path", "full")
                    .part(
                        "file",
                        Part::bytes(b"archive".to_vec()).file_name("model.zip"),
                    ),
            )
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(task["kind"], "install");
    assert_eq!(task["status"], "queued");
}

#[tokio::test]
async fn voice_design_validation_uses_studio_and_core_nodes() {
    let engine = Server::start(
        Router::new()
            .route(
                "/system_stats",
                get(|| async { Json(json!({"system":{"os":"linux"}})) }),
            )
            .route(
                "/object_info/{class}",
                get(|RoutePath(class): RoutePath<String>| async move {
                    let signatures: Value =
                        serde_json::from_str(include_str!("../resources/node_signatures.json"))
                            .unwrap();
                    Json(json!({&class: signatures[&class]}))
                }),
            ),
    )
    .await;
    let studio = Studio::new(&engine.url).await;
    let cookie = studio.setup().await;
    let request = json!({
        "workflow_id": "vd/qwen3-tts", "capability":"audio.design", "operation":"voice_design",
        "prompt":"This is the first line to preview.", "inputs":[],
        "params":{"voice_description":"A calm voice with a slightly lower pitch."}
    });
    let checked = body(
        studio
            .call(&cookie, Method::POST, "/api/jobs/validate", Some(&request))
            .await,
    )
    .await;
    assert_eq!(checked["engine_checked"], true);
    assert_eq!(checked["workflow_id"], "vd/qwen3-tts");
}

#[tokio::test]
async fn plugin_inventory_uses_only_standard_routes_without_either_manager() {
    let unexpected = Arc::new(Mutex::new(Vec::new()));
    let seen = unexpected.clone();
    let backend = Server::start(
        Router::new()
            .route(
                "/extensions",
                get(|| async { Json(json!(["/extensions/WebOnly/index.js"])) }),
            )
            .route(
                "/object_info/{class}",
                get(|RoutePath(class): RoutePath<String>| async move {
                    Json(match class.as_str() {
                        "UnetLoaderGGUF" => {
                            json!({class:{"python_module":"custom_nodes.comfyui-gguf-reboot"}})
                        }
                        "SaveImageWebsocket" => {
                            json!({class:{"python_module":"custom_nodes.websocket_image_save"}})
                        }
                        _ => json!({}),
                    })
                }),
            )
            .fallback(move |uri: axum::http::Uri| async move {
                if !matches!(
                    uri.path(),
                    "/v2/manager/version" | "/manager/version" | "/system_stats"
                ) {
                    seen.lock().unwrap().push(uri.path().to_owned());
                }
                StatusCode::NOT_FOUND
            }),
    )
    .await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let inventory = body(
        studio
            .call(&cookie, Method::GET, "/api/instances/default/plugins", None)
            .await,
    )
    .await;
    let plugins = inventory["plugins"].as_array().unwrap();
    assert_eq!(*unexpected.lock().unwrap(), Vec::<String>::new());
    assert_eq!(plugins.len(), 5);
    for name in ["comfyui-gguf-reboot", "websocket_image_save", "WebOnly"] {
        assert!(
            plugins
                .iter()
                .any(|p| p["name"] == name && p["status"] == "enabled")
        );
    }
    assert!(
        plugins
            .iter()
            .any(|p| p["name"] == "ComfyUI-Studio-Manager" && p["status"] == "unknown")
    );
}

#[tokio::test]
async fn plugin_inventory_distinguishes_gguf_forks_in_the_same_checkout_folder() {
    for reboot in [false, true] {
        let backend = Server::start(
            Router::new()
                .route(
                    "/extensions",
                    get(|| async { Json(json!(["/extensions/ComfyUI-GGUF/index.js"])) }),
                )
                .route(
                    "/object_info/{class}",
                    get(move |RoutePath(class): RoutePath<String>| async move {
                        if class == "UnetLoaderGGUF"
                            || reboot && class == "UnetLoaderGGUFDynamicVRAM"
                        {
                            Json(json!({class:{"python_module":"custom_nodes.ComfyUI-GGUF"}}))
                        } else {
                            Json(json!({}))
                        }
                    }),
                ),
        )
        .await;
        let studio = Studio::new(&backend.url).await;
        let cookie = studio.setup().await;
        let data = body(
            studio
                .call(&cookie, Method::GET, "/api/instances/default/plugins", None)
                .await,
        )
        .await;
        let plugins = data["plugins"].as_array().unwrap();
        let plugin = plugins
            .iter()
            .find(|p| p["id"] == "comfyui-gguf-reboot")
            .unwrap();
        assert_eq!(plugin["status"], if reboot { "enabled" } else { "unknown" });
        assert_eq!(
            plugins
                .iter()
                .any(|p| p["name"] == "ComfyUI-GGUF" && p["required"] == false),
            !reboot
        );
    }
}

#[tokio::test]
async fn plugin_inventory_uses_remote_declarations_for_unversioned_packs() {
    let backend = Server::start(
        Router::new()
            .route("/v2/manager/version", get(|| async { "V4.5" }))
            .route(
                "/studio-manager/instance",
                get(|uri: axum::http::Uri| async move {
                    assert_eq!(uri.query(), Some("include=plugin_versions"));
                    Json(json!({"manager":{"network_mode":"public"}, "plugin_versions":{
                        "comfyui-studio-manager":"1.0.3", "renamed":"26.12.09",
                        "extra":"0.1", "web_only":"v2.0", "unused":"3.0"
                    }}))
                }),
            )
            .route(
                "/v2/customnode/installed",
                get(|| async {
                    Json(json!({
                        "ComfyUI-Studio-Manager":{"enabled":true,"ver":"unknown","invalid_installation":true},
                        "Renamed":{"enabled":true,"ver":"unknown","cnr_id":"comfyui-gguf-reboot"},
                        "Extra":{"enabled":true,"ver":"1.2"}
                    }))
                }),
            )
            .route(
                "/extensions",
                get(|| async { Json(json!(["/extensions/Web_Only/index.js"])) }),
            ),
    )
    .await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let data = body(
        studio
            .call(&cookie, Method::GET, "/api/instances/default/plugins", None)
            .await,
    )
    .await;
    let plugins = data["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 5);
    for (name, version) in [
        ("ComfyUI-Studio-Manager", "1.0.3"),
        ("comfyui-gguf-reboot", "26.12.09"),
        ("Extra", "1.2"),
        ("Web_Only", "2.0"),
    ] {
        let plugin = plugins.iter().find(|v| v["name"] == name).unwrap();
        assert_eq!(plugin["version"], version);
    }
}

#[tokio::test]
async fn plugin_inventory_and_runtime_arguments_work_with_only_an_instance_url() {
    let backend = Server::start(
        Router::new()
            .route("/v2/manager/version", get(|| async { "V4.5.1-beta.2" }))
            .route(
                "/object_info/StudioQwenTTS",
                get(|| async {
                    Json(json!({"StudioQwenTTS":{"python_module":"custom_nodes.ComfyUI-Studio-Manager"}}))
                }),
            )
            .route(
                "/v2/customnode/installed",
                get(|| async {
                    Json(json!({
                        "ComfyUI-Studio-Manager":{"enabled":true, "ver":"0.1.0"},
                        "ExternalOnly":{"enabled":true, "ver":"2.1.0"},
                        "comfyui-gguf-reboot":{"enabled":true, "ver":"unknown"},
                        "Another Addon":{"enabled":true, "ver":"e98ec4afb0d917b2848d1454b160395e805e7522"},
                        "test-addon":{"enabled":false, "ver":"v1.0.1"}
                    }))
                }),
            )
            .route(
                "/extensions",
                get(|| async {
                    Json(json!([
                        "/extensions/core/a.js",
                        "/extensions/comfyui-gguf-reboot/a.js",
                        "/extensions/Another%20Addon/b.js"
                    ]))
                }),
            )
            .route(
                "/system_stats",
                get(|| async { Json(json!({"system":{"argv":["main.py","--port","8180"]}})) }),
            ),
    )
    .await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let p = body(
        studio
            .call(&cookie, Method::GET, "/api/instances/default/plugins", None)
            .await,
    )
    .await;
    let plugins = p["plugins"].as_array().unwrap();
    assert_eq!(plugins.iter().filter(|v| v["required"] == true).count(), 3);
    assert_eq!(plugins.len(), 6);
    for (name, status, version) in [
        ("ComfyUI-Manager", "enabled", Some("4.5.1-beta.2")),
        ("comfyui-gguf-reboot", "enabled", None),
        ("Another Addon", "enabled", None),
        ("test-addon", "disabled", Some("1.0.1")),
        ("ComfyUI-Studio-Manager", "enabled", Some("0.1.0")),
        ("ExternalOnly", "installed", Some("2.1.0")),
    ] {
        let plugin = plugins.iter().find(|v| v["name"] == name).unwrap();
        assert_eq!(plugin["status"], status);
        assert_eq!(plugin.get("version"), version.map(Value::from).as_ref());
        assert_eq!(plugin["can_install"], false);
        assert_eq!(plugin["can_reinstall"], false);
    }
    let denied = studio
        .call(
            &cookie,
            Method::POST,
            "/api/instances/default/plugins/comfyui-gguf-reboot/reinstall",
            None,
        )
        .await;
    assert_eq!(denied.status(), StatusCode::CONFLICT);
    let d = body(
        studio
            .call(&cookie, Method::GET, "/api/instances/default/details", None)
            .await,
    )
    .await;
    assert_eq!(
        d["launch"],
        json!({"source":"running","args":["--port","8180"]})
    );
}

#[tokio::test]
async fn plugin_online_actions_check_policy_and_wait_for_manager_results() {
    let mode = Arc::new(Mutex::new("public"));
    let network = mode.clone();
    let task = Arc::new(Mutex::new(Value::Null));
    let installed = task.clone();
    let received = task.clone();
    let history = task.clone();
    let backend = Server::start(
        Router::new()
            .route("/v2/manager/version", get(|| async { "V4.5" }))
            .route("/studio-manager/instance", get(move || async move {
                Json(json!({"manager":{"network_mode":*network.lock().unwrap(),"security_level":"normal"}}))
            }))
            .route("/v2/customnode/installed", get(move || async move {
                let mut packs = json!({"ComfyUI-Studio-Manager":{"enabled":true,"ver":"unknown"}});
                if !installed.lock().unwrap().is_null() {
                    packs["renamed"] = json!({"enabled":true,"cnr_id":"comfyui-gguf-reboot"});
                }
                Json(packs)
            }))
            .route("/v2/manager/queue/status", get(|| async {
                Json(json!({"pending_count":0,"in_progress_count":0,"is_processing":false}))
            }))
            .route("/v2/manager/queue/task",post(move |Json(body):Json<Value>| async move {
                *received.lock().unwrap() = body;
                StatusCode::OK
            }))
            .route("/v2/manager/queue/start",post(|Json(_):Json<Value>| async {StatusCode::OK}))
            .route("/v2/manager/queue/history",get(move |uri:axum::http::Uri| async move {
                let task = history.lock().unwrap();
                let id = task["ui_id"].as_str().unwrap();
                assert_eq!(uri.query().unwrap(),format!("ui_id={id}"));
                let status = if task["kind"] == "reinstall" && task["params"]["id"] == "comfyui-gguf-reboot" {
                    "error"
                } else {
                    "success"
                };
                Json(json!({"history":{"ui_id":id,"status":{"completed":true,"status_str":status}}}))
            }))
    ).await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let url = "/api/instances/default/plugins";
    let data = body(studio.call(&cookie, Method::GET, url, None).await).await;
    assert_eq!(data["network"]["current"], "public");
    assert_eq!(data["network"]["editable"], false);
    let denied = studio
        .call(
            &cookie,
            Method::PUT,
            &format!("{url}/network"),
            Some(&json!({"mode":"offline"})),
        )
        .await;
    assert_eq!(denied.status(), StatusCode::CONFLICT);
    let find = |id: &str| {
        data["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()
    };
    assert_eq!(find("comfyui-gguf-reboot")["can_online_install"], true);
    assert_eq!(find("comfyui-gguf-reboot")["can_install"], false);
    assert_eq!(find("comfyui-gguf-reboot")["can_online_reinstall"], false);
    assert_eq!(find("comfyui-manager")["can_online_reinstall"], false);
    let manager = find("comfyui-studio-manager");
    assert_eq!(manager["can_online_install"], false);
    assert_eq!(manager["can_online_reinstall"], true);
    assert_eq!(manager["registry_version"], "1.0.3");
    assert!(manager["online_reason"].is_null());
    let install = format!("{url}/comfyui-gguf-reboot/online_install");
    for blocked in ["offline", "private", "unknown"] {
        *mode.lock().unwrap() = blocked;
        assert_eq!(
            studio
                .call(&cookie, Method::POST, &install, None)
                .await
                .status(),
            StatusCode::CONFLICT
        );
        assert!(task.lock().unwrap().is_null());
    }
    *mode.lock().unwrap() = "personal_cloud";
    let result = body(studio.call(&cookie, Method::POST, &install, None).await).await;
    assert_eq!(result["status"], "pending");
    assert_eq!(task.lock().unwrap()["params"]["id"], "comfyui-gguf-reboot");
    assert_eq!(task.lock().unwrap()["params"]["selected_version"], "latest");
    assert_eq!(result["can_online_reinstall"], true);
    assert_eq!(result["can_reinstall"], false);
    let reinstall = format!("{url}/comfyui-gguf-reboot/online_reinstall");
    assert_eq!(
        studio
            .call(&cookie, Method::POST, &reinstall, None)
            .await
            .status(),
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(task.lock().unwrap()["kind"], "reinstall");
    assert_eq!(task.lock().unwrap()["params"]["id"], "comfyui-gguf-reboot");
    let studio_manager = format!("{url}/comfyui-studio-manager/online_reinstall");
    let result = body(
        studio
            .call(&cookie, Method::POST, &studio_manager, None)
            .await,
    )
    .await;
    assert_eq!(result["status"], "pending");
    let task = task.lock().unwrap();
    assert_eq!(task["kind"], "reinstall");
    assert_eq!(task["params"]["id"], "comfyui-studio-manager");
    assert_eq!(task["params"]["selected_version"], "1.0.3");
    assert_eq!(task["params"]["version"], "1.0.3");
}

#[tokio::test]
async fn plugin_network_distinguishes_running_and_saved_modes() {
    let backend = Server::start(
        Router::new()
            .route(
                "/system_stats",
                get(|| async {
                    Json(json!({"system":{"argv":["main.py","--user-directory=data/user"]}}))
                }),
            )
            .route("/v2/manager/version", get(|| async { "V4.5" }))
            .route(
                "/v2/customnode/installed",
                get(|| async { Json(json!({})) }),
            )
            .route(
                "/studio-manager/instance",
                get(|| async {
                    Json(json!({"manager":{"network_mode":"offline","security_level":"normal"}}))
                }),
            ),
    )
    .await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let root = studio.data.path().join("ComfyUI");
    let config = root.join("data/user/__manager/config.ini");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(root.join("main.py"), "").unwrap();
    let original = "[default]\nnetwork_mode = offline\nsecurity_level = normal\n";
    fs::write(&config, original).unwrap();
    body(
        studio
            .call(
                &cookie,
                Method::PUT,
                "/api/instances/default",
                Some(&json!({
                    "kind":"local","name":"Host","url":backend.url,"directory":root
                })),
            )
            .await,
    )
    .await;
    let url = "/api/instances/default/plugins";
    let endpoint = format!("{url}/network");
    let before = body(studio.call(&cookie, Method::GET, url, None).await).await;
    assert_eq!(
        before["network"],
        json!({"current":"offline","saved":"offline","editable":true,"running":true})
    );
    let invalid = studio
        .call(
            &cookie,
            Method::PUT,
            &endpoint,
            Some(&json!({"mode":"keep"})),
        )
        .await;
    assert!(invalid.status().is_client_error());
    assert_eq!(fs::read_to_string(&config).unwrap(), original);
    let saved = body(
        studio
            .call(
                &cookie,
                Method::PUT,
                &endpoint,
                Some(&json!({"mode":"public"})),
            )
            .await,
    )
    .await;
    assert_eq!(saved["saved"], "public");
    assert_eq!(
        fs::read_to_string(config).unwrap(),
        original.replace("offline", "public")
    );
    assert!(!root.join("user/__manager/config.ini").exists());
    let after = body(studio.call(&cookie, Method::GET, url, None).await).await;
    assert_eq!(after["network"]["current"], "offline");
    assert_eq!(after["network"]["saved"], "public");
    assert!(
        after["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["can_online_install"] == false)
    );
}

#[tokio::test]
async fn plugin_versions_prefer_manager_and_fall_back_to_project_metadata() {
    let backend = Server::start(
        Router::new()
            .route("/v2/manager/version", get(|| async { "V4.5" }))
            .route(
                "/v2/customnode/installed",
                get(|| async {
                    Json(json!({
                        "renamed":{"enabled":true, "cnr_id":"comfyui-gguf-reboot", "ver":"1.1.10"},
                        "Extra":{"enabled":true, "ver":"4d907bee61e92c2e65af3bd6383a4e4d356126d1"},
                        "ComfyUI-Studio-Manager":{"enabled":true, "ver":"unknown"}
                    }))
                }),
            )
            .route(
                "/extensions",
                get(|| async {
                    Json(json!([
                        "/extensions/Extra/index.js",
                        "/extensions/renamed/index.js"
                    ]))
                }),
            ),
    )
    .await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let dir = studio.data.path().join("ComfyUI");
    for (name, version) in [
        ("comfyui-gguf-reboot", "0.0.1"),
        ("ComfyUI-Studio-Manager", "0.1.0"),
        (".disabled/OfflineExtra@old", "5.12.2"),
        ("Extra", "1.7.9"),
        ("Unversioned", "unknown"),
    ] {
        let plugin = dir.join("custom_nodes").join(name);
        fs::create_dir_all(&plugin).unwrap();
        fs::write(plugin.join("__init__.py"), "").unwrap();
        fs::write(
            plugin.join("pyproject.toml"),
            format!("[project]\nversion = '{version}'"),
        )
        .unwrap();
    }
    fs::write(dir.join("main.py"), "").unwrap();
    body(
        studio
            .call(
                &cookie,
                Method::PUT,
                "/api/instances/default",
                Some(&json!({"kind":"local","name":"Local","url":backend.url,"directory":dir})),
            )
            .await,
    )
    .await;
    let result = body(
        studio
            .call(&cookie, Method::GET, "/api/instances/default/plugins", None)
            .await,
    )
    .await;
    let plugins = result["plugins"].as_array().unwrap();
    assert!(!plugins.iter().any(|plugin| plugin["name"] == "renamed"));
    assert!(
        plugins.iter().any(|plugin| {
            plugin["id"] == "comfyui-gguf-reboot" && plugin["status"] == "enabled"
        })
    );
    for (name, version) in [
        ("comfyui-gguf-reboot", Some("1.1.10")),
        ("ComfyUI-Studio-Manager", Some("0.1.0")),
        ("OfflineExtra", Some("5.12.2")),
        ("Extra", Some("1.7.9")),
        ("Unversioned", None),
    ] {
        let plugin = plugins.iter().find(|v| v["name"] == name).unwrap();
        assert_eq!(
            plugin.get("version"),
            version.map(Value::from).as_ref(),
            "{plugin}"
        );
    }
}

#[tokio::test]
async fn plugin_reinstall_requires_an_installed_managed_copy() {
    let backend = Server::start(Router::new().route(
        "/object_info/UnetLoaderGGUF",
        get(|| async {
            Json(json!({"UnetLoaderGGUF":{"python_module":"custom_nodes.comfyui-gguf-reboot"}}))
        }),
    ))
    .await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let dir = studio.data.path().join("ComfyUI");
    for name in ["comfyui-gguf-reboot", "Extra"] {
        let plugin = dir.join("custom_nodes").join(name);
        fs::create_dir_all(&plugin).unwrap();
        fs::write(plugin.join("__init__.py"), "").unwrap();
    }
    fs::write(dir.join("main.py"), "").unwrap();
    body(
        studio
            .call(
                &cookie,
                Method::PUT,
                "/api/instances/default",
                Some(&json!({"kind":"local","name":"Local","url":backend.url,"directory":dir})),
            )
            .await,
    )
    .await;
    let result = body(
        studio
            .call(&cookie, Method::GET, "/api/instances/default/plugins", None)
            .await,
    )
    .await;
    for (name, status, reinstall) in [
        ("comfyui-gguf-reboot", "enabled", true),
        ("ComfyUI-Studio-Manager", "missing", false),
        ("Extra", "installed", false),
    ] {
        let plugin = result["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap();
        assert_eq!(plugin["status"], status, "{plugin}");
        assert_eq!(plugin["can_reinstall"], reinstall);
    }
    let denied = studio
        .call(
            &cookie,
            Method::POST,
            "/api/instances/default/plugins/comfyui-studio-manager/reinstall",
            None,
        )
        .await;
    assert_eq!(denied.status(), StatusCode::CONFLICT);

    let disabled = dir.join("custom_nodes/.disabled/ComfyUI-Studio-Manager");
    fs::create_dir_all(&disabled).unwrap();
    fs::write(disabled.join("__init__.py"), "").unwrap();
    let refreshed = body(
        studio
            .call(&cookie, Method::GET, "/api/instances/default/plugins", None)
            .await,
    )
    .await;
    let plugin = refreshed["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "comfyui-studio-manager")
        .unwrap();
    assert_eq!(plugin["status"], "disabled");
    assert_eq!(plugin["can_reinstall"], true);
    // Another tab may finish installing the files before this request arrives.
    let installed = body(
        studio
            .call(
                &cookie,
                Method::POST,
                "/api/instances/default/plugins/comfyui-studio-manager/install",
                None,
            )
            .await,
    )
    .await;
    assert_eq!(installed["status"], "pending");
    assert_eq!(installed["can_enable"], false);
    assert!(!disabled.exists());
    assert!(
        dir.join("custom_nodes/ComfyUI-Studio-Manager/__init__.py")
            .is_file()
    );
}

#[tokio::test]
async fn workflow_menu_groups_variants_without_resolving_model_files() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let menu = body(
        studio
            .call(&cookie, Method::GET, "/api/workflows?mode=t2i", None)
            .await,
    )
    .await;
    let rows = menu.as_array().unwrap();
    let mut ids = std::collections::HashSet::new();
    for row in rows {
        assert_eq!(row["mode"], "t2i");
        assert!(ids.insert(row["id"].as_str().unwrap()));
        for key in [
            "files",
            "license",
            "optional_models",
            "resolution_presets",
            "defaults",
            "parameter_schema",
        ] {
            assert!(row.get(key).is_none());
        }
    }
    let krea = rows.iter().find(|r| r["id"] == "t2i/krea-2-turbo").unwrap();
    assert!(
        krea["variants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["spec_id"] == "q4_cr")
    );
    let detail = body(
        studio
            .call(
                &cookie,
                Method::GET,
                "/api/workflows/detail?workflow_id=t2i/krea-2-turbo@q4_cr&instance_id=default",
                None,
            )
            .await,
    )
    .await;
    assert_eq!(detail["id"], "t2i/krea-2-turbo@q4_cr");
    assert!(detail["parameter_schema"]["seed"].is_object());
    assert!(detail["files"][0]["license_names"].is_object());
    assert!(!detail.to_string().contains("download_urls"));
    assert!(detail.get("weight_files").is_none());
    assert!(detail.get("license").is_none());
    assert_eq!(
        studio
            .call(
                &cookie,
                Method::GET,
                "/api/workflows/detail?workflow_id=missing",
                None
            )
            .await
            .status(),
        422
    );
}

#[tokio::test]
async fn weight_choices_resolve_installed_subfolders_and_sizes_before_switching() {
    let mock = Server::start(Router::new()
        .route("/models/diffusion_models", get(|| async { Json(json!([])) }))
        .route("/object_info/UnetLoaderGGUF", get(|| async { Json(json!({
            "UnetLoaderGGUF":{"input":{"required":{"unet_name":[["images/flux-2-klein-4b-Q4_K_M.gguf","other.gguf"]]}}}
        })) }))
        .route("/experiment/models/diffusion_models", get(|| async { Json(json!([
            {"name":"images/flux-2-klein-4b-Q4_K_M.gguf","size":2604311105_u64}
        ])) }))).await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let model = body(
        studio
            .call(
                &cookie,
                Method::GET,
                "/api/instances/default/model-files?workflow_id=t2i/flux-2-klein-4b",
                None,
            )
            .await,
    )
    .await;
    let alt = &model["weight_files"]["diffusion_models:flux-2-klein:4b:q4_k_m"];
    assert!(!model.to_string().contains("download_urls"));
    assert!(
        model["weight_choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|choice| choice["id"] == "t2i/flux-2-klein-4b@q4_k_m"
                && choice["weight_ids"][0] == alt["id"])
    );
    assert_eq!(alt["automatic_path"], "images/flux-2-klein-4b-Q4_K_M.gguf");
    assert_eq!(alt["options"], json!([alt["automatic_path"]]));
    assert_eq!(alt["size_bytes"], 2604311105_u64);
    assert_eq!(
        alt["sizes"]["images/flux-2-klein-4b-Q4_K_M.gguf"],
        2604311105_u64
    );
    assert!(
        model["weight_files"]
            .get("diffusion_models:flux-2-klein:9b:q4_k_m")
            .is_none()
    );
}

#[tokio::test]
async fn weight_choices_include_checkpoints_when_the_current_model_is_split() {
    let mock = Server::start(Router::new().route(
        "/models/checkpoints",
        get(|| async { Json(json!(["video/ltx-2.3-22b-dev.safetensors"])) }),
    ))
    .await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let model = body(
        studio
            .call(
                &cookie,
                Method::GET,
                "/api/instances/default/model-files?workflow_id=t2v/ltx-2.3@q4_k_m",
                None,
            )
            .await,
    )
    .await;
    let checkpoint = &model["weight_files"]["checkpoints:ltx-2.3-dev:22b:bf16"];
    assert_eq!(checkpoint["bit"], 16);
    assert_eq!(checkpoint["exists"], true);
    assert_eq!(
        checkpoint["automatic_path"],
        "video/ltx-2.3-22b-dev.safetensors"
    );
}

#[tokio::test]
async fn qwen_voice_version_applies_to_file_checks_and_job_validation() {
    let engine = Server::start(
        Router::new()
            .route(
                "/system_stats",
                get(|| async { Json(json!({"system":{"os":"linux"}})) }),
            )
            .route(
                "/studio-manager/voice-package",
                get(|Query(query): Query<Value>| async move {
                    Json(json!({"ready":query["directory"] == "qwen3_tts/Qwen3-TTS-12Hz-0.6B-CustomVoice"}))
                }),
            )
            .route(
                "/object_info/{class}",
                get(|RoutePath(class): RoutePath<String>| async move {
                    let signatures: Value =
                        serde_json::from_str(include_str!("../resources/node_signatures.json"))
                            .unwrap();
                    Json(json!({&class: signatures[&class]}))
                }),
            ),
    )
    .await;
    let studio = Studio::new(&engine.url).await;
    let cookie = studio.setup().await;
    let workflow = body(
        studio
            .call(
                &cookie,
                Method::GET,
                "/api/instances/default/model-files?workflow_id=tts/qwen3-tts",
                None,
            )
            .await,
    )
    .await;
    let voice = &workflow["voice_model"];
    assert_eq!(voice["value"], "1.7b");
    let small = &voice["options"][1];
    assert_eq!(small["value"], "0.6b");
    assert_eq!(small["model_parameters"], "0.6B");
    assert_eq!(small["omit_parameters"], json!(["voice_description"]));
    let selection = json!({
        "workflow_id":"tts/qwen3-tts", "file_id":"qwen3-tts-customvoice", "path":"0.6b",
        "artifact_id":small["artifacts"][0]["id"]
    });
    let check = body(
        studio
            .call(
                &cookie,
                Method::POST,
                "/api/instances/default/model-files/check",
                Some(&selection),
            )
            .await,
    )
    .await;
    assert_eq!(check["file"]["exists"], true);
    let request = json!({
        "workflow_id":"tts/qwen3-tts", "capability":"audio.generate", "operation":"text_to_speech",
        "prompt":"Hello there.", "inputs":[], "params":{"speaker":"Aiden"},
        "file_paths":{"qwen3-tts-customvoice":"0.6b"}
    });
    let checked = body(
        studio
            .call(&cookie, Method::POST, "/api/jobs/validate", Some(&request))
            .await,
    )
    .await;
    assert_eq!(checked["valid"], true);
    assert_eq!(checked["engine_checked"], true);
    assert_eq!(checked["license"]["status"], "allowed");
    assert_eq!(checked["license"]["model_parameters"], "0.6B");
    assert_eq!(
        checked["license"]["components"][0]["name"],
        "Qwen3-TTS-12Hz-0.6B-CustomVoice"
    );
}

#[tokio::test]
async fn voice_bundle_downloads_forward_the_catalog_files_and_hashes() {
    let engine = Server::start(
        Router::new()
            .route("/studio-manager/categories", get(|| async {
                Json(json!({"categories":{"TTS":[{"root":"models","path":"TTS","absolute":"/models/TTS","writable":true}]}}))
            }))
            .route("/studio-manager/voice-package", get(|Query(query): Query<Value>| async move {
                assert_eq!(query["directory"], "qwen3_tts/Qwen3-TTS-12Hz-0.6B-Base");
                Json(json!({"ready":false,"storage":{"root":"models","path":"TTS/qwen3_tts/Qwen3-TTS-12Hz-0.6B-Base"}}))
            }))
            .route("/studio-manager/transfers", get(|| async { Json(json!({"tasks":[]})) })
                .post(|Json(target):Json<Value>| async move {
                    Json(json!({"task":{"id":"test","request":target}}))
                })),
    ).await;
    let studio = Studio::new(&engine.url).await;
    let cookie = studio.setup().await;
    let selection = json!({
        "workflow_id":"vc/qwen3-tts", "file_id":"qwen3-tts-base", "path":"0.6b",
        "artifact_id":"TTS:qwen3-tts-12hz-base:0.6b:bundle:huggingface"
    });
    let details = body(
        studio
            .call(
                &cookie,
                Method::POST,
                "/api/instances/default/model-files/completion",
                Some(&selection),
            )
            .await,
    )
    .await;
    assert_eq!(details["exists"], false);
    assert_eq!(details["can_download"], true);
    let package = &details["file"];
    let source = &package["download_urls"][0];
    assert_eq!(package["path"], "qwen3_tts/Qwen3-TTS-12Hz-0.6B-Base");
    assert!(source["size_bytes"].as_u64().unwrap() > package["size_bytes"].as_u64().unwrap());
    let files = source["files"].as_object().unwrap();
    assert!(files.contains_key("model.safetensors"));
    assert!(files.contains_key("speech_tokenizer/model.safetensors"));
    for group in package["required_files"].as_array().unwrap() {
        assert!(
            group
                .as_array()
                .unwrap()
                .iter()
                .any(|n| files.contains_key(n.as_str().unwrap()))
        );
    }
    let endpoint = "/api/instances/default/model-files/download";
    let mut automatic = selection.clone();
    automatic["automatic"] = true.into();
    automatic["mirror_bases"] = json!(["https://mirror.example/hg"]);
    let auto = body(
        studio
            .call(&cookie, Method::POST, endpoint, Some(&automatic))
            .await,
    )
    .await;
    let target = &auto["request"];
    assert_eq!(target["files"], source["files"]);
    assert_eq!(target["hashes"], source["hashes"]);
    assert_eq!(target["alternatives"][0]["anonymous"], true);
    for (path, original) in files {
        assert_eq!(
            target["alternatives"][0]["files"][path],
            original.as_str().unwrap().replacen(
                "https://huggingface.co",
                "https://mirror.example/hg",
                1
            )
        );
    }
    automatic["mirror_bases"] = json!([]);
    let single = body(
        studio
            .call(&cookie, Method::POST, endpoint, Some(&automatic))
            .await,
    )
    .await;
    assert!(single["request"].get("alternatives").is_none());
    assert_eq!(single["request"]["files"], source["files"]);
    for mirror in [
        None,
        Some("https://hf-mirror.com"),
        Some("https://hf-mirroe.dev.com/hg"),
        Some("https://proxy.example/https://huggingface.co"),
    ] {
        let mut request = selection.clone();
        if let Some(base) = mirror {
            request["mirror_base"] = format!("{base}///").into();
        }
        request["url"] = source["url"].clone();
        let task = body(
            studio
                .call(&cookie, Method::POST, endpoint, Some(&request))
                .await,
        )
        .await;
        let target = &task["request"];
        assert_eq!(target["kind"], "install");
        assert_eq!(target["path"], "TTS/qwen3_tts/Qwen3-TTS-12Hz-0.6B-Base");
        assert_eq!(target["core"], package["required_files"]);
        assert!(target.get("url").is_none());
        assert_eq!(target["hashes"], source["hashes"]);
        assert_eq!(target["size_bytes"], source["size_bytes"]);
        assert_eq!(target["anonymous"] == true, mirror.is_some());
        let prefix = mirror.unwrap_or("https://huggingface.co");
        assert_eq!(target["files"].as_object().unwrap().len(), files.len());
        for (path, source_url) in files {
            let address =
                source_url
                    .as_str()
                    .unwrap()
                    .replacen("https://huggingface.co", prefix, 1);
            assert_eq!(target["files"][path], address);
            assert!(
                address.starts_with(&format!("{prefix}/Qwen/Qwen3-TTS-12Hz-0.6B-Base/resolve/"))
            );
            assert!(address.ends_with(&format!("/{path}")));
            let hash = target["hashes"][path].as_str().unwrap();
            assert_eq!(hash.len(), 64);
            assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
    for invalid in [
        json!({"automatic":true,"url":source["url"]}),
        json!({"automatic":true,"mirror_bases":["https://private:token@mirror.example"]}),
        json!({"automatic":true,"alternatives":[{"url":"https://other.example/archive.zip"}]}),
        json!({"url":source["url"],"mirror_bases":[]}),
        json!({"url":source["url"],"mirror_base":"https://mirror.example","custom":true}),
        json!({"url":"https://other.example/archive.zip","mirror_base":"https://mirror.example"}),
        json!({"url":source["url"],"mirror_base":"https://mirror.example","subdirectory":"models"}),
        json!({"url":source["url"],"mirror_base":"https://mirror.example","files":{"extra":"https://other.example/"}}),
    ] {
        let mut request = selection.clone();
        request
            .as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        assert_eq!(
            studio
                .call(&cookie, Method::POST, endpoint, Some(&request))
                .await
                .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}

#[tokio::test]
async fn voice_installations_use_the_selected_archive() {
    let engine = Server::start(Router::new().route(
        "/studio-manager/voice-package",
        get(|Query(query): Query<Value>| async move {
            Json(json!({"ready": query["directory"] == "VoxCPM2"}))
        }),
    ))
    .await;
    let studio = Studio::new(&engine.url).await;
    let cookie = studio.setup().await;
    let workflow = body(
        studio
            .call(
                &cookie,
                Method::GET,
                "/api/instances/default/model-files?workflow_id=tts/voxcpm2",
                None,
            )
            .await,
    )
    .await;
    let voice = &workflow["voice_model"];
    assert_eq!(voice["default"], "full");
    assert_eq!(voice["options"].as_array().unwrap().len(), 1);
    assert_eq!(voice["options"][0]["directory"], "VoxCPM2");
    let endpoint = "/api/instances/default/model-files/voice?workflow_id=tts/voxcpm2&version=full";
    let result = body(studio.call(&cookie, Method::GET, endpoint, None).await).await;
    let package = &result["package"];
    assert_eq!(package["exists"], true);
    assert_eq!(package["path"], "VoxCPM2");
    assert_eq!(package["voice_version"], "full");
    assert!(
        package["required_files"]
            .as_array()
            .unwrap()
            .contains(&json!(["audiovae.safetensors", "audiovae.pth"]))
    );
    let archive = &package["download_urls"][0];
    assert_eq!(archive["subdirectory"], "models/VoxCPM2-local");
    assert_eq!(archive["size_bytes"], 3975449325u64);
    assert_ne!(archive["size_bytes"], package["size_bytes"]);
    let check = "/api/instances/default/model-files/check";
    let mut selection = json!({"workflow_id":"tts/voxcpm2", "file_id":"voxcpm-model",
        "artifact_id":"TTS:voxcpm2:archive:cu130-r2-zip"});
    let selected = body(
        studio
            .call(&cookie, Method::POST, check, Some(&selection))
            .await,
    )
    .await;
    assert_eq!(selected["exists"], true);
    assert_eq!(selected["file"]["filename"], "voxcpm2-model-cu130-r2.zip");
    assert!(selected["file"].get("download_urls").is_none());
    selection["artifact_id"] = "unknown".into();
    assert_eq!(
        studio
            .call(&cookie, Method::POST, check, Some(&selection))
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn public_and_workspace_media_share_records_and_keep_distinct_urls() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let token = body(
        studio
            .call(
                &cookie,
                Method::POST,
                "/api/tokens",
                Some(&json!({"name":"Media","access":"all"})),
            )
            .await,
    )
    .await;
    let call = |method, path: &str| {
        studio
            .request(method, path)
            .bearer_auth(token["token"].as_str().unwrap())
    };
    let mut uploads = Vec::new();
    for name in ["first.txt", "second.md"] {
        let form = Form::new().part("file", Part::text(name).file_name(name));
        let response = call(Method::POST, "/api/v1/assets")
            .multipart(form)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 201);
        uploads.push(body(response).await);
    }
    let workspace = body(
        studio
            .call(
                &cookie,
                Method::GET,
                "/api/assets?kind=document&origin=input",
                None,
            )
            .await,
    )
    .await;
    assert_eq!(workspace["total"], uploads.len());
    let workspace = &workspace["items"];
    for (index, asset) in uploads.iter().rev().enumerate() {
        let path = format!("/api/v1/assets?kind=document&origin=input&limit=1&offset={index}");
        let page = body(call(Method::GET, &path).send().await.unwrap()).await;
        assert_eq!(page["items"], json!([asset]));
        assert_eq!(page["next_offset"], json!((index == 0).then_some(1)));
        let id = asset["id"].as_str().unwrap();
        assert_eq!(workspace[index]["id"], id);
        assert!(workspace[index].get("filename").is_none());
        assert_eq!(workspace[index]["url"], format!("/api/assets/{id}/file"));
        assert_eq!(asset["url"], format!("/api/v1/assets/{id}/file"));
        let file = call(Method::GET, asset["url"].as_str().unwrap())
            .send()
            .await
            .unwrap();
        assert_eq!(file.text().await.unwrap(), asset["name"]);
    }
    for query in ["kind=other", "origin=other", "limit=0", "limit=101"] {
        let path = format!("/api/v1/assets?{query}");
        assert_eq!(call(Method::GET, &path).send().await.unwrap().status(), 422);
    }
    let path = format!("/api/v1/assets/{}", uploads[0]["id"].as_str().unwrap());
    assert_eq!(
        body(call(Method::GET, &path).send().await.unwrap()).await,
        uploads[0]
    );
    assert_eq!(
        call(Method::DELETE, &path).send().await.unwrap().status(),
        204
    );
    let remaining = body(studio.call(&cookie, Method::GET, "/api/assets", None).await).await;
    assert_eq!(remaining["items"], json!([workspace[0]]));
}

#[tokio::test]
async fn public_reference_localizes_prose_and_preserves_the_api_contract() {
    fn compare(source: &Value, localized: &Value) {
        match source {
            Value::Object(fields) => {
                for (name, value) in fields {
                    let translated = &localized[name];
                    if matches!(name.as_str(), "title" | "summary" | "description")
                        && value.as_str().is_some_and(|s| !s.is_empty())
                    {
                        assert!(translated.as_str().is_some_and(|s| !s.is_empty()));
                        assert_ne!(value, translated, "Missing translation for {value}");
                    } else {
                        compare(value, translated);
                    }
                }
            }
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    compare(item, &localized[index]);
                }
            }
            _ => assert_eq!(source, localized),
        }
    }

    let studio = Studio::new("http://127.0.0.1:1").await;
    let fetch = |path: &str| studio.request(Method::GET, path).send();
    let english = body(fetch("/api/v1/openapi.json").await.unwrap()).await;
    let chinese = body(fetch("/api/v1/openapi.json?lang=zh-CN").await.unwrap()).await;
    assert_eq!(english["info"]["title"], "Skiff API");
    let request = &english["components"]["schemas"]["CreateJob"];
    let paths = &request["properties"]["file_paths"];
    assert_eq!(paths["type"], "object");
    assert_eq!(paths["additionalProperties"]["type"], "string");
    assert!(
        !request["required"]
            .as_array()
            .unwrap()
            .contains(&json!("file_paths"))
    );
    let locale: Value =
        serde_json::from_str(include_str!("../src/public_api/locales/zh-CN.json")).unwrap();
    assert_eq!(chinese["info"]["title"], locale["info"]["title"]);
    compare(&english, &chinese);
    for name in english["components"]["schemas"].as_object().unwrap().keys() {
        assert!(
            chinese["components"]["schemas"][name]["title"].is_string(),
            "{name}"
        );
    }
    let labels = chinese["tags"].as_array().unwrap();
    for path in english["paths"].as_object().unwrap().values() {
        for operation in path.as_object().unwrap().values() {
            for tag in operation["tags"].as_array().unwrap() {
                assert!(
                    labels.iter().any(|label| {
                        label["name"] == *tag && label["x-displayName"].is_string()
                    })
                );
            }
        }
    }
}

#[tokio::test]
async fn personal_tokens_enforce_access_and_revocation() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let token = body(
        studio
            .call(
                &cookie,
                Method::POST,
                "/api/tokens",
                Some(&json!({"name":"Reader","access":"read","expires_in_days":30})),
            )
            .await,
    )
    .await;
    let secret = token["token"].as_str().unwrap();
    let call = |method, path: &str| studio.request(method, path).bearer_auth(secret);
    assert_eq!(
        studio
            .call(&cookie, Method::GET, "/api/v1/jobs", None)
            .await
            .status(),
        401
    );
    let capabilities = body(
        call(Method::GET, "/api/v1/capabilities")
            .send()
            .await
            .unwrap(),
    )
    .await;
    let defaults: Vec<_> = capabilities
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["operation"] == "text_to_image" && w["operation_default"] == true)
        .collect();
    assert_eq!(defaults.len(), 1);
    let filtered = body(call(Method::GET,
        "/api/v1/capabilities?model=Krea%202%20Turbo&capability=image.generate&operation=text_to_image")
        .send().await.unwrap()).await;
    assert_eq!(filtered.as_array().unwrap().len(), 1);
    assert!(
        filtered[0]["variants"]
            .as_array()
            .unwrap()
            .contains(&json!("t2i/krea-2-turbo@q4_cr"))
    );
    assert!(filtered[0].get("license").is_none());
    let policies = body(call(Method::GET, "/api/v1/licenses").send().await.unwrap()).await;
    for id in filtered[0]["policy_ids"].as_array().unwrap() {
        assert!(policies[id.as_str().unwrap()]["name"].is_string());
    }
    let selected = body(
        call(
            Method::GET,
            "/api/v1/capabilities?workflow_id=t2i/krea-2-turbo@q4_cr",
        )
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(selected[0]["id"], "t2i/krea-2-turbo@q4_cr");
    assert!(
        defaults[0]["id"]
            .as_str()
            .unwrap()
            .starts_with("t2i/flux-2-klein-4b@")
    );
    for (m, p) in [
        (Method::POST, "/api/v1/assets"),
        (Method::DELETE, "/api/v1/assets/a"),
        (Method::POST, "/api/v1/jobs"),
        (Method::POST, "/api/v1/jobs/a/cancel"),
    ] {
        assert_eq!(call(m, p).send().await.unwrap().status(), 403);
    }
    assert_eq!(
        call(Method::GET, "/api/tokens")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let validation = body(
        call(Method::POST, "/api/v1/jobs/validate")
            .json(&json!({"capability":"image.generate","operation":"text_to_image","prompt":"A mountain"}))
            .send().await.unwrap(),
    ).await;
    assert_eq!(validation["workflow_id"], defaults[0]["id"]);
    let list = body(studio.call(&cookie, Method::GET, "/api/tokens", None).await).await;
    assert!(!list.to_string().contains(secret));
    assert!(list[0]["last_used_at"].is_number());
    let spec = body(
        studio
            .request(Method::GET, "/api/v1/openapi.json")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        spec["components"]["securitySchemes"]["bearer"]["scheme"],
        "bearer"
    );
    assert!(spec["paths"]["/jobs/validate"]["post"].is_object());
    assert_eq!(
        studio
            .call(
                &cookie,
                Method::DELETE,
                &format!("/api/tokens/{}", token["id"].as_str().unwrap()),
                None
            )
            .await
            .status(),
        204
    );
    assert_eq!(
        call(Method::GET, "/api/v1/jobs")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
}

#[tokio::test]
async fn instance_files_page_direct_children_and_search_across_folders() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let dir = studio.data.path().join("engine");
    for area in ["models/loras", "input", "output"] {
        let base = dir.join(area);
        fs::create_dir_all(base.join("nested")).unwrap();
        fs::create_dir_all(base.join("other")).unwrap();
        let suffix = if area == "models/loras" {
            "gguf"
        } else {
            "png"
        };
        for path in ["sample10", "sample2", "nested/SAMPLE1", "other/é"] {
            fs::write(base.join(format!("{path}.{suffix}")), b"test").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, base.join("link")).unwrap();
    }
    fs::write(dir.join("main.py"), "").unwrap();
    let profile =
        json!({"kind":"local","name":"Paged folders","directory":dir,"url":"http://127.0.0.1:1"});
    body(
        studio
            .call(
                &cookie,
                Method::PUT,
                "/api/instances/default",
                Some(&profile),
            )
            .await,
    )
    .await;
    for (area, folder) in [
        ("models", "loras"),
        ("files/input", ""),
        ("files/output", ""),
    ] {
        let url = format!("/api/instances/default/{area}");
        let get = |query: &str| {
            studio
                .request(Method::GET, &format!("{url}?{query}"))
                .header(header::COOKIE, &cookie)
        };
        let first = get(&format!("folder={folder}&limit=3"))
            .send()
            .await
            .unwrap();
        let tag = first.headers()[header::ETAG].clone();
        let first = body(first).await;
        assert_eq!(first["revision"], tag.to_str().unwrap());
        assert_eq!(first["total"], 4);
        assert_eq!(first["next_offset"], 3);
        assert_eq!(first["items"].as_array().unwrap().len(), 3);
        assert!(
            first["items"][0]["path"]
                .as_str()
                .unwrap()
                .ends_with("nested")
        );
        assert_eq!(first["items"][1]["directory"], true);
        let last = body(
            get(&format!("folder={folder}&limit=3&offset=3"))
                .header(header::IF_MATCH, &tag)
                .send()
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(last["items"].as_array().unwrap().len(), 1);
        assert!(last["next_offset"].is_null());
        assert_ne!(last["items"][0]["path"], first["items"][2]["path"]);
        if area == "models" {
            assert_eq!(first["items"][2]["path"], "loras/sample2.gguf");
            assert_eq!(last["items"][0]["path"], "loras/sample10.gguf");
        }
        let branch = if folder.is_empty() {
            "nested"
        } else {
            "loras/nested"
        };
        let search = body(
            get(&format!("folder={branch}&q=SaMpLe&limit=2"))
                .send()
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(search["total"], 3);
        assert_eq!(search["next_offset"], 2);
        let second = body(get("q=sample&offset=2&limit=2").send().await.unwrap()).await;
        let paths: std::collections::HashSet<_> = [search, second]
            .iter()
            .flat_map(|v| v["items"].as_array().unwrap())
            .map(|v| v["path"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(paths.len(), 3);
        assert!(paths.iter().any(|p| p.contains("nested/SAMPLE1.")));
        let folders = body(
            get(&format!("folder={folder}&folders_only=true"))
                .send()
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(folders["total"], 2);
        let beyond = body(
            get(&format!("folder={folder}&offset=9"))
                .send()
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(beyond["items"], json!([]));
        assert_eq!(beyond["total"], 4);
        assert_eq!(
            get("")
                .header(header::IF_MATCH, "\"stale\"")
                .send()
                .await
                .unwrap()
                .status(),
            412
        );
        for invalid in [
            "limit=0",
            "limit=101",
            "folder=..",
            "folder=%2Ftmp",
            "folder=a%5Cb",
        ] {
            assert_eq!(get(invalid).send().await.unwrap().status(), 422);
        }
        #[cfg(unix)]
        {
            let link = if folder.is_empty() {
                "link"
            } else {
                "loras/link"
            };
            assert!(
                get(&format!("folder={link}"))
                    .send()
                    .await
                    .unwrap()
                    .status()
                    .is_client_error()
            );
        }
    }
}

#[tokio::test]
async fn instance_files_standard_models_load_only_the_chosen_category() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let mock = Server::start(
        Router::new()
            .route(
                "/models",
                get(|| async { Json(json!(["loras", "diffusion_models", "custom_nodes"])) }),
            )
            .route(
                "/models/{group}",
                get(move |RoutePath(group): RoutePath<String>| async move {
                    seen.lock().unwrap().push(group.clone());
                    Json(if group == "loras" {
                        json!(["a/b/tone.pt", "a/b/soft.pt", "snow.pt"])
                    } else {
                        json!(["tone.gguf"])
                    })
                }),
            ),
    )
    .await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let get = |query: &str| {
        studio
            .request(
                Method::GET,
                &format!("/api/instances/default/models?{query}"),
            )
            .header(header::COOKIE, &cookie)
            .send()
    };
    let root = body(get("").await.unwrap()).await;
    assert_eq!(root["total"], 2);
    assert!(calls.lock().unwrap().is_empty());
    let branch = body(get("folder=loras").await.unwrap()).await;
    assert_eq!(branch["items"][0]["path"], "loras/a");
    assert_eq!(branch["items"][1]["path"], "loras/snow.pt");
    assert!(branch["features"].as_array().unwrap().is_empty());
    assert_eq!(*calls.lock().unwrap(), vec!["loras"]);
    let global = body(get("q=tone&limit=1").await.unwrap()).await;
    assert_eq!(global["total"], 2);
    assert_eq!(global["next_offset"], 1);
    assert_eq!(calls.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn instance_files_scope_manager_rows_before_paging_multiple_model_roots() {
    let mock = Server::start(Router::new()
        .route("/studio-manager/categories",get(||async{Json(json!({"categories":{"loras":[
            {"root":"shared","path":"models","absolute":"/shared/models","writable":false},
            {"root":"local","path":"loras","absolute":"/local/loras","writable":true}
        ]}}))}))
        .route("/studio-manager/catalog/loras",get(|Query(q):Query<Value>|async move {
            assert!(q.get("folder").is_some() && q.get("q").is_some());
            Json(json!({"entries":[
                {"path":"nested","index":0,"size":0,"directory":true,"writable":false},
                {"path":"nested","index":1,"size":0,"directory":true,"writable":true},
                {"path":"nested/tone.pt","index":0,"size":25,"directory":false,"writable":false},
                {"path":"nested/tone.pt","index":1,"size":42,"directory":false,"writable":true},
                {"path":"outside.pt","index":0,"size":99,"directory":false,"writable":false}
            ]}))
        }))).await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let get = |query: &str| {
        studio
            .request(
                Method::GET,
                &format!("/api/instances/default/models?{query}"),
            )
            .header(header::COOKIE, &cookie)
            .send()
    };
    let parent = body(get("folder=loras").await.unwrap()).await;
    assert_eq!(parent["total"], 2);
    assert_eq!(parent["items"][0]["path"], "loras/nested");
    assert_eq!(parent["destinations"], json!(["loras", "loras/nested"]));
    let first = body(get("folder=loras%2Fnested&limit=1").await.unwrap()).await;
    assert_eq!(first["total"], 2);
    assert_eq!(first["next_offset"], 1);
    assert_eq!(first["items"][0]["path_index"], 0);
    assert_eq!(first["items"][0]["read_only"], true);
    let next = body(get("folder=loras%2Fnested&offset=1&limit=1").await.unwrap()).await;
    assert_eq!(next["items"][0]["path_index"], 1);
    assert_eq!(next["items"][0]["size"], 42);
    assert_eq!(next["destinations"], json!(["loras/nested"]));
    let result = body(get("q=TONE").await.unwrap()).await;
    assert_eq!(result["total"], 2);
    assert_eq!(result["items"][0], first["items"][0]);
    assert_eq!(result["items"][1], next["items"][0]);
}

#[tokio::test]
async fn instance_files_use_configured_roots_and_protect_existing_files() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let dir = studio.data.path().join("engine");
    let input = dir.join("sources");
    let output = dir.join("results");
    fs::create_dir_all(input.join("nested")).unwrap();
    fs::create_dir_all(&output).unwrap();
    fs::write(dir.join("main.py"), "").unwrap();
    fs::write(output.join("clip.mp4"), b"result").unwrap();
    fs::write(output.join(".hidden"), b"private").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&input, output.join("other")).unwrap();
        std::os::unix::fs::symlink(dir.join("main.py"), output.join("link")).unwrap();
    }
    let profile = json!({"kind":"local","name":"Separate folders","directory":dir,"url":"http://127.0.0.1:1","launch_args":"--input-directory sources --output-directory=results"});
    let instance = body(
        studio
            .call(&cookie, Method::POST, "/api/instances", Some(&profile))
            .await,
    )
    .await;
    let base = format!("/api/instances/{}/files", instance["id"].as_str().unwrap());
    let request = |method, path: &str| {
        studio
            .request(method, &format!("{base}/{path}"))
            .header(header::COOKIE, &cookie)
    };
    let listing = body(request(Method::GET, "input").send().await.unwrap()).await;
    assert_eq!(listing["destinations"], json!(["", "nested"]));
    let rev = listing["revision"].as_str().unwrap();
    let upload = |folder: &str| {
        request(Method::POST, "input/upload")
            .header(header::IF_MATCH, rev)
            .multipart(Form::new().text("folder", folder.to_owned()).part(
                "file",
                Part::bytes(b"source".to_vec()).file_name("clip.mp4"),
            ))
            .send()
    };
    assert_eq!(upload("../results").await.unwrap().status(), 422);
    assert_eq!(upload("nested").await.unwrap().status(), 204);
    assert_eq!(upload("nested").await.unwrap().status(), 409);
    assert_eq!(fs::read(input.join("nested/clip.mp4")).unwrap(), b"source");
    let listing = body(request(Method::GET, "output").send().await.unwrap()).await;
    assert_eq!(listing["features"], json!(["rename", "delete"]));
    assert_eq!(listing["items"].as_array().unwrap().len(), 1);
    assert_eq!(listing["items"][0]["kind"], "video");
    let out = listing["revision"].as_str().unwrap();
    for path in [
        "../main.py",
        "/main.py",
        ".hidden",
        "other/nested/clip.mp4",
        "link",
        "nested\\clip.mp4",
    ] {
        let res = request(Method::GET, "output/file")
            .query(&[("path", path)])
            .send()
            .await
            .unwrap();
        assert!(res.status().is_client_error(), "{path}");
    }
    let res = request(Method::GET, "output/file?path=clip.mp4&download=true")
        .header(header::RANGE, "bytes=1-3")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 206);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "video/mp4");
    assert!(
        res.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment")
    );
    assert_eq!(res.bytes().await.unwrap().as_ref(), b"esu");
    let rename = |name: &str, revision: &str| {
        request(Method::PATCH, "output")
            .header(header::IF_MATCH, revision)
            .json(&json!({"path":"clip.mp4","new_name":name}))
            .send()
    };
    assert_eq!(rename("new.mp4", rev).await.unwrap().status(), 412);
    assert_eq!(rename("new.exe", out).await.unwrap().status(), 422);
    fs::write(output.join("existing.mp4"), b"old").unwrap();
    assert_eq!(rename("existing.mp4", out).await.unwrap().status(), 409);
    assert_eq!(rename("new.mp4", out).await.unwrap().status(), 204);
    assert_eq!(fs::read(output.join("new.mp4")).unwrap(), b"result");
    let delete = request(Method::DELETE, "output")
        .header(header::IF_MATCH, out)
        .json(&json!({"path":"new.mp4"}))
        .send()
        .await
        .unwrap();
    assert_eq!(delete.status(), 204);
    assert!(!output.join("new.mp4").exists());
    assert!(input.join("nested/clip.mp4").exists());
    assert_eq!(fs::read(output.join("existing.mp4")).unwrap(), b"old");
}

#[tokio::test]
async fn instance_files_support_standard_and_manager_connections() {
    let mock = Server::start(
        Router::new()
            .route(
                "/internal/files/input",
                get(|| async { Json(json!(["demo.png [input]", "../bad [input]"])) }),
            )
            .route(
                "/view",
                get(
                    |axum::extract::Query(q): axum::extract::Query<Value>| async move {
                        assert_eq!(q, json!({"type":"input","filename":"demo.png"}));
                        "preview"
                    },
                ),
            )
            .route(
                "/upload/image",
                post(|mut form: axum::extract::Multipart| async move {
                    let field = form.next_field().await.unwrap().unwrap();
                    assert_eq!(field.file_name(), Some("new.png"));
                    assert_eq!(field.bytes().await.unwrap().as_ref(), b"upload");
                    Json(json!({"name":"new.png"}))
                }),
            )
            .route(
                "/studio-manager/media/output/root",
                get(|| async { Json(json!({"root":"disk"})) }),
            )
            .route(
                "/studio-manager/media/output/list",
                get(|| async {
                    Json(json!({"entries":[
                        {"path":"final","directory":true,"writable":true},
                        {"path":"final/demo.png","writable":true,"size":7}
                    ]}))
                }),
            )
            .route(
                "/studio-manager/media/output/file",
                get(
                    |axum::extract::Query(q): axum::extract::Query<Value>| async move {
                        assert_eq!(q, json!({"root":"disk","path":"final/demo.png"}));
                        "managed"
                    },
                ),
            )
            .route(
                "/studio-manager/media/output/rename",
                post(|Json(data): Json<Value>| async move {
                    assert_eq!(
                        data,
                        json!({"root":"disk","path":"final/demo.png","name":"done.png"})
                    );
                    Json(json!({"ok":true}))
                }),
            ),
    )
    .await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let request = |method, path: &str| {
        studio
            .request(method, &format!("/api/instances/default/files/{path}"))
            .header(header::COOKIE, &cookie)
    };
    let input = body(request(Method::GET, "input").send().await.unwrap()).await;
    assert_eq!(input["limited"], true);
    assert_eq!(input["features"], json!(["upload"]));
    assert_eq!(input["items"].as_array().unwrap().len(), 1);
    assert_eq!(input["items"][0]["path"], "demo.png");
    let rev = input["revision"].as_str().unwrap();
    assert_eq!(
        request(Method::GET, "input/file?path=demo.png")
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "preview"
    );
    let upload = request(Method::POST, "input/upload")
        .header(header::IF_MATCH, rev)
        .multipart(Form::new().part("file", Part::bytes(b"upload".to_vec()).file_name("new.png")))
        .send()
        .await
        .unwrap();
    assert_eq!(upload.status(), 204);
    let denied = request(Method::DELETE, "input")
        .header(header::IF_MATCH, rev)
        .json(&json!({"path":"demo.png"}))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 403);
    let output = body(request(Method::GET, "output").send().await.unwrap()).await;
    assert_eq!(output["items"].as_array().unwrap().len(), 1);
    assert_eq!(output["items"][0]["path"], "final");
    assert_eq!(output["items"][0]["directory"], true);
    assert_eq!(output["limited"], false);
    for query in ["output?folder=final", "output?q=demo"] {
        let matches = body(request(Method::GET, query).send().await.unwrap()).await;
        assert_eq!(matches["total"], 1);
        assert_eq!(matches["items"][0]["path"], "final/demo.png");
    }
    assert_eq!(
        request(Method::GET, "output/file?path=final%2Fdemo.png")
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "managed"
    );
    let renamed = request(Method::PATCH, "output")
        .header(header::IF_MATCH, output["revision"].as_str().unwrap())
        .json(&json!({"path":"final/demo.png","new_name":"done.png"}))
        .send()
        .await
        .unwrap();
    assert_eq!(renamed.status(), 204);
}

#[tokio::test]
async fn instance_files_check_running_shared_folders_against_the_local_installation() {
    let temp = tempfile::tempdir().unwrap();
    let install = temp.path().join("engine");
    let shared = temp.path().join("shared");
    fs::create_dir_all(install.join("custom_nodes")).unwrap();
    fs::write(install.join("main.py"), "").unwrap();
    for folder in ["input", "output", "models"] {
        fs::create_dir_all(shared.join(folder)).unwrap();
    }
    fs::write(shared.join("output/result.png"), b"image").unwrap();
    let nodes = json!({"custom_nodes":[install.join("custom_nodes")]});
    let stats = json!({"system":{"argv":["ComfyUI/main.py","--input-directory",shared.join("input"),"--output-directory",shared.join("output")]}});
    let mock = Server::start(
        Router::new()
            .route("/system_stats", get(move || async move { Json(stats) }))
            .route(
                "/internal/folder_paths",
                get(move || async move { Json(nodes) }),
            )
            .route("/internal/files/output", get(|| async { Json(json!([])) })),
    )
    .await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let profile = json!({"kind":"local","name":"Shared","directory":install,"url":mock.url});
    body(
        studio
            .call(
                &cookie,
                Method::PUT,
                "/api/instances/default",
                Some(&profile),
            )
            .await,
    )
    .await;
    let path = "/api/instances/default/files/output";
    let catalog = body(studio.call(&cookie, Method::GET, path, None).await).await;
    assert_eq!(catalog["limited"], false);
    assert_eq!(catalog["items"][0]["path"], "result.png");
    fs::remove_dir(install.join("custom_nodes")).unwrap();
    let limited = body(studio.call(&cookie, Method::GET, path, None).await).await;
    assert_eq!(limited["limited"], true);
    let stale = studio
        .request(Method::GET, &format!("{path}/file"))
        .header(header::COOKIE, cookie)
        .query(&[
            ("path", "result.png"),
            ("revision", catalog["revision"].as_str().unwrap()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(stale.status(), 412);
}

#[tokio::test]
async fn new_local_installation_shares_by_default_and_respects_explicit_settings() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    for (name, setup, network, lan) in [
        ("New", json!({"managed":true}), "public", true),
        (
            "Private",
            json!({"managed":true, "lan":false, "network":"offline"}),
            "offline",
            false,
        ),
        ("Existing", json!({}), "", false),
    ] {
        let directory = studio.data.path().join(name);
        if setup["managed"] != true {
            fs::create_dir_all(&directory).unwrap();
            fs::write(directory.join("main.py"), "").unwrap();
        }
        let profile = json!({
            "kind":"local", "name":name, "directory":directory,
            "url":"http://127.0.0.1:1", "setup":setup
        });
        let saved = body(
            studio
                .call(&cookie, Method::POST, "/api/instances", Some(&profile))
                .await,
        )
        .await;
        assert_eq!(saved["setup"]["network"], network);
        assert_eq!(saved["setup"]["lan"], lan);
    }
}

#[tokio::test]
async fn empty_workspace_browses_workflows_and_selects_only_the_first_saved_environment() {
    let studio = Studio::with_sources("", vec![]).await;
    let cookie = studio.setup().await;
    let list = async || {
        body(
            studio
                .call(&cookie, Method::GET, "/api/instances", None)
                .await,
        )
        .await
    };
    assert_eq!(list().await, json!({"instances":[],"active_id":""}));
    let detail = studio
        .call(
            &cookie,
            Method::GET,
            "/api/workflows/detail?workflow_id=t2i/flux-2-klein-4b&scene=standard",
            None,
        )
        .await;
    assert_eq!(detail.status(), 200);
    let add = async |port: u16| {
        let input = json!({"name":"Local","kind":"local","url":format!("http://127.0.0.1:{port}")});
        body(
            studio
                .call(&cookie, Method::POST, "/api/instances", Some(&input))
                .await,
        )
        .await
    };
    let first = add(7071).await;
    assert!(first["id"].is_string());
    add(7072).await;
    let saved = list().await;
    assert_eq!(saved["active_id"], first["id"]);
    assert_eq!(saved["instances"].as_array().unwrap().len(), 2);
    let reopened = AppState::open(studio.state.config.clone()).unwrap();
    assert_eq!(
        studio_api::instances::profile(&reopened, None).unwrap().url,
        first["url"]
    );
}

#[tokio::test]
async fn quick_discovery_recognizes_running_comfyui_without_preparing_an_installation() {
    let engine = Server::start(Router::new().route(
        "/system_stats",
        get(|| async { Json(json!({"system": {}})) }),
    ))
    .await;
    let studio = Studio::new(&engine.url).await;
    let cookie = studio.setup().await;
    let found = body(
        studio
            .call(
                &cookie,
                Method::GET,
                "/api/instances/discover?quick=true",
                None,
            )
            .await,
    )
    .await;
    assert!(found["directories"].is_array());
    assert!(
        found["services"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["url"] == engine.url)
    );
    assert!(found.get("pythons").is_none());
    assert!(found.get("gpu").is_none());
    // Discovery may report a saved service, but adoption cannot duplicate it.
    for automatic in [true, false] {
        let response = studio
            .call(
                &cookie,
                Method::POST,
                "/api/instances/discovered",
                Some(&json!({"name":"Repeat","url":engine.url,"automatic":automatic})),
            )
            .await;
        assert_eq!(response.status(), 409);
    }
}

#[tokio::test]
async fn instance_folders_open_the_selected_branch_and_expand_one_directory_at_a_time() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let folder = studio.data.path().join("Installations");
    let selected = folder.join(".hidden").join("ComfyUI");
    let sibling = folder.join("Shared");
    fs::create_dir_all(&selected).unwrap();
    fs::create_dir_all(sibling.join("models")).unwrap();
    fs::create_dir_all(folder.join(".other")).unwrap();
    fs::write(folder.join("readme.txt"), "").unwrap();
    let browse = async |input: Value| {
        studio
            .call(
                &cookie,
                Method::POST,
                "/api/instances/folders",
                Some(&input),
            )
            .await
    };
    let missing = selected.join("new");
    let tree = body(browse(json!({"path": missing, "ancestors": true})).await).await;
    assert_eq!(tree["path"], json!(selected));
    let branches = tree["branches"].as_array().unwrap();
    assert!(
        tree["roots"]
            .as_array()
            .unwrap()
            .contains(&branches[0]["path"])
    );
    assert_eq!(branches.len(), selected.ancestors().count());
    for pair in branches.windows(2) {
        assert!(
            pair[0]["directories"]
                .as_array()
                .unwrap()
                .contains(&pair[1]["path"])
        );
    }
    assert_eq!(
        branches[branches.len() - 3]["directories"],
        json!([folder.join(".hidden"), sibling])
    );
    assert_eq!(
        branches.last().unwrap(),
        &json!({"path": selected, "directories": []})
    );

    let expanded = body(browse(json!({"path": sibling})).await).await;
    assert_eq!(
        expanded["branches"],
        json!([{"path": sibling, "directories": [sibling.join("models")]}])
    );
    assert_eq!(
        browse(json!({"path": missing})).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn environment_paths_and_launch_options_stay_with_the_selected_instance() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let root = studio.data.path().join("ComfyUI");
    let shared = studio.data.path().join("Shared folders");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.py"), "").unwrap();
    let mut profile = json!({
        "name":"Personal","kind":"local","directory":root,"url":"http://127.0.0.1:1","launch_args":"--lowvram",
        "setup":{"models":shared.join("models"),"input":shared.join("input"),"output":shared.join("output"),
            "venv":true,"pip":"huawei","torch_source":"nju","network":"personal_cloud","lan":true}
    });
    let saved = body(
        studio
            .call(
                &cookie,
                Method::PUT,
                "/api/instances/default",
                Some(&profile),
            )
            .await,
    )
    .await;
    assert_eq!(saved["setup"]["pip"], "huawei");
    assert_eq!(saved["setup"]["torch_source"], "nju");
    assert_eq!(saved["setup"]["network"], "personal_cloud");
    // Extra settings in a stored profile must not block the entire instance list.
    rusqlite::Connection::open(studio.data.path().join("studio.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE instances SET profile=json_set(profile, '$.setup.version', '') WHERE id='default'",
            [],
        )
        .unwrap();
    let list = body(
        studio
            .call(&cookie, Method::GET, "/api/instances", None)
            .await,
    )
    .await;
    assert_eq!(list["active_id"], "default");
    assert_eq!(list["instances"][0], saved);
    // Removing a source from the catalog must not leave an instance with an empty index list.
    rusqlite::Connection::open(studio.data.path().join("studio.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE instances SET profile=json_set(profile, '$.setup.pip', 'unavailable') WHERE id='default'",
            [],
        )
        .unwrap();
    let refreshed = body(
        studio
            .call(&cookie, Method::GET, "/api/instances", None)
            .await,
    )
    .await;
    assert_eq!(refreshed["instances"][0]["setup"]["pip"], "auto");
    let details = body(
        studio
            .call(&cookie, Method::GET, "/api/instances/default/details", None)
            .await,
    )
    .await;
    for key in ["models", "input", "output"] {
        assert_eq!(details["paths"][key], profile["setup"][key]);
    }
    let args = &details["launch"]["args"];
    assert_eq!(args[1], "0.0.0.0");
    assert_eq!(args[3], "1");
    assert_eq!(args[10], "--lowvram");
    profile["launch_args"] = json!("--output-directory /other");
    assert_eq!(
        studio
            .call(
                &cookie,
                Method::PUT,
                "/api/instances/default",
                Some(&profile)
            )
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    profile["launch_args"] = json!("");
    for key in ["pip", "torch_source", "python_source"] {
        let mut invalid = profile.clone();
        invalid["setup"][key] = json!("other");
        assert_eq!(
            studio
                .call(
                    &cookie,
                    Method::PUT,
                    "/api/instances/default",
                    Some(&invalid)
                )
                .await
                .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}

#[tokio::test]
async fn ssh_probe_and_save_reject_missing_credentials_and_system_keys() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    for auth in [None, Some("agent"), Some("password"), Some("key")] {
        let mut input = json!({
            "name":"Cloud","kind":"remote","url":"http://127.0.0.1:6006",
            "ssh":{"host":"example.invalid","username":"test"}
        });
        if let Some(auth) = auth {
            input["ssh"]["auth"] = json!(auth);
        }
        for (path, payload) in [
            ("/api/instances/probe", json!({"profile": input})),
            ("/api/instances", input),
        ] {
            let reply = studio
                .call(&cookie, Method::POST, path, Some(&payload))
                .await;
            assert_eq!(
                reply.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{path} {auth:?}"
            );
        }
    }
}

#[tokio::test]
async fn ssh_credentials_are_secret_and_scoped_to_the_login_and_method() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let mut input = json!({
        "name":"Cloud","kind":"remote","scene":"autodl-app","url":"http://127.0.0.1:6006",
        "ssh":{"auth":"key","host":"example.invalid","username":"test","port":22,
            "private_key":"-----BEGIN OPENSSH PRIVATE KEY-----\nsecret-key-test\n-----END OPENSSH PRIVATE KEY-----","password":"a secret passphrase"}
    });
    let saved = body(
        studio
            .call(&cookie, Method::POST, "/api/instances", Some(&input))
            .await,
    )
    .await;
    assert_eq!(saved["ssh"]["has_key"], true);
    assert_eq!(saved["ssh"]["has_password"], false);
    assert!(saved["ssh"].get("private_key").is_none());
    assert!(saved["ssh"].get("password").is_none());
    let db = rusqlite::Connection::open(studio.data.path().join("studio.sqlite3")).unwrap();
    let (profile, token): (String, Vec<u8>) = db
        .query_row(
            "SELECT profile,password FROM instances WHERE id=?",
            [saved["id"].as_str().unwrap()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    for text in [profile, String::from_utf8(token).unwrap()] {
        assert!(!text.contains("secret-key-test") && !text.contains("a secret passphrase"));
    }
    let path = format!("/api/instances/{}", saved["id"].as_str().unwrap());
    input["ssh"].as_object_mut().unwrap().remove("private_key");
    input["ssh"].as_object_mut().unwrap().remove("password");
    input["name"] = json!("Renamed");
    let edited = body(studio.call(&cookie, Method::PUT, &path, Some(&input)).await).await;
    assert_eq!(edited["ssh"]["has_key"], true);
    input["ssh"]["auth"] = json!("password");
    assert_eq!(
        studio
            .call(&cookie, Method::PUT, &path, Some(&input))
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    input["ssh"]["password"] = json!("test password");
    body(studio.call(&cookie, Method::PUT, &path, Some(&input)).await).await;
    input["ssh"].as_object_mut().unwrap().remove("password");
    let edited = body(studio.call(&cookie, Method::PUT, &path, Some(&input)).await).await;
    assert_eq!(edited["ssh"]["has_password"], true);
    assert_eq!(edited["ssh"]["has_key"], false);
    assert!(edited["ssh"].get("password").is_none());
    input["ssh"]["username"] = json!("someone-else");
    assert_eq!(
        studio
            .call(&cookie, Method::PUT, &path, Some(&input))
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn instance_directory_prefers_the_program_folder_and_rejects_ambiguous_data_roots() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    for (manager, argv, nodes, expected) in [
        (
            Some("/program"),
            vec!["/wrong/main.py", "--base-directory=/data"],
            vec!["/data/custom_nodes"],
            Some("/program"),
        ),
        (
            None,
            vec![r"D:\Apps\ComfyUI\main.py"],
            vec![],
            Some(r"D:\Apps\ComfyUI"),
        ),
        (
            Some("relative"),
            vec!["ComfyUI/main.py"],
            vec!["/srv/ComfyUI/custom_nodes"],
            Some("/srv/ComfyUI"),
        ),
        (
            None,
            vec!["main.py", "--base-directory", "/data"],
            vec!["/data/custom_nodes"],
            None,
        ),
        (
            None,
            vec!["main.py"],
            vec!["/a/custom_nodes", "/b/custom_nodes"],
            None,
        ),
    ] {
        let mut routes = Router::new()
            .route(
                "/system_stats",
                get(move || {
                    let stats = json!({"system":{"argv":argv}});
                    async move { Json(stats) }
                }),
            )
            .route(
                "/internal/folder_paths",
                get(move || {
                    let folders = json!({"custom_nodes":nodes});
                    async move { Json(folders) }
                }),
            );
        if let Some(directory) = manager {
            routes = routes.route(
                "/studio-manager/instance",
                get(move || async move { Json(json!({"scene":"standard","directory":directory})) }),
            );
        }
        let engine = Server::start(routes).await;
        let profile = json!({"name":"Remote", "kind":"remote", "url":engine.url});
        let probe = body(
            studio
                .call(
                    &cookie,
                    Method::POST,
                    "/api/instances/probe",
                    Some(&json!({"profile":profile})),
                )
                .await,
        )
        .await;
        assert_eq!(probe["online"], true);
        assert_eq!(probe["directory"], json!(expected));
        let saved = body(
            studio
                .call(&cookie, Method::POST, "/api/instances", Some(&profile))
                .await,
        )
        .await;
        assert_eq!(saved["directory"], expected.unwrap_or_default());
        let url = format!("/api/instances/{}/details", saved["id"].as_str().unwrap());
        let details = body(studio.call(&cookie, Method::GET, &url, None).await).await;
        assert_eq!(details["paths"]["root"], json!(expected));
        if manager == Some("/program") {
            assert_eq!(details["paths"]["custom_nodes"], "/data/custom_nodes");
        }
    }
}

#[tokio::test]
async fn remote_instance_scene_follows_studio_manager_across_probes_saves_and_reconnects() {
    check_instance_scene("remote").await;
}

#[tokio::test]
async fn local_instance_scene_follows_studio_manager_across_probes_saves_and_reconnects() {
    check_instance_scene("local").await;
}

async fn check_instance_scene(kind: &str) {
    let scene = Arc::new(Mutex::new("autodl-app"));
    let reported = scene.clone();
    let engine = Server::start(
        Router::new()
            .route(
                "/comfy/system_stats",
                get(|| async { Json(json!({"system": {}})) }),
            )
            .route(
                "/comfy/studio-manager/instance",
                get(move || {
                    let scene = *reported.lock().unwrap();
                    async move { Json(json!({"scene": scene})) }
                }),
            ),
    )
    .await;
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    let mut input = json!({
        "name": "ComfyUI", "kind": kind, "url": format!("{}/comfy", engine.url),
        "scene": "autodl-container", "directory": "/srv/ComfyUI",
    });
    let probe = body(
        studio
            .call(
                &cookie,
                Method::POST,
                "/api/instances/probe",
                Some(&json!({"profile": input})),
            )
            .await,
    )
    .await;
    assert_eq!(probe["online"], true);
    assert_eq!(probe["scene"], "autodl-app");
    let saved = body(
        studio
            .call(&cookie, Method::POST, "/api/instances", Some(&input))
            .await,
    )
    .await;
    assert_eq!(saved["scene"], "autodl-app");
    assert_eq!(saved["kind"], kind);
    let id = saved["id"].as_str().unwrap();
    let path = format!("/api/instances/{id}");
    let status = format!("{path}/status");
    let check = format!("{path}/model-files/check");
    let file = json!({"workflow_id":"t2i/moss-image-base@bf16","file_id":"diffusion_models:moss-image-base:bf16"});
    let choice = body(
        studio
            .call(&cookie, Method::POST, &check, Some(&file))
            .await,
    )
    .await;
    assert_eq!(choice["has_public_source"], true);

    *scene.lock().unwrap() = "invalid";
    input["name"] = json!("Renamed");
    let edited = body(studio.call(&cookie, Method::PUT, &path, Some(&input)).await).await;
    assert_eq!(edited["scene"], "autodl-app");
    for next in ["autodl-container", "standard"] {
        *scene.lock().unwrap() = next;
        let checked = body(studio.call(&cookie, Method::GET, &status, None).await).await;
        assert_eq!(checked["scene"], next);
        let list = body(
            studio
                .call(&cookie, Method::GET, "/api/instances", None)
                .await,
        )
        .await;
        let item = &list["instances"][1];
        assert_eq!(item["scene"], next);
        assert_eq!(item["kind"], kind);
        assert_eq!(item["directory"], "/srv/ComfyUI");
        assert_eq!(item["name"], "Renamed");
    }
    let choice = body(
        studio
            .call(&cookie, Method::POST, &check, Some(&file))
            .await,
    )
    .await;
    assert_eq!(choice["has_public_source"], false);
    *scene.lock().unwrap() = "autodl-app";
    let _ = body(studio.call(&cookie, Method::GET, &status, None).await).await;
    input["url"] = json!(engine.url);
    let changed = body(studio.call(&cookie, Method::PUT, &path, Some(&input)).await).await;
    assert_eq!(changed["scene"], "standard");
}

#[tokio::test]
async fn remote_instances_reject_start_and_stop_even_with_ssh_setup() {
    let requests = Arc::new(Mutex::new(0));
    let calls = requests.clone();
    let backend = Server::start(Router::new().fallback(move || async move {
        *calls.lock().unwrap() += 1;
        StatusCode::SERVICE_UNAVAILABLE
    }))
    .await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let db = rusqlite::Connection::open(studio.data.path().join("studio.sqlite3")).unwrap();
    // Seed the offline SSH profile without credentials so no SSH process can run.
    for profile in [
        json!({"kind":"remote","name":"Direct","url":backend.url}),
        json!({
            "kind":"remote","name":"SSH","url":backend.url,"directory":"/srv/ComfyUI",
            "ssh":{"auth":"password","host":"example.invalid","username":"test"},
            "setup":{"managed":true,"auto_start":"generate","idle_minutes":5}
        }),
    ] {
        db.execute(
            "UPDATE instances SET profile=? WHERE id='default'",
            [profile],
        )
        .unwrap();
        let status = body(studio.call(&cookie, Method::GET, "/api/engine", None).await).await;
        assert_eq!(status["can_start"], false);
        assert_eq!(status["can_stop"], false);
        assert_eq!(status["can_restart"], false);
        let before = *requests.lock().unwrap();
        for action in ["start", "stop"] {
            let path = format!("/api/engine/{action}");
            let result = studio.call(&cookie, Method::POST, &path, None).await;
            assert_eq!(result.status(), StatusCode::CONFLICT, "{path}");
            assert_eq!(
                result.json::<Value>().await.unwrap()["detail"],
                "Start or stop ComfyUI on the remote server."
            );
            assert_eq!(*requests.lock().unwrap(), before);
        }
    }
}

#[tokio::test]
async fn ssh_setup_rejects_automatic_start_and_idle_stop() {
    let studio = Studio::new("http://127.0.0.1:1").await;
    let cookie = studio.setup().await;
    for setup in [
        json!({"auto_start":"open"}),
        json!({"auto_start":"generate"}),
        json!({"idle_minutes":5}),
    ] {
        let profile = json!({
            "kind":"remote","name":"SSH","url":"http://127.0.0.1:8180",
            "ssh":{"auth":"password","host":"example.invalid","username":"test"},
            "directory":"/srv/ComfyUI","setup":setup
        });
        let result = studio
            .call(&cookie, Method::POST, "/api/instances", Some(&profile))
            .await;
        assert_eq!(result.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            result.json::<Value>().await.unwrap()["detail"],
            "Check the startup settings and installation folder."
        );
    }
}

#[tokio::test]
async fn restart_uses_the_selected_manager_and_checks_queue_and_permissions() {
    for prefix in ["v2/", ""] {
        let calls = Arc::new(Mutex::new(0));
        let reboot = calls.clone();
        let queued = Arc::new(Mutex::new(true));
        let queue = queued.clone();
        let backend = Server::start(
            Router::new()
                .route(
                    "/system_stats",
                    get(|| async { Json(json!({"system": {}})) }),
                )
                .route(
                    "/queue",
                    get(move || async move {
                        let pending = if *queue.lock().unwrap() {
                            json!([[1]])
                        } else {
                            json!([])
                        };
                        Json(json!({"queue_running":[],"queue_pending":pending}))
                    }),
                )
                .route(
                    &format!("/{prefix}manager/version"),
                    get(|| async { "V4.5" }),
                )
                .route(
                    &format!("/{prefix}manager/reboot"),
                    post(move |Json(payload): Json<Value>| async move {
                        assert_eq!(payload, json!({}));
                        let mut n = reboot.lock().unwrap();
                        *n += 1;
                        if *n == 1 {
                            StatusCode::FORBIDDEN
                        } else {
                            StatusCode::OK
                        }
                    }),
                ),
        )
        .await;
        let studio = Studio::new("http://127.0.0.1:1").await;
        let cookie = studio.setup().await;
        let profile = json!({"kind":"remote","name":"Remote","url":backend.url});
        let item = body(
            studio
                .call(&cookie, Method::POST, "/api/instances", Some(&profile))
                .await,
        )
        .await;
        let id = item["id"].as_str().unwrap();
        let status = body(
            studio
                .call(
                    &cookie,
                    Method::GET,
                    &format!("/api/instances/{id}/status"),
                    None,
                )
                .await,
        )
        .await;
        assert_eq!(status["can_restart"], true);
        assert_eq!(status["can_start"], false);
        assert_eq!(status["can_stop"], false);
        let endpoint = format!("/api/engine/restart?instance_id={id}");
        let restart = || studio.call(&cookie, Method::POST, &endpoint, None);
        assert_eq!(restart().await.status(), StatusCode::CONFLICT);
        assert_eq!(*calls.lock().unwrap(), 0);
        *queued.lock().unwrap() = false;
        assert_eq!(restart().await.status(), StatusCode::CONFLICT);
        let next = body(restart().await).await;
        assert_eq!(next["instance_id"], id);
        assert_eq!(next["status"], "running");
        assert_eq!(*calls.lock().unwrap(), 2);
    }
}

#[tokio::test]
async fn restart_without_manager_is_limited_to_running_local_instances() {
    let backend = Server::start(
        Router::new()
            .route(
                "/system_stats",
                get(|| async { Json(json!({"system":{}})) }),
            )
            .route(
                "/v2/manager/version",
                get(|| async { "<html>not a Manager response</html>" }),
            )
            .route(
                "/queue",
                get(|| async { Json(json!({"queue_running":[],"queue_pending":[]})) }),
            ),
    )
    .await;
    let studio = Studio::new(&backend.url).await;
    let cookie = studio.setup().await;
    let get = || studio.call(&cookie, Method::GET, "/api/engine", None);
    assert_eq!(body(get().await).await["can_restart"], true);
    let restart = || studio.call(&cookie, Method::POST, "/api/engine/restart", None);
    assert_eq!(restart().await.status(), StatusCode::CONFLICT);
    for (kind, url) in [
        ("remote", backend.url.as_str()),
        ("local", "http://127.0.0.1:1"),
    ] {
        body(
            studio
                .call(
                    &cookie,
                    Method::PUT,
                    "/api/instances/default",
                    Some(&json!({"kind":kind,"url":url,"name":"Test"})),
                )
                .await,
        )
        .await;
        assert_eq!(body(get().await).await["can_restart"], false);
        assert_eq!(restart().await.status(), StatusCode::CONFLICT);
    }
}

#[tokio::test]
async fn optional_inventory_failure_is_not_a_missing_model() {
    let listing = Arc::new(Mutex::new(None::<Vec<String>>));
    let mock = Server::start(
        Router::new()
            .route(
                "/system_stats",
                get(|| async { Json(json!({"system": {}})) }),
            )
            .route(
                "/models/loras",
                get(
                    |State(files): State<Arc<Mutex<Option<Vec<String>>>>>| async move {
                        files
                            .lock()
                            .unwrap()
                            .clone()
                            .map(Json)
                            .ok_or(StatusCode::SERVICE_UNAVAILABLE)
                    },
                ),
            )
            .with_state(listing.clone()),
    )
    .await;
    let studio = Studio::new(&mock.url).await;
    let cookie = studio.setup().await;
    let base = "/api/instances/default/model-files";
    let url = format!("{base}?workflow_id=t2i/flux-2-klein-4b");
    let catalog = body(studio.call(&cookie, Method::GET, &url, None).await).await;
    let model = &catalog["optional_models"][0];
    let id = model["id"].as_str().unwrap();
    let path = model["recommendations"][0].as_str().unwrap();
    let selected = json!({"workflow_id":catalog["id"],"file_id":id,"path":path});
    let request = json!({
        "workflow_id":catalog["id"], "capability":catalog["capability"],
        "operation":catalog["operation"],"prompt":"A pear","file_paths":{(id):path}
    });
    for (files, exists, code) in [
        (None, Value::Null, Some(StatusCode::SERVICE_UNAVAILABLE)),
        (Some(vec![]), json!(false), Some(StatusCode::CONFLICT)),
        (Some(vec![path.to_owned()]), json!(true), None),
    ] {
        *listing.lock().unwrap() = files;
        let check = body(
            studio
                .call(
                    &cookie,
                    Method::POST,
                    &format!("{base}/check"),
                    Some(&selected),
                )
                .await,
        )
        .await;
        assert_eq!(check["exists"], exists);
        assert_eq!(check["file"]["exists"], exists);
        assert_eq!(check["file"]["selected_recommendation"], true);
        if let Some(status) = code {
            let response = studio
                .call(&cookie, Method::POST, "/api/jobs/validate", Some(&request))
                .await;
            assert_eq!(response.status(), status);
            if status == StatusCode::CONFLICT {
                assert_eq!(
                    response.json::<Value>().await.unwrap()["detail"]["file_id"],
                    id
                );
            }
        }
    }
}
