pub fn create() -> laravel::Application {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env(
            "DATABASE_URL",
            std::env::var("TEST_DATABASE_URL")
                .expect("set TEST_DATABASE_URL to a disposable PostgreSQL database"),
        )
        .with_envs([
            ("DB_CONNECTION", "postgres"),
            (
                "JWT_SECRET",
                "test-only-signing-key-never-used-outside-tests",
            ),
            ("SESSION_DRIVER", "memory"),
            ("CACHE_STORE", "memory"),
            ("INERTIA_SSR", "false"),
        ])
        .refresh_database()
        .create()
}
