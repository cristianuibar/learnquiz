use laravel::{mail, testing::prelude::*};
use serde_json::json;

#[laravel::test]
async fn password_link_is_single_use_and_retires_existing_sessions(app: Application) {
    let inbox = mail::fake();
    let email = "reader@example.com";
    let xhr = "XMLHttpRequest";
    let original = json!({"email":email,"name":"Reader","password":"old password"});
    let web = app
        .post("/auth/register")
        .header("X-Requested-With", xhr)
        .json(original.clone())
        .await;
    web.assert_status(200);
    let mobile = app.post("/api/v1/auth/login").json(original.clone()).await;
    mobile.assert_status(200);
    for address in ["missing@example.com", email, email] {
        app.post("/auth/forgot-password")
            .header("X-Requested-With", xhr)
            .json(json!({"email":address}))
            .await
            .assert_status(204);
    }
    inbox.assert_sent_times::<mail::Message>(1);
    let messages = inbox.sent::<mail::Message>();
    let message = &messages[0];
    assert_eq!(message.to()[0].to_string(), email);
    let token = message
        .text()
        .unwrap()
        .split_once("https://learnquiz.test/reset-password#token=")
        .unwrap()
        .1
        .trim();
    for status in [204, 422] {
        app.post("/auth/reset-password")
            .header("X-Requested-With", xhr)
            .json(json!({"token":token,"password":"new password"}))
            .await
            .assert_status(status);
    }
    app.get("/auth/me")
        .with_cookies_from(&web)
        .await
        .assert_status(401);
    app.get("/api/v1/auth/me")
        .token(mobile.json()["accessToken"].as_str().unwrap())
        .await
        .assert_status(401);
    app.post("/auth/login")
        .header("X-Requested-With", xhr)
        .json(original)
        .await
        .assert_status(401);
    app.post("/auth/login")
        .header("X-Requested-With", xhr)
        .json(json!({"email":email,"password":"new password"}))
        .await
        .assert_status(200);
}
