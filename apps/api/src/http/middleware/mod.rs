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
