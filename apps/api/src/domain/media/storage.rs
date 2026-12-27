use laravel::config::Section;
use reqwest::{Client, Method, StatusCode, header::CONTENT_TYPE};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
    time::Duration,
};

#[derive(Clone)]
pub struct Object {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
}

#[derive(Clone, Section)]
struct Media {
    #[env("R2_ENDPOINT")]
    endpoint: String,
    #[env("R2_ACCESS_KEY_ID")]
    access: String,
    #[env("R2_SECRET_ACCESS_KEY")]
    secret: String,
    memory: Arc<RwLock<HashMap<String, Object>>>,
}

impl Media {
    fn request(&self, method: Method, key: &str) -> laravel::Result<reqwest::RequestBuilder> {
        let endpoint = reqwest::Url::parse(&self.endpoint).map_err(|_| laravel::abort(503))?;
        laravel::abort_unless(
            endpoint.scheme() == "https" && !self.access.is_empty() && !self.secret.is_empty(),
            503,
        )?;
        let bucket = Bucket::new(endpoint, UrlStyle::Path, "learnquiz-media", "auto")
            .map_err(|_| laravel::abort(503))?;
        let credentials = Credentials::new(&self.access, &self.secret);
        let ttl = Duration::from_secs(60);
        let url = match method {
            Method::GET => bucket.get_object(Some(&credentials), key).sign(ttl),
            Method::PUT => bucket.put_object(Some(&credentials), key).sign(ttl),
            Method::DELETE => bucket.delete_object(Some(&credentials), key).sign(ttl),
            _ => unreachable!(),
        };
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| laravel::abort(503))?;
        Ok(client.request(method, url))
    }
}

fn validate(key: &str) -> laravel::Result<()> {
    laravel::abort_unless(
        !key.split('/').any(|part| matches!(part, "" | "." | "..")),
        404,
    )
}

pub async fn get(key: &str) -> laravel::Result<Option<Object>> {
    validate(key)?;
    let config = laravel::config();
    let media = config.section::<Media>();
    if config.app.env.as_str() == "testing" {
        return Ok(media.memory.read().unwrap().get(key).cloned());
    }
    let response = media
        .request(Method::GET, key)?
        .send()
        .await
        .map_err(|_| laravel::abort(502))?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    laravel::abort_unless(response.status().is_success(), 502)?;
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let bytes = response
        .bytes()
        .await
        .map_err(|_| laravel::abort(502))?
        .to_vec();
    Ok(Some(Object {
        bytes,
        content_type,
    }))
}

pub async fn put(key: &str, bytes: Vec<u8>, content_type: &str) -> laravel::Result<()> {
    validate(key)?;
    let config = laravel::config();
    let media = config.section::<Media>();
    if config.app.env.as_str() == "testing" {
        media.memory.write().unwrap().insert(
            key.into(),
            Object {
                bytes,
                content_type: Some(content_type.into()),
            },
        );
        return Ok(());
    }
    let response = media
        .request(Method::PUT, key)?
        .header(CONTENT_TYPE, content_type)
        .body(bytes)
        .send()
        .await
        .map_err(|_| laravel::abort(502))?;
    laravel::abort_unless(response.status().is_success(), 502)
}

pub async fn delete(key: &str) -> laravel::Result<()> {
    validate(key)?;
    let config = laravel::config();
    let media = config.section::<Media>();
    if config.app.env.as_str() == "testing" {
        media.memory.write().unwrap().remove(key);
        return Ok(());
    }
    let response = media
        .request(Method::DELETE, key)?
        .send()
        .await
        .map_err(|_| laravel::abort(502))?;
    laravel::abort_unless(response.status().is_success(), 502)
}
