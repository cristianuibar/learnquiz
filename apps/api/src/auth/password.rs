use argon2::Argon2;
use argon2::password_hash::{
    PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng,
};
use tokio::sync::Semaphore;

static HASH_SLOTS: Semaphore = Semaphore::const_new(4);

pub fn valid(password: &str) -> bool {
    password.len() <= 1024 && password.chars().count() >= 8
}

pub async fn hash(password: String) -> laravel::Result<String> {
    blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|hash| hash.to_string())
            .map_err(|error| laravel::Error::new(500, error))
    })
    .await
}

pub async fn check(password: String, stored: String) -> laravel::Result<()> {
    blocking(move || {
        let hash = PasswordHash::new(&stored).map_err(|_| laravel::abort(401))?;
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .map_err(|_| laravel::abort(401))
    })
    .await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> laravel::Result<T> + Send + 'static,
) -> laravel::Result<T> {
    let permit = HASH_SLOTS.try_acquire().map_err(|_| laravel::abort(429))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|error| laravel::Error::new(500, error))?
}
