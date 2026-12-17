mod inputs;
pub(super) mod optional;
mod references;

use super::{Catalog, Template, audio, graph, image, parameters, video};
use crate::{
    data::*,
    error::{Error, Result},
};
pub(super) use references::reference_prompt;

fn model_path<'a>(paths: &'a Paths, file: &str) -> Result<&'a str> {
    paths
        .get(file)
        .map(String::as_str)
        .ok_or_else(|| Error::invalid("The model file settings are incomplete."))
}

pub(super) fn bind_model_paths(
    c: &Catalog,
    t: &Template,
    graph: &mut Value,
    paths: &Paths,
) -> Result<()> {
    for (id, field, file) in &t.bindings {
        if let Some(node) = graph.get_mut(id) {
            let path = model_path(paths, file)?;
            if let Some(variants) = t.component_variants.get(file) {
                let name = path.replace('\\', "/");
                let selected = variants
                    .iter()
                    .find(|fid| super::catalog::matches_name(&c.files[*fid], &name))
                    .ok_or_else(|| Error::invalid("Choose a compatible model file."))?;
                if let Some(rule) =
                    super::catalog::loader_rule(&c.loader_rules, node, field, &c.files[selected])
                {
                    super::catalog::apply_rule(node, rule);
                }
            }
            node["inputs"][field] = path.into();
        }
    }
    Ok(())
}

pub fn build_prompt(
    c: &Catalog,
    t: &Template,
    prompt: &str,
    names: &[String],
    params: &Value,
    paths: &Paths,
) -> Result<Value> {
    let w = &t.catalog;
    if w["prompt_required"] != false && prompt.trim().is_empty() {
        return Err(Error::invalid("Enter a prompt."));
    }
    if let Some(min) = w["min_prompt_length"].as_u64()
        && prompt.trim().chars().count() < min as usize
    {
        return Err(Error::invalid(format!(
            "Enter at least {min} characters of dialogue."
        )));
    }
    if names.len() < (w["min_inputs"].as_u64().unwrap() as usize)
        || names.len() > w["max_inputs"].as_u64().unwrap() as usize
        || names.iter().any(|n| n.trim().is_empty())
    {
        return Err(Error::invalid("Choose the required media for each slot."));
    }
    let mut v = parameters(t, params)?;
    if v["seed"] == -1 {
        let limit = w["parameter_schema"]["seed"]["max"]
            .as_f64()
            .map(|n| n as u64)
            .unwrap_or(u32::MAX.into())
            .min(u32::MAX.into());
        v["seed"] = (uuid::Uuid::new_v4().as_fields().0 as u64 % (limit + 1)).into();
    }

    if w["kind"] == "image" {
        return image::bind(c, t, prompt, names, v, paths);
    }
    let mut graph = bind_media(t, prompt, names, &v, paths)?;
    bind_model_paths(c, t, &mut graph, paths)?;
    Ok(graph)
}

fn bind_media(
    t: &Template,
    prompt: &str,
    names: &[String],
    v: &Value,
    paths: &Paths,
) -> Result<Value> {
    let mut g = t.graph.clone();
    let spec = &t.spec;

    let mut prune = graph::Prune::default();
    let (prefix, counts) = inputs::bind(&mut g, spec, names, v, &mut prune)?;
    let normalize = |text: &str| {
        reference_prompt(
            text,
            &counts,
            json_str(&t.catalog["series_id"]),
            json_str(&t.catalog["mode"]),
        )
    };
    let prompt = if t.catalog["kind"] == "video" {
        let normalized = normalize(prompt)?;
        if let Some(binding) = spec["erase_target"].as_array() {
            let (target, background) = video::removal(prompt)?;
            g[json_str(&binding[0])]["inputs"][json_str(&binding[1])] = target.into();
            prefix + &normalize(&background)?
        } else {
            video::prompt(&t.catalog, prefix + &normalized, v)
        }
    } else {
        prefix + prompt
    };
    let prompt = if let Some(template) = spec["prompt_template"].as_str() {
        let description = if prompt.trim().is_empty() {
            json_str(&spec["prompt_default"])
        } else {
            prompt.trim()
        };
        template.replace("{prompt}", description)
    } else {
        prompt
    };
    graph::bind_inputs(&mut g, &spec["prompt"], &prompt.into())?;

    audio::bind_voice(&mut g, t, paths, v)?;
    for (k, value) in object(v) {
        let normalized;
        let value = if k == "negative_prompt" && t.catalog["kind"] == "video" {
            normalized = Value::String(normalize(json_str(value))?);
            &normalized
        } else {
            value
        };
        graph::bind_inputs(&mut g, &t.params[k], value)?;
    }

    video::bind(&mut g, t, v, names.len(), &mut prune)?;
    prune.apply(&mut g)?;
    Ok(g)
}
