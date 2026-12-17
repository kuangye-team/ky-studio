use super::{Inventory, ModelCheck, inventory, package};
use crate::{
    AppState,
    data::*,
    error::{Error, Result},
    instances::Engine,
    workflows::Template,
};
use serde_json::json;
use std::collections::{HashMap, HashSet};

pub(crate) fn loader_setting(dir: &str, path: &str) -> String {
    let first = path.split('/').next().unwrap_or_default();
    if first == "models" || first == dir {
        format!("./{path}")
    } else {
        path.into()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Availability {
    Available,
    Missing,
    Unknown,
    Disabled,
}

impl Availability {
    pub(super) fn of(file: &Value) -> Self {
        if file["path"] == "" {
            return Self::Disabled;
        }
        match file["exists"].as_bool() {
            Some(true) => Self::Available,
            Some(false) => Self::Missing,
            None => Self::Unknown,
        }
    }

    pub(super) fn message(&self) -> &'static str {
        match self {
            Self::Available => "Model file found.",
            Self::Missing => "Model file missing at this location.",
            Self::Unknown => "Could not load the model list. Check the connection and try again.",
            Self::Disabled => "Do not use",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resolution {
    Offline,
    Choices,
    Job,
}

pub(crate) struct ModelResolver<'a> {
    state: &'a AppState,
    pub(super) inventory: Inventory<'a>,
}

impl<'a> ModelResolver<'a> {
    pub(crate) fn new(state: &'a AppState, engine: &'a Engine) -> Self {
        Self {
            state,
            inventory: Inventory::new(engine),
        }
    }

    async fn paths(&self, overrides: Paths, online: bool) -> Result<Paths> {
        let mut paths = self.inventory.e.profile.file_paths.clone();
        paths.extend(if online {
            self.inventory.convert(&self.state.catalog, overrides).await
        } else {
            overrides
        });
        self.state.catalog.validate_paths(&paths)
    }

    pub(super) async fn selected(&mut self, b: &ModelCheck) -> Result<Value> {
        let state = self.state;
        let inv = &mut self.inventory;
        let c = &state.catalog;
        let t = c.template(&b.workflow_id)?;
        let profile = &inv.e.profile;

        let scene = c.scene(&profile.scene)?;
        if t.spec["voice_model"]["id"] == b.file_id {
            let v = &t.spec["voice_model"];
            let default = json_str(&v["default"]);
            let version = b
                .path
                .as_deref()
                .or(profile.file_paths.get(&b.file_id).map(String::as_str))
                .unwrap_or(default);
            return package(state, t, version, b.artifact_id.as_deref(), inv).await;
        }
        if b.artifact_id.is_some() {
            return Err(Error::invalid(
                "Choose a file for the selected voice model.",
            ));
        }
        let overrides = b
            .path
            .iter()
            .map(|path| (b.file_id.clone(), path.clone()))
            .collect();
        let paths = self.paths(overrides, true).await?;
        let inv = &mut self.inventory;
        if let Some(spec) = t.options.iter().find(|o| o["id"] == b.file_id) {
            let mut f = c.optional_file(spec, scene, &paths, &t.spec["preferred_projects"])?;
            if f["directory"] == "loras" && !inventory::lora(json_str(&f["path"])) {
                return Err(Error::invalid("Choose a LoRA model file."));
            }
            f["exists"] = inv
                .names(json_str(&f["directory"]), true)
                .await
                .map(|names| names.iter().any(|name| f["path"] == *name))
                .into();
            return Ok(f);
        }
        if !t.files.contains(&b.file_id) && !t.companion_files.contains(&b.file_id) {
            return Err(Error::invalid(
                "Choose the model file used by this workflow.",
            ));
        }
        let mut names = Default::default();
        let dir = json_str(&c.files[&b.file_id]["directory"]);
        if let Some(v) = inv.names(dir, false).await {
            names = std::collections::HashMap::from([(dir.to_string(), v)]);
        }
        c.workflow_file(t, &b.file_id, scene, &paths, &names)
    }

    pub(super) async fn choices(&mut self, t: &Template) -> Result<Value> {
        self.workflow(t, Paths::new(), Resolution::Choices).await
    }

    pub(crate) async fn for_job(
        &mut self,
        t: &Template,
        overrides: Paths,
        stats: Option<&Value>,
    ) -> Result<ModelPlan> {
        let mode = if stats.is_some() {
            Resolution::Job
        } else {
            Resolution::Offline
        };
        let workflow = self.workflow(t, overrides, mode).await?;
        if stats.is_some()
            && let Some(voice) = workflow.get("voice_model")
        {
            let file = package(
                self.state,
                t,
                json_str(&voice["value"]),
                None,
                &mut self.inventory,
            )
            .await?;
            if Availability::of(&file) == Availability::Missing {
                return Err(needs(&file, false));
            }
        }
        ModelPlan::build(workflow, stats)
    }

    async fn workflow(
        &mut self,
        t: &Template,
        overrides: Paths,
        mode: Resolution,
    ) -> Result<Value> {
        let c = &self.state.catalog;
        let paths = self.paths(overrides, mode != Resolution::Offline).await?;
        let inv = &mut self.inventory;
        let scene = &inv.e.profile.scene;
        let unverified = super::unverified_paths(self.state, Some(&inv.e.id))?;
        if mode == Resolution::Offline {
            let mut w = c.workflow(t, scene, &paths, &HashMap::new())?;
            super::mark_unverified(&unverified, &mut w);
            return Ok(w);
        }
        let mut names = HashMap::new();
        // A sibling can use a standalone model instead of a bundled checkpoint.
        let mut siblings = Vec::new();
        if mode == Resolution::Choices
            && let Some(base) = t.catalog["base_workflow_id"].as_str()
        {
            siblings.extend(
                c.templates
                    .iter()
                    .filter(|w| w.catalog["base_workflow_id"] == base),
            );
        }
        let alternatives = siblings
            .iter()
            .flat_map(|w| strings(&w.catalog["weight_ids"]));
        let dirs = t
            .files
            .iter()
            .map(String::as_str)
            .chain(alternatives)
            .map(|id| json_str(&c.files[id]["directory"]))
            .collect::<HashSet<_>>();
        for dir in dirs {
            if let Some(v) = inv.names(dir, false).await {
                names.insert(dir.into(), v);
            }
        }
        let mut usable = HashMap::new();
        for spec in &t.options {
            let dir = json_str(&spec["directory"]);
            if (mode == Resolution::Choices || paths.contains_key(json_str(&spec["id"])))
                && !usable.contains_key(dir)
                && let Some(files) = inv.names(dir, true).await
            {
                usable.insert(dir.to_owned(), files);
            }
        }
        let mut w = c.workflow_with_options(t, scene, &paths, &names, &usable)?;
        if mode == Resolution::Choices {
            self.add_file_choices(&mut w, &siblings, &paths, &names, &usable)
                .await?;
        }
        self.resolve_voices(t, &mut w, mode).await?;
        super::mark_unverified(&unverified, &mut w);
        if mode == Resolution::Choices {
            w["estimated_vram_gib"] = crate::workflows::estimated_vram(&w).into();
        }
        Ok(w)
    }

    // Resolve sibling weights against the same inventory, including files in subfolders.
    async fn add_file_choices(
        &mut self,
        w: &mut Value,
        siblings: &[&Template],
        paths: &Paths,
        names: &HashMap<String, Vec<String>>,
        usable: &HashMap<String, Vec<String>>,
    ) -> Result<()> {
        let c = &self.state.catalog;
        let inv = &mut self.inventory;
        let scene = c.scene(&inv.e.profile.scene)?;
        let mut alternatives = Object::new();
        let mut choices = Vec::new();
        for other in siblings {
            let mut choice = json!({});
            for key in ["id", "precision", "weight_ids", "additional_weight"] {
                if let Some(value) = other.catalog.get(key) {
                    choice[key] = value.clone();
                }
            }
            choices.push(choice);
            if other.catalog["id"] == w["id"] {
                continue;
            }
            for id in strings(&other.catalog["weight_ids"]) {
                alternatives.insert(id.into(), c.file(id, scene, paths, names)?);
            }
        }
        let mut sizes = HashMap::new();
        for (dir, paths) in names.iter().chain(usable) {
            if !paths.is_empty() && !sizes.contains_key(dir.as_str()) {
                sizes.insert(dir.as_str(), inv.installed_sizes(dir).await);
            }
        }
        let root = inv.local().await;
        let add_sizes = |file: &mut Value| {
            let dir = json_str(&file["directory"]);
            let Some(installed) = sizes.get(dir) else {
                return;
            };
            let mut result = object(&file["sizes"]).clone();
            for path in strings(&file["options"]) {
                if let Some(size) = installed.get(path) {
                    result.insert(path.into(), size.clone());
                } else if let Some(root) = root
                    && let Ok(meta) = root.join(dir).join(path).metadata()
                    && meta.is_file()
                {
                    result.insert(path.into(), meta.len().into());
                }
            }
            if let Some(size) = result.get(json_str(&file["path"])) {
                file["size_bytes"] = size.clone();
            }
            file["sizes"] = result.into();
        };
        for key in ["files", "optional_models"] {
            for file in w[key].as_array_mut().unwrap() {
                add_sizes(file);
                if let Some(companions) = file["companions"].as_object_mut() {
                    for companion in companions.values_mut() {
                        add_sizes(companion);
                    }
                }
            }
        }
        for file in alternatives.values_mut() {
            add_sizes(file);
        }
        w["weight_files"] = alternatives.into();
        w["weight_choices"] = choices.into();
        Ok(())
    }

    async fn resolve_voices(
        &mut self,
        t: &Template,
        w: &mut Value,
        mode: Resolution,
    ) -> Result<()> {
        let inv = &mut self.inventory;
        if let Some(v) = t.spec.get("voice_model") {
            let kind = json_str(&t.graph[json_str(&v["node"])]["class_type"]);
            if let Some(opts) = inv.choices(kind, json_str(&v["field"]), true).await
                && let Some(options) = w["voice_model"]["options"].as_array_mut()
            {
                options.retain(|item| {
                    let value = json_str(&item["value"]);
                    opts.iter()
                        .any(|input| v["options"][value]["directory"] == *input)
                });
            }
            if mode == Resolution::Choices {
                if let Some(result) = inv
                    .read("studio-manager/voice-models")
                    .await
                    .filter(|r| r["directories"].is_object())
                {
                    for opt in w["voice_model"]["options"].as_array_mut().unwrap() {
                        let location = &result["directories"][json_str(&opt["directory"])];
                        let installed = !json_str(location).is_empty();
                        opt["installed"] = installed.into();
                        if installed {
                            opt["location"] = location.clone();
                        }
                    }
                }
            } else if !array(&w["voice_model"]["options"])
                .iter()
                .any(|o| o["value"] == w["voice_model"]["value"])
            {
                return Err(Error::invalid(
                    "This instance lacks nodes for the selected voice model. Install or update Studio Manager.",
                ));
            }
        }
        Ok(())
    }
}

pub(crate) struct ModelPlan {
    pub workflow: Value,
    pub paths: Paths,
    pub skipped: Vec<String>,
}

impl ModelPlan {
    fn build(workflow: Value, stats: Option<&Value>) -> Result<Self> {
        let mut paths: Paths = array(&workflow["files"])
            .iter()
            .map(|f| (json_str(&f["id"]).into(), json_str(&f["path"]).into()))
            .collect();
        let mut skipped = vec![];
        for model in array(&workflow["optional_models"]) {
            match Availability::of(model) {
                Availability::Disabled => continue,
                Availability::Available => {
                    paths.insert(
                        json_str(&model["id"]).into(),
                        json_str(&model["path"]).into(),
                    );
                }
                Availability::Unknown if stats.is_some() => {
                    return Err(Error::unavailable(Availability::Unknown.message()));
                }
                Availability::Missing if model["selected_recommendation"] == true => {
                    return Err(needs(model, true));
                }
                _ => skipped.push(json_str(&model["label"]).into()),
            }
        }
        if stats.is_some_and(|v| matches!(json_str(&v["system"]["os"]), "win32" | "nt")) {
            for path in paths.values_mut() {
                *path = path.replace('/', "\\");
            }
        }
        if let Some(voice) = workflow.get("voice_model") {
            paths.insert(
                json_str(&voice["id"]).into(),
                json_str(&voice["value"]).into(),
            );
        }
        Ok(Self {
            workflow,
            paths,
            skipped,
        })
    }

    // A loader can disappear when its optional reference slot is empty.
    pub(crate) fn check_dependencies(
        &mut self,
        c: &crate::workflows::Catalog,
        t: &Template,
        graph: &Value,
    ) -> Result<()> {
        let mut active: HashSet<_> = t
            .bindings
            .iter()
            .filter(|(node, field, id)| {
                self.paths
                    .get(id)
                    .is_some_and(|p| graph[node]["inputs"][field] == *p)
            })
            .map(|(_, _, id)| id.as_str())
            .collect();
        for file in array(&self.workflow["files"]) {
            let parent = file.get("companion_of").unwrap_or(&file["id"]);
            if active.contains(json_str(parent)) && Availability::of(file) == Availability::Missing
            {
                return Err(needs(file, false));
            }
        }
        for option in &t.options {
            let id = json_str(&option["id"]);
            if self.paths.contains_key(id) {
                active.insert(id);
            }
        }
        self.workflow["license"] = c.selected_license(&self.workflow, &active);
        Ok(())
    }
}

fn needs(file: &Value, optional: bool) -> Error {
    let label = json_str(&file["label"]);
    let message = if optional {
        format!("Add the missing {label} or select “Do not use”.")
    } else {
        format!("Add the missing {label}.")
    };
    Error::conflict(json!({
        "code": "model_completion",
        "file_id": file["id"],
        "message": message,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;

    #[test]
    fn only_active_loaders_require_companions() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let catalog = crate::workflows::Catalog::load(root).unwrap();
        let t = catalog.template("t2i/flux-2-klein-4b").unwrap();
        let (node, field, id) = &t.bindings[0];
        let workflow = json!({"files":[
            {"id":id, "path":"sub/model.gguf", "exists":true},
            {"id":"projector","companion_of":id,"path":"sub/vision.gguf","exists":false}
        ]});
        let mut plan = ModelPlan::build(workflow, Some(&json!({"system":{"os":"win32"}}))).unwrap();
        assert_eq!(plan.paths[id], r"sub\model.gguf");
        plan.check_dependencies(&catalog, t, &json!({})).unwrap();
        let graph = json!({(node):{"inputs":{(field):plan.paths[id]}}});
        let err = plan.check_dependencies(&catalog, t, &graph).unwrap_err();
        assert_eq!(err.1["file_id"], "projector");
    }

    #[test]
    fn optional_models_and_memory_match_the_creation_form() {
        let cases: Value =
            serde_json::from_str(include_str!("../../../shared/tests/model-resolution.json"))
                .unwrap();
        for item in array(&cases["optional"]) {
            let workflow = json!({"optional_models":[{"id":"style","label":"Style",
                "path":item["path"],"exists":item["exists"],"selected_recommendation":item["selected_recommendation"]}]});
            let status = match ModelPlan::build(workflow, Some(&json!({}))) {
                Ok(plan) if plan.paths.contains_key("style") => "available",
                Ok(plan) if plan.skipped == ["Style"] => "skip",
                Ok(_) => "disabled",
                Err(Error(StatusCode::CONFLICT, detail)) if detail["file_id"] == "style" => {
                    "missing"
                }
                Err(Error(StatusCode::SERVICE_UNAVAILABLE, _)) => "unknown",
                Err(err) => panic!("{err}"),
            };
            assert_eq!(item["status"], status, "{item}");
        }
        for workflow in array(&cases["memory"]) {
            assert_eq!(
                json!(crate::workflows::estimated_vram(workflow)),
                workflow["expected"]
            );
        }
    }
}
