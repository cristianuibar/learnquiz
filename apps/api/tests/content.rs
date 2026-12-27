mod common;

use app::jobs::generation::run_one;
use laravel::{db, testing::prelude::*};
use serde_json::{Value, json};

async fn build(app: &Application, duplicate: bool) -> laravel::Result<()> {
    let owner = app
        .post("/api/v1/auth/register")
        .json(json!({"name":"Alex","email":"owner@example.com","password":"a long passphrase"}))
        .await
        .json();
    let token = owner["accessToken"].as_str().unwrap();
    app.post("/api/v1/organizations")
        .token(token)
        .json(json!({"name":"Fleet","roleName":"Driver"}))
        .await
        .assert_status(200);
    let role = db::query!("SELECT id FROM job_roles")
        .scalar::<String>()
        .await?
        .unwrap();
    for _ in 0..=u8::from(duplicate) {
        db::query!("INSERT INTO sources(topic_id,kind,title,body_text,version)
             SELECT id,'text','Starting','Check  brakes. Start engine.',2 FROM topics WHERE job_role_id={role}")
             .insert().await?;
    }
    let path = format!("/api/v1/organizations/fleet/roles/{role}/curriculum");
    app.post(&path)
        .token(token)
        .json(json!({}))
        .await
        .assert_status(200);
    app.post(&path)
        .token(token)
        .json(json!({}))
        .await
        .assert_status(409);
    assert!(run_one().await?);
    Ok(())
}

fn curriculum() -> Value {
    json!({"units":[{"name":"Departure","summary":"Starting the vehicle","concepts":[
        {"name":"Inspect","summary":"Inspect the vehicle","visual":false,"prerequisites":["Ignition"],"source_quote":"check brakes.","critical":true,"misconceptions":[]},
        {"name":"Ignition","summary":"Start the vehicle","visual":false,"prerequisites":["Inspect"],"source_quote":"Start engine.","critical":true,"misconceptions":[]}
    ]}]})
}

#[laravel::test]
async fn role_build_publishes_only_grounded_reviewed_questions() -> laravel::Result<()> {
    let draft = |stem: &str| {
        json!({"format":"cloze","stem":stem,"options":[],"accepted_answers":["brakes"],
        "model_answer":"brakes","explanation":"Check brakes.","difficulty":2,"source_quote":"check brakes.",
        "grounded":true,"bloom":"remember"})
    };
    let server = common::ModelServer::new(vec![
        curriculum(),
        json!({"items":[draft("Check ____."),draft("No blank"),draft("Reject ____."), draft("Try ____.")]}),
        json!({"results":[{"index":0,"keep":true,"reasons":[]},{"index":1,"keep":false,"reasons":["Wrong answer"]}]}),
        Value::Null,
    ]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        db::default_connection()?.query("
            CREATE FUNCTION simulate_slow_calls() RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN
                    UPDATE generation_jobs SET available_at=available_at-interval '6 minutes' WHERE claim IS NOT NULL;
                    RETURN NEW;
                END $$;
            CREATE TRIGGER slow_round AFTER UPDATE ON model_calls
                FOR EACH ROW WHEN (NEW.purpose IN ('items','self_check') AND NEW.ok) EXECUTE FUNCTION simulate_slow_calls();
        ").unprepared().await?;
        build(&app,false).await?;
        assert_eq!(db::query!("SELECT count(*) FROM concept_edges").scalar::<i64>().await?,Some(1));
        assert!(run_one().await?);
        assert_eq!(db::query!("SELECT i.payload_json->>'stem',i.source_version,c.gen_status,i.payload_json->>'source_quote'
            FROM items i JOIN concepts c ON c.id=i.concept_id JOIN sources s ON s.id=i.source_id WHERE i.status='active'")
            .select_as::<(String,i32,String,String)>().await?,
            vec![("Check ____.".into(),2,"ready".into(),"Check  brakes.".into())]);
        Ok(())
    }).await
}

#[laravel::test]
async fn ambiguous_document_quote_prevents_publication() -> laravel::Result<()> {
    let server = common::ModelServer::new(vec![curriculum()]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        build(&app, true).await?;
        assert_eq!(server.requests().len(), 1);
        assert_eq!(
            db::query!("SELECT count(*) FROM units")
                .scalar::<i64>()
                .await?,
            Some(0)
        );
        assert_eq!(
            db::query!("SELECT count(*) FROM topics WHERE status='ready'")
                .scalar::<i64>()
                .await?,
            Some(0)
        );
        Ok(())
    })
    .await
}

#[laravel::test]
async fn personal_path_survives_invalid_output_and_rejects_capped_creation() -> laravel::Result<()>
{
    let server = common::ModelServer::new(vec![json!({"units":[]})]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        let xhr = "XMLHttpRequest";
        let guest = app.post("/auth/guest").header("X-Requested-With", xhr).json(json!({})).await;
        let account = guest.assert_status(200).json();
        let user = account["user"]["id"].as_str().unwrap();
        let submit = |path| app.post(path).with_cookies_from(&guest).header("X-Requested-With", xhr);
        let created = submit("/learn/topic").json(json!({"topic":" Mechanics ","goal":"Basics","sourceText":"A lever pivots."}))
            .await.assert_status(200).json();
        let topic = created["topicId"].as_str().unwrap();
        assert!(run_one().await?);
        assert_eq!(db::query!("SELECT t.title,t.generated_by,l.level,s.body_text FROM topics t
            JOIN learner_topic l ON l.topic_id=t.id AND l.learner_id=t.learner_id JOIN sources s ON s.topic_id=t.id
            WHERE t.id={topic} AND t.status='ready'").select_one_as::<(String,Option<String>,i32,String)>().await?,
            Some(("Mechanics".into(),None,3,"A lever pivots.".into())));
        assert_eq!(db::query!("SELECT count(*) FROM generation_jobs WHERE topic_id={topic} AND kind='items'").scalar::<i64>().await?,Some(12));
        db::query!("INSERT INTO model_calls (learner_id,purpose,model,latency_ms,ok)
                SELECT {user},'items','test',0,false FROM generate_series(1,149)").insert().await?;
        submit("/learn/topic-status").json(json!({"topicId":topic})).await
            .assert_status(200).assert_json_path("status","generating");
        submit("/learn/topic").json(json!({"topic":"Another","sourceText":"Should be rolled back"}))
            .await.assert_status(429);
        assert_eq!(db::query!("SELECT count(*) FROM topics").scalar::<i64>().await?,Some(1));
        assert_eq!(server.requests().len(),1);
        Ok(())
    }).await
}

#[laravel::test]
async fn throttled_later_round_resumes_without_reusing_rejected_drafts() -> laravel::Result<()> {
    let draft = |stem: &str| {
        json!({"format":"cloze","stem":stem,"options":[],"accepted_answers":["brakes"],
        "model_answer":"brakes","explanation":"Check brakes.","difficulty":2,"source_quote":"check brakes.",
        "grounded":true,"bloom":"remember"})
    };
    let server = common::ModelServer::new(vec![
        curriculum(),
        json!({"items":[draft("Rejected ____.")]}),
        json!({"results":[{"index":0,"keep":false,"reasons":["Ambiguous"]}]}),
        json!(429),
        json!(429),
        json!({"items":[draft("Rejected ____."),draft("Check ____.")]}),
        json!({"results":[{"index":0,"keep":true,"reasons":[]}]}),
        json!({"items":[]}),
    ]);
    let app = app::testing::create_with_env(&server.env());
    app.scope(async || {
        build(&app,false).await?;
        db::query!("UPDATE generation_jobs SET available_at=now()+interval '1 day' WHERE target IN (SELECT id FROM concepts WHERE name='Ignition')").update().await?;
        for _ in 0..2 {
            assert!(run_one().await?);
            assert!(!run_one().await?);
            db::query!("UPDATE generation_jobs SET available_at=now() WHERE target IN (SELECT id FROM concepts WHERE name='Inspect')").update().await?;
        }
        assert!(run_one().await?);
        assert_eq!(db::query!("SELECT payload_json->>'stem' FROM items WHERE status='active'").select_as::<(String,)>().await?,vec![("Check ____.".into(),)]);
        Ok(())
    }).await
}
