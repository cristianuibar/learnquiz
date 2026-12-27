use crate::http::controllers::organizations::admin;
use laravel::prelude::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    admin::session,
    admin::companies,
    admin::company,
    admin::users,
    admin::ban,
    admin::flags,
    admin::jobs,
    admin::retry,
    admin::usage,
    admin::questions,
    admin::review
))]
pub struct Docs;

pub fn routes(route: &mut Router) {
    route.get("/api/v1/admin/session", admin::session);
    route.get("/api/v1/admin/companies", admin::companies);
    route.get("/api/v1/admin/companies/{slug}", admin::company);
    route.get("/api/v1/admin/users", admin::users);
    route.post("/api/v1/admin/users/{userId}/ban", admin::ban);
    route.get("/api/v1/admin/flags", admin::flags);
    route.get("/api/v1/admin/jobs", admin::jobs);
    route.post("/api/v1/admin/jobs/retry", admin::retry);
    route.get("/api/v1/admin/usage", admin::usage);
    route.get("/api/v1/organizations/{orgId}/questions", admin::questions);
    route.post(
        "/api/v1/organizations/{orgId}/questions/{itemId}/review",
        admin::review,
    );
}
