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
    const DIAGRAM: &str = "/api/v1/concepts/{conceptId}/diagram";
    const TRANSCRIBE: &str = "/api/v1/sessions/{sessionId}/transcribe";
    const SETTINGS: &str = "/api/v1/push/settings";
    const PREFERENCES: &str = "/api/v1/push/preferences";
    const EXPO: &str = "/api/v1/push/expo";
    const DEVICE: &str = "/api/v1/push/expo/device";
    route.middleware(mobile).group(|route| {
        route.post(DIAGRAM, images::diagram);
        route.post(TRANSCRIBE, images::transcribe);
        route.get(SETTINGS, push::settings);
        route.put(PREFERENCES, push::preferences);
        route.put(EXPO, push::register);
        route.delete(EXPO, push::release);
        route.delete(DEVICE, push::release_device);
    });
    for (path, allowed) in [
        (DIAGRAM, &[Method::POST][..]),
        (TRANSCRIBE, &[Method::POST]),
        (SETTINGS, &[Method::GET]),
        (PREFERENCES, &[Method::PUT]),
        (EXPO, &[Method::PUT, Method::DELETE]),
        (DEVICE, &[Method::DELETE]),
    ] {
        let mut others = vec![
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::PATCH,
            Method::OPTIONS,
            Method::TRACE,
            Method::CONNECT,
        ];
        others.retain(|method| !allowed.contains(method));
        route.on(&others, path, not_found);
    }
}

async fn not_found() -> Response {
    Response::new(Json(json!({"error":"Not found"}))).with_status(404)
}

#[middleware]
async fn mobile(mut request: Request, next: Next) -> laravel::Result<Response> {
    if request.method() == Method::HEAD {
        return Ok(not_found().await);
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
