use super::config::Model;
use laravel::{Result, abort, abort_with, db};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub async fn check_caps(tx: &mut db::Transaction<'_>, topic: &str, user: &str) -> Result<()> {
    let (company,learner_full,company_full)=tx.query(r#"
        SELECT t.org_id IS NOT NULL,
            (SELECT count(*) FROM model_calls WHERE learner_id=u.id AND created_at>=date_trunc('day',now(),'UTC'))
                >= CASE WHEN u.is_anonymous THEN 150 ELSE 500 END,
            (SELECT count(*) FROM model_calls c LEFT JOIN topics source ON source.id=c.topic_id
             WHERE coalesce(c.org_id,source.org_id)=t.org_id AND c.created_at>=date_trunc('day',now(),'UTC'))>=400
        FROM topics t LEFT JOIN "user" u ON u.id=nullif($2,'')
        WHERE t.id=$1 AND ($2='' OR NOT u.banned) AND
            ((t.org_id IS NULL AND t.learner_id=u.id) OR (t.org_id IS NOT NULL AND ($2='' OR EXISTS (
                SELECT FROM member WHERE organization_id=t.org_id AND user_id=u.id))))
        "#).bind(topic).bind(user).select_one_as::<(bool,bool,bool)>().await?.ok_or_else(||abort(403))?;
    if company && crate::domain::organizations::roles::generation_paused() {
        return Err(abort(503));
    }
    if learner_full || company_full {
        return Err(abort_with(
            429,
            if company_full {
                "This company has reached the daily limit for generating new content. Try again tomorrow."
            } else {
                "You have reached the daily limit for generating new content. Try again tomorrow."
            },
        ));
    }
    Ok(())
}

async fn reserve(
    topic: &str,
    user: &str,
    purpose: &str,
    model: &Model,
    input: i64,
    output: i64,
) -> Result<String> {
    let cost = model.cost(input, output);
    db::transaction(async |tx|{
        tx.query("SELECT true FROM pg_advisory_xact_lock(hashtextextended('model_calls',0))").scalar::<bool>().await?;
        check_caps(tx,topic,user).await?;
        tx.query("
            INSERT INTO model_calls (learner_id,topic_id,org_id,purpose,model,latency_ms,ok,error,reserved_tokens,reserved_usd)
            SELECT nullif($1,''),t.id,t.org_id,$3,$4,0,false,'pending',$5,$6 FROM topics t
            WHERE t.id=$2
                AND ($7::bigint IS NULL OR (SELECT count(*) FROM model_calls WHERE created_at>now()-interval '1 minute')<$7)
                AND ($8::bigint IS NULL OR (SELECT coalesce(sum(reserved_tokens+prompt_tokens+completion_tokens),0)
                    FROM model_calls WHERE created_at>=date_trunc('day',now(),'UTC'))+$5<=$8)
                AND ($9::double precision IS NULL OR (SELECT coalesce(sum(coalesce(cost_usd,reserved_usd,'Infinity'::double precision)),0)
                    FROM model_calls WHERE created_at>=date_trunc('day',now(),'UTC'))+$6<=$9)
            RETURNING id")
            .bind(user).bind(topic).bind(purpose).bind(&model.name).bind(input+output).bind(cost)
            .bind(model.rate).bind(model.tokens).bind(model.dollars).scalar::<String>().await?
            .ok_or_else(||abort_with(429,"Model usage limit reached. Try again later."))
    }).await
}

#[derive(Default, Deserialize)]
struct Usage {
    prompt_tokens: i32,
    completion_tokens: i32,
}

async fn send(request: RequestBuilder) -> std::result::Result<Value, (u16, String)> {
    let network = |_: reqwest::Error| (502, "Provider unavailable".to_string());
    let mut response = request.send().await.map_err(network)?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        return Err((
            if status == 429 { 429 } else { 502 },
            format!("HTTP {status}"),
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
            return Err((502, "Provider response too large".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| (502, "Invalid provider response".into()))
}

fn output(body: &Value, image: bool) -> Option<Value> {
    if image {
        return Some(json!({"b64_json":body["data"][0]["b64_json"].as_str()?}));
    }
    let choice = &body["choices"][0];
    if choice["finish_reason"] == "length" {
        return None;
    }
    serde_json::from_str::<Value>(choice["message"]["content"].as_str()?)
        .ok()
        .filter(Value::is_object)
}

pub async fn call(topic: &str, user: &str, purpose: &str, prompt: &str) -> Result<Value> {
    let model = Model::select(purpose).ok_or_else(|| abort(503))?;
    let (max_tokens, timeout) = match purpose {
        "curriculum" => (16000, 240),
        "items" => (8192, 240),
        "self_check" | "procedure" => (8192, 180),
        "grade" | "plan" | "placement_line" => (2000, 4),
        "diagram" => (0, 120),
        _ => return Err(abort(503)),
    };
    let body = if model.image {
        json!({"model":model.name,"prompt":prompt,"n":1,"response_format":"b64_json"})
    } else {
        json!({"model":model.name,"max_tokens":max_tokens,"response_format":{"type":"json_object"},
            "messages":[{"role":"user","content":prompt}]})
    };
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(timeout))
        .build()
        .map_err(|_| abort(503))?;
    let mut request = client.post(&model.endpoint).json(&body);
    if !model.key.is_empty() {
        request = request.bearer_auth(&model.key);
    }
    let id = reserve(
        topic,
        user,
        purpose,
        &model,
        prompt.len() as i64 + 128,
        max_tokens,
    )
    .await?;
    let start = Instant::now();
    let response = send(request).await;
    let latency = start.elapsed().as_millis() as i32;
    let body = response.as_ref().unwrap_or(&Value::Null);
    let result = output(body, model.image);
    let error = if result.is_none() {
        Some(
            response
                .as_ref()
                .err()
                .map_or("Invalid model output", |(_, message)| message.as_str()),
        )
    } else {
        None
    };
    let usage = serde_json::from_value::<Usage>(body["usage"].clone())
        .ok()
        .filter(|u| u.prompt_tokens >= 0 && u.completion_tokens >= 0);
    let metered = usage.is_some() || (model.image && result.is_some());
    let usage = usage.unwrap_or_default();
    let reasoning = body["usage"]["completion_tokens_details"]["reasoning_tokens"]
        .as_u64()
        .unwrap_or(0)
        .min(usage.completion_tokens as u64) as i32;
    let cost = if metered {
        model.cost(usage.prompt_tokens.into(), usage.completion_tokens.into())
    } else {
        None
    };
    db::default_connection()?.query("
        UPDATE model_calls SET latency_ms=$2,prompt_tokens=$3,completion_tokens=$4,reasoning_tokens=$5,cost_usd=$6,
            ok=$7,error=$8,reserved_tokens=CASE WHEN $9 THEN 0 ELSE reserved_tokens END,
            reserved_usd=CASE WHEN $9 THEN NULL ELSE reserved_usd END
        WHERE id=$1")
        .bind(id).bind(latency).bind(usage.prompt_tokens).bind(usage.completion_tokens)
        .bind(reasoning).bind(cost).bind(result.is_some()).bind(error).bind(metered).update().await?;
    result.ok_or_else(|| abort(response.err().map_or(422, |(status, _)| status)))
}
