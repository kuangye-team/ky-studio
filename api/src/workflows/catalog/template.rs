use crate::{
    data::*,
    error::Result,
    workflows::{image, parameters, video},
};
use serde_json::json;
use std::path::Path;

#[derive(Clone)]
pub struct Template {
    pub graph: Value,
    pub companion_files: std::collections::HashSet<String>,
    pub component_variants: std::collections::HashMap<String, Vec<String>>,
    pub additional_files: std::collections::HashSet<String>,
    pub catalog: Value,
    pub spec: Value,
    pub options: Vec<Value>,
    pub files: Vec<String>,
    pub bindings: Vec<(String, String, String)>,
    pub params: Value,
    pub(in crate::workflows) schema:
        std::collections::BTreeMap<String, parameters::ParameterSchema>,
    pub alignment: i64,
}

pub(super) fn load(
    source: &crate::resources::Resources,
    dir: &Path,
    id: &str,
    mode: &Value,
    spec: &Value,
    series: &Value,
) -> Result<Template> {
    let (m, name) = id.split_once('/').unwrap();
    let graph_name = spec["template"].as_str().unwrap_or(name);
    let graph_mode = spec["graph_mode"].as_str().unwrap_or(m);
    let graph = source.json(dir.join(graph_mode).join(format!("flow-{graph_name}.json")))?;
    let mut params = json!({});
    let mut defaults = json!({});
    let mut limits = json!({});
    let mut choices = json!({});
    let mut choice_descriptions = json!({});
    let mut required = Vec::new();
    for (key, control) in object(&spec["parameters"]) {
        params[key] = control["bind"].clone();
        let target = &control["bind"][0];
        defaults[key] = control
            .get("default")
            .unwrap_or(&graph[json_str(&target[0])]["inputs"][json_str(&target[1])])
            .clone();
        for field in ["min", "max", "step"] {
            if let Some(value) = control.get(field) {
                limits[key][field] = value.clone();
            }
        }
        if let Some(descriptions) = control["choices"].as_object() {
            choices[key] = json!(descriptions.keys().collect::<Vec<_>>());
            choice_descriptions[key] = control["choices"].clone();
        } else if let Some(value) = control.get("choices") {
            choices[key] = value.clone();
        }
        if control["required"] == true {
            required.push(key);
        }
    }
    let mut slots = array(&spec["inputs"]).to_vec();
    for slot in &mut slots {
        slot.as_object_mut()
            .unwrap()
            .retain(|k, _| matches!(k.as_str(), "kind" | "role" | "label"));
    }
    let mut reference_limits = json!({});
    let refs = &spec["references"];
    if refs.is_object() {
        slots.clear();
        for (kind, socket) in object(&refs["sockets"]) {
            reference_limits[kind] = socket["max"].clone();
            slots.push(json!({
                "kind": kind,
                "role": format!("reference_{kind}"),
                "label": match kind.as_str(){"image"=>"Reference image","video"=>"Reference video",_=>"Reference audio"},
            }));
        }
    }
    let op = json_str(&spec["operation"]);
    let mut w = json!({
        "id": id,
        "mode": m,
        "kind": mode["kind"],
        "capability": mode["capability"],
        "operation": op,
        "operation_label": mode["operations"][op],
        "input_slots": slots,
        "min_inputs": spec["min_inputs"].as_u64().unwrap_or(if refs.is_object(){1}else{slots.len()as u64}),
        "max_inputs": refs["max_inputs"].as_u64().unwrap_or(slots.len()as u64),
        "prompt_required": spec["prompt"].is_array() && spec["optional_prompt"] != true,
        "hint": json_str(&spec["hint"]),
        "limits": limits,
        "choices": choices,
        "required_parameters": required,
        "series_id": spec["series"],
        "model_name": spec.get("model_name").unwrap_or(&series["name"]),
        "family_name": series["family"],
        "family_id": json_str(&series["family"]).to_lowercase(),
        "model_parameters": json_str(&spec["model_parameters"]),
        "documentation": series["documentation"],
    });
    if !object(&choice_descriptions).is_empty() {
        w["choice_descriptions"] = choice_descriptions;
    }
    if graph_name != name || graph_mode != m {
        w["graph_id"] = format!("{graph_mode}/{graph_name}").into();
    }
    for k in [
        "documentation",
        "reference_duration",
        "min_prompt_length",
        "quality",
        "output_fps",
        "multishot",
        "repair_type",
        "optional_prompt",
        "placeholder",
    ] {
        if let Some(val) = spec.get(k) {
            w[k] = val.clone()
        }
    }
    if refs.is_object() {
        w["reference_limits"] = reference_limits;
        if let Some(v) = refs.get("duration") {
            w["reference_duration"] = v.clone();
        }
    }
    let mut alignment = 16;
    if w["kind"] == "image" {
        alignment = image::configure(&mut w, &mut defaults, &graph, spec);
    } else if m == "v2v" && op != "upscale" {
        video::configure_edit(&mut w, &mut defaults);
    } else if w["kind"] == "video" {
        video::configure(
            &mut w,
            &mut defaults,
            &mut params,
            &graph,
            &spec["video_input"],
        );
    }
    if w["kind"] != "image"
        && let Some(presets) = spec.get("resolution_presets")
    {
        w["resolution_presets"] = presets.clone();
    }
    w["parameters"] = json!(object(&defaults).keys().collect::<Vec<_>>());
    w["defaults"] = defaults;
    let schema = parameters::compile(&mut w);
    Ok(Template {
        schema,
        graph,
        companion_files: Default::default(),
        component_variants: Default::default(),
        additional_files: Default::default(),
        catalog: w,
        params,
        bindings: vec![],
        files: vec![],
        spec: spec.clone(),
        alignment,
        options: vec![],
    })
}
