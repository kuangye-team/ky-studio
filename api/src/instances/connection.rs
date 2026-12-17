use super::{Engine, credentials, engine, registry::row, setup, status};
use crate::{AppState, error::Result};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::{
    process::Child,
    sync::{Mutex as AsyncMutex, OwnedRwLockReadGuard, RwLock, Semaphore},
};

#[derive(Default)]
pub struct Live {
    transport: Mutex<Option<(Vec<u8>, Arc<engine::Transport>)>>,
    pub(super) probes: status::Probes,
    pub(super) last_error: Mutex<Option<String>>,
    pub(super) process: AsyncMutex<Option<Child>>,
    pub files: AsyncMutex<()>,
    pub(super) setup: Mutex<setup::Progress>,
    pub(super) lifecycle: AsyncMutex<()>,
    pub(super) idle_since: Mutex<Option<std::time::Instant>>,
    pub(super) access: Arc<RwLock<()>>,
}

pub struct Runtime {
    live: Mutex<HashMap<String, Arc<Live>>>,
    pub(super) probe_slots: Semaphore,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            live: Mutex::default(),
            probe_slots: Semaphore::new(8),
        }
    }
}

impl Runtime {
    pub(super) fn get(&self, id: &str) -> Arc<Live> {
        self.live
            .lock()
            .unwrap()
            .entry(id.into())
            .or_default()
            .clone()
    }

    pub(super) fn remove(&self, id: &str) {
        self.live.lock().unwrap().remove(id);
    }

    pub async fn close(&self) {
        let live = std::mem::take(&mut *self.live.lock().unwrap());
        for (_, l) in live {
            if let Some(mut c) = l.process.lock().await.take() {
                if c.stdin.take().is_some() {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), c.wait()).await;
                }
                let _ = engine::terminate(&mut c).await;
            }
        }
    }
}

pub(super) fn resolve(s: &AppState, id: Option<&str>) -> Result<(String, Arc<Live>)> {
    let id = row(&s.db()?, id)?.id;
    let live = s.instances.get(&id);
    Ok((id, live))
}

pub async fn connection(s: &AppState, id: Option<&str>, probe: bool) -> Result<Engine> {
    let (id, live) = resolve(s, id)?;
    let guard = if probe {
        None
    } else {
        Some(live.access.clone().read_owned().await)
    };
    open(s, id, live, guard)
}

pub(super) fn open(
    s: &AppState,
    id: String,
    live: Arc<Live>,
    guard: Option<OwnedRwLockReadGuard<()>>,
) -> Result<Engine> {
    let r = row(&s.db()?, Some(&id))?;
    // A probe can finish on its previous connection while an edited instance gets a new tunnel.
    let fingerprint = ring::digest::digest(
        &ring::digest::SHA256,
        &serde_json::to_vec(&(&r.profile.url, &r.profile.ssh, &r.password))?,
    )
    .as_ref()
    .to_vec();
    let secret = r
        .password
        .as_deref()
        .map(|bytes| credentials::decrypt(s, bytes))
        .transpose()?;
    let transport = {
        let mut saved = live.transport.lock().unwrap();
        if let Some((_, transport)) = saved.as_ref().filter(|(key, _)| *key == fingerprint) {
            transport.clone()
        } else {
            let transport = Arc::new(engine::Transport::new()?);
            *saved = Some((fingerprint, transport.clone()));
            transport
        }
    };
    Ok(Engine::new(
        id,
        r.profile,
        secret,
        live,
        guard,
        s.config.data_dir.clone(),
        transport,
    ))
}
