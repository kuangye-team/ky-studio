use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::LazyLock};

pub(super) static COMFY: LazyLock<Config> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../shared/comfy.json"))
        .expect("Invalid shared/comfy.json")
});

#[derive(Deserialize)]
pub(super) struct Config {
    pub comfyui: ComfyUI,
    pub plugins: Vec<Plugin>,
    pub plugin_probe_nodes: Vec<String>,
    pub pip: Pip,
    pub python: Python,
    pub torch: Torch,
}

#[derive(Deserialize, Serialize)]
pub(super) struct ComfyUI {
    #[serde(skip_serializing)]
    pub default_port: u16,
    pub archive_urls: Vec<String>,
}

pub(crate) fn default_url() -> String {
    format!("http://127.0.0.1:{}", COMFY.comfyui.default_port)
}

#[derive(Deserialize, Serialize)]
pub(super) struct Plugin {
    pub id: String,
    name: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registry_id: Option<String>,
    #[serde(skip_serializing)]
    pub registry_version: Option<String>,
    #[serde(skip_serializing)]
    pub probe_node: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    archive_urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    required_files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    requirements: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_arg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    package: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Source {
    pub id: String,
    pub url: String,
}

pub(super) fn valid_source(sources: &[Source], id: &str) -> bool {
    matches!(id, "" | "auto") || sources.iter().any(|source| source.id == id)
}

fn ordered_sources<'a>(sources: &'a [Source], id: &str) -> Vec<&'a Source> {
    let mut ordered: Vec<_> = sources.iter().collect();
    if let Some(i) = ordered.iter().position(|s| s.id == id) {
        ordered[..=i].rotate_right(1);
    }
    ordered
}

#[derive(Deserialize, Serialize)]
pub(super) struct Torch {
    supported: Vec<String>,
    packages: Vec<String>,
    cuda_version: String,
    sample: String,
    pub sources: Vec<Source>,
}

#[derive(Deserialize)]
pub(super) struct Pip {
    pub default: String,
    pub sample: String,
    pub sources: Vec<Source>,
}

impl Pip {
    fn preference<'a>(&'a self, id: &'a str) -> &'a str {
        if id.is_empty() || !valid_source(&self.sources, id) {
            &self.default
        } else {
            id
        }
    }

    pub fn indexes(&self, id: &str) -> Vec<&str> {
        ordered_sources(&self.sources, self.preference(id))
            .into_iter()
            .map(|s| s.url.as_str())
            .collect()
    }

    pub fn sample_for(&self, id: &str) -> Option<&str> {
        (self.preference(id) == "auto").then_some(&self.sample)
    }
}

#[derive(Deserialize)]
pub(super) struct Python {
    pub version: String,
    pub supported: Vec<String>,
    pub release: String,
    pub archives: HashMap<String, PythonArchive>,
    pub sources: Vec<Source>,
}

impl Python {
    pub fn required_message(&self) -> String {
        format!(
            "Choose an installed Python version ({}).",
            self.supported.join(", ")
        )
    }

    pub fn local_archive(&self) -> Option<&PythonArchive> {
        if cfg!(all(target_os = "linux", not(target_env = "gnu"))) {
            return None;
        }
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        self.archives.get(&platform)
    }

    pub fn local_build(&self, source: &str) -> Option<PythonBuild> {
        self.local_archive()
            .map(|archive| self.build(archive, source))
    }

    pub fn build(&self, archive: &PythonArchive, source: &str) -> PythonBuild {
        let name = format!(
            "cpython-{}+{}-{}",
            self.version, self.release, archive.target
        );
        let urls = ordered_sources(&self.sources, source)
            .into_iter()
            .map(|s| format!("{}/{}/{name}-install_only.tar.gz", s.url, self.release))
            .collect();
        PythonBuild {
            name,
            urls,
            automatic: matches!(source, "" | "auto"),
            sha256: archive.sha256.clone(),
        }
    }
}

#[derive(Deserialize)]
pub(super) struct PythonArchive {
    target: String,
    sha256: String,
}

#[derive(Serialize)]
pub(super) struct PythonBuild {
    pub name: String,
    pub urls: Vec<String>,
    pub automatic: bool,
    pub sha256: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_receives_the_configured_plugin_files_and_sources() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../../shared/comfy.json")).unwrap();
        let mut plugins = config["plugins"].clone();
        for plugin in plugins.as_array_mut().unwrap() {
            let plugin = plugin.as_object_mut().unwrap();
            plugin.remove("probe_node");
            plugin.remove("registry_version");
        }
        assert_eq!(serde_json::to_value(&COMFY.plugins).unwrap(), plugins);
    }

    #[test]
    fn installation_defaults_and_download_order() {
        let config = &*COMFY;
        let urls = &config.comfyui.archive_urls;
        assert!(!urls.is_empty());
        assert!(
            urls.iter()
                .all(|url| url.starts_with("https://") && url.ends_with(".tar.gz"))
        );
        let python = &config.python;
        assert!(
            python
                .supported
                .iter()
                .any(|s| python.version.starts_with(&format!("{s}.")))
        );
        assert!(!python.archives.is_empty());
        assert!(!python.sources.is_empty());
        for archive in python.archives.values() {
            let build = python.build(archive, "auto");
            assert_eq!(hex::decode(&build.sha256).unwrap().len(), 32);
            assert_eq!(build.urls.len(), python.sources.len());
            for (source, url) in python.sources.iter().zip(build.urls) {
                assert!(url.starts_with(&source.url));
                assert!(url.ends_with("-install_only.tar.gz"));
                let preferred = python.build(archive, &source.id);
                assert!(!preferred.automatic);
                assert_eq!(preferred.urls[0], url);
                assert_eq!(preferred.urls.len(), python.sources.len());
            }
        }
        let pip = &config.pip;
        assert!(!pip.sources.is_empty());
        assert_eq!(pip.indexes(""), pip.indexes(&pip.default));
        assert_eq!(pip.sample_for("auto"), Some(pip.sample.as_str()));
        let all = pip.indexes("auto");
        assert_eq!(
            all,
            pip.sources
                .iter()
                .map(|s| s.url.as_str())
                .collect::<Vec<_>>()
        );
        for source in &pip.sources {
            let indexes = pip.indexes(&source.id);
            assert_eq!(indexes[0], source.url);
            assert!(
                indexes[1..]
                    .iter()
                    .eq(all.iter().filter(|&&s| s != source.url))
            );
            assert!(pip.sample_for(&source.id).is_none());
        }
        assert!(!valid_source(&pip.sources, "https://example.invalid/"));
    }
}
