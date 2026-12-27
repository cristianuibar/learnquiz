use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use laravel::{config::database::Source, db};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::{Client, Method, Request, Response, Url};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection, postgres::PgConnectOptions};
use web_push::{ContentEncoding, SubscriptionInfo, VapidSignatureBuilder, WebPushMessageBuilder};

use super::{images::TOPIC_ACCESS, push};

async fn pick(
    db: &db::Connection,
    user: &str,
    now_ms: i64,
    upcoming: bool,
) -> laravel::Result<Option<(String, String)>> {
    db.query(db::AssertSqlSafe(format!(
        "SELECT i.id, i.payload_json ->> 'stem'
         FROM learner_item l JOIN items i ON i.id = l.item_id JOIN topics t ON t.id = i.topic_id
         WHERE l.learner_id = $1 AND ($3 OR l.due <= to_timestamp($2::bigint / 1000.0))
           AND i.status = 'active' AND i.format = 'mcq'
           AND jsonb_typeof(i.payload_json -> 'stem') = 'string'
           AND length(i.payload_json ->> 'stem') <= 60 AND {TOPIC_ACCESS}
           AND NOT EXISTS (SELECT 1 FROM push_log p
             WHERE p.user_id = $1 AND p.item_id = i.id AND p.outcome = 'accepted'
               AND p.created_at > to_timestamp($2::bigint / 1000.0) - interval '24 hours')
         ORDER BY l.due, i.id LIMIT 1"
    )))
    .bind(user)
    .bind(now_ms)
    .bind(upcoming)
    .select_one_as()
    .await
}

pub(super) async fn preview(
    db: &db::Connection,
    user: &str,
    now_ms: i64,
) -> laravel::Result<Option<String>> {
    Ok(pick(db, user, now_ms, true).await?.map(|(_, stem)| stem))
}

#[derive(db::FromRow)]
struct Subscription {
    id: String,
    endpoint: String,
    p256dh: String,
    auth: String,
    release_hash: Option<String>,
    push_id: String,
}

impl Subscription {
    fn request(&self, stem: &str, item: &str, ttl: i32) -> Option<Request> {
        const ITEM_ID: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_');
        let path = utf8_percent_encode(item, ITEM_ID);
        let url = format!("/play/quick/{path}?pushId={}", self.push_id);
        if push::expo_token(&self.endpoint) {
            let mut request = Request::new(
                Method::POST,
                Url::parse("https://exp.host/--/api/v2/push/send").ok()?,
            );
            request
                .headers_mut()
                .insert("accept", "application/json".parse().ok()?);
            request
                .headers_mut()
                .insert("content-type", "application/json".parse().ok()?);
            *request.body_mut() = Some(
                json!({
                    "to": self.endpoint, "title": stem, "priority": "high", "ttl": ttl,
                    "channelId": "questions", "data": {"url": url}
                })
                .to_string()
                .into(),
            );
            return Some(request);
        }
        self.web_request(
            json!({"title": stem, "body": "Tap to answer.", "url": url}),
            ttl,
        )
    }

    fn web_request(&self, message: Value, ttl: i32) -> Option<Request> {
        if !push::web_endpoint(&self.endpoint) {
            return None;
        }
        let (public, private, subject) = push::vapid_config()?;
        if !matches!(Url::parse(&subject).ok()?.scheme(), "mailto" | "https") {
            return None;
        }
        let endpoint = Url::parse(&self.endpoint).ok()?;
        let info = SubscriptionInfo::new(endpoint.as_str(), &self.p256dh, &self.auth);
        let mut signature = VapidSignatureBuilder::from_base64(&private, &info).ok()?;
        signature.add_claim("sub", subject);
        let signature = signature.build().ok()?;
        if URL_SAFE_NO_PAD.encode(&signature.auth_k) != public {
            return None;
        }
        let content = message.to_string();
        let mut builder = WebPushMessageBuilder::new(&info);
        builder.set_vapid_signature(signature);
        builder.set_payload(ContentEncoding::Aes128Gcm, content.as_bytes());
        let payload = builder.build().ok()?.payload?;
        let mut request = Request::new(Method::POST, endpoint);
        let headers = request.headers_mut();
        headers.insert("ttl", ttl.into());
        headers.insert("content-type", "application/octet-stream".parse().ok()?);
        headers.insert(
            "content-encoding",
            payload.content_encoding.to_str().parse().ok()?,
        );
        for (name, value) in payload.crypto_headers {
            let mut header = value.parse::<reqwest::header::HeaderValue>().ok()?;
            header.set_sensitive(true);
            headers.insert(name, header);
        }
        *request.body_mut() = Some(payload.content.into());
        Some(request)
    }

    async fn record(
        &self,
        db: &db::Connection,
        user: &str,
        item: Option<&str>,
        now_ms: i64,
        response: Option<Response>,
    ) -> laravel::Result<()> {
        let status = response.as_ref().map(|r| i32::from(r.status().as_u16()));
        let outcome = match response {
            None => "failed",
            Some(response) if push::expo_token(&self.endpoint) => {
                let success = response.status().is_success();
                let ticket = response.json::<Value>().await.unwrap_or_default();
                if ticket["data"]["details"]["error"] == "DeviceNotRegistered" {
                    "gone"
                } else if success && ticket["data"]["status"] == "ok" {
                    "accepted"
                } else {
                    "failed"
                }
            }
            Some(response) => match response.status().as_u16() {
                404 | 410 => "gone",
                200..=299 => "accepted",
                _ => "failed",
            },
        };
        db.query("WITH expired AS (
            DELETE FROM push_subscriptions WHERE $5::text = 'gone'
              AND id = $3 AND user_id = $2 AND endpoint = $8 AND p256dh = $9 AND auth = $10
              AND release_hash IS NOT DISTINCT FROM $11
          ) INSERT INTO push_log (id, user_id, subscription_id, item_id, outcome, http_status, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7::bigint / 1000.0))")
          .bind(&self.push_id).bind(user).bind(&self.id).bind(item).bind(outcome).bind(status)
          .bind(now_ms).bind(&self.endpoint).bind(&self.p256dh).bind(&self.auth).bind(&self.release_hash)
          .insert().await?;
        Ok(())
    }
}

async fn ttl(
    db: &db::Connection,
    user: &str,
    now_ms: i64,
    first: bool,
) -> laravel::Result<Option<i32>> {
    let schedule = push::schedule(db, user, now_ms).await?;
    let window = schedule.window;
    let (day, seconds) = db.query(
        "SELECT extract(isodow FROM local_time)::int, floor(extract(epoch FROM local_time::time))::int
         FROM (SELECT to_timestamp($1::bigint / 1000.0) AT TIME ZONE $2 AS local_time) t"
    ).bind(now_ms).bind(&window.timezone).select_one_as::<(i32,i32)>().await?
        .ok_or_else(|| laravel::abort(500))?;
    let remaining = window.end_minute * 60 - seconds;
    if !window.days.contains(&day) || seconds < window.start_minute * 60 || remaining <= 0 {
        return Ok(None);
    }
    if first {
        let allowed = db.query(
            "SELECT count(DISTINCT item_id) FILTER (WHERE created_at >= date_trunc('day', to_timestamp($2::bigint / 1000.0), $3)) < $4
               AND count(*) FILTER (WHERE created_at > to_timestamp($2::bigint / 1000.0) - interval '1 hour') = 0
             FROM push_log WHERE user_id = $1 AND outcome = 'accepted'"
        ).bind(user).bind(now_ms).bind(window.timezone).bind(schedule.daily_cap).scalar::<bool>().await?;
        if allowed != Some(true) {
            return Ok(None);
        }
    }
    Ok(Some(remaining.min(3600)))
}

fn push_client() -> reqwest::ClientBuilder {
    Client::builder().redirect(reqwest::redirect::Policy::none())
}

pub(crate) async fn test_push(user: &str, endpoint: &str) -> laravel::Result<Value> {
    let db = db::default_connection()?;
    let now = laravel::now().timestamp().as_millisecond();
    let device = db.query(
        "SELECT s.*, uuidv7()::text AS push_id FROM push_subscriptions s JOIN push_prefs p ON p.user_id=s.user_id
         WHERE s.user_id=$1 AND s.endpoint=$2 AND p.enabled AND NOT p.paused")
        .bind(user).bind(endpoint).select_one_as::<Subscription>().await?.ok_or_else(||laravel::abort_with(404,"Enable notifications on this browser first"))?;
    let ttl = ttl(&db, user, now, false)
        .await?
        .ok_or_else(|| laravel::abort_with(409, "Outside your working hours"))?;
    let request = device.web_request(json!({"title":"Learn Quiz","body":"Your test notification arrived. You’re ready to learn.","url":"/me"}),ttl).ok_or_else(||laravel::abort(503))?;
    let response = push_client()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| laravel::abort(500))?
        .execute(request)
        .await
        .ok();
    let status = response.as_ref().map(|r| r.status().as_u16());
    device.record(&db, user, None, now, response).await?;
    match status {
        Some(200..=299) => Ok(json!({"sent":true})),
        Some(404 | 410) => Err(laravel::abort_with(
            410,
            "This subscription expired. Enable notifications again.",
        )),
        _ => Err(laravel::abort(502)),
    }
}

pub async fn send_due_learning_pushes(now_ms: i64) -> laravel::Result<usize> {
    let client = push_client()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| laravel::abort(500))?;
    send_due_learning_pushes_with(now_ms, async move |request| {
        client.execute(request).await.ok()
    })
    .await
}

pub async fn send_due_learning_pushes_with(
    now_ms: i64,
    send: impl AsyncFn(Request) -> Option<Response>,
) -> laravel::Result<usize> {
    let start = Instant::now();
    let now = || now_ms + start.elapsed().as_millis() as i64;
    let db = db::default_connection()?;
    let Source::Url(url) = &db.configuration().source else {
        return Err(laravel::abort(503));
    };
    let database = db
        .query("SELECT current_database()")
        .use_write_connection()
        .scalar::<String>()
        .await?
        .ok_or_else(|| laravel::abort(503))?;
    let options = url
        .parse::<PgConnectOptions>()
        .map_err(|_| laravel::abort(503))?
        .database(&database);
    let mut claim = PgConnection::connect_with(&options)
        .await
        .map_err(|_| laravel::abort(503))?;
    if !sqlx::query_scalar::<_, bool>(
        "SELECT pg_try_advisory_lock(hashtextextended('learnquiz:due-pushes',0))",
    )
    .fetch_one(&mut claim)
    .await
    .map_err(|_| laravel::abort(503))?
    {
        return Ok(0);
    }
    let users = db
        .query(
            r#"SELECT p.user_id FROM push_prefs p JOIN "user" u ON u.id = p.user_id
         WHERE p.enabled AND NOT p.paused AND NOT u.banned AND NOT u.is_anonymous
           AND EXISTS (SELECT 1 FROM push_subscriptions s WHERE s.user_id = p.user_id)"#,
        )
        .select_as::<String>()
        .await?;
    let mut sent = 0;
    let mut failure = None;
    for user in users {
        let result = async {
            let Some((item, stem)) = pick(&db, &user, now(), false).await? else {
                return Ok(());
            };
            let devices = db
                .query("SELECT id FROM push_subscriptions WHERE user_id = $1")
                .bind(&user)
                .select_as::<String>()
                .await?;
            let mut first = true;
            for id in devices {
                let Some(ttl) = ttl(&db, &user, now(), first).await? else {
                    break;
                };
                let device = db
                    .query(db::AssertSqlSafe(format!(
                        r#"SELECT s.*, uuidv7()::text AS push_id FROM push_subscriptions s
                       JOIN push_prefs p ON p.user_id = s.user_id
                       JOIN "user" u ON u.id = s.user_id
                       JOIN items i ON i.id = $3 JOIN topics t ON t.id = i.topic_id
                       WHERE s.user_id = $1 AND s.id = $2 AND p.enabled AND NOT p.paused
                         AND NOT u.banned AND NOT u.is_anonymous AND i.status = 'active'
                         AND i.payload_json ->> 'stem' = $4 AND {TOPIC_ACCESS}"#
                    )))
                    .bind(&user)
                    .bind(id)
                    .bind(&item)
                    .bind(&stem)
                    .select_one_as::<Subscription>()
                    .await?;
                let Some(device) = device else { continue };
                let Some(request) = device.request(&stem, &item, ttl) else {
                    continue;
                };
                claim.ping().await.map_err(|_| laravel::abort(503))?;
                let response = send(request).await;
                device
                    .record(&db, &user, Some(&item), now(), response)
                    .await?;
                sent += 1;
                first = false;
            }
            Ok(())
        }
        .await;
        if let Err(error) = result {
            failure.get_or_insert(error);
        }
    }
    claim.close().await.map_err(|_| laravel::abort(503))?;
    failure.map_or(Ok(sent), Err)
}
