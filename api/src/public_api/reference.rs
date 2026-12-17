use crate::{AppState, data::*};
use axum::{
    body::Bytes,
    extract::Query,
    http::header,
    routing::{MethodRouter, get},
};
use serde::Deserialize;
use serde_json::json;
use utoipa::openapi::OpenApi;

#[derive(Deserialize)]
struct ReferenceQuery {
    lang: Option<String>,
}

// Translate only documentation. Example payloads and schema values must remain usable as-is.
fn translate(value: &mut Value, messages: &Object) {
    match value {
        Value::Object(fields) => {
            for (key, field) in fields {
                match key.as_str() {
                    "summary" | "description" | "title" if field.is_string() => {
                        if let Some(text) = messages.get(json_str(field)) {
                            *field = text.clone();
                        }
                    }
                    "example" | "examples" | "default" | "enum" | "const" => {}
                    _ => translate(field, messages),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| translate(item, messages)),
        _ => {}
    }
}

pub(super) fn documents(spec: OpenApi) -> MethodRouter<AppState> {
    let mut document = serde_json::to_value(spec).expect("OpenAPI document must serialize");
    let english = Bytes::from(document.to_string());

    let locale: Value = serde_json::from_str(include_str!("locales/zh-CN.json"))
        .expect("valid API reference locale");
    merge(&mut document["info"], &locale["info"]);
    // Scalar uses the display name for navigation and keeps the original tag for links.
    document["tags"] = object(&locale["tags"])
        .iter()
        .map(|(name, label)| json!({"name": name, "x-displayName": label}))
        .collect();
    translate(&mut document["paths"], object(&locale["messages"]));
    translate(&mut document["components"], object(&locale["messages"]));
    for (name, title) in object(&locale["schemas"]) {
        if let Some(schema) = document["components"]["schemas"].get_mut(name) {
            schema["title"] = title.clone();
        }
    }
    let chinese = Bytes::from(document.to_string());

    get(move |Query(query): Query<ReferenceQuery>| async move {
        let (lang, body) = match query.lang.as_deref() {
            Some("zh-CN") => ("zh-CN", chinese),
            _ => ("en", english),
        };
        (
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::CONTENT_LANGUAGE, lang),
            ],
            body,
        )
    })
}
