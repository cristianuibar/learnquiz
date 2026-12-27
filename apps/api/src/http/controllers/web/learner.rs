use crate::{
    auth::Channel,
    domain::{
        learner,
        media::{delivery, images, push},
        organizations,
    },
};
use laravel::prelude::*;
use serde_json::{Value, json};

pub fn routes(route: &mut Router) {
    for path in [
        "/start",
        "/welcome",
        "/today",
        "/me",
        "/me/profile",
        "/me/settings",
        "/me/flag",
        "/opt-in",
        "/play/loading",
        "/play/quick/{itemId}",
        "/play/{sessionId}",
        "/play/{sessionId}/done",
        "/t/{topicId}/path",
        "/t/{topicId}/u/{unitId}",
    ] {
        route.get(path, page);
    }
}

pub fn actions(route: &mut Router) {
    route.post("/learn/{action}", action);
}

fn redirect(path: &str) -> Response {
    Response::new("")
        .with_status(302)
        .with_header("location", path)
}

async fn run(user: &str, action: &str, id: &str, body: &Value) -> laravel::Result<Value> {
    learner::run(user, action, id, body)
        .await
        .map_err(|error| organizations::error(error.status, &error.message))
}

async fn page(request: Request) -> laravel::Result<Response> {
    let path = request.path().trim_end_matches('/');
    if path == "/start" {
        #[cfg(has_generation)]
        let available = crate::domain::generation::available("curriculum")
            && crate::jobs::generation::questions_available();
        #[cfg(not(has_generation))]
        let available = false;
        return Ok(super::render("Learner", json!({"available":available})));
    }
    let session = super::session(&request)?;
    let user = &session.viewer.as_ref().or_abort(401)?.user;
    let guest = user.is_anonymous;
    let id = &user.id;
    let mut data = json!({});
    if let Some(topic) = request.route("topicId") {
        data["path"] = run(id, "path", topic, &Value::Null).await?;
        data["unitId"] = json!(request.route("unitId"));
    } else if let Some(item) = request.route("itemId") {
        if guest {
            let next = percent_encoding::utf8_percent_encode(
                request
                    .uri()
                    .path_and_query()
                    .map_or("/today", |p| p.as_str()),
                percent_encoding::NON_ALPHANUMERIC,
            );
            return Ok(redirect(&format!("/sign-in?redirect={next}")));
        }
        data["itemId"] = json!(item);
    } else if let Some(session) = request.route("sessionId") {
        let summary = run(id, "summary", session, &Value::Null).await?;
        let url =
            percent_encoding::utf8_percent_encode(session, percent_encoding::NON_ALPHANUMERIC);
        if !summary.is_null() {
            if path.matches('/').count() != 3 {
                return Ok(redirect(&format!("/play/{url}/done")));
            }
            data["summary"] = summary;
            if !guest && data["summary"]["total"].as_u64().unwrap_or_default() > 0 {
                data["optIn"] = push::settings(id).await?["canPrompt"].clone();
            }
        } else if path.matches('/').count() == 3 {
            return Ok(redirect(&format!("/play/{url}")));
        } else {
            data["sessionId"] = json!(session);
        }
    } else {
        match path {
            "/me" if !guest => return Ok(redirect("/me/profile")),
            "/today" | "/me" => {
                let today = run(id, "today", "", &Value::Null).await?;
                if path == "/today" && today["topic"].is_null() && today["role"].is_null() {
                    return Ok(redirect("/start"));
                }
                data["today"] = today;
            }
            "/me/profile" => {
                data["profile"] = run(id, "profile", "", &Value::Null).await?;
                if data["profile"]["started"] != true {
                    data["today"] = run(id, "today", "", &Value::Null).await?;
                }
            }
            "/opt-in" | "/me/settings" if guest => return Ok(redirect("/me")),
            "/opt-in" | "/me/settings" => data["push"] = push::settings(id).await?,
            "/me/flag" if session.auth["companyMember"] != true => {
                return Ok(redirect("/me/profile"));
            }
            "/welcome" if guest => return Ok(redirect("/today")),
            _ => {}
        }
    }
    data["latestTopicId"] = ["today", "profile", "path"]
        .iter()
        .find_map(|key| data[*key]["topic"]["id"].as_str())
        .map_or(Value::Null, |id| json!(id));
    Ok(super::render("Learner", data))
}

async fn action(mut request: Request) -> Response {
    let result = async {
        laravel::abort_unless(
            request.header("x-requested-with") == Some("XMLHttpRequest"),
            403,
        )?;
        let user = Channel::Web.require(&request).await?.user;
        request.load_input().await?;
        let body: Value =
            serde_json::from_slice(request.content().ok_or_else(|| laravel::abort(400))?)
                .map_err(|_| laravel::abort(400))?;
        laravel::abort_unless(body.is_object(), 400)?;
        let field = |key: &str| {
            body[key]
                .as_str()
                .filter(|s| !s.is_empty() && !s.contains('\0'))
                .ok_or_else(|| laravel::abort(400))
        };
        let action = request.route("action").unwrap_or_default();
        let id = match action {
            "today" | "quick" | "flag" => "",
            "topic-status" => return learner::topic_status(&user.id, field("topicId")?).await,
            #[cfg(has_generation)]
            "topic" => {
                let topic = crate::jobs::generation::create_topic(
                    &user.id,
                    field("topic")?,
                    body.get("goal").map(|_| field("goal")).transpose()?,
                    body.get("sourceText")
                        .map(|_| field("sourceText"))
                        .transpose()?,
                )
                .await?;
                return Ok(json!({"topicId":topic,"status":"generating"}));
            }
            #[cfg(not(has_generation))]
            "topic" => return Err(laravel::abort(503)),
            "placement" | "start" => field("topicId")?,
            "answer" | "next" | "end" | "prepare" | "session" => field("sessionId")?,
            "trace" => match field("scope")? {
                "session" => field("sessionId")?,
                "topic" => field("topicId")?,
                _ => return Err(laravel::abort(400)),
            },
            "history" => field("conceptId")?,
            "procedure" => field("unitId")?,
            "report" => field("itemId")?,
            "diagram" => {
                let id = field("conceptId")?;
                let diagram = images::concept(&user, id).await?.diagram(id);
                #[cfg(has_generation)]
                if matches!(diagram, images::Diagram::Unavailable) {
                    crate::jobs::generation::diagram::request(&user.id, id).await?;
                }
                return Ok(json!(diagram));
            }
            _ if user.is_anonymous => return Err(laravel::abort(403)),
            "disclosure" => return organizations::disclosure(user).await,
            "preferences" => {
                laravel::abort_if(body.get("days").is_some_and(Value::is_null), 400)?;
                return push::save(
                    &user.id,
                    serde_json::from_value(body).map_err(|_| laravel::abort(400))?,
                )
                .await;
            }
            "subscribe" => return push::subscribe(&user.id, &body).await,
            "test-push" => {
                laravel::abort_unless(organizations::is_staff(&user).await?, 403)?;
                return delivery::test_push(&user.id, field("endpoint")?).await;
            }
            _ => return Err(laravel::abort(404)),
        };
        run(&user.id, action, id, &body).await
    }
    .await;
    let response = match result {
        Ok(value) => Response::new(Json(value)),
        Err(error) => {
            let status = error.status();
            let message = if status.is_server_error() {
                laravel::report(error);
                "Internal error".to_owned()
            } else {
                error.to_string()
            };
            Response::new(Json(json!({"error":message}))).with_status(status)
        }
    };
    response.with_header("cache-control", "private, no-store")
}
