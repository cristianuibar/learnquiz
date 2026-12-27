use crate::routes;
use laravel::foundation::ApplicationBuilder;
use laravel::http::middleware::{ConvertEmptyStringsToNull, TrimStrings};
use laravel::{Application, inertia};

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .api_prefix("");
        })
        .with_middleware(|middleware, config| {
            crate::config::validate(config);
            middleware
                .remove::<TrimStrings>()
                .remove::<ConvertEmptyStringsToNull>();
            middleware.web(|web| {
                web.append(inertia::middleware(routes::web::Inertia));
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
