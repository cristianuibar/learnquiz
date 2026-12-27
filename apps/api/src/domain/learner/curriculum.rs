use super::*;
use std::collections::HashSet;

pub(super) async fn history(db: &mut Transaction<'_>, user: &str, id: &str) -> Result<Value> {
    let Some(t) = db
        .query("SELECT topic_id FROM concepts WHERE id=$1")
        .bind(id)
        .scalar::<String>()
        .await?
    else {
        return Ok(json!({"items":[]}));
    };
    match topic(db, user, &t).await {
        Err(e) if e.status == 404 => return Ok(json!({"items":[]})),
        other => other?,
    };
    let rows = db.query(
        "
        SELECT to_jsonb(i)::text FROM items i JOIN learner_item l ON l.item_id=i.id AND l.learner_id=$1
        WHERE i.concept_id=$2 AND i.topic_id=$3 AND i.status='active'
        AND NOT EXISTS (SELECT FROM item_flags WHERE item_id=i.id AND user_id=$1 AND resolved_at IS NULL)
        ORDER BY i.created_at DESC").bind(user).bind(id).bind(t).select_as::<String>().await?;
    let items = rows
        .iter()
        .map(|r| parse(r).map(|v| stored_item(&v)))
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({"items":items}))
}

fn valid_graph(graph: &Value) -> bool {
    let (Some(nodes), Some(edges)) = (graph["nodes"].as_array(), graph["edges"].as_array()) else {
        return false;
    };
    let mut ids = HashSet::new();
    (1..=12).contains(&nodes.len())
        && nodes.iter().all(|n| {
            n["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && ids.insert(id))
                && matches!(n["kind"].as_str(), Some("step" | "decision"))
                && n["critical"].is_boolean()
                && n["label"]
                    .as_str()
                    .is_some_and(|s| (1..=120).contains(&s.trim().encode_utf16().count()))
        })
        && edges.iter().all(|e| {
            ["from", "to"]
                .iter()
                .all(|k| e[*k].as_str().is_some_and(|id| ids.contains(id)))
                && e.get("label")
                    .is_some_and(|l| l.is_null() || l == "yes" || l == "no")
        })
}

pub(super) async fn procedure(db: &mut Transaction<'_>, user: &str, id: &str) -> Result<Value> {
    let (t,stored,pending) = db.query(
        "
        SELECT topic_id,procedure_json::text,coalesce(procedure_started_at>=now()-interval '10 minutes',false)
        FROM units WHERE id=$1").bind(id).select_one_as::<(String,Option<String>,bool)>().await?.ok_or_else(||Error::missing("Unit not found"))?;
    topic(db, user, &t).await?;
    let docs = db.query(
        r#"
        SELECT s.id,s.title,s.version FROM concepts c JOIN sources s ON s.id=c.source_id AND s.topic_id=c.topic_id
        WHERE c.unit_id=$1 AND c.topic_id=$2 AND s.retired_at IS NULL AND s.deleted_at IS NULL AND s.status='ready'
        AND s.body_text ~ '[^[:space:]]' GROUP BY s.id ORDER BY min(c."order"),s.id"#,
    )
    .bind(id).bind(t).select_as::<(String,String,i32)>().await?;
    let Some((_, title, version)) = docs.first() else {
        return Ok(Value::Null);
    };
    let key = docs
        .iter()
        .map(|(id, _, version)| format!("{id}@{version}"))
        .collect::<Vec<_>>()
        .join(",");
    if let Some(raw) = stored {
        let stored = parse(&raw)?;
        if stored["sources"] == key && valid_graph(&stored["graph"]) {
            return Ok(
                json!({"status":"ready","graph":stored["graph"],"source":{"title":title,"version":version}}),
            );
        }
    }
    Ok(if pending {
        json!({"status":"pending"})
    } else {
        Value::Null
    })
}

fn required(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::bad("Invalid input"))
}

pub(super) async fn flag(
    db: &mut Transaction<'_>,
    user: &str,
    guest: bool,
    action: &str,
    id: &str,
    body: &Value,
) -> Result<Value> {
    let dispute = action == "flag";
    let note = body
        .get("note")
        .map(|v| v.as_str().ok_or_else(|| Error::bad("Invalid note")))
        .transpose()?;
    if note.is_some_and(|s| {
        if dispute {
            !(1..=500).contains(&s.encode_utf16().count())
        } else {
            s.encode_utf16().count() > 300
        }
    }) {
        return Err(Error::bad("Invalid note"));
    }
    let (item, attempt, reason) = if dispute {
        let concept = required(&body["conceptId"])?;
        if guest
            || db
                .query("SELECT 1 FROM member WHERE user_id=$1 LIMIT 1")
                .bind(user)
                .scalar::<i32>()
                .await?
                .is_none()
        {
            return Err(Error::new(403, "Only company members can flag a result"));
        }
        let (item,attempt) = db.query(
        "
        SELECT item_id,id FROM attempts WHERE learner_id=$1 AND concept_id=$2 ORDER BY at DESC,id DESC LIMIT 1",
    )
    .bind(user).bind(concept).select_one_as::<(String,String)>().await?.ok_or_else(||Error::missing("No attempt for this concept"))?;
        (item, Some(attempt), "unfair-result")
    } else {
        let reason = body
            .get("reason")
            .map(required)
            .transpose()?
            .unwrap_or("other");
        if !matches!(reason, "incorrect" | "unclear" | "mismatch" | "other") {
            return Err(Error::bad("Invalid reason"));
        }
        let attempt = body
            .get("attemptId")
            .filter(|v| !v.is_null())
            .map(required)
            .transpose()?;
        (id.to_owned(), attempt.map(str::to_owned), reason)
    };
    let (t,version) = db.query(
        "
        SELECT topic_id,source_version FROM items WHERE id=$1 AND ($2 OR status<>'retired') FOR SHARE",
    )
    .bind(&item).bind(dispute).select_one_as::<(String,Option<i32>)>().await?.ok_or_else(||Error::missing("Item not found"))?;
    topic(db, user, &t).await?;
    if let Some(a) = &attempt
        && db
            .query("SELECT 1 FROM attempts WHERE id=$1 AND learner_id=$2 AND item_id=$3")
            .bind(a)
            .bind(user)
            .bind(&item)
            .scalar::<i32>()
            .await?
            .is_none()
    {
        return Err(Error::missing("Attempt not found"));
    }
    let note = note.filter(|s| !s.is_empty());
    if let Some(open) = db.query(
        "
        SELECT id FROM item_flags WHERE item_id=$1 AND user_id=$2 AND resolved_at IS NULL FOR UPDATE",
    )
    .bind(&item).bind(user).scalar::<String>().await?{
        if !dispute{
            db.query("UPDATE item_flags SET reason=$2,note=$3,attempt_id=coalesce($4,attempt_id),source_version=$5 WHERE id=$1",
    )
    .bind(open).bind(reason).bind(note).bind(attempt).bind(version).update().await?;
        }
    }else{
        db.query("INSERT INTO item_flags(item_id,user_id,reason,note,attempt_id,source_version) VALUES($1,$2,$3,$4,$5,$6)",
    )
    .bind(item).bind(user).bind(reason).bind(note).bind(attempt).bind(version).insert().await?;
    }
    Ok(json!({"ok":true}))
}

pub(super) async fn trace(
    db: &mut Transaction<'_>,
    user: &str,
    id: &str,
    session: bool,
) -> Result<Value> {
    let mut planning = Value::Null;
    if session {
        let (topic_id, plan) = db.query(
            "SELECT topic_id,(plan_json->'planning')::text FROM sessions WHERE id=$1 AND learner_id=$2",
        ).bind(id).bind(user).select_one_as::<(String, Option<String>)>().await?
            .ok_or_else(|| Error::missing("Session not found"))?;
        topic(db, user, &topic_id).await?;
        if let Some(raw) = plan {
            let plan = parse(&raw)?;
            let reasons = plan["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["reason"].as_str())
                .map(|r| json!({"reason":r}))
                .collect::<Vec<_>>();
            planning = json!({"planner":plan["planner"].as_str(),"steps":reasons});
        }
    } else {
        topic(db, user, id).await?;
    }
    let rows = db.query(
        "SELECT json_build_object('id',id,'purpose',purpose,'model',model,'latencyMs',latency_ms,
         'promptTokens',prompt_tokens,'completionTokens',completion_tokens,'reasoningTokens',reasoning_tokens,
         'costUsd',cost_usd,'ok',ok,'createdAt',floor(extract(epoch FROM created_at)*1000))::text
         FROM model_calls WHERE learner_id=$1 AND (($3 AND session_id=$2) OR
         (NOT $3 AND topic_id=$2 AND purpose IN ('curriculum','items','self_check','diagram','procedure')))
         ORDER BY created_at,id",
    ).bind(user).bind(id).bind(session).select_as::<String>().await?;
    let calls = rows
        .iter()
        .map(|row| parse(row))
        .collect::<Result<Vec<_>>>()?;
    let total = calls
        .iter()
        .filter_map(|call| call["costUsd"].as_f64())
        .sum::<f64>();
    Ok(json!({"calls":calls,"totalCostUsd":total,"planning":planning}))
}

pub(crate) async fn topic_status(user: &str, topic: &str) -> laravel::Result<Value> {
    let status = db::default_connection()?
        .query(
            "SELECT CASE WHEN status='ready' AND NOT EXISTS (
            SELECT FROM items WHERE topic_id=t.id AND status='active' AND format<>'short'
         ) THEN CASE WHEN EXISTS (
            SELECT FROM concepts WHERE topic_id=t.id AND gen_status IN ('pending','generating')
         ) THEN 'generating' ELSE 'failed' END ELSE status END
         FROM topics t WHERE id=$1 AND learner_id=$2 AND org_id IS NULL",
        )
        .bind(topic)
        .bind(user)
        .scalar::<String>()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    Ok(json!({"topicId":topic,"status":status}))
}
