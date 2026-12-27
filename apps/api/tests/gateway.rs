mod common;
use app::domain::generation::call;
use common::ModelServer;
use laravel::db;
use serde_json::{Value, json};

async fn seed() -> laravel::Result<()> {
    db::default_connection()?.query(r#"
        INSERT INTO "user"(id,name,email,is_anonymous) VALUES ('guest','Guest','guest@example.org',true),('owner','Owner','owner@example.org',false);
        INSERT INTO topics(id,title,learner_id) VALUES ('mine','Mine','guest');
        INSERT INTO organization(id,name,slug) VALUES ('org','Company','company');
        INSERT INTO member(organization_id,user_id,role) VALUES ('org','owner','owner');
        INSERT INTO topics(id,title,org_id) VALUES ('shared','Shared','org');
    "#).unprepared().await?;
    Ok(())
}

#[laravel::test]
async fn cost_reservation_covers_unmetered_attempts() -> laravel::Result<()> {
    let server = ModelServer::new(vec![
        json!({"answer":42}),
        Value::Null,
        json!({"answer":43}),
    ]);
    let mut vars = server.env();
    vars.extend([
        ("LLM_PRICES", r#"{"test":{"in":1,"out":2}}"#),
        ("LLM_DAILY_USD", "0.018"),
    ]);
    let app = app::testing::create_with_env(&vars);
    app.scope(async || {
        seed().await?;
        let ask=|| call("mine","guest","items","test prompt");
        assert_eq!(ask().await?["answer"],42);
        let row=db::default_connection()?.query("SELECT prompt_tokens,completion_tokens,reasoning_tokens,cost_usd,ok FROM model_calls").select_one_as::<(i32,i32,i32,f64,bool)>().await?;
        assert_eq!(row,Some((12,8,3,0.000028,true)));
        assert_eq!(ask().await.unwrap_err().status(),502);
        assert_eq!(ask().await.unwrap_err().status(),429);
        assert_eq!(server.requests().len(),2);
        let failed=db::query!("SELECT error FROM model_calls WHERE NOT ok").select_as::<(String,)>().await?;
        assert_eq!(failed,vec![("HTTP 503".to_owned(),)]);
        Ok(())
    }).await
}

#[laravel::test]
async fn pending_calls_take_guest_slots_and_company_cap_spans_topics() -> laravel::Result<()> {
    let server = ModelServer::new(vec![
        json!({"ok":true}),
        json!({"ok":true}),
        json!({"ok":true}),
    ]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        seed().await?;
        db::default_connection()?
            .query(
                "
            INSERT INTO topics(id,title,org_id) VALUES ('other','Other','org');
            INSERT INTO model_calls (learner_id,purpose,model,latency_ms,ok)
                SELECT 'guest','items','test',0,false FROM generate_series(1,148);
            INSERT INTO model_calls (learner_id,purpose,model,latency_ms,ok,error)
                VALUES ('guest','items','test',0,false,'pending');
            INSERT INTO model_calls (org_id,topic_id,purpose,model,latency_ms,ok)
                SELECT 'org','other','items','test',0,true FROM generate_series(1,400);
        ",
            )
            .unprepared()
            .await?;
        let ask = || call("mine", "guest", "items", "test prompt");
        ask().await?;
        assert_eq!(ask().await.unwrap_err().status(), 429);
        assert_eq!(
            call("shared", "owner", "curriculum", "private")
                .await
                .unwrap_err()
                .status(),
            429
        );
        assert_eq!(server.requests().len(), 1);
        assert_eq!(
            db::query!("SELECT count(*) FROM model_calls WHERE learner_id='guest'")
                .scalar::<i64>()
                .await?,
            Some(150)
        );
        Ok(())
    })
    .await
}

#[laravel::test]
async fn token_and_rate_limits_refuse_before_dispatch() -> laravel::Result<()> {
    let server = ModelServer::new(vec![json!({"ok":true}), json!({"ok":true})]);
    let mut vars = server.env();
    vars.extend([("LLM_DAILY_TOKENS", "12000"), ("LLM_CALLS_PER_MINUTE", "1")]);
    let app = app::testing::create_with_env(&vars);
    app.scope(async || {
        seed().await?;
        let large = "x".repeat(9000);
        assert_eq!(
            call("mine", "guest", "items", &large)
                .await
                .unwrap_err()
                .status(),
            429
        );
        call("mine", "guest", "items", "short").await?;
        assert_eq!(
            call("shared", "owner", "plan", "short")
                .await
                .unwrap_err()
                .status(),
            429
        );
        assert_eq!(server.requests().len(), 1);
        assert_eq!(
            db::query!("SELECT count(*) FROM model_calls")
                .scalar::<i64>()
                .await?,
            Some(1)
        );
        Ok(())
    })
    .await
}
