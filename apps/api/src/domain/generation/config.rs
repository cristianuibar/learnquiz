use laravel::config::Section;
use reqwest::Url;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Clone, Section)]
struct Settings {
    #[env("LLM_PROFILE")]
    profile: String,
    #[env("LLM_MODEL")]
    model: String,
    #[env("LLM_BASE_URL")]
    url: String,
    #[env("LLM_API_KEY")]
    local_key: String,
    #[env("BASETEN_API_KEY")]
    baseten_key: String,
    #[env("JOB_MODELS")]
    jobs: String,
    #[env("LLM_PRICES")]
    prices: String,
    #[env("LLM_DAILY_TOKENS")]
    tokens: String,
    #[env("LLM_DAILY_USD")]
    dollars: String,
    #[env("LLM_CALLS_PER_MINUTE")]
    rate: String,
}

#[derive(Deserialize)]
struct Mapping {
    model: String,
    provider: String,
}

#[derive(Deserialize, Default)]
struct Price {
    #[serde(rename = "in")]
    input: Option<f64>,
    #[serde(rename = "out")]
    output: Option<f64>,
    image: Option<f64>,
}

pub(super) struct Model {
    pub name: String,
    pub endpoint: String,
    pub key: String,
    pub tokens: Option<i64>,
    pub dollars: Option<f64>,
    pub rate: Option<i64>,
    pub image: bool,
    price: Price,
}

fn mapping<T: serde::de::DeserializeOwned>(value: &str) -> Option<HashMap<String, T>> {
    if value.trim().is_empty() {
        Some(HashMap::new())
    } else {
        serde_json::from_str(value).ok()
    }
}

fn limit<T: std::str::FromStr>(value: &str) -> Option<Option<T>> {
    if value.trim().is_empty() {
        Some(None)
    } else {
        value.parse().ok().map(Some)
    }
}

impl Model {
    pub fn select(purpose: &str) -> Option<Self> {
        let config = laravel::config();
        let settings = config.section::<Settings>();
        let image = purpose == "diagram";
        let selected = mapping::<Mapping>(&settings.jobs)?.remove(purpose);
        if image && selected.is_none() {
            return None;
        }
        let Mapping { model, provider } = selected.unwrap_or_else(|| Mapping {
            model: settings.model.clone(),
            provider: settings.profile.clone(),
        });
        if model.trim().is_empty() {
            return None;
        }
        let (base, key) = match provider.as_str() {
            "baseten" if !settings.baseten_key.trim().is_empty() => {
                ("https://inference.baseten.co/v1", &settings.baseten_key)
            }
            "ollama" => ("", &settings.local_key),
            _ => return None,
        };
        let base = if provider == settings.profile && !settings.url.is_empty() {
            settings.url.as_str()
        } else {
            base
        };
        let url = Url::parse(base).ok()?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !(url.scheme() == "https"
                || (url.scheme() == "http" && local && provider == "ollama"))
            || (config.app.env.as_str() == "testing" && !local)
        {
            return None;
        }
        let route = if image {
            "images/generations"
        } else {
            "chat/completions"
        };
        let price = mapping::<Price>(&settings.prices)?
            .remove(&model)
            .unwrap_or_default();
        let result = Self {
            name: model,
            endpoint: format!("{}/{route}", base.trim_end_matches('/')),
            key: key.clone(),
            image,
            price,
            tokens: limit(&settings.tokens)?,
            dollars: limit(&settings.dollars)?,
            rate: limit(&settings.rate)?,
        };
        if result
            .dollars
            .is_some_and(|v| !v.is_finite() || v < 0. || result.cost(1, 1).is_none())
        {
            return None;
        }
        Some(result)
    }

    pub fn cost(&self, input: i64, output: i64) -> Option<f64> {
        let price = &self.price;
        let usd = if self.image {
            price.image?
        } else {
            (input as f64 * price.input.filter(|v| *v >= 0.)?
                + output as f64 * price.output.filter(|v| *v >= 0.)?)
                / 1_000_000.
        };
        (usd.is_finite() && usd >= 0.).then_some(usd)
    }
}

pub fn available(purpose: &str) -> bool {
    Model::select(purpose).is_some()
}

pub fn model_name(purpose: &str) -> Option<String> {
    Model::select(purpose).map(|model| model.name)
}
