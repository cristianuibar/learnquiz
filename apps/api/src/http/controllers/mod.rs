pub mod learner;
use laravel::prelude::*;
use serde::Serialize;

#[derive(Serialize, utoipa::ToSchema)]
pub struct Probe {
    pub status: &'static str,
}

#[utoipa::path(get, path = "/health", responses((status = 200, body = Probe)))]
pub async fn health() -> Json<Probe> {
    Json(Probe { status: "ok" })
}
pub mod organizations;
