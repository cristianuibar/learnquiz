use laravel::{http::middleware::Throttle, prelude::*};
use serde_json::json;
use utoipa::{OpenApi, ToSchema};

use crate::auth::{self, Channel, InstalledSession, SignedIn};
use crate::http::middleware::{require_org_admin, web_write};

#[derive(OpenApi)]
#[openapi(paths(
    installed_register,
    installed_login,
    installed_logout,
    capabilities,
    register,
    login,
    guest,
    refresh,
    me,
    logout,
    admin,
    web_register,
    web_login,
    web_guest,
    web_me,
    web_logout,
    forgot_password,
    reset_password
))]
pub struct Docs;

pub fn routes(route: &mut Router) {
    route.get("/api/v1/auth/capabilities", capabilities);
    route.post("/api/v1/auth/facebook/prepare", facebook_unavailable);
    route.post("/api/v1/auth/facebook/exchange", facebook_unavailable);
    route.get("/api/v1/auth/facebook/start", facebook_unavailable);
    route.get("/api/v1/auth/facebook/callback", facebook_unavailable);
    route.post("/api/auth/sign-out", installed_logout);
    route
        .middleware(Throttle::per_minute(30).bucket("auth"))
        .group(|route| {
            route.post("/api/auth/sign-up/email", installed_register);
            route.post("/api/auth/sign-in/email", installed_login);
            route.post("/api/v1/auth/register", register);
            route.post("/api/v1/auth/login", login);
            route.post("/api/v1/auth/guest", guest);
            route.post("/api/v1/auth/refresh", refresh);
            route.middleware(web_write).group(|route| {
                route.post("/auth/register", web_register);
                route.post("/auth/login", web_login);
                route.post("/auth/guest", web_guest);
                route.post("/auth/logout", web_logout);
                route.post("/auth/forgot-password", forgot_password);
                route.post("/auth/reset-password", reset_password);
            });
        });
    route.get("/auth/me", web_me);
    route.get("/api/v1/auth/me", me);
    route.post("/api/v1/auth/logout", logout);
    route.get("/api/v1/organizations/{id}/admin", admin);
}

#[laravel::input]
#[validate(anyone)]
#[derive(ToSchema)]
struct Registration {
    name: String,
    email: String,
    password: String,
}

#[laravel::input]
#[validate(anyone)]
#[derive(ToSchema)]
struct Credentials {
    email: String,
    password: String,
}

#[laravel::input]
#[validate(anyone)]
#[derive(ToSchema)]
struct Refresh {
    #[serde(rename = "refreshToken")]
    refresh_token: String,
}

#[utoipa::path(post, path = "/api/v1/auth/register", request_body = Registration,
    responses((status = 200, body = SignedIn), (status = 409), (status = 422)))]
async fn register(request: Request) -> laravel::Result<Response> {
    let input = request.json::<Registration>()?;
    Channel::Mobile
        .register(&request, input.name, input.email, input.password)
        .await
}

#[utoipa::path(post, path = "/api/v1/auth/login", request_body = Credentials,
    responses((status = 200, body = SignedIn), (status = 401), (status = 409)))]
async fn login(request: Request) -> laravel::Result<Response> {
    let input = request.json::<Credentials>()?;
    Channel::Mobile
        .login(&request, input.email, input.password)
        .await
}

#[utoipa::path(post, path = "/api/v1/auth/guest", responses((status = 200, body = SignedIn), (status = 409)))]
async fn guest(request: Request) -> laravel::Result<Response> {
    Channel::Mobile.guest(&request).await
}

#[utoipa::path(post, path = "/api/v1/auth/refresh", request_body = Refresh,
    responses((status = 200, body = SignedIn), (status = 401)))]
async fn refresh(request: Request) -> laravel::Result<Response> {
    auth::refresh(request.json::<Refresh>()?.refresh_token).await
}

#[utoipa::path(get, path = "/api/v1/auth/me", responses((status = 200, body = SignedIn), (status = 401)))]
async fn me(request: Request) -> laravel::Result<Response> {
    Ok(Channel::Mobile.require(&request).await?.profile())
}

#[utoipa::path(post, path = "/api/v1/auth/logout", responses((status = 204), (status = 401)))]
async fn logout(request: Request) -> laravel::Result<Response> {
    Channel::Mobile.logout(&request).await
}

#[utoipa::path(get, path = "/api/v1/organizations/{id}/admin", params(("id" = String, Path)),
    responses((status = 200, body = SignedIn), (status = 401), (status = 403)))]
async fn admin(request: Request) -> laravel::Result<Response> {
    Ok(require_org_admin(&request).await?.profile())
}

#[utoipa::path(post, path = "/auth/register", request_body = Registration,
    responses((status = 200, body = SignedIn), (status = 403), (status = 409), (status = 422)))]
async fn web_register(request: Request) -> laravel::Result<Response> {
    let input = request.json::<Registration>()?;
    Channel::Web
        .register(&request, input.name, input.email, input.password)
        .await
}

#[utoipa::path(post, path = "/auth/login", request_body = Credentials,
    responses((status = 200, body = SignedIn), (status = 401), (status = 403), (status = 409)))]
async fn web_login(request: Request) -> laravel::Result<Response> {
    let input = request.json::<Credentials>()?;
    Channel::Web
        .login(&request, input.email, input.password)
        .await
}

#[utoipa::path(post, path = "/auth/guest", responses((status = 200, body = SignedIn), (status = 403), (status = 409)))]
async fn web_guest(request: Request) -> laravel::Result<Response> {
    Channel::Web.guest(&request).await
}

#[utoipa::path(get, path = "/auth/me", responses((status = 200, body = SignedIn), (status = 401)))]
async fn web_me(request: Request) -> laravel::Result<Response> {
    Channel::Web
        .require(&request)
        .await?
        .renew_web(&request)
        .await
}

#[utoipa::path(post, path = "/auth/logout", responses((status = 204), (status = 401), (status = 403)))]
async fn web_logout(request: Request) -> laravel::Result<Response> {
    Channel::Web.logout(&request).await
}

#[laravel::input]
#[validate(anyone)]
#[derive(ToSchema)]
struct ForgotPassword {
    email: String,
}

#[laravel::input]
#[validate(anyone)]
#[derive(ToSchema)]
struct ResetPassword {
    token: String,
    password: String,
}

#[utoipa::path(post, path = "/auth/forgot-password", request_body = ForgotPassword,
    responses((status = 204), (status = 403), (status = 422), (status = 503)))]
async fn forgot_password(request: Request) -> laravel::Result<Response> {
    auth::recovery::request(&request.json::<ForgotPassword>()?.email).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(post, path = "/auth/reset-password", request_body = ResetPassword,
    responses((status = 204), (status = 403), (status = 422)))]
async fn reset_password(request: Request) -> laravel::Result<Response> {
    let input = request.json::<ResetPassword>()?;
    auth::recovery::reset(&input.token, input.password).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(post, path = "/api/auth/sign-up/email", request_body = Registration,
    responses((status = 200, body = InstalledSession), (status = 422)))]
async fn installed_register(request: Request) -> laravel::Result<Response> {
    let input = request.json::<Registration>()?;
    match Channel::Installed
        .register(&request, input.name, input.email, input.password)
        .await
    {
        Err(e) if e.status() == StatusCode::CONFLICT => Ok(Json(
            json!({"message":"User already exists. Use another email."}),
        )
        .into_response()
        .with_status(422)),
        result => result,
    }
}

#[utoipa::path(post, path = "/api/auth/sign-in/email", request_body = Credentials,
    responses((status = 200, body = InstalledSession), (status = 401), (status = 422)))]
async fn installed_login(request: Request) -> laravel::Result<Response> {
    let input = request.json::<Credentials>()?;
    match Channel::Installed
        .login(&request, input.email, input.password)
        .await
    {
        Err(e) if e.status() == StatusCode::UNAUTHORIZED => {
            Ok(Json(json!({"message":"Invalid email or password"}))
                .into_response()
                .with_status(401))
        }
        result => result,
    }
}

#[utoipa::path(post, path = "/api/auth/sign-out", responses((status = 200, body = Object), (status = 401)))]
async fn installed_logout(request: Request) -> laravel::Result<Response> {
    Channel::Installed.logout(&request).await
}

#[utoipa::path(get, path = "/api/v1/auth/capabilities", responses((status = 200, body = Object)))]
async fn capabilities() -> Response {
    Json(json!({"facebook":false})).with_header("cache-control", "no-store")
}

async fn facebook_unavailable() -> Response {
    Json(json!({"error":"Facebook sign-in is unavailable."}))
        .with_header("cache-control", "no-store")
        .with_status(404)
}
