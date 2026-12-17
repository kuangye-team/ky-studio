use super::lifecycle::{ACTIVE_PREDICATE, JobStatus};
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
};
use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use utoipa::{IntoParams, ToSchema};

#[derive(Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct JobQuery {
    /// Search the full prompt, task ID or workflow ID.
    q: Option<String>,
    /// Filter by image, video or audio.
    category: Option<String>,
    /// Filter by creation mode, such as t2i.
    mode: Option<String>,
    /// Filter by queued, running, cancelling, completed, cancelled or failed.
    status: Option<String>,
    /// Only include tasks that still have output files.
    with_outputs: Option<bool>,
    /// Page size, from 1 to 100. Defaults to 30.
    limit: Option<u32>,
    /// Start at next_offset from the preceding page.
    offset: Option<u32>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct JobPage {
    pub items: Vec<JobSummary>,
    total: i64,
    next_offset: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct JobSummary {
    pub id: String,
    workflow_id: String,
    mode: String,
    capability: Option<String>,
    operation: Option<String>,
    /// First 240 characters. Open the task for its full prompt, settings and license.
    prompt: String,
    status: String,
    created_at: String,
    updated_at: String,
    ended_at: Option<String>,
    pub outputs: Vec<JobOutput>,
    pub url: String,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct JobOutput {
    pub id: String,
    name: String,
    kind: String,
    mime: String,
    size: i64,
    origin: String,
    created_at: String,
    pub url: String,
}

const INVALID: &str = "Check the task filters and page size.";

pub(crate) fn list(state: &AppState, query: JobQuery) -> Result<JobPage> {
    let limit = query.limit.unwrap_or(30);
    let offset = query.offset.unwrap_or_default();
    let search = query.q.as_deref().unwrap_or_default().trim();
    if !(1..=100).contains(&limit) || search.chars().count() > 256 {
        return Err(Error::invalid(INVALID));
    }
    // Only fixed predicates enter the SQL. Bound search terms match % and _ literally.
    let mut conditions = Vec::new();
    let mut args = Vec::<rusqlite::types::Value>::new();
    if query.with_outputs == Some(true) {
        conditions.push("EXISTS (SELECT 1 FROM assets WHERE job_id=j.id)");
    }
    if let Some(status) = query.status {
        match status.as_str() {
            "queued" => conditions.push("j.status IN ('queued','dispatching')"),
            "running" | "cancelling" | "completed" | "cancelled" | "failed" => {
                conditions.push("j.status=?");
                args.push(status.into());
            }
            _ => return Err(Error::invalid(INVALID)),
        }
    }
    if query.category.is_some() || query.mode.is_some() {
        let modes: HashSet<_> = state
            .catalog
            .templates
            .iter()
            .filter(|t| {
                query
                    .category
                    .as_ref()
                    .is_none_or(|kind| t.catalog["kind"] == *kind)
            })
            .map(|t| json_str(&t.catalog["mode"]))
            .collect();
        if modes.is_empty() {
            return Err(Error::invalid(INVALID));
        }
        if let Some(mode) = query.mode {
            if !modes.contains(mode.as_str()) {
                return Err(Error::invalid(INVALID));
            }
            conditions.push("j.mode=?");
            args.push(mode.into());
        } else {
            conditions.push("j.mode IN (SELECT value FROM json_each(?))");
            args.push(json!(modes).to_string().into());
        }
    }
    if !search.is_empty() {
        conditions.push("(instr(lower(j.prompt),lower(?)) OR instr(lower(j.workflow_id),lower(?)) OR instr(lower(j.id),lower(?)))");
        args.extend((0..3).map(|_| search.to_owned().into()));
    }
    let predicate = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };
    let mut db = state.db()?;
    let tx = db.transaction()?;
    let total: i64 = tx.query_row(
        &format!("SELECT count(*) FROM jobs j {predicate}"),
        params_from_iter(&args),
        |r| r.get(0),
    )?;
    args.extend([limit.into(), offset.into()]);
    let mut stmt = tx.prepare(&format!(
        "SELECT j.id, j.workflow_id, j.mode, t.capability, t.operation, substr(j.prompt,1,240),
                j.status, j.created_at, j.updated_at
         FROM jobs j LEFT JOIN job_intents t ON t.job_id=j.id
         {predicate} ORDER BY j.created_at DESC,j.rowid DESC LIMIT ? OFFSET ?"
    ))?;
    let mut items = stmt
        .query_map(params_from_iter(&args), |r| {
            let id: String = r.get(0)?;
            let status: JobStatus = r.get(6)?;
            let updated_at: String = r.get(8)?;
            Ok(JobSummary {
                url: format!("/api/jobs/{id}"),
                id,
                workflow_id: r.get(1)?,
                mode: r.get(2)?,
                capability: r.get(3)?,
                operation: r.get(4)?,
                prompt: r.get(5)?,
                status: status.public().into(),
                created_at: r.get(7)?,
                ended_at: (!status.is_active()).then(|| updated_at.clone()),
                updated_at,
                outputs: vec![],
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Fetch only this page's output metadata. Full license snapshots belong to details.
    if !items.is_empty() {
        let positions: HashMap<_, _> = items
            .iter()
            .enumerate()
            .map(|(index, item)| (item.id.clone(), index))
            .collect();
        let ids = json!(positions.keys().collect::<Vec<_>>());
        let mut output = tx.prepare(
            "SELECT job_id,id,name,kind,mime,size,origin,created_at FROM assets
             WHERE job_id IN (SELECT value FROM json_each(?)) ORDER BY job_id,rowid",
        )?;
        let mut rows = output.query([ids])?;
        while let Some(row) = rows.next()? {
            let job: String = row.get(0)?;
            let id: String = row.get(1)?;
            items[positions[&job]].outputs.push(JobOutput {
                url: format!("/api/assets/{id}/file"),
                id,
                name: row.get(2)?,
                kind: row.get(3)?,
                mime: row.get(4)?,
                size: row.get(5)?,
                origin: row.get(6)?,
                created_at: row.get(7)?,
            });
        }
    }
    let end = i64::from(offset) + items.len() as i64;
    Ok(JobPage {
        items,
        total,
        next_offset: (end < total).then_some(end),
    })
}

// One active task per creation view keeps this response independent of the history size.
pub(crate) fn activity(state: &AppState) -> Result<Value> {
    let mut db = state.db()?;
    let tx = db.transaction()?;
    let (revision, assets_revision): (i64, i64) = tx.query_row(
        "SELECT revision,assets_revision FROM activity WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut stmt = tx.prepare(&format!(
        "SELECT id,mode,instance_id FROM (
            SELECT j.id,j.mode,i.instance_id,row_number() OVER (
                PARTITION BY j.mode,i.instance_id ORDER BY j.status='running' DESC,j.created_at DESC,j.rowid DESC
            ) AS position
            FROM jobs j LEFT JOIN job_instances i ON i.job_id=j.id WHERE {}
         ) WHERE position=1", *ACTIVE_PREDICATE
    ))?;
    let current = stmt.query_map([], |r| Ok(json!({
        "id":r.get::<_,String>(0)?, "mode":r.get::<_,String>(1)?, "instance_id":r.get::<_,Option<String>>(2)?
    })))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let progress = state.jobs.progress.lock().unwrap();
    Ok(
        json!({"revision":revision, "assets_revision":assets_revision, "active":!current.is_empty(),"current":current,"progress":*progress}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, assets, jobs};
    use rusqlite::params;

    #[test]
    fn pages_filter_before_slicing_and_keep_output_details_separate() -> Result<()> {
        let data = tempfile::tempdir()?;
        let state = AppState::open(Config {
            data_dir: data.path().into(),
            engine_url: "http://127.0.0.1:1".into(),
            engine_dir: String::new(),
            ..Config::from_env()?
        })?;
        let db = state.db()?;
        let template = &state
            .catalog
            .templates
            .iter()
            .find(|t| t.catalog["mode"] == "t2i")
            .unwrap()
            .catalog;
        let prompt = format!("{}The Lighthouse 50%_off", "🌄".repeat(241));
        for i in 0..102 {
            let (mode, status) = match i {
                0 => ("i2v", "running"),
                1 => ("i2v", "dispatching"),
                _ => ("t2i", "completed"),
            };
            db.execute(
                "INSERT INTO jobs(id,workflow_id,mode,prompt,input_ids,params,status,created_at,updated_at)
                 VALUES(?,?,?,?,'[]','{}',?,'same','same')",
                params![format!("job-{i}"),template["id"].as_str(),mode,if i==42 { &prompt } else { "simple" },status],
            )?;
        }
        let license = json!({"policies":[{"version":"v1"}]});
        db.execute("INSERT INTO job_licenses VALUES('job-42',?)", [&license])?;
        for (name, job) in [("b", "job-42"), ("a", "job-42"), ("c", "job-43")] {
            assets::insert(
                &db,
                &json!({
                    "id":name,"name":name,"filename":name,"kind":"image","origin":"generated",
                    "mime":"image/png","size":10,"created_at":"now","job_id":job
                }),
            )?;
        }
        let page = |q| -> Result<Value> {
            Ok(serde_json::to_value(list(
                &state,
                serde_json::from_value(q)?,
            )?)?)
        };
        let first = page(json!({}))?;
        assert_eq!(first["total"], 102);
        assert_eq!(array(&first["items"]).len(), 30);
        assert_eq!(first["items"][0]["id"], "job-101");
        assert_eq!(first["next_offset"], 30);
        let end = page(json!({"offset":100,"limit":100}))?;
        assert!(end["next_offset"].is_null());
        assert_eq!(end["items"][0]["id"], "job-1");
        assert_eq!(end["items"][0]["status"], "queued");
        assert!(end["items"][0]["ended_at"].is_null());
        assert_eq!(
            page(json!({"category":"video","status":"queued"}))?["total"],
            1
        );
        assert_eq!(
            page(json!({"category":"image","status":"completed","limit":1,"offset":98}))?["items"]
                [0]["id"],
            "job-3"
        );
        assert_eq!(page(json!({"offset":999}))?["total"], 102);
        let results = page(json!({"mode":"t2i","with_outputs":true}))?;
        assert_eq!(results["total"], 2);
        assert_eq!(results["items"][0]["outputs"][0]["id"], "c");
        assert_eq!(results["items"][1]["outputs"][0]["id"], "b");
        assert_eq!(results["items"][1]["outputs"][1]["id"], "a");
        let match_page = page(json!({"q":"lighthouse 50%_OFF"}))?;
        let summary = &match_page["items"][0];
        assert_eq!(match_page["total"], 1);
        assert_eq!(summary["id"], "job-42");
        assert_eq!(json_str(&summary["prompt"]).chars().count(), 240);
        for key in ["inputs", "params", "file_paths", "license"] {
            assert!(summary.get(key).is_none());
        }
        assert!(summary["outputs"][0].get("license").is_none());
        let detail = jobs::job(&state, "job-42")?;
        assert_eq!(detail["prompt"], prompt);
        assert_eq!(detail["outputs"][0]["license"], license);
        assert_eq!(detail["model_name"], template["model_name"]);
        for q in [
            json!({"limit":0}),
            json!({"limit":101}),
            json!({"mode":"unknown"}),
            json!({"category":"invalid"}),
            json!({"status":"dispatching"}),
            json!({"q":"a".repeat(257)}),
        ] {
            assert!(page(q).is_err());
        }

        let initial = activity(&state)?;
        assert_eq!(initial["active"], true);
        assert_eq!(initial["current"][0]["id"], "job-0");
        assert_eq!(initial["current"].as_array().unwrap().len(), 1);
        state
            .jobs
            .progress
            .lock()
            .unwrap()
            .insert("job-0".into(), json!({"value":1,"max":4}));
        let progress = activity(&state)?;
        assert_eq!(progress["revision"], initial["revision"]);
        assert_eq!(progress["progress"]["job-0"]["max"], 4);
        db.execute("UPDATE jobs SET status='completed' WHERE mode='i2v'", [])?;
        let finished = activity(&state)?;
        assert_eq!(finished["active"], false);
        assert_ne!(finished["revision"], initial["revision"]);
        db.execute("DELETE FROM assets WHERE id='b'", [])?;
        let changed = activity(&state)?;
        assert_ne!(changed["revision"], finished["revision"]);
        assert_ne!(changed["assets_revision"], finished["assets_revision"]);
        jobs::remove(&state, "job-43")?;
        assert_ne!(activity(&state)?["revision"], changed["revision"]);
        assert_eq!(page(json!({"with_outputs":true}))?["total"], 1);
        Ok(())
    }
}
