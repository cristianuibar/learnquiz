use laravel::{db, testing::prelude::*};
use serde_json::json;

async fn register(app: &Application, email: &str) -> (String, String) {
    let response = app
        .post("/api/v1/auth/register")
        .json(json!({"name":"Alex","email":email,"password":"a long passphrase"}))
        .await;
    response.assert_status(200);
    let account = response.json();
    (
        account["accessToken"].as_str().unwrap().into(),
        account["user"]["id"].as_str().unwrap().into(),
    )
}

async fn company(app: &Application, token: &str) -> laravel::Result<String> {
    app.post("/api/v1/organizations")
        .token(token)
        .json(json!({"name":"Acme","roleName":"Driver"}))
        .await
        .assert_status(200)
        .assert_json_path("slug", "acme");
    Ok(db::query!(
        "SELECT r.id FROM job_roles r JOIN organization o ON o.id=r.org_id WHERE o.slug='acme'"
    )
    .scalar::<String>()
    .await?
    .unwrap())
}

#[laravel::test]
async fn invitation_is_bound_to_the_recipient_and_disclosure_to_the_member(
    app: Application,
) -> laravel::Result<()> {
    let (owner, _) = register(&app, "owner@example.com").await;
    let (member, id) = register(&app, "driver@example.com").await;
    let role = company(&app, &owner).await?;
    app.get("/api/v1/session")
        .await
        .assert_status(401)
        .assert_json_path("error", "Unauthorized");
    app.get("/api/v1/session")
        .token("expired")
        .await
        .assert_status(200)
        .assert_json_path("user", json!(null));
    app.post("/api/v1/session")
        .await
        .assert_status(404)
        .assert_json_path("error", "Not found");
    app.post("/api/v1/disclosure")
        .token(&member)
        .header("Content-Type", "application/json")
        .body("{")
        .await
        .assert_status(400)
        .assert_json_path("error", "Invalid JSON body");
    let guest = app.post("/api/v1/auth/guest").json(json!({})).await.json();
    app.post("/api/v1/disclosure")
        .token(guest["accessToken"].as_str().unwrap())
        .json(json!({}))
        .await
        .assert_status(401);
    app.get("/api/v1/session")
        .token(&owner)
        .await
        .assert_json_path("adminCompanies", json!([{"name":"Acme","slug":"acme"}]));
    let png = hex::decode("89504e470d0a1a0a0000000d4948445200000001000000010804000000b51c0c020000000b4944415478da6364f80f00010501012718e3660000000049454e44ae426082").unwrap();
    app.put("/api/v1/organizations/acme/settings")
        .token(&owner)
        .form([
            ("name", "Acme"),
            ("timezone", "UTC"),
            ("days[]", "1"),
            ("days[]", "2"),
            ("start", "09:00"),
            ("end", "17:00"),
            ("accent", "#223388"),
        ])
        .attach(
            "logo",
            laravel::http::client::Attachment::from_data(png, "logo.png"),
        )
        .await
        .assert_status(200);
    let logo_key = db::query!("SELECT logo_key FROM org_settings")
        .scalar::<String>()
        .await?
        .unwrap()
        .replace('/', "%2F");
    let invitation = app
        .post("/api/v1/organizations/acme/invitations")
        .token(&owner)
        .json(json!({"email":"driver@example.com","inviteeName":"Alex","jobRoleId":role}))
        .await;
    invitation.assert_status(200);
    let invitation = invitation.json();
    let invite = invitation["id"].as_str().unwrap();
    let path = format!("/api/v1/invites/{invite}");
    app.get(&path)
        .await
        .assert_status(200)
        .assert_json_path("otherAccount", false)
        .assert_json_path("roleName", "Driver")
        .assert_json_path(
            "logoUrl",
            format!("/api/invites/{invite}/logo?v={logo_key}"),
        );
    app.get(format!("/api/invites/{invite}/logo?v={logo_key}"))
        .await
        .assert_status(200)
        .assert_header("content-type", "image/png");
    app.get(&path)
        .token(&owner)
        .await
        .assert_json_path("otherAccount", true);
    let accept = "/api/auth/organization/accept-invitation";
    for (actor, status) in [(&owner, 403), (&member, 200), (&member, 409)] {
        app.post(accept)
            .token(actor)
            .json(json!({"invitationId":invite}))
            .await
            .assert_status(status);
    }
    app.get("/api/v1/branding")
        .token(&member)
        .await
        .assert_status(200)
        .assert_json_path("accent", "#223388")
        .assert_json_path(
            "logoUrl",
            format!(
                "/api/org/{}/logo?v={logo_key}",
                invitation["organizationId"].as_str().unwrap()
            ),
        );
    app.get("/api/org/acme/logo")
        .token(&member)
        .await
        .assert_status(200)
        .assert_header("content-type", "image/png");
    app.get("/api/v1/session")
        .token(&member)
        .await
        .assert_json_path("needsDisclosure", true)
        .assert_json_path("adminCompanies", json!([]));
    app.post("/api/v1/disclosure")
        .token(&member)
        .json(json!([]))
        .await
        .assert_status(400);
    app.post("/api/v1/disclosure")
        .token(&member)
        .json(json!({}))
        .await
        .assert_status(200)
        .assert_json_path("roleTopicId", json!(null));
    let topic =
        db::query!("UPDATE topics SET status='ready' WHERE job_role_id={role} RETURNING id")
            .scalar::<String>()
            .await?
            .unwrap();
    app.post("/api/v1/disclosure")
        .token(&member)
        .await
        .assert_status(200)
        .assert_json_path("roleTopicId", topic);
    app.get("/api/v1/session")
        .token(&member)
        .await
        .assert_json_path("needsDisclosure", false);
    app.get("/api/v1/organizations/acme/people")
        .token(&member)
        .await
        .assert_status(403);
    let assignment = format!("/api/v1/organizations/acme/members/{id}/assignment");
    app.put(&assignment)
        .token(&owner)
        .json(json!({"jobRoleId":"missing"}))
        .await
        .assert_status(400);
    app.get("/api/v1/organizations/acme/people")
        .token(&owner)
        .await
        .assert_json_path("people.0.jobRole", "Driver");
    app.delete(&assignment)
        .token(&owner)
        .await
        .assert_status(200);
    app.post("/api/v1/disclosure")
        .token(&member)
        .await
        .assert_json_path("roleTopicId", json!(null));
    app.put(&assignment)
        .token(&owner)
        .json(json!({"jobRoleId":role}))
        .await
        .assert_status(200);
    app.get("/api/v1/organizations/acme/people")
        .token(&owner)
        .await
        .assert_json_path("people.0.jobRole", "Driver");
    db::query!(r#"UPDATE "user" SET name='Ștefan' WHERE id={id}"#)
        .update()
        .await?;
    app.post("/api/v1/organizations/acme/invitations")
        .token(&owner)
        .json(json!({"email":"zed@example.com","inviteeName":"Zed","jobRoleId":role}))
        .await
        .assert_status(200);
    app.get("/api/v1/organizations/acme/people")
        .token(&owner)
        .await
        .assert_json_path("people.0.name", "Ștefan")
        .assert_json_path("people.1.name", "Zed");
    app.delete(format!("/api/v1/organizations/acme/members/{id}"))
        .token(&owner)
        .json(json!({}))
        .await
        .assert_status(200);
    assert_eq!(
        app.get("/api/v1/branding").token(&member).await.json(),
        json!(null)
    );
    app.post("/api/v1/disclosure")
        .token(&member)
        .await
        .assert_json_path("roleTopicId", json!(null));
    Ok(())
}

#[laravel::test]
async fn staff_can_inspect_but_only_organization_admins_can_write(
    app: Application,
) -> laravel::Result<()> {
    let (owner, user) = register(&app, "owner@example.com").await;
    let (staff, id) = register(&app, "staff@example.com").await;
    let role = company(&app, &owner).await?;
    let root = "/api/v1/organizations/acme";
    app.get(format!("{root}/roles/{role}"))
        .token(&staff)
        .await
        .assert_status(403);
    app.get("/api/v1/admin/users")
        .token(&owner)
        .await
        .assert_status(403);
    db::query!(r#"UPDATE "user" SET role='admin' WHERE id={id}"#)
        .update()
        .await?;
    for path in [
        "session",
        "companies",
        "companies/acme",
        "flags",
        "jobs",
        "usage?from=2026-01-01&to=2026-01-07",
    ] {
        app.get(format!("/api/v1/admin/{path}"))
            .token(&staff)
            .await
            .assert_status(200);
    }
    app.get("/api/v1/admin/users?search=owner%40example.com")
        .token(&staff)
        .await
        .assert_status(200)
        .assert_json_path("total", 1);
    for suffix in [
        "",
        "/shell",
        "/people",
        "/roles",
        "/settings",
        "/questions",
        &format!("/roles/{role}"),
    ] {
        app.get(format!("{root}{suffix}"))
            .token(&staff)
            .await
            .assert_status(200);
    }
    app.get(format!("{root}/shell"))
        .token(&staff)
        .await
        .assert_json_path("readOnly", true);
    app.put(root)
        .token(&staff)
        .json(json!({"name":"Other"}))
        .await
        .assert_status(403);
    app.post("/api/v1/organizations")
        .token(&staff)
        .json(json!({"name":"Beta","roleName":"Cook"}))
        .await
        .assert_status(200);
    app.put(format!("/api/v1/organizations/beta/roles/{role}"))
        .token(&staff)
        .json(json!({"name":"Chef","benchmark":85,"onboardingDays":30}))
        .await
        .assert_status(404);
    db::query!("INSERT INTO member(organization_id,user_id,role) SELECT id,{id},'member,admin' FROM organization WHERE slug='acme'").insert().await?;
    app.put(root)
        .token(&staff)
        .json(json!({"name":"Acme New"}))
        .await
        .assert_status(200);
    db::query!("UPDATE member SET role='member' WHERE user_id={id}")
        .update()
        .await?;
    app.put(root)
        .token(&staff)
        .json(json!({"name":"Acme Old"}))
        .await
        .assert_status(403);
    app.get(format!("{root}/shell"))
        .token(&owner)
        .await
        .assert_json_path("name", "Acme New");
    app.post(format!("/api/v1/admin/users/{user}/ban"))
        .token(&staff)
        .json(json!({"banned":true,"reason":"Abuse"}))
        .await
        .assert_status(200);
    app.get(format!("{root}/shell"))
        .token(&owner)
        .await
        .assert_status(401);
    Ok(())
}

fn document_form(replaces: Option<&str>) -> String {
    let mut data = String::new();
    for (key, value) in [
        ("title", "Safety"),
        ("text", "Check the brakes."),
        ("roleId", "another-role"),
        ("replacesId", replaces.unwrap_or("")),
    ] {
        data.push_str(&format!(
            "--quiz\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
        ));
    }
    data.push_str("--quiz--\r\n");
    data
}

#[laravel::test]
async fn paused_training_protects_live_sources_but_allows_unused_retirement(
    app: Application,
) -> laravel::Result<()> {
    let (owner, _) = register(&app, "owner@example.com").await;
    let (staff, id) = register(&app, "staff@example.com").await;
    db::query!(r#"UPDATE "user" SET role='admin' WHERE id={id}"#)
        .update()
        .await?;
    let role = company(&app, &owner).await?;
    let path = format!("/api/org/acme/roles/{role}/documents");
    let upload = |token: &str, origin: &str, replaces: Option<&str>| {
        app.post(&path)
            .token(token)
            .header("Origin", origin)
            .header("Content-Type", "multipart/form-data; boundary=quiz")
            .body(document_form(replaces))
    };
    let trusted = "https://app.learnquiz.com";
    upload(&owner, "https://outside.example", None)
        .await
        .assert_status(403);
    upload(&staff, trusted, None).await.assert_status(403);
    let first = upload(&owner, trusted, None).await;
    first
        .assert_status(200)
        .assert_json_path("version", 1)
        .assert_json_path("chars", 17);
    let first = first.json();
    let old = first["sourceId"].as_str().unwrap();
    app.delete("/api/v1/organizations/acme")
        .token(&owner)
        .await
        .assert_status(409);
    let replacement = upload(&owner, trusted, Some(old)).await;
    replacement
        .assert_status(200)
        .assert_json_path("version", 2);
    upload(&owner, trusted, Some(old)).await.assert_status(404);
    let replacement = replacement.json();
    let source = replacement["sourceId"].as_str().unwrap();
    let topic = replacement["topicId"].as_str().unwrap();
    let unused = upload(&owner, trusted, None).await.json();
    let spare = unused["sourceId"].as_str().unwrap();
    db::query!("UPDATE topics SET status='ready' WHERE id={topic}")
        .update()
        .await?;
    db::query!(r#"INSERT INTO units(id,topic_id,"order",name) VALUES('unit',{topic},1,'Safety')"#)
        .insert()
        .await?;
    db::query!(r#"INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary,source_id) VALUES('concept',{topic},'unit',1,'Brakes','Check',{source})"#).insert().await?;
    db::query!(r#"INSERT INTO items(id,topic_id,concept_id,source_id,source_version,format,payload_json) VALUES('item',{topic},'concept',{source},2,'mcq','{{"stem":"What must you check?"}}')"#).insert().await?;
    let root = "/api/v1/organizations/acme";
    let questions = format!("{root}/questions");
    app.get(&questions)
        .token(&staff)
        .await
        .assert_status(200)
        .assert_json_path("unreviewed", 1);
    let review = format!("{questions}/item/review");
    for (actor, status) in [(&staff, 403), (&owner, 200)] {
        app.post(&review)
            .token(actor)
            .json(json!({"action":"approve"}))
            .await
            .assert_status(status);
    }
    app.get(&questions)
        .token(&owner)
        .await
        .assert_json_path("unreviewed", 0);
    upload(&owner,trusted,Some(source)).await.assert_status(503).assert_json_path("error","Documents behind built training cannot be replaced or retired while company training generation is paused.");
    for (doc, status) in [(source, 503), (spare, 200), (spare, 404)] {
        app.post(format!("{root}/roles/{role}/documents/{doc}/retire"))
            .token(&owner)
            .json(json!({}))
            .await
            .assert_status(status);
    }
    assert_eq!(
        db::query!("SELECT id FROM sources WHERE retired_at IS NULL AND deleted_at IS NULL")
            .select_as::<(String,)>()
            .await?,
        vec![(source.to_owned(),)]
    );
    Ok(())
}
