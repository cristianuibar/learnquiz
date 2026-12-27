use laravel::{http::UploadedFile, prelude::*};
use serde_json::json;

use super::{json_body, respond};
use crate::auth::Channel;
use crate::domain::media::{
    images::{self, Diagram},
    storage::Object,
};
use crate::models::User;

async fn viewer(request: &Request) -> laravel::Result<User> {
    let channel = if request.header("authorization").is_some() {
        Channel::Mobile
    } else {
        Channel::Web
    };
    Ok(channel.require(request).await?.user)
}

fn path<'a>(request: &'a Request, name: &str) -> laravel::Result<&'a str> {
    request
        .route(name)
        .filter(|id| !id.is_empty() && !id.contains('\0'))
        .ok_or_else(|| laravel::abort_with(404, "Not found"))
}

fn image(result: laravel::Result<Object>, missing: &'static str) -> Response {
    match result {
        Ok(object) => Response::new(object.bytes)
            .with_header(
                "content-type",
                object
                    .content_type
                    .as_deref()
                    .unwrap_or("application/octet-stream"),
            )
            .with_header("x-content-type-options", "nosniff"),
        Err(error) => match error.status() {
            StatusCode::UNAUTHORIZED => Response::new("Sign in first").with_status(401),
            StatusCode::FORBIDDEN => Response::new("Forbidden").with_status(403),
            StatusCode::NOT_FOUND => Response::new(missing).with_status(404),
            _ => Response::new("Internal error").with_status(500),
        },
    }
}

#[utoipa::path(get, path = "/media/items/{itemId}", params(("itemId" = String, Path)),
    responses((status = 200, body = Vec<u8>, content_type = "image/*"), (status = 401), (status = 404)))]
pub async fn item(request: Request) -> Response {
    let result =
        async { images::item(&viewer(&request).await?, path(&request, "itemId")?).await }.await;
    let response = image(result, "Image not found");
    if !response.status().is_success() {
        return response;
    }
    response
        .with_header("cache-control", "private, max-age=86400")
        .with_header(
            "content-security-policy",
            "default-src 'none'; style-src 'unsafe-inline'; sandbox",
        )
}

#[utoipa::path(get, path = "/media/concepts/{conceptId}", params(("conceptId" = String, Path)),
    responses((status = 200, body = Vec<u8>, content_type = "image/png"), (status = 401), (status = 404)))]
pub async fn concept(request: Request) -> Response {
    let result = async {
        let concept =
            images::concept(&viewer(&request).await?, path(&request, "conceptId")?).await?;
        images::stored(concept.key.as_deref()).await
    }
    .await;
    let response = image(result, "Diagram not found");
    if !response.status().is_success() {
        return response;
    }
    response
        .with_header("content-type", "image/png")
        .with_header("cache-control", "private, max-age=86400")
}

fn logo(result: laravel::Result<Object>) -> Response {
    image(result, "Logo not found")
        .with_header("cache-control", "private, no-store")
        .with_header("content-security-policy", "default-src 'none'; sandbox")
}

#[utoipa::path(get, path = "/api/org/{orgId}/logo", params(("orgId" = String, Path)),
    responses((status = 200, body = Vec<u8>, content_type = "image/*"), (status = 401), (status = 403), (status = 404)))]
pub async fn org_logo(request: Request) -> Response {
    logo(async { images::org_logo(&viewer(&request).await?, path(&request, "orgId")?).await }.await)
}

#[utoipa::path(get, path = "/api/invites/{invitationId}/logo", params(("invitationId" = String, Path)),
    responses((status = 200, body = Vec<u8>, content_type = "image/*"), (status = 404)))]
pub async fn invite_logo(request: Request) -> Response {
    logo(async { images::invite_logo(path(&request, "invitationId")?).await }.await)
}

#[utoipa::path(post, path = "/api/v1/concepts/{conceptId}/diagram", params(("conceptId" = String, Path)),
    responses((status = 200, body = Diagram), (status = 400), (status = 401), (status = 404)))]
pub async fn diagram(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            laravel::abort_unless(request.bearer_token().is_some(), 401)?;
            json_body(&request)?;
            let user = Channel::Mobile.require(&request).await?.user;
            let id = path(&request, "conceptId")?;
            let diagram = images::concept(&user, id).await?.diagram(id);
            if matches!(diagram, Diagram::Unavailable) {
                crate::jobs::generation::diagram::request(&user.id, id).await?;
            }
            Ok(json!(diagram))
        }
        .await,
    )
}

#[laravel::input]
#[validate(anyone)]
#[derive(utoipa::ToSchema)]
struct Recording {
    #[serde(rename = "itemId")]
    #[validate(min_length(1))]
    item_id: String,
    #[schema(value_type = String, format = Binary)]
    audio: UploadedFile,
}

#[utoipa::path(post, path = "/api/v1/sessions/{sessionId}/transcribe", params(("sessionId" = String, Path)),
    request_body(content = Recording, content_type = "multipart/form-data"),
    responses((status = 400), (status = 401), (status = 404, description = "Voice answers are unavailable. Type your answer instead.")))]
pub async fn transcribe(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            laravel::abort_unless(request.bearer_token().is_some(), 401)?;
            path(&request, "sessionId")?;
            if !request
                .header("content-type")
                .and_then(|v| v.split_once(';'))
                .is_some_and(|(mime, _)| mime.trim().eq_ignore_ascii_case("multipart/form-data"))
            {
                return Err(laravel::abort_with(400, "Body must be multipart/form-data"));
            }
            request
                .validate::<Recording>()
                .await
                .map_err(|_| laravel::abort_with(400, "Invalid form body"))?;
            Channel::Mobile.require(&request).await?;
            Err(laravel::abort_with(
                404,
                "Voice answers are unavailable. Type your answer instead.",
            ))
        }
        .await,
    )
}
