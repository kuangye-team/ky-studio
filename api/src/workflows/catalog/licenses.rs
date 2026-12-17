use super::{Catalog, Template};
use crate::{
    data::*,
    error::{Error, Result},
};
use serde_json::json;
use std::collections::HashSet;

pub(super) struct Licenses {
    policies: Value,
    components: Value,
    files: Value,
}

impl Licenses {
    pub(super) fn load(mut rules: Value) -> Result<Self> {
        let mut policies = rules["policies"].take();
        if !policies["unknown"].is_object() {
            return Err(Error::invalid("Missing fallback license policy."));
        }
        for (id, policy) in policies.as_object_mut().unwrap() {
            if !matches!(
                json_str(&policy["status"]),
                "allowed" | "conditional" | "restricted" | "unknown"
            ) || json_str(&policy["version"]).is_empty()
                || !policy["url"]
                    .as_str()
                    .is_some_and(|u| u.is_empty() || u.starts_with("https://"))
            {
                return Err(Error::invalid(format!("Invalid license policy for {id}.")));
            }
            policy["id"] = id.clone().into();
        }
        for key in ["components", "files"] {
            for (id, terms) in object(&rules[key]) {
                if array(terms).is_empty()
                    || array(terms)
                        .iter()
                        .any(|term| !policies[json_str(term)].is_object())
                {
                    return Err(Error::invalid(format!(
                        "Invalid license reference for {id}."
                    )));
                }
            }
        }
        Ok(Self {
            policies,
            components: rules["components"].take(),
            files: rules["files"].take(),
        })
    }

    pub(super) fn ids(&self, file: &Value) -> Value {
        let mut terms = array(&self.components[json_str(&file["component"])]).to_vec();
        if terms.is_empty() {
            terms.push("unknown".into());
        }
        // A conversion can add obligations without waiving those of the base model.
        for id in array(&self.files[json_str(&file["id"])]) {
            if !terms.contains(id) {
                terms.push(id.clone());
            }
        }
        terms.into()
    }

    // Only names in the selected slot's catalog count as recognized weights.
    pub(super) fn names<'a>(&self, files: impl IntoIterator<Item = &'a Value>) -> Value {
        let mut names = Object::new();
        for file in files {
            let terms = self.ids(file);
            for name in std::iter::once(json_str(&file["name"])).chain(strings(&file["aliases"])) {
                names.insert(name.to_owned(), terms.clone());
            }
        }
        names.into()
    }

    fn summary(&self, w: &Value, components: Vec<Value>) -> Value {
        let mut seen = HashSet::new();
        let mut policies: Vec<_> = components
            .iter()
            .flat_map(|component| strings(&component["policy_ids"]))
            .filter(|id| seen.insert(*id))
            .map(|id| &self.policies[id])
            .collect();
        if policies.is_empty() {
            policies.push(&self.policies["unknown"]);
        }
        policies.sort_by_key(|policy| match json_str(&policy["status"]) {
            "restricted" => 0,
            "unknown" => 1,
            "conditional" => 2,
            _ => 3,
        });
        let mut review_keys = vec![];
        for policy in &policies {
            let id = json_str(&policy["id"]);
            let key = format!("{id}@{}", json_str(&policy["version"]));
            match json_str(&policy["status"]) {
                "allowed" => {}
                "unknown" => {
                    let files = components
                        .iter()
                        .filter(|f| strings(&f["policy_ids"]).any(|p| p == id));
                    review_keys
                        .extend(files.map(|file| format!("{key}:{}", json_str(&file["name"]))));
                    if components.is_empty() {
                        review_keys.push(key);
                    }
                }
                _ => review_keys.push(key),
            }
        }
        json!({
            "status": policies[0]["status"], "policies": policies, "components": components, "review_keys":review_keys,
            "model_name": w["model_name"], "model_parameters": w["model_parameters"]
        })
    }
}

impl Catalog {
    pub(crate) fn license_policies(&self) -> &Value {
        &self.licenses.policies
    }

    pub(crate) fn default_license(&self, t: &Template) -> Value {
        let mut components = t
            .files
            .iter()
            .map(|id| {
                let f = &self.files[id];
                json!({"name":f["name"], "policy_ids":self.licenses.ids(f)})
            })
            .collect::<Vec<_>>();
        if let Some(v) = t.spec.get("voice_model") {
            let opt = &v["options"][json_str(&v["default"])];
            components.push(json!({"name":base(json_str(&opt["directory"])), "policy_ids":self.licenses.ids(&opt["package"])}));
        }
        self.licenses.summary(&t.catalog, components)
    }

    pub(crate) fn selected_license(&self, w: &Value, active: &HashSet<&str>) -> Value {
        let mut components = vec![];
        for f in array(&w["files"])
            .iter()
            .chain(array(&w["optional_models"]))
        {
            let key = json_str(f.get("companion_of").unwrap_or(&f["id"]));
            let path = json_str(&f["path"]);
            if path.is_empty()
                || !active.contains(key)
                || (f["selected_recommendation"] == false && f["exists"] == false)
            {
                continue;
            }
            let name = base(path);
            let mut ids: Vec<_> = strings(&f["license_names"][name]).collect();
            if (ids.is_empty() || strings(&f["unverified_paths"]).any(|p| p == path))
                && !ids.contains(&"unknown")
            {
                ids.push("unknown");
            }
            components.push(json!({"name":name,"policy_ids":ids}));
        }
        if let Some(v) = w.get("voice_model") {
            let option = array(&v["options"])
                .iter()
                .find(|o| o["value"] == v["value"]);
            if let Some(opt) = option {
                components.push(json!({"name":base(json_str(&opt["directory"])), "policy_ids":opt["policy_ids"]}));
            } else {
                components.push(json!({"name":w["model_name"],"policy_ids":["unknown"]}));
            }
        }
        self.licenses.summary(w, components)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn license_follows_the_selected_weights_and_recipe() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let catalog = Catalog::load(root).unwrap();
        for (id, status, policy) in [
            ("t2i/flux-2-klein-4b", "allowed", "apache-2.0"),
            ("t2i/flux-2-klein-9b", "restricted", "flux-2-klein-9b"),
            ("r2i/flux-2-klein-9b", "restricted", "flux-2-klein-9b"),
            ("t2i/moss-image-sft", "allowed", "apache-2.0"),
            ("r2i/moss-image-sft", "restricted", "moge"),
            ("t2i/p-h3-image", "conditional", "minimax-h3"),
            ("t2i/minimax-h3-image", "conditional", "minimax-h3-image"),
            ("t2m/yue2", "conditional", "yue2"),
            ("t2m/yue2-cover", "restricted", "sheetsage2"),
            ("tts/qwen3-tts", "allowed", "apache-2.0"),
            ("vc/qwen3-tts", "allowed", "apache-2.0"),
            ("vd/qwen3-tts", "allowed", "apache-2.0"),
            ("tts/voxcpm2", "allowed", "apache-2.0"),
            ("tts/breeze-tts-2", "restricted", "breeze-tts-2"),
            ("vc/breeze-tts-2", "restricted", "breeze-tts-2"),
            ("vd/breeze-tts-2", "restricted", "breeze-tts-2"),
            (
                "tts/stable-audio-3-small-sfx",
                "conditional",
                "stable-audio-3",
            ),
        ] {
            let template = catalog.template(id).unwrap();
            let report = catalog.default_license(template);
            assert_eq!(report["status"], status, "{id}");
            assert_eq!(report["policies"][0]["id"], policy, "{id}");
            assert_eq!(
                array(&report["review_keys"]).is_empty(),
                status == "allowed",
                "{id}"
            );
        }

        for t in &catalog.templates {
            let w = catalog
                .workflow(t, "standard", &Default::default(), &Default::default())
                .unwrap();
            let active = t.files.iter().map(String::as_str).collect();
            let report = catalog.selected_license(&w, &active);
            assert_eq!(
                report["policies"],
                catalog.default_license(t)["policies"],
                "{}",
                w["id"]
            );
            assert!(!array(&report["components"]).is_empty());
            let requires_review = array(&report["policies"])
                .iter()
                .any(|p| p["id"] == "unknown");
            let music_conversion = w["series_id"] == "minimax-music-3"
                && matches!(w["spec_id"].as_str(), Some("q8_0" | "q8_cr" | "q4_0"));
            assert_eq!(requires_review, music_conversion, "{}", w["id"]);
        }
    }

    #[test]
    fn image_components_keep_their_own_and_upstream_terms() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let catalog = Catalog::load(root).unwrap();
        for (id, expected) in [
            (
                "text_encoders:p-image-oss-text-encoder:int8_convrot",
                json!(["minimax-h3", "apache-2.0"]),
            ),
            (
                "text_encoders:p-image-oss-prompt-upsampler:bf16",
                json!(["apache-2.0"]),
            ),
            (
                "loras:anima-detail-tweaker:bf16",
                json!(["anima", "cosmos", "cdla-permissive"]),
            ),
        ] {
            assert_eq!(catalog.licenses.ids(&catalog.files[id]), expected, "{id}");
        }
    }

    #[test]
    fn music3_gguf_encoders_add_a_file_specific_review() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let catalog = Catalog::load(root).unwrap();
        let template = catalog.template("t2m/minimax-music-3").unwrap();
        let slot = "text_encoders:minimax-music-3-text-encoder-pruned:int8_convrot";
        for name in [
            "minimax_music3_text_encoder_pruned_Q4_0.gguf",
            "minimax_music3_text_encoder_pruned_Q8_0.gguf",
            "minimax_music3_text_encoder_pruned_Q8_CR.gguf",
        ] {
            let paths = Paths::from([(slot.into(), format!("encoders/{name}"))]);
            let selected = catalog
                .workflow(template, "standard", &paths, &Default::default())
                .unwrap();
            let active = template.files.iter().map(String::as_str).collect();
            let report = catalog.selected_license(&selected, &active);
            assert_eq!(report["status"], "unknown");
            let encoder = array(&report["components"])
                .iter()
                .find(|c| c["name"] == name)
                .unwrap();
            assert_eq!(encoder["policy_ids"], json!(["minimax-music-3", "unknown"]));
            let default = catalog.default_license(template);
            assert_eq!(default["status"], "conditional");
            let version = json_str(&catalog.licenses.policies["unknown"]["version"]);
            assert_eq!(
                report["review_keys"],
                json!([
                    format!("unknown@{version}:{name}"),
                    default["review_keys"][0]
                ])
            );
        }
    }

    #[test]
    fn additional_file_terms_preserve_the_base_grant() {
        let rules = Licenses::load(json!({
            "policies":{
                "unknown":{"status":"unknown","version":"1","url":""},
                "base":{"status":"restricted","version":"1","url":""},
                "variant":{"status":"allowed","version":"1","url":""}
            },
            "components":{"component":["base"]},
            "files":{"alternative":["variant"]}
        }))
        .unwrap();
        assert_eq!(
            rules.ids(&json!({"component":"component","id":"alternative"})),
            json!(["base", "variant"])
        );
        assert_eq!(
            rules.ids(&json!({"component":"unlisted"})),
            json!(["unknown"])
        );
    }
}
