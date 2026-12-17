use super::link;
use crate::data::*;
use serde_json::json;
use std::collections::{HashMap, HashSet};
fn sockets(schema: &Value, values: &Value) -> (Object, HashSet<String>) {
    let mut fields = Object::new();
    let mut needed = HashSet::new();
    for group in ["required", "optional"] {
        for (key, spec) in object(&schema[group]) {
            let t = &spec[1]["template"];
            let mut spec = spec.clone();
            match json_str(&spec[0]) {
                "COMFY_MATCHTYPE_V3" => spec = json!([t["allowed_types"]]),
                "COMFY_AUTOGROW_V3" => {
                    let names = if t["names"].is_array() {
                        strings(&t["names"]).map(String::from).collect::<Vec<_>>()
                    } else {
                        (0..t["max"].as_u64().unwrap_or(0))
                            .map(|i| format!("{}{i}", json_str(&t["prefix"])))
                            .collect()
                    };
                    let required = object(&t["input"]["required"]);
                    let socket = required
                        .values()
                        .next()
                        .or_else(|| object(&t["input"]["optional"]).values().next());
                    for (i, n) in names.iter().enumerate() {
                        let name = format!("{key}.{n}");
                        fields.insert(name.clone(), socket.cloned().unwrap_or_default());
                        if !required.is_empty() && i < t["min"].as_u64().unwrap_or(0) as usize {
                            needed.insert(name);
                        }
                    }
                    continue;
                }
                "COMFY_DYNAMICCOMBO_V3" => {
                    let options = array(&spec[1]["options"]);
                    if let Some(option) = options.iter().find(|o| o["key"] == values[key]) {
                        let prefix = format!("{key}.");
                        let sub: Object = object(values)
                            .iter()
                            .filter_map(|(k, v)| Some((k.strip_prefix(&prefix)?.into(), v.clone())))
                            .collect();
                        let (f, n) = sockets(&option["inputs"], &sub.into());
                        for (k, v) in f {
                            fields.insert(format!("{prefix}{k}"), v);
                        }
                        needed.extend(n.into_iter().map(|k| format!("{prefix}{k}")));
                    }
                    spec = json!([options.iter().map(|o| &o["key"]).collect::<Vec<_>>()]);
                }
                _ => {}
            }
            fields.insert(key.clone(), spec);
            if group == "required" {
                needed.insert(key.clone());
            }
        }
    }
    (fields, needed)
}

fn literal(v: &Value, spec: &Value) -> bool {
    if spec[0].is_array() {
        return array(&spec[0]).contains(v);
    }
    match json_str(&spec[0]) {
        "COMBO" => array(&spec[1]["options"]).contains(v),
        "STRING" => v.is_string(),
        "BOOLEAN" => v.is_boolean(),
        "INT" | "FLOAT" => v.as_f64().is_some_and(|n| {
            (spec[0] == "FLOAT" || v.is_i64() || v.is_u64())
                && n >= spec[1]["min"].as_f64().unwrap_or(f64::NEG_INFINITY)
                && n <= spec[1]["max"].as_f64().unwrap_or(f64::INFINITY)
        }),
        _ => false,
    }
}

fn output_type(schema: &Value, port: usize) -> Option<&str> {
    let value = schema["output"].get(port)?.as_str()?;
    if value != "COMFY_MATCHTYPE_V3" {
        return Some(value);
    }
    let id = &schema["output_matchtypes"][port];
    ["required", "optional"]
        .iter()
        .flat_map(|g| object(&schema["input"][g]).values())
        .find(|spec| spec[0] == "COMFY_MATCHTYPE_V3" && spec[1]["template"]["template_id"] == *id)
        .and_then(|spec| spec[1]["template"]["allowed_types"].as_str())
        .or(Some("*"))
}

pub fn check_prompt(g: &Value, registry: &Value, model_inputs: &Value) -> Vec<String> {
    let mut errors = vec![];
    let mut deps = HashMap::<String, Vec<String>>::new();
    let mut outputs = vec![];
    for (id, n) in object(g) {
        let k = json_str(&n["class_type"]);
        let v = &n["inputs"];
        if matches!(k, "SaveImage" | "SaveVideo" | "SaveAudioAdvanced") {
            outputs.push(id);
        }
        let parents = deps.entry(id.clone()).or_default();
        let Some(schema) = registry.get(k) else {
            errors.push(format!("The engine is missing the {k} node."));
            continue;
        };
        let (fields, needed) = sockets(&schema["input"], v);
        for key in needed {
            if v.get(&key).is_none() {
                errors.push(format!("{k} is missing the {key} input."));
            }
        }
        for (key, value) in object(v) {
            let Some(spec) = fields.get(key) else {
                errors.push(format!("The engine’s {k} node does not provide {key}."));
                continue;
            };
            if !value.is_array() {
                if super::loader(k).is_some_and(|(f, _)| f == key) {
                    if json_str(value).is_empty() {
                        errors.push("Choose input media for this workflow.".into());
                    }
                    continue;
                }
                if !literal(value, spec) {
                    errors.push(if let Some(dir) = model_inputs[k][key].as_str() {
                        format!("Missing model file {dir}/{}.", json_str(value))
                    } else {
                        format!("The {key} input on {k} is incompatible with this engine.")
                    });
                }
                continue;
            }
            let Some((src, port)) = link(value).filter(|(id, _)| g.get(*id).is_some()) else {
                errors.push(format!("Invalid connection for {key} on {k}."));
                continue;
            };
            parents.push(src.into());
            if let Some(up) = registry.get(json_str(&g[src]["class_type"])) {
                let accepted = spec[0].as_str();
                let actual = output_type(up, port);
                if !actual.zip(accepted).is_some_and(|(a, b)| {
                    a == "*" || b == "*" || a.split(',').any(|x| b.split(',').any(|y| x == y))
                }) {
                    errors.push(format!(
                        "The {key} input on {k} does not match the upstream output type."
                    ));
                }
            }
        }
    }
    if outputs.len() != 1 {
        errors.push("The workflow needs a node that saves the output.".into());
    }
    if errors.is_empty() {
        fn visit<'a>(
            n: &'a str,
            deps: &'a HashMap<String, Vec<String>>,
            seen: &mut HashSet<&'a str>,
            stack: &mut HashSet<&'a str>,
        ) -> bool {
            if stack.contains(n) {
                return false;
            }
            if !seen.insert(n) {
                return true;
            }
            stack.insert(n);
            let ok = deps[n].iter().all(|p| visit(p, deps, seen, stack));
            stack.remove(n);
            ok
        }
        let mut seen = HashSet::new();
        if !visit(outputs[0], &deps, &mut seen, &mut HashSet::new()) {
            errors.push("The workflow contains a cycle.".into());
        }
        if seen.len() != deps.len() {
            errors.push("Some workflow nodes do not reach the output.".into());
        }
    }
    let mut unique = HashSet::new();
    errors.retain(|m| unique.insert(m.clone()));
    errors
}
