use super::*;

impl Run<'_> {
    pub(super) async fn finish(&mut self, db: &mut Transaction<'_>, finished: bool) -> Result<()> {
        if self.ended {
            return Ok(());
        }
        let mut completed = false;
        let mut bonus = 0;
        if self.kind == "placement" {
            if !self.log().is_empty() {
                completed = finished || should_stop(self.log());
                self.place(db).await?;
            }
        } else {
            let answered = db
                .query("SELECT count(*) FROM attempts WHERE session_id=$1 AND learner_id=$2")
                .bind(self.id)
                .bind(self.user)
                .scalar::<i64>()
                .await?
                .unwrap_or_default();
            completed = self.kind != "mini"
                && answered > 0
                && (finished
                    || (self.plan["answered"] == true && self.position() + 1 >= self.ids.len()));
            if completed {
                bonus = 20
            }
            let earns_day = answered >= 10 || (completed && answered >= 8);
            db.query(
                "
                UPDATE learner_topic SET xp=xp+$1,
                streak_count=CASE WHEN NOT $2 THEN streak_count ELSE
                CASE (statement_timestamp() AT TIME ZONE 'UTC')::date-(last_session_at AT TIME ZONE 'UTC')::date
                    WHEN 0 THEN greatest(1,streak_count) WHEN 1 THEN streak_count+1 ELSE 1 END END,
                last_session_at=CASE WHEN $2 THEN statement_timestamp() ELSE last_session_at END
                WHERE learner_id=$3 AND topic_id=$4",
            )
            .bind(bonus)
            .bind(earns_day)
            .bind(self.user)
            .bind(&self.topic_id)
            .statement()
            .await?;
        }
        db.query(
            "
            UPDATE sessions SET ended_at=statement_timestamp(),xp=xp+$1,
            plan_json=coalesce(plan_json,'{}')||jsonb_build_object('completed',$2::boolean)
            WHERE id=$3 AND learner_id=$4 AND ended_at IS NULL",
        )
        .bind(bonus)
        .bind(completed)
        .bind(self.id)
        .bind(self.user)
        .statement()
        .await?;
        self.ended = true;
        Ok(())
    }

    async fn place(&self, db: &mut Transaction<'_>) -> Result<()> {
        let log = self.log();
        let level = level_result(log);
        let right = log.iter().filter(|l| l["correct"] == true).count();
        let title = self.topic["title"].as_str().unwrap_or_default();
        let line = format!(
            "You got {right} of {} right and landed at level {level} of 5 on {title}. Your path starts there.",
            log.len()
        );
        let units = db
            .query(r#"SELECT id,"order" FROM units WHERE topic_id=$1"#)
            .bind(&self.topic_id)
            .select_as::<(String, i32)>()
            .await?;
        let seeds: Vec<_> = units
            .iter()
            .map(|(id, order)| {
                let prior = placement_prior((*order).max(0) as usize, units.len(), level);
                json!({"id":id,"prior":prior,"unlock":*order<2 || prior==0.6})
            })
            .collect();
        let seeds = json!(seeds).to_string();
        db.query("UPDATE learner_topic SET level=$1 WHERE learner_id=$2 AND topic_id=$3")
            .bind(level)
            .bind(self.user)
            .bind(&self.topic_id)
            .statement()
            .await?;
        db.query("INSERT INTO learner_concept(learner_id,concept_id,p_known,updated_at)
            SELECT $1,c.id,s.prior,statement_timestamp() FROM jsonb_to_recordset($2::jsonb) AS s(id text,prior double precision)
            JOIN concepts c ON c.unit_id=s.id AND c.topic_id=$3 ON CONFLICT DO NOTHING",
        )
        .bind(self.user)
        .bind(&seeds)
        .bind(&self.topic_id)
        .statement().await?;
        db.query(
            "
            INSERT INTO learner_unit(learner_id,unit_id,unlocked_at)
            SELECT $1,s.id,statement_timestamp() FROM jsonb_to_recordset($2::jsonb) AS s(id text,unlock boolean)
            WHERE s.unlock ON CONFLICT DO NOTHING",
        )
        .bind(self.user)
        .bind(seeds)
        .statement()
        .await?;
        db.query(
            "
            INSERT INTO placements(id,learner_id,topic_id,log_json,level_result,created_at) VALUES ($1,$2,$3,$4::jsonb,$5,statement_timestamp())")
            .bind(self.id).bind(self.user).bind(&self.topic_id)
            .bind(json!({"log":log,"levelLine":line,"levelLineModel":null}).to_string()).bind(level).statement().await?;
        Ok(())
    }

    pub(super) async fn summary(&self, db: &mut Transaction<'_>) -> Result<Value> {
        let row = db.query("SELECT json_build_object('sessionId',s.id,'kind',s.kind,'topicId',s.topic_id,
            'durationMs',floor(extract(epoch FROM s.ended_at)*1000)::bigint-floor(extract(epoch FROM s.started_at)*1000)::bigint,
            'correct',s.correct_count,'total',(SELECT count(*) FROM attempts WHERE session_id=s.id AND learner_id=s.learner_id),
            'ungraded',coalesce(s.plan_json->'ungraded','0'::jsonb),'xp',s.xp,'streak',l.streak_count,'level',l.level,
            'levelLine',p.log_json->'levelLine','levelLineModel',p.log_json->'levelLineModel','benchmark',r.benchmark)::text
            FROM sessions s JOIN learner_topic l ON l.topic_id=s.topic_id AND l.learner_id=s.learner_id
            JOIN topics t ON t.id=s.topic_id LEFT JOIN job_roles r ON r.id=t.job_role_id AND r.org_id=t.org_id
            LEFT JOIN placements p ON p.id=s.id AND p.learner_id=s.learner_id AND p.topic_id=s.topic_id
            WHERE s.id=$1 AND s.learner_id=$2",
        )
        .bind(self.id)
        .bind(self.user)
        .scalar::<String>().await?
        .ok_or_else(|| Error::missing("Topic not found"))?;
        let mut summary = parse(&row)?;
        let wrong = db.query(
            "
            SELECT json_build_object('itemId',i.id,'conceptName',c.name,'stem',i.payload_json->'stem',
            'correctAnswer',coalesce(a.grade_json->>'correctAnswer',''),'wasSure',a.confidence='sure','generatedBy',i.generated_by)::text
            FROM attempts a JOIN items i ON i.id=a.item_id AND i.topic_id=$3
            JOIN concepts c ON c.id=a.concept_id AND c.topic_id=i.topic_id
            WHERE a.learner_id=$1 AND a.session_id=$2 AND NOT a.correct ORDER BY a.at,a.id",
        )
        .bind(self.user)
        .bind(self.id)
        .bind(&self.topic_id)
        .select_as::<String>().await?;
        let mut mistakes: Vec<Value> = vec![];
        let mut sure = None;
        for row in wrong {
            let w = parse(&row)?;
            if sure.is_none() && w["wasSure"] == true {
                sure = w["conceptName"].as_str().map(str::to_owned)
            }
            if let Some(old) = mistakes.iter_mut().find(|m| m["itemId"] == w["itemId"]) {
                *old = w
            } else {
                mistakes.push(w)
            }
        }
        let mut moved = vec![];
        for u in mastery(db, self.user, &self.topic_id).await? {
            let id = nonempty(&u["unitId"])?;
            if let Some(before) = self.plan["unitStart"][id].as_f64()
                && let Some(after) = u["mastery"].as_f64()
                && (before * 100.).round() != (after * 100.).round()
            {
                moved.push(
                    json!({"unitId":id,"unitName":u["unitName"],"before":before,"after":after}),
                );
            }
        }
        let (left,reviews) = db.query(
            "
            SELECT count(*) FILTER(WHERE l.due<=statement_timestamp()),count(*)
            FROM learner_item l JOIN items i ON i.id=l.item_id
            WHERE l.learner_id=$1 AND i.topic_id=$2 AND l.due<=statement_timestamp()+interval '24 hours' AND i.status='active' AND i.format<>'short'
            AND NOT EXISTS (SELECT FROM item_flags WHERE user_id=$1 AND item_id=i.id AND resolved_at IS NULL)",
        )
        .bind(self.user)
        .bind(&self.topic_id)
        .select_one_as::<(i64,i64)>().await?.unwrap_or_default();
        let mut next = vec![];
        if reviews > 0 {
            next.push(format!(
                "{reviews} review{}",
                if reviews == 1 { "" } else { "s" }
            ))
        }
        if let Some(c) = frontier(db, self.user, &self.topic_id).await?.first()
            && let Some(name) = c["name"].as_str()
        {
            next.push(name.to_owned())
        }
        if next.is_empty() {
            next.push("come back for fresh questions".to_owned())
        }
        let mut line = format!("Next time: {}.", next.join(", then "));
        if let Some(name) = sure {
            line.push_str(&format!(" {name} comes back first."))
        }
        let ids = db.query(
            "
            SELECT model FROM (
            SELECT i.generated_by model,0 phase,a.at,a.id FROM attempts a JOIN items i ON i.id=a.item_id AND i.topic_id=$3
            WHERE a.learner_id=$1 AND a.session_id=$2 AND i.generated_by IS NOT NULL
            UNION ALL SELECT model,1,created_at,id FROM model_calls WHERE learner_id=$1 AND session_id=$2 AND ok AND purpose<>'voice'
            ) trace ORDER BY phase,at,id",
        )
        .bind(self.user)
        .bind(self.id)
        .bind(&self.topic_id)
        .select_as::<String>().await?;
        let models = super::super::model_ids(ids.iter().map(String::as_str));
        summary["endedEarly"] = json!(self.log().len() < 12 && should_stop(self.log()));
        summary["mistakes"] = json!(mistakes);
        summary["masteryMoved"] = json!(moved);
        summary["models"] = json!(models);
        summary["reviewsLeft"] = json!(left);
        summary["nextLine"] = json!(line);
        Ok(summary)
    }
}
