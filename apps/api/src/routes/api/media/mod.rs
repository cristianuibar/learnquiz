use crate::http::controllers::media::{images, push};
use laravel::{
    http::{Method, Next, middleware},
    prelude::*,
};
use serde_json::json;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    images::item,
    images::concept,
    images::org_logo,
    images::invite_logo,
    images::diagram,
    images::transcribe
))]
pub struct Docs;

pub fn routes(route: &mut Router) {
    route.get("/media/items/{itemId}", images::item);
    route.get("/media/concepts/{conceptId}", images::concept);
    route.get("/api/org/{orgId}/logo", images::org_logo);
    route.get("/api/invites/{invitationId}/logo", images::invite_logo);
    route.middleware(mobile).group(|route| {
        route.post("/api/v1/concepts/{conceptId}/diagram", images::diagram);
        route.post(
            "/api/v1/sessions/{sessionId}/transcribe",
            images::transcribe,
        );
        route.get("/api/v1/push/settings", push::settings);
        route.put("/api/v1/push/preferences", push::preferences);
        route.put("/api/v1/push/expo", push::register);
        route.delete("/api/v1/push/expo", push::release);
        route.delete("/api/v1/push/expo/device", push::release_device);
    });
}

#[middleware]
async fn mobile(mut request: Request, next: Next) -> laravel::Result<Response> {
    if request.method() == Method::HEAD {
        return Ok(Response::new(Json(json!({"error":"Not found"}))).with_status(404));
    }
    if !request.route_is(push::release_device) && request.bearer_token().is_none() {
        return Ok(Response::new(Json(json!({"error":"Unauthorized"}))).with_status(401));
    }
    if let Err(error) = request.load_input().await {
        let message = if request.route_is(images::transcribe) {
            "Invalid form body"
        } else {
            "Invalid JSON body"
        };
        return Ok(Response::new(Json(json!({"error":message}))).with_status(error.status()));
    }
    Ok(next.run(request).await)
}
