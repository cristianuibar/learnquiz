mod common;

use app::jobs::generation::{enqueue, run_one};
use laravel::{db, testing::prelude::*};
use serde_json::json;

#[laravel::test]
async fn scheduler_recovers_abandoned_claims_and_bounds_retries() -> laravel::Result<()> {
    let server = common::ModelServer::new(vec![json!(null), json!(null)]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        db::default_connection()?.query(r#"
            INSERT INTO "user"(id,name,email) VALUES ('owner','Owner','owner@example.org');
            INSERT INTO topics(id,title,learner_id,status) VALUES ('math','Math','owner','ready');
            INSERT INTO units(id,topic_id,"order",name) VALUES ('intro','math',0,'Intro');
            INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary,gen_status,gen_token,gen_started_at)
            VALUES ('sides','math','intro',0,'Sides','Three sides','generating','old',now()-interval '11 minutes');
        "#).unprepared().await?;
        db::transaction(async |tx| enqueue(tx,"math","owner","items","sides").await).await?;
        db::query!("UPDATE generation_jobs SET claim='old',attempts=1,available_at=now()-interval '1 minute'").update().await?;
        app.command("schedule:run").await.assert_successful();
        assert_eq!(server.requests().len(),1);
        assert!(!run_one().await?);
        db::query!("UPDATE generation_jobs SET available_at=now()-interval '1 minute'").update().await?;
        assert!(run_one().await?);
        assert_eq!(server.requests().len(),2);
        assert_eq!(db::query!("SELECT count(*) FROM generation_jobs").scalar::<i64>().await?,Some(0));
        assert_eq!(db::query!("SELECT gen_status FROM concepts WHERE gen_token IS NULL").scalar::<String>().await?.as_deref(),Some("ready"));
        Ok(())
    }).await
}

#[laravel::test]
async fn changed_source_during_self_check_prevents_publication() -> laravel::Result<()> {
    let draft = |n: i32| {
        json!({"format":"cloze","stem":format!("Question {n} ____."),"options":[],"accepted_answers":["three"],
        "model_answer":"three","explanation":"Three sides.","difficulty":2,"source_quote":"Three sides.",
        "grounded":true,"bloom":"remember"})
    };
    let server = common::ModelServer::new(vec![
        json!({"items":[draft(1),draft(2),draft(3)]}),
        json!({"results":[{"index":0,"keep":true,"reasons":[]},{"index":1,"keep":true,"reasons":[]},{"index":2,"keep":true,"reasons":[]}]}),
    ]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        db::default_connection()?.query(r#"
            INSERT INTO "user"(id,name,email) VALUES ('owner','Owner','owner@example.org');
            INSERT INTO topics(id,title,learner_id,status) VALUES ('math','Math','owner','ready');
            INSERT INTO sources(id,topic_id,kind,title,body_text) VALUES ('doc','math','text','Shapes','Three sides.');
            INSERT INTO units(id,topic_id,"order",name) VALUES ('intro','math',0,'Intro');
            INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary,source_id,source_quote)
            VALUES ('sides','math','intro',0,'Sides','Three sides','doc','Three sides.');
            CREATE FUNCTION change_version() RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN
                    UPDATE sources SET version=2 WHERE id='doc';
                    RETURN NEW;
                END $$;
            CREATE TRIGGER replace_during_check AFTER UPDATE ON model_calls
                FOR EACH ROW WHEN (NEW.purpose='self_check' AND NEW.ok) EXECUTE FUNCTION change_version();
        "#).unprepared().await?;
        db::transaction(async |tx| enqueue(tx,"math","owner","items","sides").await).await?;
        assert!(run_one().await?);
        assert_eq!(server.requests().len(),2);
        assert_eq!(db::query!("SELECT version FROM sources").scalar::<i32>().await?,Some(2));
        assert_eq!(db::query!("SELECT count(*) FROM items").scalar::<i64>().await?,Some(0));
        Ok(())
    }).await
}

#[laravel::test]
async fn rate_limited_jobs_resume_at_the_next_unpaid_step() -> laravel::Result<()> {
    let draft = |n: i32| {
        json!({"format":"cloze","stem":format!("Question {n} ____."),"options":[],"accepted_answers":["three"],
        "model_answer":"three","explanation":"Three sides.","difficulty":2,"source_quote":null,
        "grounded":false,"bloom":"remember"})
    };
    let server = common::ModelServer::new(vec![
        json!({"units":[]}),
        json!({"items":[draft(1),draft(2),draft(3)]}),
        json!({"results":[{"index":0,"keep":true,"reasons":[]},{"index":1,"keep":true,"reasons":[]},{"index":2,"keep":true,"reasons":[]}]}),
    ]);
    let mut vars = server.env();
    vars.push(("LLM_CALLS_PER_MINUTE", "1"));
    let app = app::testing::create_with_env(&vars);
    app.scope(async || {
        db::default_connection()?
            .query(
                r#"
            INSERT INTO "user"(id,name,email) VALUES ('owner','Owner','owner@example.org');
            INSERT INTO model_calls(purpose,model,latency_ms,ok) VALUES ('plan','test',1,true);
        "#,
            )
            .unprepared()
            .await?;
        app::jobs::generation::create_topic("owner", "Shapes", None, None).await?;
        assert!(run_one().await?);
        assert!(server.requests().is_empty());
        assert_eq!(
            db::query!("SELECT status FROM topics")
                .scalar::<String>()
                .await?
                .as_deref(),
            Some("generating")
        );
        for purpose in ["curriculum", "items", "self_check"] {
            db::query!("UPDATE model_calls SET created_at=now()-interval '2 minutes'")
                .update()
                .await?;
            db::query!("UPDATE generation_jobs SET available_at=now()-interval '2 minutes'")
                .update()
                .await?;
            assert!(run_one().await?);
            assert_eq!(
                db::query!(
                    "SELECT purpose FROM model_calls WHERE created_at>=now()-interval '1 minute'"
                )
                .scalar::<String>()
                .await?
                .as_deref(),
                Some(purpose)
            );
        }
        assert_eq!(server.requests().len(), 3);
        assert_eq!(
            db::query!("SELECT count(*) FROM items WHERE status='active'")
                .scalar::<i64>()
                .await?,
            Some(3)
        );
        Ok(())
    })
    .await
}

#[laravel::test]
async fn provider_throttling_does_not_exhaust_curriculum_attempts() -> laravel::Result<()> {
    let server = common::ModelServer::new(vec![
        json!(429),
        json!(429),
        json!(429),
        json!({"units":[]}),
    ]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        db::query!(
            r#"INSERT INTO "user"(id,name,email) VALUES ('owner','Owner','owner@example.org')"#
        )
        .insert()
        .await?;
        app::jobs::generation::create_topic("owner", "Shapes", None, None).await?;
        for _ in 0..3 {
            assert!(run_one().await?);
            assert!(!run_one().await?);
            db::query!("UPDATE generation_jobs SET available_at=now()-interval '1 minute'")
                .update()
                .await?;
        }
        assert_eq!(
            db::query!("SELECT count(*) FROM model_calls WHERE NOT ok AND error='HTTP 429'")
                .scalar::<i64>()
                .await?,
            Some(3)
        );
        assert!(run_one().await?);
        assert_eq!(
            db::query!("SELECT status FROM topics")
                .scalar::<String>()
                .await?
                .as_deref(),
            Some("ready")
        );
        assert_eq!(server.requests().len(), 4);
        Ok(())
    })
    .await
}
