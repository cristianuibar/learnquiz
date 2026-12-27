mod common;

use app::jobs::generation::run_one;
use base64::{Engine, engine::general_purpose::STANDARD};
use laravel::{db, testing::prelude::*};
use serde_json::json;

async fn personal_topic(app: &Application) -> laravel::Result<(String, String)> {
    let guest = app
        .post("/api/v1/auth/guest")
        .json(json!({}))
        .await
        .assert_status(200)
        .json();
    let user = guest["user"]["id"].as_str().unwrap();
    let token = guest["accessToken"].as_str().unwrap();
    db::query!(
        "INSERT INTO topics(id,learner_id,title,status) VALUES ('math',{user},'Math','ready')"
    )
    .insert()
    .await?;
    db::default_connection()?
        .query(
            r#"
            INSERT INTO units(id,topic_id,"order",name) VALUES ('intro','math',0,'Intro');
            INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary,visual)
            VALUES ('triangle','math','intro',0,'Triangle','Three sides',true);
        "#,
        )
        .unprepared()
        .await?;
    Ok((user.into(), token.into()))
}

#[laravel::test]
async fn visual_concept_is_generated_once_on_authorized_post_and_served_privately()
-> laravel::Result<()> {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let server = common::ModelServer::new(vec![json!({"b64_json":png})]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        let (_, token) = personal_topic(&app).await?;
        let other = app
            .post("/api/v1/auth/guest")
            .json(json!({}))
            .await
            .assert_status(200)
            .json();
        let stranger = other["accessToken"].as_str().unwrap();
        let path = "/api/v1/concepts/triangle/diagram";
        let image = "/media/concepts/triangle";
        app.post(path).token(stranger).await.assert_status(404);
        app.get(image).token(&token).await.assert_status(404);
        assert!(!run_one().await?);
        for _ in 0..2 {
            app.post(path)
                .token(&token)
                .await
                .assert_status(200)
                .assert_json_path("status", "unavailable");
        }
        assert!(run_one().await?);
        app.post(path)
            .token(&token)
            .await
            .assert_status(200)
            .assert_json_path("status", "ready")
            .assert_json_path("image.src", image);
        app.get(image).token(stranger).await.assert_status(404);
        let response = app.get(image).token(&token).await;
        response
            .assert_status(200)
            .assert_header("content-type", "image/png");
        assert_eq!(response.bytes().as_ref(), STANDARD.decode(png).unwrap());
        assert!(!run_one().await?);
        assert_eq!(server.requests().len(), 1);
        Ok(())
    })
    .await
}

#[laravel::test]
async fn prepare_next_counts_current_session_reservations_and_reuses_pending_work()
-> laravel::Result<()> {
    let server = common::ModelServer::new(vec![json!(null)]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        let (user,token) = personal_topic(&app).await?;
        db::default_connection()?.query(r#"
            INSERT INTO items(id,topic_id,concept_id,format,payload_json)
            SELECT n::text,'math','triangle','mcq',jsonb_build_object('stem','Question '||n) FROM generate_series(1,6) n;
        "#).unprepared().await?;
        db::query!("INSERT INTO learner_unit(learner_id,unit_id,unlocked_at) VALUES ({user},'intro',now())").insert().await?;
        db::query!("INSERT INTO sessions(id,learner_id,topic_id,kind,started_at,item_ids_json)
            VALUES ('play',{user},'math','session',now(),jsonb_build_array('1','2','3','4','5'))").insert().await?;
        let path = "/api/v1/sessions/play/prepare-next";
        app.post(path).token(&token).json(json!({})).await.assert_status(200);
        assert!(!run_one().await?);
        db::query!("UPDATE sessions SET item_ids_json=item_ids_json||jsonb_build_array('6') WHERE id='play'").update().await?;
        for _ in 0..2 {
            app.post(path).token(&token).json(json!({})).await.assert_status(200).assert_json_path("ok",true);
        }
        assert!(run_one().await?);
        assert!(!run_one().await?);
        assert_eq!(server.requests().len(),1);
        Ok(())
    }).await
}
