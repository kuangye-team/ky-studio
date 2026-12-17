use super::{Catalog, Template, graph};
use crate::{data::*, error::Result};
use serde_json::json;
fn encoder(g: &mut Value, path: &str, k: &str) -> Result<Value> {
    if let Some((id, _)) = object(g).iter().find(|(_, n)| {
        n["class_type"] == "CLIPLoader"
            && n["inputs"]["clip_name"] == path
            && n["inputs"]["type"] == k
    }) {
        return Ok(json!([id, 0]));
    }
    graph::insert_node(
        g,
        "enhancer_clip",
        json!({"class_type":"CLIPLoader","inputs":{"clip_name":path,"type":k,"device":"default"}}),
    )?;
    Ok(json!(["enhancer_clip", 0]))
}

fn images(v: &Value) -> Value {
    let mut inputs = object(v)
        .iter()
        .filter_map(|(k, val)| {
            Some((
                k.strip_prefix("images.image")?
                    .trim_start_matches('_')
                    .parse::<usize>()
                    .ok()?,
                val,
            ))
        })
        .collect::<Vec<_>>();
    inputs.sort_by_key(|p| p.0);
    let mut out = json!({});
    for (i, (_, val)) in inputs.iter().enumerate() {
        out[format!("images.image{}", i + 1)] = (*val).clone();
    }
    out
}

pub fn apply(
    c: &Catalog,
    t: &Template,
    g: &mut Value,
    prompt: &str,
    seed: &Value,
    paths: &Paths,
) -> Result<()> {
    let selected = |dir: &str| {
        t.options
            .iter()
            .find(|o| o["directory"] == dir)
            .and_then(|o| paths.get(json_str(&o["id"])))
    };
    for option in &t.options {
        if let Some(path) = paths.get(json_str(&option["id"])) {
            graph::bind_inputs(g, &option["bind"], &json!(path))?;
        }
    }
    if let Some(path) = selected("loras") {
        let mut source = None;
        let mut exists = false;
        for (id, n) in object(g) {
            match json_str(&n["class_type"]) {
                "UNETLoader" | "UnetLoaderGGUF" if source.is_none() => source = Some(id.clone()),
                "LoraLoaderModelOnly" => {
                    source = Some(id.clone());
                    exists |= n["inputs"]["lora_name"] == path.as_str();
                }
                _ => {}
            }
        }
        if let Some(id) = source.filter(|_| !exists) {
            graph::insert_after(
                g,
                (&id, 0),
                "style_lora",
                json!({
                    "class_type": "LoraLoaderModelOnly",
                    "inputs": {"model":[id,0],"lora_name":path,"strength_model":1.0},
                }),
                Some("model"),
            )?;
        }
    }
    let series = json_str(&t.catalog["series_id"]);
    let mode = json_str(&t.catalog["mode"]);
    let path = selected("text_encoders");
    if series == "p-h3-image" || (series == "moss-image" && mode == "t2i") {
        if series == "p-h3-image" {
            if path.is_some() {
                let refs = images(&g["9"]["inputs"]);
                merge(&mut g["29"]["inputs"], &refs);
            } else {
                g["9"]["inputs"]["prompt"] = prompt.into();
                graph::remove_branch(g, ["4", "24", "29", "30"])?;
            }
        } else if let Some(path) = path {
            g["34"]["inputs"]["clip"] = encoder(g, path, "moss_image")?;
            g["14"]["inputs"]["value"] = c.instructions["moss-system.txt"].clone().into();
        } else {
            g["4"]["inputs"]["text"] = prompt.into();
            graph::remove_branch(g, ["14", "17", "34"])?;
        }
        return Ok(());
    }
    let Some(path) = path else { return Ok(()) };
    let branch = if mode == "t2i" { "t2i" } else { "edit" };
    let p = &c.enhancers[series][branch];
    let node = json_str(&p["conditioning_node"]);
    let cond = g[node]["inputs"].clone();
    let field = if cond.get("prompt").is_some() {
        "prompt"
    } else {
        "text"
    };
    let mut settings = p["generation"].clone();
    settings["sampling_mode.seed"] = seed.clone();
    settings["prompt"] = if let Some(f) = p["request_template"].as_str() {
        c.instructions[f].replace("{input text}", prompt).into()
    } else {
        cond[field].clone()
    };
    settings["clip"] = encoder(g, path, json_str(&p["encoder_type"]))?;
    if let Some(f) = p["system_prompt"].as_str() {
        settings["system_prompt"] = c.instructions[f].clone().into();
    }
    if branch == "edit" {
        if series == "flux-3-image-klein" {
            if let Some(n) = object(g)
                .values()
                .find(|n| n["class_type"] == "ReferenceMultiLatent")
            {
                merge(&mut settings, &images(&n["inputs"]));
            }
        } else if matches!(series, "qwen-image" | "minimax-h3-image") {
            merge(&mut settings, &images(&cond));
        }
    }
    graph::insert_node(
        g,
        "enhancer",
        json!({"class_type":"TextGenerateV2","inputs":settings}),
    )?;
    let mut out = json!(["enhancer", 0]);
    if series == "minimax-h3-image" {
        graph::insert_node(
            g,
            "enhanced_caption",
            json!({"class_type":"JsonExtractString","inputs":{"json_string":out,"key":"expanded_caption"}}),
        )?;
        out = json!(["enhanced_caption", 0]);
    }
    graph::set_input(g, node, field, out)
}
