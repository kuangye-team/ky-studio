use super::{JobRequest, lifecycle::JobStatus, prepare::Prepared};
use crate::{
    AppState, assets,
    data::*,
    error::{Error, Result},
    instances::Engine,
};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::json;
pub(crate) struct RequestKey {
    pub token: String,
    pub key: String,
    pub fingerprint: String,
}

impl RequestKey {
    pub(super) fn lookup(&self, db: &rusqlite::Connection) -> Result<Option<String>> {
        let saved: Option<(String, String)> = db
            .query_row(
                "SELECT job_id,fingerprint FROM job_requests WHERE token_id=? AND request_key=?",
                params![self.token, self.key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match saved {
            Some((_, hash)) if hash != self.fingerprint => Err(Error::conflict(
                "This idempotency key was used for a different request.",
            )),
            other => Ok(other.map(|(id, _)| id)),
        }
    }
}

pub(super) fn create(
    state: &AppState,
    e: &Engine,
    b: &JobRequest,
    p: &Prepared,
    key: Option<&RequestKey>,
) -> Result<(String, bool)> {
    let mut db = state.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let id = id();
    if let Some(k) = key {
        if let Some(previous) = k.lookup(&tx)? {
            return Ok((previous, false));
        }
        tx.execute(
            "INSERT INTO job_requests VALUES(?,?,?,?)",
            params![k.token, k.key, k.fingerprint, id],
        )?;
    }
    let now = now();
    let w = &p.workflow;
    let ids = p
        .assets
        .iter()
        .map(|a| json_str(&a["id"]))
        .collect::<Vec<_>>();
    for id in &ids {
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM assets WHERE id=?)",
            [id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::conflict(
                "The referenced media file was removed. Select it again.",
            ));
        }
    }
    tx.execute("INSERT INTO jobs(id,workflow_id,mode,prompt,input_ids,params,status,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?)",params![id,json_str(&w["id"]),json_str(&w["mode"]),b.prompt.trim(),json!(ids),b.params,JobStatus::Queued.as_str(),now,now])?;
    tx.execute("INSERT INTO job_instances VALUES(?,?)", params![id, e.id])?;
    tx.execute(
        "INSERT INTO job_licenses(job_id, snapshot) VALUES(?,?)",
        params![id, &w["license"]],
    )?;
    let roles = array(&w["input_slots"])
        .iter()
        .map(|slot| &slot["role"])
        .collect::<Vec<_>>();
    tx.execute(
        "INSERT INTO job_intents VALUES(?,?,?,?)",
        params![id, b.capability, b.operation, json!(roles)],
    )?;
    let mut paths = json!({});
    for f in array(&w["files"]) {
        let k = json_str(&f["id"]);
        if let Some(path) = b.file_paths.get(k) {
            paths[k] = path.clone().into();
        }
    }
    if let Some(v) = w.get("voice_model") {
        paths[json_str(&v["id"])] = v["value"].clone();
    }
    for m in array(&w["optional_models"]) {
        let path = json_str(&m["path"]);
        paths[json_str(&m["id"])] =
            crate::models::loader_setting(json_str(&m["directory"]), path).into();
    }
    tx.execute(
        "INSERT INTO job_model_paths VALUES(?,?)",
        params![id, paths],
    )?;
    tx.commit()?;
    Ok((id, true))
}

pub fn job(state: &AppState, id: &str) -> Result<Value> {
    let mut db = state.db()?;
    let tx = db.transaction()?;
    let mut st = tx.prepare(
        "
        SELECT json_object(
            'id', j.id, 'workflow_id', workflow_id, 'mode', mode, 'prompt', prompt,
            'input_ids', json(input_ids), 'params', json(params),
            'error', error, 'created_at', created_at, 'updated_at', updated_at,
            'instance_id', instance_id, 'file_paths', json(COALESCE(file_paths,'{}')),
            'capability', capability, 'operation', operation,
            'roles', json(COALESCE(input_roles,'[]')), 'license', json(l.snapshot)
        ), j.status FROM jobs j
        LEFT JOIN job_instances i ON i.job_id=j.id
        LEFT JOIN job_model_paths p ON p.job_id=j.id
        LEFT JOIN job_intents t ON t.job_id=j.id
        LEFT JOIN job_licenses l ON l.job_id=j.id
        WHERE j.id=?1
    ",
    )?;
    let (mut j, status) = st
        .query_row([id], |r| {
            Ok((r.get::<_, Value>(0)?, r.get::<_, JobStatus>(1)?))
        })
        .optional()?
        .ok_or_else(|| Error::missing("Could not find this job."))?;
    j["status"] = status.public().into();
    j["ended_at"] = if status.is_active() {
        Value::Null
    } else {
        j["updated_at"].clone()
    };
    let out = assets::outputs(&tx, id)?;
    let progress = state.jobs.progress.lock().unwrap().get(id).cloned();
    if let Some(v) = progress.filter(|_| status == JobStatus::Running) {
        j["step_progress"] = v;
    }
    let roles = j.as_object_mut().unwrap().shift_remove("roles").unwrap();
    j["inputs"] = json!(
        array(&roles)
            .iter()
            .zip(array(&j["input_ids"]))
            .map(|(role, id)| json!({"role":role,"asset_id":id}))
            .collect::<Vec<_>>()
    );
    j["outputs"] = out.into();
    if let Ok(t) = state.catalog.template(json_str(&j["workflow_id"])) {
        for field in [
            "operation_label",
            "model_name",
            "model_parameters",
            "precision",
            "quality",
            "output_fps",
        ] {
            if let Some(value) = t.catalog.get(field) {
                j[field] = value.clone();
            }
        }
        if let Some(voice) = t.spec.get("voice_model") {
            let version = j["file_paths"][json_str(&voice["id"])]
                .as_str()
                .unwrap_or(json_str(&voice["default"]));
            if let Some(selected) = voice["options"].get(version) {
                j["model_parameters"] = selected
                    .get("label")
                    .unwrap_or(&selected["model_parameters"])
                    .clone();
            }
        }
    }
    Ok(j)
}

pub fn remove(state: &AppState, id: &str) -> Result<()> {
    let mut db = state.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let status: JobStatus = tx
        .query_row("SELECT status FROM jobs WHERE id=?", [id], |row| row.get(0))
        .optional()?
        .ok_or_else(|| Error::missing("Could not find this job."))?;
    if status.is_active() {
        return Err(Error::conflict(
            "Wait for the job to finish or cancel it before deleting it.",
        ));
    }
    tx.execute(
        "INSERT INTO retained_asset_licenses(asset_id, snapshot)
         SELECT a.id, l.snapshot FROM assets a JOIN job_licenses l ON l.job_id=a.job_id
         WHERE a.job_id=?",
        [id],
    )?;
    tx.execute("UPDATE assets SET job_id=NULL WHERE job_id=?", [id])?;
    tx.execute("DELETE FROM job_model_paths WHERE job_id=?", [id])?;
    tx.execute("DELETE FROM job_intents WHERE job_id=?", [id])?;
    tx.execute("DELETE FROM job_instances WHERE job_id=?", [id])?;
    tx.execute("DELETE FROM jobs WHERE id=?", [id])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn outputs_keep_license_after_job_removal() -> Result<()> {
        let data = tempfile::tempdir()?;
        let state = AppState::open(crate::Config {
            data_dir: data.path().into(),
            engine_url: "http://127.0.0.1:1".into(),
            engine_dir: String::new(),
            ..crate::Config::from_env()?
        })?;
        let engine = crate::instances::connection(&state, None, false).await?;
        let request = serde_json::from_value(json!({
            "capability": "image.generate", "operation": "text_to_image"
        }))?;
        let license = json!({"status":"conditional","policies":[{"version":"v1"}]});
        let prepared = Prepared {
            workflow: json!({"id":"test","mode":"t2i","license":license}),
            assets: vec![],
            graph: json!({}),
            online: false,
            skipped: vec![],
        };
        let (id, _) = create(&state, &engine, &request, &prepared, None)?;
        let db = state.db()?;
        db.execute("UPDATE jobs SET status='completed' WHERE id=?", [&id])?;
        for name in ["a", "b"] {
            assets::insert(
                &db,
                &json!({
                    "id":name,"name":name,"filename":name,"kind":"image","origin":"generated",
                    "mime":"image/png","size":10,"created_at":"now","job_id":id
                }),
            )?;
        }
        let record = job(&state, &id)?;
        assert_eq!(record["license"], license);
        assert_eq!(record["outputs"][0]["license"], license);
        remove(&state, &id)?;
        for name in ["a", "b"] {
            let media = assets::asset(&db, name)?;
            assert!(media["job_id"].is_null());
            assert_eq!(media["license"], license);
            assets::delete(&state, name)?;
        }
        assert_eq!(
            db.query_row(
                "SELECT (SELECT count(*) FROM job_licenses) + (SELECT count(*) FROM retained_asset_licenses)",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        Ok(())
    }
}
