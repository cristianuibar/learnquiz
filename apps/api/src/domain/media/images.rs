use laravel::db;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use utoipa::ToSchema;

use super::storage::{self, Object};
use crate::models::User;

pub const TOPIC_ACCESS: &str = "((t.job_role_id IS NULL AND t.learner_id = $1) OR EXISTS (
    SELECT 1 FROM member_role_assignments a
    JOIN member m ON m.organization_id = a.org_id AND m.user_id = a.user_id
    JOIN job_roles r ON r.org_id = a.org_id AND r.id = a.job_role_id
    WHERE a.user_id = $1 AND r.org_id = t.org_id AND r.id = t.job_role_id AND r.status = 'active'
))";

pub async fn stored(key: Option<&str>) -> laravel::Result<Object> {
    let key = key
        .filter(|key| !key.is_empty())
        .ok_or_else(|| laravel::abort(404))?;
    storage::get(key).await?.ok_or_else(|| laravel::abort(404))
}

pub async fn item(user: &User, id: &str) -> laravel::Result<Object> {
    let key = db::default_connection()?
        .query(db::AssertSqlSafe(format!(
            "SELECT i.payload_json -> 'image' ->> 'key'
         FROM items i JOIN topics t ON t.id = i.topic_id
         WHERE i.id = $2 AND jsonb_typeof(i.payload_json -> 'image' -> 'key') = 'string'
           AND ({TOPIC_ACCESS} OR (NOT $3 AND t.job_role_id IS NOT NULL AND EXISTS (
             SELECT 1 FROM member m WHERE m.user_id = $1 AND m.organization_id = t.org_id
               AND string_to_array(m.role, ',') && ARRAY['owner','admin']
           )))"
        )))
        .bind(&user.id)
        .bind(id)
        .bind(user.is_anonymous)
        .scalar::<String>()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    laravel::abort_unless(
        !key.is_empty()
            && key != "."
            && !key.contains("..")
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')),
        404,
    )?;
    let image = stored(Some(&format!("items/{id}/{key}"))).await?;
    let mime = image
        .content_type
        .as_deref()
        .and_then(|value| value.parse::<mime::Mime>().ok());
    laravel::abort_unless(
        mime.is_some_and(|m| m.type_() == mime::IMAGE && m.subtype() != mime::STAR),
        404,
    )?;
    Ok(image)
}

pub struct Concept {
    pub key: Option<String>,
    alt: String,
    visual: bool,
}

pub async fn concept(user: &User, id: &str) -> laravel::Result<Concept> {
    let (key, alt, visual) = db::default_connection()?.query(db::AssertSqlSafe(format!(
        "SELECT NULLIF(c.image_key, ''), COALESCE(c.image_alt, c.name || ': ' || c.summary), c.visual
         FROM concepts c JOIN topics t ON t.id = c.topic_id WHERE c.id = $2 AND {TOPIC_ACCESS}"
    ))).bind(&user.id).bind(id).select_one_as::<(Option<String>, String, bool)>().await?
        .ok_or_else(|| laravel::abort_with(404, "Concept not found"))?;
    Ok(Concept { key, alt, visual })
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Diagram {
    Ready { image: Image },
    Disabled,
    Unavailable,
}

#[derive(Serialize, ToSchema)]
pub struct Image {
    src: String,
    alt: String,
}

impl Concept {
    pub fn diagram(self, id: &str) -> Diagram {
        if self.key.is_some() {
            const COMPONENT: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
                .remove(b'-')
                .remove(b'_')
                .remove(b'.')
                .remove(b'!')
                .remove(b'~')
                .remove(b'*')
                .remove(b'\'')
                .remove(b'(')
                .remove(b')');
            let src = format!("/media/concepts/{}", utf8_percent_encode(id, COMPONENT));
            Diagram::Ready {
                image: Image { src, alt: self.alt },
            }
        } else if self.visual {
            Diagram::Unavailable
        } else {
            Diagram::Disabled
        }
    }
}

pub async fn org_logo(user: &User, org: &str) -> laravel::Result<Object> {
    laravel::abort_unless(!user.is_anonymous, 403)?;
    let (staff, member, key) = db::default_connection()?
        .query(
            r#"SELECT u.role IS NOT DISTINCT FROM 'admin', m.user_id IS NOT NULL, s.logo_key
           FROM "user" u LEFT JOIN organization o ON o.id = $2 OR o.slug = $2
           LEFT JOIN member m ON m.organization_id = o.id AND m.user_id = u.id
           LEFT JOIN org_settings s ON s.org_id = o.id WHERE u.id = $1
           ORDER BY m.user_id IS NOT NULL DESC, o.id = $2 DESC LIMIT 1"#,
        )
        .bind(&user.id)
        .bind(org)
        .select_one_as::<(bool, bool, Option<String>)>()
        .await?
        .ok_or_else(|| laravel::abort(401))?;
    laravel::abort_unless(member || staff, 403)?;
    stored(key.as_deref()).await
}

pub async fn invite_logo(id: &str) -> laravel::Result<Object> {
    let key = db::default_connection()?.query(
        "SELECT s.logo_key FROM invitation i JOIN org_settings s ON s.org_id = i.organization_id
         WHERE i.id = $1 AND s.logo_key IS NOT NULL"
    ).bind(id).scalar::<String>().await?;
    stored(key.as_deref()).await
}
