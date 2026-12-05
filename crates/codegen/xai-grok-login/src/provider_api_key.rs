//! Provider-scoped API-key validation and storage in the existing owner-only credential store.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::model::{API_KEY_SCOPE, AuthMode, GrokAuth};
use crate::storage::{read_auth_json, read_auth_json_or_empty_recovering_corrupt, write_auth_json};

const PROVIDER_SCOPE_PREFIX: &str = "provider_api_key::";
const MAX_API_KEY_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyTransport {
    Bearer,
    Anthropic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderApiKeySpec {
    pub provider_id: String,
    pub display_name: String,
    pub base_url: String,
    pub default_model: String,
    pub env_key: Option<&'static str>,
    pub api_backend: &'static str,
    pub auth_scheme: &'static str,
    pub transport: ApiKeyTransport,
    pub check_key: bool,
}

impl ProviderApiKeySpec {
    pub fn resolve(provider: &str, base_url: Option<&str>, model: Option<&str>) -> Result<Self> {
        let provider_id = canonical_provider_id(provider);
        validate_provider_id(provider_id)?;
        let builtin = builtin_spec(provider_id);
        let base_url = base_url
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or(builtin.as_ref().map(|spec| spec.base_url.as_str()))
            .map(str::to_owned)
            .with_context(|| format!("--base-url is required for provider '{provider_id}'"))?;
        validate_base_url(&base_url)?;
        let default_model = model
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or(builtin.as_ref().map(|spec| spec.default_model.as_str()))
            .map(str::to_owned)
            .with_context(|| format!("--model is required for provider '{provider_id}'"))?;
        if default_model.chars().any(char::is_control) {
            bail!("model id must not contain control characters");
        }
        let mut spec = builtin.unwrap_or_else(|| Self {
            provider_id: provider_id.to_owned(),
            display_name: provider_id.to_owned(),
            base_url: String::new(),
            default_model: String::new(),
            env_key: None,
            api_backend: "chat_completions",
            auth_scheme: "bearer",
            transport: ApiKeyTransport::Bearer,
            check_key: true,
        });
        spec.base_url = base_url;
        spec.default_model = default_model;
        Ok(spec)
    }

    pub async fn validate(&self, api_key: &str) -> Result<KeyValidation> {
        let api_key = normalize_api_key(api_key)?;
        if !self.check_key {
            return Ok(KeyValidation::Unchecked);
        }
        if std::env::var("GROK_OFFLINE").ok().is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        }) {
            bail!("offline mode prevents API-key validation; rerun without --offline");
        }
        let url = format!("{}/models", self.base_url.trim_end_matches('/'));
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .context("create API-key validation client")?;
        let request = match self.transport {
            ApiKeyTransport::Bearer => client.get(&url).bearer_auth(api_key),
            ApiKeyTransport::Anthropic => client
                .get(&url)
                .header("x-api-key", api_key)
                .header("anthropic-version", "2023-06-01"),
        };
        let response = request
            .send()
            .await
            .with_context(|| format!("could not validate the {} API key", self.display_name))?;
        let status = response.status();
        if status.is_success() {
            return Ok(KeyValidation::Validated);
        }
        let body = response.text().await.unwrap_or_default();
        let detail = body.replace(api_key, "[redacted]");
        let detail = detail.trim();
        if detail.is_empty() {
            bail!("{} rejected the API key (HTTP {status})", self.display_name);
        }
        bail!(
            "{} rejected the API key (HTTP {status}): {}",
            self.display_name,
            detail.chars().take(2_000).collect::<String>()
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyValidation {
    Validated,
    Unchecked,
}

pub fn canonical_provider_id(provider: &str) -> &str {
    match provider.trim().to_ascii_lowercase().as_str() {
        "xai" | "grok" => "xai",
        "claude" | "anthropic" => "anthropic",
        "openai" | "codex" => "openai",
        "kimi" | "moonshot" => "moonshot",
        "gemini" | "google" => "gemini",
        "deepseek" => "deepseek",
        "h2o" | "h2ogpte" => "h2ogpte",
        _ => provider.trim(),
    }
}

pub fn builtin_provider_ids() -> &'static [&'static str] {
    &[
        "xai",
        "anthropic",
        "openai",
        "moonshot",
        "gemini",
        "deepseek",
        "h2ogpte",
    ]
}

fn builtin_spec(provider: &str) -> Option<ProviderApiKeySpec> {
    let (
        display_name,
        base_url,
        default_model,
        env_key,
        api_backend,
        auth_scheme,
        transport,
        check_key,
    ) = match provider {
        "xai" => (
            "xAI",
            "https://api.x.ai/v1",
            "grok-4.6",
            Some("XAI_API_KEY"),
            "responses",
            "bearer",
            ApiKeyTransport::Bearer,
            true,
        ),
        "anthropic" => (
            "Anthropic",
            "https://api.anthropic.com/v1",
            "claude-sonnet-4-5",
            Some("ANTHROPIC_API_KEY"),
            "messages",
            "x_api_key",
            ApiKeyTransport::Anthropic,
            true,
        ),
        "openai" => (
            "OpenAI",
            "https://api.openai.com/v1",
            "gpt-5.2-codex",
            Some("OPENAI_API_KEY"),
            "responses",
            "bearer",
            ApiKeyTransport::Bearer,
            true,
        ),
        "moonshot" => (
            "Moonshot/Kimi",
            "https://api.moonshot.ai/v1",
            "kimi-k2.5",
            Some("MOONSHOT_API_KEY"),
            "chat_completions",
            "bearer",
            ApiKeyTransport::Bearer,
            true,
        ),
        "gemini" => (
            "Gemini",
            "https://generativelanguage.googleapis.com/v1beta/openai",
            "gemini-3-pro-preview",
            Some("GEMINI_API_KEY"),
            "chat_completions",
            "bearer",
            ApiKeyTransport::Bearer,
            true,
        ),
        "deepseek" => (
            "DeepSeek",
            "https://api.deepseek.com/v1",
            "deepseek-chat",
            Some("DEEPSEEK_API_KEY"),
            "chat_completions",
            "bearer",
            ApiKeyTransport::Bearer,
            true,
        ),
        // h2oGPTe deployments do not share a public free validation endpoint.
        "h2ogpte" => (
            "h2oGPTe",
            "",
            "",
            Some("H2O_API_KEY"),
            "chat_completions",
            "bearer",
            ApiKeyTransport::Bearer,
            false,
        ),
        _ => return None,
    };
    Some(ProviderApiKeySpec {
        provider_id: provider.to_owned(),
        display_name: display_name.to_owned(),
        base_url: base_url.to_owned(),
        default_model: default_model.to_owned(),
        env_key,
        api_backend,
        auth_scheme,
        transport,
        check_key,
    })
}

fn validate_provider_id(provider: &str) -> Result<()> {
    if provider.is_empty()
        || provider.len() > 64
        || !provider
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        bail!("provider id must contain only ASCII letters, digits, '.', '_' or '-'");
    }
    Ok(())
}

fn validate_base_url(base_url: &str) -> Result<()> {
    let url = url::Url::parse(base_url).context("invalid provider base URL")?;
    if !url.username().is_empty() || url.password().is_some() {
        bail!("provider base URL must not contain embedded credentials");
    }
    let host = url.host_str().unwrap_or_default();
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        bail!("provider base URL must use HTTPS (HTTP is allowed only for loopback testing)");
    }
    Ok(())
}

pub fn normalize_api_key(api_key: &str) -> Result<&str> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("API key is empty");
    }
    if key.len() > MAX_API_KEY_BYTES {
        bail!("API key exceeds the {MAX_API_KEY_BYTES}-byte limit");
    }
    if key.chars().any(char::is_control) {
        bail!("API key must be a single line without control characters");
    }
    Ok(key)
}

pub fn provider_api_key_scope(provider: &str) -> String {
    let provider = canonical_provider_id(provider);
    if provider == "xai" {
        API_KEY_SCOPE.to_owned()
    } else {
        format!("{PROVIDER_SCOPE_PREFIX}{provider}")
    }
}

pub fn read_provider_api_key(grok_home: &Path, provider: &str) -> Option<String> {
    let path = crate::storage::auth_json_path(grok_home);
    let store = read_auth_json(&path).ok()?;
    store
        .get(&provider_api_key_scope(provider))
        .filter(|auth| auth.auth_mode == AuthMode::ApiKey)
        .map(|auth| auth.key.clone())
        .filter(|key| !key.trim().is_empty())
}

pub fn store_provider_api_key(grok_home: &Path, provider: &str, api_key: &str) -> Result<()> {
    let key = normalize_api_key(api_key)?;
    let path = crate::storage::auth_json_path(grok_home);
    let mut store = read_auth_json_or_empty_recovering_corrupt(&path)
        .context("read credential store before API-key login")?;
    store.insert(
        provider_api_key_scope(provider),
        GrokAuth {
            key: key.to_owned(),
            auth_mode: AuthMode::ApiKey,
            ..GrokAuth::default()
        },
    );
    write_auth_json(&path, &store).context("store provider API key")
}

pub fn clear_provider_api_key(grok_home: &Path, provider: &str) -> Result<()> {
    let path = crate::storage::auth_json_path(grok_home);
    let mut store = match read_auth_json(&path) {
        Ok(store) => store,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context("read credential store"),
    };
    store.remove(&provider_api_key_scope(provider));
    write_auth_json(&path, &store).context("remove provider API key")
}

pub fn stored_provider_ids(grok_home: &Path) -> Vec<String> {
    let path = crate::storage::auth_json_path(grok_home);
    let Ok(store) = read_auth_json(&path) else {
        return Vec::new();
    };
    store
        .keys()
        .filter_map(|scope| {
            if scope == API_KEY_SCOPE {
                Some("xai".to_owned())
            } else {
                scope.strip_prefix(PROVIDER_SCOPE_PREFIX).map(str::to_owned)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_roundtrip_uses_provider_scopes_and_preserves_xai_compatibility() {
        let home = tempfile::tempdir().unwrap();
        store_provider_api_key(home.path(), "anthropic", "secret-ant").unwrap();
        store_provider_api_key(home.path(), "kimi", "secret-kimi").unwrap();
        store_provider_api_key(home.path(), "xai", "secret-xai").unwrap();
        assert_eq!(
            read_provider_api_key(home.path(), "claude").as_deref(),
            Some("secret-ant")
        );
        assert_eq!(
            read_provider_api_key(home.path(), "moonshot").as_deref(),
            Some("secret-kimi")
        );
        assert_eq!(
            crate::read_api_key(home.path()).as_deref(),
            Some("secret-xai")
        );
        assert_eq!(
            stored_provider_ids(home.path()),
            vec!["anthropic", "moonshot", "xai"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn provider_keys_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        store_provider_api_key(home.path(), "openai", "secret-openai").unwrap();
        let mode = std::fs::metadata(home.path().join("auth.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn rejects_empty_multiline_and_unsafe_urls_without_storing() {
        let home = tempfile::tempdir().unwrap();
        for key in ["", "  \n", "one\ntwo"] {
            assert!(store_provider_api_key(home.path(), "openai", key).is_err());
        }
        assert!(home.path().join("auth.json").metadata().is_err());
        assert!(ProviderApiKeySpec::resolve("openai", Some("http://example.com"), None).is_err());
        assert!(
            ProviderApiKeySpec::resolve("openai", Some("https://key@example.com"), None).is_err()
        );
    }

    #[tokio::test]
    async fn failed_validation_does_not_write_a_credential() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/v1/models"))
            .respond_with(wiremock::ResponseTemplate::new(401).set_body_string("bad credential"))
            .mount(&server)
            .await;
        let spec =
            ProviderApiKeySpec::resolve("openai", Some(&format!("{}/v1", server.uri())), None)
                .unwrap();
        let error = spec.validate("super-secret").await.unwrap_err();
        assert!(error.to_string().contains("bad credential"));
        let home = tempfile::tempdir().unwrap();
        assert!(!home.path().join("auth.json").exists());
    }

    #[tokio::test]
    async fn validation_uses_provider_auth_and_redacts_an_echoed_key() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/v1/models"))
            .and(wiremock::matchers::header("x-api-key", "never-print-me"))
            .and(wiremock::matchers::header(
                "anthropic-version",
                "2023-06-01",
            ))
            .respond_with(wiremock::ResponseTemplate::new(400).set_body_string("never-print-me"))
            .mount(&server)
            .await;
        let spec =
            ProviderApiKeySpec::resolve("anthropic", Some(&format!("{}/v1", server.uri())), None)
                .unwrap();
        let error = spec
            .validate("never-print-me")
            .await
            .unwrap_err()
            .to_string();
        assert!(!error.contains("never-print-me"));
        assert!(error.contains("[redacted]"));
    }
}
