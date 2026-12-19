use crate::{
    data::*,
    error::Result,
    workflows::{Template, graph},
};
use serde_json::json;

const RATIOS: [(&str, &str, i64, i64); 7] = [
    ("16:9", "16:9 (Widescreen)", 16, 9),
    ("9:16", "9:16 (Portrait Widescreen)", 9, 16),
    ("1:1", "1:1 (Square)", 1, 1),
    ("4:3", "4:3 (Standard)", 4, 3),
    ("3:4", "3:4 (Portrait Standard)", 3, 4),
    ("3:2", "3:2 (Photo)", 3, 2),
    ("2:3", "2:3 (Portrait Photo)", 2, 3),
];

pub(in crate::workflows) fn configure(
    w: &mut Value,
    d: &mut Value,
    params: &mut Value,
    g: &Value,
    src: &Value,
) {
    if !d["frames"].is_null()
        && let Some(output) = object(g)
            .values()
            .find(|n| n["class_type"] == "CreateVideo")
    {
        let fps = &output["inputs"]["fps"];
        w["frame_rate"] = if fps.is_array() {
            g[json_str(&fps[0])]["inputs"]["value"].clone()
        } else {
            fps.clone()
        };
    }
    let selector = object(g)
        .iter()
        .find(|(_, n)| n["class_type"] == "ResolutionSelector");
    let mut original = None;
    let size = if let Some((id, node)) = selector {
        let v = &node["inputs"];
        d.as_object_mut()
            .unwrap()
            .entry("aspect_ratio")
            .or_insert_with(|| v["aspect_ratio"].clone());
        params
            .as_object_mut()
            .unwrap()
            .entry("aspect_ratio")
            .or_insert_with(|| json!([[id, "aspect_ratio"]]));
        w["choices"]
            .as_object_mut()
            .unwrap()
            .entry("aspect_ratio")
            .or_insert_with(|| json!(RATIOS.map(|r| r.1)));
        Some((number(&v["megapixels"]) * 1048576., number(&v["multiple"])))
    } else if !d["width"].is_null() {
        let x = number(&d["width"]);
        let y = number(&d["height"]);
        original = Some((x, y));
        Some((x * y, number(&w["limits"]["width"]["step"])))
    } else if g["clip"]["class_type"] == "StudioH3Clip" {
        d["aspect_ratio"] = "16:9".into();
        w["choices"]["aspect_ratio"] = json!(RATIOS.map(|r| r.0));
        Some((0.4 * 1048576., 32.))
    } else if src
        .get("source_image")
        .or(src.get("source_resize"))
        .is_some()
    {
        let v = &g[json_str(&src["source_resize"])]["inputs"];
        d.as_object_mut()
            .unwrap()
            .entry("aspect_ratio")
            .or_insert(json!("source"));
        w["choices"]
            .as_object_mut()
            .unwrap()
            .entry("aspect_ratio")
            .or_insert_with(|| {
                let mut ratios = vec!["source"];
                ratios.extend(RATIOS.map(|r| r.0));
                json!(ratios)
            });
        Some((
            v["megapixels"].as_f64().unwrap_or(0.98) * 1048576.,
            v["resolution_steps"].as_f64().unwrap_or(32.),
        ))
    } else {
        None
    };
    if let Some((pixels, multiple)) = size {
        // Width-based graphs accept exact dimensions. The other graphs select
        // a pixel budget independently from their aspect ratio.
        let large = pixels > 700_000.;
        let default = if large { "large" } else { "small" };
        if original.is_none() {
            d["resolution"] = default.into();
            w["choices"]["resolution"] = json!(["small", "large"]);
        }
        let mut presets = vec![];
        for tier in ["small", "large"] {
            let budget = if tier == default {
                pixels
            } else if large {
                0.4 * 1048576.
            } else {
                0.87 * 1048576.
            };
            for (name, value, x, y) in RATIOS {
                let scale = (budget / (x * y) as f64).sqrt();
                let mut width = (x as f64 * scale / multiple).round_ties_even() * multiple;
                let mut height = (y as f64 * scale / multiple).round_ties_even() * multiple;
                if tier == default
                    && let Some((a, b)) = original
                {
                    let ratio = x as f64 / y as f64;
                    if (a / b / ratio - 1.).abs() < 0.05 {
                        (width, height) = (a, b);
                    } else if (b / a / ratio - 1.).abs() < 0.05 {
                        (width, height) = (b, a);
                    }
                }
                let mut p = json!({"name":name,"width":width as i64,"height":height as i64,"tier":tier,"mp":budget/1048576.});
                if selector.is_some() {
                    p["value"] = value.into();
                }
                presets.push(p);
            }
        }
        w["resolution_presets"] = presets.into();
    }
    if src.get("clip_source").or(src.get("clip_crop")).is_some() {
        d.as_object_mut()
            .unwrap()
            .entry("duration")
            .or_insert(json!(0));
        let mut limit = json!({"min":0,"step":1});
        merge(&mut limit, &w["limits"]["duration"]);
        w["limits"]["duration"] = limit;
        if let Some(id) = src["clip_crop"].as_str() {
            w["default_clip_frames"] = g[id]["inputs"]["length"].clone();
        }
    }
}

pub(super) fn video_input(g: &mut Value, t: &Template, v: &Value) -> Result<()> {
    let src = &t.spec["video_input"];
    let seconds = number(&v["duration"]);
    if seconds > 0. {
        let slice = |video: Value| {
            json!({
                "class_type": "Video Slice",
                "inputs": {"video":video,"start_time":0,"duration":seconds,"strict_duration":false},
            })
        };
        if let Some(crop) = src["clip_crop"].as_str() {
            g[crop] = slice(g[crop]["inputs"]["video"].clone());
        } else if let Some(id) = src["clip_source"].as_str() {
            graph::insert_after(g, (id, 0), "studio_clip", slice(json!([id, 0])), None)?;
        }
    }
    let Some(tier) = v["resolution"].as_str() else {
        return Ok(());
    };
    let Some(p) = array(&t.catalog["resolution_presets"]).iter().find(|p| {
        p["tier"] == tier
            && (v["aspect_ratio"] == "source"
                || p.get("value").unwrap_or(&p["name"]) == &v["aspect_ratio"])
    }) else {
        return Ok(());
    };
    if let Some(selector) = g
        .as_object_mut()
        .unwrap()
        .values_mut()
        .find(|n| n["class_type"] == "ResolutionSelector")
    {
        selector["inputs"]["megapixels"] = p["mp"].clone();
    } else if g["clip"]["class_type"] == "StudioH3Clip" {
        g["clip"]["inputs"]["width"] = p["width"].clone();
        g["clip"]["inputs"]["height"] = p["height"].clone();
    } else {
        let source = src["source_image"].as_str();
        let (id, image, method) = if let Some(i) = source {
            ("studio_first_frame", json!([i, 0]), json!("lanczos"))
        } else if let Some(r) = src["source_resize"].as_str() {
            if v["aspect_ratio"] == "source" {
                g[r]["inputs"]["megapixels"] = p["mp"].clone();
                return Ok(());
            }
            (
                r,
                g[r]["inputs"]["image"].clone(),
                g[r]["inputs"]["upscale_method"].clone(),
            )
        } else {
            return Ok(());
        };
        let resize = if v["aspect_ratio"] == "source" {
            json!({"class_type":"ImageScaleToTotalPixels","inputs":{"image":image,"upscale_method":method,"megapixels":p["mp"],"resolution_steps":32}})
        } else {
            json!({"class_type":"ImageScale","inputs":{"width":p["width"],"height":p["height"],"image":image,"upscale_method":method,"crop":"center"}})
        };
        if let Some(i) = source {
            graph::insert_after(g, (i, 0), id, resize, None)?;
        } else {
            g[id] = resize;
        }
    }
    Ok(())
}
