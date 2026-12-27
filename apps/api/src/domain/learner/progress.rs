use super::*;
use std::collections::HashSet;

pub(super) async fn context(
    db: &mut Transaction<'_>,
    user: &str,
    target: Option<&str>,
    profile: bool,
    org: Option<&str>,
) -> Result<Value> {
    let row = db.query(
        "
        WITH active AS (
        SELECT j.name,j.benchmark,j.onboarding_days,a.assigned_at,a.proficient_at,coalesce(os.company_name,o.name) company,t.id
        FROM member_role_assignments a JOIN member m ON m.organization_id=a.org_id AND m.user_id=a.user_id
        JOIN job_roles j ON j.org_id=a.org_id AND j.id=a.job_role_id JOIN organization o ON o.id=j.org_id
        LEFT JOIN org_settings os ON os.org_id=o.id LEFT JOIN topics t ON t.job_role_id=j.id AND t.org_id=j.org_id
        WHERE a.user_id=$1 AND ($4::text IS NULL OR a.org_id=$4) AND j.status='active' AND ($2::text IS NULL OR t.id=$2) AND ($3 OR t.id IS NOT NULL)
        ORDER BY a.assigned_at DESC LIMIT 1 FOR SHARE OF a,m,j
    ), current_time_ms AS (SELECT clock_timestamp() instant)
    SELECT json_build_object('now',floor(extract(epoch FROM instant)*1000)::bigint,
        'role',CASE WHEN a.name IS NOT NULL THEN json_build_object('name',a.name,'company',a.company,'benchmark',a.benchmark,
        'assignedAt',floor(extract(epoch FROM a.assigned_at)*1000)::bigint,'proficientAt',floor(extract(epoch FROM a.proficient_at)*1000)::bigint,
        'day',least(a.onboarding_days,greatest(1,floor(extract(epoch FROM instant-a.assigned_at)/86400)+1))::int,'days',a.onboarding_days) END,
        'topic',CASE WHEN t.id IS NOT NULL THEN json_build_object('id',t.id,'title',t.title,'status',t.status,
        'createdAt',floor(extract(epoch FROM t.created_at)*1000)::bigint) END)::text
    FROM current_time_ms LEFT JOIN active a ON true LEFT JOIN topics t ON t.id=coalesce(
        (SELECT id FROM topics WHERE id=a.id AND (NOT $3 OR status='ready')),
        (SELECT id FROM topics WHERE $4 IS NULL AND learner_id=$1 AND job_role_id IS NULL AND status='ready' AND ($2 IS NULL OR id=$2) ORDER BY created_at DESC LIMIT 1))",
    )
    .bind(user).bind(target).bind(profile).bind(org).scalar::<String>().await?.ok_or_else(Error::internal)?;
    parse(&row)
}

async fn learner(db: &mut Transaction<'_>, user: &str, id: &str) -> Result<Value> {
    let row = db.query(
        "
        SELECT json_build_object('level',coalesce(l.level,3),'xp',coalesce(l.xp,0),
        'streak',CASE WHEN l.last_session_at>=d.today-interval '1 day' THEN l.streak_count ELSE 0 END,
        'streakEarned',coalesce(l.last_session_at>=d.today,false),'placed',p.id IS NOT NULL,
        'levelLine',p.log_json->>'levelLine','levelLineModel',p.log_json->>'levelLineModel')::text
        FROM (SELECT date_trunc('day',clock_timestamp(),'UTC') today) d
        LEFT JOIN learner_topic l ON l.topic_id=$2 AND l.learner_id=$1
        LEFT JOIN (SELECT id,log_json FROM placements WHERE learner_id=$1 AND topic_id=$2 ORDER BY created_at DESC LIMIT 1) p ON true",
    )
    .bind(user).bind(id).scalar::<String>().await?.ok_or_else(Error::internal)?;
    parse(&row)
}

async fn playable(db: &mut Transaction<'_>, user: &str, id: &str) -> Result<HashSet<String>> {
    Ok(db.query("SELECT DISTINCT c.id FROM items i JOIN concepts c ON c.id=i.concept_id AND c.topic_id=i.topic_id
        WHERE i.topic_id=$2 AND i.status='active' AND i.format<>'short'
        AND NOT EXISTS(SELECT FROM item_flags WHERE user_id=$1 AND item_id=i.id AND resolved_at IS NULL)
        AND NOT EXISTS(SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL)",
    )
    .bind(user).bind(id).select_as::<String>().await?.into_iter().collect())
}

pub(super) async fn units(
    db: &mut Transaction<'_>,
    user: &str,
    id: &str,
    benchmark: f64,
    profile: bool,
) -> Result<Vec<Value>> {
    let rows = db.query(
        r#"
        WITH counts AS (
        SELECT i.concept_id,count(l.item_id) answered,bool_or(i.format<>'short') stored
        FROM items i LEFT JOIN learner_item l ON l.item_id=i.id AND l.learner_id=$1
        WHERE i.topic_id=$2 AND i.status='active' AND NOT EXISTS(SELECT FROM item_flags WHERE user_id=$1 AND item_id=i.id AND resolved_at IS NULL)
        GROUP BY i.concept_id
    ), parts AS (
        SELECT c.*,coalesce(l.p_known,0) pk,CASE WHEN $3 THEN EXISTS(SELECT FROM attempts WHERE learner_id=$1 AND concept_id=c.id)
            ELSE coalesce(l.n_attempts,0)>0 END measured,
            coalesce(k.answered,0) answered,k.stored,
            CASE WHEN s.id IS NOT NULL THEN jsonb_build_object('title',s.title,'version',s.version) END src,
            floor(extract(epoch FROM s.created_at)*1000)::bigint added
        FROM concepts c LEFT JOIN sources s ON s.id=c.source_id AND s.topic_id=c.topic_id
        LEFT JOIN learner_concept l ON l.concept_id=c.id AND l.learner_id=$1 LEFT JOIN counts k ON k.concept_id=c.id
        WHERE c.topic_id=$2 AND (NOT $3 OR s.retired_at IS NULL)
    )
    SELECT (jsonb_build_object('id',u.id,'name',u.name,'mastery',coalesce(avg(p.pk),0),
        'state',CASE WHEN bool_or(p.measured) THEN CASE WHEN bool_and(floor(p.pk*100+0.5)>=floor($4::float8*100+0.5)) THEN 'mastered' ELSE 'learning' END
        WHEN NOT EXISTS(SELECT FROM placements WHERE learner_id=$1 AND topic_id=$2) THEN 'not_started'
        WHEN lu.unit_id IS NOT NULL THEN 'estimate' ELSE 'locked' END,
        'concepts',coalesce(jsonb_agg(jsonb_build_object('id',p.id,'name',p.name,'critical',p.critical,'pKnown',p.pk,'measured',p.measured,
        'status',CASE WHEN NOT p.measured THEN 'not_started' WHEN floor(p.pk*100+0.5)>=floor($4*100+0.5) THEN 'mastered' ELSE 'learning' END)
        || CASE WHEN $3 THEN jsonb_build_object('unitId',u.id,'addedAt',p.added) ELSE jsonb_build_object('order',p."order",'summary',p.summary,
        'visual',p.visual,'grounded',p.grounded,'answeredCount',p.answered) END ORDER BY p."order",p.id) FILTER(WHERE p.id IS NOT NULL),'[]'))
        || CASE WHEN $3 THEN '{}'::jsonb ELSE jsonb_build_object('order',u."order",'summary',u.summary,'unlocked',lu.unit_id IS NOT NULL,
        'measured',coalesce(bool_or(p.measured),false),'criticalCount',count(*) FILTER(WHERE p.critical),
        'canPractice',lu.unit_id IS NOT NULL AND t.status='ready' AND (t.job_role_id IS NULL OR coalesce(bool_or(p.stored),false)),
        'source',(array_agg(p.src ORDER BY p."order",p.id))[1]) END)::text
        FROM units u JOIN topics t ON t.id=u.topic_id LEFT JOIN parts p ON p.unit_id=u.id
        LEFT JOIN learner_unit lu ON lu.unit_id=u.id AND lu.learner_id=$1 WHERE u.topic_id=$2
        GROUP BY u.id,lu.unit_id,t.id ORDER BY u."order",u.id"#,
    )
    .bind(user).bind(id).bind(profile).bind(benchmark).select_as::<String>().await?;
    rows.iter().map(|r| parse(r)).collect()
}

pub(super) async fn path(db: &mut Transaction<'_>, user: &str, id: &str) -> Result<Value> {
    let t = topic(db, user, id).await?;
    let role = &context(db, user, Some(id), false, None).await?["role"];
    let benchmark = role["benchmark"].as_f64().unwrap_or(0.85);
    let ready = t["status"] == "ready";
    let personal = t["job_role_id"].is_null();
    if ready && !personal {
        db.query(
            "INSERT INTO learner_topic(learner_id,topic_id) VALUES($1,$2) ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(id)
        .insert()
        .await?;
    }
    let placeable = personal || ready && !playable(db, user, id).await?.is_empty();
    let mut learner = learner(db, user, id).await?;
    learner.as_object_mut().unwrap().remove("streakEarned");
    let units = units(db, user, id, benchmark, false).await?;
    let known: Vec<_> = units
        .iter()
        .flat_map(|u| u["concepts"].as_array().into_iter().flatten())
        .filter_map(|c| c["pKnown"].as_f64())
        .collect();
    let mastery = known.iter().sum::<f64>() / known.len().max(1) as f64;
    let frontier = play::frontier(db, user, id).await?;
    let edges: Vec<_> = db
        .query("SELECT from_id,to_id FROM concept_edges WHERE topic_id=$1")
        .bind(id)
        .select_as::<(String, String)>()
        .await?
        .into_iter()
        .map(|(from, to)| json!({"fromId":from,"toId":to}))
        .collect();
    let models = db.query(
        "
        SELECT DISTINCT generated_by FROM items WHERE topic_id=$1 AND status='active' AND generated_by IS NOT NULL
        UNION ALL SELECT DISTINCT model FROM model_calls WHERE topic_id=$1 AND purpose='diagram' AND ok AND EXISTS(SELECT FROM concepts WHERE topic_id=$1 AND image_key IS NOT NULL)",
    )
    .bind(id).select_as::<String>().await?;
    let names = model_ids(
        t["generated_by"]
            .as_str()
            .into_iter()
            .chain(models.iter().map(String::as_str)),
    );
    Ok(
        json!({"topic":{"id":id,"title":t["title"],"goal":t["goal"],"status":t["status"],"generatedBy":t["generated_by"]},
        "models":names,"preparing":!ready,"placeable":placeable,"company":role["company"],"benchmark":benchmark,
        "onboarding":role.is_object().then(||json!({"day":role["day"],"days":role["days"]})),
        "mastery":mastery,"nextUnitId":frontier.first().map(|c|&c["unit_id"]),"learner":learner,"units":units,"edges":edges}),
    )
}

pub(super) async fn today(db: &mut Transaction<'_>, user: &str) -> Result<Value> {
    let ctx = context(db, user, None, false, None).await?;
    let t = &ctx["topic"];
    let Some(id) = t["id"].as_str() else {
        return Ok(json!({"topic":null,"role":null,"plan":null}));
    };
    let ready = t["status"] == "ready";
    let r = &ctx["role"];
    let assigned = r.is_object();
    let (played,practised,cleared) = db.query(
        "
        SELECT count(*)>0,coalesce(bool_or(s.kind IS DISTINCT FROM 'placement'),false),
        count(DISTINCT a.item_id) FILTER(WHERE a.at>=date_trunc('day',now(),'UTC') AND l.due>now() AND EXISTS(
          SELECT FROM attempts p WHERE p.learner_id=$1 AND p.item_id=a.item_id AND p.at<a.at AND p.session_id<>a.session_id))
        FROM attempts a JOIN items i ON i.id=a.item_id LEFT JOIN sessions s ON s.id=a.session_id
        LEFT JOIN learner_item l ON l.item_id=i.id AND l.learner_id=$1 WHERE a.learner_id=$1 AND i.topic_id=$2",
    )
    .bind(user).bind(id).select_one_as::<(bool,bool,i64)>().await?.ok_or_else(Error::internal)?;
    let mut role = Value::Null;
    if assigned {
        let (mastery,total,built,queued,failed) = db.query(
        "
        SELECT avg(coalesce(l.p_known,0)),count(*) FILTER(WHERE c.gen_status<>'failed'),
            count(*) FILTER(WHERE c.gen_status='ready'),coalesce(bool_or(c.gen_status IN('pending','generating')),false),
            coalesce(bool_or(c.gen_status='failed'),false) FROM concepts c LEFT JOIN learner_concept l ON l.concept_id=c.id AND l.learner_id=$1
            WHERE c.topic_id=$2 AND NOT EXISTS(SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL)",
    )
    .bind(user).bind(id).select_one_as::<(Option<f64>,i64,i64,bool,bool)>().await?.ok_or_else(Error::internal)?;
        let paused = (queued || failed || t["status"] == "failed")
            && crate::domain::organizations::roles::questions_paused();
        let building = queued && !paused;
        role = json!({"name":r["name"],"company":r["company"],"topicTitle":t["title"],"preparing":!ready&&t["status"]!="failed",
            "mastery":if played{mastery}else{None},"benchmark":r["benchmark"],"day":r["day"],"days":r["days"],
            "building":building.then(||json!({"ready":built,"total":total})),"failed":t["status"]=="failed"||failed&&!building});
        if paused {
            role["paused"] = json!(true);
        }
    }
    if !ready {
        return Ok(json!({"topic":null,"role":role,"plan":null}));
    }
    let l = learner(db, user, id).await?;
    let stored = playable(db, user, id).await?;
    let placeable = !assigned || !stored.is_empty();
    let placement = placeable && l["placed"] == false;
    let (due,next) = db.query(
        "
        SELECT count(*) FILTER(WHERE l.due<=now()),
        floor(extract(epoch FROM min(l.due) FILTER(WHERE l.due>now()))*1000)::bigint FROM learner_item l
        JOIN items i ON i.id=l.item_id WHERE l.learner_id=$1 AND i.topic_id=$2 AND i.status='active' AND i.format<>'short'
        AND NOT EXISTS(SELECT FROM item_flags WHERE item_id=i.id AND user_id=$1 AND resolved_at IS NULL)",
    )
    .bind(user).bind(id).select_one_as::<(i64,Option<i64>)>().await?.ok_or_else(Error::internal)?;
    let sessions = db.query(
        "
        SELECT s.kind,s.ended_at IS NULL,coalesce(s.plan_json,'{}')::text,count(a.id)
        FROM sessions s LEFT JOIN attempts a ON a.session_id=s.id AND a.learner_id=$1
        WHERE s.learner_id=$1 AND s.topic_id=$2 AND s.kind IN ('session','placement')
        AND (s.ended_at>=date_trunc('day',now(),'UTC') OR (s.kind='placement' AND s.ended_at IS NULL)) GROUP BY s.id",
    )
    .bind(user).bind(id).select_as::<(String,bool,String,i64)>().await?;
    let mut open = false;
    let mut done = false;
    for (kind, active, raw, count) in sessions {
        if active {
            open = true;
            continue;
        }
        let plan = parse(&raw)?;
        done |= count >= 10
            || count > 0
                && plan["completed"].as_bool().unwrap_or_else(|| {
                    kind == "placement"
                        && plan["log"]
                            .as_array()
                            .is_some_and(|log| learning::should_stop(log))
                });
    }
    let units = play::mastery(db, user, id).await?;
    let weak = play::weak(db, user, id, &units).await?;
    let mut eligible = play::frontier(db, user, id).await?;
    if assigned && !placement {
        eligible.retain(|c| c["id"].as_str().is_some_and(|id| stored.contains(id)))
    }
    let unit = eligible
        .iter()
        .find(|c| weak.iter().any(|u| c["unit_id"] == *u))
        .or_else(|| eligible.first())
        .and_then(|c| {
            units
                .iter()
                .find(|u| !placement && u["unitId"] == c["unit_id"])
        })
        .map(|u| &u["unitName"]);
    let state = if done {
        "done"
    } else if placement && open && !practised {
        "first"
    } else if !weak.is_empty() {
        "basics"
    } else if played {
        "normal"
    } else {
        "first"
    };
    Ok(
        json!({"topic":{"id":id,"title":t["title"],"placed":l["placed"],"placeable":placeable,"due":due,"xp":l["xp"],"streak":l["streak"],"streakEarned":l["streakEarned"]},
        "role":role,"plan":{"state":state,"start":if placement{"placement"}else{"session"},"nextUnit":unit,"reviewsLeft":due.min(8),"reviewsCleared":cleared,
        "sessionDone":done,"sessionSize":12,"playable":placement||due>0||!eligible.is_empty(),"nextReviewAt":next}}),
    )
}
