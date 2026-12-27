pub fn create() -> laravel::Application {
    create_with_env(&[])
}

pub fn create_with_env(vars: &[(&str, &str)]) -> laravel::Application {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env(
            "DATABASE_URL",
            std::env::var("TEST_DATABASE_URL")
                .expect("set TEST_DATABASE_URL to a disposable PostgreSQL database"),
        )
        .with_envs([
            ("DB_CONNECTION", "postgres"),
            ("TRUSTED_PROXIES", "10.0.0.1"),
            (
                "JWT_SECRET",
                "test-only-signing-key-never-used-outside-tests",
            ),
            ("APP_URL", "https://learnquiz.test"),
            ("MAIL_MAILER", "resend"),
            ("RESEND_API_KEY", "test-only"),
            ("SESSION_DRIVER", "memory"),
            ("CACHE_STORE", "memory"),
            ("INERTIA_SSR", "false"),
            ("COMPANY_GENERATION_ENABLED", "false"),
            ("LLM_PROFILE", ""),
            ("LLM_MODEL", ""),
            ("JOB_MODELS", ""),
            ("LLM_DAILY_TOKENS", ""),
            ("LLM_DAILY_USD", ""),
            ("LLM_CALLS_PER_MINUTE", ""),
            ("LLM_PRICES", ""),
        ])
        .with_envs(vars.iter().copied())
        .refresh_database()
        .create()
}
