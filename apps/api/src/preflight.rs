use crate::http::controllers::Probe;
use laravel::http::{Response, StatusCode};
use laravel::prelude::*;
use std::time::Duration;

#[utoipa::path(get, path = "/preflight", responses((status = 200, body = Probe), (status = 503, body = Probe)))]
pub async fn check() -> Response {
    let check = async {
        laravel::db::default_connection()?
            .query(
                "SELECT current_setting('server_version_num')::int >= 160000
                AND NOT current_setting('transaction_read_only')::boolean
                AND uuidv7() IS NOT NULL AND to_regclass('push_log') IS NOT NULL
                AND to_regclass('generation_jobs') IS NOT NULL AND to_regclass('items') IS NOT NULL AND to_regclass('session') IS NOT NULL",
            )
            .use_write_connection()
            .scalar::<bool>()
            .await
    };
    let (code, status) = match tokio::time::timeout(Duration::from_secs(2), check).await {
        Ok(Ok(Some(true))) => (StatusCode::OK, "ok"),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
    };
    Response::new((code, Json(Probe { status }))).with_header("cache-control", "no-store")
}
