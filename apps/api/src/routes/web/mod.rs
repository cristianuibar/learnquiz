use crate::http::{controllers::web, middleware::PageSession};
use laravel::{inertia, prelude::*};

pub struct Inertia;

impl inertia::Middleware for Inertia {
    async fn share(&self, request: &Request) -> laravel::Result<inertia::Props> {
        let session = request
            .extension::<PageSession>()
            .ok_or_else(|| laravel::abort(500))?;
        Ok(inertia::props! {
            auth => session.auth.clone(),
            branding => session.branding.clone(),
            flash => request.session()?.get::<String>("notice"),
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}

pub fn routes(route: &mut Router) {
    route.get("/", web::home);
    for path in [
        "/sign-in",
        "/login",
        "/register",
        "/forgot-password",
        "/reset-password",
    ] {
        route.get(path, web::credentials);
    }
    web::learner::routes(route);
    web::portal::routes(route);
}
