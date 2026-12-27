use crate::http::controllers::organizations::roles;
use laravel::prelude::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    roles::detail,
    roles::concept,
    roles::curriculum,
    roles::upload,
    roles::preview,
    roles::retire,
    roles::remove
))]
pub struct Docs;

pub fn routes(route: &mut Router) {
    route.post("/api/org/{orgId}/roles/{roleId}/documents", roles::upload);
    route.get(
        "/api/v1/organizations/{orgId}/roles/{roleId}",
        roles::detail,
    );
    route.patch(
        "/api/v1/organizations/{orgId}/roles/{roleId}/concepts/{conceptId}",
        roles::concept,
    );
    route.post(
        "/api/v1/organizations/{orgId}/roles/{roleId}/curriculum",
        roles::curriculum,
    );
    route.post(
        "/api/v1/organizations/{orgId}/roles/{roleId}/documents/{sourceId}/preview",
        roles::preview,
    );
    route.post(
        "/api/v1/organizations/{orgId}/roles/{roleId}/documents/{sourceId}/retire",
        roles::retire,
    );
    route.delete(
        "/api/v1/organizations/{orgId}/roles/{roleId}/documents/{sourceId}",
        roles::remove,
    );
}
