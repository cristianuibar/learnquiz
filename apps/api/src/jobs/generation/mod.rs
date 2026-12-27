mod curriculum;
pub use curriculum::create_topic;
pub(crate) mod diagram;
mod items;

use crate::domain::{generation::available, organizations::roles};
use laravel::{
    Result,
    db::{self, Transaction},
};

pub fn questions_available() -> bool {
    available("items") && available("self_check")
}

pub async fn enqueue(
    tx: &mut Transaction<'_>,
    topic: &str,
    user: &str,
    kind: &str,
    target: &str,
) -> Result<()> {
    tx.query("INSERT INTO generation_jobs(topic_id,user_id,kind,target,build_started_at)
        SELECT id,nullif($2,''),$3,$4,gen_started_at FROM topics WHERE id=$1
        ON CONFLICT(kind,target) DO UPDATE SET user_id=excluded.user_id,claim=NULL,
            build_started_at=excluded.build_started_at,attempts=0,available_at=now()
        WHERE excluded.kind='curriculum' AND generation_jobs.build_started_at IS DISTINCT FROM excluded.build_started_at")
        .bind(topic).bind(user).bind(kind).bind(target).insert().await?;
    Ok(())
}

pub(crate) async fn enqueue_pending(tx: &mut Transaction<'_>, topic: &str) -> Result<()> {
    tx.query(
        r#"INSERT INTO generation_jobs(topic_id,user_id,kind,target)
        SELECT t.id,t.learner_id,'items',c.id FROM concepts c JOIN topics t ON t.id=c.topic_id
        JOIN units u ON u.id=c.unit_id
        WHERE t.id=$1 AND c.gen_status='pending'
        ORDER BY u."order",c."order",c.id
        ON CONFLICT(kind,target) DO NOTHING"#,
    )
    .bind(topic)
    .insert()
    .await?;
    Ok(())
}

struct Job {
    id: String,
    topic: String,
    user: String,
    kind: String,
    target: String,
    claim: String,
    attempts: i32,
    sources: Vec<(String, i32)>,
}

impl Job {
    async fn versions(&self, tx: &mut Transaction<'_>) -> Result<Vec<(String, i32)>> {
        tx.query(
            "SELECT id,version FROM sources WHERE topic_id=$1 AND status='ready'
            AND retired_at IS NULL AND deleted_at IS NULL AND ($2='curriculum'
                OR id=(SELECT source_id FROM concepts WHERE id=$3 AND topic_id=$1))
            ORDER BY id FOR SHARE",
        )
        .bind(&self.topic)
        .bind(&self.kind)
        .bind(&self.target)
        .select_as()
        .await
    }

    async fn lock(&self, tx: &mut Transaction<'_>) -> Result<()> {
        let held=tx.query("SELECT true FROM topics t JOIN generation_jobs j ON j.topic_id=t.id
            WHERE j.id=$1 AND j.claim=$2 AND j.available_at>clock_timestamp()
            AND (t.org_id IS NOT NULL OR t.learner_id=j.user_id)
            AND (t.org_id IS NULL OR j.kind<>'curriculum' OR EXISTS (
                SELECT FROM member m JOIN \"user\" u ON u.id=m.user_id WHERE m.organization_id=t.org_id
                AND m.user_id=j.user_id AND NOT u.banned AND string_to_array(m.role,',') && ARRAY['owner','admin']))
            AND (t.job_role_id IS NULL OR EXISTS(SELECT FROM job_roles r WHERE r.id=t.job_role_id AND r.status='active'))
            AND CASE WHEN j.kind='curriculum' THEN t.status='generating' AND t.gen_started_at IS NOT DISTINCT FROM j.build_started_at
                ELSE t.status='ready' END FOR UPDATE OF t,j")
            .bind(&self.id).bind(&self.claim).scalar::<bool>().await?;
        if held != Some(true) {
            return Err(laravel::abort(409));
        }
        if self.kind != "curriculum" {
            let valid=tx.query("SELECT true FROM concepts c WHERE id=$1 AND topic_id=$2
                AND CASE WHEN $3='items' THEN gen_token=$4 AND gen_status='generating'
                    ELSE visual AND NULLIF(image_key,'') IS NULL END
                AND (source_id IS NULL OR EXISTS(SELECT FROM sources s WHERE s.id=c.source_id AND s.topic_id=c.topic_id
                    AND s.status='ready' AND s.retired_at IS NULL AND s.deleted_at IS NULL)) FOR UPDATE")
                .bind(&self.target).bind(&self.topic).bind(&self.kind).bind(&self.claim).scalar::<bool>().await?;
            if valid != Some(true) {
                return Err(laravel::abort(409));
            }
        }
        tx.query("UPDATE generation_jobs SET available_at=clock_timestamp()+interval '10 minutes' WHERE id=$1")
            .bind(&self.id).update().await?;
        if self.versions(tx).await? != self.sources {
            return Err(laravel::abort(409));
        }
        Ok(())
    }

    async fn finish(&self, tx: &mut Transaction<'_>) -> Result<()> {
        if tx
            .query("DELETE FROM generation_jobs WHERE id=$1 AND claim=$2")
            .bind(&self.id)
            .bind(&self.claim)
            .delete()
            .await?
            != 1
        {
            return Err(laravel::abort(409));
        }
        if self.kind == "curriculum" {
            enqueue_pending(tx, &self.topic).await?;
        }
        Ok(())
    }

    async fn fail(&self, tx: &mut Transaction<'_>, status: u16) -> Result<()> {
        let capped = status == 429;
        let retry =
            capped || (status >= 500 && self.attempts < 3) || (status == 422 && self.attempts == 1);
        let held = tx
            .query(
                "SELECT true FROM topics t JOIN generation_jobs j ON j.topic_id=t.id
            WHERE j.id=$1 AND j.claim=$2 FOR UPDATE OF t,j",
            )
            .bind(&self.id)
            .bind(&self.claim)
            .scalar::<bool>()
            .await?;
        if held != Some(true) {
            return Ok(());
        }
        if self.kind == "items" {
            tx.query("UPDATE concepts c SET gen_started_at=NULL,gen_token=NULL,
                gen_status=CASE WHEN t.org_id IS NULL THEN 'ready' WHEN $3 THEN 'pending'
                    WHEN EXISTS(SELECT FROM items WHERE concept_id=c.id AND status='active') THEN 'ready' ELSE 'failed' END,
                gen_error=CASE WHEN NOT $3 AND t.org_id IS NOT NULL THEN 'Question generation failed.' END
                FROM topics t WHERE c.topic_id=t.id AND c.id=$1 AND c.gen_token=$2")
                .bind(&self.target).bind(&self.claim).bind(retry).update().await?;
        }
        if retry {
            let daily = capped
                && crate::domain::generation::check_caps(tx, &self.topic, &self.user)
                    .await
                    .is_err_and(|e| e.status() == 429);
            tx.query(
                "UPDATE generation_jobs SET claim=NULL,attempts=attempts-($2::boolean)::int,
                available_at=CASE WHEN $3 THEN date_trunc('day',now(),'UTC')+interval '24 hours'
                    ELSE now()+interval '1 minute' END WHERE id=$1",
            )
            .bind(&self.id)
            .bind(capped)
            .bind(daily)
            .update()
            .await?;
        } else {
            if self.kind == "curriculum" {
                tx.query("UPDATE topics t SET status='failed' FROM generation_jobs j WHERE j.id=$1 AND j.topic_id=t.id
                    AND t.status='generating' AND t.gen_started_at IS NOT DISTINCT FROM j.build_started_at")
                    .bind(&self.id).update().await?;
            }
            tx.query("DELETE FROM generation_jobs WHERE id=$1")
                .bind(&self.id)
                .delete()
                .await?;
        }
        Ok(())
    }
}

async fn claim(tx: &mut Transaction<'_>) -> Result<Option<Job>> {
    let next = tx
        .query(
            "SELECT j.id,t.id,coalesce(j.user_id,''),j.kind,j.target,uuidv7()::text,j.attempts+1
        FROM generation_jobs j JOIN topics t ON t.id=j.topic_id
        WHERE j.available_at<=now() AND (t.org_id IS NULL OR $1)
        AND CASE j.kind WHEN 'items' THEN $2 WHEN 'curriculum' THEN $3 ELSE $4 END
        ORDER BY j.available_at,j.id LIMIT 1 FOR UPDATE OF t,j SKIP LOCKED",
        )
        .bind(!roles::generation_paused())
        .bind(questions_available())
        .bind(available("curriculum"))
        .bind(available("diagram"))
        .select_one_as::<(String, String, String, String, String, String, i32)>()
        .await?;
    let Some((id, topic, user, kind, target, claim, attempts)) = next else {
        return Ok(None);
    };
    let mut job = Job {
        id,
        topic,
        user,
        kind,
        target,
        claim,
        attempts,
        sources: Vec::new(),
    };
    if job.kind == "items" {
        tx.query("UPDATE concepts c SET gen_status='generating',gen_token=$3,gen_started_at=now(),gen_error=NULL
            FROM topics t,generation_jobs j WHERE c.id=$1 AND c.topic_id=t.id AND t.id=$2 AND j.id=$4
            AND (c.gen_token=j.claim OR c.gen_status='pending' OR (t.org_id IS NULL AND c.gen_status='ready'))")
            .bind(&job.target).bind(&job.topic).bind(&job.claim).bind(&job.id).update().await?;
    }
    tx.query("UPDATE generation_jobs SET claim=$2,attempts=$3,available_at=now()+interval '10 minutes' WHERE id=$1")
        .bind(&job.id).bind(&job.claim).bind(attempts).update().await?;
    job.sources = job.versions(tx).await?;
    Ok(Some(job))
}

pub async fn run_one() -> Result<bool> {
    let Some(job) = db::transaction(async |tx| claim(tx).await).await? else {
        return Ok(false);
    };
    let result = async {
        if job.attempts > 3 {
            return Err(laravel::abort(409));
        }
        db::transaction(async |tx| job.lock(tx).await).await?;
        match job.kind.as_str() {
            "curriculum" => curriculum::run(&job).await,
            "items" => items::run(&job).await,
            _ => diagram::run(&job).await,
        }
    }
    .await;
    if let Err(e) = result {
        db::transaction(async |tx| job.fail(tx, e.status().as_u16()).await).await?;
    }
    Ok(true)
}

pub(crate) async fn drain() -> Result<()> {
    for _ in 0..8 {
        if !run_one().await? {
            break;
        }
    }
    Ok(())
}

pub(crate) async fn sweep() -> Result<()> {
    db::transaction(async |tx| {
        tx.query("UPDATE topics t SET status='failed' WHERE status='generating' AND job_role_id IS NOT NULL
            AND (gen_started_at IS NULL OR gen_started_at<now()-interval '10 minutes')
            AND NOT EXISTS(SELECT FROM generation_jobs WHERE topic_id=t.id AND kind='curriculum')").update().await?;
        tx.query("UPDATE concepts c SET gen_status=CASE WHEN t.org_id IS NULL THEN 'ready' ELSE 'pending' END,
            gen_token=NULL,gen_started_at=NULL FROM topics t WHERE t.id=c.topic_id AND c.gen_status='generating'
            AND (c.gen_started_at IS NULL OR c.gen_started_at<now()-interval '10 minutes')
            AND NOT EXISTS(SELECT FROM generation_jobs WHERE kind='items' AND target=c.id)").update().await?;
        tx.query("INSERT INTO generation_jobs(topic_id,kind,target)
            SELECT t.id,'items',c.id FROM concepts c JOIN topics t ON t.id=c.topic_id
            WHERE t.org_id IS NOT NULL AND t.status='ready' AND c.gen_status='pending'
            AND NOT EXISTS(SELECT FROM generation_jobs WHERE kind='items' AND target=c.id)
            ORDER BY c.id LIMIT 100 ON CONFLICT DO NOTHING").insert().await?;
        Ok(())
    }).await
}
