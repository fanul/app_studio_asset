//! The language model gateway: connection settings kept in the data directory, and a
//! client for services that speak the OpenAI chat-completions protocol.
//!
//! The API key is a secret. It is written to `llm.json` with owner-only permissions,
//! is never returned to the UI, never logged, and never put in a URL.

use application::ports::{PortError, PortResult, TextModel};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::Duration;

const SETTINGS_FILE: &str = "llm.json";
const MAX_FIELD_CHARS: usize = 400;
/// A recipe is a few kilobytes; anything far beyond that is not one.
const MAX_ANSWER_BYTES: usize = 400_000;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct Settings {
    base_url: String,
    api_key: String,
    model: String,
    /// Ask the model without being told to, when "make from words" knows no word.
    auto: bool,
}

/// What the UI may know about the connection: everything but the key.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct LlmStatus {
    pub base_url: String,
    pub model: String,
    pub key_set: bool,
    pub auto: bool,
    /// Base URL and key are both there, so a model can be asked.
    pub ready: bool,
}

/// A partial update: a field that is absent keeps its value. An empty `api_key`
/// removes the key.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct LlmChange {
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub auto: Option<bool>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub owner: String,
    /// Context window in tokens, when the service says.
    pub context: Option<u64>,
}

pub struct LlmGateway {
    path: PathBuf,
    settings: RwLock<Settings>,
    http: reqwest::Client,
}

fn provider(message: impl Into<String>) -> PortError {
    PortError::Provider(message.into())
}

/// `https` anywhere, plain `http` only to this machine: a key must not cross the
/// network unencrypted.
fn checked_base_url(text: &str) -> PortResult<String> {
    let text = text.trim().trim_end_matches('/');
    if text.chars().count() > MAX_FIELD_CHARS {
        return Err(PortError::Rejected("the base URL is too long".into()));
    }
    let url =
        Url::parse(text).map_err(|_| PortError::Rejected("the base URL is not a URL".into()))?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let allowed = url.scheme() == "https" || (url.scheme() == "http" && local);
    if !allowed
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(PortError::Rejected(
            "the base URL must be https:// (or http://localhost) without credentials".into(),
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(PortError::Rejected(
            "the base URL may not carry a query".into(),
        ));
    }
    Ok(text.to_string())
}

fn status_of(settings: &Settings) -> LlmStatus {
    LlmStatus {
        base_url: settings.base_url.clone(),
        model: settings.model.clone(),
        key_set: !settings.api_key.is_empty(),
        auto: settings.auto,
        ready: !settings.base_url.is_empty() && !settings.api_key.is_empty(),
    }
}

/// The service's own error text when it sent one, else the HTTP status.
fn failure(status: reqwest::StatusCode, body: &str) -> PortError {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| {
            let error = value.get("error")?;
            error
                .get("message")
                .and_then(Value::as_str)
                .or_else(|| error.as_str())
                .map(str::to_string)
        })
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| format!("the model service answered {status}"));
    provider(message.chars().take(MAX_FIELD_CHARS).collect::<String>())
}

/// Network errors without the request URL: the text reaches the UI.
fn unreachable(error: reqwest::Error) -> PortError {
    let reason = if error.is_timeout() {
        "the model service did not answer in time"
    } else if error.is_connect() {
        "the model service could not be reached"
    } else {
        "the request to the model service failed"
    };
    tracing::warn!(error = %error.without_url(), "model service request failed");
    provider(reason)
}

impl LlmGateway {
    /// Reads `llm.json` from the data directory when it exists. The environment
    /// variables `ASSET_STUDIO_LLM_BASE_URL`, `_API_KEY` and `_MODEL` win over the
    /// file, so a deployment can supply the key without it touching the disk.
    pub fn open(data_dir: &Path) -> std::io::Result<Self> {
        let path = data_dir.join(SETTINGS_FILE);
        let mut settings: Settings = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(error) => return Err(error),
        };
        let env = |name: &str| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        };
        if let Some(value) = env("ASSET_STUDIO_LLM_BASE_URL") {
            settings.base_url = value.trim().trim_end_matches('/').to_string();
        }
        if let Some(value) = env("ASSET_STUDIO_LLM_API_KEY") {
            settings.api_key = value.trim().to_string();
        }
        if let Some(value) = env("ASSET_STUDIO_LLM_MODEL") {
            settings.model = value.trim().to_string();
        }
        let http = reqwest::Client::builder()
            .user_agent(concat!("asset-studio/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(150))
            .build()
            .map_err(std::io::Error::other)?;
        Ok(Self {
            path,
            settings: RwLock::new(settings),
            http,
        })
    }

    fn snapshot(&self) -> Settings {
        self.settings
            .read()
            .map(|settings| settings.clone())
            .unwrap_or_default()
    }

    pub fn status(&self) -> LlmStatus {
        status_of(&self.snapshot())
    }

    /// Applies a change and writes the settings file atomically, readable by its owner only.
    pub async fn update(&self, change: LlmChange) -> PortResult<LlmStatus> {
        let mut next = self.snapshot();
        if let Some(base_url) = change.base_url {
            next.base_url = if base_url.trim().is_empty() {
                String::new()
            } else {
                checked_base_url(&base_url)?
            };
        }
        if let Some(api_key) = change.api_key {
            let api_key = api_key.trim();
            let printable = api_key.chars().all(|c| c.is_ascii_graphic());
            if api_key.chars().count() > MAX_FIELD_CHARS || !printable {
                return Err(PortError::Rejected("the API key is not valid".into()));
            }
            next.api_key = api_key.to_string();
        }
        if let Some(model) = change.model {
            let model = model.trim();
            if model.chars().count() > MAX_FIELD_CHARS || model.chars().any(char::is_control) {
                return Err(PortError::Rejected("the model name is not valid".into()));
            }
            next.model = model.to_string();
        }
        if let Some(auto) = change.auto {
            next.auto = auto;
        }

        let storage = |error: std::io::Error| PortError::Storage(error.to_string());
        let bytes =
            serde_json::to_vec_pretty(&next).map_err(|e| PortError::Storage(e.to_string()))?;
        let temporary = self.path.with_extension("json.tmp");
        tokio::fs::write(&temporary, bytes).await.map_err(storage)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let owner_only = std::fs::Permissions::from_mode(0o600);
            tokio::fs::set_permissions(&temporary, owner_only)
                .await
                .map_err(storage)?;
        }
        tokio::fs::rename(&temporary, &self.path)
            .await
            .map_err(storage)?;
        if let Ok(mut settings) = self.settings.write() {
            *settings = next.clone();
        }
        Ok(status_of(&next))
    }

    fn ready(&self) -> PortResult<Settings> {
        let settings = self.snapshot();
        if settings.base_url.is_empty() || settings.api_key.is_empty() {
            return Err(PortError::Rejected(
                "no language model is connected: set the base URL and the API key first".into(),
            ));
        }
        Ok(settings)
    }

    /// The models the service offers, sorted by id.
    pub async fn models(&self) -> PortResult<Vec<ModelInfo>> {
        let settings = self.ready()?;
        let response = self
            .http
            .get(format!("{}/models", settings.base_url))
            .bearer_auth(&settings.api_key)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        let body = response.text().await.map_err(unreachable)?;
        if !status.is_success() {
            return Err(failure(status, &body));
        }
        let value: Value = serde_json::from_str(&body)
            .map_err(|_| provider("the model service sent a model list that is not JSON"))?;
        let entries = value
            .get("data")
            .and_then(Value::as_array)
            .or(value.as_array());
        let mut models: Vec<ModelInfo> = entries
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let id = entry.get("id").and_then(Value::as_str)?.to_string();
                let owner = entry
                    .get("owned_by")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let context = entry
                    .pointer("/capabilities/contextWindow")
                    .and_then(Value::as_u64);
                Some(ModelInfo { id, owner, context })
            })
            .take(2000)
            .collect();
        models.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(models)
    }

    /// A handle on one model: `wanted` when given, else the model in the settings.
    pub fn model(&self, wanted: Option<&str>) -> PortResult<ChatModel> {
        let settings = self.ready()?;
        let model = wanted
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .unwrap_or(&settings.model)
            .to_string();
        if model.is_empty() {
            return Err(PortError::Rejected("choose a model first".into()));
        }
        Ok(ChatModel {
            http: self.http.clone(),
            base_url: settings.base_url,
            api_key: settings.api_key,
            model,
        })
    }
}

/// One model of an OpenAI-compatible chat-completions service.
pub struct ChatModel {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
}

/// `choices[0].message.content`, as plain text or as a list of text parts.
fn answer_text(value: &Value) -> Option<String> {
    let content = value.pointer("/choices/0/message/content")?;
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(parts) => Some(
            parts
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join(""),
        ),
        _ => None,
    }
}

impl TextModel for ChatModel {
    fn name(&self) -> &str {
        &self.model
    }

    async fn complete(&self, prompt: &str) -> PortResult<String> {
        let request =
            json!({ "model": self.model, "messages": [{ "role": "user", "content": prompt }] });
        let response = self
            .http
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(&self.api_key)
            .json(&request)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        let body = response.text().await.map_err(unreachable)?;
        if !status.is_success() {
            return Err(failure(status, &body));
        }
        if body.len() > MAX_ANSWER_BYTES {
            return Err(provider(
                "the model's answer is far too long to be a recipe",
            ));
        }
        serde_json::from_str::<Value>(&body)
            .ok()
            .as_ref()
            .and_then(answer_text)
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| provider("the model service sent an answer without text"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_urls_must_be_encrypted_or_local() {
        assert_eq!(
            checked_base_url(" https://api.example.com/v1/ ").unwrap(),
            "https://api.example.com/v1"
        );
        assert_eq!(
            checked_base_url("http://localhost:11434/v1").unwrap(),
            "http://localhost:11434/v1"
        );
        for bad in [
            "http://api.example.com/v1",
            "ftp://example.com",
            "not a url",
            "https://user:pw@example.com",
            "https://example.com/v1?key=1",
        ] {
            assert!(checked_base_url(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn service_errors_and_answers_are_read_defensively() {
        let quota = r#"{"error":{"message":"Model ini sedang tidak tersedia.","code":"model_tokens_exhausted"}}"#;
        let PortError::Provider(message) = failure(reqwest::StatusCode::BAD_REQUEST, quota) else {
            panic!()
        };
        assert_eq!(message, "Model ini sedang tidak tersedia.");
        let PortError::Provider(message) = failure(reqwest::StatusCode::BAD_GATEWAY, "<html>")
        else {
            panic!()
        };
        assert!(message.contains("502"));

        let plain = json!({ "choices": [{ "message": { "content": "{\"ok\":true}" } }] });
        assert_eq!(answer_text(&plain).unwrap(), "{\"ok\":true}");
        let parts = json!({ "choices": [{ "message": { "content": [{ "type": "text", "text": "a" }, { "type": "text", "text": "b" }] } }] });
        assert_eq!(answer_text(&parts).unwrap(), "ab");
        assert!(answer_text(&json!({ "choices": [] })).is_none());
    }

    #[tokio::test]
    async fn settings_are_stored_owner_only_and_never_show_the_key() {
        let dir = std::env::temp_dir().join(format!("asset-studio-llm-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let gateway = LlmGateway::open(&dir).unwrap();
        assert!(!gateway.status().ready);
        assert!(gateway.model(None).is_err(), "nothing is connected yet");

        let change = LlmChange {
            base_url: Some("https://api.example.com/v1/".into()),
            api_key: Some("sk-test-123".into()),
            model: Some("model-a".into()),
            auto: Some(true),
        };
        let status = gateway.update(change).await.unwrap();
        assert_eq!(
            (status.base_url.as_str(), status.model.as_str()),
            ("https://api.example.com/v1", "model-a")
        );
        assert!(status.ready && status.key_set && status.auto);
        assert!(
            !serde_json::to_string(&status)
                .unwrap()
                .contains("sk-test-123")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(SETTINGS_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // Changing only the model keeps the key; a reopened gateway reads the same settings.
        gateway
            .update(LlmChange {
                model: Some("model-b".into()),
                ..LlmChange::default()
            })
            .await
            .unwrap();
        let reopened = LlmGateway::open(&dir).unwrap();
        assert!(reopened.status().ready && reopened.status().model == "model-b");
        assert_eq!(reopened.model(Some(" model-c ")).unwrap().name(), "model-c");
        assert!(
            gateway
                .update(LlmChange {
                    base_url: Some("http://example.com".into()),
                    ..LlmChange::default()
                })
                .await
                .is_err()
        );
        assert!(
            gateway
                .update(LlmChange {
                    api_key: Some("with space".into()),
                    ..LlmChange::default()
                })
                .await
                .is_err()
        );
    }
}
