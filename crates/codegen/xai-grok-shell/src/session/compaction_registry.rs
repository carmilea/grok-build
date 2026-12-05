use async_trait::async_trait;
use xai_grok_compaction::strategy::{
    BehaviorAdapter, CompactionError, CompactionOptions, CompactionOutput, CompactionStrategy,
    StrategyRegistry, SummaryAdapter, SummaryRequest,
};
use xai_grok_sampling_types::ConversationItem;

use super::SessionActor;

pub(super) struct ShellBehavior;

#[async_trait]
impl BehaviorAdapter<ConversationItem> for ShellBehavior {
    fn permits_replay(&self, _item: &ConversationItem) -> bool {
        // Stage 2 installs the replay-class adapter. The existing transport
        // sanitizers remain in force until then.
        true
    }
}

pub(super) struct NoSummary;

pub(super) struct ShellSummaryAdapter<'a, S, O> {
    pub sampler: &'a S,
    pub user_context: Option<String>,
    pub config: &'a xai_grok_compaction::FullReplaceConfig,
    pub observer: &'a O,
}

#[async_trait]
impl<S, O> SummaryAdapter<ConversationItem> for ShellSummaryAdapter<'_, S, O>
where
    S: xai_grok_compaction::CompactionSampler<Item = ConversationItem> + Send + Sync,
    O: xai_grok_compaction::FullReplaceObserver + Send + Sync,
{
    async fn summarize(
        &self,
        request: SummaryRequest<ConversationItem>,
    ) -> Result<String, CompactionError> {
        let mut source = request.source;
        source.extend(request.prior_summaries.into_iter().map(|summary| {
            <ConversationItem as xai_grok_compaction::CompactionItemFactory>::new_user_meta(summary)
        }));
        let instruction = match request.strategy {
            CompactionStrategy::Handoff => {
                "Produce a handoff brief with goal, state, decisions, and next steps."
            }
            CompactionStrategy::Hierarchical => {
                "Synthesize the grounded segment summaries into one parent summary."
            }
            _ => "Summarize only facts supported by the source conversation.",
        };
        let user_context = Some(match self.user_context.as_deref() {
            Some(context) => format!("{context}\n\n{instruction}"),
            None => instruction.to_string(),
        });
        xai_grok_compaction::sample_full_replace_summary(
            self.sampler,
            &source,
            user_context.as_deref(),
            self.config,
            self.observer,
        )
        .await
        .map(|summary| summary.summary)
        .map_err(|error| CompactionError::Adapter(error.to_string()))
    }
}

#[async_trait]
impl SummaryAdapter<ConversationItem> for NoSummary {
    async fn summarize(
        &self,
        _request: SummaryRequest<ConversationItem>,
    ) -> Result<String, CompactionError> {
        Err(CompactionError::Adapter(
            "no-model strategy unexpectedly requested a summary".into(),
        ))
    }
}

impl SessionActor {
    pub(super) async fn registry_only_compaction(
        &self,
        strategy: CompactionStrategy,
        history: &[ConversationItem],
    ) -> Result<Option<CompactionOutput<ConversationItem>>, CompactionError> {
        if !matches!(
            strategy,
            CompactionStrategy::Evict | CompactionStrategy::Native
        ) {
            return Ok(None);
        }
        let ledger_json = self.session_ledger.lock().await.snapshot_json();
        let options = CompactionOptions {
            ledger_json,
            ..Default::default()
        };
        StrategyRegistry
            .compact(strategy, history, &options, &ShellBehavior, &NoSummary)
            .await
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use xai_grok_compaction::CompactionItemFactory;
    use xai_grok_compaction::strategy::{RegistryItem, latest_unanswered_round_start};
    use xai_grok_sampling_types::{ToolCall, ToolResultItem};

    use super::*;

    fn history() -> Vec<ConversationItem> {
        vec![
            ConversationItem::system("system"),
            ConversationItem::user("keep this prose verbatim"),
            ConversationItem::assistant_tool_calls(vec![ToolCall {
                id: "old".into(),
                name: "read_file".into(),
                arguments: "{\"target_file\":\"lib.rs\"}".into(),
                thought_signature: None,
            }]),
            ConversationItem::ToolResult(ToolResultItem {
                tool_call_id: "old".into(),
                content: "old source".into(),
                images: Vec::new(),
            }),
            ConversationItem::assistant("keep this code decision"),
            ConversationItem::assistant_tool_calls(vec![ToolCall {
                id: "pending".into(),
                name: "run_tests".into(),
                arguments: "{}".into(),
                thought_signature: None,
            }]),
        ]
    }

    #[tokio::test]
    async fn real_conversation_evict_protects_pending_round_and_carries_ledger() {
        let history = history();
        let ledger = "{\"objective\":\"unchanged bytes\"}".to_string();
        let output = StrategyRegistry
            .compact(
                CompactionStrategy::Evict,
                &history,
                &CompactionOptions {
                    ledger_json: Some(ledger.clone()),
                    ..Default::default()
                },
                &ShellBehavior,
                &NoSummary,
            )
            .await
            .unwrap();
        assert_eq!(output.removed.ledger_json, Some(ledger));
        assert!(
            output
                .history
                .iter()
                .any(|item| item.text_content() == "keep this prose verbatim")
        );
        assert!(
            output
                .history
                .iter()
                .any(|item| item.text_content() == "keep this code decision")
        );
        assert!(
            !output
                .history
                .iter()
                .any(|item| item.tool_result_id() == Some("old"))
        );
        let protected = latest_unanswered_round_start(&history).unwrap();
        let protected_len = history.len() - protected;
        let actual = &output.history[output.history.len() - protected_len..];
        assert_eq!(
            serde_json::to_vec(actual).unwrap(),
            serde_json::to_vec(&history[protected..]).unwrap()
        );
    }

    #[tokio::test]
    async fn real_conversation_native_unsupported_cannot_mutate_history() {
        let history = history();
        let before = serde_json::to_vec(&history).unwrap();
        let error = StrategyRegistry
            .compact(
                CompactionStrategy::Native,
                &history,
                &CompactionOptions::default(),
                &ShellBehavior,
                &NoSummary,
            )
            .await
            .unwrap_err();
        assert_eq!(error, CompactionError::UnsupportedNative);
        assert_eq!(serde_json::to_vec(&history).unwrap(), before);
    }

    #[test]
    fn ledger_metadata_constructor_is_compaction_meta() {
        let item = ConversationItem::new_system_reminder("ledger".into());
        assert!(matches!(item, ConversationItem::User(_)));
    }
}
