use std::{fs, time::Duration};
use tokio::{process::Command, time};

#[tokio::test]
async fn bundled_engine_starts_with_its_storage_paths_before_login() {
    let workspace = tempfile::tempdir().unwrap();
    let install = workspace.path().join("ComfyUI");
    let data = workspace.path().join("data");
    fs::create_dir(&install).unwrap();
    fs::write(
        install.join("main.py"),
        r#"import sys
from pathlib import Path

assert sys.argv[sys.argv.index("--base-directory") + 1] == "engine data"
assert sys.argv[sys.argv.index("--models-directory") + 1] == "mounted models"
assert Path("engine data/custom_nodes").is_dir()
Path("started").touch()
"#,
    )
    .unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_studio-server"))
        .env("STUDIO_API_PORT", "0")
        .env("STUDIO_DATA_DIR", &data)
        .env("COMFYUI_URL", "http://127.0.0.1:1")
        .env("COMFYUI_DIR", &install)
        .env("COMFYUI_AUTO_START", "open")
        .env(
            "COMFYUI_ARGS",
            "--base-directory 'engine data' --models-directory 'mounted models'",
        )
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let started = time::timeout(Duration::from_secs(10), async {
        while !install.join("started").exists() {
            assert!(server.try_wait().unwrap().is_none());
            time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    server.kill().await.unwrap();
    assert!(
        started.is_ok(),
        "Engine startup timed out. {}",
        fs::read_to_string(data.join("comfyui-default.log")).unwrap_or_default()
    );
}
