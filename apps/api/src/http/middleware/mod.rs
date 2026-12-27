use laravel::db;
use laravel::http::{Next, Request, Response, middleware};

use crate::auth::{Channel, Session};

#[middleware]
pub async fn web_write(request: Request, next: Next) -> laravel::Result<Response> {
    laravel::abort_unless(request.ajax(), 403)?;
    Ok(next.run(request).await)
}

pub async fn require_org_admin(request: &Request) -> laravel::Result<Session> {
    let session = Channel::Mobile.require(request).await?;
    let org = request.route("id").ok_or_else(|| laravel::abort(404))?;
    let role = db::default_connection()?
        .query("SELECT role FROM member WHERE organization_id = $1 AND user_id = $2")
        .bind(org)
        .bind(&session.user.id)
        .scalar::<String>()
        .await?
        .ok_or_else(|| laravel::abort(403))?;
    laravel::abort_unless(
        !session.user.is_anonymous
            && role
                .split(',')
                .any(|role| matches!(role, "owner" | "admin")),
        403,
    )?;
    Ok(session)
}

#[derive(Clone)]
pub struct PageSession {
    pub viewer: Option<Session>,
    pub auth: serde_json::Value,
    pub branding: serde_json::Value,
}

#[middleware]
pub async fn page_session(mut request: Request, next: Next) -> laravel::Result<Response> {
    use crate::domain::organizations;
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

    let session = match Channel::Web.require(&request).await {
        Ok(session) => Some(session),
        Err(error) if error.status().as_u16() == 401 => None,
        Err(error) => return Err(error),
    };
    let path = request.uri().path().trim_end_matches('/');
    let destination = request.uri().path_and_query().map_or("/", |p| p.as_str());
    let redirect = |page: &str| {
        let target = utf8_percent_encode(destination, NON_ALPHANUMERIC);
        Response::new("")
            .with_status(302)
            .with_header("location", format!("{page}?redirect={target}"))
            .with_header("cache-control", "private, no-store")
    };
    if session.is_none()
        && !matches!(
            path,
            "" | "/start"
                | "/sign-in"
                | "/login"
                | "/register"
                | "/forgot-password"
                | "/reset-password"
        )
        && !path.starts_with("/join/")
    {
        request.session()?.flash("notice", "Sign in to continue.");
        return Ok(redirect("/sign-in"));
    }
    let branding = organizations::branding(session.as_ref()).await?;
    let auth = organizations::session(session.clone()).await?;
    if auth["needsDisclosure"] == true && !matches!(path, "/welcome" | "/reset-password") {
        return Ok(redirect("/welcome"));
    }
    request.extensions_mut().insert(PageSession {
        viewer: session,
        auth,
        branding,
    });
    Ok(next
        .run(request)
        .await
        .with_header("cache-control", "private, no-store"))
}
