use super::*;

pub(super) async fn create(
    db: &mut Transaction<'_>,
    user: &str,
    action: &str,
    id: &str,
    body: &Value,
) -> Result<Value> {
    let mut push = None;
    let mut quick = None;
    let topic_id = if action == "quick" {
        let item = nonempty(&body["itemId"])?;
        quick = Some(item);
        push = body.get("pushId").map(nonempty).transpose()?;
        db.query(
            "
            SELECT i.topic_id FROM items i JOIN concepts c ON c.id=i.concept_id AND c.topic_id=i.topic_id
            WHERE i.id=$1 AND i.status='active'
            AND NOT EXISTS (SELECT FROM item_flags WHERE user_id=$2 AND item_id=i.id AND resolved_at IS NULL)
            AND NOT EXISTS (SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL)",
        )
        .bind(item)
        .bind(user)
        .scalar::<String>().await?
        .ok_or_else(|| Error::missing("Question not found"))?
    } else {
        id.to_owned()
    };
    let topic = topic(db, user, &topic_id).await?;
    if topic["status"] != "ready" {
        return Err(Error::new(409, "This topic is not ready yet"));
    }
    let role = !topic["job_role_id"].is_null();
    if role {
        db.query(
            "
            INSERT INTO learner_topic(learner_id,topic_id) VALUES ($1,$2) ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(&topic_id)
        .statement()
        .await?;
    }
    let level = db
        .query("SELECT level FROM learner_topic WHERE learner_id=$1 AND topic_id=$2")
        .bind(user)
        .bind(&topic_id)
        .scalar::<i32>()
        .await?
        .ok_or_else(|| Error::missing("Topic not found"))?;
    if action == "placement"
        && let Some(session) = db
            .query(
                "SELECT id FROM sessions WHERE learner_id=$1 AND topic_id=$2
        AND kind='placement' AND ended_at IS NULL ORDER BY started_at DESC,id LIMIT 1",
            )
            .bind(user)
            .bind(&topic_id)
            .scalar::<String>()
            .await?
    {
        return Ok(json!({"sessionId":session}));
    }
    if let Some(push) = push {
        let log = db.query(
            "
            SELECT id FROM push_log WHERE id=$1 AND user_id=$2 AND item_id=$3 AND outcome='accepted' FOR UPDATE")
            .bind(push).bind(user).bind(quick).scalar::<String>().await?;
        if log.is_none() {
            return Err(Error::missing("Notification not found"));
        }
    }
    if role && action == "start" {
        db.query(
                r#"
                INSERT INTO learner_unit (learner_id,unit_id,unlocked_at)
                SELECT $1,id,statement_timestamp() FROM units WHERE topic_id=$2 AND "order"<=1
                AND NOT EXISTS (SELECT FROM learner_unit l JOIN units u ON u.id=l.unit_id WHERE l.learner_id=$1 AND u.topic_id=$2)
                ON CONFLICT DO NOTHING"#,
            )
            .bind(user)
            .bind(&topic_id)
            .statement().await?;
    }
    let units = if action == "placement" {
        Vec::new()
    } else {
        mastery(db, user, &topic_id).await?
    };
    let (kind, ids, mut plan) = if let Some(item) = quick {
        (
            "mini",
            json!([item]),
            json!({"queue":[item],"reinserted":[],"reasons":{"due":1,"frontier":0,"closers":0}}),
        )
    } else if action == "placement" {
        let pool = db.query(r#"SELECT json_build_object('id',i.id,'conceptId',i.concept_id,'difficulty',i.difficulty_prior)::text
            FROM concepts c LEFT JOIN items i ON i.concept_id=c.id AND i.topic_id=c.topic_id AND i.status='active' AND i.format<>'short'
            AND NOT EXISTS (SELECT FROM item_flags WHERE item_id=i.id AND user_id=$1 AND resolved_at IS NULL)
            WHERE c.topic_id=$2 AND NOT EXISTS (SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL)
            ORDER BY c."order",c.id,i.created_at,i.id"#,
        )
        .bind(user)
        .bind(&topic_id)
        .select_as::<String>().await?;
        if pool.is_empty() {
            return Err(Error::new(409, "This topic has no concepts"));
        }
        let mut pool = pool.iter().map(|r| parse(r)).collect::<Result<Vec<_>>>()?;
        pool.retain(|p| !p["id"].is_null());
        let Some(first) = pick_next(3., &pool, &[]) else {
            return unavailable(db, &topic, true).await;
        };
        (
            "placement",
            json!([first]),
            json!({"workingLevel":3,"log":[],"pool":pool}),
        )
    } else {
        let unit = body.get("unitId").map(nonempty).transpose()?;
        if let Some(unit) = unit {
            let row = units
                .iter()
                .find(|u| u["unitId"] == unit)
                .ok_or_else(|| Error::missing("Unit not found"))?;
            if row["unlocked"] != true {
                return Err(Error::new(409, "Unit is locked"));
            }
        }
        let weak = weak(db, user, &topic_id, &units).await?;
        let plan = queue(db, user, &topic_id, unit, level, role, &weak).await?;
        if plan["queue"] == json!([]) {
            return unavailable(db, &topic, false).await;
        }
        ("session", plan["queue"].clone(), plan)
    };
    if kind != "placement" {
        plan["unitStart"] = json!({});
        for u in units {
            plan["unitStart"][nonempty(&u["unitId"])?] = u["mastery"].clone();
        }
    }
    plan["position"] = json!(0);
    plan["answered"] = json!(false);
    let session = db.query(
        "
        INSERT INTO sessions(id,learner_id,topic_id,kind,item_ids_json,plan_json,started_at)
        VALUES (coalesce($1,uuidv7()::text),$2,$3,$4,$5::jsonb,$6::jsonb,statement_timestamp())
        ON CONFLICT(id) DO UPDATE SET id=excluded.id WHERE sessions.learner_id=excluded.learner_id
        AND sessions.topic_id=excluded.topic_id AND sessions.kind='mini' AND sessions.item_ids_json=excluded.item_ids_json RETURNING id",
    )
    .bind(push)
    .bind(user)
    .bind(&topic_id)
    .bind(kind)
    .bind(ids.to_string())
    .bind(plan.to_string())
    .scalar::<String>().await?
    .ok_or_else(|| Error::missing("Notification not found"))?;
    if let Some(push) = push {
        db.query(
            "
            UPDATE push_log SET opened_at=coalesce(opened_at,statement_timestamp()),session_id=id WHERE id=$1 AND user_id=$2")
            .bind(push).bind(user).statement().await?;
    }
    Ok(json!({"sessionId":session}))
}

async fn unavailable(db: &mut Transaction<'_>, topic: &Value, placement: bool) -> Result<Value> {
    let Some(org) = topic["org_id"]
        .as_str()
        .filter(|_| !topic["job_role_id"].is_null())
    else {
        return Err(Error::new(
            503,
            "New questions are unavailable right now. Reviews come back when they are due.",
        ));
    };
    let company = db.query("SELECT coalesce(s.company_name,o.name) FROM organization o LEFT JOIN org_settings s ON s.org_id=o.id WHERE o.id=$1",
    )
    .bind(org)
    .scalar::<String>().await?.unwrap_or_default();
    let mut msg = format!("Your training at {company} is being prepared");
    if !placement {
        msg.push_str(". Try again in a few minutes.")
    }
    Err(Error::new(if placement { 409 } else { 503 }, &msg))
}

async fn queue(
    db: &mut Transaction<'_>,
    user: &str,
    topic_id: &str,
    unit: Option<&str>,
    level: i32,
    role: bool,
    weak: &[String],
) -> Result<Value> {
    let items = db.query(
        "
        SELECT json_build_object('id',i.id,'conceptId',i.concept_id,'unit',c.unit_id,'difficulty',i.difficulty_prior,
        'known',lc.p_known,'seen',l.item_id IS NOT NULL,'due',l.due<=statement_timestamp(),'confidentError',l.last_wrong_confident_at IS NOT NULL,
        'card',to_jsonb(l)||jsonb_build_object('last_review',floor(extract(epoch FROM l.last_review)*1000)::bigint),
        'now',floor(extract(epoch FROM statement_timestamp())*1000)::bigint)::text
        FROM items i JOIN concepts c ON c.id=i.concept_id AND c.topic_id=i.topic_id
        LEFT JOIN learner_concept lc ON lc.concept_id=c.id AND lc.learner_id=$1
        LEFT JOIN learner_item l ON l.item_id=i.id AND l.learner_id=$1
        WHERE i.topic_id=$2 AND ($3::text IS NULL OR c.unit_id=$3) AND i.status='active' AND i.format<>'short'
        AND NOT EXISTS (SELECT FROM item_flags WHERE user_id=$1 AND item_id=i.id AND resolved_at IS NULL)
        AND NOT EXISTS (SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL)
        ORDER BY i.created_at,i.id",
    )
    .bind(user)
    .bind(topic_id)
    .bind(unit)
    .select_as::<String>().await?;
    let items = items.iter().map(|r| parse(r)).collect::<Result<Vec<_>>>()?;
    let mut ranks = HashMap::new();
    let mut due = vec![];
    let mut taken = HashSet::new();
    for i in &items {
        if let Some(rank) = weak.iter().position(|u| i["unit"] == *u) {
            ranks.insert(nonempty(&i["conceptId"])?.to_owned(), rank);
        }
        if i["due"] == true {
            taken.insert(nonempty(&i["id"])?);
            due.push(
                json!({"id":i["id"],"conceptId":i["conceptId"],"confidentError":i["confidentError"],
                "retrievability":retrievability(&i["card"],i["now"].as_i64().unwrap_or_default())}),
            );
        }
    }
    let mut concepts = frontier(db, user, topic_id).await?;
    concepts.sort_by_key(|c| !weak.iter().any(|u| c["unit_id"] == *u));
    let top: Vec<_> = concepts
        .iter()
        .filter(|c| {
            items
                .iter()
                .any(|i| i["conceptId"] == c["id"] && (role || i["seen"] == false))
        })
        .take(4)
        .collect();
    let replay = role
        && due.is_empty()
        && !items
            .iter()
            .any(|i| i["seen"] == false && top.iter().any(|c| c["id"] == i["conceptId"]));
    let mut fresh = vec![];
    for c in top {
        let mut choices = vec![];
        for i in items
            .iter()
            .filter(|i| i["conceptId"] == c["id"] && (replay || i["seen"] == false))
        {
            taken.insert(nonempty(&i["id"])?);
            choices.push(json!({"id":i["id"],"difficulty":i["difficulty"]}));
        }
        fresh.push(json!({"conceptId":c["id"],"unitOrder":c["unit_order"],"pKnown":c["p_known"],"items":choices}));
    }
    let mut closers: Vec<_> = items
        .iter()
        .filter(|i| {
            i["known"].as_f64().unwrap_or_default() >= 0.7
                && i["difficulty"].as_i64().unwrap_or_default() <= i64::from(level)
                && !taken.contains(i["id"].as_str().unwrap_or_default())
        })
        .cloned()
        .collect();
    closers.sort_by_key(|i| i["seen"] == true);
    closers.truncate(2);
    let queue = compose_session(&due, &fresh, &closers, (level + 1).clamp(1, 5), &ranks);
    let mut steps = vec![];
    let mut reviews = 0;
    for id in &queue {
        let reason = if due.iter().any(|i| i["id"] == *id) {
            reviews += 1;
            "Review an item due for spaced practice."
        } else if closers.iter().any(|i| i["id"] == *id) {
            "Finish with a familiar concept."
        } else {
            "Practise an unlocked concept you are still learning."
        };
        steps.push(json!({"itemId":id,"reason":reason}));
    }
    Ok(
        json!({"queue":queue,"reinserted":[],"basics":!weak.is_empty(),
        "reasons":{"due":reviews,"frontier":queue.len()-reviews-closers.len(),"closers":closers.len()},
        "planning":{"planner":"planned by rules","steps":steps}}),
    )
}
