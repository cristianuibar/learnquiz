use laravel::{db, testing::prelude::*};
use serde_json::json;

#[laravel::test]
async fn readiness_tracks_the_database_while_liveness_stays_up(
    app: Application,
) -> laravel::Result<()> {
    app.get("/preflight")
        .await
        .assert_status(200)
        .assert_json_path("status", "ok");
    db::query!("ALTER TABLE push_log RENAME TO offline_push_log")
        .statement()
        .await?;
    app.get("/preflight")
        .await
        .assert_status(503)
        .assert_json_path("status", "unavailable");
    app.get("/health")
        .await
        .assert_status(200)
        .assert_json_path("status", "ok");
    Ok(())
}

#[laravel::test]
async fn public_contract_and_inertia_entry(app: Application) {
    let response = app.get("/api/openapi.json").await;
    response.assert_status(200);
    let doc = response.json();
    let mut ids = std::collections::HashSet::new();
    for path in doc["paths"].as_object().unwrap().values() {
        for operation in path.as_object().unwrap().values() {
            if let Some(id) = operation["operationId"].as_str() {
                assert!(ids.insert(id), "duplicate OpenAPI operation ID {id}");
            }
        }
    }
    for (path, method) in [
        ("/health", "get"),
        ("/preflight", "get"),
        ("/api/v1/auth/login", "post"),
    ] {
        assert!(
            doc["paths"][path][method]["responses"]["200"].is_object(),
            "{path}"
        );
    }
    let initial = app.get("/").await;
    initial.assert_status(200).assert_see("/build/app.js");
    app.get("/")
        .header("X-Inertia", "true")
        .header(
            "X-Inertia-Version",
            &initial.assert_inertia().page().version,
        )
        .await
        .assert_status(200)
        .assert_json_path("component", "Home");
}

fn credentials() -> serde_json::Value {
    json!({"email":"student@example.com","name":"Student","password":"a long passphrase"})
}

#[laravel::test]
async fn web_cookie_requires_same_origin_writes_and_dies_on_logout(app: Application) {
    let xhr = "XMLHttpRequest";
    app.post("/auth/register")
        .json(credentials())
        .await
        .assert_status(403);
    let registered = app
        .post("/auth/register")
        .header("X-Requested-With", xhr)
        .json(credentials())
        .await;
    registered.assert_status(200);
    app.get("/auth/me")
        .with_cookies_from(&registered)
        .await
        .assert_status(200)
        .assert_json_path("user.email", "student@example.com");
    app.get("/api/v1/auth/me")
        .with_cookies_from(&registered)
        .await
        .assert_status(401);
    app.post("/auth/logout")
        .with_cookies_from(&registered)
        .json(json!({}))
        .await
        .assert_status(403);
    app.post("/auth/logout")
        .with_cookies_from(&registered)
        .header("X-Requested-With", xhr)
        .json(json!({}))
        .await
        .assert_status(204);
    app.get("/auth/me")
        .with_cookies_from(&registered)
        .await
        .assert_status(401);
    let login = app
        .post("/auth/login")
        .header("X-Requested-With", xhr)
        .json(credentials())
        .await;
    login.assert_status(200);
    app.get("/auth/me")
        .with_cookies_from(&login)
        .await
        .assert_status(200);
}

#[laravel::test]
async fn guest_upgrade_preserves_progress_and_rotates_mobile_credentials(
    app: Application,
) -> laravel::Result<()> {
    let guest = app.post("/api/v1/auth/guest").json(json!({})).await;
    guest
        .assert_status(200)
        .assert_json_path("user.isAnonymous", true);
    let guest = guest.json();
    let id = guest["user"]["id"].as_str().unwrap();
    let access = guest["accessToken"].as_str().unwrap();
    db::query!("INSERT INTO push_prefs(user_id,enabled) VALUES ({id},true)")
        .insert()
        .await?;
    let account = app
        .post("/api/v1/auth/register")
        .token(access)
        .json(credentials())
        .await;
    account
        .assert_status(200)
        .assert_json_path("user.id", id)
        .assert_json_path("user.isAnonymous", false);
    assert_eq!(
        db::query!("SELECT enabled FROM push_prefs WHERE user_id={id}")
            .scalar::<bool>()
            .await?,
        Some(true)
    );
    app.get("/api/v1/auth/me")
        .token(access)
        .await
        .assert_status(401);
    app.post("/api/v1/auth/refresh")
        .json(json!({"refreshToken":guest["refreshToken"]}))
        .await
        .assert_status(401);
    let pair = account.json();
    let refresh = pair["refreshToken"].as_str().unwrap();
    app.get("/api/v1/auth/me")
        .token(refresh)
        .await
        .assert_status(401);
    let rotated = app
        .post("/api/v1/auth/refresh")
        .json(json!({"refreshToken":refresh}))
        .await;
    rotated.assert_status(200);
    app.post("/api/v1/auth/refresh")
        .json(json!({"refreshToken":refresh}))
        .await
        .assert_status(401);
    let rotated = rotated.json();
    let token = rotated["accessToken"].as_str().unwrap();
    app.get("/api/v1/auth/me")
        .token(token)
        .await
        .assert_status(200)
        .assert_json_path("user.id", id);
    app.post("/api/v1/auth/logout")
        .token(token)
        .json(json!({}))
        .await
        .assert_status(204);
    app.get("/api/v1/auth/me")
        .token(token)
        .await
        .assert_status(401);
    app.post("/api/v1/auth/refresh")
        .json(json!({"refreshToken":rotated["refreshToken"]}))
        .await
        .assert_status(401);
    Ok(())
}

#[laravel::test]
async fn login_checks_password_and_rechecks_membership_and_bans(
    app: Application,
) -> laravel::Result<()> {
    app.post("/api/v1/auth/register")
        .json(credentials())
        .await
        .assert_status(200);
    let mut invalid = credentials();
    invalid["password"] = json!("incorrect password");
    app.post("/api/v1/auth/login")
        .json(invalid)
        .await
        .assert_status(401);
    let login = app.post("/api/v1/auth/login").json(credentials()).await;
    login.assert_status(200);
    let login = login.json();
    let token = login["accessToken"].as_str().unwrap();
    let id = login["user"]["id"].as_str().unwrap();
    db::query!("INSERT INTO organization(id,name,slug) VALUES ('a','A','a'), ('b','B','b')")
        .insert()
        .await?;
    db::query!("INSERT INTO member(organization_id,user_id,role) VALUES ('a',{id},'admin'), ('b',{id},'member')").insert().await?;
    app.get("/api/v1/organizations/a/admin")
        .token(token)
        .await
        .assert_status(200);
    app.get("/api/v1/organizations/b/admin")
        .token(token)
        .await
        .assert_status(403);
    db::query!("UPDATE \"user\" SET banned=true WHERE id={id}")
        .statement()
        .await?;
    app.get("/api/v1/organizations/a/admin")
        .token(token)
        .await
        .assert_status(401);
    Ok(())
}

#[laravel::test]
async fn active_web_guest_renews_both_cookie_and_database_expiry(
    app: Application,
) -> laravel::Result<()> {
    let guest = app
        .post("/auth/guest")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({}))
        .await;
    guest.assert_status(200);
    db::query!(
        "UPDATE session SET created_at = now() - interval '29 days',
            updated_at = now() - interval '29 days', expires_at = now() + interval '1 day'"
    )
    .update()
    .await?;
    let renewed = app.get("/auth/me").with_cookies_from(&guest).await;
    renewed
        .assert_status(200)
        .assert_cookie_present("learnquiz_session");
    assert_eq!(
        db::query!("SELECT expires_at > now() + interval '29 days' FROM session")
            .scalar::<bool>()
            .await?,
        Some(true)
    );
    app.get("/auth/me")
        .with_cookies_from(&renewed)
        .await
        .assert_status(200)
        .assert_json_path("user.isAnonymous", true);
    Ok(())
}

#[laravel::test]
async fn existing_account_login_claims_guest_learning_only_after_password_verification(
    app: Application,
) -> laravel::Result<()> {
    let account = app.post("/api/v1/auth/register").json(credentials()).await;
    account.assert_status(200);
    let account = account.json();
    let owner = account["user"]["id"].as_str().unwrap();
    let guest = app
        .post("/auth/guest")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({}))
        .await;
    guest.assert_status(200);
    let profile = guest.json();
    let id = profile["user"]["id"].as_str().unwrap();
    db::query!("INSERT INTO topics(id,learner_id,title) VALUES ('topic',{id},'Practice')")
        .insert()
        .await?;
    db::query!("INSERT INTO generation_jobs(topic_id,user_id,kind,target) VALUES ('topic',{id},'curriculum','topic')")
        .insert().await?;
    db::query!("INSERT INTO learner_topic(learner_id,topic_id,xp) VALUES ({id},'topic',42)")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO badges(learner_id,badge,earned_at)
         VALUES ({owner},'first',now()),({id},'first',now()),({id},'second',now())"
    )
    .insert()
    .await?;
    let mut invalid = credentials();
    invalid["password"] = json!("incorrect password");
    app.post("/auth/login")
        .with_cookies_from(&guest)
        .header("X-Requested-With", "XMLHttpRequest")
        .json(invalid)
        .await
        .assert_status(401);
    app.get("/auth/me")
        .with_cookies_from(&guest)
        .await
        .assert_status(200)
        .assert_json_path("user.id", id);
    app.post("/auth/login")
        .with_cookies_from(&guest)
        .header("X-Requested-With", "XMLHttpRequest")
        .json(credentials())
        .await
        .assert_status(200)
        .assert_json_path("user.id", owner);
    let xp = db::query!(
        "SELECT xp FROM learner_topic l JOIN topics t ON t.id=l.topic_id
         AND t.learner_id=l.learner_id WHERE l.learner_id={owner}"
    )
    .scalar::<i32>()
    .await?;
    assert_eq!(xp, Some(42));
    assert_eq!(
        db::query!("SELECT user_id FROM generation_jobs WHERE topic_id='topic'")
            .scalar::<String>()
            .await?
            .as_deref(),
        Some(owner)
    );
    assert_eq!(
        db::query!("SELECT count(*) FROM badges WHERE learner_id={owner}")
            .scalar::<i64>()
            .await?,
        Some(2)
    );
    app.get("/auth/me")
        .with_cookies_from(&guest)
        .await
        .assert_status(401);
    Ok(())
}

#[laravel::test]
async fn auth_limits_isolate_clients_only_behind_a_trusted_proxy(app: Application) {
    for (peer, expected) in [([10, 0, 0, 1], 200), ([192, 0, 2, 1], 429)] {
        for _ in 0..30 {
            app.post("/api/v1/auth/refresh")
                .with_ip(peer)
                .header("X-Forwarded-For", "203.0.113.1")
                .json(json!({"refreshToken":"invalid"}))
                .await
                .assert_status(401);
        }
        app.post("/api/v1/auth/guest")
            .with_ip(peer)
            .header("X-Forwarded-For", "203.0.113.2")
            .await
            .assert_status(expected);
    }
}
