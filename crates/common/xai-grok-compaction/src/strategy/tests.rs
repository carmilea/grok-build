use std::sync::Mutex;

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    kind: RegistryItemKind,
    text: String,
    calls: Vec<String>,
    result: Option<String>,
    replay: bool,
}

impl Item {
    fn new(kind: RegistryItemKind, text: &str) -> Self {
        Self {
            kind,
            text: text.into(),
            calls: Vec::new(),
            result: None,
            replay: true,
        }
    }

    fn call(id: &str, text: &str) -> Self {
        Self {
            calls: vec![id.into()],
            ..Self::new(RegistryItemKind::Assistant, text)
        }
    }

    fn result(id: &str, text: &str) -> Self {
        Self {
            result: Some(id.into()),
            ..Self::new(RegistryItemKind::ToolResult, text)
        }
    }
}

impl RegistryItem for Item {
    fn kind(&self) -> RegistryItemKind {
        self.kind
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn tool_call_ids(&self) -> Vec<String> {
        self.calls.clone()
    }

    fn tool_result_id(&self) -> Option<&str> {
        self.result.as_deref()
    }

    fn verbatim_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn metadata_item(text: String) -> Self {
        Self::new(RegistryItemKind::User, &text)
    }
}

#[derive(Default)]
struct EchoSummary {
    calls: Mutex<Vec<CompactionStrategy>>,
}

#[async_trait]
impl SummaryAdapter<Item> for EchoSummary {
    async fn summarize(&self, request: SummaryRequest<Item>) -> Result<String, CompactionError> {
        self.calls.lock().unwrap().push(request.strategy);
        Ok(request
            .source
            .iter()
            .filter(|item| !item.text.is_empty())
            .map(|item| format!("Observed {}", item.text))
            .collect::<Vec<_>>()
            .join("\n\n"))
    }
}

struct Behavior {
    native: bool,
}

#[async_trait]
impl BehaviorAdapter<Item> for Behavior {
    fn permits_replay(&self, item: &Item) -> bool {
        item.replay
    }

    async fn compact_native(
        &self,
        history: &[Item],
        _options: &CompactionOptions,
    ) -> Result<Vec<Item>, CompactionError> {
        if !self.native {
            return Err(CompactionError::UnsupportedNative);
        }
        Ok(history.to_vec())
    }
}

fn tool_heavy_history() -> Vec<Item> {
    let mut history = vec![Item::new(RegistryItemKind::System, "system rules")];
    for index in 0..12 {
        history.push(Item::new(
            RegistryItemKind::User,
            &format!("implement feature {index} in module alpha"),
        ));
        history.push(Item::call(
            &format!("call-{index}"),
            &format!("inspect module alpha {index}"),
        ));
        history.push(Item::result(
            &format!("call-{index}"),
            &format!("source code evidence {index}"),
        ));
        history.push(Item::new(
            RegistryItemKind::Assistant,
            &format!("verified implementation {index}"),
        ));
    }
    history
}

fn options() -> CompactionOptions {
    CompactionOptions {
        tail_tokens: 16,
        transcript_location: Some("/session/updates.jsonl".into()),
        segments_location: Some("/session/compaction".into()),
        ledger_json: Some("{\"objective\":\"preserve me verbatim\"}".into()),
    }
}

#[tokio::test]
async fn every_model_strategy_passes_shared_invariants_for_tool_heavy_history() {
    for strategy in [
        CompactionStrategy::Summary,
        CompactionStrategy::Transcript,
        CompactionStrategy::Segments,
        CompactionStrategy::Handoff,
        CompactionStrategy::Evict,
        CompactionStrategy::Hierarchical,
    ] {
        let history = tool_heavy_history();
        let output = StrategyRegistry
            .compact(
                strategy,
                &history,
                &options(),
                &Behavior { native: false },
                &EchoSummary::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("{strategy}: {error}"));
        validate_output(
            &history,
            latest_unanswered_round_start(&history),
            &output,
            &Behavior { native: false },
        )
        .unwrap();
        assert_eq!(output.removed.ledger_json, options().ledger_json);
        assert!(output.history.len() < history.len(), "{strategy}");
    }
}

#[tokio::test]
async fn native_success_and_unsupported_both_preserve_history() {
    let history = tool_heavy_history();
    for native in [false, true] {
        let before = history.clone();
        let result = StrategyRegistry
            .compact(
                CompactionStrategy::Native,
                &history,
                &options(),
                &Behavior { native },
                &EchoSummary::default(),
            )
            .await;
        if native {
            assert_eq!(result.unwrap().history, before);
        } else {
            assert_eq!(result.unwrap_err(), CompactionError::UnsupportedNative);
        }
        assert_eq!(history, before);
    }
}

#[tokio::test]
async fn latest_pending_round_and_its_reasoning_are_verbatim_for_every_strategy() {
    for strategy in CompactionStrategy::ALL {
        let mut history = tool_heavy_history();
        history.push(Item::new(RegistryItemKind::Reasoning, "sealed reasoning"));
        history.push(Item::call("pending", "run final verification"));
        let protected = history[history.len() - 2..].to_vec();
        let result = StrategyRegistry
            .compact(
                strategy,
                &history,
                &options(),
                &Behavior { native: false },
                &EchoSummary::default(),
            )
            .await;
        if strategy == CompactionStrategy::Native {
            assert_eq!(result.unwrap_err(), CompactionError::UnsupportedNative);
            continue;
        }
        let output = result.unwrap();
        assert_eq!(&output.history[output.history.len() - 2..], protected);
        validate_output(
            &history,
            latest_unanswered_round_start(&history),
            &output,
            &Behavior { native: false },
        )
        .unwrap();
    }
}

#[tokio::test]
async fn invalid_replay_and_ungrounded_output_fail_before_commit() {
    let mut history = tool_heavy_history();
    let retained = history.len() - 1;
    history[retained].replay = false;
    let error = StrategyRegistry
        .compact(
            CompactionStrategy::Summary,
            &history,
            &options(),
            &Behavior { native: false },
            &EchoSummary::default(),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, CompactionError::Invariant(_)));

    struct Hallucination;
    #[async_trait]
    impl SummaryAdapter<Item> for Hallucination {
        async fn summarize(
            &self,
            _request: SummaryRequest<Item>,
        ) -> Result<String, CompactionError> {
            Ok("invented zebra nebula deployment".into())
        }
    }
    assert_eq!(
        StrategyRegistry
            .compact(
                CompactionStrategy::Handoff,
                &history,
                &options(),
                &Behavior { native: false },
                &Hallucination,
            )
            .await
            .unwrap_err(),
        CompactionError::UngroundedSummary
    );
}

#[test]
fn grounding_is_deterministic_and_drops_unsupported_paragraphs() {
    let source = vec![
        Item::new(RegistryItemKind::User, "fix parser overflow in lexer"),
        Item::new(RegistryItemKind::Assistant, "added bounds validation"),
    ];
    let raw = "Fixed parser overflow in lexer.\n\nThe lunar yacht is polished.\n\nAdded bounds validation.";
    let first = ground_summary(raw, &source);
    let second = ground_summary(raw, &source);
    assert_eq!(first, second);
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].source_indices, vec![0]);
    assert_eq!(first[1].source_indices, vec![1]);
}

#[test]
fn evict_keeps_prose_and_code_while_removing_complete_tool_pairs() {
    let history = tool_heavy_history();
    let output = evict_tool_rounds(&history, None);
    assert!(
        output
            .iter()
            .all(|item| item.calls.is_empty() && item.result.is_none())
    );
    assert!(
        output
            .iter()
            .any(|item| item.text == "verified implementation 11")
    );
    assert!(
        output
            .iter()
            .any(|item| item.text == "implement feature 0 in module alpha")
    );
}

#[tokio::test]
async fn hierarchical_runs_segment_passes_then_an_indexed_parent_pass() {
    let summary = EchoSummary::default();
    StrategyRegistry
        .compact(
            CompactionStrategy::Hierarchical,
            &tool_heavy_history(),
            &options(),
            &Behavior { native: false },
            &summary,
        )
        .await
        .unwrap();
    let calls = summary.calls.lock().unwrap();
    assert_eq!(calls.last(), Some(&CompactionStrategy::Hierarchical));
    assert!(calls.len() >= 3);
}

#[derive(Clone, Copy)]
enum ReplayClass {
    Signed,
    Encrypted,
    VisibleRequired,
    VisibleIgnored,
    VisibleForbidden,
    None,
}

struct ReplayBehavior(ReplayClass);

#[async_trait]
impl BehaviorAdapter<Item> for ReplayBehavior {
    fn permits_replay(&self, item: &Item) -> bool {
        if item.kind != RegistryItemKind::Reasoning {
            return true;
        }
        match self.0 {
            ReplayClass::Signed => item.text == "signed",
            ReplayClass::Encrypted => item.text == "encrypted",
            ReplayClass::VisibleRequired | ReplayClass::VisibleIgnored => item.text == "visible",
            ReplayClass::VisibleForbidden | ReplayClass::None => false,
        }
    }
}

#[tokio::test]
async fn reasoning_heavy_histories_validate_under_every_replay_class() {
    for (class, reasoning) in [
        (ReplayClass::Signed, "signed"),
        (ReplayClass::Encrypted, "encrypted"),
        (ReplayClass::VisibleRequired, "visible"),
        (ReplayClass::VisibleIgnored, "visible"),
    ] {
        for strategy in [
            CompactionStrategy::Summary,
            CompactionStrategy::Transcript,
            CompactionStrategy::Segments,
            CompactionStrategy::Handoff,
            CompactionStrategy::Evict,
            CompactionStrategy::Hierarchical,
        ] {
            let mut history = tool_heavy_history();
            history.push(Item::new(RegistryItemKind::Reasoning, reasoning));
            history.push(Item::call("pending", "protected verification"));
            let output = StrategyRegistry
                .compact(
                    strategy,
                    &history,
                    &options(),
                    &ReplayBehavior(class),
                    &EchoSummary::default(),
                )
                .await
                .unwrap();
            validate_output(
                &history,
                latest_unanswered_round_start(&history),
                &output,
                &ReplayBehavior(class),
            )
            .unwrap();
        }
    }
    for class in [ReplayClass::VisibleForbidden, ReplayClass::None] {
        let history = vec![
            Item::new(RegistryItemKind::System, "system rules"),
            Item::new(RegistryItemKind::User, "retained visible task"),
            Item::new(RegistryItemKind::Reasoning, "visible"),
        ];
        let mut protected = history;
        protected.push(Item::call("pending", "protected verification"));
        let result = StrategyRegistry
            .compact(
                CompactionStrategy::Summary,
                &protected,
                &options(),
                &ReplayBehavior(class),
                &EchoSummary::default(),
            )
            .await;
        assert!(matches!(result, Err(CompactionError::Invariant(_))));
    }
}
