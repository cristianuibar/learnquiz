use crate::routes;
use laravel::foundation::ApplicationBuilder;
use laravel::http::middleware::{ConvertEmptyStringsToNull, TrimStrings};
use laravel::{Application, inertia};

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_schedule(crate::console::register)
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .api_prefix("");
        })
        .with_config(|config, _| {
            if config.session.cookie == crate::auth::COOKIE {
                config.session.cookie = "learnquiz_flash".into();
            }
        })
        .with_errors(|errors, _| {
            errors.respond(crate::http::controllers::organizations::request_error);
        })
        .with_middleware(|middleware, config| {
            crate::config::validate(config);
            middleware.append(crate::http::controllers::route_errors);
            let proxies = &config.section::<crate::config::Edge>().trusted_proxies;
            if !proxies.is_empty() {
                assert!(
                    proxies.iter().all(|proxy| proxy.trim() != "*"),
                    "TRUSTED_PROXIES requires explicit addresses"
                );
                middleware
                    .try_trust_proxies(proxies)
                    .expect("Invalid TRUSTED_PROXIES");
            }
            middleware
                .remove::<TrimStrings>()
                .remove::<ConvertEmptyStringsToNull>();
            middleware.web(|web| {
                web.replace(laravel::cookie::EncryptCookies::except([
                    crate::auth::COOKIE,
                ]));
                web.append(crate::http::middleware::page_session);
                web.append(inertia::middleware(routes::web::Inertia));
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
