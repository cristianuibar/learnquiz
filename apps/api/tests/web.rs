use laravel::{db, testing::prelude::*};
use serde_json::json;

#[laravel::test]
async fn page_visits_require_a_live_cookie_and_preserve_the_destination(app: Application) {
    let version = app.get("/").await.assert_inertia().page().version.clone();
    let redirect = app
        .get("/me/profile")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await;
    redirect
        .assert_redirect()
        .assert_header("location", "/sign-in?redirect=%2Fme%2Fprofile");
    app.get("/sign-in")
        .with_cookies_from(&redirect)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_json_path("props.flash", "Sign in to continue.");
    let session = app
        .post("/auth/register")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({"name":"Alex","email":"alex@example.com","password":"a long passphrase"}))
        .await;
    session.assert_status(200);
    app.get("/me/profile")
        .with_cookies_from(&session)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(200)
        .assert_header("x-inertia", "true")
        .assert_json_path("component", "Learner")
        .assert_json_path("props.auth.user.email", "alex@example.com");
    app.post("/auth/logout")
        .with_cookies_from(&session)
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({}))
        .await
        .assert_status(204);
    app.get("/me/profile")
        .with_cookies_from(&session)
        .await
        .assert_redirect();
}

#[laravel::test]
async fn portal_and_staff_pages_check_current_permissions(app: Application) -> laravel::Result<()> {
    let version = app.get("/").await.assert_inertia().page().version.clone();
    let session = app
        .post("/auth/register")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({"name":"Alex","email":"alex@example.com","password":"a long passphrase"}))
        .await;
    session.assert_status(200);
    let company = json!({"name":"Acme","roleName":"Driver"});
    app.post("/web/organizations")
        .with_cookies_from(&session)
        .json(&company)
        .await
        .assert_status(403);
    app.post("/web/organizations")
        .with_cookies_from(&session)
        .header("X-Requested-With", "XMLHttpRequest")
        .json(&company)
        .await
        .assert_status(200);
    app.get("/org/acme")
        .with_cookies_from(&session)
        .await
        .assert_redirect_contains("/welcome");
    app.post("/learn/disclosure")
        .with_cookies_from(&session)
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({}))
        .await
        .assert_status(200);
    app.get("/org/acme")
        .with_cookies_from(&session)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(200)
        .assert_json_path("component", "Portal")
        .assert_json_path("props.data.shell.name", "Acme");
    let role = db::query!("SELECT id FROM job_roles")
        .scalar::<String>()
        .await?
        .unwrap();
    let invitation = app
        .post("/web/organizations/acme/invitations")
        .with_cookies_from(&session)
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({"email":"student@example.com","inviteeName":"Jo","jobRoleId":role}))
        .await;
    let invitation = invitation.assert_status(200).json();
    let invitation = invitation["id"].as_str().unwrap();
    app.get(format!("/join/{invitation}"))
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(200)
        .assert_json_path("props.data.content.roleName", "Driver");
    let member = app
        .post("/auth/register")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({"name":"Jo","email":"student@example.com","password":"a long passphrase"}))
        .await;
    let member_id = member.assert_status(200).json()["user"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    app.post(format!("/web/invites/{invitation}/accept"))
        .with_cookies_from(&member)
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({}))
        .await
        .assert_status(200);
    db::query!(
        "INSERT INTO topics(learner_id,title,status) VALUES ({member_id},'Private topic','ready')"
    )
    .insert()
    .await?;
    app.get(format!("/org/acme/people/{member_id}"))
        .with_cookies_from(&session)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(200)
        .assert_json_path("props.data.content.profile.name", "Jo")
        .assert_json_path("props.data.content.profile.topic", json!(null));
    app.get("/admin/users")
        .with_cookies_from(&session)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(403);
    db::query!("DELETE FROM member WHERE role='owner'")
        .delete()
        .await?;
    app.get("/org/acme")
        .with_cookies_from(&session)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(403);
    db::query!(r#"UPDATE "user" SET role='admin' WHERE email='alex@example.com'"#)
        .update()
        .await?;
    app.get("/admin/users")
        .with_cookies_from(&session)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(200)
        .assert_json_path("props.data.screen", "users");
    app.get("/admin/usage")
        .with_cookies_from(&session)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(200)
        .assert_json_path("props.data.content.totals.calls", 0);
    app.get("/admin/companies/acme/portal")
        .with_cookies_from(&session)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_status(200)
        .assert_json_path("props.data.shell.readOnly", true);
    Ok(())
}
