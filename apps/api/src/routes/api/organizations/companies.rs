use crate::http::controllers::organizations::companies as handlers;
use laravel::prelude::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    handlers::create,
    handlers::overview,
    handlers::rename,
    handlers::delete_company,
    handlers::settings,
    handlers::save_settings,
    handlers::people,
    handlers::members,
    handlers::update_member,
    handlers::remove_member,
    handlers::assign,
    handlers::unassign,
    handlers::list_roles,
    handlers::create_role,
    handlers::update_role,
    handlers::create_invitation,
    handlers::revoke,
    handlers::accept_invitation,
    handlers::accept
))]
pub struct Docs;

pub fn routes(route: &mut Router) {
    route.post("/api/v1/organizations", handlers::create);
    route.get("/api/v1/organizations/{orgId}", handlers::overview);
    route.put("/api/v1/organizations/{orgId}", handlers::rename);
    route.delete("/api/v1/organizations/{orgId}", handlers::delete_company);
    route.get("/api/v1/organizations/{orgId}/settings", handlers::settings);
    route.put(
        "/api/v1/organizations/{orgId}/settings",
        handlers::save_settings,
    );
    route.get("/api/v1/organizations/{orgId}/people", handlers::people);
    route.get("/api/v1/organizations/{orgId}/members", handlers::members);
    route.put(
        "/api/v1/organizations/{orgId}/members/{userId}",
        handlers::update_member,
    );
    route.delete(
        "/api/v1/organizations/{orgId}/members/{userId}",
        handlers::remove_member,
    );
    route.put(
        "/api/v1/organizations/{orgId}/members/{userId}/assignment",
        handlers::assign,
    );
    route.delete(
        "/api/v1/organizations/{orgId}/members/{userId}/assignment",
        handlers::unassign,
    );
    route.get("/api/v1/organizations/{orgId}/roles", handlers::list_roles);
    route.post("/api/v1/organizations/{orgId}/roles", handlers::create_role);
    route.put(
        "/api/v1/organizations/{orgId}/roles/{roleId}",
        handlers::update_role,
    );
    route.post(
        "/api/v1/organizations/{orgId}/invitations",
        handlers::create_invitation,
    );
    route.delete(
        "/api/v1/organizations/{orgId}/invitations/{invitationId}",
        handlers::revoke,
    );
    route.post(
        "/api/auth/organization/accept-invitation",
        handlers::accept_invitation,
    );
    route.post("/api/v1/invites/{id}/accept", handlers::accept);
}
