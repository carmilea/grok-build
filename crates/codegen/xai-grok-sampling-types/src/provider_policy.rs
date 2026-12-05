use serde::{Deserialize, Serialize};

use crate::ReasoningEffort;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PromptCacheTtl {
    #[serde(rename = "5m")]
    FiveMinutes,
    #[serde(rename = "1h")]
    OneHour,
    /// Clear an inherited TTL and use the provider's default.
    #[serde(rename = "default")]
    ServerDefault,
}

impl PromptCacheTtl {
    pub fn as_wire_str(self) -> Option<&'static str> {
        match self {
            Self::FiveMinutes => Some("5m"),
            Self::OneHour => Some("1h"),
            Self::ServerDefault => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptCachePolicy {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl: Option<PromptCacheTtl>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectKimiPolicy {
    pub prompt_cache: PromptCachePolicy,
    pub reasoning_effort: Option<ReasoningEffort>,
}

pub fn direct_kimi_policy(base_url: &str, model: &str) -> Option<DirectKimiPolicy> {
    let url = reqwest::Url::parse(base_url).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    if !matches!(host.as_str(), "api.moonshot.ai" | "api.moonshot.cn") {
        return None;
    }
    let model = model.to_ascii_lowercase();
    let Some(suffix) = model.strip_prefix("kimi-k3") else {
        return None;
    };
    if !suffix.is_empty() && !suffix.starts_with('.') && !suffix.starts_with('-') {
        return None;
    }
    Some(DirectKimiPolicy {
        prompt_cache: PromptCachePolicy {
            enabled: true,
            ttl: None,
        },
        reasoning_effort: Some(ReasoningEffort::Low),
    })
}

/// OpenAI-compatible cache keys are bounded to 64 characters. Hash long IDs so
/// distinct conversations with a common prefix retain distinct cache scopes.
pub fn normalize_prompt_cache_key(source: &str) -> String {
    if source.chars().count() <= 64 {
        return source.to_owned();
    }
    let digest = blake3::hash(source.as_bytes()).to_hex();
    let prefix: String = source.chars().take(55).collect();
    format!("{prefix}-{}", digest.get(..8).unwrap_or(digest.as_str()))
}
