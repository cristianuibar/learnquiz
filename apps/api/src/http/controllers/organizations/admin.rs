use super::{body, param, portal, respond, staff};
use crate::domain::organizations::{admin, error};
use laravel::prelude::*;

#[utoipa::path(get, path="/api/v1/admin/session", operation_id="admin_session", responses((status=200,body=Object), (status=403)))]
pub async fn session(request: Request) -> laravel::Result<Response> {
    respond(async { admin::session(staff(&request).await?).await }.await)
}

#[utoipa::path(get, path="/api/v1/admin/companies", responses((status=200,body=[Object]), (status=403)))]
pub async fn companies(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            staff(&request).await?;
            admin::companies(None).await
        }
        .await,
    )
}

#[utoipa::path(get, path="/api/v1/admin/companies/{slug}", params(("slug"=String,Path)), responses((status=200,body=Object), (status=403), (status=404)))]
pub async fn company(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            staff(&request).await?;
            admin::companies(Some(param(&request, "slug")?)).await
        }
        .await,
    )
}

#[laravel::query]
struct UserQuery {
    search: Option<String>,
    role: Option<String>,
    status: Option<String>,
    sort: Option<String>,
    dir: Option<String>,
    offset: Option<String>,
}

fn offset(value: Option<String>) -> laravel::Result<i64> {
    value
        .as_deref()
        .unwrap_or("0")
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= 0)
        .ok_or_else(|| error(400, "Invalid offset"))
}

#[utoipa::path(get, path="/api/v1/admin/users", params(("search"=Option<String>,Query),("role"=Option<String>,Query),("status"=Option<String>,Query),("sort"=Option<String>,Query),("dir"=Option<String>,Query),("offset"=Option<i64>,Query)), responses((status=200,body=Object), (status=403)))]
pub async fn users(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            staff(&request).await?;
            let q = request.query::<UserQuery>().await?;
            admin::users(
                q.search.as_deref().unwrap_or("").trim(),
                q.role.as_deref().unwrap_or("all"),
                q.status.as_deref().unwrap_or("all"),
                q.sort.as_deref().unwrap_or("joined"),
                q.dir.as_deref().unwrap_or("descending"),
                offset(q.offset)?,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(post, path="/api/v1/admin/users/{userId}/ban", params(("userId"=String,Path)), request_body=Object, responses((status=200,description="null"), (status=400), (status=403)))]
pub async fn ban(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            let actor = staff(&request).await?;
            admin::ban(&actor.id, &param(&request, "userId")?, body(&request)?).await
        }
        .await,
    )
}

#[utoipa::path(get, path="/api/v1/admin/flags", responses((status=200,body=Object), (status=403)))]
pub async fn flags(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            staff(&request).await?;
            admin::flags().await
        }
        .await,
    )
}

#[laravel::query]
struct JobQuery {
    filter: Option<String>,
    offset: Option<String>,
}

#[utoipa::path(get, path="/api/v1/admin/jobs", params(("filter"=Option<String>,Query),("offset"=Option<i64>,Query)), responses((status=200,body=Object), (status=403)))]
pub async fn jobs(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            staff(&request).await?;
            let q = request.query::<JobQuery>().await?;
            admin::jobs(q.filter.as_deref().unwrap_or("notReady"), offset(q.offset)?).await
        }
        .await,
    )
}

#[utoipa::path(post, path="/api/v1/admin/jobs/retry", request_body=Object, responses((status=200,body=Object),(status=400), (status=403), (status=503)))]
pub async fn retry(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            staff(&request).await?;
            admin::retry(body(&request)?).await
        }
        .await,
    )
}

#[laravel::query]
struct UsageQuery {
    from: String,
    to: String,
    job: Option<String>,
}

#[utoipa::path(get, path="/api/v1/admin/usage", params(("from"=String,Query),("to"=String,Query),("job"=Option<String>,Query)), responses((status=200,body=Object), (status=400), (status=403)))]
pub async fn usage(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            staff(&request).await?;
            let q = request.query::<UsageQuery>().await?;
            admin::usage(&q.from, &q.to, q.job).await
        }
        .await,
    )
}

#[laravel::query]
struct QuestionsQuery {
    #[serde(rename = "roleId")]
    role_id: Option<String>,
}

#[utoipa::path(get, path="/api/v1/organizations/{orgId}/questions", params(("orgId"=String,Path),("roleId"=Option<String>,Query)), responses((status=200,body=Object), (status=403), (status=404)))]
pub async fn questions(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            let access = portal(&request, false).await?;
            admin::questions(
                &access.org_id,
                access.read_only,
                request.query::<QuestionsQuery>().await?.role_id,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(post, path="/api/v1/organizations/{orgId}/questions/{itemId}/review", params(("orgId"=String,Path),("itemId"=String,Path)), request_body=Object, responses((status=200,body=Object), (status=400), (status=403), (status=404), (status=409)))]
pub async fn review(request: Request) -> laravel::Result<Response> {
    respond(
        async {
            let access = portal(&request, true).await?;
            admin::review(&access, &param(&request, "itemId")?, body(&request)?).await
        }
        .await,
    )
}
