use xai_grok_sampling_types::{
    ConversationItem, ConversationRequest, SyntheticReason, synthesized_reasoning_item,
};

use super::support::{build_actor, running_task_stub};
use crate::agent::profile::{ModelSwitchConfig, ModelSwitchReasoning, ReasoningReplayClass};
use crate::session::SwitchContextWindow;
use crate::session::acp_session::SessionActor;
use crate::session::replay_projection::{ModelSwitchReplay, ReplayBehavior};

fn behavior(family: &str, mode: ModelSwitchReasoning) -> ReplayBehavior {
    ReplayBehavior {
        family: family.to_owned(),
        reasoning_replay: if family == "anthropic" {
            ReasoningReplayClass::Signed
        } else {
            ReasoningReplayClass::Encrypted
        },
        model_switch: ModelSwitchConfig {
            reasoning: mode,
            note_max_tokens: 96,
        },
    }
}

fn switch(
    mode: ModelSwitchReasoning,
    previous: &str,
    incoming: &str,
) -> crate::session::SessionModelSwitch {
    crate::session::SessionModelSwitch {
        sampling_config: xai_grok_sampler::SamplerConfig {
            model: incoming.to_owned(),
            context_window: 256_000,
            ..Default::default()
        },
        use_concise: false,
        is_family_switch: true,
        replay: Some(ModelSwitchReplay {
            previous: behavior(previous, ModelSwitchReasoning::Note),
            incoming: behavior(incoming, mode),
        }),
        apply_prompt_override: false,
        skip_prompt_rewrite: true,
        auto_compact_threshold_percent: 85,
        system_prompt_label: xai_grok_agent::DEFAULT_SYSTEM_PROMPT_LABEL.to_owned(),
        context_window_selection: SwitchContextWindow::Set(None),
        supported_context_windows: Vec::new(),
    }
}

fn handoffs(items: &[ConversationItem]) -> usize {
    items
        .iter()
        .filter(|item| {
            matches!(item, ConversationItem::User(user)
            if user.synthetic_reason == SyntheticReason::ModelSwitchHandoff)
        })
        .count()
}

fn projected_reasoning(actor: &SessionActor, canonical: &[ConversationItem]) -> Vec<String> {
    actor
        .apply_replay_projection(ConversationRequest::from_items(canonical.to_vec()))
        .items
        .iter()
        .filter_map(|item| match item {
            ConversationItem::Reasoning(reasoning) => {
                Some(xai_grok_sampling_types::reasoning_item_text(reasoning))
            }
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn session_cross_family_drop_note_and_text_project_without_rewriting_native_jsonl() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for mode in [
                ModelSwitchReasoning::Drop,
                ModelSwitchReasoning::Note,
                ModelSwitchReasoning::Text,
            ] {
                let (actor, _gateway_rx) = build_actor().await;
                actor.chat_state_handle.replace_conversation(vec![
                    ConversationItem::user("hello"),
                    ConversationItem::Reasoning(synthesized_reasoning_item("native reasoning")),
                    ConversationItem::assistant("answer"),
                ]);
                actor
                    .handle_set_session_model(switch(mode, "xai", "anthropic"))
                    .await
                    .expect("handoff switch succeeds");
                let canonical = actor.chat_state_handle.get_conversation().await;
                assert_eq!(
                    canonical
                        .iter()
                        .filter(|item| matches!(item, ConversationItem::Reasoning(_)))
                        .count(),
                    1
                );
                let expected_handoffs = usize::from(mode != ModelSwitchReasoning::Drop);
                assert_eq!(handoffs(&canonical), expected_handoffs);
                assert!(projected_reasoning(&actor, &canonical).is_empty());
                let jsonl = canonical
                    .iter()
                    .map(|item| serde_json::to_string(item).unwrap())
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(jsonl.contains("native reasoning"));
                if mode == ModelSwitchReasoning::Text {
                    assert!(jsonl.contains("<previous-model-reasoning>"));
                }
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn session_switch_back_restores_only_original_family_native_replay() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (actor, _gateway_rx) = build_actor().await;
            actor.chat_state_handle.replace_conversation(vec![
                ConversationItem::user("hello"),
                ConversationItem::Reasoning(synthesized_reasoning_item("from xai")),
                ConversationItem::assistant("first"),
            ]);
            actor
                .handle_set_session_model(switch(ModelSwitchReasoning::Drop, "xai", "openai"))
                .await
                .unwrap();
            let mut canonical = actor.chat_state_handle.get_conversation().await;
            canonical.extend([
                ConversationItem::Reasoning(synthesized_reasoning_item("from openai")),
                ConversationItem::assistant("second"),
            ]);
            actor.chat_state_handle.replace_conversation(canonical);
            actor
                .handle_set_session_model(switch(ModelSwitchReasoning::Drop, "openai", "xai"))
                .await
                .unwrap();
            let canonical = actor.chat_state_handle.get_conversation().await;
            assert_eq!(projected_reasoning(&actor, &canonical), vec!["from xai"]);
            assert_eq!(
                canonical
                    .iter()
                    .filter(|item| matches!(item, ConversationItem::Reasoning(_)))
                    .count(),
                2
            );
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn handoff_switch_disables_legacy_lossy_compaction() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (actor, _gateway_rx) = build_actor().await;
            actor.chat_state_handle.replace_conversation(vec![
                ConversationItem::user("hello"),
                ConversationItem::Reasoning(synthesized_reasoning_item("keep natively")),
                ConversationItem::assistant("answer"),
            ]);
            let server = xai_grok_test_support::MockInferenceServer::start()
                .await
                .expect("mock inference server");
            let mut request = switch(ModelSwitchReasoning::Note, "xai", "anthropic");
            request.sampling_config.base_url = server.url();
            actor.handle_set_session_model(request).await.unwrap();
            assert!(
                server.requests().is_empty(),
                "handoff replaces the old compaction sample"
            );
            assert_eq!(
                handoffs(&actor.chat_state_handle.get_conversation().await),
                1
            );
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn in_flight_switch_defers_handoff_until_next_turn_boundary() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (actor, _gateway_rx) = build_actor().await;
            actor.chat_state_handle.replace_conversation(vec![
                ConversationItem::user("hello"),
                ConversationItem::Reasoning(synthesized_reasoning_item("in-flight reasoning")),
                ConversationItem::assistant("working"),
            ]);
            actor.state.lock().await.running_task = Some(running_task_stub("running"));
            actor
                .handle_set_session_model(switch(ModelSwitchReasoning::Note, "xai", "openai"))
                .await
                .unwrap();
            assert_eq!(
                handoffs(&actor.chat_state_handle.get_conversation().await),
                0
            );
            assert!(actor.replay_projection.borrow().has_pending_handoff());

            actor.state.lock().await.running_task = None;
            actor.flush_deferred_model_switch_handoff().await;
            actor.flush_deferred_model_switch_handoff().await;
            let canonical = actor.chat_state_handle.get_conversation().await;
            assert_eq!(handoffs(&canonical), 1, "next boundary writes exactly once");
            assert_eq!(
                canonical
                    .iter()
                    .filter(|item| matches!(item, ConversationItem::Reasoning(_)))
                    .count(),
                1
            );
            assert!(projected_reasoning(&actor, &canonical).is_empty());
        })
        .await;
}
