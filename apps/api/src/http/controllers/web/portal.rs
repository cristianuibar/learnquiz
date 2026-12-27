use crate::{
    domain::{
        learner,
        organizations::{self, admin, companies, error, roles},
    },
    http::{
        controllers::organizations::{admin as staff, companies as company, roles as role},
        middleware::web_write,
    },
};
use laravel::prelude::*;
use serde_json::{Value, json};

pub fn routes(route: &mut Router) {
    for uri in [
        "/org/new",
        "/join/{invitationId}",
        "/admin",
        "/admin/companies",
        "/admin/companies/{slug}",
        "/admin/users",
        "/admin/jobs",
        "/admin/flags",
        "/admin/usage",
    ] {
        route.get(uri, page);
    }
    for base in ["/org/{slug}", "/admin/companies/{slug}/portal"] {
        for suffix in [
            "",
            "/roles",
            "/roles/{roleId}",
            "/people",
            "/people/{userId}",
            "/questions",
            "/settings",
        ] {
            route.get(&format!("{base}{suffix}"), page);
        }
    }
}

pub fn actions(route: &mut Router) {
    route.middleware(web_write).group(|route| {
        route.post("/web/organizations", company::create);
        route.delete("/web/organizations/{orgId}", company::delete_company);
        route.put(
            "/web/organizations/{orgId}/settings",
            company::save_settings,
        );
        route.post(
            "/web/organizations/{orgId}/invitations",
            company::create_invitation,
        );
        route.delete(
            "/web/organizations/{orgId}/invitations/{invitationId}",
            company::revoke,
        );
        route.post("/web/invites/{id}/accept", company::accept);
        route.put(
            "/web/organizations/{orgId}/members/{userId}",
            company::update_member,
        );
        route.delete(
            "/web/organizations/{orgId}/members/{userId}",
            company::remove_member,
        );
        route.put(
            "/web/organizations/{orgId}/members/{userId}/assignment",
            company::assign,
        );
        route.delete(
            "/web/organizations/{orgId}/members/{userId}/assignment",
            company::unassign,
        );
        route.post("/web/organizations/{orgId}/roles", company::create_role);
        route.put(
            "/web/organizations/{orgId}/roles/{roleId}",
            company::update_role,
        );
        route.post(
            "/web/organizations/{orgId}/roles/{roleId}/concepts/{conceptId}/retry",
            company::retry_concept,
        );
        route.patch(
            "/web/organizations/{orgId}/roles/{roleId}/concepts/{conceptId}",
            role::concept,
        );
        route.post(
            "/web/organizations/{orgId}/roles/{roleId}/curriculum",
            role::curriculum,
        );
        route.post(
            "/web/organizations/{orgId}/roles/{roleId}/documents/{sourceId}/preview",
            role::preview,
        );
        route.post(
            "/web/organizations/{orgId}/roles/{roleId}/documents/{sourceId}/retire",
            role::retire,
        );
        route.delete(
            "/web/organizations/{orgId}/roles/{roleId}/documents/{sourceId}",
            role::remove,
        );
        route.post(
            "/web/organizations/{orgId}/questions/{itemId}/review",
            staff::review,
        );
        route.post("/web/admin/users/{userId}/ban", staff::ban);
        route.post("/web/admin/jobs/retry", staff::retry);
    });
}

#[laravel::query]
struct Filters {
    search: Option<String>,
    role: Option<String>,
    status: Option<String>,
    sort: Option<String>,
    dir: Option<String>,
    filter: Option<String>,
    offset: Option<String>,
    from: Option<String>,
    to: Option<String>,
    job: Option<String>,
    range: Option<String>,
}

async fn staff_data(request: &Request, q: Filters) -> laravel::Result<(&'static str, Value)> {
    let offset = q
        .offset
        .as_deref()
        .unwrap_or("0")
        .parse::<i64>()
        .ok()
        .filter(|o| *o >= 0)
        .ok_or_else(|| error(400, "Invalid offset"))?;
    Ok(match request.path().trim_end_matches('/') {
        "/admin" | "/admin/companies" => ("companies", admin::companies(None).await?),
        "/admin/users" => (
            "users",
            admin::users(
                q.search.as_deref().unwrap_or("").trim(),
                q.role.as_deref().unwrap_or("all"),
                q.status.as_deref().unwrap_or("all"),
                q.sort.as_deref().unwrap_or("joined"),
                q.dir.as_deref().unwrap_or("descending"),
                offset,
            )
            .await?,
        ),
        "/admin/jobs" => (
            "jobs",
            admin::jobs(q.filter.as_deref().unwrap_or("notReady"), offset).await?,
        ),
        "/admin/flags" => ("flags", admin::flags().await?),
        "/admin/usage" => {
            let today = laravel::now()
                .timestamp()
                .to_zoned_datetime(laravel::time::tz::TimeZone::UTC)
                .date();
            let days: i64 = match q.range.as_deref() {
                Some("7") => 7,
                Some("90") => 90,
                _ => 30,
            };
            let from = q
                .from
                .unwrap_or_else(|| (today - (days - 1).days()).to_string());
            let to = q.to.unwrap_or_else(|| today.to_string());
            (
                "usage",
                admin::usage(&from, &to, q.job.filter(|job| !job.is_empty())).await?,
            )
        }
        _ => (
            "company",
            admin::companies(request.route("slug").map(str::to_owned)).await?,
        ),
    })
}

pub async fn page(request: Request) -> laravel::Result<Response> {
    let viewer = super::session(&request)?.viewer.clone();
    if let Some(id) = request.route("invitationId") {
        let invite = organizations::invite(id, viewer).await?;
        return Ok(super::render(
            "Portal",
            json!({"screen":"join","id":id,"content":invite}),
        ));
    }
    let Some(session) = viewer.filter(|s| !s.user.is_anonymous) else {
        return Ok(Redirect::to(format!(
            "/sign-in?redirect={}",
            percent_encoding::utf8_percent_encode(
                request.path(),
                percent_encoding::NON_ALPHANUMERIC
            )
        ))
        .into_response());
    };
    let path = request
        .path()
        .trim_matches('/')
        .split('/')
        .collect::<Vec<_>>();
    let staff = path[0] == "admin";
    if staff && !organizations::is_staff(&session.user).await? {
        return Err(error(403, "Staff only"));
    }
    let q = request.query::<Filters>().await?;
    let suffix = match path.as_slice() {
        ["org", "new"] => {
            return Ok(super::render("Portal", json!({"screen":"new"})));
        }
        ["org", _, suffix @ ..] | ["admin", "companies", _, "portal", suffix @ ..] => suffix,
        _ if staff => {
            let actor = admin::session(session.user).await?;
            let (screen, content) = staff_data(&request, q).await?;
            return Ok(super::render(
                "Portal",
                json!({"screen":screen,"staff":actor,"content":content}),
            ));
        }
        _ => return Err(error(404, "Not found")),
    };
    let slug = request.route("slug").or_abort(404)?;
    let mut access = organizations::portal(session.user, slug, false).await?;
    access.read_only |= staff;
    let shell = organizations::shell(&access).await?;
    let (screen, content) = match suffix {
        [] => ("overview", companies::overview(access).await?),
        ["people"] => {
            let members = companies::members(&access).await?;
            let mut list = companies::people(access).await?;
            list["members"] = members["members"].clone();
            ("people", list)
        }
        ["people", _] => (
            "person",
            learner::member_profile(&access, request.route("userId").or_abort(404)?)
                .await
                .map_err(|e| error(e.status, &e.message))?,
        ),
        ["roles"] => ("roles", companies::list_roles(access).await?),
        ["roles", _] => (
            "role",
            roles::detail(
                &access.org_id,
                request.route("roleId").or_abort(404)?,
                access.read_only,
            )
            .await?,
        ),
        ["questions"] => (
            "questions",
            admin::questions(&access.org_id, access.read_only, q.role).await?,
        ),
        ["settings"] => ("settings", companies::settings(access).await?),
        _ => return Err(error(404, "Not found")),
    };
    Ok(super::render(
        "Portal",
        json!({"screen":screen,"shell":shell,"content":content}),
    ))
}
