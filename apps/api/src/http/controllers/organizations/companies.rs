use super::{authenticated, body, param, portal, respond};
use crate::domain::organizations::{companies, error};
use laravel::{http::UploadedFile, prelude::*};
use serde_json::json;

#[derive(serde::Deserialize, laravel::validation::Validate, utoipa::ToSchema)]
#[validate(anyone)]
#[serde(rename_all = "camelCase")]
struct SettingsForm {
    name: String,
    timezone: String,
    days: Vec<u8>,
    start: String,
    end: String,
    accent: Option<String>,
    remove_logo: Option<String>,
    #[schema(value_type = Option<String>, format = Binary)]
    logo: Option<UploadedFile>,
}

#[utoipa::path(post,path="/api/v1/organizations",request_body=Object,responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn create(request: Request) -> laravel::Result<Response> {
    respond(
        async { companies::create(authenticated(&request).await?, body(&request)?).await }.await,
    )
}

#[utoipa::path(get,path="/api/v1/organizations/{orgId}",params(("orgId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403)))]
pub async fn overview(request: Request) -> laravel::Result<Response> {
    respond(async { companies::overview(portal(&request, false).await?).await }.await)
}

#[utoipa::path(put,path="/api/v1/organizations/{orgId}",params(("orgId"=String,Path)),request_body=Object,responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn rename(request: Request) -> laravel::Result<Response> {
    respond(async { companies::rename(portal(&request, true).await?, body(&request)?).await }.await)
}

#[utoipa::path(delete,path="/api/v1/organizations/{orgId}",params(("orgId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn delete_company(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            body(&request)?;
            companies::delete_company(portal(&request, true).await?).await
        }
        .await,
    )
}

#[utoipa::path(get,path="/api/v1/organizations/{orgId}/settings",operation_id="organization_settings",params(("orgId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403)))]
pub async fn settings(request: Request) -> laravel::Result<Response> {
    respond(async { companies::settings(portal(&request, false).await?).await }.await)
}

#[utoipa::path(put,path="/api/v1/organizations/{orgId}/settings",params(("orgId"=String,Path)),
    request_body(description="Send workingHours with days, start and end in JSON. Multipart forms use days[] for each weekday, start, end and an optional logo.",
        content((Object="application/json"),(SettingsForm="multipart/form-data"))),
    responses((status=200,description="Saved"),(status=401),(status=403),(status=400)))]
pub async fn save_settings(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            let portal = portal(&request, true).await?;
            let (input, logo) = if request
                .header("content-type")
                .is_some_and(|t| t.starts_with("multipart/form-data"))
            {
                let form = request
                    .validate::<SettingsForm>()
                    .await
                    .map_err(|_| error(400, "Invalid company settings form"))?;
                let input = json!({
                    "name":form.name,"timezone":form.timezone,
                    "workingHours":{"days":form.days,"start":form.start,"end":form.end},
                    "accent":form.accent,"removeLogo":form.remove_logo
                });
                (input, form.logo)
            } else {
                (body(&request)?, None)
            };
            companies::save_settings(portal, input, logo).await
        }
        .await,
    )
}

#[utoipa::path(get,path="/api/v1/organizations/{orgId}/people",params(("orgId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403)))]
pub async fn people(request: Request) -> laravel::Result<Response> {
    respond(async { companies::people(portal(&request, false).await?).await }.await)
}

#[utoipa::path(get,path="/api/v1/organizations/{orgId}/members",params(("orgId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403)))]
pub async fn members(request: Request) -> laravel::Result<Response> {
    respond(async { companies::members(&portal(&request, false).await?).await }.await)
}

#[utoipa::path(put,path="/api/v1/organizations/{orgId}/members/{userId}",params(("orgId"=String,Path),("userId"=String,Path)),request_body=Object,responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn update_member(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            companies::change_member(
                portal(&request, true).await?,
                param(&request, "userId")?,
                Some(body(&request)?),
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(delete,path="/api/v1/organizations/{orgId}/members/{userId}",params(("orgId"=String,Path),("userId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn remove_member(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            body(&request)?;
            companies::change_member(
                portal(&request, true).await?,
                param(&request, "userId")?,
                None,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(put,path="/api/v1/organizations/{orgId}/members/{userId}/assignment",params(("orgId"=String,Path),("userId"=String,Path)),request_body=Object,responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn assign(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            companies::assignment(
                portal(&request, true).await?,
                param(&request, "userId")?,
                Some(body(&request)?),
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(delete,path="/api/v1/organizations/{orgId}/members/{userId}/assignment",params(("orgId"=String,Path),("userId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn unassign(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            body(&request)?;
            companies::assignment(
                portal(&request, true).await?,
                param(&request, "userId")?,
                None,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(get,path="/api/v1/organizations/{orgId}/roles",params(("orgId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403)))]
pub async fn list_roles(request: Request) -> laravel::Result<Response> {
    respond(async { companies::list_roles(portal(&request, false).await?).await }.await)
}

#[utoipa::path(post,path="/api/v1/organizations/{orgId}/roles",params(("orgId"=String,Path)),request_body=Object,responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn create_role(request: Request) -> laravel::Result<Response> {
    respond(
        async { companies::save_role(portal(&request, true).await?, None, body(&request)?).await }
            .await,
    )
}

#[utoipa::path(put,path="/api/v1/organizations/{orgId}/roles/{roleId}",params(("orgId"=String,Path),("roleId"=String,Path)),request_body=Object,responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn update_role(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            companies::save_role(
                portal(&request, true).await?,
                Some(param(&request, "roleId")?),
                body(&request)?,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(post,path="/api/v1/organizations/{orgId}/invitations",params(("orgId"=String,Path)),request_body=Object,responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn create_invitation(request: Request) -> laravel::Result<Response> {
    respond(async { companies::invite(portal(&request, true).await?, body(&request)?).await }.await)
}

#[utoipa::path(delete,path="/api/v1/organizations/{orgId}/invitations/{invitationId}",params(("orgId"=String,Path),("invitationId"=String,Path)),responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn revoke(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            body(&request)?;
            companies::revoke(
                portal(&request, true).await?,
                param(&request, "invitationId")?,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(post,path="/api/auth/organization/accept-invitation",request_body=Object,responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn accept_invitation(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            companies::accept(
                authenticated(&request).await?,
                body(&request)?["invitationId"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 100 && !s.contains('\0'))
                    .ok_or_else(|| error(400, "Invalid invitationId"))?
                    .to_owned(),
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(post,path="/api/v1/invites/{id}/accept",params(("id"=String,Path)),responses((status=200,body=Object),(status=401),(status=403),(status=400),(status=409)))]
pub async fn accept(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            body(&request)?;
            companies::accept(authenticated(&request).await?, param(&request, "id")?).await
        }
        .await,
    )
}

pub async fn retry_concept(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            companies::retry_concept(
                portal(&request, true).await?,
                &param(&request, "roleId")?,
                &param(&request, "conceptId")?,
            )
            .await
        }
        .await,
    )
}
