use std::{collections::HashMap, path::Path, sync::LazyLock};
use studio_api::workflows::{Catalog, Template};

pub fn catalog() -> &'static Catalog {
    static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
        Catalog::load(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap()
    });
    &CATALOG
}

pub fn default_paths(template: &Template) -> HashMap<String, String> {
    let files = &catalog().files;
    template
        .files
        .iter()
        .map(|id| (id.clone(), files[id]["name"].as_str().unwrap().to_owned()))
        .collect()
}
