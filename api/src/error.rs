use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
#[derive(Debug)]
pub struct Error(pub StatusCode, pub Value);
pub type Result<T> = std::result::Result<T, Error>;
impl Error {
    pub fn new(status: StatusCode, message: impl Into<Value>) -> Self {
        Self(status, message.into())
    }
    pub fn invalid(msg: impl Into<Value>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, msg)
    }
    pub fn missing(msg: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, msg)
    }
    pub fn conflict(msg: impl Into<Value>) -> Self {
        Self::new(StatusCode::CONFLICT, msg)
    }
    pub fn upstream(msg: &str) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, msg)
    }
    pub fn unavailable(msg: &str) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, msg)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.0, self.1)
    }
}
impl std::error::Error for Error {}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"detail":self.1}))).into_response()
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        eprintln!("I/O: {e}");
        Self::conflict(
            "Could not access the file. Check the directory, permissions, and free space.",
        )
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("SQLite: {e}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not read or save workspace data.",
        )
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::invalid(format!("The data format is invalid. {e}"))
    }
}
impl From<reqwest::Error> for Error {
    fn from(_: reqwest::Error) -> Self {
        Self::upstream("Could not connect to the instance. Check the connection and try again.")
    }
}
impl From<tokio::task::JoinError> for Error {
    fn from(e: tokio::task::JoinError) -> Self {
        eprintln!("worker: {e}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not complete the action.",
        )
    }
}
