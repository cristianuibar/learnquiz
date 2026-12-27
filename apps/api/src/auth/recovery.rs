use laravel::{config::mail::MailerConfig, db, mail};

use super::{password, tokens::digest};

pub async fn request(email: &str) -> laravel::Result<()> {
    laravel::abort_unless(email.len() <= 254 && !email.contains('\0'), 422)?;
    let config = laravel::config();
    let origin = &config.app.url;
    laravel::abort_unless(
        origin.starts_with("https://")
            && matches!(config.mail.mailers.get(&config.mail.default), Some(MailerConfig::Resend(settings)) if !settings.key.is_empty()),
        503,
    )?;
    let token = hex::encode(rand::random::<[u8; 32]>());
    let recipient = db::default_connection()?
        .query(
            r#"INSERT INTO verification (id, identifier, value, expires_at)
               SELECT 'reset:' || id, $1, email, now() + interval '30 minutes'
               FROM "user" WHERE lower(email) = lower($2) AND NOT is_anonymous
               AND (NOT banned OR ban_expires <= now())
               ON CONFLICT (id) DO UPDATE SET identifier = excluded.identifier,
                   value = excluded.value, expires_at = excluded.expires_at, updated_at = now()
               WHERE verification.updated_at < now() - interval '1 minute'
               RETURNING value"#,
        )
        .bind(digest(&token))
        .bind(email.trim())
        .scalar::<String>()
        .await?;
    if let Some(address) = recipient {
        mail::to(address).send_background(
            mail::Message::new()
                .subject("Reset your Learn Quiz password")
                .text(format!("Use this link within 30 minutes to set a new password. If you did not request it, ignore this email.\n\n{origin}/reset-password#token={token}")),
        )?;
    }
    Ok(())
}

pub async fn reset(token: &str, password: String) -> laravel::Result<()> {
    laravel::abort_unless(token.len() == 64 && password::valid(&password), 422)?;
    db::transaction(async |tx| {
        let identifier = digest(token);
        let user = tx.query(
            r#"UPDATE "user" u SET email_verified = true, updated_at = now() FROM verification v
               WHERE v.id = 'reset:' || u.id AND v.identifier = $1 AND v.value = u.email
               AND v.expires_at > now() AND NOT u.is_anonymous
               AND (NOT u.banned OR u.ban_expires <= now()) RETURNING u.id"#,
        )
        .bind(&identifier)
        .scalar::<String>()
        .await?
        .ok_or_else(|| laravel::abort(422))?;
        let consumed = tx.query("DELETE FROM verification WHERE id = 'reset:' || $1 AND identifier = $2 AND expires_at > now()")
            .bind(&user).bind(identifier).delete().await?;
        laravel::abort_unless(consumed == 1, 422)?;
        let hash = password::hash(password).await?;
        let changed = tx.query("UPDATE account SET password = $1, updated_at = now() WHERE user_id = $2 AND provider_id = 'credential'")
            .bind(&hash).bind(&user).update().await?;
        if changed == 0 {
            tx.query("INSERT INTO account (user_id, account_id, provider_id, password) VALUES ($1, $1, 'credential', $2)")
                .bind(&user).bind(hash).insert().await?;
        }
        tx.query("DELETE FROM session WHERE user_id = $1")
            .bind(user).delete().await?;
        Ok(())
    }).await
}
