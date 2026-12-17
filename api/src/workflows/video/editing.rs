use crate::workflows::{Template, graph};

use crate::{
    data::*,
    error::{Error, Result},
};
use serde_json::json;

// Studio edit budgets apply to the decoded source, independently of any
// additional frames requested for a transition.
pub fn configure_edit(w: &mut Value, defaults: &mut Value) {
    let limits = match json_str(&w["series_id"]) {
        "minimax-h3" => json!({"side":832,"short_side":480,"seconds":14}),
        "ltx-2.3" | "ltx-2.5" => json!({"side":1280,"seconds":10,"frames":241}),
        _ => json!({"side":832,"seconds":5,"frames":81}),
    };
    defaults["edit_size"] = "original".into();
    w["choices"]["edit_size"] = json!(["original", "maximum", "custom"]);
    for key in ["edit_width", "edit_height"] {
        defaults[key] = 0.into();
        w["limits"][key] = json!({"min":0,"max":limits["side"],"step":2});
    }
    if w["operation"] != "extend_video" {
        defaults["duration"] = limits["seconds"].clone();
        w["limits"]["duration"] = json!({"min":0.1,"max":limits["seconds"],"step":0.1});
    }
    w["edit_video"] = limits;
}

/// Use the same tracked region for the inpainting guide and the final blend.
/// LTX expects a keyed region in its video guide. Keep the unedited pixels
/// from the source and soften the join after decoding.
pub fn tracked_fill(t: &mut Template) -> Result<()> {
    let g = &mut t.graph;
    let resize = t.spec["video_input"]["source_resize"]
        .as_str()
        .filter(|id| g.get(*id).is_some())
        .ok_or_else(|| Error::invalid("Missing video guide."))?;
    let source = json!([resize, 0]);
    let output = object(g)
        .iter()
        .find(|(_, n)| n["class_type"] == "CreateVideo")
        .map(|(id, _)| id.clone())
        .ok_or_else(|| Error::invalid("Missing video output."))?;
    graph::replace_link(g, (resize, 0), ("signal", 0))?;
    t.spec["files"]["checkpoints:sam3-1-multiplex:f16"] = json!([["sam", "ckpt_name"]]);
    g["sam"] = json!({"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":""}});
    g["target"] = json!({"class_type":"CLIPTextEncode","inputs":{"clip":["sam",1],"text":""}});
    g["track"] = json!({"class_type":"SAM3_VideoTrack","inputs":{
        "model":["sam",0],"conditioning":["target",0],"images":source,
        "detection_threshold":0.5,"max_objects":1,"detect_interval":1
    }});
    g["region"] = json!({"class_type":"SAM3_TrackToMask","inputs":{"track_data":["track",0],"object_indices":"0"}});
    let expand = if t.catalog["operation"] == "erase" {
        10
    } else {
        3
    };
    g["boundary"] = json!({"class_type":"GrowMask","inputs":{"mask":["region",0],"expand":expand,"tapered_corners":true}});
    g["mask_rgb"] = json!({"class_type":"MaskToImage","inputs":{"mask":["boundary",0]}});
    g["feather"] = json!({"class_type":"ImageBlur","inputs":{"image":["mask_rgb",0],"blur_radius":4,"sigma":1.6}});
    g["matte"] =
        json!({"class_type":"ImageToMask","inputs":{"image":["feather",0],"channel":"red"}});
    g["source_size"] = json!({"class_type":"GetImageSize","inputs":{"image":source}});
    g["key"] = json!({"class_type":"EmptyImage","inputs":{
        "width":["source_size",0],"height":["source_size",1],"batch_size":1,"color":0x66ff00
    }});
    let masked = |image: Value, mask: &str| {
        json!({"class_type":"ImageCompositeMasked","inputs":{
            "destination":source,"source":image,"mask":[mask,0],"x":0,"y":0,"resize_source":false
        }})
    };
    g["signal"] = masked(json!(["key", 0]), "boundary");
    g["blend"] = masked(g[&output]["inputs"]["images"].clone(), "matte");
    g[&output]["inputs"]["images"] = json!(["blend", 0]);
    Ok(())
}

/// Both axes are even for video encoding. Allow the rounding of the
/// dependent dimension, but never allow a stretched or oversized frame.
pub(crate) fn check_size(w: &Value, v: &Value, source: Option<(u64, u64)>) -> Result<()> {
    let x = v["edit_width"].as_u64().unwrap_or(0);
    let y = v["edit_height"].as_u64().unwrap_or(0);
    let limits = &w["edit_video"];
    let side = limits["side"].as_u64().unwrap();
    let short = limits["short_side"].as_u64().unwrap_or(side);
    if x.min(y) < 2
        || x.max(y) > side
        || x.min(y) > short
        || !x.is_multiple_of(2)
        || !y.is_multiple_of(2)
    {
        return Err(Error::invalid(
            "Choose even dimensions within the video size limit.",
        ));
    }
    if let Some((a, b)) = source {
        let scale = (side as f64 / a.max(b) as f64).min(short as f64 / a.min(b) as f64);
        let max = |n| (n as f64 * scale + 1e-6).floor() as u64;
        if x > max(a) || y > max(b) || (x * b).abs_diff(y * a) >= 2 * a.max(b) {
            return Err(Error::invalid(
                "Keep the original video proportions and stay within the size limit.",
            ));
        }
    }
    Ok(())
}

fn scale(image: Value, width: Value, height: Value) -> Value {
    json!({"class_type":"ImageScale","inputs":{
        "image":image,"width":width,"height":height,"upscale_method":"bicubic","crop":"disabled"
    }})
}

pub fn bind_edit(g: &mut Value, t: &Template, v: &Value) -> Result<()> {
    let limits = &t.catalog["edit_video"];
    let custom = v["edit_size"] == "custom";
    // A reused graph still saves under the selected editing workflow.
    if let Some(save) = g
        .as_object_mut()
        .unwrap()
        .values_mut()
        .find(|n| n["class_type"] == "SaveVideo")
    {
        save["inputs"]["filename_prefix"] = t
            .catalog
            .get("base_workflow_id")
            .unwrap_or(&t.catalog["id"])
            .clone();
    }
    if g["clip"]["class_type"] == "StudioH3Clip" || g["clip"]["class_type"] == "StudioH3Transition"
    {
        g["clip"]["inputs"]["edit_size"] = v["edit_size"].clone();
        if custom {
            g["clip"]["inputs"]["width"] = v["edit_width"].clone();
            g["clip"]["inputs"]["height"] = v["edit_height"].clone();
        }
        g["result"]["inputs"]["fps"] = json!(["finish", 2]);
        return Ok(());
    }

    // Bound both time and frame count before decoding.
    let source = json_str(&t.spec["inputs"][0]["node"]);
    let mut components = String::new();
    let mut output = String::new();
    for (id, node) in object(g) {
        if node["class_type"] == "CreateVideo" {
            output.clone_from(id);
        }
        if node["class_type"] == "GetVideoComponents" {
            let video = json_str(&node["inputs"]["video"][0]);
            if video == source || g[video]["inputs"]["video"][0] == source {
                components.clone_from(id);
            }
        }
    }
    if components.is_empty() || output.is_empty() {
        return Err(Error::invalid("This workflow cannot edit a video."));
    }
    for slot in array(&t.spec["inputs"])
        .iter()
        .filter(|s| s["kind"] == "video")
    {
        let id = json_str(&slot["node"]);
        let trim = format!("trim_{id}");
        let crop = format!("crop_{id}");
        // Replace the template's fixed crop or slice, if present.
        let fixed = object(g)
            .iter()
            .find(|(_, n)| {
                matches!(
                    json_str(&n["class_type"]),
                    "Video Slice" | "VideoTemporalCrop"
                ) && graph::link(&n["inputs"]["video"]) == Some((id, 0))
            })
            .map(|(key, _)| key.clone());
        if let Some(key) = &fixed {
            graph::take_node(g, key)?;
        }
        graph::replace_link(g, (fixed.as_deref().unwrap_or(id), 0), (&crop, 0))?;
        g[&trim] = json!({"class_type":"Video Slice","inputs":{"video":[id,0],"duration":v["duration"],"start_time":0,"strict_duration":false}});
        g[&crop] = json!({"class_type":"VideoTemporalCrop","inputs":{"video":[trim,0],"start_frame":0,"length":limits["frames"]}});
    }

    let side = limits["side"].as_i64().unwrap();
    let resize = t.spec["video_input"]["source_resize"].as_str();
    let source = json!([components, 0]);
    // Restoration workflows already pad to the model grid and crop after decoding.
    if resize.is_none() {
        graph::replace_link(g, (&components, 0), ("edit_input", 0))?;
    }
    if !custom {
        g["edit_source"] = json!({"class_type":"GetImageSize","inputs":{"image":source}});
    }
    let clamp = if v["edit_size"] == "original" {
        "1,"
    } else {
        ""
    };
    let ratio = format!("min({clamp}{side}/a,{side}/b)");
    let grid = resize
        .and_then(|id| g[id]["inputs"]["resolution_steps"].as_i64())
        .unwrap_or(32);
    let mut dimension = |axis: &str, variable: &str| {
        let key = format!("edit_{axis}");
        let sample = format!("sample_{axis}");
        if custom {
            let n = v[&key].as_i64().unwrap();
            let aligned = ((n as f64 / grid as f64).round_ties_even() as i64 * grid).max(64);
            return (json!(n), json!(aligned));
        }
        g[&key] = json!({"class_type":"ComfyMathExpression","inputs":{
            "expression":format!("max(2,2*floor(({variable}*{ratio}+0.000001)/2))"),
            "values.a":["edit_source",0],"values.b":["edit_source",1]
        }});
        if resize.is_some() {
            g[&sample] = json!({"class_type":"ComfyMathExpression","inputs":{
                "expression":format!("max(64,round(a/{grid})*{grid})"), "values.a":[key,1]
            }});
        }
        (json!([key, 1]), json!([sample, 1]))
    };
    let (width, sample_width) = dimension("width", "a");
    let (height, sample_height) = dimension("height", "b");
    if let Some(id) = resize {
        g[id] = scale(source, sample_width, sample_height);
        g["edit_output"] = scale(g[&output]["inputs"]["images"].clone(), width, height);
        g[&output]["inputs"]["images"] = json!(["edit_output", 0]);
    } else {
        g["edit_input"] = scale(source, width, height);
    }
    Ok(())
}
