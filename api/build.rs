use std::env;

fn main() {
    // Both standalone servers and installed desktop apps need defaults without a .env file.
    println!("cargo:rerun-if-changed=../.env.json.example");
    println!("cargo:rerun-if-env-changed=LATEST_JSON_URLS");
    let urls = env::var("LATEST_JSON_URLS")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| {
            let mut defaults: serde_json::Value =
                serde_json::from_str(include_str!("../.env.json.example")).unwrap();
            let sources: Vec<String> =
                serde_json::from_value(defaults["shared"]["LATEST_JSON_URLS"].take()).unwrap();
            sources.join(",")
        });
    assert!(!urls.contains(['\r', '\n']), "Invalid LATEST_JSON_URLS");
    println!("cargo:rustc-env=LATEST_JSON_URLS={urls}");
}
