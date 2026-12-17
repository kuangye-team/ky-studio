use crate::{
    AppState,
    data::*,
    error::{Error, Result},
    instances, models,
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Menu {
    mode: Option<String>,
}

// The menu is independent of instance paths, installed files and network state.
// Group compatible precisions without repeating the controls for each file.
async fn list(State(state): State<AppState>, Query(q): Query<Menu>) -> Json<Value> {
    let mut groups = Object::new();
    for t in &state.catalog.templates {
        let w = &t.catalog;
        if q.mode.as_ref().is_some_and(|mode| w["mode"] != *mode) {
            continue;
        }
        let base = w.get("base_workflow_id").unwrap_or(&w["id"]);
        let row = groups.entry(json_str(base)).or_insert_with(|| {
            let mut row = json!({"id":base, "variants":[]});
            for key in [
                "mode",
                "kind",
                "capability",
                "operation",
                "operation_label",
                "family_id",
                "family_name",
                "series_id",
                "model_name",
                "model_parameters",
                "quality",
                "output_fps",
                "repair_type",
                "max_inputs",
                "input_slots",
                "default_spec",
                "component_precisions",
            ] {
                if let Some(value) = w.get(key) {
                    row[key] = value.clone();
                }
            }
            if let Some(scene) = w["parameter_schema"].get("image_scene") {
                row["parameter_schema"] = json!({"image_scene":scene});
            }
            row
        });
        if w["operation_default"] == true {
            row["operation_default"] = true.into();
        }
        if let Some(spec) = w.get("spec_id") {
            let mut variant = json!({"spec_id":spec});
            if let Some(bit) = w.get("preferred_for_bit") {
                variant["preferred_for_bit"] = bit.clone();
            }
            row["variants"].as_array_mut().unwrap().push(variant);
        }
    }
    Json(Value::Array(groups.into_iter().map(|(_, v)| v).collect()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    workflow_id: String,
    scene: Option<String>,
    instance_id: Option<String>,
}

// Offline settings for just one selection. Live inventory is requested separately.
async fn detail(State(state): State<AppState>, Query(q): Query<Selection>) -> Result<Json<Value>> {
    let t = state.catalog.template(&q.workflow_id)?;
    let (scene, paths, unverified) = match q.scene {
        Some(scene) if q.instance_id.is_none() => (scene, Paths::new(), vec![]),
        Some(_) => return Err(Error::invalid("Choose either an instance or a setup type.")),
        None => {
            let p = instances::profile(&state, q.instance_id.as_deref())?;
            (
                p.scene,
                p.file_paths,
                models::unverified_paths(&state, q.instance_id.as_deref())?,
            )
        }
    };
    let inventory = Default::default();
    let mut w = state.catalog.workflow(t, &scene, &paths, &inventory)?;
    models::mark_unverified(&unverified, &mut w);
    Ok(Json(w))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/workflows", get(list))
        .route("/api/workflows/detail", get(detail))
}
