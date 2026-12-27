pub mod auth;
pub mod learner;
pub mod media;
pub mod organizations;
use crate::{http::controllers, openapi, preflight};
use laravel::prelude::*;

pub fn routes(route: &mut Router) {
    route.get("/health", controllers::health);
    route.get("/preflight", preflight::check);
    route.get("/api/openapi.json", openapi::document);
    auth::routes(route);
    learner::routes(route);
    media::routes(route);
    organizations::routes(route);
    controllers::web::learner::actions(route);
    controllers::web::portal::actions(route);
}
