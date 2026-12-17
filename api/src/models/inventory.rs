use crate::{
    data::*,
    instances::{Engine, local_model_root},
};
use std::{collections::HashMap, path::PathBuf};
use tokio::sync::OnceCell;
pub fn relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && !path.split(['/', '\\']).any(|p| p == ".." || p.is_empty())
        && !path.chars().any(char::is_control)
}
pub fn lora(path: &str) -> bool {
    matches!(
        path.rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "safetensors" | "ckpt" | "pt" | "pt2" | "bin" | "pth" | "sft" | "pkl" | "gguf"
    )
}
pub struct Inventory<'a> {
    pub e: &'a Engine,
    roots: OnceCell<Option<Value>>,
    local: OnceCell<Option<PathBuf>>,
    cache: HashMap<String, Option<Value>>,
}
impl<'a> Inventory<'a> {
    pub fn new(e: &'a Engine) -> Self {
        Self {
            e,
            roots: OnceCell::new(),
            local: OnceCell::new(),
            cache: HashMap::new(),
        }
    }
    pub async fn read(&mut self, path: &str) -> Option<Value> {
        if let Some(v) = self.cache.get(path) {
            return v.clone();
        }
        let v = self.e.read(path).await;
        self.cache.insert(path.into(), v.clone());
        v
    }
    pub(super) async fn prefetch(&mut self, routes: Vec<String>) {
        use futures_util::{StreamExt, stream};
        let engine = self.e;
        let mut requests = stream::iter(routes)
            .map(|route| async move {
                let result = engine.read(&route).await;
                (route, result)
            })
            .buffer_unordered(5);
        while let Some((route, result)) = requests.next().await {
            self.cache.insert(route, result);
        }
    }
    pub async fn roots(&self) -> Option<&Value> {
        self.roots
            .get_or_init(|| async {
                let v = self.e.read("studio-manager/categories").await?;
                let groups = v.get("categories")?;
                (groups.is_object()
                    && object(groups).values().all(|g| {
                        g.is_array()
                            && array(g).iter().all(|v| {
                                ["root", "path", "absolute"]
                                    .iter()
                                    .all(|k| v[k].is_string())
                                    && v["writable"].is_boolean()
                            })
                    }))
                .then(|| groups.clone())
            })
            .await
            .as_ref()
    }
    pub async fn local(&self) -> Option<&PathBuf> {
        self.local
            .get_or_init(|| local_model_root(self.e))
            .await
            .as_ref()
    }
    pub async fn entries(&mut self, dir: &str) -> Option<Vec<Value>> {
        self.entries_at(dir, &format!("studio-manager/catalog/{}", segment(dir)))
            .await
    }
    pub(super) async fn entries_at(&mut self, dir: &str, route: &str) -> Option<Vec<Value>> {
        let len = array(self.roots().await?.get(dir)?).len();
        let v = self.read(route).await?;
        Some(
            v["entries"]
                .as_array()?
                .iter()
                .filter(|x| {
                    relative(json_str(&x["path"]))
                        && x["directory"].is_boolean()
                        && x["writable"].is_boolean()
                        && x["size"].is_u64()
                        && x["index"].as_u64().is_some_and(|i| i < len as u64)
                })
                .cloned()
                .collect(),
        )
    }
    async fn loader(&mut self, dir: &str) -> Option<Vec<String>> {
        let list = self.read(&format!("models/{}", segment(dir))).await;
        let mut names = list.as_ref().and_then(Value::as_array).map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|p| p.replace('\\', "/"))
                .filter(|p| relative(p))
                .collect::<Vec<_>>()
        });
        let gguf_loader = match dir {
            "diffusion_models" => Some(("UnetLoaderGGUF", "unet_name")),
            "text_encoders" => Some(("CLIPLoaderGGUF", "clip_name")),
            _ => None,
        };
        if let Some((node, field)) = gguf_loader
            && let Some(gguf) = self.choices(node, field, false).await
        {
            let paths = names.get_or_insert_with(Vec::new);
            paths.extend(
                gguf.into_iter()
                    .map(|p| p.replace('\\', "/"))
                    .filter(|p| relative(p)),
            );
            paths.sort();
            paths.dedup();
        }
        names
    }
    pub async fn choices(
        &mut self,
        k: &str,
        field: &str,
        missing_empty: bool,
    ) -> Option<Vec<String>> {
        let v = self.read(&format!("object_info/{}", segment(k))).await?;
        if v.get(k).is_none() {
            return missing_empty.then(Vec::new);
        }
        let spec = &v[k]["input"]["required"][field];
        let opts = if spec[0] == "COMBO" {
            &spec[1]["options"]
        } else {
            &spec[0]
        };
        opts.as_array()?;
        Some(
            strings(opts)
                .filter(|n| !n.is_empty())
                .map(String::from)
                .collect(),
        )
    }
    pub async fn names(&mut self, dir: &str, usable: bool) -> Option<Vec<String>> {
        let mut entries = self.entries(dir).await;
        if let Some(items) = entries.as_mut() {
            items.sort_by_key(|x| (x["index"].as_u64(), json_str(&x["path"]).to_owned()));
        }
        let managed = entries.as_ref().map(|v| {
            v.iter()
                .filter(|x| x["directory"] == false && x["link_state"] != "broken")
                .map(|x| json_str(&x["path"]).to_owned())
                .collect::<Vec<_>>()
        });
        if !usable && dir != "loras" {
            if managed.is_some() {
                return managed;
            }
            if let Some(v) = self.loader(dir).await {
                return Some(v);
            }
            return self.local_names(dir).await;
        }
        let loader = self.loader(dir).await;
        if loader.as_ref().is_some_and(Vec::is_empty) {
            return loader;
        }
        let sizes = self
            .read(&format!("experiment/models/{}", segment(dir)))
            .await
            .and_then(|v| {
                let mut sizes = HashMap::new();
                for r in v.as_array()? {
                    let p = r["name"].as_str()?.replace('\\', "/");
                    if relative(&p) {
                        sizes.entry(p).or_insert(r["size"].as_u64()?);
                    }
                }
                Some(sizes)
            });
        let mut physical = HashMap::new();
        if let Some(rows) = entries.as_ref() {
            for r in rows {
                if r["directory"] == false {
                    physical.entry(json_str(&r["path"])).or_insert(
                        if r["link_state"] == "broken" {
                            0
                        } else {
                            r["size"].as_u64().unwrap_or(0)
                        },
                    );
                }
            }
        }
        let candidates = if let Some(names) = loader.clone() {
            names
        } else if let Some(sz) = sizes.as_ref() {
            sz.keys().cloned().collect()
        } else if let Some(names) = managed {
            names
        } else {
            self.local_names(dir).await?
        };
        let mut result = vec![];
        for name in candidates {
            if dir == "loras" && !lora(&name) {
                continue;
            }
            let ok = if let Some(size) = sizes.as_ref().and_then(|sz| sz.get(&name)) {
                *size > 0
            } else if sizes.is_some()
                && !name.split('/').any(|p| p.starts_with('.'))
                && !name.to_lowercase().ends_with(".gguf")
            {
                false
            } else if let Some(size) = physical.get(name.as_str()) {
                *size > 0
            } else if let Some(root) = self.local().await {
                let path = root.join(dir).join(&name);
                path.metadata()
                    .map(|m| m.is_file() && m.len() > 0)
                    .unwrap_or_else(|_| {
                        sizes.is_none()
                            && entries.is_none()
                            && loader.is_some()
                            && !path.is_symlink()
                    })
            } else {
                sizes.is_none() && entries.is_none() && loader.is_some()
            };
            if ok && !result.contains(&name) {
                result.push(name);
            }
        }
        Some(result)
    }
    async fn local_names(&self, dir: &str) -> Option<Vec<String>> {
        let root = self.local().await?.join(dir);
        let mut names = vec![];
        for e in walkdir::WalkDir::new(&root)
            .into_iter()
            .filter_entry(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .flatten()
        {
            if e.path().is_file() {
                names.push(
                    e.path()
                        .strip_prefix(&root)
                        .ok()?
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
        names.sort();
        Some(names)
    }
    pub async fn convert(&self, c: &crate::workflows::Catalog, mut changes: Paths) -> Paths {
        for (id, raw) in changes.iter_mut() {
            let Some(dir) = c.directories.get(id) else {
                continue;
            };
            let path = raw.trim().replace('\\', "/");
            if !(path.starts_with('/') || path.as_bytes().get(1) == Some(&b':'))
                || path.ends_with('/')
                || path.split('/').any(|p| p == "..")
            {
                continue;
            }
            if let Some(roots) = self.roots().await {
                let mut choices = array(&roots[dir])
                    .iter()
                    .map(|l| json_str(&l["absolute"]).replace('\\', "/"))
                    .collect::<Vec<_>>();
                choices.sort_by_key(|s| std::cmp::Reverse(s.len()));
                for root in choices {
                    let prefix = format!("{}/", root.trim_end_matches('/'));
                    let matches = if path.as_bytes().get(1) == Some(&b':') {
                        path.to_lowercase().starts_with(&prefix.to_lowercase())
                    } else {
                        path.starts_with(&prefix)
                    };
                    if matches {
                        if let Some(rel) = path.get(prefix.len()..) {
                            *raw = super::loader_setting(dir, rel);
                        }
                        break;
                    }
                }
            }
        }
        changes
    }
    pub(super) async fn installed_sizes(&mut self, dir: &str) -> HashMap<String, Value> {
        let mut sizes = HashMap::new();
        if let Some(mut entries) = self.entries(dir).await {
            entries.sort_by_key(|entry| entry["index"].as_u64());
            for entry in entries {
                if entry["directory"] == false && entry["link_state"] != "broken" {
                    sizes
                        .entry(json_str(&entry["path"]).to_owned())
                        .or_insert(entry["size"].clone());
                }
            }
        } else if let Some(rows) = self
            .read(&format!("experiment/models/{}", segment(dir)))
            .await
        {
            for row in array(&rows) {
                if row["size"].is_u64() {
                    sizes
                        .entry(json_str(&row["name"]).replace('\\', "/"))
                        .or_insert(row["size"].clone());
                }
            }
        }
        sizes
    }
}
