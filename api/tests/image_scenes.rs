use serde_json::{Value, json};
use studio_api::workflows::{Template, build_prompt, check_prompt};

mod common;
use common::{catalog, default_paths};

fn bind(
    t: &Template,
    count: usize,
    prompt: &str,
    params: Value,
) -> studio_api::error::Result<Value> {
    let paths = default_paths(t);
    let names = (0..count)
        .map(|i| format!("studio/{i}.png"))
        .collect::<Vec<_>>();
    build_prompt(catalog(), t, prompt, &names, &params, &paths)
}

#[test]
fn generation_sizes_reach_every_graph_and_respect_alignment() {
    let c = catalog();
    for t in &c.templates {
        let w = &t.catalog;
        if w["kind"] != "image" || w["mode"] == "i2i" || w["spec_id"] != w["default_spec"] {
            continue;
        }
        let presets = w["resolution_presets"].as_array().unwrap();
        assert!(presets.len() >= 14);
        assert!(presets.iter().any(
            |p| p["width"] == w["defaults"]["width"] && p["height"] == w["defaults"]["height"]
        ));
        for group in presets.chunks(7) {
            assert_eq!(group.len(), 7);
            assert!(group.iter().all(|p| p["mp"] == group[0]["mp"]));
        }
        let count = w["min_inputs"].as_u64().unwrap() as usize;
        for size in presets {
            let params = json!({"width":size["width"],"height":size["height"]});
            let g = bind(t, count, "A winter landscape", params.clone()).unwrap();
            assert!(
                g.as_object().unwrap().values().any(|n| {
                    let v = &n["inputs"];
                    (v["width"] == params["width"] && v["height"] == params["height"])
                        || (v["target_width"] == params["width"]
                            && v["target_height"] == params["height"])
                }),
                "{} {size}",
                w["id"]
            );
            assert_eq!(
                check_prompt(&g, &c.signatures, &c.model_inputs),
                Vec::<String>::new(),
                "{}",
                w["id"]
            );
        }
        assert!(bind(t, count, "Landscape", json!({"width":1001})).is_err());
    }
}

fn check_examples(t: &Template, count: usize, examples: &Value, params: &Value) {
    let c = catalog();
    let examples = examples.as_object().unwrap();
    assert!(!examples.is_empty());
    for (theme, example) in examples {
        for lang in ["en", "zh-CN"] {
            let case = format!("{} {params} {theme} {lang}", t.catalog["id"]);
            let prompt = example[lang].as_str().expect(&case);
            assert!(!prompt.trim().is_empty(), "{case}");
            if count == 2 {
                assert!(
                    prompt.contains("@image1") && prompt.contains("@image2"),
                    "{case}"
                );
            }
            let g =
                bind(t, count, prompt, params.clone()).unwrap_or_else(|e| panic!("{case}: {e}"));
            assert_eq!(
                check_prompt(&g, &c.signatures, &c.model_inputs),
                Vec::<String>::new(),
                "{case}"
            );
            if count == 0 {
                // Disabling an optional prompt enhancer can move the prompt to another node.
                let mut inputs = g
                    .as_object()
                    .unwrap()
                    .values()
                    .flat_map(|node| node["inputs"].as_object().unwrap().values());
                assert!(inputs.any(|v| v == prompt), "{case}");
            }
            if t.catalog["mode"] == "i2i" {
                assert_eq!(
                    g["edit_output"]["inputs"]["width"],
                    json!(["output_size", 0])
                );
                assert_eq!(
                    g["edit_output"]["inputs"]["height"],
                    json!(["output_size", 1])
                );
                assert!(
                    !g["edit_scale"]["inputs"]["expression"]
                        .as_str()
                        .unwrap()
                        .starts_with("min(1,")
                );
            }
            if params["image_scene"] == "outpaint" {
                assert_eq!(g["expanded"]["inputs"]["left"], json!(["margin_0", 1]));
                assert_eq!(g["expanded"]["inputs"]["top"], 0);
                assert_eq!(g["blend"]["inputs"]["mask"], json!(["expanded", 1]));
            } else {
                assert!(g.get("expanded").is_none());
            }
        }
    }
}

#[test]
fn scenes_bind_examples_and_reject_unavailable_modes() {
    let c = catalog();
    let [images, references, scenes] = [
        include_str!("../../shared/business/locales/examples/image.json"),
        include_str!("../../shared/business/locales/examples/reference.json"),
        include_str!("../../shared/business/locales/examples/image-scenes.json"),
    ]
    .map(|source| serde_json::from_str::<Value>(source).unwrap());
    for t in &c.templates {
        let w = &t.catalog;
        if w["kind"] != "image" || w["spec_id"] != w["default_spec"] {
            continue;
        }
        let series = w["series_id"].as_str().unwrap();
        if w["mode"] == "t2i" {
            check_examples(t, 0, &images[series], &json!({}));
            continue;
        }
        let edit = w["mode"] == "i2i";
        if edit {
            assert_eq!(w["defaults"]["edit_size"], "original");
            assert!(bind(t, 2, "Change", json!({"image_scene":"pose"})).is_err());
        }
        for scene in w["choices"]["image_scene"].as_array().unwrap() {
            let scene = scene.as_str().unwrap();
            let examples = match scene {
                "reference" => &references[references[series].as_str().unwrap_or(series)],
                "sketch" if series == "z-image" => &scenes["edges"],
                _ => &scenes[scene],
            };
            let mut params = json!({"image_scene":scene});
            if edit {
                params["edit_size"] = "maximum".into();
            }
            check_examples(t, 1, examples, &params);
            if let Some(pair) = scenes.get(format!("{scene}_pair")) {
                check_examples(t, 2, pair, &params);
            }
        }
        assert!(bind(t, 1, "Change", json!({"image_scene":"unknown"})).is_err());
    }
    let moss = c.template("i2i/moss-image-sft").unwrap();
    assert!(bind(moss, 1, "Change", json!({"image_scene":"outpaint"})).is_err());
    let style = c.template("r2i/krea-2-turbo").unwrap();
    assert!(bind(style, 1, "Change", json!({"image_scene":"sketch"})).is_err());
}

#[test]
fn picture_tags_normalize_in_positive_and_negative_prompts_with_scene_guidance() {
    let c = catalog();
    for (id, first, second) in [
        ("i2i/qwen-image-2.1", "<image1>", "<image2>"),
        ("i2i/moss-image-sft", "image 1", "image 2"),
        ("i2i/minimax-h3-image", "<Picture 1>", "<Picture 2>"),
        ("i2i/p-h3-image", "<Picture 1>", "<Picture 2>"),
        ("r2i/flux-2-klein-4b", "image 1", "image 2"),
        (
            "r2i/flux-3-image-klein-5.6b",
            "<ref_image_0>",
            "<ref_image_1>",
        ),
        ("r2i/krea-2-turbo", "Picture 1", "Picture 2"),
    ] {
        let t = c.template(id).unwrap();
        let g = bind(t, 2, "@image1 @image2 @image1", json!({})).unwrap();
        assert!(g.to_string().contains(&format!("{first} {second} {first}")));
        if t.catalog["mode"] == "i2i" {
            assert!(
                g["edit_scale"]["inputs"]["expression"]
                    .as_str()
                    .unwrap()
                    .starts_with("min(1,")
            );
        }
        for invalid in ["@image0", "@image3", "@audio1", "@video1"] {
            assert!(bind(t, 2, invalid, json!({})).is_err());
        }
    }
    let q = c.template("i2i/qwen-image-2.1").unwrap();
    let g = bind(
        q,
        2,
        "Use the jacket from @image2",
        json!({"negative_prompt":"avoid @image2", "image_scene":"outfit"}),
    )
    .unwrap();
    assert_eq!(g["452"]["inputs"]["negative_prompt"], "avoid <image2>");
    let prompt = g["452"]["inputs"]["prompt"].as_str().unwrap();
    assert!(prompt.starts_with("Change only the clothing."));
    assert!(prompt.ends_with("\nUse the jacket from <image2>"));
    assert!(bind(q, 1, "Edit", json!({"negative_prompt":"@image2"})).is_err());
    assert!(
        bind(
            c.template("t2i/qwen-image-2.1").unwrap(),
            0,
            "@image1",
            json!({})
        )
        .is_err()
    );
}
