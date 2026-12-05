use super::support::create_test_actor;
use xai_grok_sampling_types::{ConversationItem, ConversationRequest};

async fn run_request_with_hook(command: String) -> (ConversationRequest, Vec<ConversationItem>) {
    let temp = tempfile::tempdir().unwrap();
    let hook = serde_json::json!({
        "hooks": {"RequestBuild": [{"hooks": [{
            "type": "command", "command": command, "timeout": 2
        }]}]}
    });
    std::fs::write(temp.path().join("request.json"), hook.to_string()).unwrap();
    let (registry, errors) = xai_grok_hooks::discovery::load_hooks(Some(temp.path()), None);
    assert!(errors.is_empty(), "{errors:?}");
    let (gateway_tx, _gateway_rx) = tokio::sync::mpsc::unbounded_channel();
    let (persistence_tx, _persistence_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut actor = create_test_actor(0, 256_000, 85, gateway_tx, persistence_tx).await;
    actor.hook_resolved_workspace_root = "/tmp".into();
    *actor.hook_registry.borrow_mut() = Some(std::sync::Arc::new(registry));
    actor
        .chat_state_handle
        .replace_conversation(vec![ConversationItem::user("stored")]);
    let request = ConversationRequest {
        items: vec![ConversationItem::user("request")],
        model: Some("model-1".into()),
        ..ConversationRequest::default()
    };
    let transformed = actor
        .transform_request_context(request, "prompt-1", 0)
        .await;
    let stored = actor.chat_state_handle.get_conversation().await;
    // Keep the hook directory alive through process execution.
    drop(temp);
    (transformed, stored)
}

#[tokio::test(flavor = "current_thread")]
async fn request_build_real_shell_transform_detaches_request_from_stored_history() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let context =
                serde_json::to_value(vec![ConversationItem::user("transformed")]).unwrap();
            let output = serde_json::json!({"context": context}).to_string();
            assert!(serde_json::from_value::<Vec<ConversationItem>>(context.clone()).is_ok());
            let (request, stored) = run_request_with_hook(format!("printf '%s' '{output}'")).await;
            assert_eq!(serde_json::to_value(&request.items).unwrap(), context);
            assert_eq!(
                serde_json::to_value(&stored).unwrap(),
                serde_json::to_value(vec![ConversationItem::user("stored")]).unwrap()
            );
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn failing_request_build_real_shell_never_blocks_or_mutates_request() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (request, stored) =
                run_request_with_hook("echo expected-hook-failure >&2; exit 1".into()).await;
            assert_eq!(
                serde_json::to_value(&request.items).unwrap(),
                serde_json::to_value(vec![ConversationItem::user("request")]).unwrap()
            );
            assert_eq!(
                serde_json::to_value(&stored).unwrap(),
                serde_json::to_value(vec![ConversationItem::user("stored")]).unwrap()
            );
        })
        .await;
}
