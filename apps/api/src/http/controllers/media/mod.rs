pub mod images;
pub mod push;

use laravel::prelude::*;
use serde_json::{Value, json};

fn json_body(request: &Request) -> laravel::Result<Value> {
    let bytes = request
        .content()
        .ok_or_else(|| laravel::abort_with(400, "Invalid JSON body"))?;
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    let body: Value =
        serde_json::from_slice(bytes).map_err(|_| laravel::abort_with(400, "Invalid JSON body"))?;
    if !body.is_object() {
        return Err(laravel::abort_with(400, "Body must be a JSON object"));
    }
    Ok(body)
}

fn respond(result: laravel::Result<Value>) -> laravel::Result<Response> {
    Ok(match result {
        Ok(value) => Response::new(Json(value)),
        Err(error) => {
            let status = error.status();
            let message = if status.is_server_error() {
                "Internal error".to_owned()
            } else {
                error.to_string()
            };
            let mut response = Response::new((status, Json(json!({"error":message}))));
            response.extensions_mut().insert(super::V1Error);
            response
        }
    }
    .with_header("cache-control", "no-store"))
}
