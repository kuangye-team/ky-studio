PRAGMA journal_mode=WAL;
-- Keep the lightweight change feed transactional with job and media writes.
CREATE TABLE IF NOT EXISTS activity (
    id INTEGER PRIMARY KEY CHECK (id=1),
    revision INTEGER NOT NULL DEFAULT 0,
    assets_revision INTEGER NOT NULL DEFAULT 0
);
INSERT OR IGNORE INTO activity(id) VALUES(1);
CREATE TABLE IF NOT EXISTS jobs (
    id TEXT PRIMARY KEY, workflow_id TEXT NOT NULL, mode TEXT NOT NULL, prompt TEXT NOT NULL,
    input_ids TEXT NOT NULL, params TEXT NOT NULL, status TEXT NOT NULL,
    remote_id TEXT, error TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS job_instances (
    job_id TEXT PRIMARY KEY REFERENCES jobs(id), instance_id TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS job_model_paths (
    job_id TEXT PRIMARY KEY REFERENCES jobs(id), file_paths TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS job_intents (
    job_id TEXT PRIMARY KEY REFERENCES jobs(id), capability TEXT NOT NULL,
    operation TEXT NOT NULL, input_roles TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS job_licenses (
    job_id TEXT PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
    snapshot TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS jobs_by_instance ON job_instances(instance_id);
CREATE TABLE IF NOT EXISTS assets (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, filename TEXT NOT NULL UNIQUE, kind TEXT NOT NULL,
    origin TEXT NOT NULL, mime TEXT NOT NULL, size INTEGER NOT NULL,
    created_at TEXT NOT NULL, job_id TEXT REFERENCES jobs(id)
);
CREATE INDEX IF NOT EXISTS asset_job ON assets(job_id);
-- Ascending indexes can also be scanned backwards, including the rowid tie-breaker.
CREATE INDEX IF NOT EXISTS assets_recent ON assets(created_at);
CREATE INDEX IF NOT EXISTS assets_by_kind ON assets(kind, created_at);
CREATE INDEX IF NOT EXISTS assets_by_origin ON assets(origin, created_at);
CREATE TRIGGER IF NOT EXISTS assets_added AFTER INSERT ON assets
BEGIN UPDATE activity SET assets_revision = assets_revision + 1; END;
CREATE TRIGGER IF NOT EXISTS assets_changed AFTER UPDATE ON assets
BEGIN UPDATE activity SET assets_revision = assets_revision + 1; END;
CREATE TRIGGER IF NOT EXISTS assets_removed AFTER DELETE ON assets
BEGIN UPDATE activity SET assets_revision = assets_revision + 1; END;
-- Outputs share the job snapshot until the user deletes that job.
CREATE TABLE IF NOT EXISTS retained_asset_licenses (
    asset_id TEXT PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    snapshot TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS asset_posters (
    asset_id TEXT PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    jpeg BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS job_status ON jobs(status);
CREATE INDEX IF NOT EXISTS job_created ON jobs(created_at);
CREATE INDEX IF NOT EXISTS job_mode_status_created ON jobs(mode,status,created_at);
CREATE TRIGGER IF NOT EXISTS job_added AFTER INSERT ON jobs BEGIN
    UPDATE activity SET revision=revision+1;
END;
CREATE TRIGGER IF NOT EXISTS job_changed AFTER UPDATE ON jobs BEGIN
    UPDATE activity SET revision=revision+1;
END;
CREATE TRIGGER IF NOT EXISTS job_removed AFTER DELETE ON jobs BEGIN
    UPDATE activity SET revision=revision+1;
END;
CREATE TRIGGER IF NOT EXISTS output_removed AFTER DELETE ON assets WHEN OLD.job_id IS NOT NULL BEGIN
    UPDATE activity SET revision=revision+1;
END;

CREATE TABLE IF NOT EXISTS studio_account (
    id INTEGER PRIMARY KEY CHECK (id = 1), username TEXT NOT NULL,
    salt BLOB NOT NULL, password_hash BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS studio_sessions (
    token_hash BLOB PRIMARY KEY, expires_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS instances (
    id TEXT PRIMARY KEY, profile TEXT NOT NULL, password BLOB, active INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS active_instance ON instances(active) WHERE active=1;
CREATE TABLE IF NOT EXISTS unverified_models (
    instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    PRIMARY KEY(instance_id, path)
);

CREATE TABLE IF NOT EXISTS api_tokens (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, prefix TEXT NOT NULL, digest BLOB NOT NULL UNIQUE,
    access TEXT NOT NULL CHECK(access IN ('read','all')), created_at INTEGER NOT NULL,
    expires_at INTEGER, last_used_at INTEGER
);
CREATE TABLE IF NOT EXISTS job_requests (
    token_id TEXT NOT NULL REFERENCES api_tokens(id) ON DELETE CASCADE,
    request_key TEXT NOT NULL, fingerprint TEXT NOT NULL, job_id TEXT NOT NULL,
    PRIMARY KEY(token_id, request_key)
);
