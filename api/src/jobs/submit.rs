use super::{JobRequest, lifecycle::JobLifecycle, prepare::prepare, store};
use crate::{
    AppState, assets,
    data::*,
    error::{Error, Result},
    instances::{Engine, connection},
    workflows::loader,
};
use reqwest::{
    Method, StatusCode,
    multipart::{Form, Part},
};
use serde_json::json;
use std::time::Duration;

async fn upload(state: &AppState, e: &Engine, a: &Value) -> Result<String> {
    let filename = json_str(&a["filename"]);
    let file = tokio::fs::File::open(assets::path(state, a)).await?;
    let part = Part::stream_with_length(
        reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(file)),
        a["size"].as_u64().unwrap(),
    )
    .file_name(filename.to_owned())
    .mime_str(json_str(&a["mime"]))?;
    let form = Form::new()
        .part("image", part)
        .text("type", "input")
        .text("subfolder", "studio")
        .text("overwrite", "true");
    let v: Value = e
        .request(Method::POST, "upload/image")
        .await?
        .timeout(Duration::from_secs(180))
        .multipart(form)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let name = v["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::upstream("The engine did not confirm the upload."))?;
    Ok([json_str(&v["subfolder"]), name]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/"))
}

pub async fn submit(state: &AppState, b: JobRequest) -> Result<Value> {
    submit_with_key(state, b, None).await
}

pub(crate) async fn submit_with_key(
    state: &AppState,
    b: JobRequest,
    key: Option<store::RequestKey>,
) -> Result<Value> {
    if let Some(key) = &key
        && let Some(id) = key.lookup(&state.db()?)?
    {
        return store::job(state, &id);
    }
    let e = connection(state, b.instance_id.as_deref(), false).await?;
    let mut p = prepare(state, &e, &b, true).await?;
    if !p.online {
        return Err(Error::unavailable("Start ComfyUI to connect the engine."));
    }
    // An install or a file override can change the terms after the form was opened.
    if let Some(reviewed) = &b.reviewed_licenses
        && strings(&p.workflow["license"]["review_keys"])
            .any(|key| !reviewed.iter().any(|k| k == key))
    {
        return Err(Error::conflict(
            json!({"code":"license_review", "license":p.workflow["license"]}),
        ));
    }
    let (id, created) = store::create(state, &e, &b, &p, key.as_ref())?;
    if !created {
        return store::job(state, &id);
    }
    let mut uploaded = Paths::new();
    for a in &p.assets {
        let key = format!("studio/{}", json_str(&a["filename"]));
        if let std::collections::hash_map::Entry::Vacant(slot) = uploaded.entry(key) {
            match upload(state, &e, a).await {
                Ok(name) => {
                    slot.insert(name);
                }
                Err(err) => {
                    JobLifecycle(&state.db()?)
                        .fail(&id, "The upload failed. Check the engine connection.")?;
                    return Err(err);
                }
            }
        }
    }
    for node in p.graph.as_object_mut().unwrap().values_mut() {
        if let Some((field, _)) = loader(json_str(&node["class_type"]))
            && let Some(name) = uploaded.get(json_str(&node["inputs"][field]))
        {
            node["inputs"][field] = name.clone().into();
        }
    }
    let active = e.read("studio-manager/active-client").await;
    let client_id = active
        .as_ref()
        .and_then(|v| v["client_id"].as_str())
        .filter(|id| !id.is_empty())
        .unwrap_or(&id);
    let workflow_id = &p.workflow["id"];
    let body = json!({
        "prompt": p.graph,
        "prompt_id": id,
        "client_id": client_id,
        "workflow_metadata": {"workflow_id": workflow_id},
        "extra_data": {"extra_pnginfo": {"studio_workflow_id": workflow_id}},
    });
    let req = match e.request(Method::POST, "prompt").await {
        Ok(request) => request.json(&body),
        Err(err) => {
            JobLifecycle(&state.db()?)
                .fail(&id, "Could not send the job. Check the engine connection.")?;
            return Err(err);
        }
    };
    if !JobLifecycle(&state.db()?).begin_dispatch(&id)? {
        return store::job(state, &id);
    }
    match req.send().await {
        Ok(res) if !res.status().is_success() => {
            let status = res.status();
            let v = res.json::<Value>().await.unwrap_or_default();
            let details = object(&v["node_errors"])
                .values()
                .flat_map(|n| array(&n["errors"]))
                .filter_map(|x| x["details"].as_str().or(x["message"].as_str()))
                .collect::<Vec<_>>()
                .join("\n");
            let text = if details.is_empty() {
                json_str(&v["error"]["message"])
            } else {
                &details
            };
            let msg = format!(
                "The engine rejected the job. Check the model and creation settings.{}",
                text.chars().take(500).collect::<String>()
            );
            JobLifecycle(&state.db()?).fail(&id, &msg)?;
            return Err(Error::new(
                if status.is_client_error() {
                    StatusCode::UNPROCESSABLE_ENTITY
                } else {
                    StatusCode::BAD_GATEWAY
                },
                msg,
            ));
        }
        Ok(res) => {
            if let Ok(v) = res.json::<Value>().await
                && let Some(remote) = v["prompt_id"].as_str()
            {
                JobLifecycle(&state.db()?).acknowledge(&id, Some(remote))?;
            }
        }
        Err(err) if err.is_connect() => {
            JobLifecycle(&state.db()?)
                .fail(&id, "Could not send the job. Check the engine connection.")?;
            return Err(err.into());
        }
        Err(_) => {} // A lost acknowledgement can still correspond to an accepted prompt.
    }
    let mut job = store::job(state, &id)?;
    if !p.skipped.is_empty() {
        job["skipped_optional_models"] = json!(p.skipped);
    }
    Ok(job)
}

pub(crate) async fn cancel(state: &AppState, id: &str) -> Result<Value> {
    let Some((instance, remote)) = JobLifecycle(&state.db()?).cancel_target(id)? else {
        return store::job(state, id);
    };
    let engine = connection(state, Some(&instance), false).await?;
    let reply = engine
        .call(
            Method::POST,
            &format!("api/jobs/{}/cancel", segment(&remote)),
            None,
        )
        .await?;
    match reply["cancelled"].as_bool() {
        Some(true) => JobLifecycle(&state.db()?).cancelling(id)?,
        Some(false) => {
            // The engine may have finished already, or still be accepting the prompt.
            if JobLifecycle(&state.db()?)
                .remote_cancel_target(id)?
                .is_some()
            {
                return Err(Error::conflict(
                    "The job is changing. Check its status and try again.",
                ));
            }
        }
        None => {
            return Err(Error::upstream(
                "The instance did not confirm the action. Try again.",
            ));
        }
    }
    store::job(state, id)
}
