mod definitions;
mod licenses;
mod template;
mod weights;
use definitions::lookup;
pub use template::Template;
pub(crate) use weights::estimated_vram;
pub(super) use weights::{apply_rule, loader_rule};

use crate::{
    data::*,
    error::{Error, Result},
};
use serde_json::json;
use std::collections::HashMap;

pub type Inventory = HashMap<String, Vec<String>>;

/// Immutable templates and model definitions shared by all instance profiles.
pub struct Catalog {
    licenses: licenses::Licenses,
    pub templates: Vec<Template>,
    pub scenes: Value,
    pub files: Value,
    pub directories: Paths,
    pub voices: HashMap<String, Value>,
    pub signatures: Value,
    pub(super) loader_rules: Value,
    pub model_inputs: Value,
    pub enhancers: Value,
    pub instructions: Paths,
    pub(super) projects: Value,
    pub(super) index: HashMap<String, usize>,
}

pub(super) fn matches_name(file: &Value, path: &str) -> bool {
    let name = base(path);
    file["name"] == name || strings(&file["aliases"]).any(|alias| alias == name)
}

impl Catalog {
    pub fn template(&self, id: &str) -> Result<&Template> {
        self.index
            .get(id)
            .map(|&i| &self.templates[i])
            .ok_or_else(|| Error::invalid("Choose an available model."))
    }
    pub fn scene(&self, id: &str) -> Result<&Value> {
        array(&self.scenes)
            .iter()
            .find(|v| v["id"] == id)
            .ok_or_else(|| Error::invalid("Choose a valid instance setup."))
    }
    pub fn validate_paths(&self, paths: &Paths) -> Result<Paths> {
        if paths.len() > 256 {
            return Err(Error::invalid("Too many model files."));
        }
        let mut out = Paths::new();
        for (id, raw) in paths {
            if !self.directories.contains_key(id) && !self.voices.contains_key(id) {
                return Err(Error::invalid(
                    "The selected model file is missing from the folder. Select it again.",
                ));
            }
            if raw.len() > 4096 || raw.chars().any(char::is_control) {
                return Err(Error::invalid("Enter a valid path to the model file."));
            }
            let path = raw.trim().replace('\\', "/");
            if path.is_empty() {
                continue;
            }
            if let Some(v) = self.voices.get(id) {
                if !voice_supported(v, &path) {
                    return Err(Error::invalid(
                        "Choose a supported voice model from the list.",
                    ));
                }
            } else {
                let dir = &self.directories[id];
                let resolved = loader_path(&path, dir)?;
                let f = &self.files[id];
                if let Some(variants) = self
                    .templates
                    .iter()
                    .find_map(|t| t.component_variants.get(id))
                    && !variants
                        .iter()
                        .any(|key| matches_name(&self.files[key], &resolved))
                {
                    return Err(Error::invalid("Choose a compatible model file."));
                }
                if dir == "diffusion_models" && !matches_name(f, &resolved) {
                    return Err(Error::invalid(
                        "Choose a file that matches the selected main model version.",
                    ));
                }
            }
            out.insert(id.clone(), path);
        }
        Ok(out)
    }
    /// Keep the catalog's source order for ties within a provider and project.
    pub(crate) fn sources(
        &self,
        records: &[Value],
        scene: &Value,
        preferred: &Value,
    ) -> Vec<Value> {
        let mut selected = vec![];
        for record in records {
            for source in array(&record["sources"]) {
                if let Some(path) = source["path"].as_str()
                    && (!path.starts_with("/.autodl/") || path.split('/').any(|p| p == ".."))
                {
                    continue;
                }
                let project = json_str(&source["project"]);
                let provider = &self.projects[project]["provider"];
                let Some(rank) = array(&scene["providers"])
                    .iter()
                    .position(|p| p == provider)
                else {
                    continue;
                };
                let priority = strings(preferred)
                    .position(|p| p == project)
                    .unwrap_or(usize::MAX);
                let mut row = source.clone();
                row["label"] = match json_str(provider) {
                    "huggingface" => "Hugging Face",
                    "modelscope" => "ModelScope",
                    _ => "AutoDL",
                }
                .into();
                row["size_bytes"] = record["size_bytes"].clone();
                if let Some(subdir) = record.get("subdirectory") {
                    row["subdirectory"] = subdir.clone();
                }
                selected.push((rank, priority, row));
            }
        }
        selected.sort_by_key(|(rank, priority, _)| (*rank, *priority));
        selected.into_iter().map(|(_, _, row)| row).collect()
    }

    pub(crate) fn file(
        &self,
        id: &str,
        scene: &Value,
        paths: &Paths,
        inventory: &Inventory,
    ) -> Result<Value> {
        let f = lookup(&self.files, id)?;
        let dir = json_str(&f["directory"]);
        let name = json_str(&f["name"]);
        let default = loader_path(scene["file_paths"][id].as_str().unwrap_or(name), dir)?;
        let available = inventory.get(dir);
        let auto = available
            .and_then(|v| installed_match(v, &default, f))
            .unwrap_or(&default);
        let path = paths
            .get(id)
            .map(|raw| loader_path(raw, dir))
            .transpose()?
            .unwrap_or_else(|| auto.into());
        let options: Vec<_> = available
            .into_iter()
            .flatten()
            .filter(|p| dir == "loras" || matches_name(f, p))
            .collect();
        let sizes: Object = options
            .iter()
            .copied()
            .chain([&default, &path])
            .filter(|p| matches_name(f, p))
            .map(|p| (p.clone(), f["size_bytes"].clone()))
            .collect();
        Ok(json!({
            "id": id, "label": f["label"], "directory": dir, "filename": name,
            "license_names": self.licenses.names([f]),
            "precision": f["precision"], "spec_id": f["spec"], "bit": f["bit"], "format": f["format"],
            "size_bytes": sizes.get(&path), "sizes": sizes, "automatic_path": auto, "path": path,
            "exists": available.map(|v| v.contains(&path)),
            "options": options, "recommendations": [auto],
        }))
    }

    // Only a single-file request needs download links. Resolve them against the
    // selected variant before replacing its ID with the workflow slot ID.
    fn add_sources(&self, file: &mut Value, scene: &Value, preferred: &Value) {
        let record = &self.files[json_str(&file["id"])];
        let path = json_str(&file["path"]);
        let sources = if matches_name(record, path) {
            self.sources(std::slice::from_ref(record), scene, preferred)
        } else {
            vec![]
        };
        let public = sources.iter().find(|s| s["path"].is_string());
        let source = public.and_then(|s| s["path"].as_str());
        file["public_link_command"] = source
            .map(|s| link_command(s, json_str(&file["directory"]), path, "models"))
            .into();
        file["public_source"] = json!(public);
        file["public_path"] = source.into();
        file["download_urls"] = sources
            .into_iter()
            .filter(|s| s["url"].is_string())
            .collect();
    }

    pub fn workflow_file(
        &self,
        t: &Template,
        id: &str,
        scene: &Value,
        paths: &Paths,
        inventory: &Inventory,
    ) -> Result<Value> {
        let mut file = self.resolve_slot(t, id, scene, paths, inventory)?;
        self.add_sources(&mut file, scene, &t.spec["preferred_projects"]);
        file["id"] = id.into();
        Ok(file)
    }

    fn resolve_slot(
        &self,
        t: &Template,
        id: &str,
        scene: &Value,
        paths: &Paths,
        inventory: &Inventory,
    ) -> Result<Value> {
        let slot = self.file(id, scene, paths, inventory)?;
        let Some(variants) = t.component_variants.get(id) else {
            return Ok(slot);
        };
        let requested = json_str(&slot["path"]).to_owned();
        let mut selected = None;
        let mut recommendations = vec![];
        let mut additional_paths = vec![];
        let mut options = vec![];
        let mut sizes = Object::new();
        let mut titles = Object::new();
        let mut bits = Object::new();
        let mut plugins = Object::new();
        let mut companions = Object::new();
        for fid in variants {
            let mut candidate_paths = Paths::new();
            if matches_name(&self.files[fid], &requested) {
                candidate_paths.insert(fid.clone(), format!("./{requested}"));
            }
            let candidate = self.file(fid, scene, &candidate_paths, inventory)?;
            let path = json_str(&candidate["path"]);
            recommendations.push(path.to_owned());
            if t.additional_files.contains(fid) {
                additional_paths.push(path.to_owned());
            }
            if strings(&candidate["options"]).any(|p| p == path) {
                options.push(path.to_owned());
            }
            sizes.insert(path.into(), candidate["size_bytes"].clone());
            titles.insert(path.into(), candidate["precision"].clone());
            bits.insert(path.into(), candidate["bit"].clone());
            if let Some((node, field, _)) = t.bindings.iter().find(|(_, _, key)| key == id)
                && let Some(rule) = weights::loader_rule(
                    &self.loader_rules,
                    &t.graph[node],
                    field,
                    &self.files[fid],
                )
            {
                plugins.insert(path.into(), rule["requires_plugin"].clone());
                if let Some(fid) = rule["companion"]["file"].as_str() {
                    let name = json_str(&rule["companion"]["filename"]);
                    let target = path
                        .rsplit_once('/')
                        .map_or_else(|| name.to_owned(), |(folder, _)| format!("{folder}/{name}"));
                    let overrides = Paths::from([(fid.into(), format!("./{target}"))]);
                    let mut companion = self.file(fid, scene, &overrides, inventory)?;
                    companion["options"] = if companion["exists"] == true {
                        json!([target])
                    } else {
                        json!([])
                    };
                    companion["recommendations"] = json!([target]);
                    companion["companion_of"] = id.into();
                    companions.insert(path.into(), companion);
                }
            }
            if path == requested {
                selected = Some(candidate);
            }
        }
        let mut chosen =
            selected.ok_or_else(|| Error::invalid("Choose a compatible model file."))?;
        chosen["automatic_path"] = slot["automatic_path"].clone();
        chosen["recommendations"] = recommendations.into();
        if !additional_paths.is_empty() {
            chosen["additional_paths"] = additional_paths.into();
        }
        chosen["options"] = options.into();
        chosen["sizes"] = sizes.into();
        chosen["precisions"] = titles.into();
        chosen["bits"] = bits.into();
        chosen["plugins"] = plugins.into();
        chosen["companions"] = companions.into();
        chosen["license_names"] = self
            .licenses
            .names(variants.iter().map(|id| &self.files[id]));
        Ok(chosen)
    }

    pub fn optional_file(
        &self,
        spec: &Value,
        scene: &Value,
        paths: &Paths,
        preferred: &Value,
    ) -> Result<Value> {
        let id = json_str(&spec["id"]);
        let dir = json_str(&spec["directory"]);
        let path = loader_path(
            paths
                .get(id)
                .ok_or_else(|| Error::invalid("Select a model file first."))?,
            dir,
        )?;
        let recommended =
            strings(&spec["files"]).find(|fid| matches_name(&self.files[*fid], &path));
        let mut file = if let Some(fid) = recommended {
            let mut file = self.file(
                fid,
                scene,
                &Paths::from([(fid.into(), format!("./{path}"))]),
                &Inventory::new(),
            )?;
            self.add_sources(&mut file, scene, preferred);
            file
        } else if dir == "loras" {
            json!({"directory": dir, "path": path, "filename": base(&path), "download_urls": []})
        } else {
            return Err(Error::invalid(
                "Choose a prompt enhancer compatible with this workflow.",
            ));
        };
        file["id"] = id.into();
        file["label"] = spec["label"].clone();
        file["optional"] = true.into();
        file["selected_recommendation"] = recommended.is_some().into();
        Ok(file)
    }
    pub fn workflow(
        &self,
        t: &Template,
        scene_id: &str,
        paths: &Paths,
        inventory: &Inventory,
    ) -> Result<Value> {
        let mut w = self.workflow_with_options(t, scene_id, paths, inventory, inventory)?;
        w["estimated_vram_gib"] = weights::estimated_vram(&w).into();
        Ok(w)
    }

    // Optional loaders can list fewer usable files than the physical inventory.
    pub(crate) fn workflow_with_options(
        &self,
        t: &Template,
        scene_id: &str,
        paths: &Paths,
        inventory: &Inventory,
        usable: &Inventory,
    ) -> Result<Value> {
        let scene = self.scene(scene_id)?;
        let mut w = t.catalog.clone();
        let mut files = t
            .files
            .iter()
            .map(|id| {
                let mut file = self.resolve_slot(t, id, scene, paths, inventory)?;
                file["id"] = id.as_str().into();
                Ok(file)
            })
            .collect::<Result<Vec<_>>>()?;
        let companions: Vec<_> = files
            .iter()
            .filter_map(|file| file["companions"].get(json_str(&file["path"])).cloned())
            .collect();
        files.extend(companions);
        w["files"] = files.into();
        let mut models = vec![];
        for spec in &t.options {
            let dir = json_str(&spec["directory"]);
            let id = json_str(&spec["id"]);
            let path = paths
                .get(id)
                .map(|p| loader_path(p, dir))
                .transpose()?
                .unwrap_or_default();
            let recommended: Vec<_> = strings(&spec["files"])
                .map(|fid| (fid, &self.files[fid]))
                .collect();
            let known = |p: &str| recommended.iter().any(|(_, f)| matches_name(f, p));
            let options: Vec<_> = usable
                .get(dir)
                .into_iter()
                .flatten()
                .filter(|p| dir == "loras" || known(p))
                .cloned()
                .collect();
            let mut sizes = Object::new();
            let mut precisions = Object::new();
            let mut recommendations = vec![];
            for (fid, f) in recommended.iter().copied() {
                let default = scene["file_paths"][fid]
                    .as_str()
                    .unwrap_or(json_str(&f["name"]));
                let suggested = installed_match(&options, default, f).unwrap_or(default);
                recommendations.push(suggested);
                precisions.insert(suggested.to_owned(), f["precision"].clone());
                sizes.insert(suggested.to_owned(), f["size_bytes"].clone());
                for p in options.iter().chain([&path]).filter(|p| matches_name(f, p)) {
                    sizes.insert(p.clone(), f["size_bytes"].clone());
                    precisions.insert(p.clone(), f["precision"].clone());
                }
            }
            models.push(json!({
                "id": id,
                "license_names": self.licenses.names(recommended.iter().map(|(_, file)| *file)),
                "label": spec["label"],
                "directory": dir,
                "path": path,
                "exists": usable.get(dir).map(|_| options.contains(&path)),
                "selected_recommendation": known(&path),
                "precisions": precisions,
                "size_bytes": sizes.get(&path),
                "options": options,
                "recommendations": recommendations,
                "sizes": sizes,
            }));
        }
        w["optional_models"] = models.into();
        if let Some(voice) = t.spec.get("voice_model") {
            let id = json_str(&voice["id"]);
            let default = &voice["default"];
            let selected = paths
                .get(id)
                .map(String::as_str)
                .unwrap_or(json_str(default));
            let installation = lookup(&voice["options"], selected)?;
            w["model_parameters"] = installation["model_parameters"].clone();
            let options: Vec<_> = object(&voice["options"])
                .iter()
                .map(|(value, opt)| {
                    let dir = json_str(&opt["directory"]);
                    let size = &opt["weight_bytes"];
                    let estimate = size.as_u64().map(weights::voice_vram);
                    let artifacts: Vec<_> = array(&opt["artifacts"]).iter().map(|record| json!({
                        "id": record["id"], "name": record["name"], "size_bytes": record["size_bytes"]
                    })).collect();
                    let mut option = json!({
                        "value": value,
                        "model_parameters": opt["model_parameters"],
                        "label": opt.get("label").unwrap_or(&opt["model_parameters"]),
                        "directory": dir,
                        "size_bytes": size,
                        "estimated_vram_gb": estimate,
                        "artifacts": artifacts,
                        "policy_ids": self.licenses.ids(&opt["package"])
                    });
                    for key in ["omit_parameters", "hint"] {
                        if let Some(value) = opt.get(key) {
                            option[key] = value.clone();
                        }
                    }
                    option
                })
                .collect();
            w["voice_model"] = json!({
                "id": id,
                "value": selected,
                "default": default,
                "options": options,
            });
        }
        Ok(w)
    }
}

pub fn voice_supported(v: &Value, name: &str) -> bool {
    v["options"].get(name).is_some()
}

pub fn loader_path(raw: &str, dir: &str) -> Result<String> {
    let mut parts: Vec<_> = raw
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    let invalid = || Error::invalid(format!("Enter a model file path under models/{dir}/."));
    if raw.ends_with('/') || raw.starts_with('~') || raw.contains("://") || parts.contains(&"..") {
        return Err(invalid());
    }
    if raw.starts_with('/') || raw.as_bytes().get(1) == Some(&b':') {
        let i = parts
            .windows(2)
            .position(|p| p == ["models", dir])
            .ok_or_else(invalid)?;
        parts.drain(..i + 2);
    } else if !raw.starts_with("./") {
        if parts.first() == Some(&"models") {
            if parts.get(1) != Some(&dir) {
                return Err(invalid());
            }
            parts.drain(..2);
        } else if parts.first() == Some(&dir) {
            parts.remove(0);
        }
    }
    if parts.is_empty() {
        return Err(invalid());
    }
    Ok(parts.join("/"))
}

fn installed_match<'a>(available: &'a [String], default: &str, f: &Value) -> Option<&'a str> {
    available
        .iter()
        .find(|p| *p == default)
        .or_else(|| available.iter().find(|p| base(p) == base(default)))
        .or_else(|| available.iter().find(|p| matches_name(f, p)))
        .map(String::as_str)
}

pub fn link_command(source: &str, dir: &str, path: &str, root: &str) -> String {
    fn q(v: &str) -> String {
        if !v.is_empty()
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
        {
            v.into()
        } else {
            format!("'{}'", v.replace('\'', "'\"'\"'"))
        }
    }
    format!(
        "ln -sT -- {} {}",
        q(source),
        q(&format!("{root}/{dir}/{path}"))
    )
}
