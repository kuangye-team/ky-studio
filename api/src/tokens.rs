use crate::{
    AppState,
    data::id,
    error::{Error, Result},
};
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone)]
pub(crate) struct TokenId(pub String);

fn verify(state: &AppState, req: &Request) -> Result<TokenId> {
    let denied = || Error::new(StatusCode::UNAUTHORIZED, "Enter a valid access token.");
    let (scheme, secret) = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split_once(' '))
        .ok_or_else(denied)?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return Err(denied());
    }
    let db = state.db()?;
    let (id, access): (String, String) = db.query_row(
            "SELECT id,access FROM api_tokens WHERE digest=? AND (expires_at IS NULL OR expires_at>unixepoch())",
            [digest::digest(&digest::SHA256, secret.as_bytes()).as_ref()], |r| Ok((r.get(0)?, r.get(1)?))
        ).optional()?.ok_or_else(denied)?;
    let read = matches!(req.method().as_str(), "GET" | "HEAD")
        || (req.method() == "POST" && req.uri().path().ends_with("/jobs/validate"));
    if !read && access != "all" {
        return Err(Error::new(
            StatusCode::FORBIDDEN,
            "This action needs a full-access token.",
        ));
    }
    db.execute("UPDATE api_tokens SET last_used_at=unixepoch() WHERE id=? AND (last_used_at IS NULL OR last_used_at < unixepoch()-60)", [&id])?;
    Ok(TokenId(id))
}
pub(crate) async fn guard(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    match verify(&state, &req) {
        Ok(id) => {
            req.extensions_mut().insert(id);
            next.run(req).await
        }
        Err(e) => {
            let unauthorized = e.0 == StatusCode::UNAUTHORIZED;
            let mut reply = e.into_response();
            if unauthorized {
                reply
                    .headers_mut()
                    .insert(header::WWW_AUTHENTICATE, "Bearer".parse().unwrap());
            }
            reply
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewToken {
    name: String,
    access: String,
    expires_in_days: Option<u32>,
}

async fn create(
    State(s): State<AppState>,
    Json(v): Json<NewToken>,
) -> Result<(StatusCode, Json<Value>)> {
    let name = v.name.trim();
    if !(1..=80).contains(&name.chars().count())
        || name.chars().any(char::is_control)
        || !matches!(v.access.as_str(), "read" | "all")
        || v.expires_in_days.is_some_and(|d| !(1..=3650).contains(&d))
    {
        return Err(Error::invalid(
            "Check the token name, access level and expiry.",
        ));
    }
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::unavailable("Could not create a token."))?;
    let secret = format!("lj_{}", URL_SAFE_NO_PAD.encode(bytes));
    let token_id = id();
    s.db()?.execute("INSERT INTO api_tokens(id,name,prefix,digest,access,created_at,expires_at) VALUES(?,?,?,?,?,unixepoch(),unixepoch()+?*86400)",
        params![token_id,name,&secret[..11],digest::digest(&digest::SHA256,secret.as_bytes()).as_ref(),v.access,v.expires_in_days])?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"id":token_id,"token":secret})),
    ))
}
async fn list(State(s): State<AppState>) -> Result<Json<Vec<Value>>> {
    let db = s.db()?;
    let mut stmt=db.prepare("SELECT json_object('id',id,'name',name,'prefix',prefix,'access',access,'created_at',created_at,'expires_at',expires_at,'last_used_at',last_used_at) FROM api_tokens ORDER BY created_at DESC,rowid DESC")?;
    Ok(Json(
        stmt.query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?,
    ))
}
async fn revoke(State(s): State<AppState>, Path(id): Path<String>) -> Result<StatusCode> {
    if s.db()?.execute("DELETE FROM api_tokens WHERE id=?", [id])? == 0 {
        return Err(Error::missing("Token not found."));
    }
    Ok(StatusCode::NO_CONTENT)
}
pub(crate) fn management() -> Router<AppState> {
    Router::new()
        .route("/api/tokens", get(list).post(create))
        .route("/api/tokens/{id}", axum::routing::delete(revoke))
}
