mod binding;
pub(super) use binding::bind;

use crate::data::*;
use serde_json::json;
use std::sync::LazyLock;

static SCENES: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../shared/business/image_scenes.json"
    ))
    .expect("valid image scenes")
});

pub fn configure(w: &mut Value, defaults: &mut Value, graph: &Value, spec: &Value) -> i64 {
    let profile = &SCENES["profiles"][json_str(&w["series_id"])];
    let mode = json_str(&w["mode"]);
    let selector = object(graph)
        .values()
        .find(|n| n["class_type"] == "ResolutionSelector");
    let step = selector
        .and_then(|n| n["inputs"]["multiple"].as_i64())
        .unwrap_or_else(|| profile["step"].as_i64().unwrap());
    if mode != "t2i" {
        let allowed = &SCENES["groups"][json_str(&profile[mode])];
        defaults["image_scene"] = allowed[0].clone();
        w["choices"]["image_scene"] = allowed.clone();
    }
    if w["mode"] == "i2i" {
        w["edit_mp"] = profile["edit_mp"].clone();
        defaults["edit_size"] = "original".into();
        w["choices"]["edit_size"] = json!(["original", "maximum"]);
        if strings(&w["choices"]["image_scene"]).any(|s| s == "outpaint") {
            defaults["expand_direction"] = "horizontal".into();
            w["choices"]["expand_direction"] = json!([
                "horizontal",
                "vertical",
                "all",
                "left",
                "right",
                "top",
                "bottom"
            ]);
        }
        return step;
    }
    let mp = selector
        .and_then(|n| n["inputs"]["megapixels"].as_f64())
        .unwrap_or(1.);
    let align = |v: f64| (v / step as f64).round_ties_even() as i64 * step;
    for key in ["width", "height"] {
        if defaults[key].is_null() {
            defaults[key] = align(mp.sqrt() * 1024.).into();
        }
        w["limits"][key] = json!({"min":step.max(16),"max":16384,"step":step});
    }
    // Each size offers the same shapes. Keep exact canvas dimensions supplied
    // by a model's own recipe at its default resolution.
    let largest = profile["generation_mp"].as_f64().unwrap_or(mp);
    let mut presets = vec![];
    for size in [0.5, 1., 2., 4., 8., 16.] {
        if size > largest {
            break;
        }
        for (x, y) in [(1, 1), (4, 3), (3, 4), (3, 2), (2, 3), (16, 9), (9, 16)] {
            let name = format!("{x}:{y}");
            let unit = (size * 1048576. / (x * y) as f64).sqrt();
            let mut preset = json!({"name":name,"mp":size,
                "width":align(unit*x as f64),"height":align(unit*y as f64)});
            if size == mp
                && let Some(exact) = array(&spec["resolution_presets"])
                    .iter()
                    .find(|p| p["name"] == name)
            {
                merge(&mut preset, exact);
            }
            presets.push(preset);
        }
    }
    w["resolution_presets"] = presets.into();
    step
}

fn instruction(scene: &str, prompt: &str) -> String {
    let guidance = json_str(&SCENES["scenes"][scene]["instruction"]);
    if guidance.is_empty() {
        prompt.into()
    } else {
        format!("{guidance}\n{prompt}")
    }
}
