use crate::{AppState, data::*, error::Result};
use rusqlite::{Connection, params};
use serde_json::json;

// Remember only the logical destination. Custom URLs can include credentials.
pub(super) fn record(db: &Connection, instance: &str, path: &str, custom: bool) -> Result<()> {
    if custom {
        db.execute(
            "INSERT OR IGNORE INTO unverified_models(instance_id, path) VALUES(?,?)",
            [instance, path],
        )?;
    } else {
        db.execute(
            "DELETE FROM unverified_models WHERE instance_id=? AND path=?",
            [instance, path],
        )?;
    }
    Ok(())
}

pub(super) fn rename(db: &Connection, instance: &str, from: &str, to: &str) -> Result<()> {
    db.execute(
        "UPDATE OR REPLACE unverified_models SET path=? WHERE instance_id=? AND path=?",
        [to, instance, from],
    )?;
    Ok(())
}

pub(super) fn install(state: &AppState, instance: &str, file: &Value, custom: bool) -> Result<()> {
    let path = format!(
        "{}/{}",
        json_str(&file["directory"]),
        json_str(&file["path"])
    );
    let db = state.db()?;
    if !custom && file["voice_version"].is_string() {
        // A full reinstall replaces the package and its required files.
        db.execute(
            "DELETE FROM unverified_models WHERE instance_id=?1 AND (path=?2 OR instr(path, ?2 || '/')=1)",
            params![instance, path],
        )?;
        return Ok(());
    }
    record(&db, instance, &path, custom)
}

fn annotate(file: &mut Value, paths: &[String]) {
    let dir = json_str(&file["directory"]);
    let mut matches = vec![];
    for path in paths {
        let Some((folder, name)) = path.split_once('/') else {
            continue;
        };
        // Other filenames already fall back to unknown. A LoRA folder can
        // contain thousands of unrelated files, so keep the list slot-specific.
        if folder == dir
            && (file["path"] == name || file["license_names"].get(base(name)).is_some())
        {
            matches.push(name);
        }
    }
    if !matches.is_empty() {
        file["unverified_paths"] = json!(matches);
    }
    if let Some(children) = file.get_mut("companions").and_then(Value::as_object_mut) {
        for child in children.values_mut() {
            annotate(child, paths);
        }
    }
}

pub(crate) fn unverified_paths(state: &AppState, instance_id: Option<&str>) -> Result<Vec<String>> {
    let db = state.db()?;
    let mut stmt = db.prepare(
        "SELECT path FROM unverified_models WHERE instance_id=COALESCE(?1, (SELECT id FROM instances WHERE active=1))"
    )?;
    Ok(stmt
        .query_map([instance_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn mark_unverified(paths: &[String], workflow: &mut Value) {
    if paths.is_empty() {
        return;
    }
    for key in ["files", "optional_models"] {
        for file in workflow[key].as_array_mut().into_iter().flatten() {
            annotate(file, paths);
        }
    }
    if let Some(files) = workflow
        .get_mut("weight_files")
        .and_then(Value::as_object_mut)
    {
        for file in files.values_mut() {
            annotate(file, paths);
        }
    }
    if let Some(voice) = workflow.get_mut("voice_model") {
        for option in voice["options"].as_array_mut().into_iter().flatten() {
            let folder = format!("TTS/{}", json_str(&option["directory"]));
            if paths.iter().any(|path| {
                path.strip_prefix(&folder)
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
            }) && let Some(ids) = option["policy_ids"].as_array_mut()
                && !ids.iter().any(|id| id == "unknown")
            {
                ids.push("unknown".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_origins_follow_files_and_apply_only_to_matching_slots() -> Result<()> {
        let data = tempfile::tempdir()?;
        let state = AppState::open(crate::Config {
            data_dir: data.path().into(),
            engine_url: "http://127.0.0.1:1".into(),
            engine_dir: String::new(),
            ..crate::Config::from_env()?
        })?;
        let db = state.db()?;
        record(&db, "default", "loras/private/model.pt", true)?;
        record(&db, "default", "loras/unrelated.pt", true)?;
        rename(
            &db,
            "default",
            "loras/private/model.pt",
            "loras/private/style.pt",
        )?;
        let file = json!({"directory":"text_encoders","path":"projector.gguf"});
        let voice = json!({"directory":"TTS","path":"voices/base","voice_version":"v1"});
        install(&state, "default", &file, true)?;
        install(&state, "default", &voice, true)?;
        let example = json!({
            "files":[{"directory":"text_encoders","path":"encoder.gguf",
                "companions":{"encoder.gguf":file}}],
            "optional_models":[{"directory":"loras","path":"style.pt",
                "license_names":{"style.pt":["apache"],"model.pt":["apache"]}}],
            "voice_model":{"options":[{"directory":"voices/base","policy_ids":["apache"]},
                {"directory":"voices/base2","policy_ids":["apache"]}]}
        });
        let mut workflow = example.clone();
        mark_unverified(&unverified_paths(&state, Some("other"))?, &mut workflow);
        assert_eq!(workflow, example);
        mark_unverified(&unverified_paths(&state, Some("default"))?, &mut workflow);
        assert_eq!(
            workflow["files"][0]["companions"]["encoder.gguf"]["unverified_paths"],
            json!(["projector.gguf"])
        );
        assert_eq!(
            workflow["optional_models"][0]["unverified_paths"],
            json!(["private/style.pt"])
        );
        assert_eq!(
            workflow["voice_model"]["options"][0]["policy_ids"],
            json!(["apache", "unknown"])
        );
        assert_eq!(
            workflow["voice_model"]["options"][1]["policy_ids"],
            json!(["apache"])
        );
        install(&state, "default", &file, false)?;
        install(&state, "default", &voice, false)?;
        record(&db, "default", "loras/private/style.pt", false)?;
        let mut restored = example.clone();
        mark_unverified(&unverified_paths(&state, Some("default"))?, &mut restored);
        assert_eq!(restored, example);
        Ok(())
    }
}
