use super::lifecycle::{JobLifecycle, JobStatus, PendingJob};
use crate::assets::{Incoming, Staged};
use crate::{
    AppState, assets,
    data::*,
    error::{Error, Result},
    instances::{Engine, connection},
};
use reqwest::{Method, StatusCode};
use rusqlite::TransactionBehavior;
use serde_json::json;
use std::time::Duration;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
#[derive(Default)]
pub struct Runtime {
    pub(super) progress: Mutex<HashMap<String, Value>>,
    started: AtomicBool,
}

pub struct Worker {
    stop: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl Worker {
    pub async fn stop(mut self) {
        self.stop.cancel();
        let _ = (&mut self.task).await;
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

pub fn start(state: AppState) -> Result<Worker> {
    if state.jobs.started.swap(true, Ordering::SeqCst) {
        return Err(Error::conflict("Result syncing is already running."));
    }
    let recovered = state.db().and_then(|db| JobLifecycle(&db).recover());
    if let Err(error) = recovered {
        state.jobs.started.store(false, Ordering::SeqCst);
        return Err(error);
    }
    let stop = CancellationToken::new();
    let cancel = stop.clone();
    let task = tokio::spawn(async move {
        let housekeeping = async {
            let mut first = true;
            loop {
                let _ = crate::instances::automatic(&state, first).await;
                first = false;
                tokio::time::sleep(Duration::from_secs(20)).await;
            }
        };
        // Keep polling engine startup while the result collector sleeps between checks.
        let results = async {
            let mut missing = HashMap::new();
            loop {
                if let Err(e) = sync(&state, &mut missing).await {
                    eprintln!("Could not sync job results: {e}");
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        };
        tokio::select! {
            _ = cancel.cancelled() => {},
            _ = housekeeping => {},
            _ = results => {},
        }
        state.jobs.started.store(false, Ordering::SeqCst);
    });
    Ok(Worker { stop, task })
}

async fn sync(state: &AppState, missing: &mut HashMap<PendingJob, Instant>) -> Result<()> {
    let pending = JobLifecycle(&state.db()?).pending()?;
    let had_pending = !pending.is_empty();
    // Carry a timer forward only across consecutive successful reads of the
    // same job, remote ID and status. A connection failure resets the window.
    let previous = std::mem::take(missing);
    let mut groups = HashMap::<String, Vec<PendingJob>>::new();
    for job in pending {
        groups.entry(job.instance.clone()).or_default().push(job);
    }
    let mut progress = HashMap::new();
    for (instance, rows) in groups {
        let Ok(e) = connection(state, Some(&instance), false).await else {
            continue;
        };
        let Some(queue) = e
            .read("queue")
            .await
            .filter(|q| q["queue_running"].is_array() && q["queue_pending"].is_array())
        else {
            continue;
        };
        for job in rows {
            let PendingJob {
                ref id,
                ref remote,
                status,
                ..
            } = job;
            let running = array(&queue["queue_running"])
                .iter()
                .any(|item| item[1] == *remote);
            if running
                || array(&queue["queue_pending"])
                    .iter()
                    .any(|item| item[1] == *remote)
            {
                if running {
                    if status != JobStatus::Running {
                        JobLifecycle(&state.db()?).running(id)?;
                    }
                    if let Some(p) = e
                        .read(&format!("studio-manager/progress/{}", segment(remote)))
                        .await
                        && let Some((v, m)) = p["value"]
                            .as_f64()
                            .zip(p["max"].as_f64())
                            .filter(|(v, m)| *m > 0. && *v >= 0. && v <= m)
                    {
                        progress.insert(job.id, json!({"value":v,"max":m}));
                    }
                } else if status == JobStatus::Dispatching {
                    JobLifecycle(&state.db()?).acknowledge(id, None)?;
                }
                continue;
            }
            let Some(history) = e
                .read(&format!("history/{}", segment(remote)))
                .await
                .filter(Value::is_object)
            else {
                continue;
            };
            if let Some(entry) = history.get(remote).filter(|v| v.is_object()) {
                if let Err(err) = collect(state, &e, id, entry).await
                    && (err.0 == StatusCode::UNPROCESSABLE_ENTITY || err.0 == StatusCode::NOT_FOUND)
                {
                    JobLifecycle(&state.db()?).fail(id, json_str(&err.1))?;
                }
            } else if history.as_object().is_some_and(|h| h.is_empty()) {
                let since = previous.get(&job).copied().unwrap_or_else(Instant::now);
                if !JobLifecycle(&state.db()?).missing(&job, since.elapsed())? {
                    missing.insert(job, since);
                }
            }
        }
    }
    let mut previous = state.jobs.progress.lock().unwrap();
    if had_pending || *previous != progress {
        *previous = progress;
        state.events.activity_changed();
    }
    Ok(())
}

async fn collect(state: &AppState, e: &Engine, id: &str, entry: &Value) -> Result<()> {
    let status = &entry["status"];
    if array(&status["messages"])
        .iter()
        .any(|m| m[0] == "execution_interrupted")
    {
        return JobLifecycle(&state.db()?).cancelled(id);
    }
    if status["status_str"] == "error" {
        let message = array(&status["messages"])
            .iter()
            .filter(|m| m[0] == "execution_error")
            .map(|m| {
                json_str(&m[1]["exception_message"])
                    .chars()
                    .take(500)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" ");
        return JobLifecycle(&state.db()?).fail(
            id,
            &format!(
                "The engine could not complete the job. Check the model and input files.{message}"
            ),
        );
    }
    if status["completed"] == false {
        return Ok(());
    }
    let mut seen = HashSet::new();
    let mut staged: Vec<Staged> = vec![];
    for node in object(&entry["outputs"]).values() {
        for items in object(node).values() {
            for item in array(items) {
                let Some(name) = item["filename"].as_str() else {
                    continue;
                };
                let sub = json_str(&item["subfolder"]);
                if item["type"].as_str().unwrap_or("output") != "output"
                    || matches!(assets::media_info(name), Err(_) | Ok(("document", _)))
                    || !seen.insert((name, sub))
                {
                    continue;
                }
                let mut res = e
                    .request(Method::GET, "view")
                    .await?
                    .query(&[("filename", name), ("subfolder", sub), ("type", "output")])
                    .timeout(Duration::from_secs(60))
                    .send()
                    .await?;
                if matches!(res.status().as_u16(), 400 | 404 | 410) {
                    return Err(Error::missing(
                        "Could not find the output file returned by the engine.",
                    ));
                }
                res = res.error_for_status()?;
                let file = tempfile::NamedTempFile::new_in(state.config.data_dir.join("media"))?;
                let mut out = tokio::fs::File::from_std(file.reopen()?);
                let mut size = 0;
                while let Some(chunk) = res.chunk().await? {
                    size += chunk.len() as u64;
                    if size > state.config.max_file_bytes {
                        return Err(Error::invalid("The output file exceeds the size limit."));
                    }
                    out.write_all(&chunk).await?;
                }
                out.flush().await?;
                if size == 0 {
                    return Err(Error::invalid("The engine returned an empty file."));
                }
                staged.push(
                    assets::stage(
                        state,
                        Incoming {
                            name: name.into(),
                            file,
                            size,
                        },
                        Some(id),
                    )
                    .await?,
                );
            }
        }
    }
    if staged.is_empty() {
        return Err(Error::invalid(
            "The job finished without any output files to save.",
        ));
    }
    let mut db = state.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !JobLifecycle::complete(&tx, id)? {
        return Ok(());
    }
    for file in &staged {
        file.insert(&tx)?;
    }
    tx.commit()?;
    for file in staged {
        file.commit()?;
    }
    Ok(())
}
