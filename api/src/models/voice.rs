use super::Inventory;
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
    workflows::{Template, voice_supported},
};
use serde_json::json;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
fn nonempty(path: &Path) -> bool {
    let Ok(m) = path.metadata() else { return false };
    if !m.is_file() || m.len() == 0 {
        return false;
    }
    if m.len() > 1024 {
        return true;
    }
    let mut b = [0; 64];
    fs::File::open(path)
        .and_then(|mut f| f.read(&mut b))
        .is_ok_and(|n| !b[..n].starts_with(b"version https://git-lfs.github.com/spec/"))
}
fn weight(path: &Path) -> bool {
    if !nonempty(path) {
        return false;
    }
    let name = path.file_name().unwrap().to_string_lossy();
    if !name.ends_with(".index.json") {
        return true;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    let Ok(v) = read(path) else { return false };
    let weights = object(&v["weight_map"]);
    !weights.is_empty()
        && weights.values().all(|v| {
            v.as_str().is_some_and(|n| {
                !n.contains(['/', '\\', ':'])
                    && n.ends_with(if name.starts_with("model.safetensors") {
                        ".safetensors"
                    } else {
                        ".bin"
                    })
                    && nonempty(&parent.join(n))
            })
        })
}
async fn local(inv: &mut Inventory<'_>, key: &str, required: &Value) -> Option<Value> {
    let root = inv.local().await?.clone();
    let folders = inv.read("internal/folder_paths").await.unwrap_or_default();
    let candidates: Vec<_> = strings(&folders["TTS"])
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .chain([root.join("TTS")])
        .map(|dir| dir.join(key))
        .collect();
    let ready = candidates.iter().find(|dir| {
        array(required)
            .iter()
            .all(|group| strings(group).any(|name| weight(&dir.join(name))))
    });
    let target = ready
        .or_else(|| candidates.iter().find(|dir| dir.is_dir()))
        .or_else(|| candidates.first())?;
    Some(json!({"location": target, "ready": ready.is_some()}))
}
pub async fn package(
    state: &AppState,
    t: &Template,
    version: &str,
    artifact_id: Option<&str>,
    inv: &mut Inventory<'_>,
) -> Result<Value> {
    let spec = &t.spec["voice_model"];
    if !spec.is_object() || !voice_supported(spec, version) {
        return Err(Error::invalid(
            "Choose a voice model supported by this workflow.",
        ));
    }
    let key = json_str(&spec["options"][version]["directory"]);
    let name = base(key);
    let entry = &spec["options"][version];
    let required = &entry["required_files"];
    let records = array(&entry["artifacts"]);
    let records = if let Some(id) = artifact_id {
        let record = records
            .iter()
            .find(|record| record["id"] == id)
            .ok_or_else(|| Error::invalid("Choose a file for the selected voice model."))?;
        std::slice::from_ref(record)
    } else {
        records
    };
    let info = match inv
        .read(&format!(
            "studio-manager/voice-package?directory={}",
            segment(key)
        ))
        .await
    {
        Some(v) if v["ready"].is_boolean() => v,
        _ => local(inv, key, required).await.unwrap_or_default(),
    };
    let scene = state.catalog.scene(&inv.e.profile.scene)?;
    let preferred = &t.spec["preferred_projects"];
    let sources = state.catalog.sources(records, scene, preferred);
    let public = sources.iter().find(|s| s["path"].is_string());
    Ok(json!({
        "id": spec["id"],
        "label": name,
        "voice_version": version,
        "size_bytes": entry["weight_bytes"],
        "filename": records.first().map(|r| &r["name"]),
        "artifact_id": artifact_id,
        "directory": "TTS",
        "path": key,
        "display_folder": info["location"],
        "storage": info["storage"],
        "exists": info["ready"],
        "required_files": required,
        "download_urls": sources.iter().filter(|s|s["url"].is_string()).collect::<Vec<_>>(),
        "public_source": public,
        "public_path": public.and_then(|s|s["path"].as_str()),
        "public_link_command": null,
    }))
}
