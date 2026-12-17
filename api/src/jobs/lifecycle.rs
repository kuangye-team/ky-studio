use crate::{data::now, error::Result};
use rusqlite::{
    Connection, OptionalExtension, Transaction, params,
    types::{FromSql, FromSqlError, FromSqlResult, ValueRef},
};
use std::{sync::LazyLock, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum JobStatus {
    Queued,
    Dispatching,
    Running,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
}

impl JobStatus {
    const ACTIVE: [Self; 4] = [
        Self::Queued,
        Self::Dispatching,
        Self::Running,
        Self::Cancelling,
    ];

    pub fn is_active(self) -> bool {
        Self::ACTIVE.contains(&self)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Dispatching => "dispatching",
            Self::Running => "running",
            Self::Cancelling => "cancelling",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn public(self) -> &'static str {
        match self {
            Self::Dispatching => Self::Queued.as_str(),
            _ => self.as_str(),
        }
    }
}

impl FromSql for JobStatus {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let name = value.as_str()?;
        Self::ACTIVE
            .into_iter()
            .chain([Self::Completed, Self::Failed, Self::Cancelled])
            .find(|status| status.as_str() == name)
            .ok_or(FromSqlError::InvalidType)
    }
}

// Only enum literals enter this predicate. All request data uses bound parameters.
pub(super) static ACTIVE_PREDICATE: LazyLock<String> = LazyLock::new(|| {
    let names = JobStatus::ACTIVE.map(|s| s.as_str()).join("','");
    format!("status IN ('{names}')")
});

impl crate::AppState {
    /// Include uploads still waiting for a remote ID when checking whether it is safe to restart.
    pub fn has_active_jobs(&self) -> Result<bool> {
        Ok(self.db()?.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM jobs WHERE {})",
                *ACTIVE_PREDICATE
            ),
            [],
            |r| r.get(0),
        )?)
    }
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct PendingJob {
    pub id: String,
    pub remote: String,
    pub instance: String,
    pub status: JobStatus,
}

pub(crate) fn instance_busy(db: &Connection, id: &str) -> Result<bool> {
    Ok(db.query_row(&format!(
        "SELECT EXISTS(SELECT 1 FROM jobs JOIN job_instances ON id=job_id WHERE instance_id=? AND {})", *ACTIVE_PREDICATE
    ), [id], |r| r.get(0))?)
}

pub(crate) fn uses_asset(db: &Connection, id: &str) -> Result<bool> {
    Ok(db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM jobs,json_each(input_ids) WHERE {} AND value=?)",
            *ACTIVE_PREDICATE
        ),
        [id],
        |r| r.get(0),
    )?)
}

/// State changes are guarded by the current database row, even when the caller
/// is acting on an older queue snapshot. No connection is held during engine I/O.
pub(super) struct JobLifecycle<'a>(pub &'a Connection);

impl JobLifecycle<'_> {
    pub fn pending(&self) -> Result<Vec<PendingJob>> {
        let mut st = self.0.prepare(&format!(
            "SELECT id,remote_id,instance_id,status FROM jobs JOIN job_instances ON job_id=id
             WHERE {} AND remote_id IS NOT NULL ORDER BY created_at",
            *ACTIVE_PREDICATE
        ))?;
        Ok(st
            .query_map([], |r| {
                Ok(PendingJob {
                    id: r.get(0)?,
                    remote: r.get(1)?,
                    instance: r.get(2)?,
                    status: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn recover(&self) -> Result<()> {
        self.0.execute(
            "UPDATE jobs SET status='failed',error=?,updated_at=? WHERE status='queued' AND remote_id IS NULL",
            params!["The media upload was interrupted. Try generating again.", now()],
        )?;
        Ok(())
    }

    // Dispatch and local cancellation compete for the same unclaimed upload.
    pub fn begin_dispatch(&self, id: &str) -> Result<bool> {
        Ok(self.0.execute(
            "UPDATE jobs SET status='dispatching',remote_id=id,updated_at=?
             WHERE id=? AND status='queued' AND remote_id IS NULL",
            params![now(), id],
        )? == 1)
    }

    pub fn cancel_target(&self, id: &str) -> Result<Option<(String, String)>> {
        self.0.execute(
            "UPDATE jobs SET status='cancelled',updated_at=? WHERE id=? AND status='queued' AND remote_id IS NULL",
            params![now(), id],
        )?;
        self.remote_cancel_target(id)
    }

    pub fn remote_cancel_target(&self, id: &str) -> Result<Option<(String, String)>> {
        Ok(self
            .0
            .query_row(
                &format!(
                    "SELECT instance_id,remote_id FROM jobs JOIN job_instances ON job_id=id
             WHERE id=? AND {} AND status!='cancelling' AND remote_id IS NOT NULL",
                    *ACTIVE_PREDICATE
                ),
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    pub fn acknowledge(&self, id: &str, remote: Option<&str>) -> Result<()> {
        // A running prompt can be observed before the submit response arrives.
        self.0.execute(
            "UPDATE jobs SET status=CASE WHEN status='dispatching' THEN 'queued' ELSE status END,
             remote_id=COALESCE(?1,remote_id),updated_at=?2
             WHERE id=?3 AND remote_id IS NOT NULL AND
             (status='dispatching' OR (status IN ('queued','running') AND ?1 IS NOT NULL AND remote_id!=?1))",
            params![remote, now(), id],
        )?;
        Ok(())
    }

    pub fn running(&self, id: &str) -> Result<()> {
        self.0.execute(
            "UPDATE jobs SET status='running',updated_at=? WHERE id=? AND remote_id IS NOT NULL
             AND status IN ('queued','dispatching')",
            params![now(), id],
        )?;
        Ok(())
    }

    pub fn cancelling(&self, id: &str) -> Result<()> {
        self.0.execute(
            &format!(
                "UPDATE jobs SET status='cancelling',updated_at=? WHERE id=? AND {}
             AND status!='cancelling' AND remote_id IS NOT NULL",
                *ACTIVE_PREDICATE
            ),
            params![now(), id],
        )?;
        Ok(())
    }

    fn finish(&self, id: &str, status: JobStatus, error: Option<&str>) -> Result<bool> {
        Ok(self.0.execute(
            &format!(
                "UPDATE jobs SET status=?,error=?,updated_at=? WHERE id=? AND {}",
                *ACTIVE_PREDICATE
            ),
            params![status.as_str(), error, now(), id],
        )? == 1)
    }

    pub fn fail(&self, id: &str, message: &str) -> Result<()> {
        self.finish(id, JobStatus::Failed, Some(message))?;
        Ok(())
    }

    pub fn cancelled(&self, id: &str) -> Result<()> {
        self.finish(id, JobStatus::Cancelled, None)?;
        Ok(())
    }

    // Commit completion and the output rows in the same transaction.
    pub fn complete(tx: &Transaction<'_>, id: &str) -> Result<bool> {
        JobLifecycle(tx).finish(id, JobStatus::Completed, None)
    }

    // Only acknowledged pending jobs and requested cancellations disappear
    // without history. A lost submission response needs a longer grace period.
    pub fn missing(&self, job: &PendingJob, elapsed: Duration) -> Result<bool> {
        let (status, error) = match job.status {
            JobStatus::Queued | JobStatus::Cancelling if elapsed >= Duration::from_secs(2) => {
                (JobStatus::Cancelled, None)
            }
            _ if elapsed > Duration::from_secs(120) => (
                JobStatus::Failed,
                Some("The engine no longer has this job. Try generating again."),
            ),
            _ => return Ok(false),
        };
        self.0.execute(
            "UPDATE jobs SET status=?,error=?,updated_at=? WHERE id=? AND status=? AND remote_id=?",
            params![
                status.as_str(),
                error,
                now(),
                job.id,
                job.status.as_str(),
                job.remote
            ],
        )?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upload() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../schema.sql")).unwrap();
        db.execute_batch(r#"
            INSERT INTO jobs VALUES('a','w','t2i','','["media"]','{}','queued',NULL,NULL,'now','now');
            INSERT INTO job_instances VALUES('a','local');
        "#).unwrap();
        db
    }

    fn status(db: &Connection) -> JobStatus {
        db.query_row("SELECT status FROM jobs WHERE id='a'", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn restarts_wait_for_uploads_and_running_jobs() {
        let data = tempfile::tempdir().unwrap();
        let state = crate::AppState::open(crate::Config {
            data_dir: data.path().into(),
            ..crate::Config::from_env().unwrap()
        })
        .unwrap();
        let db = state.db().unwrap();
        assert!(!state.has_active_jobs().unwrap());
        db.execute_batch(
            "INSERT INTO jobs VALUES('a','w','t2i','','[]','{}','queued',NULL,NULL,'now','now');",
        )
        .unwrap();
        assert!(state.has_active_jobs().unwrap());
        let jobs = JobLifecycle(&db);
        assert!(jobs.begin_dispatch("a").unwrap());
        assert!(state.has_active_jobs().unwrap());
        jobs.running("a").unwrap();
        assert!(state.has_active_jobs().unwrap());
        jobs.cancelling("a").unwrap();
        assert!(state.has_active_jobs().unwrap());
        jobs.cancelled("a").unwrap();
        assert!(!state.has_active_jobs().unwrap());
    }

    #[test]
    fn cancelled_upload_cannot_dispatch_or_fail_later() {
        let db = upload();
        let jobs = JobLifecycle(&db);
        assert!(uses_asset(&db, "media").unwrap());
        assert!(instance_busy(&db, "local").unwrap());
        assert!(jobs.cancel_target("a").unwrap().is_none());
        assert!(!jobs.begin_dispatch("a").unwrap());
        jobs.fail("a", "late upload failure").unwrap();
        assert_eq!(status(&db), JobStatus::Cancelled);
        assert!(!uses_asset(&db, "media").unwrap());
        assert!(!instance_busy(&db, "local").unwrap());
    }

    #[test]
    fn delayed_acknowledgements_and_queue_reads_cannot_roll_back_progress() {
        let mut db = upload();
        let jobs = JobLifecycle(&db);
        assert!(jobs.begin_dispatch("a").unwrap());
        assert!(!jobs.begin_dispatch("a").unwrap());
        assert_eq!(status(&db).public(), "queued");
        jobs.running("a").unwrap();
        jobs.acknowledge("a", Some("remote")).unwrap();
        assert_eq!(status(&db), JobStatus::Running);
        assert_eq!(jobs.cancel_target("a").unwrap().unwrap().1, "remote");
        jobs.cancelling("a").unwrap();
        jobs.acknowledge("a", None).unwrap();
        jobs.running("a").unwrap();
        assert_eq!(status(&db), JobStatus::Cancelling);
        assert!(uses_asset(&db, "media").unwrap());
        assert!(instance_busy(&db, "local").unwrap());
        let tx = db.transaction().unwrap();
        assert!(JobLifecycle::complete(&tx, "a").unwrap());
        tx.rollback().unwrap();
        assert_eq!(status(&db), JobStatus::Cancelling);
        let tx = db.transaction().unwrap();
        assert!(JobLifecycle::complete(&tx, "a").unwrap());
        assert!(!JobLifecycle::complete(&tx, "a").unwrap());
        tx.commit().unwrap();
        JobLifecycle(&db).cancelled("a").unwrap();
        assert_eq!(status(&db), JobStatus::Completed);
    }

    #[test]
    fn recovery_and_missing_history_respect_the_observed_remote_job() {
        let db = upload();
        JobLifecycle(&db).recover().unwrap();
        assert_eq!(status(&db), JobStatus::Failed);

        let db = upload();
        let jobs = JobLifecycle(&db);
        jobs.begin_dispatch("a").unwrap();
        jobs.recover().unwrap();
        let first = jobs.pending().unwrap().pop().unwrap();
        assert!(!jobs.missing(&first, Duration::from_secs(2)).unwrap());
        jobs.acknowledge("a", Some("remote")).unwrap();
        jobs.missing(&first, Duration::from_secs(121)).unwrap();
        assert_eq!(status(&db), JobStatus::Queued);
        let queued = jobs.pending().unwrap().pop().unwrap();
        jobs.running("a").unwrap();
        jobs.missing(&queued, Duration::from_secs(3)).unwrap();
        assert_eq!(status(&db), JobStatus::Running);
        let running = jobs.pending().unwrap().pop().unwrap();
        assert!(jobs.missing(&running, Duration::from_secs(121)).unwrap());
        assert_eq!(status(&db), JobStatus::Failed);
    }
}
