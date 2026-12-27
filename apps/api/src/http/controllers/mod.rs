pub mod learner;
pub mod media;
pub mod organizations;
pub mod web;
use laravel::{
    http::{Next, middleware},
    prelude::*,
};
use serde::Serialize;

#[derive(Serialize, utoipa::ToSchema)]
pub struct Probe {
    pub status: &'static str,
}

#[utoipa::path(get, path = "/health", responses((status = 200, body = Probe)))]
pub async fn health() -> Json<Probe> {
    Json(Probe { status: "ok" })
}

#[middleware]
pub async fn route_errors(request: Request, next: Next) -> laravel::Result<Response> {
    let mobile_path = request
        .uri()
        .path()
        .strip_prefix("/api/v1/")
        .is_some_and(|path| {
            matches!(
                path.split('/').next(),
                Some(
                    "today"
                        | "topics"
                        | "sessions"
                        | "items"
                        | "units"
                        | "concepts"
                        | "me"
                        | "push"
                )
            )
        });
    let response = next.run(request).await;
    if mobile_path
        && matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
        )
        && response.extensions().get::<V1Error>().is_none()
    {
        return Ok(
            Response::new(Json(serde_json::json!({"error":"Not found"})))
                .with_status(404)
                .with_header("cache-control", "no-store"),
        );
    }
    Ok(response)
}

#[derive(Clone)]
struct V1Error;
