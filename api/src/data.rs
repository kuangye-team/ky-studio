use crate::error::Result;
use serde_json::Map;
pub use serde_json::Value;
use std::{collections::HashMap, fs, path::Path, sync::LazyLock};
pub type Object = Map<String, Value>;
pub type Paths = HashMap<String, String>;
pub fn object(v: &Value) -> &Object {
    static EMPTY: LazyLock<Object> = LazyLock::new(Object::new);
    v.as_object().unwrap_or(&EMPTY)
}
pub fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn json_str(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}
pub fn read(path: impl AsRef<Path>) -> Result<Value> {
    let path = path.as_ref();
    let bytes = fs::read(path).inspect_err(|e| eprintln!("{}: {e}", path.display()))?;
    Ok(serde_json::from_slice(&bytes)?)
}
pub fn merge(v: &mut Value, other: &Value) {
    for (k, val) in object(other) {
        v[k] = val.clone();
    }
}
pub fn strings(v: &Value) -> impl Iterator<Item = &str> {
    array(v).iter().filter_map(Value::as_str)
}
pub fn base(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}
pub fn segment(name: &str) -> String {
    url::form_urlencoded::byte_serialize(name.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
