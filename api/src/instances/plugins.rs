use super::{
    Engine, config::COMFY, connection, engine::option, http_url, loopback, registry::lock_error,
    setup, ssh,
};
use crate::jobs::instance_busy as busy;
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
};
use axum::http::StatusCode;
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post, put},
};
use reqwest::Method;
use serde_json::json;
use std::process::Stdio;
use tokio::{io::AsyncWriteExt, process::Command};

const INVENTORY: &str = "studio-manager/instance?include=plugin_versions";
const MANAGER: &str = "comfyui-manager";

async fn files(
    e: &Engine,
    action: &str,
    plugin: &str,
    stats: Option<&Value>,
    network: Option<&str>,
) -> Result<Value> {
    let local = e.directory();
    if e.profile.directory.is_empty()
        || (local.is_none() && (e.profile.ssh.is_none() || !loopback(&http_url(&e.profile.url)?)))
    {
        return Err(Error::conflict(
            "Enter the installation folder in the instance settings. For a remote install, connect over SSH to the same host.",
        ));
    }
    let args: Vec<String> = if let Some(stats) = stats {
        strings(&stats["system"]["argv"])
            .map(String::from)
            .collect()
    } else if local.is_some() {
        e.launch_args()?
    } else {
        vec![]
    };
    let pip = e.profile.setup.as_ref().map_or("", |set| set.pip.as_str());
    let request = json!({
        "root": local.as_deref().unwrap_or_else(|| std::path::Path::new(&e.profile.directory)),
        "base": option(&args, "--base-directory").unwrap_or_default(),
        "user_directory": option(&args, "--user-directory").unwrap_or_default(),
        "action": action,
        "plugin": plugin,
        "network": network,
        "settings": {
            "plugins": COMFY.plugins,
            "indexes": COMFY.pip.indexes(pip),
            "pip_sample": COMFY.pip.sample_for(pip),
        }
    });
    let input = setup::host_input(request)?;
    let runner = "import json,sys;exec(json.loads(sys.stdin.readline()))";
    let out = if let Some(dir) = local {
        let mut child = Command::new(e.python(&dir))
            .args(["-I", "-u", "-c", runner])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        child.stdin.take().unwrap().write_all(&input).await?;
        child.wait_with_output().await?
    } else {
        let args = ssh::python(&e.profile, &["-I", "-u", "-c", runner]);
        ssh::helper(
            e,
            &args,
            input,
            match action {
                "inspect" | "network" => 8,
                "install" | "reinstall" => 4000,
                _ => 650,
            },
        )
        .await?
    };
    if !out.status.success() {
        return Err(Error::conflict(
            "Check the instance connection and Python environment.",
        ));
    }
    let v: Value = serde_json::from_slice(&out.stdout)?;
    if let Some(msg) = v["error"].as_str() {
        return Err(Error::conflict(msg.to_string()));
    }
    Ok(v["result"].clone())
}
fn describe(plugin: &str, status: &str, message: &str, install: bool, enable: bool) -> Value {
    json!({
        "id": plugin,
        "name": COMFY.plugins.iter().find(|p|p.id==plugin).unwrap().label,
        "status": status,
        "message": message,
        "required": true,
        "can_install": install,
        "can_enable": enable,
        "can_reinstall": false,
        "can_online_install": false,
        "can_online_reinstall": false,
    })
}
fn describe_disk(plugin: &str, status: &str, remote: bool) -> Value {
    let (status, msg, install, enable) = match status {
        "missing" => (
            "missing",
            "This plugin is not installed on the instance.",
            true,
            false,
        ),
        "disabled" => (
            "disabled",
            "The plugin is installed and can be enabled.",
            false,
            true,
        ),
        _ if plugin == MANAGER => (
            "pending",
            if remote {
                "Enable Manager in the server’s startup settings, then start or restart ComfyUI on the server."
            } else {
                "Start or restart from the workspace to enable Manager. For other launchers, turn on Manager in the startup settings."
            },
            false,
            false,
        ),
        _ => (
            "pending",
            "The plugin is enabled. Start or restart ComfyUI to load it.",
            false,
            false,
        ),
    };
    describe(plugin, status, msg, install, enable)
}
pub(super) async fn manager_prefix(e: &Engine) -> Option<&'static str> {
    manager_version(e).await.map(|v| v.prefix)
}

// Manager also uses "ver" for commit hashes and placeholders such as "unknown".
fn release_version(text: &str) -> Option<&str> {
    static RELEASE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)^(?:[0-9]{1,6}|[0-9]+(?:\.[0-9]+)+(?:[a-z][a-z0-9]*)?(?:[-+._][a-z0-9]+)*)$",
        )
        .unwrap()
    });
    let text = text.trim();
    let number = text.strip_prefix(['v', 'V']).unwrap_or(text);
    (number.len() <= 64 && RELEASE.is_match(number)).then_some(number)
}

struct ManagerVersion {
    prefix: &'static str,
    api: (u32, u32),
    release: String,
}

async fn manager_version(e: &Engine) -> Option<ManagerVersion> {
    static VERSION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^v?(\d+)\.(\d+)(?:\.\d+)*(?:[-+][\w.-]+)?$").unwrap()
    });
    for prefix in ["v2/", ""] {
        let Ok(request) = e
            .request(Method::GET, &format!("{prefix}manager/version"))
            .await
        else {
            continue;
        };
        let Ok(response) = request
            .timeout(std::time::Duration::from_secs(3))
            .send()
            .await
        else {
            continue;
        };
        if response.status().is_success()
            && let Ok(text) = response.text().await
            && let Some(version) = VERSION.captures(text.trim())
        {
            return Some(ManagerVersion {
                prefix,
                api: (version[1].parse().ok()?, version[2].parse().ok()?),
                release: text.trim().to_owned(),
            });
        }
    }
    None
}

#[derive(Default)]
struct Manager {
    version: Option<(u32, u32)>,
    release: String,
    packs: Value,
    instance: Value,
}

impl Manager {
    async fn inspect(e: &Engine) -> Option<Self> {
        let ManagerVersion {
            prefix,
            api,
            release,
        } = manager_version(e).await?;
        let path = format!("{prefix}customnode/installed");
        let (packs, instance) = tokio::join!(e.read(&path), async {
            if prefix == "v2/" {
                e.read(INVENTORY).await
            } else {
                None
            }
        });
        Some(Self {
            version: (prefix == "v2/").then_some(api),
            release,
            packs: packs.unwrap_or_default(),
            instance: instance.unwrap_or_default(),
        })
    }

    fn online_limit(
        &self,
        registry: Option<&str>,
        reinstall: bool,
        disk: &Value,
    ) -> Option<&'static str> {
        let Some(registry) = registry else {
            return Some("This plugin requires offline installation.");
        };
        if self.version < Some((4, 3)) || !self.packs.is_object() {
            return Some("Enable ComfyUI-Manager 4.3 or later to install online.");
        }
        if reinstall && self.version < Some((4, 5)) {
            return Some("Online reinstallation requires ComfyUI-Manager 4.5 or later.");
        }
        // Use the live policy when possible. Startup preferences may still await a restart.
        let policy = if self.instance["manager"].is_null() {
            &disk["manager"]
        } else {
            &self.instance["manager"]
        };
        match json_str(&policy["network_mode"]) {
            "public" | "personal_cloud" => (),
            "offline"
                if matches!(
                    json_str(&disk["manager"]["network_mode"]),
                    "public" | "personal_cloud"
                ) =>
            {
                return Some("Restart ComfyUI to apply changes.");
            }
            "offline" => return Some("Manager is offline. Choose Online and restart ComfyUI."),
            "private" => {
                return Some(
                    "Online installation from the public registry is unavailable in private mode.",
                );
            }
            _ => {
                return Some(
                    "Cannot check Manager settings. Update Studio Manager or connect to the installation folder.",
                );
            }
        }
        if !matches!(
            json_str(&policy["security_level"]),
            "normal" | "normal-" | "weak"
        ) {
            return Some("Manager does not allow plugin installation.");
        }
        if reinstall {
            let mut copies = object(&self.packs).iter().filter(|(name, pack)| {
                name.eq_ignore_ascii_case(registry)
                    || json_str(&pack["cnr_id"]).eq_ignore_ascii_case(registry)
            });
            let active = copies.next().is_some_and(|(_, pack)| {
                let id = json_str(&pack["cnr_id"]);
                pack["enabled"] == true && (id.is_empty() || id.eq_ignore_ascii_case(registry))
            });
            if !active || copies.next().is_some() {
                return Some(
                    "Manager needs one enabled copy of this plugin to reinstall it online.",
                );
            }
        }
        None
    }
}

async fn online_change(e: &Engine, registry: &str, version: &str, kind: &str) -> Result<()> {
    let queue = e.read("v2/manager/queue/status").await.unwrap_or_default();
    if queue["pending_count"] != 0
        || queue["in_progress_count"] != 0
        || queue["is_processing"] != false
    {
        return Err(Error::conflict(
            "Check that the Manager queue is empty and try again.",
        ));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let task = json!({
        "ui_id":id, "client_id":"studio", "kind":kind,
        "params":{"id":registry,"version":version,"selected_version":version,"mode":"cache","channel":"default"}
    });
    for (path, body) in [("task", task), ("start", json!({}))] {
        let response = e
            .request(Method::POST, &format!("v2/manager/queue/{path}"))
            .await?
            .json(&body)
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(Error::upstream(
                "Manager declined the request. Check its settings and queue.",
            ));
        }
    }
    // Acceptance only means the task was queued. The worker checks permissions later.
    let path = format!("v2/manager/queue/history?ui_id={id}");
    let unconfirmed = || {
        Error::unavailable(
            "Installation could not be confirmed. Check the Manager queue before retrying.",
        )
    };
    let wait = async {
        loop {
            let data = e.read(&path).await.ok_or_else(unconfirmed)?;
            let item = &data["history"];
            if item["ui_id"] == id && item["status"]["completed"] == true {
                if item["status"]["status_str"] == "success" {
                    return Ok(());
                }
                return Err(Error::upstream(
                    "Manager could not install this plugin. Check the instance log.",
                ));
            }
            if !item.is_object() || !object(item).is_empty() {
                return Err(unconfirmed());
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(3600), wait)
        .await
        .map_err(|_| unconfirmed())?
}

fn plugin_key(id: &str) -> String {
    let normalized = id.replace('_', "-");
    if COMFY.plugins.iter().any(|p| p.id == normalized) {
        normalized
    } else {
        id.to_owned()
    }
}

async fn loaded_modules(e: &Engine) -> std::collections::BTreeMap<String, String> {
    // Check representative nodes for plugins without web extensions. A full
    // object_info request would also evaluate every unrelated node's inputs.
    // A fork can share a folder name and common loader nodes with its upstream.
    // Probe its distinct node last so it identifies the module even in a git checkout.
    let general = COMFY.plugin_probe_nodes.iter().map(|class| (class, None));
    let specific = COMFY
        .plugins
        .iter()
        .filter_map(|plugin| Some((plugin.probe_node.as_ref()?, Some(plugin.id.as_str()))));
    let probes = general.chain(specific).map(|(class, id)| async move {
        let info = e.read(&format!("object_info/{}", segment(class))).await?;
        let name = json_str(&info[class]["python_module"]).strip_prefix("custom_nodes.")?;
        Some((name.to_lowercase(), id.unwrap_or(name).to_owned()))
    });
    futures_util::future::join_all(probes)
        .await
        .into_iter()
        .flatten()
        .collect()
}

async fn inspect(e: &Engine) -> Result<(Value, Option<Value>)> {
    let installation = async {
        let stats = e.stats().await;
        let disk = files(e, "inspect", "", stats.as_ref(), None).await;
        (stats, disk)
    };
    let (manager, mut loaded, extensions, (stats, disk)) = tokio::join!(
        Manager::inspect(e),
        loaded_modules(e),
        e.read("extensions"),
        installation
    );
    let mut states = json!({});
    if manager.is_some() {
        states[MANAGER] = describe(MANAGER, "enabled", "The plugin is ready.", false, false);
    }
    for path in strings(extensions.as_ref().unwrap_or(&Value::Null)) {
        if let Some((name, _)) = path
            .strip_prefix("/extensions/")
            .and_then(|s| s.split_once('/'))
            && name != "core"
        {
            let name = percent_encoding::percent_decode_str(name).decode_utf8_lossy();
            loaded
                .entry(name.to_lowercase())
                .or_insert_with(|| name.into_owned());
        }
    }
    let (disk, reason) = match disk {
        Ok(v) => (v, String::new()),
        Err(err) => (Value::Null, json_str(&err.1).to_owned()),
    };
    let mut other = std::collections::BTreeMap::new();
    let mut manager = manager.unwrap_or_default();
    if stats.is_some() && manager.version.is_none() {
        manager.instance = e.read(INVENTORY).await.unwrap_or_default();
    }
    states["network"] = json!({
        "current": manager.instance["manager"]["network_mode"],
        "saved": disk["manager"]["network_mode"],
        "editable": disk["can_edit_network"] == true,
        "running": stats.is_some() || manager.instance["manager"].is_object(),
    });
    if manager.instance["manager"].is_object() {
        loaded.insert(
            "comfyui-studio-manager".into(),
            "ComfyUI-Studio-Manager".into(),
        );
    }
    let declared = &manager.instance["plugin_versions"];
    let mut versions = std::collections::BTreeMap::new();
    for (name, pack) in object(&manager.packs) {
        let Some(active) = pack["enabled"].as_bool() else {
            continue;
        };
        let registered = COMFY
            .plugins
            .iter()
            .find(|p| {
                p.registry_id
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(json_str(&pack["cnr_id"])))
            })
            .map(|p| p.id.as_str());
        let module = name.to_lowercase();
        if active
            && let Some(id) = registered
            && let Some(label) = loaded.get_mut(&module)
        {
            *label = id.to_owned();
        }
        let name = registered
            .or_else(|| loaded.get(&module).map(String::as_str))
            .unwrap_or(name);
        let name = if active {
            name
        } else {
            name.trim_end_matches(".disabled")
                .split('@')
                .next()
                .unwrap_or(name)
        };
        let id = name.to_lowercase();
        if !active && other.contains_key(&id) {
            continue;
        }
        let key = plugin_key(&id);
        let version = release_version(json_str(&pack["ver"]))
            .or_else(|| release_version(json_str(&declared[&module])));
        versions.insert(key, version);
        other.insert(
            id,
            (
                name.to_owned(),
                if active { "installed" } else { "disabled" },
            ),
        );
    }
    for (name, status) in object(&disk["installed"]) {
        other.insert(
            name.to_lowercase(),
            (
                name.clone(),
                if status == "disabled" {
                    "disabled"
                } else {
                    "installed"
                },
            ),
        );
    }
    for (module, name) in loaded {
        if let Some(version) = release_version(json_str(&declared[&module])) {
            let key = plugin_key(&name.to_lowercase());
            versions.entry(key).or_default().get_or_insert(version);
        }
        other.insert(name.to_lowercase(), (name, "enabled"));
    }
    if let Some(release) = release_version(&manager.release) {
        versions.insert(MANAGER.to_owned(), Some(release));
    }
    let add_version = |state: &mut Value, id: &str| {
        if let Some(version) = versions
            .get(id)
            .copied()
            .flatten()
            .or_else(|| release_version(json_str(&disk["packages"][id])))
            .or_else(|| release_version(json_str(&disk["versions"][id])))
        {
            state["version"] = version.into();
        }
    };
    for plugin in &COMFY.plugins {
        let id = plugin.id.as_str();
        let mut observed = None;
        other.retain(|key, (_, status)| {
            if key.replace('_', "-") != id {
                return true;
            }
            if observed != Some("enabled") {
                observed = Some(*status);
            }
            false
        });
        if states[id].is_null() {
            states[id] = match (observed, disk[id].as_str()) {
                (Some("enabled"), _) => {
                    describe(id, "enabled", "The plugin is ready.", false, false)
                }
                (_, Some(status)) if status != "missing" || observed.is_none() => {
                    describe_disk(id, status, e.profile.kind == "remote")
                }
                (Some("disabled"), _) => describe(
                    id,
                    "disabled",
                    "Enable the plugin in the instance’s plugin manager.",
                    false,
                    false,
                ),
                (Some(_), _) => describe(
                    id,
                    "installed",
                    "The plugin was found. Its status is unconfirmed.",
                    false,
                    false,
                ),
                _ if plugin.registry_id.is_some() && manager.packs.is_object() => describe(
                    id,
                    "missing",
                    "This plugin is not installed on the instance.",
                    false,
                    false,
                ),
                _ => describe(id, "unknown", &reason, false, false),
            };
        }
        let state = &mut states[id];
        let reinstall = !matches!(json_str(&state["status"]), "missing" | "unknown");
        if reinstall {
            add_version(state, id);
        }
        let replaceable = strings(&disk["reinstallable"]).any(|key| key == id);
        state["can_reinstall"] = json!(replaceable);
        let limit = manager
            .online_limit(plugin.registry_id.as_deref(), reinstall, &disk)
            .or_else(|| {
                (reinstall && disk.is_object() && !replaceable).then_some(
                    "This plugin cannot be reinstalled here. Check the plugin list again.",
                )
            });
        if let Some(version) = &plugin.registry_version {
            state["registry_version"] = version.as_str().into();
        }
        state["online_reason"] = json!(limit);
        state["can_online_install"] = json!(!reinstall && limit.is_none());
        state["can_online_reinstall"] = json!(reinstall && limit.is_none());
        if !reason.is_empty() {
            state["offline_reason"] = reason.clone().into();
        } else if reinstall && !replaceable {
            state["offline_reason"] =
                "This plugin cannot be reinstalled here. Check the plugin list again.".into();
        }
    }
    states["installed"] = json!(
        other
            .into_iter()
            .map(|(id, (name, status))| {
                let mut state = json!({
                    "id":format!("installed/{id}"), "name":name, "status":status, "required":false,
                    "message":"", "can_install":false, "can_enable":false, "can_reinstall":false,
                    "can_online_install":false, "can_online_reinstall":false
                });
                add_version(&mut state, &id);
                state
            })
            .collect::<Vec<_>>()
    );
    Ok((states, stats))
}
async fn plugins(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    let e = connection(&s, Some(&id), true).await?;
    let (v, _) = tokio::time::timeout(std::time::Duration::from_secs(12), async {
        let _lock = e.live.files.lock().await;
        inspect(&e).await
    })
    .await
    .map_err(|_| Error::unavailable("The instance action timed out."))??;
    let mut plugins: Vec<_> = COMFY.plugins.iter().map(|p| &v[&p.id]).collect();
    plugins.extend(array(&v["installed"]));
    Ok(Json(json!({"plugins":plugins,"network":v["network"]})))
}

async fn set_network(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<Value>,
) -> Result<Json<Value>> {
    let mode = json_str(&input["mode"]);
    if !matches!(mode, "offline" | "public" | "private" | "personal_cloud") {
        return Err(Error::invalid(
            "Choose a valid plugin manager network mode.",
        ));
    }
    let e = connection(&s, Some(&id), false).await?;
    let _lifecycle = e.live.lifecycle.try_lock().map_err(|_| lock_error())?;
    let _lock = e.live.files.lock().await;
    if e.live.setup.lock().unwrap().busy() {
        return Err(lock_error());
    }
    let stats = e.stats().await;
    let policy = files(&e, "network", MANAGER, stats.as_ref(), Some(mode)).await?;
    if policy["network_mode"] != mode {
        return Err(Error::conflict(
            "Cannot safely update the plugin manager settings.",
        ));
    }
    e.live.probes.invalidate();
    s.events.status_changed(&id);
    Ok(Json(json!({"saved":mode})))
}
async fn change(
    State(s): State<AppState>,
    Path((id, plugin, action)): Path<(String, String, String)>,
) -> Result<Json<Value>> {
    let spec = COMFY
        .plugins
        .iter()
        .find(|p| p.id == plugin)
        .ok_or_else(|| Error::invalid("Choose a valid plugin action."))?;
    if !matches!(
        action.as_str(),
        "install" | "enable" | "reinstall" | "online_install" | "online_reinstall"
    ) {
        return Err(Error::invalid("Choose a valid plugin action."));
    }
    let e = connection(&s, Some(&id), false).await?;
    let _lifecycle = e.live.lifecycle.try_lock().map_err(|_| lock_error())?;
    let _lock = e.live.files.lock().await;
    if e.live.setup.lock().unwrap().busy() || action.ends_with("reinstall") && busy(&s.db()?, &id)?
    {
        return Err(lock_error());
    }
    let (states, stats) = inspect(&e).await?;
    let current = &states[&plugin];
    if current[format!("can_{action}")] != true
        && !(action == "install" && current["can_enable"] == true)
    {
        if action.starts_with("online_") {
            return Err(Error::conflict(
                current["online_reason"]
                    .as_str()
                    .unwrap_or("Check the plugin list again."),
            ));
        }
        if action == "reinstall" {
            return Err(Error::conflict(
                "This plugin cannot be reinstalled here. Check the plugin list again.",
            ));
        }
        if matches!(
            crate::data::json_str(&current["status"]),
            "enabled" | "pending"
        ) {
            return Ok(Json(current.clone()));
        }
        return Err(Error::conflict(
            current
                .get("offline_reason")
                .unwrap_or(&current["message"])
                .clone(),
        ));
    }
    let result = if let Some(kind) = action.strip_prefix("online_") {
        let registry = spec
            .registry_id
            .as_deref()
            .ok_or_else(|| Error::invalid("Choose a valid plugin action."))?;
        // Manager resolves "latest" from its cache, which can lag behind new releases.
        let version = spec.registry_version.as_deref().unwrap_or("latest");
        online_change(&e, registry, version, kind).await?;
        json!("pending")
    } else {
        files(&e, &action, &plugin, stats.as_ref(), None).await?
    };
    // Recheck both installation paths. Loaded nodes still reflect the pre-restart copy.
    e.live.probes.invalidate();
    s.events.status_changed(&id);
    let (mut refreshed, _) = inspect(&e).await?;
    let mut updated = refreshed[&plugin].take();
    let next = describe_disk(&plugin, json_str(&result), e.profile.kind == "remote");
    for key in ["status", "message", "can_enable"] {
        updated[key] = next[key].clone();
    }
    updated["can_install"] = false.into();
    updated["can_online_install"] = false.into();
    Ok(Json(updated))
}
async fn tokens(e: &Engine, changes: Option<&Value>) -> Result<Json<Value>> {
    let mut req = e
        .request(
            if changes.is_some() {
                Method::POST
            } else {
                Method::GET
            },
            "studio-manager/settings",
        )
        .await?;
    if let Some(v) = changes {
        req = req.json(v)
    }
    let res = req.send().await?;
    match res.status() {
        StatusCode::NOT_FOUND => {
            return Err(Error::conflict(
                "Enable ComfyUI-Studio-Manager under Instance plugins first.",
            ));
        }
        StatusCode::BAD_REQUEST => {
            return Err(Error::invalid(
                "The access token format is invalid. Enter it again.",
            ));
        }
        _ => {}
    }
    let data: Value = res.error_for_status()?.json().await?;
    if !["huggingface", "modelscope"]
        .iter()
        .all(|k| data[k].is_boolean())
    {
        return Err(Error::upstream(
            "The instance did not confirm the change. Check the download token settings.",
        ));
    }
    Ok(Json(
        json!({"huggingface":data["huggingface"],"modelscope":data["modelscope"]}),
    ))
}
async fn get_tokens(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>> {
    tokens(&connection(&s, Some(&id), true).await?, None).await
}
async fn set_tokens(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> Result<Json<Value>> {
    let mut changes = json!({});
    for (k, x) in object(&v) {
        if !matches!(k.as_str(), "huggingface" | "modelscope")
            || !x.is_null() && !x.as_str().is_some_and(|s| s.len() <= 4096)
        {
            return Err(Error::invalid("Check the access token."));
        }
        if !x.is_null() {
            changes[k] = x.clone();
        }
    }
    if object(&changes).is_empty() {
        return Err(Error::invalid("Choose which access token to change."));
    }
    tokens(&connection(&s, Some(&id), false).await?, Some(&changes)).await
}
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/instances/{id}/plugins", get(plugins))
        .route("/api/instances/{id}/plugins/network", put(set_network))
        .route(
            "/api/instances/{id}/plugins/{plugin}/{action}",
            post(change),
        )
        .route(
            "/api/instances/{id}/download-tokens",
            get(get_tokens).post(set_tokens),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_install_checks_version_policy_and_installed_copies() {
        let mut manager = Manager {
            version: Some((4, 2)),
            release: String::new(),
            packs: json!({"comfyui-gguf-reboot": {"enabled":true}}),
            instance: Value::Null,
        };
        let disk = json!({"manager":{"network_mode":"public","security_level":"normal"}});
        let registry = Some("comfyui-gguf-reboot");
        assert!(manager.online_limit(registry, false, &disk).is_some());
        manager.version = Some((4, 4));
        for plugin in COMFY.plugins.iter().filter(|plugin| plugin.id != MANAGER) {
            let id = plugin.registry_id.as_deref();
            assert!(
                manager.online_limit(id, false, &disk).is_none(),
                "{}",
                plugin.id
            );
        }
        assert!(manager.online_limit(registry, true, &disk).is_some());
        manager.version = Some((4, 5));
        assert!(manager.online_limit(registry, true, &disk).is_none());
        assert!(manager.online_limit(registry, true, &Value::Null).is_some());
        manager.instance =
            json!({"manager":{"network_mode":"personal_cloud","security_level":"strong"}});
        assert!(manager.online_limit(registry, false, &disk).is_some());
        manager.instance["manager"]["security_level"] = "normal".into();
        manager.packs["comfyui-gguf-reboot"]["enabled"] = false.into();
        assert!(manager.online_limit(registry, true, &disk).is_some());
        manager.packs["other"] = json!({"enabled":true,"cnr_id":"comfyui-gguf-reboot"});
        assert!(manager.online_limit(registry, true, &disk).is_some());
    }
}
