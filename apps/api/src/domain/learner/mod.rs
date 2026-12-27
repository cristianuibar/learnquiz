mod curriculum;
pub(crate) use curriculum::topic_status;
mod learning;
mod play;
mod profile;
pub(crate) use profile::member_profile;
mod progress;
use laravel::db::{self, Transaction};
use serde_json::{Value, json};

pub(crate) type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
pub(crate) struct Error {
    pub status: u16,
    pub message: String,
}
impl Error {
    pub fn new(status: u16, message: &str) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    pub fn bad(msg: &str) -> Self {
        Self::new(400, msg)
    }
    pub fn missing(msg: &str) -> Self {
        Self::new(404, msg)
    }
    fn internal() -> Self {
        Self::new(500, "Internal error")
    }
}
impl From<laravel::Error> for Error {
    fn from(_: laravel::Error) -> Self {
        Self::internal()
    }
}
impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::internal()
    }
}
fn parse(s: &str) -> Result<Value> {
    Ok(serde_json::from_str(s)?)
}

pub(crate) async fn run(user: &str, action: &str, id: &str, body: &Value) -> Result<Value> {
    let mut tx = db::begin().await?;
    let db = &mut tx;
    let (name, guest) = db
        .query(r#"SELECT name,is_anonymous FROM "user" WHERE id=$1 FOR UPDATE"#)
        .bind(user)
        .select_one_as::<(String, bool)>()
        .await?
        .ok_or_else(|| Error::new(401, "Unauthorized"))?;
    let result = match action {
        "today" => progress::today(db, user).await,
        "profile" => profile::profile(db, user, &name, None).await,
        "path" => progress::path(db, user, id).await,
        "procedure" => curriculum::procedure(db, user, id).await,
        "trace" => curriculum::trace(db, user, id, body["scope"] == "session").await,
        "history" => curriculum::history(db, user, id).await,
        "report" | "flag" => curriculum::flag(db, user, guest, action, id, body).await,
        _ => play::run(db, user, action, id, body).await,
    };
    if result.is_ok() {
        tx.commit().await?
    } else {
        tx.rollback().await?
    }
    result
}

async fn topic(db: &mut Transaction<'_>, user: &str, id: &str) -> Result<Value> {
    let row = db.query(
        "
        SELECT to_jsonb(t)::text FROM topics t WHERE t.id=$2 AND
      ((t.job_role_id IS NULL AND t.learner_id=$1) OR EXISTS (
        SELECT 1 FROM member_role_assignments a JOIN member m ON m.user_id=a.user_id AND m.organization_id=a.org_id
        JOIN job_roles j ON j.id=a.job_role_id AND j.org_id=a.org_id
        WHERE a.user_id=$1 AND j.status='active' AND j.id=t.job_role_id AND j.org_id=t.org_id FOR SHARE OF a,m,j))",
    )
    .bind(user).bind(id).scalar::<String>().await?.ok_or_else(||Error::missing("Topic not found"))?;
    parse(&row)
}

fn stored_item(item: &Value) -> Value {
    json!({"id":item["id"],"format":item["format"],"difficultyPrior":item["difficulty_prior"],"payload":item["payload_json"],"generatedBy":item["generated_by"]})
}
fn item_view(item: &Value, seed: &str) -> Value {
    let p = &item["payload_json"];
    let mut options: Vec<_> = p["options"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| json!({"id":o["id"],"text":o["text"]}))
        .collect();
    let id = item["id"].as_str().unwrap_or_default();
    learning::shuffle(&mut options, seed, id, item["format"] == "order");
    let blank=(item["format"]=="cloze").then(||json!({"numeric":p["accepted_answers"].as_array().is_some_and(|a|a.iter().all(|v|v.as_str().is_some_and(|s|(1..=3).contains(&s.len())&&s.bytes().all(|b|b.is_ascii_digit()))))}));
    let image=p["image"].as_object().map(|i|json!({"src":format!("/media/items/{id}"),"alt":i.get("alt"),"width":i.get("width"),"height":i.get("height")}));
    json!({"id":id,"conceptId":item["concept_id"],"conceptName":item["concept_name"],"format":item["format"],"stem":p["stem"],"options":options,"blank":blank,"image":image,"difficulty":item["difficulty_prior"],"generatedBy":item["generated_by"]})
}

fn model_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut models = vec![];
    for id in ids {
        let bare = id.strip_prefix("accounts/fireworks/models/").unwrap_or(id);
        if matches!(
            bare,
            "muse-spark-1.3"
                | "muse-spark-open"
                | "muse-glimmer"
                | "muse-wonder-1.0"
                | "muse-image-1.0"
                | "muse-voice-transcribe-1.0"
        ) && !models.contains(&id)
        {
            models.push(id)
        }
    }
    models
}
