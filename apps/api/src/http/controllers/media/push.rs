use laravel::prelude::*;
use serde::{Deserialize, de::DeserializeOwned};
use utoipa::{OpenApi, ToSchema};

use super::{json_body, respond};
use crate::{
    auth::Channel,
    domain::media::push::{self, Preferences},
};

#[derive(OpenApi)]
#[openapi(paths(settings, preferences, register, release, release_device))]
pub struct Docs;

async fn account(request: &Request) -> laravel::Result<String> {
    let user = Channel::Mobile.require(request).await?.user;
    if user.is_anonymous {
        return Err(laravel::abort_with(403, "Create an account first"));
    }
    Ok(user.id)
}

fn body<T: DeserializeOwned>(request: &Request, optional: &[&str]) -> laravel::Result<T> {
    let object = json_body(request)?;
    laravel::abort_if(
        optional
            .iter()
            .any(|key| object.get(key).is_some_and(serde_json::Value::is_null)),
        400,
    )?;
    serde_json::from_value(object).map_err(|_| laravel::abort(400))
}

#[derive(Deserialize, ToSchema)]
struct ExpoRegistration {
    token: String,
    timezone: Option<String>,
    credential: Option<String>,
}

#[derive(Deserialize, ToSchema)]
struct ExpoRelease {
    endpoint: String,
}

#[derive(Deserialize, ToSchema)]
struct DeviceRelease {
    endpoint: String,
    credential: String,
}

#[utoipa::path(get,path="/api/v1/push/settings", responses((status=200,description="Effective push preferences, company hours, learning schedule and web endpoints"),(status=401),(status=403)))]
pub async fn settings(request: Request) -> laravel::Result<Response> {
    respond(async { push::settings(&account(&request).await?).await }.await)
}

#[utoipa::path(put,path="/api/v1/push/preferences", request_body=Preferences, responses((status=200,description="Preferences saved"),(status=400),(status=401),(status=403)))]
pub async fn preferences(request: Request) -> laravel::Result<Response> {
    respond(async { push::save(&account(&request).await?, body(&request, &["days"])?).await }.await)
}

#[utoipa::path(put,path="/api/v1/push/expo", operation_id="register_expo", request_body=ExpoRegistration, responses((status=200,description="Device subscribed"),(status=400),(status=401),(status=403),(status=409,description="Credential already released")))]
pub async fn register(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            let user = account(&request).await?;
            let data: ExpoRegistration = body(&request, &["timezone", "credential"])?;
            push::register(
                &user,
                &data.token,
                data.timezone.as_deref().unwrap_or("UTC"),
                data.credential.as_deref(),
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(delete,path="/api/v1/push/expo", request_body=ExpoRelease, responses((status=200,description="Legacy release result"),(status=400),(status=401),(status=403)))]
pub async fn release(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            let user = account(&request).await?;
            push::release(&user, &body::<ExpoRelease>(&request, &[])?.endpoint).await
        }
        .await,
    )
}

#[utoipa::path(delete,path="/api/v1/push/expo/device", request_body=DeviceRelease, responses((status=200,description="Credential revoked and matching device released"),(status=400)))]
pub async fn release_device(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            let data: DeviceRelease = body(&request, &[])?;
            push::release_device(&data.endpoint, &data.credential).await
        }
        .await,
    )
}
