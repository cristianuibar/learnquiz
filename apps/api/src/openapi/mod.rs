use crate::{http::controllers, preflight, routes::api::auth};
use laravel::prelude::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(controllers::health, preflight::check))]
struct Docs;

pub async fn document() -> Json<utoipa::openapi::OpenApi> {
    let mut doc = Docs::openapi();
    doc.merge(auth::Docs::openapi());
    doc.merge(crate::routes::api::learner::Docs::openapi());
    doc.merge(crate::routes::api::media::Docs::openapi());
    doc.merge(controllers::media::push::Docs::openapi());
    doc.merge(crate::routes::api::organizations::docs());
    Json(doc)
}
