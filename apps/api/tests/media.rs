use app::domain::media::{self, storage};
use laravel::{db, testing::prelude::*};
use serde_json::json;

async fn account(app: &Application, name: &str) -> (String, String) {
    let response = app
        .post("/api/v1/auth/register")
        .json(json!({
            "name":name, "email":format!("{name}@example.com"), "password":"a long passphrase"
        }))
        .await;
    response.assert_status(200);
    let account = response.json();
    (
        account["user"]["id"].as_str().unwrap().into(),
        account["accessToken"].as_str().unwrap().into(),
    )
}

async fn company(id: &str) -> laravel::Result<()> {
    db::default_connection()?.query(r#"
        INSERT INTO organization(id,name,slug) VALUES ('org','Company','company');
        INSERT INTO org_settings(org_id,company_name,working_hours_json,logo_key)
        VALUES ('org','Company','{"start":"09:00","end":"17:00","days":[1,2,3]}','logos/org.png');
        INSERT INTO job_roles(id,org_id,name) VALUES ('job','org','Sales');
        INSERT INTO topics(id,org_id,job_role_id,title,status) VALUES ('topic','org','job','Sales','ready');
        INSERT INTO units(id,topic_id,"order",name) VALUES ('unit','topic',1,'Intro');
        INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary,image_key)
        VALUES ('intro 1','topic','unit',1,'Sales','Basics','concepts/intro.png');
        INSERT INTO items(id,concept_id,topic_id,format,payload_json)
        VALUES ('item-1','intro 1','topic','mcq','{"image":{"key":"photo.jpg"},"stem":"What comes first?"}');
    "#).unprepared().await?;
    db::query!("INSERT INTO member(organization_id,user_id) VALUES ('org',{id})")
        .insert()
        .await?;
    db::query!("INSERT INTO member_role_assignments(user_id,org_id,job_role_id,assigned_at) VALUES ({id},'org','job',now())").insert().await?;
    Ok(())
}

#[laravel::test]
async fn company_media_checks_current_roles_and_invite_scope(
    app: Application,
) -> laravel::Result<()> {
    let (id, learner) = account(&app, "learner").await;
    let (other, admin) = account(&app, "other").await;
    company(&id).await?;
    db::query!("INSERT INTO invitation(id,organization_id,email,expires_at,inviter_id,job_role_id,invitee_name)
    VALUES ('invite','org','new@example.com',now()+interval '1 day',{id},'job','New')").insert().await?;
    storage::put("items/item-1/photo.jpg", vec![0xff, 0xd8], "image/jpeg").await?;
    storage::put("concepts/intro.png", b"diagram".to_vec(), "image/png").await?;
    storage::put("logos/org.png", b"logo".to_vec(), "image/png").await?;
    let item = "/media/items/item-1";
    let diagram = "/media/concepts/intro%201";
    let logo = "/api/org/org/logo?v=5";
    for url in [item, diagram, logo] {
        app.get(url).await.assert_status(401);
    }
    app.get(item).token(&admin).await.assert_status(404);
    app.get(logo).token(&admin).await.assert_status(403);
    app.get("/api/invites/org/logo").await.assert_status(404);
    for response in [
        app.get(logo).token(&learner).await,
        app.get("/api/invites/invite/logo").await,
    ] {
        response
            .assert_status(200)
            .assert_header("cache-control", "private, no-store")
            .assert_header("x-content-type-options", "nosniff")
            .assert_header("content-security-policy", "default-src 'none'; sandbox");
        assert_eq!(response.text(), "logo");
    }
    db::query!(
        "INSERT INTO member(organization_id,user_id,role) VALUES ('org',{other},'member,admin')"
    )
    .insert()
    .await?;
    for token in [&learner, &admin] {
        let response = app.get(item).token(token).await;
        response
            .assert_status(200)
            .assert_header("content-type", "image/jpeg")
            .assert_header("cache-control", "private, max-age=86400")
            .assert_header("x-content-type-options", "nosniff")
            .assert_header(
                "content-security-policy",
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            );
        assert_eq!(response.bytes().as_ref(), &[0xff, 0xd8]);
    }
    app.get(diagram).token(&admin).await.assert_status(404);
    app.get(diagram)
        .token(&learner)
        .await
        .assert_status(200)
        .assert_header("content-type", "image/png")
        .assert_header("cache-control", "private, max-age=86400")
        .assert_header("x-content-type-options", "nosniff")
        .assert_see("diagram");
    let lookup = "/api/v1/concepts/intro%201/diagram";
    app.post(lookup)
        .token(&learner)
        .json(json!({"conceptId":"other"}))
        .await
        .assert_status(200)
        .assert_json_path("status", "ready")
        .assert_json_path("image.src", diagram)
        .assert_json_path("image.alt", "Sales: Basics");
    storage::put("items/item-1/photo.jpg", b"bad".to_vec(), "text/html").await?;
    app.get(item).token(&learner).await.assert_status(404);
    db::default_connection()?
        .query(r#"UPDATE items SET payload_json='{"image":{"key":"other/file.png"}}'"#)
        .update()
        .await?;
    storage::put("items/item-1/other/file.png", vec![1], "image/png").await?;
    app.get(item).token(&learner).await.assert_status(404);
    for (visual, status) in [(true, "unavailable"), (false, "disabled")] {
        db::query!("UPDATE concepts SET image_key=NULL,visual={visual}")
            .update()
            .await?;
        app.post(lookup)
            .token(&learner)
            .await
            .assert_status(200)
            .assert_json_path("status", status);
        app.get(diagram).token(&learner).await.assert_status(404);
    }
    db::query!("UPDATE topics SET learner_id={id} WHERE id='topic'")
        .update()
        .await?;
    db::query!("DELETE FROM member WHERE user_id={id}")
        .delete()
        .await?;
    app.post(lookup).token(&learner).await.assert_status(404);
    Ok(())
}

#[laravel::test]
async fn voice_upload_stays_disabled(app: Application) {
    let guest = app.post("/api/v1/auth/guest").json(json!({})).await.json();
    let token = guest["accessToken"].as_str().unwrap();
    let url = "/api/v1/sessions/session/transcribe";
    app.post(url)
        .token(token)
        .json(json!({}))
        .await
        .assert_status(400);
    app.post(url).token(token).header("Content-Type","multipart/form-data; boundary=quiz")
        .body("--quiz\r\nContent-Disposition: form-data; name=\"itemId\"\r\n\r\nitem\r\n--quiz\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a.webm\"\r\nContent-Type: audio/webm\r\n\r\naudio\r\n--quiz--\r\n")
        .await.assert_status(404).assert_json_path("error","Voice answers are unavailable. Type your answer instead.");
}

#[laravel::test]
async fn company_hours_bound_delivery_and_accepted_pushes_are_not_replayed(
    app: Application,
) -> laravel::Result<()> {
    let (id, token) = account(&app, "student").await;
    company(&id).await?;
    let settings = "/api/v1/push/settings";
    let preferences = "/api/v1/push/preferences";
    app.get(settings)
        .await
        .assert_status(401)
        .assert_json_path("error", "Unauthorized");
    app.post(settings)
        .token(&token)
        .await
        .assert_status(404)
        .assert_json_path("error", "Not found");
    app.put(preferences)
        .token(&token)
        .header("content-type", "application/json")
        .body("{")
        .await
        .assert_status(400)
        .assert_json_path("error", "Invalid JSON body");
    let guest = app.post("/api/v1/auth/guest").json(json!({})).await.json();
    app.get(settings)
        .token(guest["accessToken"].as_str().unwrap())
        .await
        .assert_status(403);
    db::query!("INSERT INTO learner_item(learner_id,item_id,due,stability,difficulty,state) VALUES ({id},'item-1','2025-01-01',1,1,1)").insert().await?;
    app.get(settings)
        .token(&token)
        .await
        .assert_status(200)
        .assert_json_path("company.name", "Company")
        .assert_json_path("schedule.preview", "What comes first?")
        .assert_json_path("schedule.dailyCap", 6);
    let prefs = |start, days| json!({"paused":false,"startMinute":start,"endMinute":960,"timezone":"Europe/Paris","days":days});
    for input in [
        prefs(500, vec![1]),
        prefs(600, vec![1, 7]),
        prefs(600, vec![1, 1]),
    ] {
        app.put(preferences)
            .token(&token)
            .json(input)
            .await
            .assert_status(400);
    }
    app.put(preferences)
        .token(&token)
        .json(prefs(600, vec![1]))
        .await
        .assert_status(200)
        .assert_json_path("saved", true);
    app.put("/api/v1/push/expo")
        .token(&token)
        .json(json!({"token":"ExponentPushToken[abc]"}))
        .await
        .assert_status(200);
    app.get(settings)
        .token(&token)
        .await
        .assert_json_path("prefs.timezone", "UTC")
        .assert_json_path("prefs.days", json!([1]))
        .assert_json_path("schedule.window.startMinute", 600)
        .assert_json_path("endpoints", json!([]));
    let monday_10_utc = 1736157600000_i64;
    let send = async |request: reqwest::Request| {
        assert_eq!(
            db::query!(
                "SELECT pg_try_advisory_xact_lock(hashtextextended('learnquiz:due-pushes',0))"
            )
            .scalar::<bool>()
            .await
            .unwrap(),
            Some(false)
        );
        assert_eq!(
            request.url().as_str(),
            "https://exp.host/--/api/v2/push/send"
        );
        let body: serde_json::Value =
            serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(body["title"], "What comes first?");
        assert!(
            body["data"]["url"]
                .as_str()
                .unwrap()
                .starts_with("/play/quick/item-1?pushId=")
        );
        Some(
            http::Response::builder()
                .status(200)
                .body(r#"{"data":{"status":"ok"}}"#)
                .unwrap()
                .into(),
        )
    };
    for (offset, expected) in [(-3600000, 0), (0, 1), (60000, 0)] {
        assert_eq!(
            media::delivery::send_due_learning_pushes_with(monday_10_utc + offset, send).await?,
            expected
        );
    }
    assert_eq!(
        db::query!("SELECT count(*) FROM push_log WHERE outcome='accepted' AND item_id='item-1'")
            .scalar::<i64>()
            .await?,
        Some(1)
    );
    Ok(())
}

#[laravel::test]
async fn offline_release_cannot_remove_a_reassigned_phone_or_replay_a_credential(
    app: Application,
) -> laravel::Result<()> {
    let (_, old) = account(&app, "old").await;
    let (id, new) = account(&app, "new").await;
    let url = "/api/v1/push/expo";
    let device = "/api/v1/push/expo/device";
    let endpoint = "ExponentPushToken[shared_1]";
    let first = "11111111-1111-4111-8111-111111111111";
    let second = "22222222-2222-4222-8222-222222222222";
    let release = |credential: &str| json!({"endpoint":endpoint,"credential":credential});
    let register = |credential: &str| json!({"token":endpoint,"credential":credential});
    for (user, credential) in [(&old, first), (&new, second)] {
        app.put(url)
            .token(user)
            .json(register(credential))
            .await
            .assert_status(200)
            .assert_json_path("releasable", true);
    }
    app.delete(device)
        .json(release(first))
        .await
        .assert_status(200)
        .assert_json_path("subscribed", false);
    app.put(url)
        .token(&old)
        .json(register(first))
        .await
        .assert_status(409)
        .assert_json_path("error", "This registration was already released.");
    app.delete(url)
        .token(&new)
        .json(json!({"endpoint":endpoint}))
        .await
        .assert_status(200)
        .assert_json_path("released", false);
    assert_eq!(
        db::query!("SELECT user_id FROM push_subscriptions WHERE endpoint={endpoint}")
            .scalar::<String>()
            .await?,
        Some(id.clone())
    );
    for _ in 0..2 {
        app.delete(device)
            .json(release(second))
            .await
            .assert_status(200);
    }
    assert_eq!(
        db::query!("SELECT enabled FROM push_prefs WHERE user_id={id}")
            .scalar::<bool>()
            .await?,
        Some(false)
    );
    app.put(url)
        .token(&new)
        .json(register(second))
        .await
        .assert_status(409);
    app.put(url)
        .token(&new)
        .json(json!({"token":endpoint}))
        .await
        .assert_status(200)
        .assert_json_path("releasable", false);
    app.delete(url)
        .token(&new)
        .json(json!({"endpoint":endpoint}))
        .await
        .assert_status(200)
        .assert_json_path("released", true);
    db::query!("UPDATE push_revocations SET revoked_at=now()-interval '25 hours'")
        .update()
        .await?;
    assert_eq!(
        media::delete_old_revocations(laravel::now().timestamp().as_millisecond()).await?,
        2
    );
    Ok(())
}
