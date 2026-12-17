use crate::{
    data::*,
    error::Result,
    workflows::{
        Catalog, Template,
        binding::{bind_model_paths, optional, reference_prompt},
        graph,
    },
};
use serde_json::json;
use std::collections::HashMap;

pub(in crate::workflows) fn bind(
    c: &Catalog,
    t: &Template,
    prompt: &str,
    names: &[String],
    mut v: Value,
    paths: &Paths,
) -> Result<Value> {
    let w = &t.catalog;
    let series = json_str(&w["series_id"]);
    let mode = json_str(&w["mode"]);
    let counts = HashMap::from([("image".into(), names.len())]);
    let instruction = super::instruction(json_str(&v["image_scene"]), prompt);
    let prompt = Value::String(reference_prompt(&instruction, &counts, series, mode)?);
    if let Some(text) = v["negative_prompt"].as_str() {
        v["negative_prompt"] = reference_prompt(text, &counts, series, mode)?.into();
    }
    let mut g = t.graph.clone();
    let mut prune = graph::Prune::default();
    for (i, slot) in array(&t.spec["inputs"]).iter().enumerate() {
        let id = json_str(&slot["node"]);
        if let Some(name) = names.get(i) {
            graph::set_input(&mut g, id, "image", name.clone().into())?;
        } else {
            prune.remove(id);
            for companion in array(&slot["omit_with_input"]) {
                prune.remove(json_str(&companion["node"]));
            }
        }
    }
    for (id, node) in object(&t.graph) {
        if node["class_type"] == "ResolutionSelector" {
            prune.replace(id, vec![v["width"].clone(), v["height"].clone()]);
        }
    }
    prune.apply(&mut g)?;
    bind_model_paths(c, t, &mut g, paths)?;
    if series == "p-h3-image" && v["width"].is_number() {
        for node in g
            .as_object_mut()
            .unwrap()
            .values_mut()
            .filter(|n| n["class_type"] == "StringConcatenate")
        {
            let (mut a, mut b) = (v["width"].as_i64().unwrap(), v["height"].as_i64().unwrap());
            let (x, y) = (a, b);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            let ratio = array(&w["resolution_presets"])
                .iter()
                .find(|p| p["width"] == x && p["height"] == y)
                .map(|p| json_str(&p["name"]).into())
                .unwrap_or_else(|| format!("{}:{}", x / a, y / a));
            node["inputs"]["string_a"] = format!("Aspect ratio: {ratio}\nRequest:").into();
        }
    }
    graph::bind_inputs(&mut g, &t.spec["prompt"], &prompt)?;
    for (key, value) in object(&v) {
        for p in array(&t.params[key]) {
            if let Some(node) = g.get_mut(json_str(&p[0])) {
                node["inputs"][json_str(&p[1])] = value.clone();
            }
        }
    }
    apply_scene(&mut g, t, &v)?;
    optional::apply(c, t, &mut g, json_str(&prompt), &v["seed"], paths)?;
    Ok(g)
}

fn scale(image: Value, width: Value, height: Value) -> Value {
    json!({"class_type":"ImageScale","inputs":{"image":image,"upscale_method":"lanczos",
        "width":width,"height":height,"crop":"disabled"}})
}

// The first reference defines the Qwen canvas.
fn keep_canvas(g: &mut Value, t: &Template) -> Result<()> {
    if t.catalog["series_id"] != "qwen-image" {
        return Ok(());
    }
    for node in g.as_object_mut().unwrap().values_mut() {
        if node["class_type"] == "TextEncodeQwenImage21" {
            node["inputs"]["resolution"] = 0.into();
        }
    }
    // Limit secondary references separately when automatic resizing is disabled.
    for slot in array(&t.spec["inputs"]).iter().skip(1) {
        let id = json_str(&slot["node"]);
        if g.get(id).is_none() {
            continue;
        }
        let resized = format!("reference_size_{id}");
        graph::insert_after(
            g,
            (id, 0),
            &resized,
            json!({"class_type":"ImageScaleToTotalPixels","inputs":{
            "image":[id,0],"upscale_method":"lanczos","resolution_steps":t.alignment,"megapixels":1.0}}),
            None,
        )?;
    }
    Ok(())
}

fn apply_scene(g: &mut Value, t: &Template, v: &Value) -> Result<()> {
    let mode = json_str(&t.catalog["mode"]);
    if mode == "t2i" {
        return Ok(());
    }
    let source_id = json_str(&t.spec["inputs"][0]["node"]);
    let original = json!([source_id, 0]);
    let resize = object(g)
        .iter()
        .find(|(_, n)| {
            n["class_type"] == "ImageScaleToTotalPixels" && n["inputs"]["image"] == original
        })
        .map(|(id, _)| id.clone());
    if mode == "r2i" {
        if t.catalog["series_id"] == "qwen-image" || resize.is_some() {
            if let Some(id) = resize {
                graph::take_node(g, &id)?;
                graph::replace_link(g, (&id, 0), (source_id, 0))?;
            }
            graph::insert_after(
                g,
                (source_id, 0),
                "reference_canvas",
                json!({"class_type":"ResizeAndPadImage","inputs":{
                "image":original,"target_width":v["width"],"target_height":v["height"],
                "padding_color":"white","interpolation":"lanczos"}}),
                None,
            )?;
            keep_canvas(g, t)?;
        }
        return Ok(());
    }

    // Resolve the dimensions on the engine after LoadImage applies orientation.
    // Reuse the graph's source resize slot so all downstream branches agree.
    let canvas = if let Some(id) = resize {
        id
    } else {
        graph::replace_link(g, (source_id, 0), ("edit_canvas", 0))?;
        "edit_canvas".into()
    };
    g["original_size"] = json!({"class_type":"GetImageSize","inputs":{"image":original}});
    let mut source = original;
    let outpaint = v["image_scene"] == "outpaint";
    let direction = json_str(&v["expand_direction"]);
    let expand = |side: &str, axis: &str| {
        outpaint && (direction == side || direction == axis || direction == "all")
    };
    let mut pad = json!({"feathering":12,"left":0,"right":0,"top":0,"bottom":0});
    let mut span = [1., 1.];
    for (axis, sides) in [["left", "right"], ["top", "bottom"]].iter().enumerate() {
        for side in sides {
            if expand(side, ["horizontal", "vertical"][axis]) {
                span[axis] += 0.25;
                pad[side] = json!([format!("margin_{axis}"), 1]);
            }
        }
    }
    let pixels = t.catalog["edit_mp"].as_u64().unwrap() * 1048576;
    let cap = if v["edit_size"] == "maximum" {
        ""
    } else {
        "1, "
    };
    let [x, y] = span;
    let ratio = format!("min({cap}16384/(a*{x}),16384/(b*{y}),sqrt({pixels}/(a*b*{x}*{y})))");
    g["edit_scale"] = json!({"class_type":"ComfyMathExpression","inputs":{
        "expression":ratio,"values.a":["original_size",0],"values.b":["original_size",1]}});
    let step = t.alignment;
    for (axis, key) in ["width", "height"].iter().enumerate() {
        g[format!("inner_{key}")] = json!({"class_type":"ComfyMathExpression","inputs":{
            "expression":"max(1, floor(a*b))","values.a":["original_size",axis],"values.b":["edit_scale",0]}});
        if span[axis] > 1. {
            g[format!("margin_{axis}")] = json!({"class_type":"ComfyMathExpression","inputs":{
                "expression":"max(1, floor(a/4))","values.a":[format!("inner_{key}"),1]}});
        }
        g[format!("aligned_{key}")] = json!({"class_type":"ComfyMathExpression","inputs":{
            "expression":format!("max({step}, floor(a/{step})*{step})"),"values.a":["output_size",axis]}});
    }
    g["edit_source"] = scale(
        source,
        json!(["inner_width", 1]),
        json!(["inner_height", 1]),
    );
    source = json!(["edit_source", 0]);
    if outpaint {
        pad["image"] = source;
        g["expanded"] = json!({"class_type":"ImagePadForOutpaint","inputs":pad});
        source = json!(["expanded", 0]);
    }
    g["output_size"] = json!({"class_type":"GetImageSize","inputs":{"image":source}});
    g[canvas] = scale(
        source,
        json!(["aligned_width", 1]),
        json!(["aligned_height", 1]),
    );
    keep_canvas(g, t)?;
    let save = object(g)
        .iter()
        .find(|(_, n)| n["class_type"] == "SaveImage")
        .unwrap()
        .0
        .clone();
    let result = g[&save]["inputs"]["images"].clone();
    g["edit_output"] = scale(result, json!(["output_size", 0]), json!(["output_size", 1]));
    g[save]["inputs"]["images"] = if outpaint {
        g["blend"] = json!({"class_type":"ImageCompositeMasked","inputs":{
            "destination":["expanded",0],"source":["edit_output",0],"mask":["expanded",1],
            "x":0,"y":0,"resize_source":false}});
        json!(["blend", 0])
    } else {
        json!(["edit_output", 0])
    };
    Ok(())
}
