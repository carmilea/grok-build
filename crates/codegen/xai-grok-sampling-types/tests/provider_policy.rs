use xai_grok_sampling_types::{
    ChatCompletionRequest, ChatCompletionResponse, PromptCachePolicy, PromptCacheTtl,
    ReasoningEffort, TokenUsage, direct_kimi_policy, normalize_prompt_cache_key,
};

#[test]
fn direct_kimi_k3_enables_cache_and_low_effort() {
    for host in ["api.moonshot.ai", "api.moonshot.cn", "API.MOONSHOT.AI"] {
        let policy = direct_kimi_policy(&format!("https://{host}/v1"), "kimi-k3.1-pro")
            .expect("direct K3 should have a policy");
        assert_eq!(
            policy.prompt_cache,
            PromptCachePolicy {
                enabled: true,
                ttl: None
            }
        );
        assert_eq!(policy.reasoning_effort, Some(ReasoningEffort::Low));
    }
}

#[test]
fn kimi_defaults_do_not_leak_to_gateways_or_k2() {
    assert!(direct_kimi_policy("https://gateway.example/v1", "kimi-k3").is_none());
    assert!(direct_kimi_policy("https://api.moonshot.ai/v1", "kimi-k2.7-code").is_none());
    assert!(direct_kimi_policy("https://api.moonshot.ai/v1", "kimi-k30").is_none());
    assert!(direct_kimi_policy("https://api.kimi.com/coding/v1", "kimi-k3").is_none());
}

#[test]
fn cache_key_is_stable_bounded_and_collision_resistant() {
    let long_a = format!("{}a", "x".repeat(100));
    let long_b = format!("{}b", "x".repeat(100));
    let a = normalize_prompt_cache_key(&long_a);
    assert_eq!(a, normalize_prompt_cache_key(&long_a));
    assert_eq!(a.chars().count(), 64);
    assert_ne!(a, normalize_prompt_cache_key(&long_b));
    assert_eq!(normalize_prompt_cache_key("session-123"), "session-123");
}

#[test]
fn cache_ttl_uses_documented_wire_values() {
    assert_eq!(
        serde_json::to_value(PromptCacheTtl::FiveMinutes).unwrap(),
        "5m"
    );
    assert_eq!(serde_json::to_value(PromptCacheTtl::OneHour).unwrap(), "1h");
    assert_eq!(
        serde_json::from_value::<PromptCacheTtl>(serde_json::json!("default")).unwrap(),
        PromptCacheTtl::ServerDefault
    );
}

#[test]
fn chat_request_serializes_cache_key_and_explicit_ttl() {
    let request = ChatCompletionRequest::new("kimi-k3", vec![])
        .with_prompt_cache("session-1", Some(PromptCacheTtl::OneHour));
    let json = serde_json::to_value(request).unwrap();
    assert_eq!(
        json.get("prompt_cache_key").and_then(|v| v.as_str()),
        Some("session-1")
    );
    assert_eq!(
        json.pointer("/prompt_cache_options/mode")
            .and_then(|v| v.as_str()),
        Some("implicit")
    );
    assert_eq!(
        json.pointer("/prompt_cache_options/ttl")
            .and_then(|v| v.as_str()),
        Some("1h")
    );

    let default_ttl = ChatCompletionRequest::new("kimi-k3", vec![])
        .with_prompt_cache("session-1", Some(PromptCacheTtl::ServerDefault));
    let json = serde_json::to_value(default_ttl).unwrap();
    assert!(json.get("prompt_cache_options").is_none());
}

#[test]
fn neon_chat_request_uses_reasoning_without_cache_extensions() {
    let request = ChatCompletionRequest::from(xai_grok_sampling_types::ConversationRequest {
        model: Some("gemini-4-neon".into()),
        reasoning_effort: Some(ReasoningEffort::Xhigh),
        ..Default::default()
    });
    let json = serde_json::to_value(request).unwrap();
    assert_eq!(
        json.get("model").and_then(|v| v.as_str()),
        Some("gemini-4-neon")
    );
    assert_eq!(
        json.get("reasoning_effort").and_then(|v| v.as_str()),
        Some("xhigh")
    );
    assert!(json.get("temperature").is_none());
    assert!(json.get("top_p").is_none());
    assert!(json.get("prompt_cache_key").is_none());
    assert!(json.get("prompt_cache_options").is_none());
}

#[test]
fn kimi_cache_write_tokens_join_normalized_usage() {
    let response: ChatCompletionResponse = serde_json::from_value(serde_json::json!({
        "id": "chat-1", "object": "chat.completion", "created": 0, "model": "kimi-k3",
        "choices": [],
        "usage": {
            "prompt_tokens": 1000, "completion_tokens": 50, "total_tokens": 1050,
            "prompt_tokens_details": {"cached_tokens": 700, "cache_write_tokens": 200}
        }
    }))
    .unwrap();
    let usage = TokenUsage::from(response.usage.unwrap());
    assert_eq!(usage.prompt_tokens, 1000);
    assert_eq!(usage.cached_prompt_tokens, 700);
    assert_eq!(usage.cache_creation_prompt_tokens, 200);
}
