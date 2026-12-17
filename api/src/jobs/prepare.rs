use crate::{
    AppState, assets,
    data::*,
    error::{Error, Result},
    instances::{Engine, connection},
    models::ModelResolver,
    workflows::{Catalog, Template, build_prompt, check_prompt, parameters},
};
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, VecDeque};

#[derive(Deserialize, serde::Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub role: String,
    pub asset_id: String,
}

fn empty() -> Value {
    json!({})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobRequest {
    pub instance_id: Option<String>,
    pub capability: String,
    pub operation: String,
    pub workflow_id: Option<String>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub inputs: Vec<Input>,
    #[serde(default = "empty")]
    pub params: Value,
    #[serde(default)]
    pub file_paths: Paths,
    /// Current policy versions shown in the interactive workspace.
    pub reviewed_licenses: Option<Vec<String>>,
}

fn slots(w: &Value, inputs: &[Input]) -> Option<Vec<Value>> {
    if !(w["min_inputs"].as_u64()?..=w["max_inputs"].as_u64()?).contains(&(inputs.len() as u64)) {
        return None;
    }
    if w["reference_limits"].is_object() {
        let mut counts = HashMap::new();
        let mut out = vec![];
        for i in inputs {
            let slot = array(&w["input_slots"])
                .iter()
                .find(|slot| slot["role"] == i.role)?;
            let kind = json_str(&slot["kind"]);
            let count = counts.entry(kind).or_insert(0);
            *count += 1;
            if *count > w["reference_limits"][kind].as_u64()? {
                return None;
            }
            out.push(slot.clone());
        }
        Some(out)
    } else {
        let slots = array(&w["input_slots"]).get(..inputs.len())?;
        let mut actual = inputs.iter().map(|i| i.role.as_str()).collect::<Vec<_>>();
        let mut expected = slots
            .iter()
            .map(|slot| json_str(&slot["role"]))
            .collect::<Vec<_>>();
        actual.sort_unstable();
        expected.sort_unstable();
        (actual == expected).then(|| slots.to_vec())
    }
}

fn select<'a>(catalog: &'a Catalog, b: &JobRequest) -> Result<&'a Template> {
    if let Some(id) = &b.workflow_id {
        return catalog.template(id);
    }
    let voice_ids: Vec<_> = b
        .file_paths
        .iter()
        .filter(|(key, value)| !value.is_empty() && catalog.voices.contains_key(*key))
        .map(|(key, _)| key.as_str())
        .collect();
    let defocus = b.operation == "restore" && crate::workflows::video::needs_focus(&b.prompt);
    let mut err = None;
    // Try the operation's default first, subject to the same inputs and settings as every other recipe.
    let templates = &catalog.templates;
    let preferred = templates
        .iter()
        .filter(|t| t.catalog["operation_default"] == true);
    let others = templates
        .iter()
        .filter(|t| t.catalog["operation_default"] != true);
    for t in preferred.chain(others) {
        let w = &t.catalog;
        if w["spec_id"] != w["default_spec"]
            || w["capability"] != b.capability
            || w["operation"] != b.operation
            || (w["repair_type"].is_string() && (w["repair_type"] == "Out of focus") != defocus)
            || slots(w, &b.inputs).is_none()
            || object(&b.params)
                .keys()
                .any(|k| w["defaults"].get(k).is_none())
        {
            continue;
        }
        if !voice_ids.is_empty() && !voice_ids.contains(&json_str(&t.spec["voice_model"]["id"])) {
            continue;
        }
        if let Err(e) = parameters(t, &b.params) {
            err.get_or_insert(e);
            continue;
        }
        return Ok(t);
    }
    Err(err
        .unwrap_or_else(|| Error::invalid("No creation mode supports these files and settings.")))
}
// Match the 24 fps timeline used by StudioH3Clip for edited frames.
fn validate_edit_range(values: &Value, seconds: f64) -> Result<()> {
    let frames = |time: f64| (time * 24.).round_ties_even();
    let total = frames(seconds);
    let length = frames(number(&values["duration"]));
    if let Some(time) = values["frame_time"].as_f64()
        && frames(time) >= total.min(length)
    {
        return Err(Error::invalid(
            "Choose a frame within the part of the video you are editing.",
        ));
    }
    Ok(())
}

pub(super) struct Prepared {
    pub(super) workflow: Value,
    pub(super) graph: Value,
    pub(super) assets: Vec<Value>,
    pub(super) online: bool,
    pub(super) skipped: Vec<String>,
}

pub(super) async fn prepare(
    state: &AppState,
    e: &Engine,
    b: &JobRequest,
    start_engine: bool,
) -> Result<Prepared> {
    if b.prompt.chars().count() > 16000
        || b.inputs.len() > 32
        || b.inputs.iter().any(|i| {
            i.role.is_empty()
                || i.role.len() > 80
                || i.asset_id.is_empty()
                || i.asset_id.len() > 100
        })
        || !b.params.is_object()
        || object(&b.params).len() > 60
        || b.file_paths.len() > 256
    {
        return Err(Error::invalid(
            "Check the creation settings and media files.",
        ));
    }
    let t = select(&state.catalog, b)?;
    if matches!(json_str(&t.catalog["kind"]), "image" | "video") {
        crate::components::require_ffmpeg(state).await?;
    }
    if start_engine {
        crate::instances::ensure(e).await?;
    }
    let stats = e.stats().await;
    let online = stats.is_some();
    let mut models = ModelResolver::new(state, e)
        .for_job(t, b.file_paths.clone(), stats.as_ref())
        .await?;
    let w = &mut models.workflow;
    if w["capability"] != b.capability || w["operation"] != b.operation {
        return Err(Error::invalid(
            "The selected model does not support this creation mode.",
        ));
    }
    let slots = slots(w, &b.inputs).ok_or_else(|| {
        Error::invalid("Add the types and number of media files required by this mode.")
    })?;
    let mut by_role = HashMap::<&str, VecDeque<&str>>::new();
    for i in &b.inputs {
        by_role.entry(&i.role).or_default().push_back(&i.asset_id);
    }
    let mut assets = vec![];
    let mut names = vec![];
    let limits = &w["reference_duration"];
    let mut durations = HashMap::new();
    for slot in &slots {
        let role = json_str(&slot["role"]);
        let a = assets::asset(
            &state.db()?,
            by_role.get_mut(role).unwrap().pop_front().unwrap(),
        )?;
        if a["kind"] != slot["kind"] {
            return Err(Error::invalid(format!(
                "“{}” has the wrong media type.",
                json_str(&slot["label"])
            )));
        }
        let path = assets::path(state, &a);
        if !path.is_file() {
            return Err(Error::invalid(
                "The referenced media file is missing. Upload it again.",
            ));
        }
        if limits.is_object() && matches!(json_str(&a["kind"]), "audio" | "video") {
            let seconds =
                (assets::duration(state, &path, json_str(&a["kind"]), number(&limits["max"]))
                    .await?
                    * 1000.)
                    .round()
                    / 1000.;
            if seconds < number(&limits["min"]) || seconds > number(&limits["max"]) {
                return Err(Error::invalid(format!(
                    "“{}” must be between {} and {} seconds long.",
                    json_str(&a["name"]),
                    limits["min"],
                    limits["max"]
                )));
            }
            let total = durations.entry(role).or_insert(0.);
            *total += seconds;
            if (*total * 1000.).round() / 1000. > number(&limits["total"]) {
                return Err(Error::invalid(format!(
                    "The combined duration of {} can be up to {} seconds.",
                    json_str(&slot["label"]),
                    limits["total"]
                )));
            }
        }
        names.push(format!("studio/{}", json_str(&a["filename"])));
        assets.push(a);
    }
    if w["edit_video"].is_object() && b.params["edit_size"] == "custom" {
        let values = parameters(t, &b.params)?;
        let dimensions = assets::video_dimensions(state, &assets::path(state, &assets[0])).await?;
        crate::workflows::video::check_size(w, &values, Some(dimensions))?;
    }
    w["input_slots"] = slots.into();
    if w["defaults"].get("frame_time").is_some() {
        let values = parameters(t, &b.params)?;
        let duration = number(&values["duration"]);
        let seconds =
            assets::duration(state, &assets::path(state, &assets[0]), "video", duration).await?;
        let limit = number(&w["edit_video"]["seconds"]);
        validate_edit_range(&values, seconds.min(limit))?;
    }
    let graph = build_prompt(
        &state.catalog,
        t,
        b.prompt.trim(),
        &names,
        &b.params,
        &models.paths,
    )?;
    if online
        && object(&graph)
            .values()
            .any(|n| n["class_type"] == "StudioH3Finish")
    {
        let info = e.read("object_info/StudioH3Finish").await;
        if !info.is_some_and(|nodes| {
            let finish = &nodes["StudioH3Finish"];
            finish.is_object() && array(&finish["output"]).len() >= 3
        }) {
            return Err(Error::invalid(
                "Update Studio Manager on this instance and restart ComfyUI to use video editing.",
            ));
        }
    }
    models.check_dependencies(&state.catalog, t, &graph)?;
    validate_graph(state, &graph, &state.catalog.signatures)?;
    Ok(Prepared {
        workflow: models.workflow,
        assets,
        graph,
        online,
        skipped: models.skipped,
    })
}

fn validate_graph(s: &AppState, g: &Value, registry: &Value) -> Result<()> {
    let issues = check_prompt(g, registry, &s.catalog.model_inputs);
    if !issues.is_empty() {
        return Err(Error::invalid(issues.join("\n")));
    }
    Ok(())
}

pub async fn validate(state: &AppState, b: &JobRequest) -> Result<Value> {
    let e = connection(state, b.instance_id.as_deref(), false).await?;
    let p = prepare(state, &e, b, false).await?;
    if p.online {
        let mut schema = json!({});
        for n in object(&p.graph).values() {
            let k = json_str(&n["class_type"]);
            if schema.get(k).is_none() {
                let v = e
                    .read(&format!("object_info/{}", segment(k)))
                    .await
                    .ok_or_else(|| {
                        Error::unavailable("The engine disconnected. Try checking again shortly.")
                    })?;
                merge(&mut schema, &v);
            }
        }
        validate_graph(state, &p.graph, &schema)?;
    }
    Ok(json!({
        "workflow_id": p.workflow["id"],
        "capability": b.capability,
        "operation": b.operation,
        "instance_id": e.id,
        "valid": true,
        "license": p.workflow["license"],
        "engine_checked": p.online,
        "skipped_optional_models": p.skipped,
        "node_count": object(&p.graph).len(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_selection_prefers_compatible_operation_defaults() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let catalog = Catalog::load(root).unwrap();
        for base in [
            "t2i/flux-2-klein-4b",
            "r2i/flux-2-klein-4b",
            "i2i/moss-image-sft",
            "t2v/wan2.2",
            "i2v/wan2.2",
            "i2v/wan2.2-first-last",
            "r2v/wan2.2-animate-move",
            "tts/qwen3-tts",
            "vc/qwen3-tts",
            "vd/qwen3-tts",
            "t2m/ace-step-1.5",
        ] {
            let template = catalog.template(base).unwrap();
            let w = &template.catalog;
            assert_eq!(w["operation_default"], true, "{base}");
            assert_eq!(
                catalog.default_license(template)["status"],
                "allowed",
                "{base}"
            );
            let inputs: Vec<_> = array(&w["input_slots"])
                .iter()
                .take(w["min_inputs"].as_u64().unwrap() as usize)
                .map(|slot| json!({"role":slot["role"], "asset_id":"sample"}))
                .collect();
            let mut params = json!({});
            if w["operation"] == "voice_design" {
                params["voice_description"] = "A calm, warm narrator.".into();
            }
            let request = serde_json::from_value(json!({
                "capability":w["capability"], "operation":w["operation"],
                "inputs":inputs, "params":params
            }))
            .unwrap();
            assert_eq!(
                select(&catalog, &request).unwrap().catalog["id"],
                w["id"],
                "{base}"
            );
        }

        let mut music: JobRequest = serde_json::from_value(json!({
            "capability":"audio.generate", "operation":"text_to_music"
        }))
        .unwrap();
        let chosen = |b: &JobRequest| select(&catalog, b).unwrap().catalog["series_id"].clone();
        assert_eq!(chosen(&music), "ace-step-1.5");
        music.params = json!({"duration":5});
        assert_eq!(chosen(&music), "minimax-music-3");
        music.params = json!({});
        music.workflow_id = Some("t2m/yue2".into());
        assert_eq!(chosen(&music), "yue2");
    }

    #[test]
    fn edit_range_uses_real_and_selected_duration() {
        let pin = json!({"frame_time": 2, "duration": 3});
        assert!(validate_edit_range(&pin, 2.).is_err());
        assert!(validate_edit_range(&pin, 3.).is_ok());
        assert!(validate_edit_range(&json!({"frame_time": 3, "duration": 3}), 5.).is_err());
    }
}
