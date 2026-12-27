mod answer;
mod finish;
mod start;

use std::collections::{HashMap, HashSet};

use laravel::db::Transaction;
use serde_json::{Value, json};

use super::{Error, Result, item_view, learning::*, parse, topic};

pub(super) async fn mastery(
    db: &mut Transaction<'_>,
    user: &str,
    topic_id: &str,
) -> Result<Vec<Value>> {
    let rows = db.query(
        r#"
        SELECT json_build_object('unitId',u.id,'unitName',u.name,
        'live',count(c.id)>0,'mastery',coalesce(avg(coalesce(l.p_known,0)) FILTER (WHERE c.id IS NOT NULL),0),
        'unlocked',lu.unit_id IS NOT NULL)::text
        FROM units u LEFT JOIN learner_unit lu ON lu.unit_id=u.id AND lu.learner_id=$1
        LEFT JOIN concepts c ON c.unit_id=u.id AND c.topic_id=u.topic_id
        AND NOT EXISTS (SELECT FROM sources s WHERE s.id=c.source_id AND s.retired_at IS NOT NULL)
        LEFT JOIN learner_concept l ON l.concept_id=c.id AND l.learner_id=$1
        WHERE u.topic_id=$2 GROUP BY u.id,lu.unit_id ORDER BY u."order",u.id"#,
    )
    .bind(user)
    .bind(topic_id)
    .select_as::<String>().await?;
    rows.iter().map(|r| parse(r)).collect()
}

pub(super) async fn weak(
    db: &mut Transaction<'_>,
    user: &str,
    topic_id: &str,
    units: &[Value],
) -> Result<Vec<String>> {
    let basics: bool = db.query(
        "
        SELECT count(*)=3 AND max(accuracy)<0.55 FROM (
        SELECT avg(a.correct::int) accuracy FROM sessions s JOIN attempts a ON a.session_id=s.id AND a.learner_id=s.learner_id
        WHERE s.learner_id=$1 AND s.topic_id=$2 AND s.kind='session' AND s.ended_at IS NOT NULL
        GROUP BY s.id ORDER BY s.ended_at DESC LIMIT 3) recent",
    )
    .bind(user)
    .bind(topic_id)
    .scalar().await?.unwrap_or_default();
    Ok(units
        .iter()
        .filter(|u| {
            basics
                && u["unlocked"] == true
                && u["live"] == true
                && u["mastery"].as_f64().unwrap_or_default() < 0.6
        })
        .filter_map(|u| u["unitId"].as_str().map(str::to_owned))
        .collect())
}

pub(super) async fn frontier(
    db: &mut Transaction<'_>,
    user: &str,
    topic_id: &str,
) -> Result<Vec<Value>> {
    let rows = db.query(
        r#"
        SELECT (to_jsonb(c)||jsonb_build_object('p_known',coalesce(l.p_known,0.2),'unit_order',u."order"))::text
        FROM concepts c JOIN units u ON u.id=c.unit_id AND u.topic_id=c.topic_id
        JOIN learner_unit lu ON lu.unit_id=u.id AND lu.learner_id=$1
        LEFT JOIN learner_concept l ON l.concept_id=c.id AND l.learner_id=$1
        WHERE c.topic_id=$2 AND coalesce(l.p_known,0.2)<$3
        AND NOT EXISTS (SELECT FROM sources s WHERE s.id=c.source_id AND s.retired_at IS NOT NULL)
        ORDER BY u."order",coalesce(l.p_known,0.2),c."order",c.id"#,
    )
    .bind(user)
    .bind(topic_id)
    .bind(MASTERY)
    .select_as::<String>().await?;
    rows.iter().map(|r| parse(r)).collect()
}

fn nonempty(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::bad("Invalid input"))
}

struct Run<'a> {
    id: &'a str,
    user: &'a str,
    topic: Value,
    topic_id: String,
    kind: String,
    plan: Value,
    ids: Vec<String>,
    ended: bool,
}

pub(super) async fn run(
    db: &mut Transaction<'_>,
    user: &str,
    action: &str,
    id: &str,
    body: &Value,
) -> Result<Value> {
    if matches!(action, "placement" | "start" | "quick") {
        return start::create(db, user, action, id, body).await;
    }
    let (topic_id, kind, plan, ids, ended): (String, String, String, String, bool) = db
        .query(
            "
        SELECT topic_id,kind,coalesce(plan_json,'{}')::text,item_ids_json::text,ended_at IS NOT NULL
         FROM sessions WHERE id=$1 AND learner_id=$2 FOR UPDATE",
        )
        .bind(id)
        .bind(user)
        .select_one_as()
        .await?
        .ok_or_else(|| Error::missing("Session not found"))?;
    let topic = topic(db, user, &topic_id).await?;
    let mut session = Run {
        id,
        user,
        topic,
        topic_id,
        kind,
        plan: parse(&plan)?,
        ids: serde_json::from_str(&ids)?,
        ended,
    };
    match action {
        "prepare" => session.prepare(db).await,
        "answer" => session.answer(db, body).await,
        "end" => {
            session.finish(db, false).await?;
            session.summary(db).await
        }
        "summary" if ended => session.summary(db).await,
        "summary" => Ok(Value::Null),
        "session" | "next" => {
            if action == "next"
                && let Some(why) = body.get("why")
            {
                let why = why
                    .as_str()
                    .map(str::trim)
                    .filter(|s| s.encode_utf16().count() <= 300)
                    .ok_or_else(|| Error::bad("Invalid reason"))?;
                if !why.is_empty()
                    && !ended
                    && session.plan["answered"] == true
                    && let Some(attempt) = session.plan["lastAttemptId"].as_str()
                {
                    db.query(
                        "
                        UPDATE attempts SET grade_json=coalesce(grade_json,'{}')||jsonb_build_object('why',$1::text)
                        WHERE learner_id=$2 AND session_id=$3 AND id=$4",
                    )
                    .bind(why)
                    .bind(user)
                    .bind(id)
                    .bind(attempt)
                    .statement().await?;
                }
            }
            session.view(db).await
        }
        _ => Err(Error::missing("Session not found")),
    }
}

impl Run<'_> {
    async fn prepare(&self, db: &mut Transaction<'_>) -> Result<Value> {
        if !self.topic["job_role_id"].is_null()
            || self.topic["status"] != "ready"
            || !crate::jobs::generation::questions_available()
        {
            return Ok(json!({"ok":true}));
        }
        let candidates = if self.kind == "placement" && !self.ended {
            db.query(r#"SELECT c.id FROM concepts c JOIN units u ON u.id=c.unit_id AND u.topic_id=c.topic_id
                WHERE c.topic_id=$1 AND u."order"<2
                AND NOT EXISTS (SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL)
                ORDER BY u."order",c."order",c.id LIMIT 5"#)
                .bind(&self.topic_id).select_as::<String>().await?
        } else {
            frontier(db, self.user, &self.topic_id)
                .await?
                .iter()
                .take(8)
                .filter_map(|c| c["id"].as_str().map(str::to_owned))
                .collect()
        };
        let reserved = if self.kind == "session" {
            self.ids.as_slice()
        } else {
            &[]
        };
        let needed = db.query(
            "SELECT c.id FROM jsonb_array_elements_text($1::jsonb) WITH ORDINALITY AS c(id,position)
             LEFT JOIN items i ON i.concept_id=c.id AND i.topic_id=$2 AND i.status='active'
             AND NOT EXISTS (SELECT FROM item_flags WHERE user_id=$3 AND item_id=i.id AND resolved_at IS NULL)
             LEFT JOIN learner_item l ON l.item_id=i.id AND l.learner_id=$3
             GROUP BY c.id,c.position HAVING count(i.id)<6 OR bool_and(l.item_id IS NOT NULL OR $4::jsonb ? i.id)
             ORDER BY c.position")
            .bind(json!(candidates).to_string()).bind(&self.topic_id).bind(self.user)
            .bind(json!(reserved).to_string()).select_as::<String>().await?;
        for id in needed {
            crate::jobs::generation::enqueue(db, &self.topic_id, self.user, "items", &id).await?;
        }
        Ok(json!({"ok":true}))
    }

    fn position(&self) -> usize {
        self.plan["position"].as_u64().unwrap_or_default() as usize
    }
    fn log(&self) -> &[Value] {
        self.plan["log"].as_array().map_or(&[], Vec::as_slice)
    }

    async fn save(&self, db: &mut Transaction<'_>, correct: bool, xp: i32) -> Result<()> {
        db.query(
            "
            UPDATE sessions SET item_ids_json=$1::jsonb,plan_json=$2::jsonb,
            correct_count=correct_count+$3,xp=xp+$4 WHERE id=$5 AND learner_id=$6 AND ended_at IS NULL",
        )
        .bind(json!(self.ids).to_string())
        .bind(self.plan.to_string())
        .bind(i32::from(correct))
        .bind(xp)
        .bind(self.id)
        .bind(self.user)
        .statement().await?;
        Ok(())
    }

    async fn next_placement(&self, db: &mut Transaction<'_>) -> Result<Option<String>> {
        if self.ids.len() >= 12 || should_stop(self.log()) {
            return Ok(None);
        }
        let available: HashSet<String> = db.query(
            "
            SELECT i.id FROM items i JOIN concepts c ON c.id=i.concept_id AND c.topic_id=i.topic_id
            WHERE i.topic_id=$1 AND i.status<>'retired' AND NOT EXISTS (SELECT FROM item_flags WHERE item_id=i.id AND user_id=$2 AND resolved_at IS NULL)
            AND NOT EXISTS (SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL)",
        )
        .bind(&self.topic_id)
        .bind(self.user)
        .select_as::<String>().await?.into_iter().collect();
        let pool: Vec<_> = self.plan["pool"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| {
                p["id"].as_str().is_some_and(|id| {
                    available.contains(id) || self.ids.iter().any(|asked| asked == id)
                })
            })
            .cloned()
            .collect();
        Ok(pick_next(
            self.plan["workingLevel"].as_f64().unwrap_or(3.),
            &pool,
            &self.ids,
        ))
    }

    async fn progress(&self, db: &mut Transaction<'_>) -> Result<Value> {
        if self.ended {
            let total: i64 = db
                .query("SELECT count(*) FROM attempts WHERE session_id=$1 AND learner_id=$2")
                .bind(self.id)
                .bind(self.user)
                .scalar()
                .await?
                .unwrap_or_default();
            return Ok(json!({"position":total,"total":total}));
        }
        let position = self.position() + 1;
        if self.kind != "placement" {
            return Ok(json!({"position":position,"total":self.ids.len()}));
        }
        let mut progress = json!({"position":position,"total":position});
        if self.next_placement(db).await?.is_some() {
            progress["totalKnown"] = json!(false)
        }
        Ok(progress)
    }

    async fn view(&mut self, db: &mut Transaction<'_>) -> Result<Value> {
        let mut item = Value::Null;
        if !self.ended {
            let previous = self.position();
            let mut position = previous + usize::from(self.plan["answered"] == true);
            loop {
                if position >= self.ids.len()
                    && self.kind == "placement"
                    && let Some(id) = self.next_placement(db).await?
                {
                    self.ids.push(id);
                }
                let Some(id) = self.ids.get(position) else {
                    self.finish(db, true).await?;
                    break;
                };
                let row: Option<String> = db.query(
                    "
                    SELECT (to_jsonb(i)||jsonb_build_object('concept_name',c.name))::text
                    FROM items i JOIN concepts c ON c.id=i.concept_id AND c.topic_id=i.topic_id
                    WHERE i.id=$1 AND i.topic_id=$2 AND i.status<>'retired'
                    AND NOT EXISTS (SELECT FROM item_flags WHERE user_id=$3 AND item_id=i.id AND resolved_at IS NULL)
                    AND NOT EXISTS (SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL)",
                )
                .bind(id)
                .bind(&self.topic_id)
                .bind(self.user)
                .select_one_as().await?;
                if let Some(raw) = row {
                    item = item_view(&parse(&raw)?, &format!("{}{id}", self.id));
                    if position != previous {
                        self.plan["position"] = json!(position);
                        self.plan["answered"] = json!(false);
                        self.save(db, false, 0).await?;
                    }
                    break;
                }
                position += 1;
            }
        }
        Ok(
            json!({"id":self.id,"topicId":self.topic_id,"topicTitle":self.topic["title"],"kind":self.kind,
            "progress":self.progress(db).await?,"item":item,"ended":self.ended,"basics":self.plan["basics"]==true}),
        )
    }
}
