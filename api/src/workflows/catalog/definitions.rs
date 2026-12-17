use super::{Catalog, template, weights};
use crate::workflows::{graph::layouts, video};

use crate::resources::Resources;
use crate::{
    data::*,
    error::{Error, Result},
};
use serde_json::json;
use std::{collections::HashMap, path::Path};

pub(super) fn lookup<'a>(table: &'a Value, key: &str) -> Result<&'a Value> {
    table
        .get(key)
        .ok_or_else(|| Error::invalid(format!("Unknown catalog entry {key}.")))
}

fn resolve_record(records: &Value, slug: &str) -> Result<Value> {
    let entry = lookup(records, slug)?;
    let Some(graph) = entry["template"].as_str() else {
        return Ok(entry.clone());
    };
    let mut record = lookup(records, graph)?.clone();
    if record.get("template").is_some() {
        return Err(Error::invalid(format!("Expected a base graph for {slug}.")));
    }
    merge(&mut record, entry);
    Ok(record)
}

fn index_rows(rows: &Value) -> Value {
    Value::Object(
        array(rows)
            .iter()
            .map(|v| (json_str(&v["id"]).to_owned(), v.clone()))
            .collect(),
    )
}

fn load_components(
    source: &Resources,
    shared: &Path,
    meta: &Value,
    labels: &Value,
    setups: &Value,
    specs: &Value,
) -> Result<(Value, Value, Paths)> {
    let mut files = json!({});
    let mut packages = json!({});
    let mut directories = Paths::new();
    for path in source.list(&shared.join("models"))? {
        if !path.extension().is_some_and(|ext| ext == "json") {
            continue;
        }
        let records = source.json(path)?;
        for c in array(&records["models"]) {
            let cid = json_str(&c["id"]);
            let dir = json_str(&c["directory"]);
            if !strings(&meta["directories"]).any(|d| d == dir) {
                return Err(Error::invalid(format!("Unknown directory for {cid}.")));
            }
            for f in array(&c["files"]) {
                let id = json_str(&f["id"]);
                if directories.insert(id.into(), dir.into()).is_some() {
                    return Err(Error::invalid(format!("Repeated model file {id}.")));
                }
                let mut file = f.clone();
                if let Some(name) = f.get("install_name") {
                    file["name"] = name.clone();
                }
                let spec = lookup(specs, json_str(&file["spec"]))?;
                file["bit"] = spec["bit"].clone();
                file["precision"] = spec["name"].clone();
                file["directory"] = dir.into();
                file["component"] = cid.into();
                file["aliases"] = setups["file_aliases"][id].clone();
                file["label"] = labels["components"]
                    .get(cid)
                    .unwrap_or(&labels["directories"][dir])
                    .clone();
                files[id] = file;
            }
            for package in array(&c["packages"]) {
                packages[cid][json_str(&package["install_path"])] = package.clone();
            }
        }
    }
    Ok((files, packages, directories))
}

fn load_engines(source: &Resources, packages: &Value) -> Result<Value> {
    let mut engines = source.json("shared/business/engine_models.json")?;
    for menu in engines
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Invalid engine model catalog."))?
        .values_mut()
    {
        for option in menu["options"]
            .as_object_mut()
            .ok_or_else(|| Error::invalid("Missing engine model options."))?
            .values_mut()
        {
            let dir = json_str(&option["package"]["install_path"]).to_owned();
            let pkg = lookup(&packages[json_str(&option["package"]["component"])], &dir)?;
            option["required_files"] = pkg["required_files"].clone();
            // Each archive or set of direct files installs the same complete directory.
            option["artifacts"] = array(&pkg["archives"])
                .iter()
                .chain(array(&pkg["bundles"]))
                .cloned()
                .collect::<Vec<_>>()
                .into();
            option["weight_bytes"] = lookup(pkg, "weight_bytes")?.clone();
            option["directory"] = dir.into();
        }
    }

    Ok(engines)
}

impl Catalog {
    pub fn load(root: &Path) -> Result<Self> {
        Self::from_resources(&Resources::open(root)?)
    }
    pub(crate) fn from_resources(source: &Resources) -> Result<Self> {
        let shared = Path::new("shared");
        let business = shared.join("business");
        let resources = Path::new("api/resources");
        let meta = source.json(shared.join("meta.json"))?;
        let projects = index_rows(&meta["projects"]);
        let specs = index_rows(&meta["specs"]);
        let series = source.json(business.join("series.json"))?;
        let labels = source.json(business.join("model_labels.json"))?;
        let setups = source.json(business.join("scenes.json"))?;
        let (files, packages, mut directories) =
            load_components(source, shared, &meta, &labels, &setups, &specs)?;
        let weight_sets = source.json(business.join("weight_sets.json"))?;
        let rules = source.json(business.join("loader_rules.json"))?;
        let addons = source.json(business.join("addons.json"))?;
        let engines = load_engines(source, &packages)?;
        let mut templates = Vec::new();
        let mut index = HashMap::new();
        let mut voices = HashMap::new();
        for mode in array(&source.json(business.join("capabilities.json"))?) {
            let m = json_str(&mode["id"]);
            let mut records = source.json(business.join("workflows").join(format!("{m}.json")))?;
            // Reuse the source graph and weight variants under a different capability.
            for (origin, selected) in object(&mode["include_workflows"]) {
                let rows =
                    source.json(business.join("workflows").join(format!("{origin}.json")))?;
                for slug in strings(selected) {
                    let mut record = resolve_record(&rows, slug)?;
                    record["graph_mode"] = origin.clone().into();
                    records[slug] = record;
                }
            }
            let mut entries = Vec::new();
            for (slug, entry) in object(&records) {
                let id = format!("{m}/{slug}");
                let record = if entry["graph_mode"].is_null() {
                    resolve_record(&records, slug)?
                } else {
                    entry.clone()
                };
                if m == "v2v" && !mode["operations"][json_str(&record["operation"])].is_string() {
                    return Err(Error::invalid(format!(
                        "Unknown video editing method for {id}."
                    )));
                }
                let model_series = lookup(&series, json_str(&record["series"]))?;
                if !array(&meta["families"]).contains(&model_series["family"]) {
                    return Err(Error::invalid(format!("Unknown family for {id}.")));
                }
                entries.push((id, record, model_series));
            }
            if mode["kind"] == "video" {
                entries.sort_by_key(|(_, record, series)| {
                    let family = &series["family"];
                    let name = record.get("model_name").unwrap_or(&series["name"]);
                    let models = &labels["model_order"][json_str(family)];
                    let rank = |values: &Value, key: &Value| {
                        array(values)
                            .iter()
                            .position(|v| v == key)
                            .unwrap_or(usize::MAX)
                    };
                    (rank(&meta["families"], family), rank(models, name))
                });
            }
            for (id, record, model_series) in entries {
                let mut t = template::load(source, resources, &id, mode, &record, model_series)?;
                if let Some(layout) = record.get("layout") {
                    layouts::apply(&mut t, layout)?;
                }
                if record["tracked_fill"] == true {
                    video::tracked_fill(&mut t)?;
                }
                if model_series["component_precisions"].is_array() {
                    t.catalog["component_precisions"] = true.into();
                }
                for addon in array(&record["addons"]) {
                    let key = json_str(&addon["id"]);
                    let definition = lookup(&addons, key)?;
                    let candidates =
                        weights::preferred_addons(&definition["files"], &specs, &files)?;
                    let first_id = candidates.first().ok_or_else(|| {
                        Error::invalid(format!("No supported model files for {key}."))
                    })?;
                    let first = &files[*first_id];
                    let dir = json_str(&first["directory"]);
                    directories.insert(key.into(), dir.into());
                    t.options.push(json!({
                        "id": key, "files": candidates, "directory": dir,
                        "label": if definition["kind"] == "style_lora" {"Style LoRA"} else {"Prompt enhancer"},
                        "bind": addon["bind"],
                    }));
                }
                if let Some(engine) = record.get("engine_model") {
                    let key = json_str(&engine["set"]);
                    let mut voice = lookup(&engines, key)?.clone();
                    let default = lookup(&voice["options"], json_str(&voice["default"]))?;
                    t.catalog["model_parameters"] = default["model_parameters"].clone();
                    voice["id"] = key.into();
                    voice["node"] = engine["bind"][0].clone();
                    voice["field"] = engine["bind"][1].clone();
                    voices.insert(key.into(), voice.clone());
                    t.spec["voice_model"] = voice;
                }
                for mut version in
                    weights::parameter_versions(t, &weight_sets, &specs, &files, &rules)?
                {
                    if let Some(dirs) = model_series.get("component_precisions") {
                        weights::configure_components(&mut version, dirs, &specs, &files, &rules)?;
                    }
                    let w = &version.catalog;
                    if let Some(base) = w["base_workflow_id"].as_str()
                        && w["default_spec"] == w["spec_id"]
                    {
                        index.insert(base.to_owned(), templates.len());
                    }
                    index.insert(json_str(&w["id"]).to_owned(), templates.len());
                    templates.push(version);
                }
            }
            // Base IDs resolve to the configured default precision, independently of menu order.
            for (operation, slug) in object(&mode["default_workflows"]) {
                let id = format!("{m}/{}", json_str(slug));
                let Some(&i) = index.get(&id) else {
                    return Err(Error::invalid(format!("Unknown default workflow {id}.")));
                };
                let w = &mut templates[i].catalog;
                if w["operation"] != *operation || w["spec_id"] != w["default_spec"] {
                    return Err(Error::invalid(format!(
                        "Invalid default workflow {id} for {operation}."
                    )));
                }
                w["operation_default"] = true.into();
            }
        }
        let optional = resources.join("optional");
        let mut instructions = Paths::new();
        for path in source.list(&optional)? {
            if path.extension().is_some_and(|e| e == "txt") {
                instructions.insert(
                    path.file_name().unwrap().to_string_lossy().into(),
                    source.text(&path)?,
                );
            }
        }
        Ok(Self {
            licenses: super::licenses::Licenses::load(source.json(shared.join("licenses.json"))?)?,
            templates,
            index,
            files,
            directories,
            projects,
            loader_rules: rules,
            voices,
            instructions,
            scenes: setups["scenes"].clone(),
            model_inputs: source.json(resources.join("model_inputs.json"))?,
            signatures: source.json(resources.join("node_signatures.json"))?,
            enhancers: source.json(optional.join("enhancers.json"))?,
        })
    }
}
