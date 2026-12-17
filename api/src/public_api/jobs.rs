use super::assets::Asset;
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
    jobs, tokens,
};
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(example = json!({"capability":"image.generate","operation":"text_to_image","prompt":"A seaside town at sunset"}))]
struct CreateJob {
    #[schema(example = "image.generate")]
    capability: String,
    #[schema(example = "text_to_image")]
    operation: String,
    /// Omit to use an automatically selected workflow.
    workflow_id: Option<String>,
    /// Override model files for this request only. Map workflow file IDs to paths relative to their model folders or to voice model versions. Omit an ID to keep the active instance setting. Use an empty string to restore the workflow default.
    #[serde(default)]
    #[schema(value_type = HashMap<String, String>, example = json!({"text_encoders:qwen3vl:8b:int8_convrot":"qwen3vl_8b_bf16.safetensors"}))]
    file_paths: Paths,
    /// Optionally send license.review_keys from validation to stop submission if new terms apply.
    reviewed_licenses: Option<Vec<String>>,
    #[serde(default)]
    #[schema(example = "A seaside town at sunset")]
    prompt: String,
    #[serde(default)]
    inputs: Vec<jobs::Input>,
    #[serde(default = "empty_params")]
    #[schema(value_type=Object)]
    params: Value,
}

fn empty_params() -> Value {
    json!({})
}

impl From<CreateJob> for jobs::JobRequest {
    fn from(v: CreateJob) -> Self {
        Self {
            instance_id: None,
            reviewed_licenses: v.reviewed_licenses,
            file_paths: v.file_paths,
            workflow_id: v.workflow_id,
            capability: v.capability,
            operation: v.operation,
            prompt: v.prompt,
            inputs: v.inputs,
            params: v.params,
        }
    }
}

#[derive(Deserialize, Serialize, ToSchema)]
struct Validation {
    valid: bool,
    engine_checked: bool,
    workflow_id: String,
    skipped_optional_models: Vec<String>,
    /// License terms for the models selected by this request.
    #[schema(value_type=Object)]
    license: Option<Value>,
}

/// Check a request without submitting a job
#[utoipa::path(post,path="/jobs/validate",tag="AI",request_body=CreateJob,responses((status=200,body=Validation),(status=409,description="Image and video jobs require FFmpeg and ffprobe in the workspace.")))]
async fn validate(State(s): State<AppState>, Json(b): Json<CreateJob>) -> Result<Json<Validation>> {
    Ok(Json(serde_json::from_value(
        jobs::validate(&s, &b.into()).await?,
    )?))
}

#[derive(Deserialize, Serialize, ToSchema)]
struct Job {
    id: String,
    workflow_id: String,
    /// Model license terms recorded when the job was submitted.
    #[schema(value_type=Object)]
    license: Option<Value>,
    capability: String,
    operation: String,
    status: String,
    prompt: String,
    params: Value,
    inputs: Vec<jobs::Input>,
    error: Option<String>,
    created_at: String,
    updated_at: String,
    ended_at: Option<String>,
    outputs: Vec<Asset>,
    url: String,
}

impl Job {
    fn from_record(mut v: Value) -> Result<Self> {
        v["url"] = format!("/api/v1/jobs/{}", json_str(&v["id"])).into();
        for item in v["outputs"].as_array_mut().into_iter().flatten() {
            item["url"] = format!("/api/v1/assets/{}/file", json_str(&item["id"])).into();
        }
        Ok(serde_json::from_value(v)?)
    }
}

/// Submit a generation job
///
/// Requires a full-access token.
#[utoipa::path(post,path="/jobs",tag="AI",request_body=CreateJob,params(("Idempotency-Key"=Option<String>,Header,description="Reuse the same key and payload to retry safely.")),responses((status=202,body=Job),(status=409,description="FFmpeg or ffprobe is unavailable for an image or video job, new license terms require review, or the key was reused with different settings.")))]
async fn submit(
    State(s): State<AppState>,
    Extension(token): Extension<tokens::TokenId>,
    headers: HeaderMap,
    Json(b): Json<CreateJob>,
) -> Result<(StatusCode, [(header::HeaderName, String); 1], Json<Job>)> {
    let mut request_key = None;
    if let Some(header) = headers.get("idempotency-key") {
        let key = header
            .to_str()
            .ok()
            .filter(|k| !k.trim().is_empty() && k.len() <= 200)
            .ok_or_else(|| Error::invalid("Use an idempotency key of 1 to 200 characters."))?;
        let mut payload = serde_json::to_value(&b)?;
        payload.sort_all_objects();
        request_key = Some(jobs::RequestKey {
            token: token.0,
            key: key.to_owned(),
            fingerprint: hex::encode(ring::digest::digest(
                &ring::digest::SHA256,
                &serde_json::to_vec(&payload)?,
            )),
        });
    }
    let v = tokio::spawn(async move { jobs::submit_with_key(&s, b.into(), request_key).await })
        .await??;
    let job = Job::from_record(v)?;
    Ok((
        StatusCode::ACCEPTED,
        [(header::LOCATION, job.url.clone())],
        Json(job),
    ))
}

/// Get a job and its output files
#[utoipa::path(get,path="/jobs/{id}",tag="AI",params(("id"=String,Path)),responses((status=200,body=Job)))]
async fn get_job(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Job>> {
    Ok(Json(Job::from_record(jobs::job(&s, &id)?)?))
}

/// Browse job history
#[utoipa::path(get,path="/jobs",tag="AI",params(jobs::JobQuery),responses((status=200,body=jobs::JobPage)))]
async fn list_jobs(
    State(s): State<AppState>,
    Query(query): Query<jobs::JobQuery>,
) -> Result<Json<jobs::JobPage>> {
    let mut page = jobs::list(&s, query)?;
    for item in &mut page.items {
        item.url = format!("/api/v1/jobs/{}", item.id);
        for output in &mut item.outputs {
            output.url = format!("/api/v1/assets/{}/file", output.id);
        }
    }
    Ok(Json(page))
}

/// Cancel a job
///
/// Requires a full-access token.
#[utoipa::path(post,path="/jobs/{id}/cancel",tag="AI",params(("id"=String,Path)),responses((status=200,body=Job)))]
async fn cancel(s: State<AppState>, id: Path<String>) -> Result<Json<Job>> {
    Ok(Json(Job::from_record(jobs::cancel(&s, &id).await?)?))
}

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_jobs, submit))
        .routes(routes!(validate))
        .routes(routes!(get_job))
        .routes(routes!(cancel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_history_documents_a_page_of_summaries() {
        let (_, spec) = routes().split_for_parts();
        let spec = serde_json::to_value(spec).unwrap();
        let list = &spec["paths"]["/jobs"]["get"];
        assert_eq!(
            list["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/JobPage"
        );
        let params = array(&list["parameters"]);
        for key in [
            "limit",
            "offset",
            "category",
            "mode",
            "status",
            "q",
            "with_outputs",
        ] {
            assert!(params.iter().any(|p| p["name"] == key));
        }
        let schemas = &spec["components"]["schemas"];
        assert_eq!(
            schemas["JobPage"]["properties"]["items"]["items"]["$ref"],
            "#/components/schemas/JobSummary"
        );
        assert!(schemas["JobSummary"]["properties"].get("license").is_none());
        assert!(schemas["Job"]["properties"].get("license").is_some());
    }
}
