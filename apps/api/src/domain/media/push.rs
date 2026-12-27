use laravel::{abort_with, config::Section, db, str::Uuid, time::tz::TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

#[derive(Clone, Section)]
struct Vapid {
    #[env("VAPID_PUBLIC_KEY", default = "")]
    public: String,
    #[env("VAPID_PRIVATE_KEY", default = "")]
    private: String,
    #[env("VAPID_SUBJECT", default = "")]
    subject: String,
}

pub(super) fn vapid_config() -> Option<(String, String, String)> {
    let config = laravel::config();
    let v = config.section::<Vapid>();
    (!v.public.is_empty() && !v.private.is_empty() && !v.subject.is_empty())
        .then(|| (v.public.clone(), v.private.clone(), v.subject.clone()))
}

pub(super) fn expo_token(token: &str) -> bool {
    token.len() <= 2048
        && token
            .strip_prefix("ExponentPushToken[")
            .and_then(|s| s.strip_suffix(']'))
            .is_some_and(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            })
}

pub(super) fn web_endpoint(endpoint: &str) -> bool {
    endpoint.len() <= 2048
        && !endpoint.contains('\0')
        && reqwest::Url::parse(endpoint).is_ok_and(|url| {
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none()
                && url.fragment().is_none()
                && matches!(
                    url.host_str(),
                    Some(
                        "fcm.googleapis.com"
                            | "updates.push.services.mozilla.com"
                            | "web.push.apple.com"
                    )
                )
        })
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Window {
    pub start_minute: i32,
    pub end_minute: i32,
    pub days: Vec<i32>,
    pub timezone: String,
    source: &'static str,
}

struct Company {
    name: String,
    hours: Window,
    onboarding: bool,
}

async fn company(db: &db::Connection, user: &str, now_ms: i64) -> laravel::Result<Option<Company>> {
    let row = db
        .query(
        "SELECT coalesce(s.company_name, o.name), coalesce(s.timezone, 'UTC'),
                coalesce(extract(epoch FROM (s.working_hours_json->>'start')::time)::int / 60, 540),
                coalesce(extract(epoch FROM (s.working_hours_json->>'end')::time)::int / 60, 1020),
                coalesce(s.working_hours_json->'days','[1,2,3,4,5]'::jsonb),
                r.id IS NOT NULL AND a.proficient_at IS NULL
                    AND to_timestamp($2::bigint / 1000.0) < a.assigned_at + r.onboarding_days * interval '24 hours'
         FROM member m JOIN organization o ON o.id = m.organization_id
         LEFT JOIN org_settings s ON s.org_id = o.id
         LEFT JOIN member_role_assignments a ON a.org_id = o.id AND a.user_id = m.user_id
         LEFT JOIN job_roles r ON r.org_id = o.id AND r.id = a.job_role_id AND r.status = 'active'
         WHERE m.user_id = $1
         ORDER BY r.id IS NULL, a.assigned_at DESC NULLS LAST, m.created_at, m.id LIMIT 1"
    ).bind(user).bind(now_ms).select_one_as::<(String, String, i32, i32, db::Json<Vec<i32>>, bool)>().await?;
    Ok(row.map(
        |(name, timezone, start_minute, end_minute, days, onboarding)| Company {
            name,
            onboarding,
            hours: Window {
                timezone,
                start_minute,
                end_minute,
                days: days.0,
                source: "company",
            },
        },
    ))
}

pub(super) struct Schedule {
    pub window: Window,
    pub daily_cap: i64,
    company: Option<Company>,
    paused: bool,
}

pub(super) async fn schedule(
    db: &db::Connection,
    user: &str,
    now_ms: i64,
) -> laravel::Result<Schedule> {
    let company = company(db, user, now_ms).await?;
    let prefs = db.query("SELECT start_minute,end_minute,timezone,days_json,paused FROM push_prefs WHERE user_id = $1")
        .bind(user).select_one_as::<(i32, i32, String, Option<db::Json<Vec<i32>>>, bool)>().await?;
    let mut window = company
        .as_ref()
        .map(|c| c.hours.clone())
        .unwrap_or_else(|| Window {
            start_minute: 540,
            end_minute: 1020,
            days: vec![1, 2, 3, 4, 5],
            timezone: "UTC".into(),
            source: "default",
        });
    let paused = prefs.as_ref().is_some_and(|p| p.4);
    if let Some((start, end, timezone, days, _)) = prefs {
        if let Some(c) = &company {
            let start = start.max(window.start_minute);
            let end = end.min(window.end_minute);
            if start < end {
                window.start_minute = start;
                window.end_minute = end;
            }
            if let Some(days) = days {
                window.days.retain(|d| days.contains(d));
            }
            if window.start_minute != c.hours.start_minute
                || window.end_minute != c.hours.end_minute
                || window.days.len() != c.hours.days.len()
            {
                window.source = "learner";
            }
        } else {
            window.start_minute = start;
            window.end_minute = end;
            window.timezone = timezone;
            if let Some(days) = days {
                window.days = days.0;
            }
            window.source = "learner";
        }
    }
    let daily_cap = if company.as_ref().is_some_and(|c| c.onboarding) {
        6
    } else {
        3
    };
    Ok(Schedule {
        window,
        daily_cap,
        company,
        paused,
    })
}

pub(crate) async fn settings(user: &str) -> laravel::Result<Value> {
    let db = db::default_connection()?;
    let now = laravel::now().timestamp().as_millisecond();
    let s = schedule(&db, user, now).await?;
    let endpoints = db
        .query("SELECT endpoint FROM push_subscriptions WHERE user_id=$1")
        .bind(user)
        .select_as::<(String,)>()
        .await?;
    let (staff, one_finished) = db.query(
        r#"SELECT coalesce(role='admin',false),
            (SELECT count(*)=1 FROM (SELECT id FROM sessions s WHERE learner_id=$1 AND ended_at IS NOT NULL
              AND EXISTS(SELECT FROM attempts WHERE session_id=s.id) LIMIT 2) finished)
           FROM "user" WHERE id=$1"#)
        .bind(user).select_one_as::<(bool, bool)>().await?.ok_or_else(|| laravel::abort(401))?;
    let preview = super::delivery::preview(&db, user, now).await?;
    let w = &s.window;
    Ok(json!({
        "publicKey":vapid_config().map(|v|v.0),
        "isStaff":staff,
        "canPrompt":one_finished && endpoints.is_empty(),
        "endpoints": endpoints.iter().filter(|(e,)|!expo_token(e)).map(|(e,)|e).collect::<Vec<_>>(),
        "prefs":{"paused":s.paused,"startMinute":w.start_minute,"endMinute":w.end_minute,"timezone":w.timezone,"days":w.days},
        "company":s.company.map(|c|json!({"name":c.name,"timezone":c.hours.timezone,"startMinute":c.hours.start_minute,"endMinute":c.hours.end_minute,"days":c.hours.days})),
        "schedule":{"window":w,"dailyCap":s.daily_cap,"steadyCap":3,"phase":if s.daily_cap==6 {"onboarding"} else {"steady"},"preview":preview}
    }))
}

fn validate_timezone(zone: &str) -> laravel::Result<()> {
    if zone.len() > 100 || zone.contains('\0') || TimeZone::get(zone).is_err() {
        return Err(abort_with(400, "Choose a valid timezone"));
    }
    Ok(())
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preferences {
    paused: bool,
    start_minute: i32,
    end_minute: i32,
    timezone: String,
    days: Option<Vec<i32>>,
}

fn minute(value: i32) -> String {
    let hour = value / 60 % 24;
    format!(
        "{}:{:02} {}",
        (hour + 11) % 12 + 1,
        value % 60,
        if hour < 12 { "AM" } else { "PM" }
    )
}

fn describe_days(days: &[i32]) -> String {
    let mut sorted = days.to_vec();
    sorted.sort_unstable();
    let names = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let mut labels: Vec<_> = sorted
        .iter()
        .filter_map(|&d| names.get((d - 1) as usize).copied())
        .collect();
    match labels.pop() {
        None => "no days".into(),
        Some(last) if labels.is_empty() => last.into(),
        Some(last) if labels.len() >= 2 && sorted.windows(2).all(|p| p[1] == p[0] + 1) => {
            format!("{} to {last}", labels[0])
        }
        Some(last) => format!("{} and {last}", labels.join(", ")),
    }
}

pub(crate) async fn save(user: &str, mut input: Preferences) -> laravel::Result<Value> {
    validate_timezone(&input.timezone)?;
    let (start, end) = (input.start_minute, input.end_minute);
    laravel::abort_unless((0..1440).contains(&start) && (1..=1440).contains(&end), 400)?;
    if let Some(days) = &mut input.days {
        laravel::abort_unless(
            days.len() <= 7 && days.iter().all(|day| (1..=7).contains(day)),
            400,
        )?;
        days.sort_unstable();
    }
    let db = db::default_connection()?;
    let mut change_days = input.days.is_some();
    let duplicate = input
        .days
        .as_ref()
        .is_some_and(|d| d.windows(2).any(|p| p[0] == p[1]));
    if let Some(c) = company(&db, user, laravel::now().timestamp().as_millisecond()).await? {
        let w = c.hours;
        let hours = format!("{}–{}", minute(w.start_minute), minute(w.end_minute));
        if start < w.start_minute || end > w.end_minute || end - start < 30 {
            return Err(abort_with(400, format!("Choose hours inside {hours}")));
        }
        if let Some(days) = &input.days {
            let keep_empty = days.is_empty()
                && db.query("SELECT days_json FROM push_prefs WHERE user_id=$1 AND days_json IS NOT NULL")
                .bind(user).scalar::<db::Json<Vec<i32>>>().await?.is_some_and(|saved| saved.iter().all(|d| !w.days.contains(d)));
            if keep_empty {
                change_days = false;
            } else if days.is_empty() || duplicate || days.iter().any(|d| !w.days.contains(d)) {
                return Err(abort_with(
                    400,
                    format!("Choose days inside {hours}, {}", describe_days(&w.days)),
                ));
            } else if days.len() == w.days.len() {
                input.days = None;
            }
        }
        input.timezone = w.timezone;
    } else {
        if end - start < 30 {
            return Err(abort_with(400, "Choose at least 30 minutes"));
        }
        if input.days.as_ref().is_some_and(Vec::is_empty) {
            return Err(abort_with(400, "Choose at least one day"));
        }
        if duplicate {
            return Err(abort_with(400, "Choose each day once"));
        }
    }
    db.query("INSERT INTO push_prefs(user_id,paused,start_minute,end_minute,timezone,days_json)
              VALUES ($1,$2,$3,$4,$5,$6)
              ON CONFLICT (user_id) DO UPDATE SET paused=excluded.paused,start_minute=excluded.start_minute,
                 end_minute=excluded.end_minute,timezone=excluded.timezone,updated_at=now(),
                 days_json=CASE WHEN $7 THEN excluded.days_json ELSE push_prefs.days_json END")
        .bind(user).bind(input.paused).bind(start).bind(end).bind(input.timezone).bind(input.days.map(db::Json)).bind(change_days).insert().await?;
    Ok(json!({"saved":true}))
}

fn credential_hash(credential: &str) -> laravel::Result<String> {
    let id = Uuid::parse_str(credential).map_err(|_| laravel::abort(400))?;
    laravel::abort_unless(
        credential.len() == 36
            && (id.is_nil()
                || id.is_max()
                || ((1..=8).contains(&id.get_version_num()) && id.as_bytes()[8] & 0xc0 == 0x80)),
        400,
    )?;
    Ok(hex::encode(Sha256::digest(credential.as_bytes())))
}

async fn lock_release(tx: &mut db::Transaction<'_>, hash: &str) -> laravel::Result<()> {
    tx.query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(hash)
        .statement()
        .await?;
    Ok(())
}

pub(crate) async fn subscribe(user: &str, input: &Value) -> laravel::Result<Value> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use web_push::{ContentEncoding, SubscriptionInfo, WebPushMessageBuilder};

    let endpoint = input["endpoint"]
        .as_str()
        .filter(|s| web_endpoint(s))
        .ok_or_else(|| abort_with(400, "Unsupported push service"))?;
    let key = input["keys"]["p256dh"]
        .as_str()
        .ok_or_else(|| laravel::abort(400))?;
    let auth = input["keys"]["auth"]
        .as_str()
        .ok_or_else(|| laravel::abort(400))?;
    laravel::abort_unless(
        auth.len() == 22
            && URL_SAFE_NO_PAD.decode(auth).is_ok()
            && key.len() == 87
            && URL_SAFE_NO_PAD
                .decode(key)
                .is_ok_and(|bytes| bytes.first() == Some(&4)),
        400,
    )?;
    laravel::abort_unless(vapid_config().is_some(), 503)?;
    let info = SubscriptionInfo::new(endpoint, key, auth);
    let mut builder = WebPushMessageBuilder::new(&info);
    builder.set_payload(ContentEncoding::Aes128Gcm, b"{}");
    builder
        .build()
        .map_err(|_| abort_with(400, "Invalid subscription public key"))?;
    let db = db::default_connection()?;
    let c = company(&db, user, laravel::now().timestamp().as_millisecond()).await?;
    let (start, end, zone) = c.as_ref().map_or((540, 1020, "UTC"), |c| {
        (
            c.hours.start_minute,
            c.hours.end_minute,
            c.hours.timezone.as_str(),
        )
    });
    db.transaction(async |tx| {
        let saved=tx.query("INSERT INTO push_subscriptions(user_id,endpoint,p256dh,auth)
                  VALUES ($1,$2,$3,$4) ON CONFLICT(endpoint) DO UPDATE
                  SET p256dh=excluded.p256dh,auth=excluded.auth WHERE push_subscriptions.user_id=excluded.user_id")
            .bind(user).bind(endpoint).bind(key).bind(auth).insert().await?;
        laravel::abort_unless(saved.rows_affected()==1,409)?;
        enable(tx,user,start,end,zone).await?;
        Ok(json!({"subscribed":true}))
    }).await
}

async fn enable(
    tx: &mut db::Transaction<'_>,
    user: &str,
    start: i32,
    end: i32,
    zone: &str,
) -> laravel::Result<()> {
    tx.query("INSERT INTO push_prefs(user_id,enabled,start_minute,end_minute,timezone)
                  VALUES ($1,true,$2,$3,$4) ON CONFLICT(user_id) DO UPDATE SET enabled=true,updated_at=now()")
            .bind(user).bind(start).bind(end).bind(zone).insert().await?;
    Ok(())
}

pub(crate) async fn register(
    user: &str,
    token: &str,
    timezone: &str,
    credential: Option<&str>,
) -> laravel::Result<Value> {
    laravel::abort_unless(expo_token(token), 400)?;
    validate_timezone(timezone)?;
    let hash = credential.map(credential_hash).transpose()?;
    let db = db::default_connection()?;
    let c = company(&db, user, laravel::now().timestamp().as_millisecond()).await?;
    let (start, end, zone) = match &c {
        Some(c) => (
            c.hours.start_minute,
            c.hours.end_minute,
            c.hours.timezone.as_str(),
        ),
        None => (540, 1020, timezone),
    };
    db.transaction(async |tx| {
        if let Some(hash) = &hash {
            lock_release(tx, hash).await?;
            if tx
                .query("SELECT EXISTS(SELECT FROM push_revocations WHERE hash=$1)")
                .bind(hash)
                .scalar::<bool>()
                .await?
                == Some(true)
            {
                return Err(abort_with(409, "This registration was already released."));
            }
        }
        tx.query(
            "INSERT INTO push_subscriptions(user_id,endpoint,p256dh,auth,release_hash)
                  VALUES ($1,$2,'','',$3) ON CONFLICT(endpoint) DO UPDATE
                  SET user_id=excluded.user_id,release_hash=excluded.release_hash",
        )
        .bind(user)
        .bind(token)
        .bind(hash.as_deref())
        .insert()
        .await?;
        enable(tx, user, start, end, zone).await?;
        Ok(json!({"subscribed":true,"releasable":hash.is_some()}))
    })
    .await
}

async fn disable_if_last(tx: &mut db::Transaction<'_>, user: &str) -> laravel::Result<()> {
    tx.query("SELECT user_id FROM push_prefs WHERE user_id=$1 FOR UPDATE")
        .bind(user)
        .statement()
        .await?;
    tx.query(
        "UPDATE push_prefs SET enabled=false,updated_at=now() WHERE user_id=$1
              AND NOT EXISTS(SELECT FROM push_subscriptions WHERE user_id=$1)",
    )
    .bind(user)
    .update()
    .await?;
    Ok(())
}

pub(crate) async fn release(user: &str, endpoint: &str) -> laravel::Result<Value> {
    laravel::abort_unless(expo_token(endpoint) || web_endpoint(endpoint), 400)?;
    db::transaction(async |tx| {
        let released = tx.query("DELETE FROM push_subscriptions WHERE user_id=$1 AND endpoint=$2 AND release_hash IS NULL")
            .bind(user).bind(endpoint).delete().await?;
        disable_if_last(tx, user).await?;
        Ok(json!({"subscribed":false,"released":released>0}))
    })
    .await
}

pub(crate) async fn release_device(endpoint: &str, credential: &str) -> laravel::Result<Value> {
    laravel::abort_unless(expo_token(endpoint), 400)?;
    let hash = credential_hash(credential)?;
    db::transaction(async |tx| {
        lock_release(tx, &hash).await?;
        tx.query("INSERT INTO push_revocations(hash,revoked_at) VALUES ($1,now()) ON CONFLICT DO NOTHING")
            .bind(&hash).insert().await?;
        if let Some((user,)) = tx.query("DELETE FROM push_subscriptions WHERE endpoint=$1 AND release_hash=$2 RETURNING user_id")
            .bind(endpoint).bind(&hash).delete_returning_as::<(String,)>().await? {
            disable_if_last(tx, &user).await?;
        }
        Ok(json!({"subscribed":false}))
    })
    .await
}

pub async fn delete_old_revocations(now_ms: i64) -> laravel::Result<u64> {
    db::default_connection()?.query("DELETE FROM push_revocations WHERE revoked_at < to_timestamp($1::bigint / 1000.0) - interval '24 hours'")
        .bind(now_ms).delete().await
}
