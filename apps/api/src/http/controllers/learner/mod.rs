use crate::{
    auth::Channel,
    domain::learner::{self, Error, Result},
};
use laravel::{
    http::{Next, middleware},
    prelude::*,
};
use serde_json::{Value, json};

fn failure(error: Error) -> Response {
    let mut response = Response::new((
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        Json(json!({"error":error.message})),
    ))
    .with_header("cache-control", "no-store");
    response.extensions_mut().insert(super::V1Error);
    response
}

#[middleware]
pub async fn input(mut request: Request, next: Next) -> laravel::Result<Response> {
    if request.bearer_token().is_none() {
        return Ok(failure(Error::new(401, "Unauthorized")));
    }
    if let Err(e) = request.load_input().await {
        return Ok(failure(Error::new(
            e.status().as_u16(),
            "Invalid JSON body",
        )));
    }
    Ok(next.run(request).await)
}

pub async fn handle(request: Request, action: &str, param: &str) -> Response {
    match dispatch(&request, action, param).await {
        Ok(value) => Json(value).with_header("cache-control", "no-store"),
        Err(e) => failure(e),
    }
}

async fn dispatch(request: &Request, action: &str, param: &str) -> Result<Value> {
    let id = request.route(param).unwrap_or_default();
    let mut body = json!({});
    if request.method() == "POST"
        && let Some(bytes) = request.content()
        && !bytes.is_empty()
    {
        body = serde_json::from_slice(bytes).map_err(|_| Error::bad("Invalid JSON body"))?;
        if !body.is_object() {
            return Err(Error::bad("Body must be a JSON object"));
        }
    }
    let actor = match Channel::Mobile.require(request).await {
        Ok(session) => session.user,
        Err(e) if e.status() == StatusCode::UNAUTHORIZED => {
            if action == "today" {
                return Ok(json!({"topic":null,"role":null,"plan":null}));
            }
            return Err(Error::new(401, "Unauthorized"));
        }
        Err(e) => return Err(e.into()),
    };
    learner::run(&actor.id, action, id, &body).await
}
