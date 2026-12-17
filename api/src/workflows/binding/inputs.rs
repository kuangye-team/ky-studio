use super::references::reference_sheet;
use crate::{
    data::*,
    error::{Error, Result},
    workflows::graph,
};
use serde_json::json;
use std::collections::HashMap;

pub(super) fn bind<'a>(
    g: &mut Value,
    spec: &'a Value,
    names: &[String],
    v: &Value,
    prune: &mut graph::Prune<'a>,
) -> Result<(String, HashMap<String, usize>)> {
    let refs = &spec["references"];
    let mut counts = HashMap::<String, usize>::new();
    let mut prefix = String::new();
    if refs["sheet"] == true {
        let sheet = json_str(&refs["node"]);
        g[sheet]["inputs"]["target_width"] = v["width"].clone();
        g[sheet]["inputs"]["target_height"] = v["height"].clone();
        prefix = reference_sheet(g, spec, names)?;
        counts.insert("image".into(), names.len());
    } else if refs.is_object() {
        let node = json_str(&refs["node"]);
        let sockets = &refs["sockets"];
        graph::inputs(g, node)?.retain(|k, _| {
            !object(sockets)
                .values()
                .any(|x| k.starts_with(json_str(&x["prefix"])))
        });
        for input in array(&spec["inputs"]) {
            prune.remove(json_str(&input["node"]));
        }
        for name in names {
            let (kind, _) = crate::assets::media_info(name)?;
            let socket = &sockets[kind];
            let count = counts.entry(kind.into()).or_default();
            let i = *count;
            *count += 1;
            if *count > socket["max"].as_u64().unwrap_or(0) as usize {
                return Err(Error::invalid(
                    "This model does not support this combination of references.",
                ));
            }
            let id = format!("reference_{kind}_{i}");
            let (k, field) = match kind {
                "image" => ("LoadImage", "image"),
                "audio" => ("LoadAudio", "audio"),
                _ => ("LoadVideo", "file"),
            };
            graph::insert_node(g, &id, json!({"class_type":k,"inputs":{field:name}}))?;
            let mut output = id.clone();
            if kind == "video" {
                let trim = format!("{id}_clip");
                output = format!("{id}_frames");
                graph::insert_node(
                    g,
                    &trim,
                    json!({
                        "class_type": "Video Slice",
                        "inputs": {"video":[id,0],"start_time":0,"duration":v["duration"],"strict_duration":false},
                    }),
                )?;
                graph::insert_node(
                    g,
                    &output,
                    json!({"class_type":"GetVideoComponents","inputs":{"video":[trim,0]}}),
                )?;
            }
            g[node]["inputs"][format!("{}{i}", json_str(&socket["prefix"]))] = json!([output, 0]);
        }
    } else {
        for (slot, name) in array(&spec["inputs"]).iter().zip(names) {
            let node = json_str(&slot["node"]);
            let (field, kind) = graph::loader(json_str(&g[node]["class_type"]))
                .ok_or_else(|| Error::invalid("Invalid workflow media input."))?;
            graph::set_input(g, node, field, name.clone().into())?;
            // Only mention a reference when its input is connected.
            prefix.push_str(json_str(&slot["prompt_prefix"]));
            *counts.entry(kind.into()).or_default() += 1;
        }
        for slot in array(&spec["inputs"]).iter().skip(names.len()) {
            prune.remove(json_str(&slot["node"]));
        }
    }

    Ok((prefix, counts))
}
