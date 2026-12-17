use crate::{
    AppState,
    data::*,
    error::{Error, Result},
};
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::json;
use std::num::NonZeroU32;
const WEEK: i64 = 604800;
fn hash(token: &str) -> Vec<u8> {
    digest::digest(&digest::SHA256, token.as_bytes())
        .as_ref()
        .to_vec()
}
pub(crate) fn cookie(headers: &HeaderMap) -> Vec<u8> {
    let value = headers
        .get(header::COOKIE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    hash(
        value
            .split(';')
            .map(str::trim)
            .find_map(|kv| kv.strip_prefix("studio_session="))
            .unwrap_or(""),
    )
}
pub(crate) fn session_value(state: &AppState, token: Vec<u8>) -> Result<Value> {
    let row=state.db()?.query_row("SELECT username,EXISTS(SELECT 1 FROM studio_sessions WHERE token_hash=? AND expires_at>unixepoch()) FROM studio_account WHERE id=1",[token],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?))).optional()?;
    let user = row.as_ref().filter(|r| r.1).map(|r| &r.0);
    Ok(json!({"setup_required":row.is_none(),"authenticated":user.is_some(),"username":user}))
}
pub async fn guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path().trim_end_matches('/').to_string();
    if !matches!(req.method().as_str(), "GET" | "HEAD" | "OPTIONS")
        && req
            .headers()
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site" || v == "same-site")
    {
        return Error::new(
            StatusCode::FORBIDDEN,
            "Complete this action in the workspace.",
        )
        .into_response();
    }
    let api = path.starts_with("/api/");
    let write = api && !req.method().is_safe();
    let protected = api
        && !path.starts_with("/api/v1/")
        && !matches!(
            path.as_str(),
            "/api/health"
                | "/api/latest"
                | "/api/auth/session"
                | "/api/auth/setup"
                | "/api/auth/login"
                | "/api/auth/logout"
        );
    let mut response = if protected {
        match session_value(&state, cookie(req.headers())) {
            Ok(v) if v["authenticated"] == true => next.run(req).await,
            Ok(_) => Error::new(StatusCode::UNAUTHORIZED, "Sign in to the workspace first.")
                .into_response(),
            Err(e) => e.into_response(),
        }
    } else {
        next.run(req).await
    };
    if write && response.status().is_success() {
        if path.starts_with("/api/auth/") {
            state.events.sessions_changed();
        } else if matches!(
            path.strip_prefix("/api/v1/")
                .or_else(|| path.strip_prefix("/api/"))
                .and_then(|p| p.split('/').next()),
            Some("assets" | "jobs")
        ) {
            state.events.activity_changed();
        }
    }
    if api {
        if matches!(response.status().as_u16(), 400 | 413 | 415 | 422)
            && response
                .headers()
                .get(header::CONTENT_TYPE)
                .is_some_and(|v| v.as_bytes().starts_with(b"text/plain"))
        {
            response =
                Error::invalid("Check the information you entered and try again.").into_response();
        }
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    }
    response
        .headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    response
}
#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
}
async fn session(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>> {
    Ok(Json(session_value(&state, cookie(&headers))?))
}
fn response_cookie(headers: &HeaderMap, value: &str, age: i64) -> String {
    let secure = if headers
        .get("x-forwarded-proto")
        .is_some_and(|v| v == "https")
    {
        "; Secure"
    } else {
        ""
    };
    format!("studio_session={value}; Path=/; Max-Age={age}; HttpOnly; SameSite=Strict{secure}")
}
fn validate_username(value: &str) -> Result<&str> {
    let name = value.trim();
    if !(1..=64).contains(&name.chars().count()) || name.chars().any(char::is_control) {
        return Err(Error::invalid(
            "Use a username between 1 and 64 characters.",
        ));
    }
    Ok(name)
}
fn validate_password(password: &str) -> Result<()> {
    if !(8..=128).contains(&password.chars().count()) {
        return Err(Error::invalid("Use 8 to 128 characters for your password."));
    }
    Ok(())
}
const ITERATIONS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
fn password_hash(password: &str) -> ([u8; 16], [u8; 32]) {
    let mut salt = [0; 16];
    let mut key = [0; 32];
    SystemRandom::new().fill(&mut salt).unwrap();
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        ITERATIONS,
        &salt,
        password.as_bytes(),
        &mut key,
    );
    (salt, key)
}
fn password_matches(password: &str, salt: &[u8], key: &[u8]) -> bool {
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        ITERATIONS,
        salt,
        password.as_bytes(),
        key,
    )
    .is_ok()
}
fn credentials(
    state: AppState,
    headers: HeaderMap,
    c: Credentials,
    setup: bool,
) -> Result<Response> {
    let username = validate_username(&c.username)?;
    validate_password(&c.password)?;
    let mut db = state.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let account = tx
        .query_row(
            "SELECT username,salt,password_hash FROM studio_account WHERE id=1",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            },
        )
        .optional()?;
    if setup {
        if account.is_some() {
            return Err(Error::conflict(
                "The workspace account already exists. Sign in to continue.",
            ));
        }
        let (salt, key) = password_hash(&c.password);
        tx.execute(
            "INSERT INTO studio_account VALUES(1,?,?,?)",
            params![username, salt, key],
        )?;
    } else if !account.is_some_and(|(name, salt, key)| {
        password_matches(&c.password, &salt, &key) && name == username
    }) {
        return Err(Error::new(
            StatusCode::UNAUTHORIZED,
            "Invalid username or password.",
        ));
    }
    let mut buf = [0; 32];
    SystemRandom::new().fill(&mut buf).unwrap();
    let token = URL_SAFE_NO_PAD.encode(buf);
    tx.execute(
        "DELETE FROM studio_sessions WHERE expires_at<=unixepoch() OR token_hash=?",
        [cookie(&headers)],
    )?;
    tx.execute(
        "INSERT INTO studio_sessions VALUES(?, unixepoch()+?)",
        params![hash(&token), WEEK],
    )?;
    tx.commit()?;
    Ok((
        [(header::SET_COOKIE, response_cookie(&headers, &token, WEEK))],
        Json(json!({"setup_required":false,"authenticated":true,"username":username})),
    )
        .into_response())
}
async fn setup(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(c): Json<Credentials>,
) -> Result<Response> {
    tokio::task::spawn_blocking(move || credentials(s, h, c, true)).await?
}
async fn login(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(c): Json<Credentials>,
) -> Result<Response> {
    tokio::task::spawn_blocking(move || credentials(s, h, c, false)).await?
}
#[derive(Deserialize)]
struct AccountUpdate {
    username: String,
    current_password: String,
    new_password: Option<String>,
}

async fn update_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(change): Json<AccountUpdate>,
) -> Result<Json<Value>> {
    tokio::task::spawn_blocking(move || {
        let username = validate_username(&change.username)?;
        if let Some(password) = &change.new_password {
            validate_password(password)?;
        }
        let token = cookie(&headers);
        let mut db = state.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (salt, key) = tx
            .query_row(
                "SELECT salt,password_hash FROM studio_account WHERE id=1 AND EXISTS
             (SELECT 1 FROM studio_sessions WHERE token_hash=? AND expires_at>unixepoch())",
                [&token],
                |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?
            .ok_or_else(|| {
                Error::new(StatusCode::UNAUTHORIZED, "Sign in to the workspace first.")
            })?;
        if !password_matches(&change.current_password, &salt, &key) {
            return Err(Error::invalid("Your current password is incorrect."));
        }
        if let Some(password) = change.new_password {
            let (salt, key) = password_hash(&password);
            tx.execute(
                "UPDATE studio_account SET username=?,salt=?,password_hash=? WHERE id=1",
                params![username, salt, key],
            )?;
            tx.execute("DELETE FROM studio_sessions WHERE token_hash<>?", [&token])?;
        } else {
            tx.execute(
                "UPDATE studio_account SET username=? WHERE id=1",
                [username],
            )?;
        }
        tx.commit()?;
        Ok(Json(json!({"username":username})))
    })
    .await?
}
async fn logout(State(s): State<AppState>, h: HeaderMap) -> Result<Response> {
    s.db()?.execute(
        "DELETE FROM studio_sessions WHERE token_hash=?",
        [cookie(&h)],
    )?;
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, response_cookie(&h, "", 0))],
    )
        .into_response())
}
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/auth/session", get(session))
        .route("/api/auth/setup", post(setup))
        .route("/api/auth/login", post(login))
        .route("/api/auth/account", post(update_account))
        .route("/api/auth/logout", post(logout))
}
