use super::*;

fn validate(body: &Value) -> Result<(&str, &str, i64)> {
    let id = nonempty(&body["itemId"])?;
    let confidence = nonempty(&body["confidence"])?;
    let response = body["responseMs"]
        .as_i64()
        .filter(|n| *n >= 0)
        .ok_or_else(|| Error::bad("Invalid response time"))?;
    if !matches!(confidence, "sure" | "unsure" | "guess") {
        return Err(Error::bad("Invalid confidence"));
    }
    let answer = body["answer"]
        .as_object()
        .filter(|v| v.len() == 1)
        .ok_or_else(|| Error::bad("Send exactly one kind of answer."))?;
    let option = |v: &Value| v.as_str().is_some_and(|s| s.encode_utf16().count() <= 8);
    let valid = answer.iter().all(|(key, value)| match key.as_str() {
        "optionId" => option(value),
        "optionIds" | "order" => value.as_array().is_some_and(|ids| {
            let min = if key == "order" { 3 } else { 1 };
            (min..=5).contains(&ids.len()) && ids.iter().all(option)
        }),
        "text" => value
            .as_str()
            .is_some_and(|s| s.encode_utf16().count() <= 1000),
        _ => false,
    });
    if !valid {
        return Err(Error::bad("Invalid answer"));
    }
    Ok((id, confidence, response.min(600_000)))
}

fn validate_options(payload: &Value, answer: &Value) -> Result<()> {
    let options: HashSet<_> = payload["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o["id"].as_str())
        .collect();
    if let Some(ids) = answer["optionIds"].as_array()
        && ids
            .iter()
            .any(|id| !options.contains(id.as_str().unwrap_or_default()))
    {
        return Err(Error::bad("Choose from the listed answers."));
    }
    if let Some(order) = answer["order"].as_array()
        && (order.len() != options.len()
            || order
                .iter()
                .filter_map(Value::as_str)
                .collect::<HashSet<_>>()
                != options)
    {
        return Err(Error::bad("Put every step in order."));
    }
    Ok(())
}

impl Run<'_> {
    pub(super) async fn answer(&mut self, db: &mut Transaction<'_>, body: &Value) -> Result<Value> {
        let (id, confidence, response) = validate(body)?;
        let answer = &body["answer"];
        if self.ended {
            return Err(Error::new(409, "This session has ended"));
        }
        if self.ids.get(self.position()).map(String::as_str) != Some(id) {
            return Err(Error::new(409, "That is not the current question"));
        }
        let row = db.query(
            "
            SELECT json_build_object('payload',i.payload_json,'status',i.status,'concept',c.id,'version',i.source_version,
            'critical',c.critical,'diagram',CASE WHEN c.image_key<>'' THEN c.id END,'mixUps',c.misconceptions_json,
            'source',CASE WHEN i.payload_json->>'source_quote'<>'' THEN s.title END,'known',coalesce(k.p_known,0.2),
            'card',to_jsonb(l)||jsonb_build_object('last_review',floor(extract(epoch FROM l.last_review)*1000)::bigint),
            'now',floor(extract(epoch FROM statement_timestamp())*1000)::bigint,
            'blocked',EXISTS (SELECT FROM item_flags WHERE user_id=$1 AND item_id=i.id AND resolved_at IS NULL)
                OR EXISTS (SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL))::text
            FROM items i JOIN concepts c ON c.id=i.concept_id AND c.topic_id=i.topic_id
            LEFT JOIN sources s ON s.id=coalesce(i.source_id,c.source_id) AND s.topic_id=i.topic_id AND s.deleted_at IS NULL
            LEFT JOIN learner_concept k ON k.concept_id=c.id AND k.learner_id=$1
            LEFT JOIN learner_item l ON l.item_id=i.id AND l.learner_id=$1
            WHERE i.id=$2 AND i.topic_id=$3 FOR SHARE OF i,c",
        )
        .bind(self.user)
        .bind(id)
        .bind(&self.topic_id)
        .scalar::<String>().await?
        .ok_or_else(|| Error::missing("Item not found"))?;
        let item = parse(&row)?;
        let payload = &item["payload"];
        validate_options(payload, answer)?;
        let grade = grade_answer(db, payload, answer).await?;
        let mut reveal = json!({"diagramConceptId":item["diagram"],"critical":item["critical"],"sourceVersion":item["version"],
            "explanation":payload["explanation"],"sourceQuote":payload["source_quote"],"sourceTitle":item["source"],
            "attemptId":null,"state":"ungraded","correct":false,"score":null,"xp":0,"correctOptionIds":null,
            "detail":grade["detail"],"feedback":null,"missingPoints":[],"correctAnswer":grade["correctAnswer"],
            "chosenFeedback":grade["chosenFeedback"],"mixUps":[],"returnsThisSession":false,"pKnownBefore":item["known"],"pKnownAfter":item["known"]});
        let already = || Error::new(409, "Already answered. Continue to the next question.");
        if self.plan["answered"] == true {
            let last = self.plan["lastAttemptId"].as_str().ok_or_else(already)?;
            let previous = db.query(
                "
                SELECT json_build_object('before',p_known_before,'after',p_known_after,
                'correct',correct,'score',score,'grade',grade_json)::text FROM attempts
                WHERE id=$1 AND learner_id=$2 AND session_id=$3 AND item_id=$4 AND confidence=$5 AND answer_json=$6::jsonb",
            )
            .bind(last)
            .bind(self.user)
            .bind(self.id)
            .bind(id)
            .bind(confidence)
            .bind(answer.to_string())
            .scalar::<String>().await?.ok_or_else(already)?;
            let prev = parse(&previous)?;
            reveal["attemptId"] = json!(last);
            reveal["correct"] = prev["correct"].clone();
            reveal["score"] = json!(prev["score"].as_f64());
            reveal["pKnownBefore"] = prev["before"].clone();
            reveal["pKnownAfter"] = prev["after"].clone();
            reveal["correctAnswer"] = prev["grade"]["correctAnswer"].clone();
            reveal["feedback"] = prev["grade"]["feedback"].clone();
            if let Some(points) = prev["grade"].get("missing_points") {
                reveal["missingPoints"] = points.clone()
            }
            reveal["returnsThisSession"] = json!(self.plan["lastReturns"] == true);
        } else {
            if item["status"] == "retired" || item["blocked"] == true {
                return Err(Error::new(409, "This question has been retired"));
            }
            self.plan["answered"] = json!(true);
            if payload["format"] == "short" {
                self.plan["ungraded"] =
                    json!(self.plan["ungraded"].as_i64().unwrap_or_default() + 1);
                self.plan["lastAttemptId"] = Value::Null;
                self.plan["lastReturns"] = Value::Null;
                self.save(db, false, 0).await?;
                reveal["feedback"] = json!(
                    "Compare your answer with the model answer. Your learning progress has not changed."
                );
                return Ok(reveal);
            }
            let correct = grade["correct"] == true;
            let state = answer_state(correct, &grade["detail"], confidence);
            let before = item["known"].as_f64().unwrap_or(0.2);
            let after = update(before, correct, payload, confidence);
            let now = item["now"].as_i64().ok_or_else(Error::internal)?;
            let schedule = review(&item["card"], correct, confidence, now);
            let score = if correct {
                1.
            } else if state == "P" {
                grade["score"].as_f64().unwrap_or_default()
            } else {
                0.
            };
            let concept = nonempty(&item["concept"])?;
            let attempt = db.query(
                "
                INSERT INTO attempts(learner_id,session_id,item_id,concept_id,at,answer_json,correct,score,
                confidence,response_ms,grade_json,rating,p_known_before,p_known_after,retrievability_before)
                VALUES ($1,$2,$3,$4,to_timestamp($15::bigint/1000.0),$5::jsonb,$6,$7,$8,$9,$10::jsonb,$11,$12,$13,$14) RETURNING id",
            )
            .bind(self.user)
            .bind(self.id)
            .bind(id)
            .bind(concept)
            .bind(answer.to_string())
            .bind(correct)
            .bind(score)
            .bind(confidence)
            .bind(response)
            .bind(json!({"correctAnswer":grade["correctAnswer"]}).to_string())
            .bind(rating_for(correct, confidence))
            .bind(before)
            .bind(after)
            .bind(schedule.retrievability_before)
            .bind(now)
            .scalar::<String>().await?.ok_or_else(already)?;
            db.query(
                "
                INSERT INTO learner_item (learner_id,item_id,due,stability,difficulty,state,reps,lapses,last_review,scheduled_days,last_wrong_confident_at)
                VALUES ($1,$2,to_timestamp($3::bigint/1000.0),$4,$5,$6,$7,$8,to_timestamp($12::bigint/1000.0),$9,CASE WHEN $10 THEN to_timestamp($12::bigint/1000.0) END)
                ON CONFLICT(learner_id,item_id) DO UPDATE SET due=excluded.due,stability=excluded.stability,difficulty=excluded.difficulty,
                    state=excluded.state,reps=excluded.reps,lapses=excluded.lapses,last_review=excluded.last_review,scheduled_days=excluded.scheduled_days,
                    last_wrong_confident_at=CASE WHEN $11 THEN NULL ELSE coalesce(excluded.last_wrong_confident_at,learner_item.last_wrong_confident_at) END",
            )
            .bind(self.user)
            .bind(id)
            .bind(schedule.due)
            .bind(schedule.stability)
            .bind(schedule.difficulty)
            .bind(schedule.state)
            .bind(schedule.reps)
            .bind(schedule.lapses)
            .bind(schedule.scheduled_days)
            .bind(state == "D")
            .bind(correct)
            .bind(now)
            .statement().await?;
            db.query(
                "
                INSERT INTO learner_concept(learner_id,concept_id,p_known,n_attempts,mastered_at,updated_at)
                VALUES ($1,$2,$3,1,CASE WHEN $4 THEN statement_timestamp() END,statement_timestamp())
                ON CONFLICT(learner_id,concept_id) DO UPDATE SET p_known=excluded.p_known,n_attempts=learner_concept.n_attempts+1,
                    mastered_at=coalesce(learner_concept.mastered_at,excluded.mastered_at),updated_at=statement_timestamp()",
            )
            .bind(self.user)
            .bind(concept)
            .bind(after)
            .bind(after >= MASTERY)
            .statement().await?;
            if !self.topic["job_role_id"].is_null() {
                self.stamp_proficiency(db).await?
            }
            let xp = if correct && self.kind != "placement" {
                10
            } else {
                0
            };
            if xp > 0 {
                db.query("UPDATE learner_topic SET xp=xp+$1 WHERE learner_id=$2 AND topic_id=$3")
                    .bind(xp)
                    .bind(self.user)
                    .bind(&self.topic_id)
                    .statement()
                    .await?;
            }
            let returns = self.record(id, confidence, correct)?;
            self.plan["lastAttemptId"] = json!(attempt);
            self.plan["lastReturns"] = json!(returns);
            self.save(db, correct, xp).await?;
            reveal["attemptId"] = json!(attempt);
            reveal["correct"] = json!(correct);
            reveal["score"] = json!(score);
            reveal["pKnownAfter"] = json!(after);
            reveal["returnsThisSession"] = json!(returns);
        }
        let correct = reveal["correct"] == true;
        let state = answer_state(correct, &reveal["detail"], confidence);
        reveal["state"] = json!(state);
        if state == "D" {
            reveal["mixUps"] = item["mixUps"].clone()
        }
        if correct && self.kind != "placement" {
            reveal["xp"] = json!(10)
        }
        if payload["format"] == "mcq" {
            reveal["correctOptionIds"] = json!(
                payload["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|o| o["is_correct"] == true)
                    .map(|o| &o["id"])
                    .collect::<Vec<_>>()
            );
        }
        reveal["progress"] = self.progress(db).await?;
        Ok(reveal)
    }

    fn record(&mut self, id: &str, confidence: &str, correct: bool) -> Result<bool> {
        let invalid = || Error::new(500, "Internal error");
        if self.kind == "placement" {
            let level = next_level(
                self.plan["workingLevel"].as_f64().unwrap_or(3.),
                correct,
                confidence,
            );
            self.plan["workingLevel"] = json!(level);
            self.plan["log"]
                .as_array_mut()
                .ok_or_else(invalid)?
                .push(json!({"itemId":id,"confidence":confidence,"correct":correct,"level":level}));
            return Ok(false);
        }
        let position = self.position();
        let body = self
            .ids
            .len()
            .saturating_sub(self.plan["reasons"]["closers"].as_u64().unwrap_or_default() as usize);
        let reinserted = self.plan["reinserted"].as_array_mut().ok_or_else(invalid)?;
        if self.kind != "mini"
            && !correct
            && position < body
            && !reinserted.iter().any(|i| *i == id)
        {
            self.ids.insert((position + 5).min(body), id.to_owned());
            reinserted.push(json!(id));
            return Ok(true);
        }
        Ok(false)
    }

    async fn stamp_proficiency(&self, db: &mut Transaction<'_>) -> Result<()> {
        db.query("UPDATE member_role_assignments a SET proficient_at=statement_timestamp()
            FROM job_roles r JOIN topics t ON t.job_role_id=r.id AND t.org_id=r.org_id
            WHERE t.id=$1 AND r.status='active' AND a.job_role_id=r.id AND a.org_id=r.org_id AND a.user_id=$2 AND a.proficient_at IS NULL
            AND (SELECT count(*)>0 AND avg(coalesce(l.p_known,0))>=r.benchmark AND bool_and(NOT c.critical OR coalesce(l.p_known,0)>=r.benchmark)
                FROM concepts c LEFT JOIN learner_concept l ON l.concept_id=c.id AND l.learner_id=$2
                WHERE c.topic_id=t.id AND NOT EXISTS (SELECT FROM sources WHERE id=c.source_id AND retired_at IS NOT NULL))",
        )
        .bind(&self.topic_id)
        .bind(self.user)
        .statement().await?;
        Ok(())
    }
}
