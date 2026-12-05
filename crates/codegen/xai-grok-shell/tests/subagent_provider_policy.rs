#![cfg(feature = "test-support")]

#[path = "acp_harness/mod.rs"]
mod acp_harness;
#[path = "perf_harness/mod.rs"]
mod perf_harness;
#[path = "subagent_sweep_support/mod.rs"]
mod support;

use acp_harness::{SubagentFinishedRecorder, connect_and_auth, new_session, prompt_turn};
use agent_client_protocol::{self as acp, Agent as _};
use serde_json::json;
use xai_grok_shell::session::usage_file::SessionUsageFile;
use xai_grok_test_support::{ScriptedResponse, SseEvent};

fn text_response_for_model(text: &str, model: &str) -> ScriptedResponse {
    let chunk = |delta, finish_reason| {
        SseEvent::data(
            json!({
                "id":"chatcmpl-provider", "object":"chat.completion.chunk", "created":0,
                "model":model,
                "choices":[{"index":0,"delta":delta,"finish_reason":finish_reason}]
            })
            .to_string(),
        )
    };
    ScriptedResponse::sse(vec![
        chunk(json!({"role":"assistant", "content":text}), json!(null)),
        chunk(json!({}), json!("stop")),
        SseEvent::data(
            json!({
                "id":"usage", "object":"chat.completion.chunk", "created":0,
                "model":model, "choices":[],
                "usage":{"prompt_tokens":40,"completion_tokens":5,"total_tokens":45}
            })
            .to_string(),
        ),
        SseEvent::data("[DONE]"),
    ])
}

fn spawn_kimi_response() -> ScriptedResponse {
    let args = json!({
        "description": "non-Grok provider integration",
        "prompt": "child-only-task-marker",
        "subagent_type": "general-purpose",
        "model": "kimi",
        "background": false,
    });
    ScriptedResponse::sse(vec![
        support::chat_chunk(
            json!({
                "role":"assistant", "content":null, "tool_calls":[{
                    "index":0, "id":"call-kimi", "type":"function",
                    "function":{"name":"spawn_subagent", "arguments":args.to_string()}
                }]
            }),
            json!(null),
        ),
        support::chat_chunk(json!({}), json!("tool_calls")),
        SseEvent::data("[DONE]"),
    ])
}

#[test]
fn real_subagent_spawn_uses_pinned_kimi_wire_policy_and_parent_rollup() {
    acp_harness::run_agent_test(|cwd, mock| async move {
        let config = format!(
            r#"[subagents]
enabled = true

[model.test-model]
model = "test-model"
base_url = "{}"
api_backend = "chat_completions"
context_window = 131072

[model.kimi]
model = "kimi-k3.1-pro"
base_url = "{}"
api_key = "kimi-test-key"
api_backend = "chat_completions"
context_window = 262144
prompt_cache_key = true
prompt_cache_ttl = "1h"
reasoning_effort = "high"
"#,
            mock.url().trim_end_matches('/'),
            mock.url().trim_end_matches('/')
        );
        let home = std::env::var_os("GROK_HOME").expect("isolated home");
        std::fs::write(std::path::Path::new(&home).join("config.toml"), config).unwrap();
        let _spawn = mock.expect_response(
            "spawn-kimi",
            xai_grok_test_support::InferenceRequestMatcher::foreground_containing(
                xai_grok_test_support::InferenceEndpoint::ChatCompletions,
                "parent-private-history-marker",
            ),
            spawn_kimi_response(),
        );
        let _child = mock.expect_response(
            "kimi-child",
            xai_grok_test_support::InferenceRequestMatcher::foreground_containing(
                xai_grok_test_support::InferenceEndpoint::ChatCompletions,
                "child-only-task-marker",
            ),
            text_response_for_model("child done", "kimi-k3.1-pro"),
        );

        let recorder = SubagentFinishedRecorder::default();
        let (conn, _) = connect_and_auth(recorder.clone(), "provider-policy-e2e").await;
        let session = new_session(&conn, &cwd).await;
        conn.set_session_model(acp::SetSessionModelRequest::new(
            session.clone(),
            acp::ModelId::new("test-model"),
        ))
        .await
        .expect("select injected parent model");
        prompt_turn(&conn, &session, "parent-private-history-marker").await;

        let child = mock
            .requests()
            .into_iter()
            .filter(|entry| entry.method == "POST" && entry.path == "/v1/chat/completions")
            .filter(support::is_foreground)
            .filter_map(|entry| entry.body)
            .find(|body| support::has_user_prompt(body, "child-only-task-marker"))
            .unwrap_or_else(|| {
                let requests = mock.requests();
                let models = requests
                    .iter()
                    .filter_map(|entry| entry.body.as_ref())
                    .map(|body| body.get("model").cloned())
                    .collect::<Vec<_>>();
                let tools = requests
                    .iter()
                    .filter_map(|entry| entry.body.as_ref())
                    .flat_map(|body| {
                        body.get("tools")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default()
                    })
                    .filter_map(|tool| {
                        tool.pointer("/function/name")
                            .and_then(|v| v.as_str())
                            .map(str::to_owned)
                    })
                    .collect::<Vec<_>>();
                panic!(
                    "real child request missing; models={models:?}; tools={tools:?}\n{}",
                    mock.request_log_summary()
                )
            });
        assert_eq!(
            child.get("model").and_then(|v| v.as_str()),
            Some("kimi-k3.1-pro")
        );
        assert!(
            child
                .get("prompt_cache_key")
                .and_then(|v| v.as_str())
                .is_some(),
            "child cache key missing; cache_options={} effort={}",
            child
                .get("prompt_cache_options")
                .cloned()
                .unwrap_or_default(),
            child.get("reasoning_effort").cloned().unwrap_or_default()
        );
        assert_eq!(
            child
                .pointer("/prompt_cache_options/ttl")
                .and_then(|v| v.as_str()),
            Some("1h")
        );
        assert_eq!(
            child.get("reasoning_effort").and_then(|v| v.as_str()),
            Some("high")
        );
        assert!(!support::has_user_prompt(
            &child,
            "parent-private-history-marker"
        ));
        assert!(
            mock.requests()
                .iter()
                .filter_map(|entry| entry.body.as_ref())
                .any(|body| body.to_string().contains("child done")),
            "scripted child output was not consumed"
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let totals = loop {
            let usage = SessionUsageFile::load_for_session(session.0.as_ref()).unwrap();
            let ready = match usage {
                xai_grok_shell::session::usage_file::UsageLoad::Ready(file) => {
                    Some(file.session.clone())
                }
                _ => None,
            };
            if let Some(totals) = ready {
                if totals.model_usage.contains_key("kimi-k3.1-pro") {
                    break totals;
                }
                if std::time::Instant::now() >= deadline {
                    panic!("child model rollup missing; totals={totals:?}");
                }
            }
            if std::time::Instant::now() >= deadline {
                panic!("parent usage missing");
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        };
        let child_usage = totals
            .model_usage
            .get("kimi-k3.1-pro")
            .unwrap_or_else(|| panic!("child model rollup missing; totals={totals:?}"));
        assert!(child_usage.input_tokens > 0);
        assert!(child_usage.output_tokens > 0);
    });
}
