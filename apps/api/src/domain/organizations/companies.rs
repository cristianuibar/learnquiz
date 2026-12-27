use super::{
    Portal, accessible_accent, error, logo_url,
    roles::{generation_paused, questions_paused},
};
use crate::auth::Session;
use crate::domain::media::storage;
use laravel::{Result, db};
use serde_json::{Value, json};

fn string<'a>(input: &'a Value, key: &str) -> Result<&'a str> {
    input[key]
        .as_str()
        .filter(|v| !v.is_empty() && !v.contains('\0'))
        .ok_or_else(|| error(400, &format!("Invalid {key}")))
}

fn name<'a>(input: &'a Value, key: &str, kind: &str) -> Result<&'a str> {
    let value = input[key].as_str().unwrap_or_default().trim();
    match value.encode_utf16().count() {
        0 => Err(error(400, &format!("Enter a {kind} name"))),
        1 => Err(error(
            400,
            &format!("Use at least 2 characters for the {kind} name"),
        )),
        2..=80 if !value.contains('\0') => Ok(value),
        _ => Err(error(
            400,
            &format!("Use at most 80 characters for the {kind} name"),
        )),
    }
}

pub(super) async fn lock_admin(tx: &mut db::Transaction<'_>, portal: &Portal) -> Result<bool> {
    let role = tx
        .query(
            "SELECT m.role FROM organization o JOIN member m ON m.organization_id=o.id
        WHERE o.id=$1 AND m.user_id=$2 AND string_to_array(m.role, ',') && ARRAY['owner','admin']
        FOR UPDATE OF o,m",
        )
        .bind(&portal.org_id)
        .bind(&portal.user.id)
        .scalar::<String>()
        .await?
        .ok_or_else(|| error(403, "Only company admins can do this"))?;
    Ok(role.split(',').any(|r| r == "owner"))
}

async fn activate(tx: &mut db::Transaction<'_>, session: &Session, org: &str) -> Result<()> {
    let changed = tx
        .query(
            "UPDATE session SET active_organization_id=$1, updated_at=now()
        WHERE id=$2 AND user_id=$3 AND expires_at>now()",
        )
        .bind(org)
        .bind(&session.id)
        .bind(&session.user.id)
        .update()
        .await?;
    if changed != 1 {
        return Err(error(401, "Sign in first"));
    }
    Ok(())
}

pub async fn create(session: Session, input: Value) -> Result<Value> {
    let company = name(&input, "name", "company")?;
    let role = name(&input, "roleName", "role")?;
    db::transaction(async |tx| {
        let slug=tx.query("SELECT coalesce(nullif(left(trim(both '-' FROM
            regexp_replace(normalize(lower($1), NFKD) COLLATE \"C\", '[^a-z0-9]+','-','g')),40),''),'company')")
            .bind(company).scalar::<String>().await?.ok_or_else(|| laravel::abort(500))?;
        let (org,slug)=tx.query("INSERT INTO organization(name,slug)
            VALUES ($1,CASE WHEN $2='new' OR EXISTS (SELECT 1 FROM organization WHERE slug=$2)
                THEN $2||'-'||right(uuidv7()::text,4) ELSE $2 END)
            ON CONFLICT DO NOTHING RETURNING id,slug")
            .bind(company).bind(slug).select_one_as::<(String,String)>().await?
            .ok_or_else(|| error(409,"This company address is taken"))?;
        tx.query("INSERT INTO member(organization_id,user_id,role) VALUES($1,$2,'owner')")
            .bind(&org).bind(&session.user.id).insert().await?;
        insert_role(tx,&org,role,0.85,30).await?;
        activate(tx,&session,&org).await?;
        Ok(json!({"slug":slug}))
    }).await
}

pub async fn rename(portal: Portal, input: Value) -> Result<Value> {
    let company = name(&input, "name", "company")?;
    db::transaction(async |tx| {
        lock_admin(tx, &portal).await?;
        tx.query("UPDATE organization SET name=$2 WHERE id=$1")
            .bind(&portal.org_id)
            .bind(company)
            .update()
            .await?;
        tx.query("UPDATE org_settings SET company_name=$2 WHERE org_id=$1")
            .bind(&portal.org_id)
            .bind(company)
            .update()
            .await?;
        Ok(json!({"name":company}))
    })
    .await
}

pub async fn delete_company(portal: Portal) -> Result<Value> {
    let org = &portal.org_id;
    let logo = db::transaction(async |tx| {
        if !lock_admin(tx, &portal).await? {
            return Err(error(403, "Only an owner can delete a company"));
        }
        let in_use = tx
            .query(
                "SELECT EXISTS (SELECT 1 FROM topics t WHERE t.org_id=$1 AND
            (t.status<>'draft' OR EXISTS (SELECT 1 FROM sources WHERE topic_id=t.id)
             OR EXISTS (SELECT 1 FROM units WHERE topic_id=t.id)
             OR EXISTS (SELECT 1 FROM sessions WHERE topic_id=t.id)
             OR EXISTS (SELECT 1 FROM placements WHERE topic_id=t.id)
             OR EXISTS (SELECT 1 FROM learner_topic WHERE topic_id=t.id)))",
            )
            .bind(org)
            .scalar::<bool>()
            .await?;
        if in_use != Some(false) {
            return Err(error(409, "This company still has training data"));
        }
        let logo = tx
            .query("SELECT logo_key FROM org_settings WHERE org_id=$1 AND logo_key IS NOT NULL")
            .bind(org)
            .scalar::<String>()
            .await?;
        tx.query("DELETE FROM invitation WHERE organization_id=$1")
            .bind(org)
            .delete()
            .await?;
        tx.query("DELETE FROM member WHERE organization_id=$1")
            .bind(org)
            .delete()
            .await?;
        tx.query("DELETE FROM topics WHERE org_id=$1")
            .bind(org)
            .delete()
            .await?;
        tx.query("DELETE FROM job_roles WHERE org_id=$1")
            .bind(org)
            .delete()
            .await?;
        tx.query("DELETE FROM organization WHERE id=$1")
            .bind(org)
            .delete()
            .await?;
        Ok(logo)
    })
    .await?;
    delete_logo(org, logo.as_deref()).await;
    Ok(json!({"ok":true}))
}

async fn insert_role(
    tx: &mut db::Transaction<'_>,
    org: &str,
    role: &str,
    benchmark: f64,
    days: i32,
) -> Result<String> {
    tx.query("WITH role AS (INSERT INTO job_roles(org_id,name,benchmark,onboarding_days)
        VALUES($1,$2,$3,$4) RETURNING id)
        INSERT INTO topics(org_id,job_role_id,title,status) SELECT $1,id,$2,'draft' FROM role RETURNING job_role_id")
        .bind(org).bind(role).bind(benchmark).bind(days).scalar::<String>().await?.ok_or_else(||laravel::abort(500))
}

pub async fn save_role(portal: Portal, id: Option<String>, input: Value) -> Result<Value> {
    let role = name(&input, "name", "role")?;
    let benchmark = input
        .get("benchmark")
        .map_or(Some(85), Value::as_i64)
        .filter(|n| (50..=100).contains(n))
        .ok_or_else(|| error(400, "Enter a whole percentage from 50 to 100"))?
        as f64
        / 100.;
    let days = match input.get("onboardingDays").map_or(Some(30), Value::as_i64) {
        Some(n @ 1..=365) => n as i32,
        Some(..=0) => return Err(error(400, "Use at least 1 day for the onboarding period")),
        Some(_) => return Err(error(400, "Use at most 365 days for the onboarding period")),
        None => return Err(error(400, "Use whole days for the onboarding period")),
    };
    let org = &portal.org_id;
    db::transaction(async |tx| {
        lock_admin(tx,&portal).await?;
        if let Some(id) = &id {
            tx.query("SELECT id FROM job_roles WHERE org_id=$1 AND id=$2 AND status='active' FOR UPDATE")
                .bind(org).bind(id).scalar::<String>().await?.ok_or_else(||error(404,"Role not found"))?;
        }
        let duplicate=tx.query("SELECT EXISTS (SELECT 1 FROM job_roles WHERE org_id=$1 AND status='active'
             AND lower(trim(name))=lower($2) AND id IS DISTINCT FROM $3)")
            .bind(org).bind(role).bind(id.as_deref()).scalar::<bool>().await?;
        if duplicate==Some(true) {return Err(error(409,"A role with this name already exists"));}
        let id=if let Some(id)=id {
            tx.query("UPDATE job_roles SET name=$3,benchmark=$4,onboarding_days=$5 WHERE org_id=$1 AND id=$2 AND status='active'")
                .bind(org).bind(&id).bind(role).bind(benchmark).bind(days).update().await?;
            tx.query("UPDATE topics SET title=$3 WHERE org_id=$1 AND job_role_id=$2")
                .bind(org).bind(&id).bind(role).update().await?;
            id
        } else { insert_role(tx,org,role,benchmark,days).await? };
        Ok(json!({"id":id}))
    }).await
}

pub async fn members(portal: &Portal) -> Result<Value> {
    let members=db::default_connection()?.query(r#"SELECT jsonb_build_object('id',m.id,'userId',m.user_id,
        'role',m.role,'email',u.email,'name',u.name,'jobRoleId',a.job_role_id,
        'assignedAt',floor(extract(epoch FROM a.assigned_at)*1000)::bigint)
        FROM member m JOIN "user" u ON u.id=m.user_id LEFT JOIN member_role_assignments a
        ON a.user_id=m.user_id AND a.org_id=m.organization_id WHERE m.organization_id=$1 ORDER BY m.created_at,m.id"#)
        .bind(&portal.org_id).select_as::<(Value,)>().await?;
    Ok(
        json!({"members":members.into_iter().map(|(m,)|m).collect::<Vec<_>>(),"readOnly":portal.read_only}),
    )
}

pub async fn change_member(portal: Portal, user: String, input: Option<Value>) -> Result<Value> {
    let org = &portal.org_id;
    db::transaction(async |tx| {
        let owner=lock_admin(tx,&portal).await?;
        let role=tx.query("SELECT role FROM member WHERE organization_id=$1 AND user_id=$2 FOR UPDATE")
            .bind(org).bind(&user).scalar::<String>().await?.ok_or_else(||error(404,"Member not found"))?;
        if role.split(',').any(|r|r=="owner") || (!owner && (input.is_some() || role!="member")) {
            return Err(error(403,"You cannot change this membership"));
        }
        if let Some(input)=input {
            let role=string(&input,"role")?;
            if !matches!(role,"member"|"admin"){return Err(error(400,"Invalid membership role"));}
            tx.query("UPDATE member SET role=$3 WHERE organization_id=$1 AND user_id=$2")
                .bind(org).bind(&user).bind(role).update().await?;
        } else {
            tx.query("DELETE FROM member WHERE organization_id=$1 AND user_id=$2").bind(org).bind(&user).delete().await?;
            tx.query("UPDATE session SET active_organization_id=NULL,updated_at=now() WHERE active_organization_id=$1 AND user_id=$2")
                .bind(org).bind(&user).update().await?;
        }
        Ok(json!({"ok":true}))
    }).await
}

pub async fn assignment(portal: Portal, user: String, input: Option<Value>) -> Result<Value> {
    let org = &portal.org_id;
    db::transaction(async |tx| {
        lock_admin(tx,&portal).await?;
        tx.query("SELECT id FROM member WHERE organization_id=$1 AND user_id=$2 FOR UPDATE")
            .bind(org).bind(&user).scalar::<String>().await?.ok_or_else(||error(404,"Member not found"))?;
        if let Some(input)=input {
            let role=string(&input,"jobRoleId")?;
            let count=tx.query("INSERT INTO member_role_assignments(org_id,user_id,job_role_id,assigned_at)
                SELECT org_id,$2,id,now() FROM job_roles WHERE org_id=$1 AND id=$3 AND status='active'
                ON CONFLICT (org_id,user_id) DO UPDATE SET job_role_id=excluded.job_role_id,
                assigned_at=CASE WHEN member_role_assignments.job_role_id=$3 THEN member_role_assignments.assigned_at ELSE now() END,
                proficient_at=CASE WHEN member_role_assignments.job_role_id=$3 THEN member_role_assignments.proficient_at END")
                .bind(org).bind(&user).bind(role).update().await?;
            if count!=1 {return Err(error(400,"Pick a job role of this company"));}
        } else {
            tx.query("DELETE FROM member_role_assignments WHERE org_id=$1 AND user_id=$2").bind(org).bind(&user).delete().await?;
        }
        Ok(json!({"ok":true}))
    }).await
}

pub async fn invite(portal: Portal, input: Value) -> Result<Value> {
    let org = &portal.org_id;
    let email = string(&input, "email")?.trim().to_lowercase();
    let name = string(&input, "inviteeName")?.trim();
    let job = string(&input, "jobRoleId")?;
    if name.is_empty()
        || name.chars().count() > 255
        || email.len() > 254
        || email.contains(['<', '>'])
        || !email_address::EmailAddress::is_valid(&email)
    {
        return Err(error(400, "Enter a valid name and email"));
    }
    db::transaction(async |tx| {
        let owner=lock_admin(tx,&portal).await?;
        let role=input.get("role").map_or(Some("member"),Value::as_str);
        let role=match role {
            Some("member")=>"member",
            Some("admin") if owner=>"admin",
            _=>return Err(error(403,"You cannot invite this membership role")),
        };
        if tx.query(r#"SELECT EXISTS(SELECT 1 FROM invitation WHERE organization_id=$1 AND lower(email)=$2
            AND status='pending' AND expires_at>now()) OR EXISTS(SELECT 1 FROM member m JOIN "user" u ON u.id=m.user_id
            WHERE m.organization_id=$1 AND lower(u.email)=$2)"#).bind(org).bind(&email).scalar::<bool>().await?==Some(true) {
            return Err(error(409,"This person is already a member or invited"));
        }
        tx.query("INSERT INTO invitation(organization_id,email,role,expires_at,inviter_id,job_role_id,invitee_name)
            SELECT org_id,$2,$3,now()+interval '7 days',$4,id,$5 FROM job_roles WHERE org_id=$1 AND id=$6 AND status='active'
            RETURNING jsonb_build_object('id',id,'organizationId',organization_id,'email',email,'role',role,'status',status,
            'expiresAt',floor(extract(epoch FROM expires_at)*1000)::bigint,'jobRoleId',job_role_id,'inviteeName',invitee_name)")
            .bind(org).bind(&email).bind(role).bind(&portal.user.id).bind(name).bind(job)
            .scalar::<Value>().await?.ok_or_else(||error(400,"Pick a job role of this company"))
    }).await
}

pub async fn revoke(portal: Portal, id: String) -> Result<Value> {
    db::transaction(async |tx| {
        lock_admin(tx,&portal).await?;
        let count=tx.query("UPDATE invitation SET status='canceled' WHERE organization_id=$1 AND id=$2 AND status='pending'")
            .bind(&portal.org_id).bind(id).update().await?;
        if count!=1 {return Err(error(404,"Invitation not found"));}
        Ok(json!({"ok":true}))
    }).await
}

pub async fn accept(session: Session, id: String) -> Result<Value> {
    let user = &session.user;
    db::transaction(async |tx| {
        let org=tx.query("SELECT o.id FROM organization o JOIN invitation i ON o.id=i.organization_id WHERE i.id=$1 FOR UPDATE OF o")
            .bind(&id).scalar::<String>().await?.ok_or_else(||error(404,"Invitation not found"))?;
        let (email,role,job)=tx.query("UPDATE invitation i SET status='accepted' FROM job_roles r
            WHERE i.id=$1 AND i.organization_id=$2 AND i.status='pending' AND i.expires_at>clock_timestamp()
            AND r.org_id=i.organization_id AND r.id=i.job_role_id AND r.status='active'
            RETURNING i.email,coalesce(i.role,'member'),i.job_role_id").bind(&id).bind(&org)
            .select_one_as::<(String,String,String)>().await?.ok_or_else(||error(409,"Invitation is no longer available"))?;
        if email.to_lowercase()!=user.email.to_lowercase() || !matches!(role.as_str(),"member"|"admin") {
            return Err(error(403,"This invitation is for another account"));
        }
        let member=tx.query("INSERT INTO member(organization_id,user_id,role) VALUES($1,$2,$3)
            ON CONFLICT DO NOTHING RETURNING jsonb_build_object('id',id,'organizationId',organization_id,'userId',user_id,'role',role)")
            .bind(&org).bind(&user.id).bind(role).scalar::<Value>().await?.ok_or_else(||error(409,"Already a member"))?;
        tx.query("INSERT INTO member_role_assignments(org_id,user_id,job_role_id,assigned_at) VALUES($1,$2,$3,now())")
            .bind(&org).bind(&user.id).bind(job).insert().await?;
        activate(tx,&session,&org).await?;
        Ok(json!({"invitation":{"id":id,"organizationId":org,"status":"accepted"},"member":member}))
    }).await
}

async fn delete_logo(org: &str, key: Option<&str>) {
    if let Some(key) = key
        && key
            .strip_prefix(&format!("org-logos/{org}/"))
            .is_some_and(|name| !name.is_empty() && !name.contains('/'))
    {
        let _ = storage::delete(key).await;
    }
}

pub async fn settings(portal: Portal) -> Result<Value> {
    let (mut value,key)=db::default_connection()?.query(
        "SELECT jsonb_build_object('name',coalesce(s.company_name,o.name),'slug',o.slug,
          'timezone',coalesce(s.timezone,'UTC'),'workingHours',coalesce(s.working_hours_json,
          '{\"days\":[1,2,3,4,5],\"start\":\"09:00\",\"end\":\"17:00\"}'::jsonb),'accent',s.accent),s.logo_key
          FROM organization o LEFT JOIN org_settings s ON s.org_id=o.id WHERE o.id=$1")
        .bind(&portal.org_id).select_one_as::<(Value,Option<String>)>().await?.ok_or_else(||error(404,"Company not found"))?;
    let url = logo_url(&portal.org_id, key.as_deref());
    value["hasLogo"] = json!(url.is_some());
    value["logoUrl"] = json!(url);
    value["readOnly"] = json!(portal.read_only);
    Ok(value)
}

fn time(hours: &Value, key: &str) -> Result<String> {
    let time = string(hours, key)?;
    if !matches!(
        time.as_bytes(),
        [b'0'..=b'1', b'0'..=b'9', b':', b'0'..=b'5', b'0'..=b'9']
            | [b'2', b'0'..=b'3', b':', b'0'..=b'5', b'0'..=b'9']
    ) {
        return Err(error(400, "Choose a valid time"));
    }
    Ok(time.to_owned())
}

pub async fn save_settings(
    portal: Portal,
    input: Value,
    logo: Option<laravel::http::UploadedFile>,
) -> Result<Value> {
    let org = &portal.org_id;
    let company = name(&input, "name", "company")?;
    let zone = string(&input, "timezone")?.trim();
    let hours = &input["workingHours"];
    let mut weekdays = std::collections::HashSet::new();
    if !hours["days"].as_array().is_some_and(|days| {
        !days.is_empty()
            && days.iter().all(|day| {
                day.as_u64()
                    .is_some_and(|d| (1..=7).contains(&d) && weekdays.insert(d))
            })
    }) {
        return Err(error(400, "Choose each working day once"));
    }
    let start = time(hours, "start")?;
    let end = time(hours, "end")?;
    if start >= end {
        return Err(error(400, "Working hours must end after they start"));
    }
    let hours = json!({"start":start,"end":end,"days":hours["days"]});
    let accent = match &input["accent"] {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) if accessible_accent(s) => Some(s.as_str()),
        _ => return Err(error(400, "Choose an accessible accent colour")),
    };
    if zone.len() > 100
        || db::default_connection()?
            .query("SELECT EXISTS(SELECT 1 FROM pg_timezone_names WHERE lower(name)=lower($1))")
            .bind(zone)
            .scalar::<bool>()
            .await?
            != Some(true)
    {
        return Err(error(400, "Choose a valid timezone, such as Europe/London"));
    }
    let remove = input["removeLogo"] == true || input["removeLogo"] == "on";
    let key = if let Some(file) = logo.filter(|f| f.size() > 0) {
        if file.size() > 2 * 1024 * 1024 {
            return Err(error(400, "Logo must be 2 MB or smaller"));
        }
        let content_type = file
            .content_type()
            .filter(|kind| {
                matches!(*kind, "image/png" | "image/jpeg" | "image/webp")
                    && Some(*kind) == file.client_content_type()
            })
            .ok_or_else(|| error(400, "Upload a PNG, JPEG or WebP logo"))?;
        let id = db::query!("SELECT uuidv7()::text")
            .scalar::<String>()
            .await?
            .ok_or_else(|| laravel::abort(500))?;
        let key = format!("org-logos/{org}/{id}");
        storage::put(&key, file.bytes().await?, content_type).await?;
        Some(key)
    } else {
        None
    };
    let saved=db::transaction(async |tx| {
        lock_admin(tx,&portal).await?;
        let old=tx.query("SELECT logo_key FROM org_settings WHERE org_id=$1 AND logo_key IS NOT NULL")
            .bind(org).scalar::<String>().await?;
        let next=key.as_ref().or_else(||old.as_ref().filter(|_|!remove));
        tx.query("INSERT INTO org_settings(org_id,company_name,timezone,working_hours_json,accent,logo_key)
            VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(org_id) DO UPDATE SET company_name=$2,timezone=$3,
            working_hours_json=$4,accent=$5,logo_key=$6")
            .bind(org).bind(company).bind(zone).bind(&hours).bind(accent).bind(next.map(String::as_str)).insert().await?;
        tx.query("UPDATE organization SET name=$2 WHERE id=$1").bind(org).bind(company).update().await?;
        Ok(old.filter(|_|remove||key.is_some()))
    }).await;
    let cleanup = match &saved {
        Ok(old) => old,
        Err(_) => &key,
    };
    delete_logo(org, cleanup.as_deref()).await;
    saved?;
    Ok(Value::Null)
}

async fn header(portal: &Portal) -> Result<Value> {
    db::default_connection()?
        .query(
            "SELECT jsonb_build_object('name',name,'slug',slug,'readOnly',$2::boolean)
        FROM organization WHERE id=$1",
        )
        .bind(&portal.org_id)
        .bind(portal.read_only)
        .scalar::<Value>()
        .await?
        .ok_or_else(|| error(404, "Company not found"))
}

async fn roles_of(org: &str, summary: bool, list: bool) -> Result<Value> {
    let rows=db::default_connection()?.query(
        "SELECT jsonb_build_object('id',r.id,'name',r.name,'benchmark',r.benchmark,'onboardingDays',r.onboarding_days,
            'topicId',t.id,'topicStatus',t.status,'failedDocuments',d.failed)
        || CASE WHEN $2 THEN jsonb_build_object(
            CASE WHEN $3 THEN 'peopleCount' ELSE 'people' END,
            (SELECT count(*) FROM member_role_assignments WHERE org_id=r.org_id AND job_role_id=r.id),
            CASE WHEN $3 THEN 'documentCount' ELSE 'documents' END,d.total,
            'conceptsReady',c.ready,'conceptsTotal',c.total,'failedConcepts',c.failed,
            'pausedConcepts',CASE WHEN $4 THEN c.busy ELSE 0 END,
            'preparing',NOT $5 AND (t.status='generating' OR (NOT $4 AND c.busy>0))) ELSE '{}'::jsonb END
        FROM job_roles r JOIN topics t ON t.job_role_id=r.id AND t.org_id=r.org_id
        CROSS JOIN LATERAL (SELECT count(*) total,count(*) FILTER (WHERE status='failed') failed
            FROM sources WHERE topic_id=t.id AND retired_at IS NULL AND deleted_at IS NULL) d
        CROSS JOIN LATERAL (SELECT count(*) total,count(*) FILTER (WHERE gen_status='failed') failed,
            count(*) FILTER (WHERE gen_status='ready') ready,count(*) FILTER (WHERE gen_status IN ('pending','generating')) busy
            FROM concepts c LEFT JOIN sources s ON s.id=c.source_id WHERE c.topic_id=t.id AND s.retired_at IS NULL) c
        WHERE r.org_id=$1 AND r.status='active' ORDER BY r.created_at,r.id")
        .bind(org).bind(summary).bind(list).bind(questions_paused()).bind(generation_paused()).select_as::<(Value,)>().await?;
    Ok(Value::Array(rows.into_iter().map(|(row,)| row).collect()))
}

pub async fn list_roles(portal: Portal) -> Result<Value> {
    let mut value = header(&portal).await?;
    value["questionsPaused"] = json!(questions_paused());
    value["roles"] = roles_of(&portal.org_id, true, true).await?;
    Ok(value)
}

async fn training(portal: &Portal, people_view: bool) -> Result<Vec<Value>> {
    let rows=db::default_connection()?.query(r#"
        WITH people AS (
        SELECT a.proficient_at, a.user_id, NULL::timestamptz AS invited_at,
            jsonb_build_object('kind','member','userId',a.user_id,'name',u.name,'email',u.email,
            'jobRole',r.name,'onboardingDays',r.onboarding_days,'benchmark',floor(r.benchmark*100+0.5),
            'day',least(r.onboarding_days,1+floor(extract(epoch FROM now()-a.assigned_at)/86400)),
            'status',CASE WHEN a.proficient_at IS NOT NULL OR p.qualified THEN 'proficient' ELSE 'active' END,
            'proficientInDays',CASE WHEN a.proficient_at BETWEEN a.assigned_at AND now() THEN
                ceil(extract(epoch FROM a.proficient_at-a.assigned_at)/86400)::bigint END,
            'mastery',coalesce(floor(p.mastery*100+0.5),0),
            'lastActiveAt',(SELECT floor(extract(epoch FROM max(s.started_at))*1000)::bigint FROM sessions s
                JOIN topics x ON x.id=s.topic_id JOIN job_roles j ON j.id=x.job_role_id AND j.org_id=x.org_id
                WHERE s.learner_id=a.user_id AND x.org_id=a.org_id),
            'openCriticalErrors',(SELECT count(DISTINCT e.item_id) FROM attempts e
                JOIN concepts c ON c.id=e.concept_id AND c.critical LEFT JOIN sources s ON s.id=c.source_id
                WHERE e.learner_id=a.user_id AND c.topic_id=t.id AND s.retired_at IS NULL
                AND NOT e.correct AND e.confidence='sure' AND e.at<=now()
                AND NOT EXISTS(SELECT 1 FROM attempts x WHERE x.learner_id=e.learner_id AND x.item_id=e.item_id
                    AND x.correct AND x.at<=now() AND (x.at,x.id)>(e.at,e.id)))) AS person
        FROM member_role_assignments a JOIN "user" u ON u.id=a.user_id
        JOIN job_roles r ON r.id=a.job_role_id AND r.org_id=a.org_id AND r.status='active'
        LEFT JOIN topics t ON t.job_role_id=r.id AND t.org_id=r.org_id AND t.status='ready'
        CROSS JOIN LATERAL (SELECT avg(coalesce(l.p_known,0))>=r.benchmark
              AND bool_and(NOT c.critical OR coalesce(l.p_known,0)>=r.benchmark) AS qualified,
              avg(coalesce(l.p_known,0)) FILTER (WHERE a.proficient_at IS NULL OR s.created_at IS NULL
                OR s.created_at<=a.proficient_at) AS mastery
            FROM concepts c LEFT JOIN sources s ON s.id=c.source_id AND s.topic_id=c.topic_id
            LEFT JOIN learner_concept l ON l.concept_id=c.id AND l.learner_id=a.user_id
            WHERE c.topic_id=t.id AND s.retired_at IS NULL) p
        WHERE a.org_id=$1
        UNION ALL
        SELECT NULL,NULL,i.created_at,jsonb_build_object('kind','invite','invitationId',i.id,
            'name',i.invitee_name,'email',i.email,'jobRole',r.name,'jobRoleId',i.job_role_id,
            'status',CASE WHEN i.expires_at<now() THEN 'expired' ELSE 'invited' END,
            'invitedAt',floor(extract(epoch FROM i.created_at)*1000)::bigint,
            'expiresAt',floor(extract(epoch FROM i.expires_at)*1000)::bigint)
        FROM invitation i LEFT JOIN job_roles r ON r.id=i.job_role_id AND r.org_id=i.organization_id
        WHERE $2 AND i.organization_id=$1 AND i.status='pending')
        SELECT person FROM people ORDER BY
            CASE WHEN $3 THEN (person->>'name') COLLATE "en-x-icu" END,
            proficient_at NULLS LAST,user_id,invited_at DESC"#)
        .bind(&portal.org_id).bind(people_view && !portal.read_only).bind(people_view).select_as::<(Value,)>().await?;
    Ok(rows.into_iter().map(|(row,)| row).collect())
}

pub async fn people(portal: Portal) -> Result<Value> {
    let org = &portal.org_id;
    let mut value = header(&portal).await?;
    value["people"] = Value::Array(training(&portal, true).await?);
    value["roles"] = roles_of(org, false, false).await?;
    value["id"] = json!(org);
    value["baseUrl"] = json!(laravel::config().app.url);
    Ok(value)
}

pub async fn overview(portal: Portal) -> Result<Value> {
    let org = &portal.org_id;
    let mut value = header(&portal).await?;
    let training = training(&portal, false).await?;
    let proficient: Vec<_> = training
        .iter()
        .filter(|p| p["status"] == "proficient")
        .collect();
    let days: Vec<_> = proficient
        .iter()
        .filter_map(|p| p["proficientInDays"].as_u64())
        .collect();
    let (invited,errors,latest)=db::default_connection()?.query("SELECT
        (SELECT count(*) FROM invitation WHERE organization_id=$1 AND status='pending' AND expires_at>now()),
        count(*),(array_agg(e.learner_id ORDER BY e.at DESC,e.id DESC))[1]
        FROM attempts e JOIN concepts c ON c.id=e.concept_id AND c.critical
        JOIN topics t ON t.id=c.topic_id AND t.status='ready'
        JOIN member_role_assignments a ON a.job_role_id=t.job_role_id AND t.org_id=a.org_id AND a.user_id=e.learner_id
        WHERE a.org_id=$1 AND NOT e.correct AND e.at>now()-interval '7 days' AND e.at<=now()")
        .bind(org).select_one_as::<(i64,i64,Option<String>)>().await?.ok_or_else(||laravel::abort(500))?;
    let next=db::default_connection()?.query("SELECT count(*) OVER (),
        jsonb_build_object('documentTitle',s.title,'roleId',r.id,'topicId',t.id,'unreviewed',count(*))
        FROM sources s JOIN topics t ON t.id=s.topic_id JOIN job_roles r ON r.id=t.job_role_id AND r.org_id=t.org_id
        JOIN items i ON i.source_id=s.id AND i.topic_id=t.id AND i.status='active' AND i.reviewed_at IS NULL
        JOIN concepts c ON c.id=i.concept_id AND c.topic_id=t.id LEFT JOIN sources cs ON cs.id=c.source_id
        WHERE t.org_id=$1 AND r.status='active' AND s.retired_at IS NULL AND s.deleted_at IS NULL AND cs.retired_at IS NULL
        GROUP BY s.id,r.id,t.id ORDER BY s.created_at DESC,s.id DESC LIMIT 1")
        .bind(org).select_one_as::<(i64,Value)>().await?.unwrap_or((0,Value::Null));
    value["training"] = json!({"employees":training.len() as i64+invited,"proficientEmployees":proficient.len(),
        "daysToProficiency":(!days.is_empty()).then(||days.iter().sum::<u64>().div_ceil(days.len() as u64)),
        "criticalErrorsThisWeek":errors,"documentsToReview":next.0,
        "firstProficientUserId":proficient.first().map(|p|&p["userId"]),"openErrorUserId":latest});
    value["nextStep"] = next.1;
    value["roles"] = roles_of(org, true, false).await?;
    value["generationPaused"] = json!(generation_paused());
    Ok(value)
}

pub async fn retry_concept(portal: Portal, role: &str, concept: &str) -> Result<Value> {
    let owned = db::default_connection()?
        .query(
            "SELECT c.id FROM concepts c JOIN topics t ON t.id=c.topic_id
         JOIN job_roles r ON r.id=t.job_role_id AND r.org_id=t.org_id
         WHERE t.org_id=$1 AND r.id=$2 AND r.status='active' AND c.id=$3",
        )
        .bind(&portal.org_id)
        .bind(role)
        .bind(concept)
        .scalar::<String>()
        .await?
        .ok_or_else(|| error(404, "Concept not found"))?;
    let result = super::admin::retry(json!({"ids":[format!("concept:{owned}")]})).await?;
    if result["queued"] != 1 {
        return Err(error(409, "This concept is no longer available for retry."));
    }
    Ok(result)
}
