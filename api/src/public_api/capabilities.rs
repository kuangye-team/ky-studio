use crate::{
    AppState,
    data::{Value, array, json_str},
    error::Result,
};
use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

#[derive(Deserialize, Serialize, ToSchema)]
struct Slot {
    role: String,
    kind: String,
    label: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct Capability {
    /// Use this ID as workflow_id to select this model.
    id: String,
    capability: String,
    operation: String,
    /// Preferred when no workflow ID is given and the inputs and settings match.
    #[serde(default)]
    operation_default: bool,
    model_name: String,
    model_parameters: String,
    /// All valid workflow IDs for this model and operation.
    #[serde(default)]
    variants: Vec<String>,
    /// Look up these default license IDs in GET /licenses. Validate the exact selection before submission.
    #[serde(default)]
    policy_ids: Vec<String>,
    quality: Option<String>,
    output_fps: Option<u32>,
    repair_type: Option<String>,
    multishot: Option<bool>,
    edit_video: Option<Value>,
    input_slots: Vec<Slot>,
    min_inputs: u32,
    max_inputs: u32,
    prompt_required: bool,
    optional_prompt: Option<bool>,
    parameter_schema: Value,
    defaults: Value,
    limits: Value,
    choices: Value,
    required_parameters: Value,
    edit_mp: Option<u32>,
    resolution_presets: Option<Value>,
    reference_limits: Option<Value>,
    reference_duration: Option<Value>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct Filter {
    /// Match a capability such as image.generate.
    capability: Option<String>,
    /// Match an operation such as text_to_image.
    operation: Option<String>,
    /// Match a model name or series ID, ignoring case.
    model: Option<String>,
    /// Select one exact workflow ID, including its weight precision.
    workflow_id: Option<String>,
}

/// Discover supported operations, workflows and settings
#[utoipa::path(get,path="/capabilities",tag="AI",params(Filter),responses((status=200,body=[Capability])))]
async fn capabilities(
    State(s): State<AppState>,
    Query(q): Query<Filter>,
) -> Result<Json<Vec<Capability>>> {
    let mut groups = std::collections::HashMap::<&str, Vec<String>>::new();
    let mut result = vec![];
    for t in &s.catalog.templates {
        let w = &t.catalog;
        let id = json_str(&w["id"]);
        let base = w["base_workflow_id"].as_str().unwrap_or(id);
        if q.capability.as_ref().is_some_and(|x| w["capability"] != *x)
            || q.operation.as_ref().is_some_and(|x| w["operation"] != *x)
            || q.model.as_ref().is_some_and(|x| {
                !["model_name", "series_id"]
                    .iter()
                    .any(|key| json_str(&w[*key]).eq_ignore_ascii_case(x))
            })
        {
            continue;
        }
        groups.entry(base).or_default().push(id.into());
        if q.workflow_id
            .as_ref()
            .map_or(w["spec_id"] == w["default_spec"], |x| x == id)
        {
            let mut summary: Capability = serde_json::from_value(w.clone())?;
            summary.policy_ids = array(&s.catalog.default_license(t)["policies"])
                .iter()
                .map(|p| json_str(&p["id"]).to_owned())
                .collect();
            result.push((base, summary));
        }
    }
    Ok(Json(
        result
            .into_iter()
            .map(|(base, mut summary)| {
                summary.variants = groups.remove(base).unwrap_or_default();
                summary
            })
            .collect(),
    ))
}

/// Look up model terms by policy ID
#[utoipa::path(get,path="/licenses",tag="AI",responses((status=200,body=Object)))]
async fn licenses(State(s): State<AppState>) -> Json<Value> {
    Json(s.catalog.license_policies().clone())
}

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(capabilities))
        .routes(routes!(licenses))
}
