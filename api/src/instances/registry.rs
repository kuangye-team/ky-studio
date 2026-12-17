use super::{Profile, config, credentials, discovery, engine, http_url, loopback, ssh};
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
    jobs::instance_busy as busy,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::json;
use std::fs;

pub(crate) fn initialize(s: &AppState, db: &mut Connection) -> Result<()> {
    if s.config.engine_url.is_empty() {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !tx.query_row("SELECT EXISTS(SELECT 1 FROM instances)", [], |r| {
        r.get::<_, bool>(0)
    })? {
        let local = loopback(&http_url(&s.config.engine_url)?);
        let mut p: Profile = serde_json::from_value(json!({
            "name": if local{"Local ComfyUI"}else{"Remote ComfyUI"},
            "kind": if local{"local"}else{"remote"},
            "url": s.config.engine_url,
            "directory": s.config.engine_dir,
        }))?;
        if local && !p.directory.is_empty() {
            p.setup = discovery::desktop_settings(&p.directory);
            if let Ok(mode) = std::env::var("COMFYUI_AUTO_START") {
                p.setup.get_or_insert_default().auto_start = mode;
            }
        }
        p.validate(s)?;
        tx.execute(
            "INSERT INTO instances VALUES('default',?,NULL,1)",
            [serde_json::to_string(&p)?],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) struct Row {
    pub(super) id: String,
    pub(super) profile: Profile,
    pub(super) password: Option<Vec<u8>>,
    active: bool,
}

pub(super) fn row(db: &Connection, id: Option<&str>) -> Result<Row> {
    let (id, p, password, active) = db
        .query_row(
            "SELECT id, profile, password, active FROM instances
             WHERE id = ?1 OR (?1 IS NULL AND active = 1)",
            [id],
            |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .ok_or_else(|| Error::missing("Could not find this instance."))?;
    let mut profile: Profile = serde_json::from_str(&p)?;
    // The available download sources can change independently of saved instances.
    let pip = &config::COMFY.pip;
    if let Some(setup) = &mut profile.setup
        && !config::valid_source(&pip.sources, &setup.pip)
    {
        setup.pip.clone_from(&pip.default);
    }
    Ok(Row {
        id,
        profile,
        password,
        active,
    })
}

fn public(r: &Row) -> Result<Value> {
    let mut v = serde_json::to_value(&r.profile)?;
    v["id"] = r.id.clone().into();
    if r.profile.ssh.is_some() {
        v["ssh"]["has_password"] = json!(r.password.is_some() && v["ssh"]["auth"] == "password");
        v["ssh"]["has_key"] = json!(r.password.is_some() && v["ssh"]["auth"] == "key");
    }
    Ok(v)
}

pub fn profile(s: &AppState, id: Option<&str>) -> Result<Profile> {
    Ok(row(&s.db()?, id)?.profile)
}

pub(crate) fn list(s: &AppState) -> Result<Value> {
    listed(&s.db()?)
}

pub(super) fn listed(db: &Connection) -> Result<Value> {
    let mut list = vec![];
    let mut active = String::new();
    let mut st = db.prepare("SELECT id FROM instances ORDER BY rowid")?;
    for id in st.query_map([], |r| r.get::<_, String>(0))? {
        let r = row(db, Some(&id?))?;
        if r.active {
            active = r.id.clone();
        }
        list.push(public(&r)?);
    }
    Ok(json!({"active_id":active,"instances":list}))
}

pub(super) fn lock_error() -> Error {
    Error::conflict("The instance is busy. Try again shortly.")
}

pub(super) async fn save(s: AppState, input: Value, edit: Option<String>) -> Result<Value> {
    store(s, input, edit, Origin::Manual).await
}

#[derive(PartialEq)]
pub(super) enum Origin {
    Manual,
    Service,
    Installation,
    Automatic,
}

pub(super) async fn store(
    s: AppState,
    input: Value,
    edit: Option<String>,
    origin: Origin,
) -> Result<Value> {
    let mut p: Profile = serde_json::from_value(input.clone())?;
    if edit.is_none()
        && let Some(settings) = p.setup.as_mut().filter(|set| set.managed)
    {
        if settings.network.is_empty() {
            settings.network = "public".into();
        }
        if p.kind == "local" && input["setup"].get("lan").is_none() {
            settings.lan = true;
        }
    }
    p.validate(&s)?;
    if let Some(settings) = &p.setup
        && p.kind == "local"
    {
        let folder = std::path::PathBuf::from(&p.directory);
        if !settings.managed && !folder.join("main.py").is_file() {
            if folder.join("ComfyUI/main.py").is_file() {
                p.directory = folder.join("ComfyUI").to_string_lossy().into();
            } else {
                return Err(Error::invalid(
                    "Choose the folder that contains ComfyUI or its portable package.",
                ));
            }
        }
        let new_install = settings.managed
            && match edit.as_deref() {
                None => true,
                Some(id) => row(&s.db()?, Some(id))?.profile.directory != p.directory,
            };
        if new_install && folder.exists() && fs::read_dir(&folder)?.next().is_some() {
            return Err(Error::invalid(
                "Choose an empty folder for the new installation.",
            ));
        }
    }
    let detected = if p.kind == "remote" {
        let e = discovery::preview(&s, p.clone(), edit.as_deref()).await?;
        let info = e.studio_info().await;
        if p.directory.is_empty()
            && let Some(stats) = e.stats().await
            && let Some(directory) = discovery::directory(&e, &info, &stats).await
        {
            p.directory = directory;
        }
        engine::Engine::scene(&s, &info)
    } else {
        None
    };
    let id = edit.clone().unwrap_or_else(crate::data::id);
    let live = s.instances.get(&id);
    let _exclusive = live.access.try_write().map_err(|_| lock_error())?;
    let running = engine::managed(&live).await?;
    let mut db = s.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let first: bool = tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM instances)", [], |r| {
        r.get(0)
    })?;
    if origin == Origin::Automatic && !first {
        return Err(Error::conflict(
            "A creation environment has already been added.",
        ));
    }
    if matches!(origin, Origin::Service | Origin::Installation) && !first {
        let list = listed(&tx)?;
        let address = http_url(&p.url)?;
        for item in array(&list["instances"])
            .iter()
            .filter(|i| i["kind"] == "local")
        {
            let existing = http_url(json_str(&item["url"]))?;
            if (existing.scheme() == address.scheme()
                && existing.path() == address.path()
                && existing.port_or_known_default() == address.port_or_known_default())
                || (origin == Origin::Installation && item["directory"] == p.directory)
            {
                return Err(Error::conflict("This environment has already been added."));
            }
        }
    }
    let mut password = None;
    if edit.is_some() {
        let old = row(&tx, Some(&id))?;
        let ssh_same = serde_json::to_value(&p.ssh)? == serde_json::to_value(&old.profile.ssh)?;
        let same_target = ssh_same && p.url == old.profile.url && p.kind == old.profile.kind;
        if same_target && p.kind == "remote" {
            p.scene = old.profile.scene;
        }
        let same =
            same_target && p.directory == old.profile.directory && p.setup == old.profile.setup;
        if !same && (running || busy(&tx, &id)?) {
            return Err(Error::conflict(
                "Finish the jobs on this instance and stop the engine started by the workspace.",
            ));
        }
        if ssh_same {
            password = old.password;
        }
        if input.get("file_paths").is_none() {
            p.file_paths = old.profile.file_paths;
        }
    }
    if let Some(scene) = detected {
        p.scene = scene;
    }
    if let Some(ssh) = &p.ssh {
        if let Some(secret) = ssh::credentials(ssh)? {
            if running || busy(&tx, &id)? {
                return Err(lock_error());
            }
            password = Some(credentials::encrypt(&s, &secret)?);
        }
        if password.is_none() {
            return Err(Error::invalid(
                "Enter your password or choose a private key.",
            ));
        }
    }
    tx.execute("INSERT INTO instances VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET profile=excluded.profile,password=excluded.password",params![id,serde_json::to_string(&p)?,password,first])?;
    let result = public(&row(&tx, Some(&id))?)?;
    tx.commit()?;
    *live.setup.lock().unwrap() = Default::default();
    live.probes.invalidate();
    s.events.instances_changed();
    s.events.setup_changed(&id);
    s.events.status_changed(&id);
    Ok(result)
}

pub fn update_paths(s: &AppState, id: &str, changes: Paths) -> Result<Value> {
    let mut db = s.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut r = row(&tx, Some(id))?;
    r.profile.file_paths.extend(changes);
    r.profile.file_paths = s.catalog.validate_paths(&r.profile.file_paths)?;
    tx.execute(
        "UPDATE instances SET profile=? WHERE id=?",
        params![serde_json::to_string(&r.profile)?, id],
    )?;
    tx.commit()?;
    s.events.instances_changed();
    public(&r)
}

pub(super) fn activate(s: &AppState, id: &str) -> Result<Value> {
    let mut db = s.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    row(&tx, Some(id))?;
    tx.execute("UPDATE instances SET active=0 WHERE active=1", [])?;
    tx.execute("UPDATE instances SET active=1 WHERE id=?", [id])?;
    let result = listed(&tx)?;
    tx.commit()?;
    s.events.instances_changed();
    Ok(result)
}

pub(super) async fn delete(s: &AppState, id: &str) -> Result<()> {
    let live = s.instances.get(id);
    let _lock = live.access.try_write().map_err(|_| lock_error())?;
    let running = engine::managed(&live).await?;
    let mut db = s.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let r = row(&tx, Some(id))?;
    if r.active {
        return Err(Error::conflict("Switch to another instance first."));
    }
    if running || busy(&tx, id)? {
        return Err(lock_error());
    }
    tx.execute("DELETE FROM instances WHERE id=?", [id])?;
    tx.commit()?;
    live.probes.invalidate();
    s.instances.remove(id);
    s.events.instances_changed();
    Ok(())
}
