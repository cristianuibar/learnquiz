pub mod admin;
pub mod companies;
pub mod roles;

use crate::{auth::Session, models::User};
use laravel::db;
use serde_json::{Value, json};

pub fn error(status: u16, message: &str) -> laravel::Error {
    laravel::abort_with(status, message)
}

pub struct Portal {
    pub user: User,
    pub org_id: String,
    pub read_only: bool,
}

pub async fn is_staff(user: &User) -> laravel::Result<bool> {
    Ok(
        db::query!(r#"SELECT role IS NOT DISTINCT FROM 'admin' FROM "user" WHERE id={user.id}"#)
            .scalar::<bool>()
            .await?
            .unwrap_or(false),
    )
}

pub async fn portal(user: User, org: &str, write: bool) -> laravel::Result<Portal> {
    let staff = !write && is_staff(&user).await?;
    let row=db::default_connection()?.query(
        "SELECT o.id, coalesce(string_to_array(m.role, ',') && ARRAY['owner','admin'],false) AS admin
         FROM organization o LEFT JOIN member m ON m.organization_id=o.id AND m.user_id=$1
         WHERE (o.id=$2 OR o.slug=$2) AND (m.id IS NOT NULL OR $3)
         ORDER BY (o.id=$2) DESC LIMIT 1")
        .bind(&user.id).bind(org).bind(staff).select_one_as::<(String,bool)>().await?;
    let Some((org_id, admin)) = row else {
        return Err(if staff {
            error(404, "Company not found")
        } else {
            error(403, "You are not a member of this company")
        });
    };
    if !admin && !staff {
        return Err(error(403, "Only company admins can do this"));
    }
    Ok(Portal {
        user,
        org_id,
        read_only: !admin,
    })
}

pub async fn session(viewer: Option<Session>) -> laravel::Result<Value> {
    let mut companies = Vec::new();
    let mut member = false;
    let mut needs_disclosure = false;
    let mut profile = Value::Null;
    if let Some(Session { user, .. }) = viewer {
        let (role,consented)=db::default_connection()?.query(
            r#"SELECT role, EXISTS(SELECT FROM consents WHERE user_id=$1 AND kind='disclosure-v1') FROM "user" WHERE id=$1"#)
            .bind(&user.id).select_one_as::<(Option<String>,bool)>().await?.ok_or_else(||error(401,"Unauthorized"))?;
        if !user.is_anonymous {
            for (name,slug,admin) in db::default_connection()?.query(
                "SELECT o.name,o.slug,string_to_array(m.role, ',') && ARRAY['owner','admin']
                 FROM member m JOIN organization o ON o.id=m.organization_id WHERE m.user_id=$1 ORDER BY m.created_at,o.id")
                .bind(&user.id).select_as::<(String,String,bool)>().await?{
                member=true;
                if admin{companies.push(json!({"name":name,"slug":slug}));}
            }
            needs_disclosure = member && !consented;
        }
        profile = json!(user);
        profile["role"] = json!(role);
    }
    Ok(
        json!({"user":profile,"facebookEnabled":false,"companyMember":member,"needsDisclosure":needs_disclosure,"adminCompanies":companies}),
    )
}

pub async fn disclosure(user: User) -> laravel::Result<Value> {
    db::default_connection()?.query("INSERT INTO consents(user_id,kind,accepted_at) VALUES($1,'disclosure-v1',now()) ON CONFLICT DO NOTHING").bind(&user.id).insert().await?;
    let topic = db::default_connection()?
        .query(
            "SELECT t.id,t.status FROM member_role_assignments a
         JOIN member m ON m.user_id=a.user_id AND m.organization_id=a.org_id
         JOIN job_roles r ON r.id=a.job_role_id AND r.org_id=a.org_id AND r.status='active'
         JOIN topics t ON t.job_role_id=r.id AND t.org_id=a.org_id
         WHERE a.user_id=$1 ORDER BY a.assigned_at DESC LIMIT 1",
        )
        .bind(&user.id)
        .select_one_as::<(String, String)>()
        .await?;
    Ok(json!({"roleTopicId":topic.filter(|(_,status)|status=="ready").map(|(id,_)|id)}))
}

fn encode(value: &str) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            result.push(b as char)
        } else {
            write!(result, "%{b:02X}").unwrap();
        }
    }
    result
}

pub fn logo_url(org: &str, key: Option<&str>) -> Option<String> {
    key.filter(|s| !s.is_empty())
        .map(|k| format!("/api/org/{}/logo?v={}", encode(org), encode(k)))
}

pub fn accessible_accent(color: &str) -> bool {
    let Some(rgb) = color
        .strip_prefix('#')
        .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    else {
        return false;
    };
    let [r, g, b] =
        [0, 2, 4].map(|i| u8::from_str_radix(&rgb[i..i + 2], 16).unwrap() as f64 / 255.);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta > 0.35 * (1. - (max + min - 1.).abs()) {
        let sector = if max == r {
            (g - b) / delta
        } else if max == g {
            (b - r) / delta + 2.
        } else {
            (r - g) / delta + 4.
        };
        let hue = (sector * 60. + 360.) % 360.;
        if hue <= 15. || hue >= 345. || (90.0..=160.0).contains(&hue) {
            return false;
        }
    }
    let luminance = |rgb: [f64; 3]| {
        let [r, g, b] = rgb.map(|v| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    (luminance([247. / 255., 246. / 255., 242. / 255.]) + 0.05) / (luminance([r, g, b]) + 0.05)
        >= 4.5
}

pub async fn branding(session: Option<&Session>) -> laravel::Result<Value> {
    let Some(session) = session.filter(|s| !s.user.is_anonymous) else {
        return Ok(Value::Null);
    };
    let row=db::default_connection()?.query(
        "SELECT o.id,o.name,s.logo_key,s.accent FROM session a
         JOIN member m ON m.user_id=a.user_id AND (a.active_organization_id IS NULL OR a.active_organization_id=m.organization_id)
         JOIN organization o ON o.id=m.organization_id LEFT JOIN org_settings s ON s.org_id=o.id
         WHERE a.id=$1 ORDER BY m.created_at,m.id LIMIT 1")
        .bind(&session.id).select_one_as::<(String,String,Option<String>,Option<String>)>().await?;
    Ok(row.map_or(Value::Null,|(id,name,key,accent)|json!({"name":name,"logoUrl":logo_url(&id,key.as_deref()),"accent":accent.filter(|s|accessible_accent(s))})))
}

pub async fn invite(id: &str, viewer: Option<Session>) -> laravel::Result<Value> {
    let row=db::default_connection()?.query(
        "SELECT o.name,i.email,i.invitee_name,CASE WHEN i.status='pending' AND i.expires_at<now() THEN 'expired' ELSE i.status END,
          r.name,s.accent,s.logo_key FROM invitation i JOIN organization o ON o.id=i.organization_id
          JOIN job_roles r ON r.id=i.job_role_id AND r.org_id=o.id LEFT JOIN org_settings s ON s.org_id=o.id WHERE i.id=$1")
        .bind(id).select_one_as::<(String,String,String,String,String,Option<String>,Option<String>)>().await?;
    let Some((company, email, name, status, role, accent, key)) = row else {
        return Ok(Value::Null);
    };
    let other = viewer.is_some_and(|s| {
        !s.user.is_anonymous && s.user.email.to_lowercase() != email.to_lowercase()
    });
    let logo = key
        .filter(|s| !s.is_empty())
        .map(|k| format!("/api/invites/{}/logo?v={}", encode(id), encode(&k)));
    Ok(
        json!({"company":company,"email":email,"name":name,"status":status,"roleName":role,"otherAccount":other,"accent":accent.filter(|s|accessible_accent(s)),"logoUrl":logo}),
    )
}

pub async fn shell(access: &Portal) -> laravel::Result<Value> {
    let (name,slug,key,role)=db::default_connection()?.query(
        "SELECT o.name,o.slug,s.logo_key,m.role FROM organization o LEFT JOIN org_settings s ON s.org_id=o.id
         LEFT JOIN member m ON m.organization_id=o.id AND m.user_id=$2 WHERE o.id=$1")
        .bind(&access.org_id).bind(&access.user.id).select_one_as::<(String,String,Option<String>,Option<String>)>().await?.ok_or_else(||error(404,"Company not found"))?;
    let logo = role
        .as_ref()
        .and_then(|_| logo_url(&access.org_id, key.as_deref()));
    let actor_role = (!access.read_only).then(|| {
        if role.unwrap_or_default().split(',').any(|r| r == "owner") {
            "owner"
        } else {
            "admin"
        }
    });
    Ok(
        json!({"orgId":access.org_id,"name":name,"slug":slug,"logoUrl":logo,"role":actor_role,"userName":access.user.name,"readOnly":access.read_only}),
    )
}

pub async fn access_context(user: User, slug: &str) -> laravel::Result<Value> {
    let row=db::default_connection()?.query(
        r#"SELECT o.name,(SELECT u.name FROM member x JOIN "user" u ON u.id=x.user_id
         WHERE x.organization_id=o.id AND 'owner'=ANY(string_to_array(x.role,',')) ORDER BY x.created_at LIMIT 1)
         FROM organization o JOIN member m ON m.organization_id=o.id WHERE o.slug=$1 AND m.user_id=$2"#)
        .bind(slug).bind(user.id).select_one_as::<(String,Option<String>)>().await?;
    let (company, owner) = row
        .map(|(name, owner)| (Some(name), owner))
        .unwrap_or_default();
    Ok(json!({"email":user.email,"company":company,"owner":owner}))
}
