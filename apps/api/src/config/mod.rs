use laravel::config::Section;

#[derive(Clone, Section)]
struct Auth {
    #[env("JWT_SECRET", required)]
    secret: String,
}

pub fn jwt_secret() -> String {
    laravel::config().section::<Auth>().secret.clone()
}

pub(crate) fn validate(config: &laravel::config::Config) {
    assert!(
        config.section::<Auth>().secret.trim().len() >= 32,
        "JWT_SECRET needs at least 32 bytes"
    );
}
