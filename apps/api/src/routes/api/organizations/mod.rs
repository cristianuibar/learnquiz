mod admin;
mod companies;
mod roles;

use crate::http::controllers::organizations as handlers;
use laravel::prelude::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    handlers::session,
    handlers::disclosure,
    handlers::invite,
    handlers::branding,
    handlers::shell,
    handlers::access_context
))]
struct Docs;

pub fn docs() -> utoipa::openapi::OpenApi {
    let mut doc = Docs::openapi();
    doc.merge(admin::Docs::openapi());
    doc.merge(companies::Docs::openapi());
    doc.merge(roles::Docs::openapi());
    doc
}

pub fn routes(route: &mut Router) {
    route.get("/api/v1/session", handlers::session);
    route.post("/api/v1/disclosure", handlers::disclosure);
    route.get("/api/v1/invites/{id}", handlers::invite);
    route.get("/api/v1/branding", handlers::branding);
    route.get("/api/v1/organizations/{orgId}/shell", handlers::shell);
    route.get(
        "/api/v1/organizations/{orgId}/access-context",
        handlers::access_context,
    );
    admin::routes(route);
    companies::routes(route);
    roles::routes(route);
}
