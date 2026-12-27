use laravel::{db, testing::prelude::*};
use serde_json::json;

#[laravel::test]
async fn installed_app_can_register_sign_out_and_sign_back_in(
    app: Application,
) -> laravel::Result<()> {
    let credentials = json!({"email":"mobile@example.com","password":"a long password"});
    let mut registration = credentials.clone();
    registration["name"] = json!("Alex");
    let registered = app
        .post("/api/auth/sign-up/email")
        .json(registration.clone())
        .await;
    registered.assert_status(200);
    let account = registered.json();
    let token = account["token"].as_str().unwrap();
    let id = account["user"]["id"].as_str().unwrap();
    app.get("/api/v1/session")
        .token(token)
        .await
        .assert_status(200)
        .assert_json_path("user.id", id);
    app.post("/api/auth/sign-up/email")
        .json(registration)
        .await
        .assert_status(422)
        .assert_json_path("message", "User already exists. Use another email.");
    app.post("/api/auth/sign-out")
        .token(token)
        .json(json!({}))
        .await
        .assert_status(200)
        .assert_json_path("success", true);
    app.get("/api/v1/auth/me")
        .token(token)
        .await
        .assert_status(401);
    app.post("/api/auth/sign-in/email")
        .json(json!({"email":"mobile@example.com","password":"wrong password"}))
        .await
        .assert_status(401)
        .assert_json_path("message", "Invalid email or password");
    let login = app
        .post("/api/auth/sign-in/email")
        .token("expired-d1-bearer")
        .json(credentials)
        .await;
    login.assert_status(200);
    let login = login.json();
    let token = login["token"].as_str().unwrap();
    app.get("/api/v1/auth/me")
        .token(token)
        .await
        .assert_status(200)
        .assert_json_path("user.id", id);
    db::query!("UPDATE session SET expires_at = now() WHERE user_id = {id}")
        .update()
        .await?;
    app.get("/api/v1/session")
        .token(token)
        .await
        .assert_status(200)
        .assert_json_path("user", json!(null));
    Ok(())
}

#[laravel::test]
async fn unavailable_facebook_sign_in_stays_hidden(app: Application) {
    app.get("/api/v1/auth/capabilities")
        .await
        .assert_status(200)
        .assert_json_path("facebook", false);
    for path in [
        "/api/v1/auth/facebook/prepare",
        "/api/v1/auth/facebook/exchange",
    ] {
        app.post(path)
            .json(json!({"redirectUri":"learnquiz://sign-in"}))
            .await
            .assert_status(404)
            .assert_json_path("error", "Facebook sign-in is unavailable.");
    }
}
