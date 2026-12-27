pub mod admin;
pub mod companies;
pub mod roles;

use crate::{
    auth::{Channel, Session},
    domain::organizations::{self, Portal, error},
    models::User,
};
use laravel::prelude::*;
use serde_json::{Value, json};

pub(crate) fn request_error(response: Response, _: &laravel::Error, request: &Request) -> Response {
    let path = request.path().trim_end_matches('/');
    let resource = path
        .strip_prefix("/api/v1/")
        .and_then(|path| path.split('/').next());
    if !matches!(
        resource,
        Some("organizations" | "admin" | "invites" | "disclosure" | "session" | "branding")
    ) && !path.starts_with("/api/org/")
        && path != "/api/auth/organization/accept-invitation"
    {
        return response;
    }
    let (status, message) = match response.status().as_u16() {
        404 | 405 => (404, "Not found"),
        400 if request
            .header("content-type")
            .is_some_and(|s| s.starts_with("multipart/")) =>
        {
            (400, "Invalid form body")
        }
        400 => (400, "Invalid JSON body"),
        413 => (413, "Content too large"),
        500..=599 => (500, "Internal error"),
        _ => return response,
    };
    (
        StatusCode::from_u16(status).unwrap(),
        Json(json!({"error":message})),
    )
        .into_response()
}

fn respond(result: laravel::Result<Value>) -> laravel::Result<Response> {
    let (status, value) = match result {
        Ok(value) => (StatusCode::OK, value),
        Err(e) => {
            let status = e.status();
            let message = if status == StatusCode::INTERNAL_SERVER_ERROR {
                "Internal error".to_owned()
            } else {
                e.to_string()
            };
            if status.is_server_error() {
                laravel::report(e);
            }
            (status, json!({"error":message}))
        }
    };
    Ok((status, Json(value))
        .into_response()
        .with_header("cache-control", "private, no-store"))
}

fn param(request: &Request, key: &str) -> laravel::Result<String> {
    request
        .route(key)
        .filter(|s| !s.is_empty() && !s.contains('\0') && s.chars().count() <= 100)
        .map(str::to_owned)
        .ok_or_else(|| error(400, "Invalid identifier"))
}

fn body(request: &Request) -> laravel::Result<Value> {
    let bytes = request
        .content()
        .ok_or_else(|| error(400, "Invalid JSON body"))?;
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| error(400, "Invalid JSON body"))?;
    if !value.is_object() {
        return Err(error(400, "Body must be a JSON object"));
    }
    Ok(value)
}

async fn viewer(request: &Request, public: bool) -> laravel::Result<Option<Session>> {
    if !public && request.bearer_token().is_none() {
        return Err(error(401, "Unauthorized"));
    }
    match Channel::Mobile.require(request).await {
        Ok(session) => Ok(Some(session)),
        Err(e) if e.status() == StatusCode::UNAUTHORIZED => Ok(None),
        Err(e) => Err(e),
    }
}

async fn authenticated(request: &Request) -> laravel::Result<Session> {
    let channel = if request.path().starts_with("/web/")
        || (request.path().starts_with("/api/org/") && request.header("authorization").is_none())
    {
        Channel::Web
    } else {
        Channel::Mobile
    };
    let session = channel.require(request).await?;
    if session.user.is_anonymous {
        return Err(error(401, "Sign in first"));
    }
    Ok(session)
}

async fn account(request: &Request) -> laravel::Result<User> {
    Ok(authenticated(request).await?.user)
}

async fn staff(request: &Request) -> laravel::Result<User> {
    let user = account(request).await?;
    if !organizations::is_staff(&user).await? {
        return Err(error(403, "Staff only"));
    }
    Ok(user)
}

async fn portal(request: &Request, write: bool) -> laravel::Result<Portal> {
    organizations::portal(account(request).await?, &param(request, "orgId")?, write).await
}

#[utoipa::path(get,path="/api/v1/session",operation_id="organization_session",responses((status=200,body=Object),(status=401)))]
pub async fn session(request: Request) -> laravel::Result<Response> {
    respond(async { organizations::session(viewer(&request, false).await?).await }.await)
}

#[utoipa::path(post,path="/api/v1/disclosure",responses((status=200,body=Object),(status=400),(status=401)))]
pub async fn disclosure(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            let user = account(&request).await?;
            body(&request)?;
            organizations::disclosure(user).await
        }
        .await,
    )
}

#[utoipa::path(get,path="/api/v1/invites/{id}",params(("id"=String,Path)),responses((status=200,body=Option<Object>)))]
pub async fn invite(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            organizations::invite(&param(&request, "id")?, viewer(&request, true).await?).await
        }
        .await,
    )
}

#[utoipa::path(get,path="/api/v1/branding",responses((status=200,body=Option<Object>),(status=401)))]
pub async fn branding(request: Request) -> laravel::Result<Response> {
    respond(async { organizations::branding(viewer(&request, false).await?.as_ref()).await }.await)
}

#[utoipa::path(get,path="/api/v1/organizations/{orgId}/shell",params(("orgId"=String,Path)),responses((status=200,body=Object),(status=403)))]
pub async fn shell(request: Request) -> laravel::Result<Response> {
    respond(async { organizations::shell(&portal(&request, false).await?).await }.await)
}

#[utoipa::path(get,path="/api/v1/organizations/{orgId}/access-context",params(("orgId"=String,Path)),responses((status=200,body=Object),(status=401)))]
pub async fn access_context(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            organizations::access_context(account(&request).await?, &param(&request, "orgId")?)
                .await
        }
        .await,
    )
}
