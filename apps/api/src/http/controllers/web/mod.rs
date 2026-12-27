pub mod learner;
pub mod portal;

use crate::http::middleware::PageSession;
use laravel::{inertia, prelude::*};
use serde_json::Value;

fn session(request: &Request) -> laravel::Result<&PageSession> {
    request.extension::<PageSession>().or_abort(500)
}

fn render(component: &str, data: Value) -> Response {
    laravel::head::merge(laravel::head::Head::new().title("Learn Quiz"));
    inertia::render(component, inertia::props! { data => data })
        .encrypt_history(true)
        .into_response()
}

pub async fn home(request: Request) -> laravel::Result<Response> {
    let session = session(&request)?;
    if !session.auth["user"].is_null() {
        let target = session.auth["adminCompanies"][0]["slug"]
            .as_str()
            .map(|slug| {
                format!(
                    "/org/{}",
                    percent_encoding::utf8_percent_encode(slug, percent_encoding::NON_ALPHANUMERIC)
                )
            })
            .unwrap_or_else(|| "/today".to_owned());
        return Ok(Response::new("")
            .with_status(302)
            .with_header("location", target));
    }
    Ok(render("Home", Value::Null))
}

pub async fn credentials() -> Response {
    render("Credentials", Value::Null)
}
