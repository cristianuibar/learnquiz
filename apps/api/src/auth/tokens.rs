use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::jwt_secret;

pub const SESSION_SECONDS: i64 = 30 * 24 * 60 * 60;

#[derive(Serialize, Deserialize, PartialEq)]
pub enum Purpose {
    Access,
    Refresh,
}

#[derive(Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub sid: String,
    purpose: Purpose,
    exp: i64,
}

pub fn issue(user: &str, session: &str, purpose: Purpose) -> laravel::Result<String> {
    let lifetime = match purpose {
        Purpose::Access => 15 * 60,
        Purpose::Refresh => SESSION_SECONDS,
    };
    let claims = Claims {
        sub: user.to_owned(),
        sid: session.to_owned(),
        purpose,
        exp: laravel::now().timestamp().as_second() + lifetime,
    };
    jsonwebtoken::encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(jwt_secret().as_bytes()),
    )
    .map_err(|error| laravel::Error::new(500, error))
}

pub fn verify(token: &str, purpose: Purpose) -> laravel::Result<Claims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.leeway = 0;
    let claims = jsonwebtoken::decode::<Claims>(
        token,
        &DecodingKey::from_secret(jwt_secret().as_bytes()),
        &validation,
    )
    .map_err(|_| laravel::abort(401))?
    .claims;
    laravel::abort_unless(claims.purpose == purpose, 401)?;
    Ok(claims)
}

pub fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}
