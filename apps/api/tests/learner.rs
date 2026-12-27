use laravel::{db, testing::prelude::*};
use serde_json::Value;

async fn get(app: &Application, token: &str, path: &str) -> Value {
    app.get(format!("/api/v1/{path}"))
        .token(token)
        .await
        .assert_status(200)
        .json()
}

async fn post(app: &Application, token: &str, path: &str, body: Value) -> Value {
    app.post(format!("/api/v1/{path}"))
        .token(token)
        .json(body)
        .await
        .assert_status(200)
        .json()
}

async fn employee(app: &Application) -> laravel::Result<Value> {
    let account = app
        .post("/api/v1/auth/register")
        .json(json!({"email":"employee@example.com","name":"Devon","password":"a long passphrase"}))
        .await
        .assert_status(200)
        .json();
    let user = account["user"]["id"].as_str().unwrap();
    db::default_connection()?.query(r#"
        INSERT INTO organization(id,name,slug) VALUES ('co','Lab','lab'),('other','School','school');
        INSERT INTO job_roles(id,org_id,name) VALUES ('tech','co','Technician');
        INSERT INTO topics(id,org_id,job_role_id,title,status) VALUES ('safety','co','tech','Safety','ready');
        INSERT INTO sources(id,topic_id,kind,title,body_text) VALUES ('doc','safety','text','Manual','Stop the machine.');
        INSERT INTO units(id,topic_id,"order",name,procedure_json) VALUES ('unit','safety',0,'Shutdown',
            '{"sources":"doc@1","graph":{"nodes":[{"id":"s","kind":"step","label":"Stop","critical":true}],"edges":[]}}');
        INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary,source_id,critical,misconceptions_json)
            VALUES ('stop','safety','unit',0,'Stop','Emergency stop','doc',true,'["Wait for help"]');
        INSERT INTO items(id,topic_id,concept_id,source_id,source_version,format,payload_json)
            VALUES ('button','safety','stop','doc',1,'mcq',
                '{"format":"mcq","stem":"Which button stops the machine?","options":[
                    {"id":"a","text":"Red","is_correct":true,"feedback":"Stops"},
                    {"id":"b","text":"Blue","is_correct":false,"feedback":"Resets"},
                    {"id":"c","text":"Green","is_correct":false,"feedback":"Starts"}],
                    "accepted_answers":[],"model_answer":"Red","explanation":"Use the red button",
                    "difficulty":3,"source_quote":"Stop the machine.","grounded":true,"bloom":"remember"}');
    "#).unprepared().await?;
    db::query!("INSERT INTO member(organization_id,user_id) VALUES ('co',{user})")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO member_role_assignments(user_id,org_id,job_role_id,assigned_at)
                VALUES ({user},'co','tech',now())"
    )
    .insert()
    .await?;
    Ok(account)
}

fn answer(option: &str) -> Value {
    json!({"itemId":"button","answer":{"optionId":option},"confidence":"sure","responseMs":1200})
}

#[laravel::test]
async fn placement_and_practice_record_each_slot_and_completion_once(
    app: Application,
) -> laravel::Result<()> {
    let account = employee(&app).await?;
    let token = account["accessToken"].as_str().unwrap();
    db::query!("UPDATE job_roles SET benchmark=0.45 WHERE id='tech'")
        .statement()
        .await?;
    let today = get(&app, token, "today").await;
    assert_eq!(today["role"]["company"], "Lab");
    db::query!("UPDATE concepts SET gen_status='pending' WHERE id='stop'")
        .update()
        .await?;
    let pending = get(&app, token, "today").await;
    assert_eq!(pending["role"]["paused"], true);
    assert_eq!(pending["role"]["building"], Value::Null);
    db::query!("UPDATE concepts SET gen_status='ready' WHERE id='stop'")
        .update()
        .await?;
    assert_eq!(today["plan"]["start"], "placement");
    let start = post(&app, token, "topics/safety/placement", json!({})).await;
    assert_eq!(
        post(&app, token, "topics/safety/placement", json!({})).await,
        start
    );
    let placement = format!("sessions/{}", start["sessionId"].as_str().unwrap());
    let session = get(&app, token, &placement).await;
    assert_eq!(session["item"]["id"], "button");
    for key in [
        "payload",
        "model_answer",
        "accepted_answers",
        "explanation",
        "correctOptionIds",
        "source_quote",
    ] {
        assert!(session["item"].get(key).is_none(), "{key} leaked");
    }
    for option in session["item"]["options"].as_array().unwrap() {
        assert_eq!(*option, json!({"id":option["id"],"text":option["text"]}));
    }
    let submit = format!("{placement}/answer");
    let mut invalid = answer("a");
    invalid["answer"]["text"] = json!("Red");
    app.post(format!("/api/v1/{submit}"))
        .token(token)
        .json(invalid)
        .await
        .assert_status(400);
    let reveal = post(&app, token, &submit, answer("a")).await;
    assert_eq!(reveal["state"], "A");
    assert_eq!(reveal["correctOptionIds"], json!(["a"]));
    assert_eq!(reveal["sourceTitle"], "Manual");
    assert_eq!(reveal["pKnownBefore"], 0.2);
    assert!((reveal["pKnownAfter"].as_f64().unwrap() - 0.4945945946).abs() < 1e-9);
    assert_eq!(post(&app, token, &submit, answer("a")).await, reveal);
    app.post(format!("/api/v1/{submit}"))
        .token(token)
        .json(answer("b"))
        .await
        .assert_status(409);
    assert_eq!(
        post(&app, token, &format!("{placement}/next"), json!({})).await["ended"],
        true
    );
    let result = post(&app, token, &format!("{placement}/end"), json!({})).await;
    assert_eq!(result["level"], 4);
    assert_eq!(result["total"], 1);
    assert_eq!(result["xp"], 0);
    let today = get(&app, token, "today").await;
    assert_eq!(today["plan"]["start"], "session");
    assert_eq!(today["plan"]["sessionDone"], true);
    let review = db::query!(
        "SELECT (extract(epoch FROM due)*1000)::bigint FROM learner_item
        WHERE item_id='button' AND reps=1 AND due-last_review=interval '10 minutes'"
    )
    .scalar::<i64>()
    .await?;
    assert_eq!(
        today["plan"]["nextReviewAt"].as_i64().unwrap(),
        review.unwrap()
    );
    let path = get(&app, token, "topics/safety/path").await;
    assert_eq!(path["units"][0]["unlocked"], true);
    assert_eq!(path["units"][0]["concepts"][0]["answeredCount"], 1);
    assert_eq!(path["mastery"], reveal["pKnownAfter"]);

    let practice = post(
        &app,
        token,
        "topics/safety/sessions",
        json!({"unitId":"unit"}),
    )
    .await;
    let run = format!("sessions/{}", practice["sessionId"].as_str().unwrap());
    assert_eq!(
        post(&app, token, &format!("{run}/prepare-next"), json!({})).await,
        json!({"ok":true})
    );
    let wrong = post(&app, token, &format!("{run}/answer"), answer("b")).await;
    assert_eq!(wrong["state"], "D");
    assert_eq!(wrong["chosenFeedback"], "Resets");
    assert_eq!(wrong["returnsThisSession"], true);
    let next = format!("{run}/next");
    let retry = post(&app, token, &next, json!({"why":"Avoid injury"})).await;
    assert_eq!(retry["progress"], json!({"position":2,"total":2}));
    assert_eq!(post(&app, token, &next, json!({})).await, retry);
    let corrected = post(&app, token, &format!("{run}/answer"), answer("a")).await;
    let end = format!("{run}/end");
    let summary = post(&app, token, &end, json!({})).await;
    assert_eq!(summary["total"], 2);
    assert_eq!(summary["correct"], 1);
    assert_eq!(summary["xp"], 30);
    assert_eq!(post(&app, token, &end, json!({})).await, summary);
    db::default_connection()?.query(r#"
        INSERT INTO sources(id,topic_id,kind,title,body_text,created_at)
            SELECT 'annex','safety','text','Annex','Call for help.',proficient_at + interval '1 millisecond'
            FROM member_role_assignments WHERE job_role_id='tech' AND proficient_at IS NOT NULL;
        INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary,source_id)
            VALUES ('call','safety','unit',1,'Call','Call for help','annex');
    "#).unprepared().await?;
    let profile = get(&app, token, "me/profile?org=other&learnerId=someone").await;
    assert_eq!(profile["name"], "Devon");
    assert_eq!(profile["readOnly"], false);
    assert_eq!(profile["sessionCounts"]["total"], 2);
    assert_eq!(profile["mastery"], corrected["pKnownAfter"]);
    assert_eq!(profile["units"][0]["concepts"][1]["measured"], false);
    assert_eq!(
        profile["units"][0]["mastery"],
        corrected["pKnownAfter"].as_f64().unwrap() / 2.0
    );
    assert_eq!(profile["weeks"][0]["mastery"], corrected["pKnownAfter"]);
    assert!(profile["proficiency"]["achievedAt"].is_i64());
    assert_eq!(profile["confidentErrors"][0]["id"], wrong["attemptId"]);
    assert!(profile["confidentErrors"][0]["correctedAt"].is_i64());
    assert_eq!(db::query!("SELECT xp FROM learner_topic JOIN learner_concept USING (learner_id)
        JOIN learner_item USING (learner_id) WHERE n_attempts=3 AND reps=3 AND last_wrong_confident_at IS NULL")
        .scalar::<i32>().await?,Some(30));
    Ok(())
}

#[laravel::test]
async fn role_content_requires_current_assignment_and_progress_is_private(
    app: Application,
) -> laravel::Result<()> {
    let account = employee(&app).await?;
    let token = account["accessToken"].as_str().unwrap();
    let user = account["user"]["id"].as_str().unwrap();
    let colleague = app.post("/api/v1/auth/register")
        .json(json!({"email":"colleague@example.com","name":"Jamie","password":"another long passphrase"}))
        .await.assert_status(200).json();
    let peer = colleague["accessToken"].as_str().unwrap();
    let peer_id = colleague["user"]["id"].as_str().unwrap();
    db::query!(
        "INSERT INTO member(organization_id,user_id,role) VALUES ('other',{peer_id},'owner')"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO push_log(id,user_id,subscription_id,outcome,item_id)
        VALUES ('notice',{user},'device','accepted','button')"
    )
    .insert()
    .await?;
    app.get("/api/v1/today")
        .await
        .assert_status(401)
        .assert_json_path("error", "Unauthorized");
    app.post("/api/v1/today")
        .token(token)
        .await
        .assert_status(404)
        .assert_json_path("error", "Not found");
    app.get("/api/v1/sessions/absent/unknown")
        .token(token)
        .await
        .assert_status(404)
        .assert_json_path("error", "Not found");
    let response = app.get("/api/v1/topics/safety/path").token(peer).await;
    assert!(response.assert_status(404).json()["error"].is_string());
    app.get("/api/v1/units/unit/procedure")
        .token(peer)
        .await
        .assert_status(404);
    let procedure = get(&app, token, "units/unit/procedure").await;
    assert_eq!(procedure["status"], "ready");
    assert_eq!(procedure["graph"]["nodes"][0]["label"], "Stop");

    let quick = json!({"itemId":"button","pushId":"notice"});
    let session = post(&app, token, "sessions/quick", quick.clone()).await;
    assert_eq!(
        post(&app, token, "sessions/quick", quick.clone()).await,
        session
    );
    let run = format!("sessions/{}", session["sessionId"].as_str().unwrap());
    assert_eq!(get(&app, token, &run).await["kind"], "mini");
    let reveal = post(&app, token, &format!("{run}/answer"), answer("a")).await;
    let history = "concepts/stop/items";
    assert_eq!(
        get(&app, token, history).await["items"][0]["payload"]["model_answer"],
        "Red"
    );

    db::query!("INSERT INTO member(organization_id,user_id) VALUES ('co',{peer_id})")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO member_role_assignments(user_id,org_id,job_role_id,assigned_at)
        VALUES ({peer_id},'co','tech',now())"
    )
    .insert()
    .await?;
    assert_eq!(get(&app, peer, history).await["items"], json!([]));
    app.get(format!("/api/v1/{run}"))
        .token(peer)
        .await
        .assert_status(404);
    app.post("/api/v1/sessions/quick")
        .token(peer)
        .json(quick)
        .await
        .assert_status(404);
    app.post("/api/v1/items/button/report")
        .token(peer)
        .json(json!({"attemptId":reveal["attemptId"]}))
        .await
        .assert_status(404);
    let dispute = json!({"conceptId":"stop","note":"Out of date"});
    for _ in 0..2 {
        post(&app, token, "me/result-flags", dispute.clone()).await;
    }
    assert_eq!(
        db::query!(
            "SELECT attempt_id FROM item_flags WHERE reason='unfair-result' AND user_id={user}"
        )
        .scalar::<String>()
        .await?
        .unwrap(),
        reveal["attemptId"]
    );
    post(
        &app,
        token,
        "items/button/report",
        json!({"reason":"unclear","attemptId":reveal["attemptId"]}),
    )
    .await;
    assert_eq!(
        db::query!("SELECT array_agg(reason)::text FROM item_flags WHERE user_id={user}")
            .scalar::<String>()
            .await?
            .as_deref(),
        Some("{unclear}")
    );
    assert_eq!(get(&app, token, history).await["items"], json!([]));
    app.post("/api/v1/sessions/quick")
        .token(token)
        .json(json!({"itemId":"button"}))
        .await
        .assert_status(404);
    post(&app, peer, "sessions/quick", json!({"itemId":"button"})).await;

    db::query!("UPDATE sources SET version=2 WHERE id='doc'")
        .statement()
        .await?;
    assert!(get(&app, token, "units/unit/procedure").await.is_null());
    db::query!("DELETE FROM member WHERE organization_id='co' AND user_id={user}")
        .statement()
        .await?;
    app.post(format!("/api/v1/{run}/end"))
        .token(token)
        .json(json!({}))
        .await
        .assert_status(404);
    app.post("/api/v1/me/result-flags")
        .token(token)
        .json(dispute)
        .await
        .assert_status(403);
    assert_eq!(
        get(&app, token, "today").await,
        json!({"topic":null,"role":null,"plan":null})
    );
    Ok(())
}

#[laravel::test]
async fn quick_answers_preserve_partial_credit_and_skip_unavailable_grading(
    app: Application,
) -> laravel::Result<()> {
    let account = employee(&app).await?;
    let token = account["accessToken"].as_str().unwrap();
    for (format, response, state) in [
        ("multi", json!({"optionIds":["a"]}), "P"),
        ("order", json!({"order":["a","b","c"]}), "A"),
        ("cloze", json!({"text":"007"}), "D"),
        ("short", json!({"text":"Use the red button"}), "ungraded"),
    ] {
        let options: Vec<_> = match format {
            "multi" => vec!["a", "b", "c", "d"],
            "order" => vec!["a", "b", "c"],
            _ => vec![],
        }
        .into_iter()
        .map(|id| {
            json!({"id":id,"text":id,"feedback":"Step","is_correct":format=="order" || id<"c"})
        })
        .collect();
        let payload = json!({"format":format,"stem":"The value is ____","options":options,
            "accepted_answers":if format=="cloze" {vec!["0.07"]} else {vec![]},
            "model_answer":"Stop","explanation":"Emergency stop","difficulty":3,
            "source_quote":null,"grounded":false,"bloom":"remember"})
        .to_string();
        db::query!(
            "INSERT INTO items(id,topic_id,concept_id,format,payload_json)
            VALUES ({format},'safety','stop',{format},{payload}::jsonb)"
        )
        .insert()
        .await?;
        let session = post(&app, token, "sessions/quick", json!({"itemId":format})).await;
        let run = format!("sessions/{}", session["sessionId"].as_str().unwrap());
        if format == "order" {
            let item = get(&app, token, &run).await;
            let ids: Vec<_> = item["item"]["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(|o| o["id"].as_str().unwrap())
                .collect();
            assert_ne!(ids, ["a", "b", "c"]);
        }
        let reveal = post(
            &app,
            token,
            &format!("{run}/answer"),
            json!({"itemId":format,"answer":response,"confidence":"sure","responseMs":500}),
        )
        .await;
        assert_eq!(reveal["state"], state);
        assert_eq!(reveal["returnsThisSession"], false);
        if format == "multi" {
            assert_eq!(reveal["score"], 0.5);
            assert_eq!(reveal["detail"]["total"], 2);
        }
        let summary = post(&app, token, &format!("{run}/end"), json!({})).await;
        if format == "short" {
            assert_eq!(reveal["attemptId"], Value::Null);
            assert_eq!(reveal["pKnownAfter"], reveal["pKnownBefore"]);
            assert_eq!(summary["ungraded"], 1);
            assert_eq!(summary["total"], 0);
        }
    }
    assert_eq!(
        db::query!("SELECT n_attempts FROM learner_concept WHERE concept_id='stop'")
            .scalar::<i32>()
            .await?,
        Some(3)
    );
    assert_eq!(
        db::query!("SELECT count(*) FROM learner_item WHERE item_id='short'")
            .scalar::<i64>()
            .await?,
        Some(0)
    );
    Ok(())
}

#[laravel::test]
async fn personal_reviews_use_the_bearer_and_decoded_topic_even_with_body_overrides(
    app: Application,
) -> laravel::Result<()> {
    let guest = app
        .post("/api/v1/auth/guest")
        .json(json!({}))
        .await
        .assert_status(200)
        .json();
    let user = guest["user"]["id"].as_str().unwrap();
    let token = guest["accessToken"].as_str().unwrap();
    let topic = "my notes%2F";
    db::query!(
        "INSERT INTO topics(id,learner_id,title,status) VALUES({topic},{user},'Notes','ready')"
    )
    .insert()
    .await?;
    db::query!("INSERT INTO learner_topic(learner_id,topic_id) VALUES({user},{topic})")
        .insert()
        .await?;
    db::query!(r#"INSERT INTO units(id,topic_id,"order",name) VALUES('u',{topic},0,'Unit')"#)
        .insert()
        .await?;
    db::query!(r#"INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary) VALUES('c',{topic},'u',0,'Concept','')"#).insert().await?;
    let payload=json!({"format":"cloze","stem":"Capital of Romania","accepted_answers":["București"],"options":[],"explanation":"Bucharest"}).to_string();
    db::query!("INSERT INTO items(id,topic_id,concept_id,format,payload_json) VALUES('i',{topic},'c','cloze',{payload}::jsonb)").insert().await?;
    db::query!("INSERT INTO learner_item(learner_id,item_id,due,stability,difficulty,state,reps,last_review)
        VALUES({user},'i',now()-interval '1 hour',3,4,2,2,now()-interval '3 days')").insert().await?;
    let today = get(&app, token, "today/").await;
    assert_eq!(today["topic"]["due"], 1);
    assert!(today["role"].is_null());
    let path = "topics/my%20notes%252F/sessions";
    let session = post(
        &app,
        token,
        path,
        json!({"topicId":"different","learnerId":"different"}),
    )
    .await;
    let run = format!("sessions/{}", session["sessionId"].as_str().unwrap());
    assert_eq!(get(&app, token, &run).await["topicId"], topic);
    let reveal = post(
        &app,
        token,
        &format!("{run}/answer"),
        json!({"itemId":"i","answer":{"text":"Bucuresti"},"confidence":"sure","responseMs":1000}),
    )
    .await;
    assert_eq!(reveal["state"], "A");
    assert_eq!(get(&app, token, "today").await["topic"]["due"], 0);
    assert_eq!(db::query!("SELECT reps FROM learner_item WHERE learner_id={user} AND item_id='i' AND due>now()+interval '1 day'").scalar::<i32>().await?,Some(3));
    app.post("/api/v1/me/result-flags")
        .token(token)
        .json(json!({"conceptId":"c"}))
        .await
        .assert_status(403);
    Ok(())
}

#[laravel::test]
async fn web_placement_requires_cookie_and_xhr_and_replays_a_lost_answer(
    app: Application,
) -> laravel::Result<()> {
    let version = app.get("/").await.assert_inertia().page().version.clone();
    let account = employee(&app).await?;
    let cookie = app
        .post("/auth/login")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({"email":"employee@example.com","password":"a long passphrase"}))
        .await;
    cookie.assert_status(200);
    let submit = |action: &str| {
        app.post(format!("/learn/{action}"))
            .with_cookies_from(&cookie)
            .header("X-Requested-With", "XMLHttpRequest")
    };
    let page = |path: &str| {
        app.get(path)
            .with_cookies_from(&cookie)
            .header("X-Inertia", "true")
            .header("X-Inertia-Version", &version)
    };
    submit("disclosure")
        .json(json!({}))
        .await
        .assert_status(200);
    page("/today")
        .await
        .assert_status(200)
        .assert_json_path("props.data.today.topic.id", "safety");
    let start = submit("placement")
        .json(json!({"topicId":"safety"}))
        .await
        .assert_status(200)
        .json();
    let id = start["sessionId"].as_str().unwrap();
    page(&format!("/play/{id}"))
        .await
        .assert_status(200)
        .assert_json_path("props.data.sessionId", id);
    submit("session")
        .json(&start)
        .await
        .assert_status(200)
        .assert_json_path("item.id", "button");
    let mut body = answer("a");
    body["sessionId"] = json!(id);
    app.post("/learn/answer")
        .header("X-Requested-With", "XMLHttpRequest")
        .token(account["accessToken"].as_str().unwrap())
        .json(&body)
        .await
        .assert_status(401);
    app.post("/learn/answer")
        .with_cookies_from(&cookie)
        .json(&body)
        .await
        .assert_status(403);
    let reveal = submit("answer").json(&body).await.assert_status(200).json();
    assert_eq!(
        submit("answer").json(&body).await.assert_status(200).json(),
        reveal
    );
    submit("next")
        .json(&start)
        .await
        .assert_status(200)
        .assert_json_path("ended", true);
    page(&format!("/play/{id}/done"))
        .await
        .assert_status(200)
        .assert_json_path("props.data.summary.total", 1)
        .assert_json_path("props.data.summary.correct", 1);
    Ok(())
}
