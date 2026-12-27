use laravel::{inertia, prelude::*};

pub struct Inertia;
impl inertia::Middleware for Inertia {}

pub fn routes(route: &mut Router) {
    route.get("/", home);
}

async fn home() -> inertia::Page {
    inertia::render("Home", inertia::props! {})
}
