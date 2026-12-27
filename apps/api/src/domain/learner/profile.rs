use super::*;
use std::collections::{HashMap, HashSet};

const DAY: i64 = 86_400_000;
const WEEK: i64 = 7 * DAY;

#[derive(db::FromRow)]
struct Attempt {
    id: String,
    item_id: String,
    concept_id: String,
    at: i64,
    correct: bool,
    sure: bool,
    before: f64,
    after: f64,
}

fn monday(at: i64) -> i64 {
    (at - 4 * DAY).div_euclid(WEEK) * WEEK + 4 * DAY
}

fn mean(ids: &[&str], value: impl Fn(&str) -> f64) -> f64 {
    ids.iter().map(|id| value(id)).sum::<f64>() / ids.len().max(1) as f64
}

fn weeks_until(
    end: i64,
    history: &[Attempt],
    sessions: &[i64],
    overall: &[&str],
    initial: &HashMap<&str, f64>,
) -> Vec<Value> {
    let Some(first) = history.first() else {
        return vec![];
    };
    let mut known = initial.clone();
    let mut attempts = history.iter().peekable();
    let mut start = monday(first.at).max(monday(end - 1) - 5 * WEEK);
    let mut weeks = Vec::new();
    while start < end {
        let until = (start + WEEK).min(end);
        while let Some(a) = attempts.next_if(|a| a.at <= until) {
            known.insert(&a.concept_id, a.after);
        }
        let count = sessions
            .iter()
            .filter(|&&at| at >= start && at < start + WEEK && at <= end)
            .count();
        weeks.push(
            json!({"start":start,"sessions":count,"partial":start+WEEK>end,
            "mastery":mean(overall, |id| known[id])}),
        );
        start += WEEK;
    }
    weeks
}

pub(super) async fn profile(
    db: &mut Transaction<'_>,
    user: &str,
    name: &str,
    org: Option<&str>,
) -> Result<Value> {
    let context = progress::context(db, user, None, true, org).await?;
    let role = &context["role"];
    let topic = &context["topic"];
    let now = context["now"].as_i64().ok_or_else(Error::internal)?;
    let benchmark = role["benchmark"].as_f64().unwrap_or(0.85);
    let proficient = role["proficientAt"].as_i64();
    let start = role["assignedAt"]
        .as_i64()
        .or_else(|| topic["createdAt"].as_i64())
        .unwrap_or(now);
    let (mut units, history, sessions) = if let Some(id) = topic["id"].as_str() {
        let units = progress::units(db, user, id, benchmark, true).await?;
        let history = db.query("SELECT a.id,a.item_id,a.concept_id,floor(extract(epoch FROM a.at)*1000)::bigint AS at,
            a.correct,a.confidence='sure' AS sure,a.p_known_before AS before,a.p_known_after AS after
            FROM attempts a JOIN concepts c ON c.id=a.concept_id
            WHERE a.learner_id=$1 AND c.topic_id=$2 ORDER BY a.at,a.id",
    )
    .bind(user).bind(id).select_as::<Attempt>().await?;
        let sessions = db
            .query(
                "SELECT floor(extract(epoch FROM ended_at)*1000)::bigint FROM sessions
            WHERE learner_id=$1 AND topic_id=$2 AND ended_at IS NOT NULL",
            )
            .bind(user)
            .bind(id)
            .select_as::<i64>()
            .await?;
        (units, history, sessions)
    } else {
        (vec![], vec![], vec![])
    };

    let mut live = vec![];
    let mut overall = vec![];
    let mut critical = HashMap::new();
    let mut known = HashMap::new();
    for unit in &mut units {
        for concept in unit["concepts"]
            .as_array_mut()
            .ok_or_else(Error::internal)?
        {
            let added = concept
                .as_object_mut()
                .ok_or_else(Error::internal)?
                .remove("addedAt")
                .and_then(|date| date.as_i64());
            let id = concept["id"].as_str().ok_or_else(Error::internal)?;
            live.push(id);
            if !matches!((added, proficient), (Some(at), Some(earned)) if at > earned) {
                overall.push(id);
            }
            if concept["critical"] == true {
                critical.insert(id, &concept["name"]);
            }
            known.insert(id, concept["pKnown"].as_f64().unwrap_or_default());
        }
    }
    let mastery = mean(&overall, |id| known[id]);
    for a in history.iter().rev() {
        known.insert(&a.concept_id, a.before);
    }
    let initial = known.clone();
    let met = |values: &HashMap<&str, f64>| {
        !live.is_empty()
            && mean(&live, |id| values[id]) >= benchmark
            && critical.keys().all(|id| values[id] >= benchmark)
    };
    let gap = |values: &HashMap<&str, f64>| mean(&overall, |id| (benchmark - values[id]).max(0.0));
    let today = now.div_euclid(DAY) * DAY;
    let week_start = today - 6 * DAY;
    let mut initial_gap = None;
    let mut active_days = HashSet::new();
    let mut errors: HashMap<&str, Value> = HashMap::new();
    let mut achieved = proficient;
    let mut checked_start = false;
    for a in history.iter().take_while(|a| a.at <= now) {
        if a.at >= start && !checked_start {
            checked_start = true;
            if achieved.is_none() && met(&known) {
                achieved = Some(start);
            }
        }
        if initial_gap.is_none() && a.at >= week_start + DAY {
            initial_gap = Some(gap(&known));
        }
        known.insert(&a.concept_id, a.after);
        if a.at >= start && achieved.is_none() && met(&known) {
            achieved = Some(a.at);
        }
        if a.at >= week_start {
            active_days.insert(a.at.div_euclid(DAY));
        }
        if !a.correct
            && a.sure
            && let Some(concept) = critical.get(a.concept_id.as_str())
        {
            errors.insert(
                &a.item_id,
                json!({"id":a.id,"conceptId":a.concept_id,"at":a.at,
                "correctedAt":null,"concept":concept}),
            );
        } else if a.correct
            && let Some(error) = errors.get_mut(a.item_id.as_str())
            && error["correctedAt"].is_null()
        {
            error["correctedAt"] = json!(a.at);
        }
    }
    if !checked_start && start <= now && achieved.is_none() && met(&known) {
        achieved = Some(start);
    }
    let mut errors: Vec<_> = errors.into_values().collect();
    errors.sort_by_key(|e| std::cmp::Reverse(e["at"].as_i64()));
    let final_gap = gap(&known);
    let gain = (initial_gap.unwrap_or(final_gap) - final_gap) / 6.0;
    let estimated = (achieved.is_none() && active_days.len() >= 2 && gain > 0.0)
        .then(|| (final_gap / gain).ceil() as i64);
    let projected = estimated.and_then(|days| days.checked_mul(DAY)?.checked_add(now));
    let weeks = |end| weeks_until(end, &history, &sessions, &overall, &initial);
    let reached_weeks = achieved.map(|at| weeks(now.min(monday(at) + WEEK)));
    let weeks = weeks(now);
    Ok(json!({
        "readOnly":org.is_some(),"name":name,"role":role["name"],"benchmark":benchmark,
        "topic":topic["id"].as_str().map(|id|json!({"id":id,"title":topic["title"]})),
        "started":!history.is_empty(),"mastery":mastery,"units":units,
        "onboarding":role.as_object().map(|_|json!({"day":role["day"],"days":role["days"]})),
        "proficiency":{"achievedAt":achieved,"days":achieved.map(|at|((at-start).max(0)+DAY-1)/DAY),
            "estimatedDays":estimated,"projectedAt":projected},
        "confidentErrors":errors,"weeks":weeks,
        "reachedWeeks":reached_weeks,
        "sessionCounts":{"total":sessions.iter().filter(|&&at|at<=now).count(),
            "week":sessions.iter().filter(|&&at|at>=week_start && at<=now).count()}
    }))
}

pub(crate) async fn member_profile(
    access: &crate::domain::organizations::Portal,
    user: &str,
) -> Result<Value> {
    let mut db = db::begin().await?;
    let name = db
        .query(
            r#"SELECT u.name FROM member m JOIN "user" u ON u.id=m.user_id
        WHERE m.user_id=$1 AND m.organization_id=$2 FOR SHARE OF m"#,
        )
        .bind(user)
        .bind(&access.org_id)
        .scalar::<String>()
        .await?
        .ok_or_else(|| Error::missing("Person not found"))?;
    let profile = profile(&mut db, user, &name, Some(&access.org_id)).await?;
    let flags = db.query("SELECT jsonb_build_object('id',f.id,'reason',f.reason,'note',f.note,
        'stem',i.payload_json->>'stem','roleId',r.id,'itemId',i.id,
        'createdAt',floor(extract(epoch FROM f.created_at)*1000)::bigint,'resolved',f.resolved_at IS NOT NULL)
        FROM item_flags f JOIN items i ON i.id=f.item_id JOIN topics t ON t.id=i.topic_id
        JOIN job_roles r ON r.id=t.job_role_id AND r.org_id=t.org_id
        WHERE f.user_id=$1 AND t.org_id=$2 ORDER BY f.created_at DESC")
        .bind(user).bind(&access.org_id).select_as::<(Value,)>().await?.into_iter().map(|(row,)|row).collect::<Vec<_>>();
    db.commit().await?;
    Ok(json!({"profile":profile,"flags":flags}))
}
