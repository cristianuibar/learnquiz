mod password;
mod tokens;

use laravel::{db, prelude::*};
use serde::Serialize;
use utoipa::ToSchema;

use crate::models::User;
use tokens::{Purpose, SESSION_SECONDS, digest};

const COOKIE: &str = "learnquiz_session";

#[derive(Clone, Copy)]
pub enum Channel {
    Web,
    Mobile,
}

pub struct Session {
    id: String,
    pub user: User,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignedIn {
    user: User,
    #[serde(skip_serializing_if = "Option::is_none")]
    access_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
}

impl Session {
    pub fn profile(self) -> Response {
        Json(SignedIn {
            user: self.user,
            access_token: None,
            refresh_token: None,
        })
        .with_header("cache-control", "no-store")
    }
}

impl Channel {
    pub async fn require(self, request: &Request) -> laravel::Result<Session> {
        let connection = db::default_connection()?;
        let query = match self {
            Self::Web => {
                let cookie = request.cookie(COOKIE).ok_or_else(|| laravel::abort(401))?;
                connection
                    .query(
                        r#"SELECT s.id, u.id, u.email, u.name, u.is_anonymous
                       FROM session s JOIN "user" u ON s.user_id = u.id
                       WHERE s.kind = 'web' AND s.token = $1 AND s.expires_at > now()
                       AND (NOT u.banned OR u.ban_expires <= now())"#,
                    )
                    .bind(digest(&cookie))
            }
            Self::Mobile => {
                let token = request.bearer_token().ok_or_else(|| laravel::abort(401))?;
                let claims = tokens::verify(token, Purpose::Access)?;
                connection
                    .query(
                        r#"SELECT s.id, u.id, u.email, u.name, u.is_anonymous
                       FROM session s JOIN "user" u ON s.user_id = u.id
                       WHERE s.kind = 'mobile' AND s.id = $1 AND u.id = $2 AND s.expires_at > now()
                       AND (NOT u.banned OR u.ban_expires <= now())"#,
                    )
                    .bind(claims.sid)
                    .bind(claims.sub)
            }
        };
        let (session, id, email, name, is_anonymous) = query
            .select_one_as::<(String, String, String, String, bool)>()
            .await?
            .ok_or_else(|| laravel::abort(401))?;
        Ok(Session {
            id: session,
            user: User {
                id,
                email,
                name,
                is_anonymous,
            },
        })
    }

    async fn issue(self, tx: &mut db::Transaction<'_>, user: User) -> laravel::Result<Response> {
        let id = hex::encode(rand::random::<[u8; 16]>());
        let (kind, token, access_token) = match self {
            Self::Web => ("web", hex::encode(rand::random::<[u8; 32]>()), None),
            Self::Mobile => (
                "mobile",
                tokens::issue(&user.id, &id, Purpose::Refresh)?,
                Some(tokens::issue(&user.id, &id, Purpose::Access)?),
            ),
        };
        tx.query(
            "INSERT INTO session (id, user_id, token, kind, expires_at)
                  VALUES ($1, $2, $3, $4, now() + $5::bigint * interval '1 second')",
        )
        .bind(id)
        .bind(&user.id)
        .bind(digest(&token))
        .bind(kind)
        .bind(SESSION_SECONDS)
        .insert()
        .await?;
        let response = Json(SignedIn {
            user,
            access_token,
            refresh_token: matches!(self, Self::Mobile).then(|| token.clone()),
        })
        .with_header("cache-control", "no-store");
        Ok(match self {
            Self::Web => response.with_header("set-cookie", cookie(&token, SESSION_SECONDS)),
            Self::Mobile => response,
        })
    }

    pub async fn guest(self) -> laravel::Result<Response> {
        db::transaction(async |tx| {
            let email = format!("{}@guest.invalid", hex::encode(rand::random::<[u8; 16]>()));
            let id = tx.query(r#"INSERT INTO "user" (name, email, is_anonymous) VALUES ('Guest', $1, true) RETURNING id"#)
                .bind(&email).scalar::<String>().await?.ok_or_else(|| laravel::abort(500))?;
            self.issue(tx, User { id, email, name: "Guest".into(), is_anonymous: true }).await
        }).await
    }

    pub async fn register(
        self,
        request: &Request,
        name: String,
        email: String,
        password: String,
    ) -> laravel::Result<Response> {
        let name = name.trim().to_owned();
        let email = email.trim().to_lowercase();
        laravel::abort_unless(
            !name.is_empty()
                && name.len() <= 255
                && !name.contains('\0')
                && email.len() <= 254
                && !email.contains(['<', '>', '\0'])
                && email_address::EmailAddress::is_valid(&email)
                && email.rsplit_once('@').is_some_and(|(_, domain)| {
                    domain.contains('.') && !domain.ends_with(".invalid")
                })
                && password.chars().count() >= 8
                && password.len() <= 1024,
            422,
        )?;
        let has_session = match self {
            Self::Web => request.cookie(COOKIE).is_some(),
            Self::Mobile => request.header("authorization").is_some(),
        };
        let guest = if has_session {
            let session = self.require(request).await?;
            laravel::abort_unless(session.user.is_anonymous, 409)?;
            Some(session)
        } else {
            None
        };
        let hash = password::hash(password).await?;
        db::transaction(async |tx| {
            let id = if let Some(guest) = guest {
                promote_guest(tx, guest, &email, &name).await?
            } else {
                tx.query(r#"INSERT INTO "user" (email, name) VALUES ($1, $2) ON CONFLICT DO NOTHING RETURNING id"#)
                    .bind(&email).bind(&name).scalar::<String>().await?.ok_or_else(|| laravel::abort(409))?
            };
            tx.query("INSERT INTO account (user_id, account_id, provider_id, password) VALUES ($1, $1, 'credential', $2)")
                .bind(&id).bind(hash).insert().await?;
            self.issue(tx, User { id, email, name, is_anonymous: false }).await
        }).await
    }

    pub async fn login(self, email: String, password: String) -> laravel::Result<Response> {
        laravel::abort_unless(
            email.len() <= 254 && !email.contains('\0') && password.len() <= 1024,
            422,
        )?;
        let (id, email, name, hash) = db::default_connection()?
            .query(r#"SELECT u.id, u.email, u.name, a.password FROM "user" u
                     JOIN account a ON a.user_id = u.id AND a.provider_id = 'credential'
                     WHERE lower(u.email) = lower($1) AND NOT u.is_anonymous AND a.password IS NOT NULL
                     AND (NOT u.banned OR u.ban_expires <= now())"#)
            .bind(email.trim()).select_one_as::<(String, String, String, String)>().await?
            .ok_or_else(|| laravel::abort(401))?;
        password::check(password, hash).await?;
        db::transaction(async |tx| {
            self.issue(
                tx,
                User {
                    id,
                    email,
                    name,
                    is_anonymous: false,
                },
            )
            .await
        })
        .await
    }

    pub async fn logout(self, request: &Request) -> laravel::Result<Response> {
        let session = self.require(request).await?;
        db::default_connection()?
            .query("DELETE FROM session WHERE id = $1")
            .bind(session.id)
            .delete()
            .await?;
        let response = StatusCode::NO_CONTENT.into_response();
        Ok(match self {
            Self::Web => response.with_header("set-cookie", cookie("", 0)),
            Self::Mobile => response,
        })
    }
}

async fn promote_guest(
    tx: &mut db::Transaction<'_>,
    guest: Session,
    email: &str,
    name: &str,
) -> laravel::Result<String> {
    let removed = tx
        .query("DELETE FROM session WHERE id = $1 AND user_id = $2 AND expires_at > now()")
        .bind(guest.id)
        .bind(&guest.user.id)
        .delete()
        .await?;
    laravel::abort_unless(removed == 1, 401)?;
    let updated = tx
        .query(
            r#"UPDATE "user" SET name = $1, email = $2, is_anonymous = false, updated_at = now()
           WHERE id = $3 AND is_anonymous AND (NOT banned OR ban_expires <= now())"#,
        )
        .bind(name)
        .bind(email)
        .bind(&guest.user.id)
        .update()
        .await
        .map_err(|error| {
            if db::is_unique_violation(&error) {
                laravel::abort(409)
            } else {
                error
            }
        })?;
    laravel::abort_unless(updated == 1, 401)?;
    tx.query("DELETE FROM session WHERE user_id = $1")
        .bind(&guest.user.id)
        .delete()
        .await?;
    Ok(guest.user.id)
}

pub async fn refresh(token: String) -> laravel::Result<Response> {
    let claims = tokens::verify(&token, Purpose::Refresh)?;
    db::transaction(async |tx| {
        let (id, email, name, is_anonymous) = tx.query(
            r#"DELETE FROM session s USING "user" u
               WHERE s.user_id = u.id AND s.kind = 'mobile' AND s.id = $1 AND u.id = $2
               AND s.token = $3 AND s.expires_at > now() AND (NOT u.banned OR u.ban_expires <= now())
               RETURNING u.id, u.email, u.name, u.is_anonymous"#
        ).bind(claims.sid).bind(claims.sub).bind(digest(&token))
            .select_one_as::<(String, String, String, bool)>().await?
            .ok_or_else(|| laravel::abort(401))?;
        Channel::Mobile.issue(tx, User { id, email, name, is_anonymous }).await
    }).await
}

fn cookie(token: &str, seconds: i64) -> String {
    format!("{COOKIE}={token}; Path=/; Max-Age={seconds}; HttpOnly; Secure; SameSite=Lax")
}
