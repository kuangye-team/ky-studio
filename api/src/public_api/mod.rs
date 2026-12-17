//! Versioned HTTP surface for personal scripts and API clients.
mod assets;
mod capabilities;
mod jobs;
mod reference;

use crate::{AppState, tokens};
use axum::{Router, middleware};
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa_axum::router::OpenApiRouter;

pub(crate) fn routes(state: AppState) -> Router<AppState> {
    let (api, mut spec) = OpenApiRouter::new()
        .merge(assets::routes())
        .merge(capabilities::routes())
        .merge(jobs::routes())
        .split_for_parts();
    spec.info = utoipa::openapi::Info::new("Skiff API", "1");
    spec.info.description = Some(concat!(
        "Create a token in [Developer Center](/#/developer). Read-only tokens can browse media, ",
        "inspect jobs and validate settings. Full access also allows uploads, deletion, generation ",
        "and cancellation. All tokens act on the personal workspace. Jobs use the active engine.\n\n",
        "Send the token in the Authorization header as `Bearer <token>`. ",
        "A missing, expired or revoked token returns 401. A read-only token used for a write returns 403. ",
        "Validation errors return 422. Errors include a `detail` field."
    ).into());
    spec.servers = Some(vec![utoipa::openapi::Server::new("/api/v1")]);
    spec.components
        .get_or_insert_with(Default::default)
        .add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
    spec.security = Some(vec![utoipa::openapi::security::SecurityRequirement::new(
        "bearer",
        Vec::<String>::new(),
    )]);
    Router::new()
        .nest(
            "/api/v1",
            api.route_layer(middleware::from_fn_with_state(state, tokens::guard)),
        )
        .route("/api/v1/openapi.json", reference::documents(spec))
}
