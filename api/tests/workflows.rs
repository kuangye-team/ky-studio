use serde_json::json;
use std::collections::{HashMap, HashSet};
use studio_api::workflows::{Template, build_prompt, check_prompt, link_command, loader_path};

mod common;
use common::{catalog, default_paths};

fn download(
    t: &Template,
    id: &str,
    scene: &str,
    paths: &HashMap<String, String>,
) -> serde_json::Value {
    let c = catalog();
    c.workflow_file(t, id, c.scene(scene).unwrap(), paths, &Default::default())
        .unwrap()
}

#[test]
fn video_menus_order_families_and_releases_across_modes() {
    let catalog = catalog();
    for mode in ["t2v", "i2v", "r2v", "s2v", "v2v"] {
        let mut families = vec![];
        let mut releases = vec![];
        for t in catalog
            .templates
            .iter()
            .filter(|t| t.catalog["mode"] == mode)
        {
            let family = t.catalog["family_name"].as_str().unwrap();
            let name = t.catalog["model_name"].as_str().unwrap();
            if matches!(
                t.catalog["series_id"].as_str(),
                Some("bernini-r" | "scail-2")
            ) {
                assert_eq!(family, "Wan");
            }
            if family == "Hunyuan" {
                assert_eq!(name, "HunyuanVideo 1.5");
            }
            if family == "MiniMax" && !releases.contains(&name) {
                releases.push(name);
            }
            families.push(family);
        }
        let order = ["MiniMax", "LTX", "Wan", "Hunyuan", "Cosmos"];
        assert!(!families.is_empty());
        assert!(
            families
                .is_sorted_by_key(|family| order.iter().position(|v| v == family).unwrap_or(99)),
            "{mode}"
        );
        if matches!(mode, "t2v" | "i2v" | "r2v") {
            let fast = if mode == "r2v" {
                "FastH3 OmniRef"
            } else {
                "FastH3"
            };
            assert_eq!(releases, [fast, "Pika H3 Flex", "MiniMax H3"]);
        }
    }
}

#[test]
fn shipped_graphs_bind_their_minimum_and_maximum_inputs() {
    let catalog = catalog();
    for template in &catalog.templates {
        let workflow = catalog
            .workflow(
                template,
                "standard",
                &Default::default(),
                &Default::default(),
            )
            .unwrap();
        assert!(
            workflow["estimated_vram_gib"]["conservative"]
                .as_f64()
                .is_some_and(|gb| gb > 0.0),
            "{}",
            workflow["id"]
        );
        let mut paths = HashMap::new();
        for file in workflow["files"].as_array().unwrap() {
            assert!(
                file["size_bytes"].as_u64().is_some_and(|n| n > 0),
                "{}",
                file["id"]
            );
            paths.insert(
                file["id"].as_str().unwrap().into(),
                file["path"].as_str().unwrap().into(),
            );
        }
        if let Some(voice) = workflow.get("voice_model") {
            assert!(!workflow["model_parameters"].as_str().unwrap().is_empty());
            for option in voice["options"].as_array().unwrap() {
                assert!(option["size_bytes"].as_u64().is_some_and(|bytes| bytes > 0));
                let files = option["artifacts"].as_array().unwrap();
                assert!(!files.is_empty());
                assert!(files.iter().all(|file| file["id"].is_string()
                    && file["name"].is_string()
                    && file["size_bytes"].as_u64().is_some_and(|bytes| bytes > 0)));
            }
            paths.insert(
                voice["id"].as_str().unwrap().into(),
                voice["value"].as_str().unwrap().into(),
            );
        }
        let mut params = json!({});
        if workflow["defaults"].get("seed").is_some() {
            params["seed"] = 37.into();
        }
        if let Some(required) = workflow["required_parameters"].as_array() {
            for name in required {
                params[name.as_str().unwrap()] = "Test voice and text".into();
            }
        }
        let slots = workflow["input_slots"].as_array().unwrap();
        let kinds = if let Some(limits) = workflow["reference_limits"].as_object() {
            slots
                .iter()
                .flat_map(|slot| {
                    let kind = slot["kind"].as_str().unwrap();
                    std::iter::repeat_n(kind, limits[kind].as_u64().unwrap() as usize)
                })
                .collect::<Vec<_>>()
        } else {
            slots
                .iter()
                .map(|slot| slot["kind"].as_str().unwrap())
                .collect()
        };
        for (bound, count) in ["min_inputs", "max_inputs"]
            .iter()
            .map(|key| (*key, workflow[key].as_u64().unwrap() as usize))
        {
            let names = kinds
                .iter()
                .take(count)
                .enumerate()
                .map(|(i, k)| {
                    format!(
                        "studio/input{i}.{}",
                        match *k {
                            "image" => "png",
                            "audio" => "wav",
                            "video" => "mp4",
                            _ => unreachable!(),
                        }
                    )
                })
                .collect::<Vec<_>>();
            if bound == "max_inputs" {
                for model in workflow["optional_models"].as_array().unwrap() {
                    if let Some(path) = model["recommendations"][0].as_str() {
                        paths.insert(model["id"].as_str().unwrap().into(), path.into());
                    }
                }
            }
            let graph = build_prompt(
                catalog,
                template,
                "This line is used to verify the workflow.",
                &names,
                &params,
                &paths,
            )
            .unwrap_or_else(|error| panic!("{} {bound}: {error}", workflow["id"]));
            if workflow["kind"] == "image" {
                let mut images = graph
                    .as_object()
                    .unwrap()
                    .values()
                    .filter(|node| node["class_type"] == "LoadImage")
                    .map(|node| node["inputs"]["image"].as_str().unwrap())
                    .collect::<Vec<_>>();
                images.sort_unstable();
                let mut expected = names.clone();
                expected.sort_unstable();
                assert_eq!(images, expected, "{} {bound}", workflow["id"]);
            }
            assert_eq!(
                check_prompt(&graph, &catalog.signatures, &catalog.model_inputs),
                Vec::<String>::new(),
                "{} {bound}",
                workflow["id"]
            );
        }
    }
}

#[test]
fn video_edit_recipes_cover_the_menu_without_duplicates() {
    let modes: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../shared/business/capabilities.json")).unwrap();
    let menu = modes.iter().find(|m| m["id"] == "v2v").unwrap();
    let mut recipes = HashSet::new();
    let mut operations = HashSet::new();
    for t in &catalog().templates {
        let w = &t.catalog;
        if w["mode"] != "v2v" || w["spec_id"] != w["default_spec"] {
            continue;
        }
        let operation = w["operation"].as_str().unwrap();
        operations.insert(operation);
        let key = (
            w["model_name"].as_str().unwrap(),
            w["model_parameters"].as_str().unwrap(),
            operation,
            w["repair_type"].as_str(),
        );
        assert!(recipes.insert(key), "duplicate edit method {key:?}");
    }
    for operation in menu["operations"].as_object().unwrap().keys() {
        assert!(
            operations.contains(operation.as_str()),
            "no recipe for {operation}"
        );
    }
}

#[test]
fn autodl_link_command_only_creates_the_symlink() {
    assert_eq!(
        link_command(
            "/.autodl/model.gguf",
            "diffusion_models",
            "model.gguf",
            "/root/ComfyUI/models"
        ),
        "ln -sT -- /.autodl/model.gguf /root/ComfyUI/models/diffusion_models/model.gguf"
    );
    assert_eq!(
        link_command(
            "/.autodl/my model.gguf",
            "unet",
            "sub/my model.gguf",
            "models"
        ),
        "ln -sT -- '/.autodl/my model.gguf' 'models/unet/sub/my model.gguf'"
    );
}

#[test]
fn autodl_uses_configured_paths_for_models_and_optional_aliases() {
    let catalog = catalog();
    let scene = catalog.scene("autodl-app").unwrap();
    let file = |workflow, scene| {
        let t = catalog.template(workflow).unwrap();
        download(t, &t.files[0], scene, &Default::default())
    };
    let qwen = "t2i/qwen-image-2.1@int8_convrot";
    assert_eq!(
        file(qwen, "autodl-app")["public_path"],
        "/.autodl/7c/40/26/7c4026516e59abf14c6d2eea96f5b64d"
    );
    assert!(file(qwen, "standard")["public_path"].is_null());
    let flux = file("t2i/flux-3-image-klein-5.6b@int8_convrot", "autodl-app");
    assert_eq!(
        flux["path"],
        "flux3_image_klein_sd_int8_convrot.safetensors"
    );
    assert!(flux["public_path"].is_null());
    let template = catalog.template("t2i/p-h3-image").unwrap();
    let option = template
        .options
        .iter()
        .find(|s| s["id"] == "p-image-oss-upsampler")
        .unwrap();
    for name in [
        "p-image-oss_prompt_upsampler_w4a8.safetensors",
        "p-h3-image_prompt_upsampler_w4a8.safetensors",
    ] {
        let paths = HashMap::from([("p-image-oss-upsampler".into(), name.into())]);
        let file = catalog
            .optional_file(option, scene, &paths, &serde_json::Value::Null)
            .unwrap();
        assert!(file["public_path"].is_null());
        assert_eq!(
            file["download_urls"][0]["url"],
            "https://huggingface.co/PrunaAI/P-Image-OSS-Comfy/resolve/main/text_encoders/p-image-oss_prompt_upsampler_w4a8.safetensors"
        );
    }
}

#[test]
fn model_paths_stay_inside_their_category() {
    for path in [
        "/tmp/outside",
        "../weight.pt",
        "models/vae/file.pt",
        "~/.ssh/config",
        "dir/../file.pt",
    ] {
        assert!(loader_path(path, "loras").is_err());
    }
    assert_eq!(
        loader_path("/install/models/loras/sub/test.pt", "loras").unwrap(),
        "sub/test.pt"
    );
    assert_eq!(
        loader_path("./models/file.pt", "loras").unwrap(),
        "models/file.pt"
    );
}

#[test]
fn invalid_graph_links_are_reported() {
    let catalog = catalog();
    let broken = json!({"out":{"class_type":"SaveImage","inputs":{"images":["missing",0],"filename_prefix":"studio"}}});
    let issues = check_prompt(&broken, &catalog.signatures, &catalog.model_inputs);
    assert!(issues.iter().any(|s| s.contains("Invalid connection")));
}

#[test]
fn sound_generation_defaults_to_speech_and_supports_sound_effects() {
    let catalog = catalog();
    let default = catalog
        .templates
        .iter()
        .find(|t| t.catalog["mode"] == "tts")
        .unwrap();
    assert_eq!(default.catalog["operation"], "text_to_speech");

    let effects = catalog.template("tts/stable-audio-3-small-sfx").unwrap();
    assert_eq!(effects.catalog["capability"], "audio.generate");
    assert_eq!(effects.catalog["operation"], "text_to_audio");
    let paths = default_paths(effects);
    let description = "Footsteps echo in an empty hall.";
    let graph = build_prompt(
        catalog,
        effects,
        description,
        &[],
        &json!({"duration": 12, "seed": 7}),
        &paths,
    )
    .unwrap();
    assert_eq!(graph["6"]["inputs"]["text"], description);
    assert_eq!(graph["11"]["inputs"]["seconds"], 12);
    assert_eq!(graph["3"]["inputs"]["seed"], 7);
}

#[test]
fn preset_voice_descriptions_keep_the_original_speaker_values() {
    let catalog = catalog();
    let speech = catalog.template("tts/qwen3-tts").unwrap();
    let speakers = &speech.catalog["choices"]["speaker"];
    assert!(!speakers.as_array().unwrap().is_empty());
    for speaker in speakers.as_array().unwrap() {
        let note = &speech.catalog["choice_descriptions"]["speaker"][speaker.as_str().unwrap()];
        assert!(note.as_str().is_some_and(|s| !s.trim().is_empty()));
        let graph = build_prompt(
            catalog,
            speech,
            "Please read this aloud.",
            &[],
            &json!({"speaker": speaker}),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(&graph["3"]["inputs"]["speaker"], speaker);
    }
}

#[test]
fn studio_speech_binds_recordings_and_descriptions_directly_to_audio_nodes() {
    let catalog = catalog();
    let words = "Please read the new lines with this voice.";
    let audio = ["studio/reference.wav".to_owned()];
    let paths = HashMap::new();
    for (name, family) in [("qwen3-tts", "Qwen"), ("voxcpm2", "Vox")] {
        let clone = catalog.template(&format!("vc/{name}")).unwrap();
        for transcript in ["", "This is the original recording."] {
            let params = json!({"reference_text": transcript, "seed": 17});
            let graph = build_prompt(catalog, clone, words, &audio, &params, &paths).unwrap();
            assert_eq!(graph["3"]["class_type"], format!("Studio{family}Clone"));
            assert_eq!(graph["3"]["inputs"]["text"], words);
            assert_eq!(graph["3"]["inputs"]["seed"], 17);
            assert_eq!(graph["3"]["inputs"]["reference_text"], transcript);
            assert_eq!(graph["3"]["inputs"]["reference_audio"], json!(["1", 0]));
            assert_eq!(graph["5"]["inputs"]["audio"], json!(["3", 0]));
        }
        let design = catalog.template(&format!("vd/{name}")).unwrap();
        let params = json!({"voice_description": "A calm voice with a slightly lower pitch."});
        if family == "Qwen" {
            assert!(build_prompt(catalog, design, "Short", &[], &params, &paths).is_err());
        }
        let graph = build_prompt(catalog, design, words, &[], &params, &paths).unwrap();
        assert_eq!(graph["3"]["class_type"], format!("Studio{family}Design"));
        assert_eq!(graph["3"]["inputs"]["text"], words);
        assert_eq!(
            graph["3"]["inputs"]["voice_description"],
            params["voice_description"]
        );
        assert_eq!(graph["5"]["inputs"]["audio"], json!(["3", 0]));
    }
}

#[test]
fn breeze_uses_one_package_for_reading_cloning_direction_and_design() {
    let catalog = catalog();
    let paths = HashMap::new();
    let text = "(sigh) The last train has left.";
    let line = "This is the reference.";
    let style = "A quiet, thoughtful tone.";
    for (mode, node, params) in [
        ("tts", "StudioBreezeTTS", json!({})),
        (
            "vd",
            "StudioBreezeDesign",
            json!({"voice_description":style}),
        ),
        ("vc", "StudioBreezeClone", json!({"reference_text":line})),
        (
            "vc",
            "StudioBreezeClone",
            json!({"reference_text":line,"voice_description":style}),
        ),
    ] {
        let template = catalog.template(&format!("{mode}/breeze-tts-2")).unwrap();
        let workflow = catalog
            .workflow(template, "standard", &paths, &HashMap::new())
            .unwrap();
        assert_eq!(workflow["model_parameters"], "3.5B");
        let audio = if mode == "vc" {
            vec!["reference.wav".into()]
        } else {
            vec![]
        };
        let graph = build_prompt(catalog, template, text, &audio, &params, &paths).unwrap();
        assert_eq!(graph["3"]["class_type"], node);
        let inputs = &graph["3"]["inputs"];
        assert_eq!(inputs["model"], "Breeze-TTS-2");
        assert_eq!(inputs["text"], text);
        if mode != "tts" {
            assert!(build_prompt(catalog, template, text, &audio, &json!({}), &paths).is_err());
            assert_eq!(
                inputs["voice_description"],
                params["voice_description"].as_str().unwrap_or("")
            );
        }
        if mode == "vc" {
            assert_eq!(inputs["reference_text"], line);
            assert_eq!(inputs["reference_audio"], json!(["1", 0]));
        }
        assert!(check_prompt(&graph, &catalog.signatures, &catalog.model_inputs).is_empty());
    }
}

#[test]
fn qwen_speech_sizes_resolve_their_own_nodes_packages_and_settings() {
    let catalog = catalog();
    let prompt = "The morning train leaves in five minutes.";
    for (mode, model, names, params) in [
        ("tts", "CustomVoice", vec![], json!({"speaker":"Ryan"})),
        (
            "vc",
            "Base",
            vec!["reference.wav".to_owned()],
            json!({"reference_text":"The train is here."}),
        ),
    ] {
        let template = catalog.template(&format!("{mode}/qwen3-tts")).unwrap();
        let key = format!("qwen3-tts-{}", model.to_lowercase());
        let standard = catalog
            .workflow(template, "standard", &HashMap::new(), &HashMap::new())
            .unwrap();
        assert_eq!(standard["voice_model"]["value"], "1.7b");
        assert_eq!(standard["model_parameters"], "1.7B");
        assert_eq!(
            standard["voice_model"]["options"].as_array().unwrap().len(),
            2
        );
        let paths = HashMap::from([(key, "0.6b".to_owned())]);
        assert_eq!(catalog.validate_paths(&paths).unwrap(), paths);
        let small = catalog
            .workflow(template, "standard", &paths, &HashMap::new())
            .unwrap();
        let folder = format!("qwen3_tts/Qwen3-TTS-12Hz-0.6B-{model}");
        assert_eq!(small["model_parameters"], "0.6B");
        let voice = &small["voice_model"];
        let option = voice["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["value"] == voice["value"])
            .unwrap();
        assert_eq!(option["directory"], folder);
        assert_eq!(option["policy_ids"][0], "apache-2.0");
        assert_eq!(small["estimated_vram_gib"]["conservative"], 5);
        let graph = build_prompt(catalog, template, prompt, &names, &params, &paths).unwrap();
        let inputs = &graph["3"]["inputs"];
        assert_eq!(inputs["model"], folder);
        assert_eq!(inputs["text"], prompt);
        assert!(check_prompt(&graph, &catalog.signatures, &catalog.model_inputs).is_empty());
        if mode == "tts" {
            assert_eq!(inputs["speaker"], "Ryan");
            assert_eq!(inputs["voice_description"], "");
            let style = json!({"voice_description":"Read slowly."});
            assert!(build_prompt(catalog, template, prompt, &names, &style, &paths).is_err());
            let full =
                build_prompt(catalog, template, prompt, &names, &style, &HashMap::new()).unwrap();
            assert_eq!(
                full["3"]["inputs"]["voice_description"],
                style["voice_description"]
            );
        } else {
            assert_eq!(inputs["reference_text"], params["reference_text"]);
            assert_eq!(inputs["reference_audio"], json!(["1", 0]));
        }
    }
    let unsupported = HashMap::from([("qwen3-tts-voicedesign".into(), "0.6b".into())]);
    assert!(catalog.validate_paths(&unsupported).is_err());
}

#[test]
fn vram_tracks_weight_size_even_when_the_text_encoder_is_larger() {
    let catalog = catalog();
    let estimate = |id: &str| {
        let t = catalog.template(id).unwrap();
        catalog
            .workflow(t, "standard", &Default::default(), &Default::default())
            .unwrap()["estimated_vram_gib"]["conservative"]
            .as_f64()
            .unwrap()
    };
    let q4 = estimate("t2i/qwen-image-2.1@nvfp4");
    let bf16 = estimate("t2i/qwen-image-2.1@bf16");
    assert!(q4 < estimate("t2i/qwen-image-2.1") && estimate("t2i/qwen-image-2.1") < bf16);

    let pair = catalog.template("i2v/wan2.2-first-last").unwrap();
    let bytes = |id: &str| catalog.files[id]["size_bytes"].as_u64().unwrap();
    let ids = pair.catalog["weight_ids"].as_array().unwrap();
    let first = ids[0].as_str().unwrap();
    let second = ids[1].as_str().unwrap();
    let other: u64 = pair
        .files
        .iter()
        .filter(|id| *id != first && *id != second)
        .map(|id| bytes(id))
        .sum();
    assert_eq!(
        estimate("i2v/wan2.2-first-last"),
        (((other + bytes(first).max(bytes(second))) as f64 / (1u64 << 30) as f64 + 4.0) * 10.0)
            .ceil()
            / 10.0
    );
}

#[test]
fn video_precision_selects_the_weights_and_loader_for_each_pass() {
    let catalog = catalog();
    let bind = |id: &str, inputs: &[String]| {
        let template = catalog.template(id).unwrap();
        let w = catalog
            .workflow(
                template,
                "standard",
                &Default::default(),
                &Default::default(),
            )
            .unwrap();
        let paths = w["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["id"].as_str().unwrap().to_owned(),
                    f["path"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        let graph = build_prompt(
            catalog,
            template,
            "The sea at dawn",
            inputs,
            &json!({}),
            &paths,
        )
        .unwrap();
        (w, graph)
    };
    let (original, _) = bind("t2v/wan2.2", &[]);
    let (small, graph) = bind("t2v/wan2.2@q4_k_m", &[]);
    assert!(
        small["estimated_vram_gib"]["conservative"]
            .as_f64()
            .unwrap()
            < original["estimated_vram_gib"]["conservative"]
                .as_f64()
                .unwrap()
    );
    assert_eq!(graph["3"]["class_type"], "UnetLoaderGGUF");
    assert_eq!(
        graph["3"]["inputs"],
        json!({"unet_name":"Wan2.2-TI2V-5B-Q4_K_M.gguf"})
    );
    let (w, graph) = bind(
        "i2v/wan2.2-first-last@f16",
        &["a.png".into(), "b.png".into()],
    );
    assert_eq!(w["operation"], "first_last_frame");
    let unets: Vec<_> = graph
        .as_object()
        .unwrap()
        .values()
        .filter(|n| n["class_type"] == "UNETLoader")
        .collect();
    assert_eq!(unets.len(), 2);
    assert!(unets.iter().all(|n| {
        n["inputs"]["unet_name"]
            .as_str()
            .unwrap()
            .ends_with("_fp16.safetensors")
    }));
}

#[test]
fn image_workflows_match_their_weight_precision_and_loader() {
    let catalog = catalog();
    for t in catalog
        .templates
        .iter()
        .filter(|t| t.catalog["kind"] == "image")
    {
        let w = catalog
            .workflow(t, "standard", &Default::default(), &Default::default())
            .unwrap();
        let base = catalog
            .template(w["base_workflow_id"].as_str().unwrap())
            .unwrap();
        for key in ["family_name", "model_name", "model_parameters"] {
            assert_eq!(w[key], base.catalog[key], "{}", w["id"]);
        }
        assert!(
            w["documentation"]
                .as_str()
                .unwrap()
                .starts_with("https://docs.comfy.org/zh/tutorials/")
        );
        for model in w["optional_models"].as_array().unwrap() {
            for name in model["recommendations"].as_array().unwrap() {
                assert!(
                    model["sizes"][name.as_str().unwrap()]
                        .as_u64()
                        .is_some_and(|n| n > 0),
                    "{name}"
                );
            }
        }
        let file = &w["files"][0];
        let gguf = file["path"].as_str().unwrap().ends_with(".gguf");
        assert_eq!(w["weight_ids"], json!([file["id"]]));
        if w["component_precisions"] == true {
            assert_eq!(w["precision"], file["precision"]);
        } else {
            assert_eq!(gguf, w["precision"].as_str().unwrap().starts_with("GGUF "));
        }
        assert_eq!(gguf, w["required_plugin"].is_string());
        let loader = t
            .graph
            .as_object()
            .unwrap()
            .values()
            .find(|node| node["inputs"]["unet_name"] == file["path"])
            .unwrap();
        if gguf {
            assert_eq!(loader["class_type"], "UnetLoaderGGUF");
            assert_eq!(loader["inputs"], json!({"unet_name": file["path"]}));
            assert!(
                download(t, &t.files[0], "standard", &Default::default())["download_urls"][0]["url"]
                    .as_str()
                    .unwrap()
                    .ends_with(".gguf")
            );
        } else {
            assert_eq!(loader["class_type"], "UNETLoader");
            assert!(loader["inputs"]["weight_dtype"].is_string());
        }
    }
}

#[test]
fn minimax_h3_reference_workflows_bind_mixed_media_and_complete_prompt_tags() {
    let c = catalog();
    for id in [
        "r2v/minimax-h3",
        "r2v/minimax-h3-33b",
        "r2v/minimax-h3-fast@w4a8",
    ] {
        let t = c.template(id).unwrap();
        assert_eq!(
            t.catalog["reference_limits"],
            json!({"image":9,"video":3,"audio":3})
        );
        let paths = default_paths(t);
        let names = [
            "person.png",
            "pose.mp4",
            "partner.jpg",
            "shutter.wav",
            "room.png",
        ]
        .map(String::from);
        let graph = build_prompt(
            c,
            t,
            "Pose @image1 and @image2 in @image3, following @video1.\nUse @audio1 only.",
            &names,
            &json!({}),
            &paths,
        )
        .unwrap();
        assert_eq!(
            graph["138"]["inputs"]["value"],
            "Pose <Picture 1> and <Picture 2> in <Picture 3>, following <Video 1>.\nUse <Audio 1> only."
        );
        let sockets = &graph["136"]["inputs"];
        for (index, file) in ["person.png", "partner.jpg", "room.png"].iter().enumerate() {
            let source = sockets[format!("ref_images.ref_image_{index}")][0]
                .as_str()
                .unwrap();
            assert_eq!(graph[source]["inputs"]["image"], *file);
        }
        let frames = sockets["ref_videos.ref_video_0"][0].as_str().unwrap();
        assert_eq!(graph[frames]["class_type"], "GetVideoComponents");
        let slice = graph[frames]["inputs"]["video"][0].as_str().unwrap();
        let video = graph[slice]["inputs"]["video"][0].as_str().unwrap();
        assert_eq!(graph[video]["inputs"]["file"], "pose.mp4");
        let audio = sockets["ref_audios.ref_audio_0"][0].as_str().unwrap();
        assert_eq!(graph[audio]["inputs"]["audio"], "shutter.wav");
    }
}

#[test]
fn gguf_image_conditioning_keeps_style_and_series_specific_reference_labels() {
    let c = catalog();
    for (mode, series, precision, expected) in [
        ("i2i", "qwen-image-2.1", "q4_k_m", "<image1>"),
        ("i2i", "minimax-h3-image", "ad-q2_k", "<Picture 1>"),
        ("r2i", "flux-3-image-klein-5.6b", "q4_k_m", "<ref_image_0>"),
    ] {
        let t = c.template(&format!("{mode}/{series}@{precision}")).unwrap();
        let mut paths = default_paths(t);
        paths.insert(format!("{series}-style"), "style.safetensors".into());
        let graph = build_prompt(
            c,
            t,
            "Edit @image1",
            &["source.png".into()],
            &json!({}),
            &paths,
        )
        .unwrap();
        assert!(graph.to_string().contains(&format!("Edit {expected}")));
        let source = graph["style_lora"]["inputs"]["model"][0].as_str().unwrap();
        assert_eq!(graph[source]["class_type"], "UnetLoaderGGUF");
        assert_eq!(
            graph["style_lora"]["inputs"]["lora_name"],
            "style.safetensors"
        );
    }
}

#[test]
fn source_preferences_and_engine_choices_follow_the_workflow_record() {
    let c = catalog();
    let t = c.template("t2i/minimax-h3-image@bf16").unwrap();
    let id = t
        .files
        .iter()
        .find(|id| c.files[*id]["directory"] == "text_encoders")
        .unwrap();
    let encoder = download(t, id, "standard", &Default::default());
    let urls = encoder["download_urls"].as_array().unwrap();
    assert_eq!(urls[0]["project"], "huggingface:Comfy-Org/MiniMax-H3-Image");
    assert_eq!(urls[1]["project"], "huggingface:Comfy-Org/MiniMax-H3");
    assert_eq!(urls[2]["project"], "modelscope:Comfy-Org/MiniMax-H3-Image");
    assert!(encoder["public_path"].is_null());
    assert_eq!(
        urls[0]["sha256"],
        c.files[encoder["id"].as_str().unwrap()]["sources"][1]["sha256"]
    );

    let voice = c.template("tts/voxcpm2").unwrap();
    let full = HashMap::from([("voxcpm-model".into(), "full".into())]);
    let graph = build_prompt(c, voice, "Read this aloud.", &[], &json!({}), &full).unwrap();
    assert_eq!(graph["3"]["inputs"]["model"], "VoxCPM2");
}

#[test]
fn component_choices_resolve_their_files_and_loaders_independently() {
    let c = catalog();
    for t in c.templates.iter().filter(|t| {
        t.catalog["component_precisions"] == true
            && t.catalog["spec_id"] == t.catalog["default_spec"]
    }) {
        let prompt = "Describe the subject moving through the scene.";
        let names = t.catalog["input_slots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                format!(
                    "sample.{}",
                    match s["kind"].as_str().unwrap() {
                        "image" => "png",
                        "video" => "mp4",
                        _ => "wav",
                    }
                )
            })
            .collect::<Vec<_>>();
        let mut params = json!({});
        for key in t.catalog["required_parameters"].as_array().unwrap() {
            params[key.as_str().unwrap()] = "backpack".into();
        }
        for (slot, variants) in &t.component_variants {
            let mut bits = HashSet::new();
            for id in variants {
                let file = &c.files[id];
                let bit = file["bit"].as_u64().unwrap();
                let additional = t.additional_files.contains(id);
                if additional {
                    assert_eq!(file["format"], "gguf");
                    assert!((2..=8).contains(&bit));
                } else {
                    assert!(matches!(bit, 32 | 16 | 8 | 4 | 2));
                    assert!(file["spec"] == "nvfp4" || bits.insert(bit));
                }
                let path = format!("installed/{}", file["name"].as_str().unwrap());
                let overrides = HashMap::from([(slot.clone(), path.clone())]);
                let w = c
                    .workflow(t, "standard", &overrides, &Default::default())
                    .unwrap();
                let rows = w["files"].as_array().unwrap();
                let row = rows.iter().find(|r| r["id"] == *slot).unwrap();
                assert_eq!(row["precision"], file["precision"]);
                assert_eq!(row["bits"][&path], bit);
                assert_eq!(row["sizes"][&path], file["size_bytes"]);
                assert_eq!(
                    row["additional_paths"]
                        .as_array()
                        .is_some_and(|v| v.contains(&json!(path))),
                    additional,
                );
                let selected = download(t, slot, "standard", &overrides);
                assert_eq!(selected["id"], *slot);
                assert_eq!(selected["path"], path);
                assert!(selected["download_urls"][0]["url"].is_string());
                assert_eq!(
                    row["recommendations"].as_array().unwrap().len(),
                    variants.len()
                );
                let paths = rows
                    .iter()
                    .map(|f| {
                        (
                            f["id"].as_str().unwrap().into(),
                            f["path"].as_str().unwrap().into(),
                        )
                    })
                    .collect();
                let graph = build_prompt(c, t, prompt, &names, &params, &paths).unwrap();
                assert!(check_prompt(&graph, &c.signatures, &c.model_inputs).is_empty());
                for (node, field, _) in t.bindings.iter().filter(|(_, _, id)| id == slot) {
                    assert_eq!(graph[node]["inputs"][field], path);
                    if file["format"] == "gguf" {
                        assert_eq!(row["plugins"][&path], "comfyui-gguf-reboot");
                        assert_eq!(
                            graph[node]["class_type"],
                            format!("{}GGUF", t.graph[node]["class_type"].as_str().unwrap())
                        );
                        assert_eq!(
                            graph[node]["inputs"]["type"],
                            t.graph[node]["inputs"]["type"]
                        );
                        assert!(graph[node]["inputs"].get("device").is_none());
                    } else {
                        assert_eq!(graph[node]["class_type"], t.graph[node]["class_type"]);
                    }
                }
                let projector = rows.iter().find(|r| r["companion_of"] == *slot);
                let expected_projector = match (file["format"].as_str(), file["component"].as_str())
                {
                    (Some("gguf"), Some("text_encoders:qwen3vl-minimax-h3:32b")) => {
                        let name = "Qwen3-VL-32B-Instruct-MiniMax-H3-L0-49-mmproj-BF16.gguf";
                        Some((name, name))
                    }
                    (Some("gguf"), Some("text_encoders:qwen3vl:4b")) => {
                        Some(("mmproj-Qwen3-VL-4B-Instruct-BF16.gguf", "mmproj-BF16.gguf"))
                    }
                    (Some("gguf"), Some("text_encoders:qwen3vl:8b")) => {
                        Some(("mmproj-Qwen3-VL-8B-Instruct-BF16.gguf", "mmproj-BF16.gguf"))
                    }
                    (Some("gguf"), Some("text_encoders:qwen2.5-vl:7b")) => Some((
                        "mmproj-Qwen2.5-VL-7B-Instruct-BF16.gguf",
                        "mmproj-BF16.gguf",
                    )),
                    (Some("gguf"), Some("text_encoders:qwen3.5:9b")) => {
                        Some(("mmproj-Qwen3.5-9B-BF16.gguf", "mmproj-BF16.gguf"))
                    }
                    (Some("gguf"), Some("text_encoders:qwen3.5:2b")) => {
                        Some(("mmproj-Qwen3.5-2B-BF16.gguf", "mmproj-BF16.gguf"))
                    }
                    _ => None,
                };
                if let Some((name, source)) = expected_projector {
                    let projector = projector.unwrap();
                    assert_eq!(projector["path"], format!("installed/{name}"));
                    let id = projector["id"].as_str().unwrap();
                    let projector = download(t, id, "standard", &paths);
                    assert!(
                        projector["download_urls"][0]["url"]
                            .as_str()
                            .unwrap()
                            .ends_with(source)
                    );
                } else {
                    assert!(projector.is_none());
                }
            }
        }
    }
}

#[test]
fn music_releases_select_their_planner_sampler_and_weights() {
    let c = catalog();
    for (release, size, file, planner, steps, cfg) in [
        (
            "ace-step-1.5-split@nvfp4",
            "2B",
            "acestep_v1.5_2b_turbo_nvfp4.safetensors",
            "1.7b",
            8,
            1,
        ),
        (
            "ace-step-1.5-split-4b@int8_convrot",
            "4B",
            "acestep_v1.5_xl_turbo_int8_convrot.safetensors",
            "4b",
            8,
            1,
        ),
        (
            "ace-step-1.5-base",
            "2B",
            "acestep_v1.5_base.safetensors",
            "1.7b",
            50,
            6,
        ),
        (
            "ace-step-1.5-base-4b@nvfp4",
            "4B",
            "acestep_v1.5_xl_base_nvfp4.safetensors",
            "4b",
            50,
            6,
        ),
        (
            "ace-step-1.5-sft-4b@nvfp4",
            "4B",
            "acestep_v1.5_xl_sft_nvfp4.safetensors",
            "4b",
            50,
            7,
        ),
    ] {
        let t = c.template(&format!("t2m/{release}")).unwrap();
        assert_eq!(t.catalog["model_parameters"], size);
        assert_eq!(t.graph["104"]["inputs"]["unet_name"], file);
        assert_eq!(
            t.graph["105"]["inputs"]["clip_name1"],
            "qwen_0.6b_ace15.safetensors"
        );
        assert_eq!(
            t.graph["105"]["inputs"]["clip_name2"],
            format!("qwen_{planner}_ace15.safetensors")
        );
        assert_eq!(t.graph["3"]["inputs"]["steps"], steps);
        assert_eq!(t.graph["3"]["inputs"]["cfg"], cfg);
    }
    let small_base = c
        .template("t2m/stable-audio-3-small-music-base@bf16")
        .unwrap();
    assert_eq!(
        small_base.graph["25"]["inputs"]["ckpt_name"],
        "stable_audio_3_small_music_base_bf16.safetensors"
    );
    assert_eq!(small_base.graph["3"]["inputs"]["steps"], 50);
    assert_eq!(small_base.catalog["limits"]["duration"]["max"], 120);
    let mini = c.template("t2m/minimax-music-3@q2_k").unwrap();
    assert_eq!(mini.catalog["model_parameters"], "2.46B");
    assert_eq!(mini.graph["6"]["class_type"], "UnetLoaderGGUF");
    let cover = c.template("t2m/yue2-cover").unwrap();
    assert_eq!(
        cover.component_variants["audio_encoders:sheetsage2:bf16"],
        [
            "audio_encoders:sheetsage2:fp32",
            "audio_encoders:sheetsage2:bf16"
        ]
    );
}

#[test]
fn minimax_video_parameters_select_the_matching_weights_and_components() {
    let c = catalog();
    for (base, reference) in [
        ("t2v/minimax-h3", false),
        ("i2v/minimax-h3", false),
        ("i2v/minimax-h3-first-last", false),
        ("i2v/minimax-h3-multiframe", true),
        ("r2v/minimax-h3", true),
    ] {
        for (id, parameters, specs) in [
            (
                base.to_owned(),
                "20B",
                vec![
                    "bf16",
                    "int8_convrot",
                    "nvfp4",
                    "w4a8",
                    if reference { "q2_k" } else { "ud-q2_k_xl" },
                ],
            ),
            (
                format!("{base}-33b"),
                "33B",
                if reference {
                    vec!["bf16", "int8_convrot", "nvfp4", "q4_k_m"]
                } else {
                    vec!["bf16", "int8_convrot", "q4_k_m"]
                },
            ),
        ] {
            let t = c.template(&id).unwrap();
            assert_eq!(t.catalog["model_parameters"], parameters);
            assert_eq!(t.catalog["spec_id"], "int8_convrot");
            let choices: Vec<_> = c
                .templates
                .iter()
                .filter(|t| {
                    t.catalog["base_workflow_id"] == id && t.catalog["additional_weight"] != true
                })
                .map(|t| t.catalog["spec_id"].as_str().unwrap())
                .collect();
            assert_eq!(choices, specs);
            for spec in specs {
                let t = c.template(&format!("{id}@{spec}")).unwrap();
                let main = &c.files[t.catalog["weight_ids"][0].as_str().unwrap()];
                if spec == "nvfp4" {
                    assert!(t.catalog.get("preferred_for_bit").is_none());
                } else {
                    assert_eq!(t.catalog["preferred_for_bit"], main["bit"]);
                }
                let component = main["component"].as_str().unwrap();
                assert_eq!(component.contains("ref2va"), reference);
                assert_eq!(component.contains("pruned"), parameters == "20B");
                for (slot, expected) in [
                    (
                        "text_encoders:qwen3vl-minimax-h3:32b:nvfp4",
                        vec![
                            "bf16",
                            "int8_convrot",
                            "nvfp4",
                            "int4_convrot",
                            "ud-q2_k_xl",
                        ],
                    ),
                    (
                        "vae:minimax-h3-video-vae:int8_convrot",
                        vec!["fp32", "f16", "int8_convrot"],
                    ),
                    ("vae:minimax-h3-audio-vae:fp32", vec!["fp32"]),
                ] {
                    let actual: Vec<_> = t.component_variants[slot]
                        .iter()
                        .filter(|fid| !t.additional_files.contains(*fid))
                        .map(|fid| c.files[fid]["spec"].as_str().unwrap())
                        .collect();
                    assert_eq!(actual, expected);
                }
            }
        }
    }
    for base in [
        "t2v/minimax-h3-fast",
        "i2v/minimax-h3-fast",
        "i2v/minimax-h3-fast-first-last",
        "r2v/minimax-h3-fast",
    ] {
        let fourth = if base.starts_with("r2v") {
            "w4a8"
        } else {
            "q4_k_m"
        };
        for spec in ["bf16", "int8_convrot", "nvfp4", fourth] {
            let t = c.template(&format!("{base}@{spec}")).unwrap();
            assert_eq!(t.catalog["model_parameters"], "22B");
            assert_eq!(t.catalog["component_precisions"], true);
        }
    }
}

#[test]
fn reboot_weights_keep_defaults_and_resolve_distinct_gguf_sources() {
    let catalog = catalog();
    for id in [
        "t2i/flux-2-klein-9b@q4_cr",
        "t2i/flux-3-image-klein-5.6b@q4_cr_l",
        "t2i/krea-2-turbo@q5_1",
        "t2i/moss-image-sft@q4_cr_l",
        "t2i/qwen-image-2.1@ud-q3_k_xl",
        "t2v/ltx-2.5@q8_cr",
        "t2v/minimax-h3@u16g",
        "r2v/minimax-h3@q6_k",
        "t2m/minimax-music-3@q8_cr",
    ] {
        let t = catalog.template(id).unwrap();
        let w = &t.catalog;
        assert_eq!(w["required_plugin"], "comfyui-gguf-reboot", "{id}");
        assert_eq!(w["additional_weight"], true, "{id}");
        assert!(w["preferred_for_bit"].is_null());
        let base = catalog
            .template(w["base_workflow_id"].as_str().unwrap())
            .unwrap();
        assert_eq!(base.catalog["spec_id"], w["default_spec"]);
        assert_ne!(w["spec_id"], w["default_spec"]);
        let file = download(t, &t.files[0], "autodl-container", &Default::default());
        assert_eq!(file["format"], "gguf");
        assert_eq!(
            file["download_urls"][0]["sha256"].as_str().unwrap().len(),
            64
        );
        if id == "r2v/minimax-h3@q6_k" {
            assert_eq!(file["filename"], "MiniMax-H3-Ref2VA-Pruned-Q6_K.gguf");
            assert!(
                file["public_path"]
                    .as_str()
                    .unwrap()
                    .ends_with(file["filename"].as_str().unwrap())
            );
        }
    }
    for spec in ["q4_0", "q5_0"] {
        let name = |size: &str| {
            let t = catalog
                .template(&format!("r2v/minimax-h3{size}@{spec}"))
                .unwrap();
            let id = t.catalog["weight_ids"][0].as_str().unwrap();
            catalog.files[id]["name"].as_str().unwrap().to_lowercase()
        };
        assert_ne!(name(""), name("-33b"));
    }
}

#[test]
fn model_menus_keep_one_recommendation_per_supported_bit_plus_nvfp4() {
    let c = catalog();
    for (base, expected) in [
        (
            "t2i/qwen-image-2.1",
            vec!["bf16", "int8_convrot", "nvfp4", "q4_k_m", "q2_k"],
        ),
        (
            "t2i/minimax-h3-image",
            vec!["bf16", "int8_convrot", "nvfp4", "w4a8", "ad-q2_k"],
        ),
        (
            "t2i/flux-2-klein-9b",
            vec!["bf16", "int8_convrot", "nvfp4", "q4_k_m", "q2_k"],
        ),
    ] {
        let keys: Vec<_> = c
            .templates
            .iter()
            .filter(|t| {
                t.catalog["base_workflow_id"] == base && t.catalog["additional_weight"] != true
            })
            .map(|t| t.catalog["spec_id"].as_str().unwrap())
            .collect();
        assert_eq!(keys, expected);
        assert_eq!(c.template(base).unwrap().catalog["spec_id"], "int8_convrot");
    }
    for mode in ["t2i", "r2i"] {
        for (model, encoder_specs) in [
            (
                "flux-2-klein-4b",
                vec!["bf16", "int8_convrot", "nvfp4", "ud-q4_k_xl", "ud-q2_k_xl"],
            ),
            (
                "flux-2-klein-9b",
                vec!["bf16", "int8_convrot", "nvfp4", "ud-q4_k_xl", "ud-q2_k_xl"],
            ),
            (
                "flux-3-image-klein-5.6b",
                vec!["bf16", "int8_convrot", "nvfp4", "w4a8", "ud-q2_k_xl"],
            ),
            (
                "krea-2-turbo",
                vec!["bf16", "int8_convrot", "nvfp4", "w4a8", "ud-q2_k_xl"],
            ),
        ] {
            let base = format!("{mode}/{model}");
            let keys: Vec<_> = c
                .templates
                .iter()
                .filter(|t| {
                    t.catalog["base_workflow_id"] == base && t.catalog["additional_weight"] != true
                })
                .map(|t| t.catalog["spec_id"].as_str().unwrap())
                .collect();
            assert_eq!(keys, ["bf16", "int8_convrot", "nvfp4", "q4_k_m", "q2_k"]);
            let t = c.template(&base).unwrap();
            let (_, variants) = t
                .component_variants
                .iter()
                .find(|(slot, _)| slot.starts_with("text_encoders:"))
                .unwrap();
            let keys: Vec<_> = variants
                .iter()
                .filter(|id| !t.additional_files.contains(*id))
                .map(|id| c.files[id]["spec"].as_str().unwrap())
                .collect();
            assert_eq!(keys, encoder_specs);
            if model == "krea-2-turbo" {
                let addon = t
                    .options
                    .iter()
                    .find(|option| option["id"] == "krea-prompt-enhancer")
                    .unwrap();
                let keys: Vec<_> = addon["files"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|id| c.files[id.as_str().unwrap()]["spec"].as_str().unwrap())
                    .collect();
                assert_eq!(keys, ["bf16", "int8_convrot", "nvfp4", "w4a8"]);
            }
        }
    }
}

#[test]
fn video_weight_layouts_match_the_selected_parameter_count_and_precision() {
    let catalog = catalog();
    for t in catalog.templates.iter().filter(|t| {
        matches!(t.catalog["family_name"].as_str(), Some("LTX" | "Hunyuan"))
            || matches!(
                t.catalog["series_id"].as_str(),
                Some("pika-h3-flex" | "bernini-r")
            )
    }) {
        let w = &t.catalog;
        assert_eq!(w["component_precisions"], true);
        assert!(!w["model_parameters"].as_str().unwrap().is_empty());
        assert!(
            t.component_variants
                .keys()
                .any(|s| s.starts_with("text_encoders:"))
        );
        match w["family_name"].as_str().unwrap() {
            "LTX" if w["series_id"] == "ltx-2.3" => {
                let main = w["weight_ids"][0].as_str().unwrap();
                let split = main.starts_with("diffusion_models:");
                let nodes = t.graph.as_object().unwrap();
                for loader in [
                    "CheckpointLoaderSimple",
                    "LTXVAudioVAELoader",
                    "LTXAVTextEncoderLoader",
                ] {
                    // The tracker has an independent checkpoint even when the LTX weights are split.
                    let tracker = usize::from(
                        t.spec["tracked_fill"] == true && loader == "CheckpointLoaderSimple",
                    );
                    assert_eq!(
                        nodes.values().filter(|n| n["class_type"] == loader).count(),
                        usize::from(!split) + tracker,
                        "{}",
                        w["id"]
                    );
                }
                let codecs = t.files.iter().filter(|f| f.starts_with("vae:")).count();
                assert_eq!(codecs, if split { 2 } else { 0 });
                assert_eq!(
                    nodes.values().any(|n| n["class_type"] == "DualCLIPLoader"
                        && n["inputs"]["type"] == "ltxv"
                        && n["inputs"]["clip_name2"]
                            .as_str()
                            .unwrap()
                            .contains("_embeddings_connectors")),
                    split
                );
            }
            _ if w["series_id"] == "pika-h3-flex" => {
                assert_eq!(w["family_name"], "MiniMax");
                assert_eq!(w["model_name"], "Pika H3 Flex");
                let main = w["weight_ids"][0].as_str().unwrap();
                assert_eq!(main.contains("pruned"), w["model_parameters"] == "20B");
                let task = if w["mode"] == "r2v" {
                    "ref2va"
                } else {
                    "fl2va"
                };
                assert!(main.contains(task));
                assert!(
                    t.files
                        .iter()
                        .any(|f| f.starts_with(&format!("loras:pika-h3-flex-{task}")))
                );
            }
            _ if w["series_id"] == "bernini-r" => {
                let paired = w["model_parameters"] == "14B";
                assert_eq!(
                    w["weight_ids"].as_array().unwrap().len(),
                    if paired { 2 } else { 1 }
                );
                assert_eq!(t.files.iter().any(|f| f.starts_with("loras:")), paired);
                assert_eq!(t.graph.get("277").is_some(), paired);
                if !paired {
                    assert_eq!(t.graph["273"]["inputs"]["samples"], json!(["275", 0]));
                    assert_eq!(t.graph["275"]["inputs"]["sigmas"], json!(["276", 0]));
                }
            }
            "Hunyuan" => assert_eq!(w["model_parameters"], "8.3B"),
            _ => {}
        }
    }
    for id in [
        "t2v/ltx-2.3@q2_k",
        "i2v/ltx-2.3-first-last@nvfp4",
        "v2v/ltx-2.5-upscale@ud-q2_k_xl",
        "r2v/pika-h3-flex-33b@nvfp4",
        "i2v/hunyuan-video-1.5@nvfp4",
        "v2v/bernini-r@q2_k",
        "t2v/bernini-r-1.3b@f16",
    ] {
        assert!(catalog.template(id).is_ok(), "{id}");
    }
}

#[test]
fn ltx_render_options_select_only_the_stages_and_models_they_use() {
    let catalog = catalog();
    for mode in ["t2v", "i2v"] {
        for (suffix, stages, fps) in [
            ("", 1, 24),
            ("-standard", 2, 24),
            ("-dfr-24", 2, 24),
            ("-dfr", 3, 48),
        ] {
            let template = catalog
                .template(&format!("{mode}/ltx-2.5{suffix}"))
                .unwrap();
            let w = &template.catalog;
            assert_eq!(w["model_name"], "LTX-2.5");
            assert_eq!(w["multishot"], true);
            assert_eq!(w["output_fps"], fps);
            let paths = default_paths(template);
            let images = if mode == "i2v" {
                vec!["frame.png".to_owned()]
            } else {
                vec![]
            };
            let graph = build_prompt(
                catalog,
                template,
                "A wide shot. Cut to a close-up.",
                &images,
                &json!({"duration":7,"seed":23}),
                &paths,
            )
            .unwrap();
            let nodes = graph.as_object().unwrap();
            assert_eq!(
                nodes
                    .values()
                    .filter(|n| n["class_type"] == "SamplerCustomAdvanced")
                    .count(),
                stages
            );
            assert!(
                nodes
                    .values()
                    .filter(|n| n["class_type"] == "RandomNoise")
                    .all(|n| n["inputs"]["noise_seed"] == 23)
            );
            assert_eq!(
                template
                    .files
                    .iter()
                    .any(|f| f.contains("temporal-upscaler")),
                fps == 48
            );
            assert_eq!(
                template.files.iter().any(|f| f.contains("pixel-spatial")),
                suffix.starts_with("-dfr")
            );
            if suffix.starts_with("-dfr") {
                assert_eq!(graph["5918"]["inputs"]["value"], 7);
                if mode == "t2v" {
                    // Upsampling drops the mask. Without it, nonzero frames look occupied.
                    assert_eq!(graph["refine_mask"]["class_type"], "LTXVCropGuides");
                    assert_eq!(graph["refine_mask"]["inputs"]["latent"], json!(["5831", 0]));
                    assert_eq!(graph["5840"]["inputs"]["latent"], json!(["refine_mask", 2]));
                }
                let (fps_source, samples) = if fps == 48 {
                    ("5886", "5884")
                } else {
                    ("5917", "5844")
                };
                assert_eq!(graph["5895"]["inputs"]["fps"], json!([fps_source, 0]));
                assert_eq!(graph["5906"]["inputs"]["samples"], json!([samples, 2]));
            } else if suffix == "-standard" {
                assert_eq!(graph["seconds"]["inputs"]["value"], 7);
                assert_eq!(
                    graph["draft_video"]["inputs"]["length"],
                    json!(["source_length", 1])
                );
                assert_eq!(
                    graph["draft_audio"]["inputs"]["frames_number"],
                    json!(["source_length", 1])
                );
                assert_eq!(graph["resolution"]["inputs"]["multiple"], 64);
                assert_eq!(graph["refine_schedule"]["inputs"]["step"], 5);
                assert_eq!(
                    graph["refine"]["inputs"]["sigmas"],
                    json!(["refine_schedule", 1])
                );
                assert_eq!(
                    graph["refine_tracks"]["inputs"]["audio_latent"],
                    json!(["separate", 1])
                );
                assert_eq!(
                    graph["trim_frames"]["inputs"]["length"],
                    json!(["frame_count", 1])
                );
                assert_eq!(
                    graph["video"]["inputs"]["audio"],
                    json!(["decode_audio", 0])
                );
                assert_eq!(
                    graph["prompt"]["inputs"]["text"],
                    "A wide shot. Cut to a close-up."
                );
                if mode == "i2v" {
                    assert_eq!(graph["first_frame"]["inputs"]["image"], "frame.png");
                    for stage in ["draft_anchor", "refine_anchor"] {
                        assert_eq!(graph[stage]["inputs"]["image"], json!(["still", 0]));
                    }
                    assert_eq!(
                        graph["refine_anchor"]["inputs"]["latent"],
                        json!(["enlarge", 0])
                    );
                } else {
                    assert_eq!(
                        graph["refine_tracks"]["inputs"]["video_latent"],
                        json!(["enlarge", 0])
                    );
                }
            } else {
                assert_eq!(graph["seconds"]["inputs"]["value"], 7);
                assert_eq!(
                    graph["12"]["inputs"]["length"],
                    graph["13"]["inputs"]["frames_number"]
                );
            }
        }
    }
}

#[test]
fn ltx_reference_images_and_video_guides_keep_their_roles() {
    let catalog = catalog();
    let build = |id: &str, names: &[String], prompt: &str| {
        let t = catalog.template(id).unwrap();
        let paths = default_paths(t);
        build_prompt(catalog, t, prompt, names, &json!({}), &paths)
    };
    let sheet = "r2v/ltx-2.5-ingredients";
    let images: Vec<_> = (1..=5).map(|n| format!("input{n}.png")).collect();
    for count in 1..=4 {
        let graph = build(sheet, &images[..count], "@image1 walks.").unwrap();
        assert!(check_prompt(&graph, &catalog.signatures, &catalog.model_inputs).is_empty());
        let prompt = graph["7"]["inputs"]["text"].as_str().unwrap();
        assert!(prompt.starts_with("Reference sheet: "));
        assert!(prompt.ends_with("Generated video: Image 1 walks."));
        assert_eq!(
            graph["repeat"]["inputs"]["amount"],
            graph["12"]["inputs"]["length"]
        );
        for (i, name) in images[..count].iter().enumerate() {
            assert_eq!(
                graph[format!("reference_image_{i}")]["inputs"]["image"],
                *name
            );
        }
    }
    assert!(build(sheet, &images, "Five panels").is_err());
    assert!(build(sheet, &images[..2], "@image3 walks.").is_err());
    let graph = build(
        "r2v/ltx-2.5-move",
        &["source.mp4".into(), "subject.png".into()],
        "Dance",
    )
    .unwrap();
    assert_eq!(graph["signal"]["class_type"], "SDPoseDrawKeypoints");
    assert_eq!(graph["start"]["inputs"]["image"], "subject.png");
    assert_eq!(graph["12"]["inputs"]["file"], "source.mp4");
    assert_eq!(graph["38"]["inputs"]["audio"], json!(["sound", 0]));
    assert_eq!(graph["38"]["inputs"]["fps"], json!(["21", 2]));
    assert_eq!(graph["20"]["inputs"]["duration"], 0);
    assert_eq!(graph["73"]["inputs"]["length"], json!(["23", 2]));
    assert_eq!(graph["51"]["inputs"]["latent_idx"], -1);
    assert_eq!(graph["52"]["inputs"]["frame_idx"], 0);
}

#[test]
fn ltx_timed_keyframes_and_edits_bind_active_branches() {
    let c = catalog();
    let build = |id: &str, names: &[String], prompt: &str, settings: serde_json::Value| {
        let t = c.template(id).unwrap();
        let paths = default_paths(t);
        build_prompt(c, t, prompt, names, &settings, &paths)
    };
    for mode in ["t2v", "i2v"] {
        for suffix in ["-dfr", "-dfr-24"] {
            assert_eq!(
                c.template(&format!("{mode}/ltx-2.5{suffix}"))
                    .unwrap()
                    .catalog["quality"],
                "Detailed"
            );
        }
    }
    let images: Vec<_> = (1..=4).map(|n| format!("shot{n}.png")).collect();
    let id = "i2v/ltx-2.5-keyframes";
    for (count, last) in [(2, "19"), (3, "guide_3"), (4, "guide_4")] {
        let g = build(
            id,
            &images[..count],
            "A slow pan.",
            json!({"shot_time_2":0.8}),
        )
        .unwrap();
        assert!(check_prompt(&g, &c.signatures, &c.model_inputs).is_empty());
        assert_eq!(g["20"]["inputs"]["video_latent"], json!([last, 2]));
        assert_eq!(g["21"]["inputs"]["positive"], json!([last, 0]));
        assert_eq!(g["27"]["inputs"]["negative"], json!([last, 1]));
        assert_eq!(g["time_2"]["inputs"]["value"], 0.8);
        assert_eq!(g["19"]["inputs"]["frame_idx"], json!(["frame_2", 1]));
        assert_eq!(g.get("prepare_4").is_some(), count == 4);
    }
    for settings in [
        json!({"shot_time_3":1}),
        json!({"shot_time_4":4}),
        json!({"shot_time_2":0}),
    ] {
        assert!(build(id, &images, "Pan", settings).is_err());
    }
    let clip = ["original.mp4".to_string()];
    for (name, adapter) in [("deblur", "deblur"), ("restore", "restore")] {
        let id = format!("v2v/ltx-2.5-{name}");
        let g = build(&id, &clip, "", json!({})).unwrap();
        assert!(
            g["10"]["inputs"]["lora_name"]
                .as_str()
                .unwrap()
                .contains(adapter)
        );
        assert!(!g["7"]["inputs"]["text"].as_str().unwrap().is_empty());
        assert_eq!(g["38"]["inputs"]["audio"], json!(["14", 1]));
        assert_eq!(g["38"]["inputs"]["fps"], json!(["14", 2]));
        assert_eq!(g["37"]["inputs"]["length"], json!(["16", 2]));
        let described = build(&id, &clip, "A harbor", json!({})).unwrap();
        assert!(
            described["7"]["inputs"]["text"]
                .as_str()
                .unwrap()
                .contains("A harbor")
        );
    }
    for version in ["2.3", "2.5"] {
        for (scene, target, expand) in [("erase", "cone", 10), ("outfit", "jacket", 3)] {
            let id = format!("v2v/ltx-{version}-{scene}");
            let g = if scene == "erase" {
                let graph = build(
                    &id,
                    &clip,
                    "Remove the cone in @video1. Gray paving stones.",
                    json!({}),
                )
                .unwrap();
                assert!(
                    graph["prompt"]["inputs"]["text"]
                        .as_str()
                        .unwrap()
                        .starts_with("Gray paving stones")
                );
                graph
            } else {
                assert!(build(&id, &clip, "A red coat", json!({})).is_err());
                build(&id, &clip, "A red coat", json!({"target":target})).unwrap()
            };
            assert!(check_prompt(&g, &c.signatures, &c.model_inputs).is_empty());
            assert_eq!(g["target"]["inputs"]["text"], target);
            assert_eq!(g["boundary"]["inputs"]["expand"], expand);
            assert_eq!(g["key"]["inputs"]["color"], 0x66ff00);
            assert_eq!(g["track"]["inputs"]["images"], json!(["scale", 0]));
            assert_eq!(g["signal"]["inputs"]["destination"], json!(["scale", 0]));
            assert_eq!(g["padded"]["inputs"]["images.image0"], json!(["signal", 0]));
            assert_eq!(g["guide"]["inputs"]["image"], json!(["padded", 0]));
            assert_eq!(g["trim_frames"]["inputs"]["length"], json!(["size", 2]));
            assert_eq!(g["result"]["inputs"]["audio"], json!(["frames", 1]));
            assert_eq!(g["result"]["inputs"]["fps"], json!(["frames", 2]));
            assert_eq!(g["signal"]["inputs"]["mask"], json!(["boundary", 0]));
            assert_eq!(g["blend"]["inputs"]["mask"], json!(["matte", 0]));
            assert_eq!(g["edit_output"]["inputs"]["image"], json!(["blend", 0]));
            assert!(g.as_object().unwrap().values().any(|n| {
                n["inputs"]["lora_name"]
                    .as_str()
                    .is_some_and(|s| s.contains("in-outpainting"))
            }));
        }
    }
    let g = build(
        "v2v/ltx-2.5-replace",
        &["clip.mp4".into(), "actor.png".into()],
        "A dancer",
        json!({"seed":27,"duration":2.5}),
    )
    .unwrap();
    assert!(check_prompt(&g, &c.signatures, &c.model_inputs).is_empty());
    assert_eq!(g["start"]["inputs"]["image"], "actor.png");
    assert_eq!(g["trim_12"]["inputs"]["duration"], 2.5);
    assert_eq!(g["63"]["inputs"]["noise_seed"], 27);
    assert_eq!(g["repair_sample"]["inputs"]["noise_seed"], 27);
    assert_eq!(g["original_track"]["inputs"]["images"], json!(["11", 0]));
    assert_eq!(g["actor_track"]["inputs"]["images"], json!(["73", 0]));
    assert_eq!(
        g["repair_guide"]["inputs"]["image"],
        json!(["repair_clip", 0])
    );
    assert_eq!(
        g["finish"]["inputs"]["destination"],
        json!(["background", 0])
    );
    assert_eq!(g["38"]["inputs"]["audio"], json!(["21", 1]));
    assert_eq!(g["edit_output"]["inputs"]["image"], json!(["finish", 0]));
    assert_eq!(g["76"]["inputs"]["filename_prefix"], "v2v/ltx-2.5-replace");
    assert!(g.get("sound").is_none());
}

#[test]
fn minimax_edits_use_the_selected_sources_controls_and_sound() {
    let catalog = catalog();
    let build = |id: &str, inputs: &[&str], params| {
        let t = catalog.template(id).unwrap();
        let paths = default_paths(t);
        let names = inputs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let prompt = if t.catalog["operation"] == "erase" {
            "Erase the bag. Restore the sidewalk."
        } else {
            "Walk in the rain"
        };
        build_prompt(catalog, t, prompt, &names, &params, &paths)
    };
    let clip = &["one.mp4"];
    let pair = &["one.mp4", "edited.png"];
    let g = build("v2v/minimax-h3-redraw", clip, json!({"duration": 4.5})).unwrap();
    assert_eq!(g["clip"]["inputs"]["duration"], 4.5);
    assert_eq!(
        g["condition"]["inputs"]["ref_videos.ref_video_0"],
        json!(["clip", 0])
    );
    assert!(
        g["condition"]["inputs"]["prompt"]
            .as_str()
            .unwrap()
            .contains("<Video 1>")
    );
    let g = build("v2v/minimax-h3-erase", clip, json!({"strength":0.7})).unwrap();
    assert_eq!(g["person"]["inputs"]["text"], "bag");
    assert_eq!(g["control"]["inputs"]["strength"], 0.7);
    assert_eq!(g["control"]["inputs"]["mask"], json!(["original_edge", 0]));
    assert_eq!(g["finish"]["inputs"]["images"], json!(["blend", 0]));
    assert!(build("v2v/minimax-h3-erase", clip, json!({"target":" "})).is_err());
    let g = build("r2v/minimax-h3-move", pair, json!({})).unwrap();
    assert_eq!(
        g["control"]["inputs"]["control_video"],
        json!(["signal", 0])
    );
    assert_eq!(g["character"]["inputs"]["image"], "edited.png");
    for mode in ["edit", "swap"] {
        let id = format!("v2v/minimax-h3-{mode}");
        let g = build(&id, pair, json!({"frame_time": 1.5})).unwrap();
        assert_eq!(g["condition"]["inputs"]["frame_time"], 1.5);
        assert_eq!(g["condition"]["inputs"]["mode"], mode);
        assert_eq!(
            g["adapter"]["inputs"]["lora_name"],
            format!("viggle_remake_{mode}_comfyui.safetensors")
        );
        assert_eq!(
            g["model"]["inputs"]["unet_name"],
            "minimax_h3_fl2va_bf16.safetensors"
        );
        assert!(build(&id, clip, json!({})).is_err());
        let small = build(&format!("{id}-20b"), pair, json!({})).unwrap();
        assert!(small.get("adapter").is_none());
        assert_eq!(small["condition"]["inputs"]["model"], json!(["model", 0]));
        assert_eq!(
            small["model"]["inputs"]["unet_name"],
            format!("viggle_remake_{mode}_pruned_int8_convrot.safetensors")
        );
    }
    let id = "v2v/minimax-h3-extend";
    let g = build(id, clip, json!({"duration":2.5})).unwrap();
    assert_eq!(g["clip"]["inputs"]["mode"], "extend");
    assert_eq!(g["clip"]["inputs"]["duration"], 2.5);
    assert_eq!(
        g["finish"]["inputs"]["generated_audio"],
        json!(["audio", 0])
    );
    assert_eq!(g["guider"]["inputs"]["conditioning"], json!(["guides", 0]));
    assert!(build(id, clip, json!({"duration":11})).is_err());
    for scene in ["erase", "outfit"] {
        let id = format!("v2v/viggle-{scene}");
        let g = build(&id, pair, json!({"frame_time":1.5})).unwrap();
        assert_eq!(g["condition"]["inputs"]["mode"], "edit");
        assert_eq!(g["condition"]["inputs"]["frame_time"], 1.5);
        assert_eq!(g["paint"]["inputs"]["image"], "edited.png");
        assert!(
            g["condition"]["inputs"]["prompt"]
                .as_str()
                .unwrap()
                .contains("<Picture 1>")
        );
        assert!(build(&id, clip, json!({})).is_err());
    }
}

#[test]
fn fast_h3_edits_bind_the_distilled_sampler_and_only_active_references() {
    let catalog = catalog();
    let cases = [
        ("v2v/minimax-h3-fast-outfit", "change_outfit", 1, 2),
        ("v2v/minimax-h3-fast-swap", "replace_subject", 2, 2),
        ("v2v/minimax-h3-fast-edit", "edit_video", 1, 2),
        ("v2v/minimax-h3-fast-extend", "extend_video", 1, 1),
        ("r2v/minimax-h3-fast-move", "motion_transfer", 2, 2),
    ];
    for (base, operation, min, max) in cases {
        let extend = operation == "extend_video";
        let reference = catalog
            .template(if extend {
                "i2v/minimax-h3-fast"
            } else {
                "r2v/minimax-h3-fast"
            })
            .unwrap();
        for precision in [
            "int8_convrot",
            "bf16",
            "nvfp4",
            if extend { "q4_k_m" } else { "w4a8" },
        ] {
            let t = catalog.template(&format!("{base}@{precision}")).unwrap();
            let w = &t.catalog;
            assert_eq!(w["model_name"], reference.catalog["model_name"]);
            assert_eq!(w["model_parameters"], "22B");
            assert_eq!(w["operation"], operation);
            assert_eq!(w["min_inputs"], min);
            assert_eq!(w["max_inputs"], max);
            assert_eq!(
                w["weight_ids"][0],
                format!(
                    "{}:{precision}",
                    if extend {
                        "diffusion_models:fastvideo-fasth3-8step-v2-pruned"
                    } else {
                        "diffusion_models:fasth3-omniref-8step-pruned"
                    }
                )
            );
            assert!(!t.files.iter().any(|id| id.starts_with("loras:")
                || id.starts_with("model_patches:")
                || id.starts_with("checkpoints:")));
            let paths = default_paths(t);
            let media = ["original.mp4".to_owned(), "new.png".to_owned()];
            let build = |count| {
                build_prompt(
                    catalog,
                    t,
                    "A red coat",
                    &media[..count],
                    &json!({"duration": 3.5, "seed": 26}),
                    &paths,
                )
            };
            assert!(build(min - 1).is_err());
            for count in min..=max {
                let graph = build(count).unwrap();
                assert!(
                    check_prompt(&graph, &catalog.signatures, &catalog.model_inputs).is_empty()
                );
                assert_eq!(graph["save"]["inputs"]["filename_prefix"], base);
                assert_eq!(graph["clip"]["inputs"]["duration"], 3.5);
                assert_eq!(graph["noise"]["inputs"]["noise_seed"], 26);
                assert_eq!(graph["schedule"]["inputs"]["steps"], 8);
                assert_eq!(
                    graph["schedule"]["inputs"]["model"],
                    json!(["attention", 0])
                );
                assert_eq!(graph["guider"]["inputs"]["model"], json!(["attention", 0]));
                assert_eq!(graph["attention"]["inputs"]["model"], json!(["shift", 0]));
                assert_eq!(graph["shift"]["inputs"]["model"], json!(["model", 0]));
                for key in ["shift", "attention", "sampler"] {
                    let node = &graph[key];
                    let original = reference
                        .graph
                        .as_object()
                        .unwrap()
                        .values()
                        .find(|n| n["class_type"] == node["class_type"])
                        .unwrap();
                    for (field, value) in original["inputs"].as_object().unwrap() {
                        if field != "model" {
                            assert_eq!(&node["inputs"][field], value, "{base} {key}.{field}");
                        }
                    }
                }
                let condition = &graph["condition"]["inputs"];
                let prompt = condition["prompt"].as_str().unwrap();
                assert!(prompt.contains("A red coat"));
                if extend {
                    assert_eq!(graph["clip"]["inputs"]["mode"], "extend");
                    assert_eq!(
                        graph["guides"]["inputs"]["before_audio"],
                        json!(["clip", 1])
                    );
                    assert_eq!(
                        graph["finish"]["inputs"]["generated_audio"],
                        json!(["audio", 0])
                    );
                } else {
                    assert_eq!(condition["ref_videos.ref_video_0"], json!(["clip", 0]));
                    assert_eq!(graph["finish"]["inputs"]["cut"], json!(["clip", 5]));
                    assert!(prompt.contains("<Video 1>"));
                    assert_eq!(prompt.contains("<Picture 1>"), count == 2);
                    assert_eq!(
                        condition.get("ref_images.ref_image_0").is_some(),
                        count == 2
                    );
                    if count == 2 {
                        let image = condition["ref_images.ref_image_0"][0].as_str().unwrap();
                        assert_eq!(graph[image]["inputs"]["image"], "new.png");
                    }
                }
            }
        }
    }
}

#[test]
fn video_controls_examples_and_edit_limits_reach_active_nodes() {
    let catalog = catalog();
    let build = |id: &str, media: &[&str], prompt: &str, params| {
        let t = catalog.template(id).unwrap();
        let paths = default_paths(t);
        let names = media.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let g = build_prompt(catalog, t, prompt, &names, &params, &paths)?;
        assert_eq!(
            check_prompt(&g, &catalog.signatures, &catalog.model_inputs),
            Vec::<String>::new(),
            "{id}"
        );
        Ok::<_, studio_api::error::Error>(g)
    };
    for t in &catalog.templates {
        let w = &t.catalog;
        if matches!(w["mode"].as_str(), Some("t2v" | "i2v" | "r2v")) {
            assert!(
                w["resolution_presets"]
                    .as_array()
                    .is_some_and(|p| p.len() >= 14),
                "{}",
                w["id"]
            );
            assert!(
                w["defaults"]["duration"].is_number() || w["frame_rate"].is_number(),
                "{}",
                w["id"]
            );
        }
        if w["mode"] == "v2v" {
            assert_eq!(w["input_slots"][0]["role"], "source_video");
            if w["operation"] == "upscale" {
                assert_eq!(w["prompt_required"], false);
                assert_eq!(w["max_inputs"], 1);
                assert!(w["edit_video"].is_null());
                assert!(w["defaults"]["edit_size"].is_null());
                assert!(w["defaults"]["duration"].is_null());
            } else {
                assert_eq!(w["defaults"]["edit_size"], "original");
                assert!(w["edit_video"]["seconds"].is_number());
            }
            assert!(w["defaults"]["aspect_ratio"].is_null());
        }
    }
    let g = build(
        "t2v/pika-h3-flex",
        &[],
        "A crane flies.",
        json!({
            "resolution":"small","aspect_ratio":"4:3 (Standard)"
        }),
    )
    .unwrap();
    for ratio in ["3:4 (Portrait Standard)", "3:2 (Photo)", "2:3 (Portrait Photo)"] {
        let graph = build(
            "t2v/pika-h3-flex",
            &[],
            "A crane flies.",
            json!({"resolution":"large","aspect_ratio":ratio}),
        )
        .unwrap();
        assert_eq!(graph["115"]["inputs"]["aspect_ratio"], ratio);
    }
    assert_eq!(g["115"]["inputs"]["megapixels"], 0.4);
    assert_eq!(g["115"]["inputs"]["multiple"], 32);
    let g = build(
        "r2v/minimax-h3-move",
        &["a.mp4", "b.png"],
        "Match @video1",
        json!({
            "resolution":"large","aspect_ratio":"1:1"
        }),
    )
    .unwrap();
    assert_eq!(g["clip"]["inputs"]["width"], 960);
    assert_eq!(g["clip"]["inputs"]["height"], 960);
    let g = build(
        "r2v/minimax-h3",
        &["a.wav", "b.mp4", "c.png"],
        "Match @audio1, @video1 and @image1",
        json!({}),
    )
    .unwrap();
    assert!(
        g.as_object()
            .unwrap()
            .values()
            .any(|n| n["inputs"]["value"] == "Match <Audio 1>, <Video 1> and <Picture 1>")
    );
    let g = build(
        "i2v/minimax-h3-last",
        &["end.png"],
        "Land on @image1",
        json!({"resolution":"small","aspect_ratio":"9:16"}),
    )
    .unwrap();
    let last = &g["1017"]["inputs"];
    assert!(last.get("first_frame").is_none());
    assert_eq!(last["last_frame"], json!(["2100", 0]));
    assert!(
        last["prompt"]
            .as_str()
            .unwrap()
            .contains("Land on <Picture 1>")
    );
    assert_eq!(g["2100"]["inputs"]["height"], 864);
    let g = build(
        "r2v/ltx-2.5-ingredients",
        &["a.png", "b.png"],
        "Use @image1 and @image2",
        json!({"width":512,"height":768,"frames":145}),
    )
    .unwrap();
    assert_eq!(g["sheet_background"]["inputs"]["width"], 512);
    assert_eq!(g["12"]["inputs"]["height"], 768);
    assert_eq!(g["10"]["inputs"]["value"], 145);
    assert!(
        g["7"]["inputs"]["text"]
            .as_str()
            .unwrap()
            .ends_with("Use Image 1 and Image 2")
    );
    let clip = &["a.mp4"];
    let pair = &["a.mp4", "b.png"];
    let g = build(
        "v2v/bernini-r-outfit",
        pair,
        "Use @image1 in @video1",
        json!({"negative_prompt":"Alter @video1"}),
    )
    .unwrap();
    assert!(
        g["284"]["inputs"]["string_b"]
            .as_str()
            .unwrap()
            .contains("Use image0 in the source video")
    );
    assert_eq!(g["267"]["inputs"]["text"], "Alter the source video");
    assert_eq!(g["trim_47"]["inputs"]["duration"], 5);
    assert_eq!(g["crop_47"]["inputs"]["length"], 81);
    assert_eq!(g["290"]["inputs"]["images"], json!(["edit_output", 0]));
    assert!(build("v2v/bernini-r", clip, "Edit", json!({"duration":6})).is_err());
    for id in [
        "v2v/bernini-r",
        "v2v/minimax-h3-extend",
        "v2v/minimax-h3-redraw",
        "v2v/ltx-2.5-restore",
    ] {
        let g = build(
            id,
            clip,
            "Edit",
            json!({"edit_size":"custom","edit_width":3840,"edit_height":2160}),
        )
        .unwrap();
        let size = if id.contains("minimax") {
            "clip"
        } else if id.contains("ltx") {
            "edit_input"
        } else {
            "edit_output"
        };
        assert_eq!(g[size]["inputs"]["width"], 3840);
        assert_eq!(g[size]["inputs"]["height"], 2160);
        for width in [0, 641, 16386] {
            assert!(
                build(
                    id,
                    clip,
                    "Edit",
                    json!({"edit_size":"custom","edit_width":width,"edit_height":2160})
                )
                .is_err()
            );
        }
    }
    let g = build(
        "v2v/minimax-h3-fast-edit",
        clip,
        "Edit @video1",
        json!({"edit_size":"custom","edit_width":1920,"edit_height":1080}),
    )
    .unwrap();
    assert_eq!(g["clip"]["inputs"]["width"], 1920);
    assert_eq!(g["clip"]["inputs"]["height"], 1080);
    let g = build("v2v/minimax-h3-outfit", clip, "Red jacket", json!({})).unwrap();
    assert!(g.get("outfit").is_none());
    assert!(
        !g["condition"]["inputs"]["prompt"]
            .as_str()
            .unwrap()
            .contains("<Picture")
    );
    assert_eq!(g["result"]["inputs"]["fps"], json!(["finish", 2]));
    assert_eq!(g["clip"]["inputs"]["duration"], 14);
    assert!(build("v2v/minimax-h3-outfit", clip, "Use @image1", json!({})).is_err());
    let g = build(
        "v2v/minimax-h3-erase",
        clip,
        "Remove the cone. Paving stones",
        json!({"edit_size":"original"}),
    )
    .unwrap();
    assert_eq!(g["clip"]["inputs"]["edit_size"], "original");
    assert_eq!(g["person"]["inputs"]["text"], "cone");
    assert!(build("v2v/minimax-h3-erase", clip, "Remove @video1", json!({})).is_err());
    assert!(
        g["condition"]["inputs"]["prompt"]
            .as_str()
            .unwrap()
            .contains("Remove the tracked object")
    );
    let g = build(
        "v2v/ltx-2.5-restore",
        clip,
        "A pier",
        json!({"duration":2.5}),
    )
    .unwrap();
    assert_eq!(g["trim_12"]["inputs"]["duration"], 2.5);
    assert_eq!(g["16"]["inputs"]["image"], json!(["edit_input", 0]));
    for id in [
        "v2v/realesrgan-x2plus-upscale",
        "v2v/ltx-2.5-upscale",
        "v2v/hunyuan-video-1.5-upscale",
    ] {
        let g = build(id, clip, "", json!({})).unwrap();
        let nodes = g.as_object().unwrap();
        let node = |kind: &str| nodes.values().find(|n| n["class_type"] == kind).unwrap();
        assert_eq!(g["1"]["inputs"]["file"], "a.mp4");
        assert_eq!(g["2"]["inputs"]["video"], json!(["1", 0]));
        assert_eq!(node("CreateVideo")["inputs"]["audio"], json!(["2", 1]));
        assert_eq!(node("CreateVideo")["inputs"]["fps"], json!(["2", 2]));
        assert_eq!(node("SaveVideo")["inputs"]["filename_prefix"], id);
    }
    let g = build(
        "v2v/ltx-2.5-upscale@ud-q2_k_xl",
        clip,
        "",
        json!({"seed": 91}),
    )
    .unwrap();
    assert_eq!(g["14"]["class_type"], "UnetLoaderGGUF");
    assert_eq!(g["20"]["inputs"]["noise_seed"], 91);
    assert_eq!(g["20"]["inputs"]["latent_image"], json!(["13", 0]));
    assert_eq!(g["22"]["inputs"]["length"], json!(["3", 2]));
    assert_eq!(g["28"]["inputs"]["images"], json!(["27", 0]));
    assert_eq!(g["28"]["inputs"]["audio"], json!(["2", 1]));
    assert!(
        !g.as_object()
            .unwrap()
            .values()
            .any(|n| n["class_type"] == "LTXVEmptyLatentAudio")
    );
    let g = build(
        "r2v/ltx-2.5-move",
        pair,
        "Dancer",
        json!({"duration":3,"seed":91,"resolution":"small","aspect_ratio":"9:16"}),
    )
    .unwrap();
    assert_eq!(g["38"]["inputs"]["audio"], json!(["sound", 0]));
    assert_eq!(g["20"]["inputs"]["duration"], 3);
    assert_eq!(g["63"]["inputs"]["noise_seed"], 91);
    assert_eq!(g["11"]["class_type"], "ImageScale");
    assert!(
        g["11"]["inputs"]["width"].as_i64().unwrap()
            < g["11"]["inputs"]["height"].as_i64().unwrap()
    );
    let g = build("r2v/wan2.2-animate-move", pair, "Match @video1", json!({})).unwrap();
    assert_eq!(g["3"]["inputs"]["length"], 81);
    let g = build(
        "r2v/ltx-2.3-audio",
        &["a.png", "b.wav"],
        "Match @audio1",
        json!({"duration":2}),
    )
    .unwrap();
    assert_eq!(g["276"]["inputs"]["audio"], "b.wav");
    let g = build("r2v/wan-animate-2", pair, "Dance", json!({})).unwrap();
    assert_eq!(g["672:600"]["inputs"]["resize_type.width"], 480);
    assert_eq!(g["672:245"]["inputs"]["audio"], json!(["672:288", 1]));
    let g = build(
        "r2v/pika-h3-flex-move",
        pair,
        "Match @video1 with @image1",
        json!({}),
    )
    .unwrap();
    assert_eq!(g["sampler"]["inputs"]["sampler_name"], "lcm");
    assert_eq!(g["sample"]["inputs"]["sigmas"], json!(["sigmas", 0]));
    assert_eq!(
        g["condition"]["inputs"]["ref_videos.ref_video_0"],
        json!(["clip", 0])
    );
    assert_eq!(
        g["condition"]["inputs"]["ref_images.ref_image_0"],
        json!(["character", 0])
    );
    assert_eq!(
        g["save"]["inputs"]["filename_prefix"],
        "r2v/pika-h3-flex-move"
    );
    assert_eq!(g["result"]["inputs"]["fps"], 24);
}
