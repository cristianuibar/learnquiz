use super::{Portal, companies::lock_admin, error};
use crate::domain::media::storage;
use laravel::{Result, db};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::OnceLock,
};

const BUSY: &str = "The curriculum is generating. Try again when it finishes.";
const STARTED: &str = "The curriculum is already generating or ready.";
const PAUSED: &str = "Documents behind built training cannot be replaced or retired while company training generation is paused.";
const REPLACE_PAUSED: &str = "Replacing documents is paused for now because new questions cannot be generated. Existing training still works.";
const RETIRE_PAUSED: &str = "Retiring this document is paused for now because new questions cannot be generated for the concepts other documents also cover. Existing training still works.";
const TOO_LONG: &str = "Documents are limited to 60,000 characters";

pub trait Generation: Send + Sync {
    fn questions_available(&self) -> bool;
    fn enqueue_curriculum(&self, topic: &str, owner: &str, claim: &str) -> Result<()>;
    fn enqueue_questions(&self, topic: &str);
}

pub static GENERATION: OnceLock<&'static dyn Generation> = OnceLock::new();

#[derive(Clone, laravel::config::Section)]
struct Company {
    #[env("COMPANY_GENERATION_ENABLED", default = "false")]
    enabled: String,
}

pub fn generation_paused() -> bool {
    laravel::config().section::<Company>().enabled != "true"
}

pub fn questions_paused() -> bool {
    generation_paused()
        || GENERATION
            .get()
            .is_none_or(|jobs| !jobs.questions_available())
}

fn enqueue_questions(topic: &str) {
    if !questions_paused()
        && let Some(jobs) = GENERATION.get()
    {
        jobs.enqueue_questions(topic);
    }
}

pub trait DocumentStorage: Sync {
    fn put(&self, key: &str, bytes: Vec<u8>) -> impl Future<Output = Result<()>> + Send;
    fn delete(&self, key: &str) -> impl Future<Output = Result<()>> + Send;
}

pub struct MediaStorage;

impl DocumentStorage for MediaStorage {
    async fn put(&self, key: &str, bytes: Vec<u8>) -> Result<()> {
        storage::put(key, bytes, "application/pdf").await
    }
    async fn delete(&self, key: &str) -> Result<()> {
        storage::delete(key).await
    }
}

pub async fn detail(org: &str, role: &str, read_only: bool) -> Result<Value> {
    let db = db::default_connection()?;
    if !read_only {
        db.query("UPDATE topics SET status='failed' WHERE org_id=$1 AND job_role_id=$2
            AND status='generating' AND (gen_started_at IS NULL OR gen_started_at<now()-interval '10 minutes')")
            .bind(org)
            .bind(role)
            .update()
            .await?;
    }
    db.query(r#"WITH counts AS (
        SELECT i.concept_id, count(*) AS n FROM items i JOIN topics t ON t.id=i.topic_id
        WHERE t.org_id=$1 AND t.job_role_id=$2 AND i.status IN ('active','reported') GROUP BY i.concept_id
    ) SELECT jsonb_build_object(
        'org',jsonb_build_object('name',o.name,'slug',o.slug),
        'readOnly',$3::boolean,'generationPaused',$4::boolean,'questionsPaused',$5::boolean,
        'role',jsonb_build_object('id',r.id,'name',r.name,'benchmark',r.benchmark,'onboardingDays',r.onboarding_days,
            'topicId',t.id,'topicStatus',t.status,
            'people',(SELECT count(*) FROM member_role_assignments a WHERE a.org_id=r.org_id AND a.job_role_id=r.id),
            'liveQuestions',coalesce((SELECT sum(n) FROM counts),0),
            'criticalQuestions',coalesce((SELECT sum(n) FROM counts JOIN concepts c ON c.id=counts.concept_id WHERE c.topic_id=t.id AND c.critical),0)),
        'documents',coalesce((SELECT jsonb_agg(jsonb_build_object(
            'id',s.id,'title',s.title,'kind',s.kind,'version',s.version,
            'createdAt',floor(extract(epoch FROM s.created_at)*1000)::bigint,'status',s.status,'error',s.error,
            'sizeBytes',s.size_bytes,'pageCount',s.page_count,'chars',length(s.body_text),'uploaderName',u.name,
            'unused',NOT EXISTS(SELECT FROM concepts c WHERE c.topic_id=t.id AND c.source_id=s.id)
                AND NOT EXISTS(SELECT FROM items i WHERE i.source_id=s.id AND i.status IN ('active','reported')))
            ORDER BY s.created_at DESC,s.id DESC)
            FROM sources s LEFT JOIN "user" u ON u.id=s.uploaded_by
            WHERE s.topic_id=t.id AND s.deleted_at IS NULL AND s.retired_at IS NULL),'[]'),
        'units',coalesce((SELECT jsonb_agg(jsonb_build_object('id',u.id,'name',u.name,'summary',u.summary,
            'concepts',coalesce((SELECT jsonb_agg(jsonb_build_object(
                'id',c.id,'name',c.name,'summary',c.summary,'critical',c.critical,'genStatus',c.gen_status,
                'genError',c.gen_error,'questionCount',coalesce(counts.n,0)) ORDER BY c."order",c.id)
                FROM concepts c LEFT JOIN counts ON counts.concept_id=c.id WHERE c.unit_id=u.id AND c.topic_id=t.id),'[]'))
            ORDER BY u."order",u.id) FROM units u WHERE u.topic_id=t.id),'[]'))
        FROM job_roles r JOIN organization o ON o.id=r.org_id JOIN topics t ON t.org_id=r.org_id AND t.job_role_id=r.id
        WHERE r.org_id=$1 AND r.id=$2 AND r.status='active'"#)
        .bind(org).bind(role).bind(read_only).bind(generation_paused()).bind(questions_paused())
        .scalar::<Value>().await?.ok_or_else(||error(404,"Role not found"))
}

pub async fn concept(access: &Portal, role: &str, id: &str, input: Value) -> Result<Value> {
    let field = |key: &str, max: usize| {
        input
            .get(key)
            .map(|v| {
                v.as_str()
                    .map(str::trim)
                    .filter(|s| {
                        !s.is_empty() && s.encode_utf16().count() <= max && !s.contains('\0')
                    })
                    .ok_or_else(|| error(400, "Invalid concept text"))
            })
            .transpose()
    };
    let name = field("name", 80)?;
    let summary = field("summary", 400)?;
    let critical = input
        .get("critical")
        .map(|v| {
            v.as_bool()
                .ok_or_else(|| error(400, "Invalid critical flag"))
        })
        .transpose()?;
    if name.is_none() && summary.is_none() && critical.is_none() {
        return Err(error(400, "Change at least one field"));
    }
    db::transaction(async |tx| {
        lock_admin(tx, access).await?;
        let n = tx
            .query("UPDATE concepts c SET name=coalesce($4,c.name),summary=coalesce($5,c.summary),critical=coalesce($6,c.critical)
            FROM topics t JOIN job_roles r ON r.id=t.job_role_id AND r.org_id=t.org_id
            WHERE t.org_id=$1 AND r.id=$2 AND r.status='active' AND c.id=$3 AND c.topic_id=t.id")
            .bind(&access.org_id)
            .bind(role)
            .bind(id)
            .bind(name)
            .bind(summary)
            .bind(critical)
            .update()
            .await?;
        if n != 1 {
            return Err(error(404, "Concept not found"));
        }
        Ok(json!({"ok":true}))
    })
    .await
}

async fn lock_topic(
    tx: &mut db::Transaction<'_>,
    access: &Portal,
    role: &str,
) -> Result<(String, String)> {
    lock_admin(tx, access).await?;
    tx.query("SELECT t.id,t.status FROM job_roles r JOIN topics t ON t.job_role_id=r.id AND t.org_id=r.org_id
        WHERE r.org_id=$1 AND r.id=$2 AND r.status='active' FOR UPDATE OF r,t")
        .bind(&access.org_id)
        .bind(role)
        .select_one_as()
        .await?
        .ok_or_else(|| error(404, "Role topic not found"))
}

pub async fn curriculum(access: &Portal, role: &str) -> Result<Value> {
    build(Some(access), role).await
}

pub(super) async fn retry_curriculum(topic_id: &str) -> Result<Value> {
    build(None, topic_id).await
}

async fn build(access: Option<&Portal>, id: &str) -> Result<Value> {
    if generation_paused() {
        return Err(error(
            503,
            "Company training generation is paused until an official model path exists.",
        ));
    }
    let (jobs, topic, owner, claim) = db::transaction(async |tx| {
        let (topic, owner) = if let Some(portal) = access {
            let (topic, _) = lock_topic(tx, portal, id).await?;
            (topic, portal.user.id.clone())
        } else {
            tx.query("SELECT t.id,m.user_id FROM topics t JOIN job_roles r ON r.org_id=t.org_id AND r.id=t.job_role_id
                JOIN member m ON m.organization_id=t.org_id AND 'owner'=ANY(string_to_array(m.role,','))
                WHERE t.id=$1 AND r.status='active' AND (t.status='failed' OR
                    (t.status='generating' AND (t.gen_started_at IS NULL OR t.gen_started_at<now()-interval '10 minutes')))
                ORDER BY m.created_at,m.id LIMIT 1 FOR UPDATE OF m,r,t")
                .bind(id)
                .select_one_as()
                .await?
                .ok_or_else(|| error(404, "Role topic not found"))?
        };
        let jobs = GENERATION.get().ok_or_else(|| error(503, "Building role training is paused for now. Your documents are kept, and existing training still works."))?;
        let usable = tx
            .query("SELECT bool_and(trim(body_text)<>'') FROM sources WHERE topic_id=$1 AND status<>'failed' AND retired_at IS NULL AND deleted_at IS NULL")
            .bind(&topic)
            .scalar::<Option<bool>>()
            .await?;
        if usable != Some(Some(true)) {
            return Err(error(
                422,
                "Add documents with extracted text before building the curriculum.",
            ));
        }
        let claim = tx
            .query("UPDATE topics SET status='generating',gen_started_at=now() WHERE id=$1
            AND (status IN ('draft','failed') OR (status='generating' AND (gen_started_at IS NULL OR gen_started_at<now()-interval '10 minutes')))
            RETURNING gen_started_at::text")
            .bind(&topic)
            .scalar::<String>()
            .await?
            .ok_or_else(|| error(409, STARTED))?;
        Ok((jobs, topic, owner, claim))
    })
    .await?;
    if let Err(failure) = jobs.enqueue_curriculum(&topic, &owner, &claim) {
        db::default_connection()?
            .query("UPDATE topics SET status='failed' WHERE id=$1 AND status='generating' AND gen_started_at=$2::text::timestamptz")
            .bind(&topic)
            .bind(claim)
            .update()
            .await?;
        return Err(failure);
    }
    Ok(json!({"topicId":topic}))
}

pub struct Document {
    pub title: String,
    pub text: String,
    pub bytes: Option<Vec<u8>>,
    pub pages: Option<i32>,
    pub filename: String,
}

pub fn extract_pdf(path: &Path) -> Result<(String, i32)> {
    let unreadable = || error(422, "This PDF could not be read");
    let mut child = Command::new("prlimit")
        .args([
            "--as=536870912",
            "--cpu=10",
            "--",
            "pdftotext",
            "-enc",
            "UTF-8",
        ])
        .arg(path)
        .arg("-")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env(
            "LD_LIBRARY_PATH",
            std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default(),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| error(503, "PDF extraction is unavailable"))?;
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or_else(unreadable)?
        .take(1024 * 1024)
        .read_to_end(&mut output);
    if read.is_err() || output.len() >= 1024 * 1024 {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| unreadable())?;
    if output.len() >= 1024 * 1024 {
        return Err(error(413, TOO_LONG));
    }
    if status.code() == Some(127) {
        return Err(error(503, "PDF extraction is unavailable"));
    }
    if !status.success() || read.is_err() {
        return Err(unreadable());
    }
    let text = String::from_utf8(output).map_err(|_| unreadable())?;
    let pages = text.matches('\x0c').count() as i32;
    Ok((text.trim().replace('\x0c', " "), pages))
}

struct Source {
    title: String,
    status: String,
    version: i32,
    key: Option<String>,
}

async fn live_source(tx: &mut db::Transaction<'_>, topic: &str, id: &str) -> Result<Source> {
    let (title, status, version, key) = tx
        .query(
            "SELECT title,status,version,r2_key FROM sources
        WHERE id=$1 AND topic_id=$2 AND deleted_at IS NULL AND retired_at IS NULL FOR UPDATE",
        )
        .bind(id)
        .bind(topic)
        .select_one_as()
        .await?
        .ok_or_else(|| error(404, "Document not found"))?;
    Ok(Source {
        title,
        status,
        version,
        key,
    })
}

async fn changeable(
    tx: &mut db::Transaction<'_>,
    topic: &str,
    state: &str,
    id: &str,
    old: &Source,
    replacing: bool,
) -> Result<()> {
    let paused = state == "ready" && generation_paused();
    if old.status == "failed" || (!paused && (!replacing || !questions_paused())) {
        return Ok(());
    }
    let used = tx
        .query("SELECT EXISTS(SELECT FROM concepts WHERE topic_id=$1 AND source_id=$2)
        OR EXISTS(SELECT FROM items WHERE source_id=$2 AND ($3 OR source_version=$4) AND status IN ('active','reported'))")
        .bind(topic)
        .bind(id)
        .bind(paused)
        .bind(old.version)
        .scalar::<bool>()
        .await?;
    if used != Some(false) || (paused && old.status != "ready") {
        return Err(error(503, if paused { PAUSED } else { REPLACE_PAUSED }));
    }
    Ok(())
}

pub(super) fn source_quote(quote: Option<&str>, text: &str) -> Option<String> {
    fn normalize(text: &str) -> (String, Vec<usize>) {
        let mut normalized = String::new();
        let mut positions = Vec::new();
        for (index, c) in text.char_indices() {
            let c = match c {
                '“' | '”' => '"',
                '‘' | '’' => '\'',
                c if c.is_whitespace() => {
                    if normalized.ends_with(' ') {
                        continue;
                    }
                    ' '
                }
                c => c,
            };
            normalized.extend(c.to_lowercase());
            positions.resize(normalized.len(), index);
        }
        positions.push(text.len());
        (normalized, positions)
    }
    let quote = quote?.trim();
    if quote.is_empty() {
        return None;
    }
    let needle = normalize(quote).0;
    let (haystack, positions) = normalize(text);
    let at = haystack.find(&needle)?;
    Some(text[positions[at]..positions[at + needle.len()]].to_owned())
}

async fn requeue(
    tx: &mut db::Transaction<'_>,
    concept: &str,
    source: &str,
    quote: Option<String>,
) -> Result<()> {
    tx.query("UPDATE concepts SET source_id=$2,source_quote=$3,misconceptions_json='[]',gen_status='pending',
        gen_started_at=NULL, gen_token=NULL, gen_error=NULL WHERE id=$1")
        .bind(concept)
        .bind(source)
        .bind(quote)
        .update()
        .await?;
    Ok(())
}

async fn retire_items(
    tx: &mut db::Transaction<'_>,
    topic: &str,
    id: &str,
    version: Option<i32>,
) -> Result<()> {
    tx.query("UPDATE items SET status='retired' WHERE topic_id=$1 AND source_id=$2 AND ($3::integer IS NULL OR source_version=$3)
        AND status IN ('active','reported')")
        .bind(topic)
        .bind(id)
        .bind(version)
        .update()
        .await?;
    Ok(())
}

fn storage_key(org: &str, role: &str, id: &str) -> String {
    format!("orgs/{org}/roles/{role}/sources/{id}.pdf")
}

async fn cleanup(
    storage: &impl DocumentStorage,
    org: &str,
    role: &str,
    id: &str,
    key: Option<&str>,
) {
    if let Some(key) = key
        && key == storage_key(org, role, id)
    {
        let _ = storage.delete(key).await;
    }
}

pub async fn upload(
    storage: &impl DocumentStorage,
    access: &Portal,
    role: &str,
    replaces: Option<&str>,
    mut doc: Document,
) -> Result<Value> {
    let org = &access.org_id;
    let chars = doc.text.encode_utf16().count();
    if chars > 60_000 {
        return Err(error(413, TOO_LONG));
    }
    if doc.text.contains('\0') {
        return Err(error(400, "Invalid text"));
    }
    if chars == 0 && replaces.is_some() {
        return Err(error(
            422,
            "This PDF has no text layer. Paste the text instead.",
        ));
    }
    let id = db::default_connection()?
        .query("SELECT uuidv7()::text FROM job_roles r JOIN topics t ON t.job_role_id=r.id AND t.org_id=r.org_id
            WHERE r.org_id=$1 AND r.id=$2 AND r.status='active'")
        .bind(org)
        .bind(role)
        .scalar::<String>()
        .await?
        .ok_or_else(|| error(404, "Role topic not found"))?;
    let size = doc.bytes.as_ref().map(|b| b.len() as i64);
    let key = if let Some(bytes) = doc.bytes.take() {
        let key = storage_key(org, role, &id);
        storage.put(&key, bytes).await?;
        Some(key)
    } else {
        None
    };
    let status = if chars == 0 { "failed" } else { "ready" };
    let result = db::transaction(async |tx| {
        let (topic, state) = lock_topic(tx, access, role).await?;
        let mut version = 1;
        let mut old_version = None;
        if let Some(target) = replaces {
            if state == "generating" {
                return Err(error(409, BUSY));
            }
            let old = live_source(tx, &topic, target).await?;
            changeable(tx, &topic, &state, target, &old, true).await?;
            if doc.title.is_empty() {
                doc.title = old.title
            }
            old_version = Some(old.version);
            version = old
                .version
                .checked_add(i32::from(old.status != "failed"))
                .ok_or_else(|| error(409, "Document version limit reached"))?;
            tx.query("UPDATE sources SET deleted_at=CASE WHEN status='failed' THEN now() END,
                retired_at=CASE WHEN status<>'failed' THEN now() END WHERE id=$1").bind(target).update().await?;
        } else if !matches!(state.as_str(), "draft" | "failed") {
            return Err(error(409, STARTED));
        }
        if doc.title.is_empty() {
            if key.is_none() {
                return Err(error(400, "Give the document a title"));
            }
            let name = &doc.filename;
            let name = if name.to_ascii_lowercase().ends_with(".pdf") {
                &name[..name.len() - 4]
            } else {
                name
            };
            doc.title = name.trim().chars().take(200).collect();
            if doc.title.is_empty() {
                doc.title = "Untitled document".into()
            }
        }
        tx.query("INSERT INTO sources(id,topic_id,kind,title,body_text,r2_key,size_bytes,page_count,version,uploaded_by,status,error)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
            .bind(&id)
            .bind(&topic)
            .bind(if key.is_some() { "pdf" } else { "text" })
            .bind(&doc.title)
            .bind(&doc.text)
            .bind(key.as_deref())
            .bind(size)
            .bind(doc.pages)
            .bind(version)
            .bind(&access.user.id)
            .bind(status)
            .bind((chars == 0).then_some("No selectable text found. This looks like a scan."))
            .insert()
            .await?;
        if let Some(target) = replaces {
            retire_items(tx, &topic, target, old_version).await?;
            for (concept, quote) in tx
                .query("SELECT id,source_quote FROM concepts WHERE topic_id=$1 AND source_id=$2 FOR UPDATE")
                .bind(&topic)
                .bind(target)
                .select_as::<(String, Option<String>)>()
                .await?
            {
                requeue(tx, &concept, &id, source_quote(quote.as_deref(), &doc.text)).await?;
            }
        }
        Ok((topic, version))
    })
    .await;
    let (topic, version) = match result {
        Ok(result) => result,
        Err(failure) => {
            cleanup(storage, org, role, &id, key.as_deref()).await;
            return Err(failure);
        }
    };
    if replaces.is_some() {
        enqueue_questions(&topic)
    }
    Ok(
        json!({"sourceId":id,"topicId":topic,"r2Key":key,"chars":chars,"version":version,"status":status}),
    )
}

#[derive(PartialEq, Eq)]
pub enum Operation {
    Preview,
    Retire,
    Remove,
}

pub async fn document(
    storage: &impl DocumentStorage,
    access: &Portal,
    role: &str,
    id: &str,
    action: Operation,
) -> Result<Value> {
    let mut removed = None;
    let mut queued = None;
    let value=db::transaction(async |tx| {
        let (topic,state)=lock_topic(tx,access,role).await?;
        if action==Operation::Retire && state=="generating" {return Err(error(409,BUSY))}
        let old=live_source(tx,&topic,id).await?;
        if action==Operation::Remove {
            if old.status!="failed"{return Err(error(404,"Document not found"))}
            tx.query("UPDATE sources SET deleted_at=now() WHERE id=$1").bind(id).update().await?;
            removed=old.key;
            return Ok(json!({"ok":true}))
        }
        if action==Operation::Retire {changeable(tx,&topic,&state,id,&old,false).await?}
        let others=tx.query("SELECT id,title,version,body_text,status FROM sources WHERE topic_id=$1 AND id<>$2
            AND deleted_at IS NULL AND retired_at IS NULL AND status<>'failed' ORDER BY created_at,id FOR UPDATE")
            .bind(&topic).bind(id).select_as::<(String,String,i32,String,String)>().await?;
        let cited=tx.query(r#"SELECT id,name,source_quote FROM concepts WHERE topic_id=$1 AND source_id=$2 ORDER BY "order",id FOR UPDATE"#)
            .bind(&topic).bind(id).select_as::<(String,String,Option<String>)>().await?;
        let mut also_in=Vec::new();
        for (concept,name,quote) in &cited {
            for (alternate,title,version,text,_) in &others {
                if let Some(matched)=source_quote(quote.as_deref(),text) {
                    if action==Operation::Retire {
                        if questions_paused(){return Err(error(503,RETIRE_PAUSED))}
                        requeue(tx,concept,alternate,Some(matched)).await?;
                    }
                    also_in.push(json!({"concept":name,"document":format!("{title} v{version}")}));
                    break
                }
            }
        }
        if action==Operation::Preview {
            let questions=tx.query("SELECT count(*) FROM items WHERE topic_id=$1 AND source_id=$2 AND status IN ('active','reported')")
                .bind(&topic).bind(id).scalar::<i64>().await?;
            return Ok(json!({"questions":questions,"alsoIn":also_in,"orphaned":cited.len()-also_in.len()}))
        }
        if !others.iter().any(|o|o.4=="ready"){
            return Err(error(409,"Keep at least one readable document. Use Replace to change the last document."))
        }
        tx.query("UPDATE sources SET retired_at=now() WHERE id=$1").bind(id).update().await?;
        retire_items(tx,&topic,id,None).await?;
        tx.query("UPDATE concepts SET gen_status='failed',gen_error='The document behind this concept was retired',
            gen_started_at=NULL,gen_token=NULL WHERE topic_id=$1 AND source_id=$2").bind(&topic).bind(id).update().await?;
        if !also_in.is_empty(){queued=Some(topic)}
        Ok(json!({"ok":true}))
    }).await?;
    cleanup(storage, &access.org_id, role, id, removed.as_deref()).await;
    if let Some(topic) = queued {
        enqueue_questions(&topic)
    }
    Ok(value)
}
