use super::{Template, definitions::lookup};
use crate::workflows::graph::layouts;

use crate::{
    data::*,
    error::{Error, Result},
};
use serde_json::json;

const GIB: u64 = 1 << 30;

pub fn voice_vram(bytes: u64) -> u64 {
    bytes.div_ceil(GIB) + 2
}

pub(in crate::workflows) fn loader_rule<'a>(
    rules: &'a Value,
    node: &Value,
    field: &str,
    file: &Value,
) -> Option<&'a Value> {
    array(rules).iter().find(|r| {
        r["node"] == node["class_type"]
            && r["field"] == field
            && r["format"] == file["format"]
            && (r["components"].is_null() || array(&r["components"]).contains(&file["component"]))
    })
}

pub(in crate::workflows) fn apply_rule(node: &mut Value, rule: &Value) {
    node["class_type"] = rule["use_node"].clone();
    for input in strings(&rule["omit_inputs"]) {
        node["inputs"].as_object_mut().unwrap().shift_remove(input);
    }
}

fn bind_file(t: &mut Template, file: &Value, targets: &Value, rules: &Value) -> Result<()> {
    let id = json_str(&file["id"]);
    if !t.files.iter().any(|f| f == id) {
        t.files.push(id.into());
    }
    for target in array(targets) {
        let node_id = json_str(&target[0]);
        let field = json_str(&target[1]);
        let node = &mut t.graph[node_id];
        if node["inputs"].get(field).is_none() {
            return Err(Error::invalid(format!(
                "Unknown target {node_id}.{field} for {id}."
            )));
        }
        if let Some(rule) = loader_rule(rules, node, field, file) {
            apply_rule(node, rule);
            t.catalog["required_plugin"] = rule["requires_plugin"].clone();
        }
        node["inputs"][field] = file["name"].clone();
        t.bindings.push((node_id.into(), field.into(), id.into()));
    }
    Ok(())
}

fn preferred_bit(spec: &Value) -> Option<u64> {
    spec["bit"]
        .as_u64()
        .filter(|_| spec["separate_choice"] != true)
}

/// Preserve the recommended bit depths and append other compatible GGUF files.
fn menu_specs<'a, 'f>(
    specs: &'a Value,
    compatible: impl Fn(&str) -> Option<&'f Value>,
) -> Vec<(&'a str, bool)> {
    let mut bits = std::collections::HashSet::new();
    let mut recommended = Vec::new();
    let mut additional = Vec::new();
    for (key, spec) in object(specs) {
        let Some(file) = compatible(key) else {
            continue;
        };
        let Some(bit) = spec["bit"].as_u64() else {
            continue;
        };
        if matches!(bit, 32 | 16 | 8 | 4 | 2)
            && preferred_bit(spec).is_none_or(|group| bits.insert(group))
        {
            recommended.push((key.as_str(), false));
        } else if (2..=8).contains(&bit) && file["format"] == "gguf" {
            additional.push((key.as_str(), true));
        }
    }
    recommended.extend(additional);
    recommended
}

pub(super) fn preferred_addons<'a>(
    candidates: &'a Value,
    specs: &Value,
    files: &Value,
) -> Result<Vec<&'a str>> {
    let mut groups = std::collections::BTreeMap::new();
    for id in strings(candidates) {
        let file = lookup(files, id)?;
        groups
            .entry(json_str(&file["component"]))
            .or_insert_with(std::collections::HashMap::new)
            .insert(json_str(&file["spec"]), id);
    }
    let mut selected = Vec::new();
    for group in groups.values() {
        for (spec, _) in menu_specs(specs, |key| files.get(*group.get(key)?)) {
            selected.push(group[spec]);
        }
    }
    Ok(selected)
}

fn supports_file(graph: &Value, targets: &Value, rules: &Value, file: &Value) -> bool {
    file["format"] != "gguf"
        || array(targets).iter().all(|target| {
            loader_rule(
                rules,
                &graph[json_str(&target[0])],
                json_str(&target[1]),
                file,
            )
            .is_some()
        })
}

pub(super) fn configure_components(
    t: &mut Template,
    directories: &Value,
    specs: &Value,
    files: &Value,
    rules: &Value,
) -> Result<()> {
    for (slot, targets) in object(&t.spec["files"]) {
        let default_file = lookup(files, slot)?;
        if !array(directories).contains(&default_file["directory"]) {
            continue;
        }
        let component = json_str(&default_file["component"]);
        let compatible = |key: &str| {
            let file = files.get(format!("{component}:{key}"))?;
            supports_file(&t.graph, targets, rules, file).then_some(file)
        };
        let mut variants = vec![];
        for (key, additional) in menu_specs(specs, compatible) {
            let fid = format!("{component}:{key}");
            if additional {
                t.additional_files.insert(fid.clone());
            }
            for target in array(targets) {
                if let Some(rule) = loader_rule(
                    rules,
                    &t.graph[json_str(&target[0])],
                    json_str(&target[1]),
                    &files[&fid],
                ) && let Some(companion) = rule["companion"]["file"].as_str()
                {
                    lookup(files, companion)?;
                    t.companion_files.insert(companion.to_owned());
                }
            }
            variants.push(fid);
        }
        if !variants.contains(slot) {
            return Err(Error::invalid(format!(
                "Unsupported default model file {slot}."
            )));
        }
        t.component_variants.insert(slot.clone(), variants);
    }
    Ok(())
}

pub(super) fn parameter_versions(
    template: Template,
    sets: &Value,
    specs: &Value,
    files: &Value,
    rules: &Value,
) -> Result<Vec<Template>> {
    let weights = &template.spec["weights"];
    let default_set = weights["set"]
        .as_str()
        .map(|key| lookup(sets, key))
        .transpose()?;
    let alternatives = object(&weights["parameter_sets"]);
    if alternatives.is_empty() {
        return versions(template, default_set, specs, files, rules);
    }

    let mut result = versions(template.clone(), default_set, specs, files, rules)?;
    let id = json_str(&template.catalog["id"]);
    for (parameters, key) in alternatives {
        let set = lookup(sets, json_str(key))?;
        let mut variant = template.clone();
        variant.catalog["graph_id"] = template.catalog["graph_id"].as_str().unwrap_or(id).into();
        variant.catalog["id"] = format!("{id}-{}", parameters.to_ascii_lowercase()).into();
        variant.catalog["model_parameters"] = parameters.clone().into();
        variant.spec["weights"]["set"] = key.clone();
        result.extend(versions(variant, Some(set), specs, files, rules)?);
    }
    Ok(result)
}

fn versions(
    mut t: Template,
    set: Option<&Value>,
    specs: &Value,
    files: &Value,
    rules: &Value,
) -> Result<Vec<Template>> {
    let mut versions = if let Some(set) = set {
        if let Some(layout) = set.get("layout") {
            layouts::apply(&mut t, layout)?;
        }
        weight_versions(t, set, specs, files, rules)?
    } else {
        vec![t]
    };
    for v in &mut versions {
        for (file, targets) in object(&v.spec["files"].clone()) {
            bind_file(v, lookup(files, file)?, targets, rules)?;
        }
        let w = &mut v.catalog;
        if !v.files.is_empty() {
            w["vram_headroom_gib"] = if w["kind"] == "video" { 4 } else { 2 }.into();
        }
        let mut name = json_str(&w["model_name"]).to_owned();
        let parameters = json_str(&w["model_parameters"]);
        if !parameters.is_empty() {
            name.push(' ');
            name.push_str(parameters);
        }
        if let Some(label) = w["precision"].as_str() {
            name.push_str(&format!(" · {label}"));
        }
        w["name"] = name.into();
    }
    Ok(versions)
}

fn weight_versions(
    template: Template,
    set: &Value,
    specs: &Value,
    files: &Value,
    rules: &Value,
) -> Result<Vec<Template>> {
    let mut layouts = vec![(template, set["components"].clone())];
    if let Some(split) = set.get("split_checkpoint") {
        let mut standalone = layouts[0].0.clone();
        layouts::split_ltx_checkpoint(&mut standalone, split)?;
        layouts.push((standalone, json!({"main": split["component"]})));
    }

    // A precision must work for every pass in one complete graph layout.
    let mut available = std::collections::HashMap::new();
    for key in object(specs).keys() {
        if let Some(layout) = layouts.iter().find(|(t, components)| {
            !object(components).is_empty()
                && object(components).iter().all(|(role, component)| {
                    let id = format!("{}:{key}", json_str(component));
                    files.get(&id).is_some_and(|file| {
                        supports_file(&t.graph, &t.spec["weights"]["bind"][role], rules, file)
                    })
                })
        }) {
            available.insert(key.as_str(), layout);
        }
    }
    let selections = menu_specs(specs, |key| {
        let component = object(&available.get(key)?.1).values().next()?;
        files.get(format!("{}:{key}", json_str(component)))
    });
    let default_key = selections
        .iter()
        .filter_map(|&(key, additional)| (!additional).then_some(key))
        .find(|key| preferred_bit(&specs[*key]).is_some_and(|bit| set["default_bit"] == bit))
        .ok_or_else(|| Error::invalid("A weight set needs a supported default bit depth."))?;

    let mut versions = vec![];
    for (key, additional) in selections {
        let (template, components) = available[key];
        let mut v = template.clone();
        let mut weights = vec![];
        let spec = &specs[key];
        let mut precision = json_str(&spec["name"]).to_owned();
        if available
            .keys()
            .any(|&other| other != key && specs[other]["name"] == spec["name"])
        {
            precision = key.to_uppercase();
        }
        for (role, component) in object(components) {
            let id = format!("{}:{key}", json_str(component));
            let file = lookup(files, &id)?;
            if weights.is_empty() && file["format"] == "gguf" {
                precision = format!("GGUF {precision}");
            }
            let targets = v.spec["weights"]["bind"][role].clone();
            if array(&targets).is_empty() {
                return Err(Error::invalid(format!("Missing weight targets for {id}.")));
            }
            bind_file(&mut v, file, &targets, rules)?;
            weights.push(id);
        }
        let id = json_str(&template.catalog["id"]);
        v.catalog["base_workflow_id"] = id.into();
        v.catalog["id"] = format!("{id}@{key}").into();
        v.catalog["default_spec"] = default_key.into();
        v.catalog["spec_id"] = key.into();
        v.catalog["precision"] = if template.catalog["component_precisions"] == true {
            spec["name"].clone()
        } else {
            precision.into()
        };
        v.catalog["weight_ids"] = json!(weights);
        if additional {
            v.catalog["additional_weight"] = true.into();
        } else if let Some(bit) = preferred_bit(spec) {
            v.catalog["preferred_for_bit"] = bit.into();
        }
        versions.push(v);
    }
    Ok(versions)
}

/// Estimate the resolved selection, including paths chosen in the instance profile.
pub(crate) fn estimated_vram(w: &Value) -> Option<Value> {
    if let Some(voice) = w.get("voice_model") {
        let selected = array(&voice["options"])
            .iter()
            .find(|o| o["value"] == voice["value"])?;
        return Some(
            json!({"minimum": null, "conservative": selected["estimated_vram_gb"].as_u64()?}),
        );
    }
    let headroom = w["vram_headroom_gib"].as_f64()?;
    let mut seen = std::collections::HashSet::new();
    let mut main = 0.0_f64;
    let mut other = 0.0;
    let mut stage = 0.0_f64;
    let mut adapters = 0.0;
    for f in array(&w["files"])
        .iter()
        .chain(array(&w["optional_models"]))
    {
        let path = json_str(&f["path"]);
        let dir = json_str(&f["directory"]);
        if path.is_empty() || !seen.insert((dir, path)) {
            continue;
        }
        let size = f["size_bytes"].as_u64().filter(|n| *n > 0)? as f64 / GIB as f64;
        if array(&w["weight_ids"]).contains(&f["id"]) {
            main = main.max(size);
        } else {
            other += size;
            match dir {
                "loras" => adapters += size,
                "text_encoders" if f["companion_of"].is_null() => {
                    let companion = f["companions"][path]["size_bytes"].as_u64().unwrap_or(0);
                    stage = stage.max(size / 4.0 + companion as f64 / GIB as f64);
                }
                _ => stage = stage.max(size),
            }
        }
    }
    let round = |gb: f64| (gb * 10.0).ceil() / 10.0;
    Some(json!({
        "minimum": round(headroom + stage.max(main / 4.0 + adapters)),
        "conservative": round(headroom + main + other),
    }))
}
