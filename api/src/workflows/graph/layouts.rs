use crate::workflows::{Template, graph};
use crate::{
    data::*,
    error::{Error, Result},
};
use serde_json::json;

/// Workflow and weight variants can share a graph and replace individual stages.
pub(in crate::workflows) fn apply(t: &mut Template, layout: &Value) -> Result<()> {
    for id in strings(&layout["omit_nodes"]) {
        graph::take_node(&mut t.graph, id)?;
    }
    for (id, node) in object(&layout["nodes"]) {
        graph::insert_node(&mut t.graph, id, node.clone())?;
    }
    for (id, fields) in object(&layout["omit_inputs"]) {
        for field in strings(fields) {
            graph::inputs(&mut t.graph, id)?
                .shift_remove(field)
                .ok_or_else(|| Error::invalid(format!("Unknown layout input {id}.{field}.")))?;
        }
    }
    for (id, inputs) in object(&layout["inputs"]) {
        graph::inputs(&mut t.graph, id)?.extend(object(inputs).clone());
    }
    for slot in strings(&layout["omit_files"]) {
        t.spec["files"]
            .as_object_mut()
            .unwrap()
            .shift_remove(slot)
            .ok_or_else(|| Error::invalid(format!("Unknown layout file {slot}.")))?;
    }
    for (slot, replacement) in object(&layout["replace_files"]) {
        let bindings = t.spec["files"]
            .as_object_mut()
            .and_then(|files| files.shift_remove(slot))
            .ok_or_else(|| Error::invalid(format!("Unknown layout file {slot}.")))?;
        t.spec["files"][json_str(replacement)] = bindings;
    }
    if let Some(bindings) = layout.get("bind") {
        t.spec["weights"]["bind"] = bindings.clone();
    }
    Ok(())
}

/// A standalone LTX transformer has none of the checkpoint's VAE or text-projection outputs.
pub(in crate::workflows) fn split_ltx_checkpoint(t: &mut Template, split: &Value) -> Result<()> {
    let targets = t.spec["weights"]["bind"]["main"].take();
    for target in array(&targets) {
        let id = json_str(&target[0]);
        match json_str(&t.graph[id]["class_type"]) {
            "CheckpointLoaderSimple" => {
                let vae_id = format!("{id}_video_vae");
                t.graph[id] = json!({"class_type":"UNETLoader","inputs":{"unet_name":"","weight_dtype":"default"}});
                t.spec["weights"]["bind"]["main"] = json!([[id, "unet_name"]]);
                graph::insert_node(
                    &mut t.graph,
                    &vae_id,
                    json!({"class_type":"VAELoader","inputs":{"vae_name":""}}),
                )?;
                t.spec["files"][json_str(&split["video_vae"])] = json!([[vae_id, "vae_name"]]);
                graph::replace_link(&mut t.graph, (id, 2), (&vae_id, 0))?;
            }
            "LTXVAudioVAELoader" => {
                t.graph[id] = json!({"class_type":"VAELoader","inputs":{"vae_name":""}});
                t.spec["files"][json_str(&split["audio_vae"])] = json!([[id, "vae_name"]]);
            }
            "LTXAVTextEncoderLoader" => {
                let encoder = t.graph[id]["inputs"]["text_encoder"].clone();
                t.graph[id] = json!({"class_type":"DualCLIPLoader","inputs":{
                    "clip_name1":encoder,"clip_name2":"","type":"ltxv","device":"default"
                }});
                for bindings in t.spec["files"].as_object_mut().unwrap().values_mut() {
                    for field in bindings.as_array_mut().unwrap() {
                        if field[0] == id && field[1] == "text_encoder" {
                            field[1] = "clip_name1".into();
                        }
                    }
                }
                t.spec["files"][json_str(&split["projection"])] = json!([[id, "clip_name2"]]);
            }
            _ => {
                return Err(Error::invalid(format!(
                    "Unexpected LTX checkpoint loader at {id}."
                )));
            }
        }
    }
    Ok(())
}
