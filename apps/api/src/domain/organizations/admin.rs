use super::{Portal, companies::lock_admin, error, roles};
use crate::models::User;
use laravel::{Result, db};
use serde_json::{Value, json};

pub async fn session(user: User) -> Result<Value> {
    let failed = db::default_connection()?.query(
        "SELECT (SELECT count(*) FROM concepts c JOIN topics t ON t.id=c.topic_id
            WHERE t.org_id IS NOT NULL AND c.gen_status='failed'
              AND NOT EXISTS (SELECT FROM sources s WHERE s.id=c.source_id AND s.retired_at IS NOT NULL))
           + (SELECT count(*) FROM topics WHERE job_role_id IS NOT NULL AND
                (status='failed' OR (status='generating' AND NOT EXISTS(SELECT FROM generation_jobs WHERE topic_id=topics.id AND kind='curriculum')
                    AND (gen_started_at IS NULL OR gen_started_at<now()-interval '10 minutes'))))"
    ).scalar::<i64>().await?;
    Ok(json!({"id":user.id, "name":user.name, "email":user.email, "failedJobs":failed}))
}

pub async fn companies(slug: Option<String>) -> Result<Value> {
    if slug.as_deref().is_some_and(|s| s.chars().count() > 100) {
        return Err(error(400, "Invalid company slug"));
    }
    let mut list = db::default_connection()?.query(
        r#"WITH spend AS (
            SELECT org_id, purpose, array_agg(DISTINCT model ORDER BY model) models, sum(cost_usd) cost
            FROM model_calls WHERE created_at BETWEEN now()-interval '720 hours' AND now()
              AND (ok OR error IS DISTINCT FROM 'pending') GROUP BY org_id,purpose
        ), live AS (
            SELECT c.id,c.topic_id,c.gen_status FROM concepts c
            WHERE NOT EXISTS (SELECT FROM sources s WHERE s.id=c.source_id AND s.retired_at IS NOT NULL)
        )
        SELECT coalesce(jsonb_agg(jsonb_build_object(
            'id',o.id,'name',o.name,'slug',o.slug,
            'activeLearners',(SELECT count(DISTINCT s.learner_id) FROM sessions s JOIN member m ON m.user_id=s.learner_id
                WHERE m.organization_id=o.id AND s.started_at BETWEEN now()-interval '720 hours' AND now()),
            'modelSpend',coalesce((SELECT sum(cost) FROM spend WHERE org_id=o.id), CASE WHEN $1::text IS NULL THEN 0 END)
        ) || CASE WHEN $1 IS NULL THEN jsonb_build_object(
            'members',(SELECT count(*) FROM member WHERE organization_id=o.id),
            'roles',(SELECT count(*) FROM job_roles WHERE org_id=o.id),
            'documents',(SELECT count(*) FROM sources s JOIN topics t ON t.id=s.topic_id
                WHERE t.org_id=o.id AND t.job_role_id IS NOT NULL)
        ) ELSE jsonb_build_object(
            'logo',o.logo,'createdAt',floor(extract(epoch FROM o.created_at)*1000)::bigint,
            'owner',(SELECT u.name FROM member m JOIN "user" u ON u.id=m.user_id
                WHERE m.organization_id=o.id AND 'owner'=ANY(string_to_array(m.role,','))
                ORDER BY m.created_at,u.name LIMIT 1),
            'members',ARRAY(SELECT jsonb_build_object('id',m.id,'name',u.name,'email',u.email,'role',m.role,
                'joinedAt',floor(extract(epoch FROM m.created_at)*1000)::bigint,
                'lastActive',(SELECT floor(extract(epoch FROM max(started_at))*1000)::bigint FROM sessions WHERE learner_id=u.id))
                FROM member m JOIN "user" u ON u.id=m.user_id WHERE m.organization_id=o.id ORDER BY m.created_at,u.name),
            'invitations',ARRAY(SELECT jsonb_build_object('id',id,'name',invitee_name,'email',email,'role',role,
                'createdAt',floor(extract(epoch FROM created_at)*1000)::bigint)
                FROM invitation WHERE organization_id=o.id AND status='pending' ORDER BY created_at,id),
            'roles',ARRAY(SELECT jsonb_build_object('id',r.id,'name',r.name,'status',r.status,'topicStatus',t.status,
                'conceptsTotal',(SELECT count(*) FROM live WHERE topic_id=t.id),
                'conceptsReady',(SELECT count(*) FROM live WHERE topic_id=t.id AND gen_status='ready'),
                'preparing',coalesce(t.status='generating',false) OR EXISTS
                    (SELECT FROM live WHERE topic_id=t.id AND gen_status IN ('pending','generating')),
                'liveQuestions',(SELECT count(*) FROM items i JOIN live c ON c.id=i.concept_id AND c.topic_id=i.topic_id
                    WHERE i.topic_id=t.id AND i.status IN ('active','reported')),
                'people',(SELECT count(*) FROM member_role_assignments WHERE org_id=o.id AND job_role_id=r.id))
                FROM job_roles r LEFT JOIN topics t ON t.job_role_id=r.id WHERE r.org_id=o.id ORDER BY r.name),
            'documents',ARRAY(SELECT jsonb_build_object('id',s.id,'title',s.title,'kind',s.kind,'role',r.name,
                'sizeBytes',s.size_bytes,'pageCount',s.page_count,'chars',length(s.body_text),'version',s.version,
                'createdAt',floor(extract(epoch FROM s.created_at)*1000)::bigint,'uploaderName',u.name,'status',s.status,
                'unreviewed',(SELECT count(*) FROM items i WHERE i.topic_id=t.id AND i.source_id=s.id AND i.status='active' AND i.reviewed_at IS NULL),
                'generating',t.status='generating' OR EXISTS (SELECT FROM concepts c WHERE c.topic_id=t.id
                    AND c.source_id=s.id AND c.gen_status IN ('pending','generating')))
                FROM sources s JOIN topics t ON t.id=s.topic_id JOIN job_roles r ON r.id=t.job_role_id
                LEFT JOIN "user" u ON u.id=s.uploaded_by
                WHERE r.org_id=o.id AND s.retired_at IS NULL AND s.deleted_at IS NULL ORDER BY s.created_at DESC,s.id DESC),
            'spendByJob',ARRAY(SELECT jsonb_build_object('purpose',purpose,'models',models,'cost',cost)
                FROM spend WHERE org_id=o.id ORDER BY cost DESC NULLS LAST,purpose)
        ) END ORDER BY o.name),'[]') FROM organization o WHERE $1 IS NULL OR o.slug=$1"#
    ).bind(slug.as_deref()).scalar::<Value>().await?.ok_or_else(|| laravel::abort(500))?;
    if slug.is_some() {
        return list
            .as_array_mut()
            .and_then(Vec::pop)
            .ok_or_else(|| error(404, "Company not found"));
    }
    Ok(list)
}

pub async fn users(
    search: &str,
    role: &str,
    status: &str,
    sort: &str,
    dir: &str,
    offset: i64,
) -> Result<Value> {
    if search.chars().count() > 200
        || !matches!(role, "all" | "admin" | "user")
        || !matches!(status, "all" | "banned" | "active")
        || !matches!(sort, "joined" | "name")
        || !matches!(dir, "ascending" | "descending")
    {
        return Err(error(400, "Invalid user filter"));
    }
    db::default_connection()?.query(
        r#"WITH filtered AS (
            SELECT id,name,email,role IS NOT DISTINCT FROM 'admin' AS admin,banned,ban_reason,created_at
            FROM "user" WHERE strpos(lower(CASE WHEN strpos($1,'@')>0 THEN email ELSE name END),lower($1))>0
                AND ($2='all' OR (role IS NOT DISTINCT FROM 'admin')=($2='admin'))
                AND ($3='all' OR banned=($3='banned'))
        ) SELECT jsonb_build_object('total',(SELECT count(*) FROM filtered),
            'users', ARRAY(SELECT jsonb_build_object('id',f.id,'name',f.name,'email',f.email,'admin',f.admin,
                'banned',f.banned,'banReason',f.ban_reason,'createdAt',floor(extract(epoch FROM f.created_at)*1000)::bigint,
                'company',(SELECT jsonb_build_object('name',o.name,'role',m.role) FROM member m
                  JOIN organization o ON o.id=m.organization_id WHERE m.user_id=f.id ORDER BY m.created_at LIMIT 1))
            FROM filtered f ORDER BY
                CASE WHEN $4='name' AND $5 THEN lower(name) END,
                CASE WHEN $4='name' AND NOT $5 THEN lower(name) END DESC,
                CASE WHEN $5 THEN created_at END,created_at DESC,id LIMIT 25 OFFSET $6))"#
    ).bind(search).bind(role).bind(status).bind(sort).bind(dir=="ascending").bind(offset)
    .scalar::<Value>().await?.ok_or_else(||laravel::abort(500))
}

pub async fn ban(actor: &str, user: &str, input: Value) -> Result<Value> {
    if actor == user {
        return Err(error(403, "You can't ban yourself"));
    }
    let banned = input["banned"]
        .as_bool()
        .ok_or_else(|| error(400, "Invalid ban status"))?;
    if user.chars().count() > 100
        || input.get("reason").is_some_and(|r| {
            r.as_str()
                .is_none_or(|s| s.encode_utf16().count() > 2000 || s.contains('\0'))
        })
    {
        return Err(error(400, "Invalid ban request"));
    }
    let reason = banned.then(|| input["reason"].as_str().unwrap_or("").trim());
    if reason.is_some_and(|s| !(1..=500).contains(&s.encode_utf16().count())) {
        return Err(error(400, "Enter a reason of 1 to 500 characters"));
    }
    db::transaction(async |tx| {
        let changed=tx.query(r#"UPDATE "user" SET banned=$2,ban_reason=$3,ban_expires=NULL,updated_at=now() WHERE id=$1"#)
            .bind(user).bind(banned).bind(reason).update().await?;
        if changed==0 {return Err(error(404,"User not found"));}
        if banned {
            tx.query("DELETE FROM session WHERE user_id=$1").bind(user).update().await?;
        }
        Ok(Value::Null)
    }).await
}

pub async fn flags() -> Result<Value> {
    db::default_connection()?.query(
        r#"WITH events AS (
            SELECT f.id,f.item_id,f.reason,f.note,f.created_at,f.resolved_at,NULL::timestamptz retired_at,
                f.user_id,'learner' AS kind FROM item_flags f
            UNION ALL
            SELECT id,id,NULL,NULL,coalesce(retired_at,created_at),NULL,retired_at,retired_by,'partner' FROM items WHERE status='retired'
        ), reports AS (
            SELECT e.*,i.payload_json->>'stem' stem,l.name unit,o.name company,o.slug,r.id role_id,u.name person
            FROM events e JOIN items i ON i.id=e.item_id JOIN concepts c ON c.id=i.concept_id AND c.topic_id=i.topic_id
            JOIN units l ON l.id=c.unit_id AND l.topic_id=i.topic_id JOIN topics t ON t.id=i.topic_id
            JOIN job_roles r ON r.id=t.job_role_id JOIN organization o ON o.id=r.org_id LEFT JOIN "user" u ON u.id=e.user_id
        ) SELECT jsonb_build_object(
            'rows', ARRAY(SELECT jsonb_build_object('id',id,'itemId',item_id,'stem',stem,'unit',unit,'company',company,
                'slug',slug,'roleId',role_id,'reason',reason,'note',note,'personName',person,'type',kind,
                'createdAt',floor(extract(epoch FROM created_at)*1000)::bigint,
                'resolvedAt',floor(extract(epoch FROM resolved_at)*1000)::bigint,
                'retiredAt',floor(extract(epoch FROM retired_at)*1000)::bigint)
                FROM reports ORDER BY created_at DESC,kind,id),
            'companies',ARRAY(SELECT jsonb_build_object('name',name,'slug',slug) FROM organization ORDER BY name),
            'counts',jsonb_build_object('all',count(*),'learner',count(*) FILTER(WHERE kind='learner'),
                'partner',count(*) FILTER(WHERE kind='partner'))) FROM reports"#
    ).scalar::<Value>().await?.ok_or_else(||laravel::abort(500))
}

pub async fn jobs(filter: &str, offset: i64) -> Result<Value> {
    if !matches!(
        filter,
        "notReady" | "failed" | "generating" | "pending" | "ready"
    ) || offset > 100_000
    {
        return Err(error(400, "Invalid job filter"));
    }
    db::default_connection()?.query(
        r#"WITH jobs AS (
            SELECT 'concept:'||c.id id,'concept' kind,o.name company,r.name role,c.name target,c.gen_status state,
                c.gen_started_at started,c.gen_error error,c."order" position
            FROM concepts c JOIN topics t ON t.id=c.topic_id JOIN organization o ON o.id=t.org_id
            LEFT JOIN job_roles r ON r.id=t.job_role_id
            WHERE NOT EXISTS (SELECT FROM sources s WHERE s.id=c.source_id AND s.retired_at IS NOT NULL)
            UNION ALL
            SELECT 'curriculum:'||t.id,'curriculum',o.name,r.name,
                (SELECT count(*)||CASE WHEN count(*)=1 THEN ' document' ELSE ' documents' END FROM sources s
                    WHERE s.topic_id=t.id AND s.deleted_at IS NULL AND s.retired_at IS NULL),
                CASE WHEN (t.gen_started_at IS NULL OR t.gen_started_at<now()-interval '10 minutes')
                    AND NOT EXISTS(SELECT FROM generation_jobs WHERE topic_id=t.id AND kind='curriculum') THEN 'failed' ELSE t.status END,
                t.gen_started_at,NULL,0 FROM topics t JOIN organization o ON o.id=t.org_id JOIN job_roles r ON r.id=t.job_role_id
                WHERE t.status IN ('failed','generating')
        ), filtered AS (
            SELECT * FROM jobs WHERE state=$1 OR ($1='notReady' AND state<>'ready')
        ) SELECT jsonb_build_object(
            'counts',jsonb_build_object('failed',count(*) FILTER(WHERE state='failed'),'generating',count(*) FILTER(WHERE state='generating'),
                'pending',count(*) FILTER(WHERE state='pending'),'ready',count(*) FILTER(WHERE state='ready')),
            'total',(SELECT count(*) FROM filtered),
            'updatedAt',floor(extract(epoch FROM now())*1000)::bigint,
            'rows',ARRAY(SELECT jsonb_build_object('id',id,'kind',kind,'company',company,'role',role,'target',target,
                'state',state,'startedAt',floor(extract(epoch FROM started)*1000)::bigint,'error',error)
                FROM filtered ORDER BY state,kind,position,id LIMIT 25 OFFSET $2)) FROM jobs"#
    ).bind(filter).bind(offset).scalar::<Value>().await?.ok_or_else(||laravel::abort(500))
}

pub async fn retry(input: Value) -> Result<Value> {
    let ids = input["ids"]
        .as_array()
        .filter(|ids| (1..=100).contains(&ids.len()))
        .ok_or_else(|| error(400, "Invalid job ids"))?;
    let ids = ids
        .iter()
        .map(|id| {
            id.as_str()
                .filter(|id| (1..=120).contains(&id.chars().count()))
                .ok_or_else(|| error(400, "Invalid job ids"))
        })
        .collect::<Result<Vec<_>>>()?;
    if roles::generation_paused() {
        return Err(error(
            503,
            "Company training generation is paused until an official model path exists.",
        ));
    };
    let mut seen = std::collections::HashSet::new();
    let (mut queued, mut skipped, mut failed) = (0, 0, 0);
    for id in ids.into_iter().filter(|id| seen.insert(*id)) {
        if let Some(concept) = id.strip_prefix("concept:") {
            if roles::questions_paused() {
                skipped += 1;
                continue;
            }
            let mut tx = db::begin().await?;
            let topic=tx.query(
                "UPDATE concepts c SET gen_status='pending',gen_started_at=NULL,gen_error=NULL,gen_token=NULL
                 FROM topics t WHERE c.id=$1 AND c.topic_id=t.id AND t.org_id IS NOT NULL AND c.gen_status='failed'
                   AND NOT EXISTS (SELECT FROM sources s WHERE s.id=c.source_id AND s.retired_at IS NOT NULL)
                 RETURNING c.topic_id"
            ).bind(concept).scalar::<String>().await?;
            if let Some(topic) = topic {
                crate::jobs::generation::enqueue(&mut tx, &topic, "", "items", concept).await?;
                tx.commit().await?;
                queued += 1;
            } else {
                skipped += 1;
            }
        } else if let Some(topic) = id.strip_prefix("curriculum:") {
            match roles::retry_curriculum(topic).await {
                Ok(_) => queued += 1,
                Err(e) if matches!(e.status().as_u16(), 404 | 409 | 422 | 429) => skipped += 1,
                Err(_) => failed += 1,
            }
        } else {
            skipped += 1;
        }
    }
    Ok(json!({"queued":queued,"skipped":skipped,"failed":failed}))
}

pub async fn usage(from: &str, to: &str, job: Option<String>) -> Result<Value> {
    if job
        .as_deref()
        .is_some_and(|s| !(1..=64).contains(&s.chars().count()))
    {
        return Err(error(400, "Invalid job"));
    }
    let connection = db::default_connection()?;
    let problem=connection.query(
        r#"SELECT CASE
        WHEN $1 !~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' OR NOT pg_input_is_valid($1,'date') THEN 'from must be a valid date (YYYY-MM-DD)'
        WHEN $2 !~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' OR NOT pg_input_is_valid($2,'date') THEN 'to must be a valid date (YYYY-MM-DD)'
        WHEN $1::date>$2::date THEN 'from must not be after to'
        WHEN $2::date>(now() AT TIME ZONE 'UTC')::date THEN 'to must not be in the future'
        WHEN $2::date-$1::date>=365 THEN 'Range is limited to 365 days' END"#
    ).bind(from).bind(to).scalar::<Option<String>>().await?.flatten();
    if let Some(message) = problem {
        return Err(error(400, &message));
    }
    connection.query(
        r#"WITH settled AS (
            SELECT m.id,m.created_at,m.purpose,m.model,m.org_id,o.name,o.slug,m.error,m.ok,m.latency_ms,m.cost_usd,
                (m.created_at AT TIME ZONE 'UTC')::date AS day
            FROM model_calls m LEFT JOIN organization o ON o.id=m.org_id
            WHERE m.created_at>=($1::text::date::timestamp AT TIME ZONE 'UTC')
              AND m.created_at<(($2::text::date+1)::timestamp AT TIME ZONE 'UTC') AND (m.ok OR m.error IS DISTINCT FROM 'pending')
        ), stats AS (
            SELECT day,purpose,model,org_id,name,slug,grouping(day,purpose,org_id) AS level,
                jsonb_build_object('calls',count(*),'failures',count(*) FILTER(WHERE NOT ok),
                    'p50',percentile_disc(0.5) WITHIN GROUP (ORDER BY latency_ms),
                    'p95',percentile_disc(0.95) WITHIN GROUP (ORDER BY latency_ms),
                    'cost',sum(cost_usd),'unpriced',count(*) FILTER(WHERE cost_usd IS NULL)) AS summary,
                jsonb_build_object(
                    'p50',percentile_disc(0.5) WITHIN GROUP (ORDER BY latency_ms) FILTER(WHERE $3::text IS NULL OR purpose=$3),
                    'p95',percentile_disc(0.95) WITHIN GROUP (ORDER BY latency_ms) FILTER(WHERE $3 IS NULL OR purpose=$3)) AS latency
            FROM settled GROUP BY GROUPING SETS ((),(day),(purpose,model),(org_id,name,slug))
        ), days AS (
            SELECT d.day,jsonb_build_object('day',to_char(d.day,'YYYY-MM-DD'),'partial',d.day=(now() AT TIME ZONE 'UTC')::date) AS label,
                coalesce(s.summary,'{"calls":0,"failures":0,"p50":null,"p95":null,"cost":null,"unpriced":0}') AS summary,
                coalesce(s.latency,'{"p50":null,"p95":null}') AS latency
            FROM (SELECT $1::date+n AS day FROM generate_series(0,$2::date-$1::date) n) d
            LEFT JOIN stats s ON s.level=3 AND s.day=d.day
        )
        SELECT jsonb_build_object('from',$1,'to',$2,'asOf',floor(extract(epoch FROM now())*1000)::bigint,
            'totals',summary,'days',ARRAY(SELECT label||summary FROM days ORDER BY day),
            'latency',jsonb_build_object('total',latency,'days',ARRAY(SELECT label||latency FROM days ORDER BY day)),
            'jobs',ARRAY(SELECT jsonb_build_object('purpose',purpose,'model',model)||summary
                FROM stats WHERE level=5 ORDER BY (summary->>'calls')::bigint DESC,purpose,model),
            'companies',ARRAY(SELECT jsonb_build_object('orgId',org_id,'name',name,'slug',slug)||summary
                FROM stats WHERE level=6 ORDER BY (summary->>'cost')::double precision DESC NULLS LAST,org_id),
            'failures',ARRAY(SELECT jsonb_build_object('id',id,'createdAt',floor(extract(epoch FROM created_at)*1000)::bigint,
                'purpose',purpose,'model',model,'orgId',org_id,'name',name,'slug',slug,'error',error)
                FROM settled WHERE NOT ok ORDER BY created_at DESC,id DESC LIMIT 50))
        FROM stats WHERE level=7"#
    ).bind(from).bind(to).bind(job).scalar::<Value>().await?.ok_or_else(||laravel::abort(500))
}

pub async fn questions(org: &str, read_only: bool, role: Option<String>) -> Result<Value> {
    let result=db::default_connection()?.query(
        r#"WITH roles AS (
            SELECT id,name,created_at FROM job_roles WHERE org_id=$1 AND status='active'
        ), chosen AS (
            SELECT r.id,r.name,t.id topic_id FROM roles r LEFT JOIN topics t ON t.job_role_id=r.id AND t.org_id=$1
            WHERE $2::text IS NULL OR r.id=$2 ORDER BY r.created_at,r.id LIMIT 1
        ), scoped AS (
            SELECT i.* FROM items i JOIN chosen a ON a.topic_id=i.topic_id
        ), reports AS (
            SELECT f.item_id,jsonb_agg(jsonb_build_object(
                'id',f.id,'reporterId',f.user_id,'reporterName',coalesce(u.name,f.user_id),
                'createdAt',floor(extract(epoch FROM f.created_at)*1000)::bigint,'reason',f.reason,'note',f.note,
                'label',CASE f.reason WHEN 'incorrect' THEN 'The answer looks incorrect' WHEN 'unclear' THEN 'The question is unclear'
                    WHEN 'mismatch' THEN 'It doesn’t match how we do it here' WHEN 'other' THEN 'Something else'
                    WHEN 'unfair-result' THEN 'The result seems unfair' ELSE f.reason END,
                'attempt',CASE WHEN a.id IS NOT NULL THEN jsonb_build_object('confidence',a.confidence,'answer',
                    coalesce(a.answer_json->>'text',(SELECT string_agg(coalesce((
                        SELECT opt->>'text' FROM jsonb_array_elements(i.payload_json->'options') opt WHERE opt->>'id'=v.id LIMIT 1
                    ), v.id),CASE WHEN a.answer_json ? 'order' THEN ' → ' ELSE ', ' END ORDER BY v.n)
                    FROM jsonb_array_elements_text(coalesce(a.answer_json->'optionIds',a.answer_json->'order',
                        jsonb_build_array(a.answer_json->>'optionId'))) WITH ORDINALITY v(id,n)),'')) END
                ) ORDER BY f.created_at DESC) flags
            FROM item_flags f JOIN scoped i ON i.id=f.item_id LEFT JOIN "user" u ON u.id=f.user_id
            LEFT JOIN attempts a ON a.id=f.attempt_id AND a.item_id=f.item_id AND a.learner_id=f.user_id
            WHERE f.resolved_at IS NULL GROUP BY f.item_id
        ), questions AS (
            SELECT i.concept_id,i.created_at,i.status,
                CASE WHEN i.status='reported' OR f.flags IS NOT NULL THEN 0
                    WHEN i.status='active' AND i.reviewed_at IS NULL THEN 1 ELSE 2 END priority,
                jsonb_build_object('id',i.id,'status',i.status,'difficulty',i.difficulty_prior,
                    'reviewedAt',floor(extract(epoch FROM i.reviewed_at)*1000)::bigint,'reviewerName',u.name,
                    'createdAt',floor(extract(epoch FROM i.created_at)*1000)::bigint,
                    'check',CASE WHEN i.check_json IS NOT NULL THEN jsonb_build_object('reasons',coalesce(i.check_json->'reasons','[]')) END,
                    'sourceId',coalesce(i.source_id,c.source_id),
                    'source',CASE WHEN s.id IS NOT NULL THEN jsonb_build_object('title',s.title,'version',coalesce(i.source_version,s.version)) END,
                    'payload',i.payload_json,'flags',coalesce(f.flags,'[]')) question
            FROM scoped i JOIN concepts c ON c.id=i.concept_id AND c.topic_id=i.topic_id
            LEFT JOIN "user" u ON u.id=i.reviewed_by LEFT JOIN reports f ON f.item_id=i.id
            LEFT JOIN sources s ON s.id=i.source_id AND s.topic_id=i.topic_id
        ), by_concept AS (
            SELECT c.unit_id,c."order",jsonb_build_object('id',c.id,'name',c.name,'critical',c.critical,
                'questions',coalesce(jsonb_agg(q.question ORDER BY q.priority,q.created_at) FILTER(WHERE q.question IS NOT NULL),'[]'),
                'counts',jsonb_build_object('total',count(q.question),'unreviewed',count(*) FILTER(WHERE q.priority=1),
                    'flagged',count(*) FILTER(WHERE q.priority=0),'rejected',count(*) FILTER(WHERE q.status='rejected'))) concept
            FROM concepts c JOIN chosen a ON a.topic_id=c.topic_id LEFT JOIN questions q ON q.concept_id=c.id GROUP BY c.id
        ) SELECT jsonb_build_object('name',o.name,'readOnly',$3::boolean,
            'roles',ARRAY(SELECT jsonb_build_object('id',id,'name',name) FROM roles ORDER BY created_at,id),
            'role',(SELECT jsonb_build_object('id',id,'name',name) FROM chosen),
            'unreviewed',(SELECT count(*) FROM questions WHERE priority=1),
            'sources',ARRAY(SELECT jsonb_build_object('id',s.id,'title',s.title,'version',s.version)
                FROM sources s JOIN chosen a ON a.topic_id=s.topic_id
                WHERE s.deleted_at IS NULL AND s.retired_at IS NULL AND s.status<>'failed' ORDER BY s.title),
            'units',ARRAY(SELECT jsonb_build_object('id',l.id,'name',l.name,
                'concepts',ARRAY(SELECT concept FROM by_concept WHERE unit_id=l.id ORDER BY "order"))
                FROM units l JOIN chosen a ON a.topic_id=l.topic_id ORDER BY l."order"))
        FROM organization o WHERE o.id=$1"#
    ).bind(org).bind(role.as_deref()).bind(read_only).scalar::<Value>().await?.ok_or_else(||error(404,"Company not found"))?;
    if role.is_some() && result["role"].is_null() {
        return Err(error(404, "Role not found"));
    }
    Ok(result)
}

pub async fn review(access: &Portal, item: &str, input: Value) -> Result<Value> {
    let action = input["action"]
        .as_str()
        .ok_or_else(|| error(400, "Invalid review action"))?;
    db::transaction(async |tx| {
        lock_admin(tx,access).await?;
        let (status,topic,source,quote,grounded,old)=tx.query(
            "SELECT i.status,t.id,c.source_id,c.source_quote,c.grounded,i.payload_json
             FROM topics t JOIN items i ON i.topic_id=t.id JOIN concepts c ON c.id=i.concept_id AND c.topic_id=t.id
             WHERE t.org_id=$1 AND t.job_role_id IS NOT NULL AND i.id=$2 FOR UPDATE OF t,i,c"
        ).bind(&access.org_id).bind(item).select_one_as::<(String,String,Option<String>,Option<String>,bool,Value)>()
           .await?.ok_or_else(|| error(404,"Question not found"))?;
        match action {
            "approve"=>{
                if status=="retired" {return Err(error(409,"Retired questions cannot be approved"));}
                tx.query("UPDATE items SET status='active',reviewed_at=now(),reviewed_by=$2 WHERE id=$1 AND topic_id=$3")
                    .bind(item).bind(&access.user.id).bind(&topic).update().await?;
                tx.query("UPDATE item_flags SET resolved_at=now() WHERE item_id=$1 AND resolved_at IS NULL")
                    .bind(item).update().await?;
            }
            "retire"=>{
                tx.query("UPDATE items SET status='retired',retired_at=now(),retired_by=$2 WHERE id=$1 AND topic_id=$3")
                    .bind(item).bind(&access.user.id).bind(&topic).update().await?;
            }
            "edit"=>{
                let mut payload=validated_payload(&input["payload"],&old)?;
                let chosen=input.get("sourceId").map(|id|id.as_str().filter(|id|!id.is_empty())
                    .ok_or_else(||error(400,"Choose a document from this role"))).transpose()?;
                let doc=tx.query(
                    "SELECT title,version,body_text FROM sources WHERE topic_id=$1 AND id=$2 AND status<>'failed'
                      AND (NOT $3 OR (deleted_at IS NULL AND retired_at IS NULL)) FOR SHARE"
                ).bind(&topic).bind(chosen.or(source.as_deref())).bind(chosen.is_some())
                    .select_one_as::<(String,i32,String)>().await?;
                if chosen.is_some() && doc.is_none() {return Err(error(400,"Choose a document from this role"));}
                let text=doc.as_ref().map(|d| d.2.as_str()).or(quote.as_deref());
                let matched=payload["source_quote"].as_str().and_then(|needle|roles::source_quote(Some(needle),text?));
                if !payload["source_quote"].is_null() && matched.is_none()
                    && let Some((title,version,_))=&doc {
                    return Err(error(400,&format!("This quote isn't in {title} v{version}. Copy it exactly from the document.")));
                }
                if (!payload["source_quote"].is_null() && matched.is_none()) ||
                  ((source.is_some() || grounded || old["grounded"]==true || payload["grounded"]==true) &&
                    (matched.is_none() || payload["grounded"]!=true)) {
                    return Err(error(400,"The source quote must match the source text, and a grounded question must keep a source quote."));
                }
                payload["source_quote"]=json!(matched);
                tx.query("UPDATE items SET payload_json=$3,format=$3::jsonb->>'format',difficulty_prior=($3::jsonb->>'difficulty')::integer,
                    check_json=NULL,reviewed_at=NULL,reviewed_by=NULL,source_id=coalesce($4,source_id),
                    source_version=CASE WHEN $4 IS NULL THEN source_version ELSE $5 END WHERE id=$1 AND topic_id=$2")
                    .bind(item).bind(&topic).bind(payload).bind(chosen).bind(doc.map(|d|d.1)).update().await?;
            }
            _=>return Err(error(400,"Invalid review action")),
        }
        Ok(json!({"ok":true}))
    }).await
}

fn validated_payload(payload: &Value, old: &Value) -> Result<Value> {
    let invalid = || error(400, "Invalid question");
    let fits = |value: &Value, max| {
        value
            .as_str()
            .is_some_and(|s| !s.contains('\0') && s.encode_utf16().count() <= max)
    };
    let options = payload["options"].as_array().ok_or_else(invalid)?;
    let answers = payload["accepted_answers"].as_array().ok_or_else(invalid)?;
    let stem = payload["stem"].as_str().ok_or_else(invalid)?;
    if stem.is_empty()
        || !fits(&payload["stem"], 600)
        || options.len() > 5
        || options.iter().any(|o| {
            !fits(&o["id"], 4)
                || !fits(&o["text"], 300)
                || !fits(&o["feedback"], 300)
                || !o["is_correct"].is_boolean()
        })
        || answers.len() > 6
        || answers.iter().any(|a| !fits(a, 120))
        || !fits(&payload["model_answer"], 600)
        || !fits(&payload["explanation"], 400)
        || !matches!(payload["difficulty"].as_u64(), Some(1..=5))
        || !payload["grounded"].is_boolean()
        || payload
            .get("source_quote")
            .is_none_or(|v| !v.is_null() && !fits(v, 300))
        || !matches!(
            payload["bloom"].as_str(),
            Some("remember" | "understand" | "apply")
        )
        || payload.get("image").is_some_and(|v| v != &old["image"])
    {
        return Err(invalid());
    }
    let n = options.len();
    let correct = options.iter().filter(|o| o["is_correct"] == true).count();
    let feedback = options
        .iter()
        .all(|o| o["feedback"].as_str().is_some_and(|s| !s.trim().is_empty()));
    let valid = match payload["format"].as_str() {
        Some("mcq") => (3..=4).contains(&n) && correct == 1,
        Some("multi") => n >= 4 && correct >= 2 && correct < n && feedback && answers.is_empty(),
        Some("order") => {
            n >= 3
                && correct == n
                && feedback
                && options
                    .iter()
                    .zip(["a", "b", "c", "d", "e"])
                    .all(|(o, id)| o["id"] == id)
        }
        Some("cloze") => n == 0 && !answers.is_empty() && stem.matches("____").count() == 1,
        Some("short") => n == 0,
        _ => false,
    };
    if !valid {
        return Err(invalid());
    }
    let mut clean = payload.clone();
    clean.as_object_mut().ok_or_else(invalid)?.retain(|key, _| {
        matches!(
            key.as_str(),
            "format"
                | "stem"
                | "options"
                | "accepted_answers"
                | "model_answer"
                | "explanation"
                | "difficulty"
                | "source_quote"
                | "grounded"
                | "bloom"
                | "image"
        )
    });
    for opt in clean["options"].as_array_mut().ok_or_else(invalid)? {
        opt.as_object_mut()
            .ok_or_else(invalid)?
            .retain(|key, _| matches!(key.as_str(), "id" | "text" | "is_correct" | "feedback"));
    }
    Ok(clean)
}
