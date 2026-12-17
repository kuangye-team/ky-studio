use crate::AppState;
use axum::{Router, http::header, response::Html, routing::get};
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/openapi.json",get(||async { ([(header::CONTENT_TYPE,"application/json")], include_str!("../openapi.json")) }))
        .route("/docs",get(||async { Html(r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>Workspace API</title>
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css"><div id="swagger-ui"></div>
<script src="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
<script>SwaggerUIBundle({url:'/openapi.json', dom_id:'#swagger-ui', deepLinking:true})</script></html>"#) }))
        .route("/redoc",get(||async { Html(r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>Workspace API</title>
<redoc spec-url="/openapi.json"></redoc><script src="https://cdn.jsdelivr.net/npm/redoc@2/bundles/redoc.standalone.js"></script></html>"#) }))
}
