//! Closed strategy registry and the safety contract shared by every strategy.
//!
//! Behavior-specific replay and provider-native compaction stay behind
//! [`BehaviorAdapter`]. Hosts commit [`CompactionOutput::history`] only after
//! `compact` returns successfully; errors never return a partially rewritten history.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactionStrategy {
    Summary,
    Transcript,
    Segments,
    Handoff,
    Evict,
    Native,
    Hierarchical,
}

impl CompactionStrategy {
    pub const ALL: [Self; 7] = [
        Self::Summary,
        Self::Transcript,
        Self::Segments,
        Self::Handoff,
        Self::Evict,
        Self::Native,
        Self::Hierarchical,
    ];

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "summary" => Some(Self::Summary),
            "transcript" => Some(Self::Transcript),
            "segments" => Some(Self::Segments),
            "handoff" => Some(Self::Handoff),
            "evict" => Some(Self::Evict),
            "native" => Some(Self::Native),
            "hierarchical" => Some(Self::Hierarchical),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Transcript => "transcript",
            Self::Segments => "segments",
            Self::Handoff => "handoff",
            Self::Evict => "evict",
            Self::Native => "native",
            Self::Hierarchical => "hierarchical",
        }
    }

    const fn uses_summary(self) -> bool {
        matches!(
            self,
            Self::Summary | Self::Transcript | Self::Segments | Self::Handoff | Self::Hierarchical
        )
    }
}

impl fmt::Display for CompactionStrategy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryItemKind {
    System,
    User,
    Assistant,
    ToolResult,
    Reasoning,
    Other,
}

/// Structural view required by the registry. `verbatim_eq` must compare every
/// replay-relevant field, including encrypted reasoning and tool arguments.
pub trait RegistryItem: Clone + Send + Sync + 'static {
    fn kind(&self) -> RegistryItemKind;
    fn text(&self) -> String;
    fn tool_call_ids(&self) -> Vec<String> {
        Vec::new()
    }
    fn tool_result_id(&self) -> Option<&str> {
        None
    }
    fn verbatim_eq(&self, other: &Self) -> bool;
    fn metadata_item(text: String) -> Self;
}

#[derive(Debug, Clone)]
pub struct CompactionOptions {
    /// Approximate budget for the verbatim recent tail, in tokens.
    pub tail_tokens: usize,
    pub transcript_location: Option<String>,
    pub segments_location: Option<String>,
    /// Serialized mechanical ledger. It is returned byte-for-byte and is never
    /// supplied as evidence for generated summary entries.
    pub ledger_json: Option<String>,
}

impl Default for CompactionOptions {
    fn default() -> Self {
        Self {
            tail_tokens: 4_096,
            transcript_location: None,
            segments_location: None,
            ledger_json: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SummaryRequest<I> {
    pub strategy: CompactionStrategy,
    pub source: Vec<I>,
    /// Hierarchical pass two receives the grounded per-segment summaries here.
    pub prior_summaries: Vec<String>,
}

#[async_trait]
pub trait SummaryAdapter<I: RegistryItem>: Send + Sync {
    async fn summarize(&self, request: SummaryRequest<I>) -> Result<String, CompactionError>;
}

/// Stage 2 supplies the concrete implementation. Until then the default native
/// method fails closed and replay accepts only items the host declares valid.
#[async_trait]
pub trait BehaviorAdapter<I: RegistryItem>: Send + Sync {
    fn permits_replay(&self, item: &I) -> bool;

    async fn compact_native(
        &self,
        _history: &[I],
        _options: &CompactionOptions,
    ) -> Result<Vec<I>, CompactionError> {
        Err(CompactionError::UnsupportedNative)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroundedSummary {
    pub text: String,
    /// Zero-based indices into the exact source slice supplied to the summarizer.
    pub source_indices: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct RemovalRecord {
    pub strategy: CompactionStrategy,
    pub removed_items: usize,
    pub summaries: Vec<GroundedSummary>,
    pub ledger_json: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CompactionOutput<I> {
    pub history: Vec<I>,
    pub removed: RemovalRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompactionError {
    #[error("native compaction is unsupported by the active behavior; history is unchanged")]
    UnsupportedNative,
    #[error("compaction produced no source-grounded summary entries; history is unchanged")]
    UngroundedSummary,
    #[error("compaction invariant failed: {0}; history is unchanged")]
    Invariant(String),
    #[error("compaction adapter failed: {0}; history is unchanged")]
    Adapter(String),
}

#[derive(Debug, Default, Clone, Copy)]
pub struct StrategyRegistry;

impl StrategyRegistry {
    pub fn strategies(&self) -> &'static [CompactionStrategy; 7] {
        &CompactionStrategy::ALL
    }

    pub async fn compact<I, B, S>(
        &self,
        strategy: CompactionStrategy,
        history: &[I],
        options: &CompactionOptions,
        behavior: &B,
        summarizer: &S,
    ) -> Result<CompactionOutput<I>, CompactionError>
    where
        I: RegistryItem,
        B: BehaviorAdapter<I>,
        S: SummaryAdapter<I>,
    {
        let protected_start = latest_unanswered_round_start(history);
        let output = match strategy {
            CompactionStrategy::Native => {
                let compacted = behavior.compact_native(history, options).await?;
                CompactionOutput {
                    history: compacted,
                    removed: RemovalRecord {
                        strategy,
                        removed_items: 0,
                        summaries: Vec::new(),
                        ledger_json: options.ledger_json.clone(),
                    },
                }
            }
            CompactionStrategy::Evict => {
                let compacted = evict_tool_rounds(history, protected_start);
                CompactionOutput {
                    removed: RemovalRecord {
                        strategy,
                        removed_items: history.len().saturating_sub(compacted.len()),
                        summaries: Vec::new(),
                        ledger_json: options.ledger_json.clone(),
                    },
                    history: compacted,
                }
            }
            _ if strategy.uses_summary() => {
                self.summarize(strategy, history, protected_start, options, summarizer)
                    .await?
            }
            _ => unreachable!(),
        };
        validate_output(history, protected_start, &output, behavior)?;
        Ok(output)
    }

    async fn summarize<I, S>(
        &self,
        strategy: CompactionStrategy,
        history: &[I],
        protected_start: Option<usize>,
        options: &CompactionOptions,
        summarizer: &S,
    ) -> Result<CompactionOutput<I>, CompactionError>
    where
        I: RegistryItem,
        S: SummaryAdapter<I>,
    {
        let body_end = protected_start.unwrap_or(history.len());
        let (source_start, tail_start) = summary_bounds(history, body_end, options.tail_tokens);
        let source = history
            .get(source_start..tail_start)
            .unwrap_or_default()
            .to_vec();
        if source.is_empty() {
            return Ok(CompactionOutput {
                history: history.to_vec(),
                removed: RemovalRecord {
                    strategy,
                    removed_items: 0,
                    summaries: Vec::new(),
                    ledger_json: options.ledger_json.clone(),
                },
            });
        }

        let mut grounded = if strategy == CompactionStrategy::Hierarchical {
            let mut segment_summaries = Vec::new();
            for chunk in source.chunks(12) {
                let raw = summarizer
                    .summarize(SummaryRequest {
                        strategy: CompactionStrategy::Segments,
                        source: chunk.to_vec(),
                        prior_summaries: Vec::new(),
                    })
                    .await?;
                let entries = ground_summary(&raw, chunk);
                if entries.is_empty() {
                    return Err(CompactionError::UngroundedSummary);
                }
                segment_summaries.push(render_grounded(&entries));
            }
            let raw = summarizer
                .summarize(SummaryRequest {
                    strategy,
                    source: source.clone(),
                    prior_summaries: segment_summaries.clone(),
                })
                .await?;
            let mut entries = ground_summary(&raw, &source);
            if entries.is_empty() {
                return Err(CompactionError::UngroundedSummary);
            }
            let index = (0..segment_summaries.len())
                .map(|index| format!("Segment {}: source window {}", index + 1, index + 1))
                .collect::<Vec<_>>()
                .join("\n");
            entries.insert(
                0,
                GroundedSummary {
                    text: format!("Hierarchical index\n{index}"),
                    source_indices: (0..source.len()).collect(),
                },
            );
            entries
        } else {
            let raw = summarizer
                .summarize(SummaryRequest {
                    strategy,
                    source: source.clone(),
                    prior_summaries: Vec::new(),
                })
                .await?;
            let entries = ground_summary(&raw, &source);
            if entries.is_empty() {
                if !matches!(
                    strategy,
                    CompactionStrategy::Summary
                        | CompactionStrategy::Transcript
                        | CompactionStrategy::Segments
                ) {
                    return Err(CompactionError::UngroundedSummary);
                }
                let text = source
                    .iter()
                    .map(|item| item.text())
                    .filter(|text| !text.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n")
                    .chars()
                    .take(8_000)
                    .collect::<String>();
                if text.is_empty() {
                    return Err(CompactionError::UngroundedSummary);
                }
                vec![GroundedSummary {
                    text: format!("Source-grounded compacted context\n{text}"),
                    source_indices: (0..source.len()).collect(),
                }]
            } else {
                entries
            }
        };

        let mut body = render_grounded(&grounded);
        match strategy {
            CompactionStrategy::Transcript => {
                if let Some(location) = options.transcript_location.as_deref() {
                    body.push_str(&format!("\n\nVerbatim source transcript: {location}"));
                }
            }
            CompactionStrategy::Segments => {
                if let Some(location) = options.segments_location.as_deref() {
                    body.push_str(&format!("\n\nVerbatim source segment index: {location}"));
                }
            }
            CompactionStrategy::Handoff => {
                body.insert_str(
                    0,
                    "Handoff brief — goal, state, decisions, and next steps\n",
                );
            }
            _ => {}
        }
        grounded.push(GroundedSummary {
            text: body.clone(),
            source_indices: (0..source.len()).collect(),
        });

        let mut compacted = Vec::with_capacity(history.len().saturating_sub(source.len()) + 1);
        compacted.extend_from_slice(history.get(..source_start).unwrap_or_default());
        compacted.push(I::metadata_item(body));
        compacted.extend_from_slice(history.get(tail_start..).unwrap_or_default());
        Ok(CompactionOutput {
            history: compacted,
            removed: RemovalRecord {
                strategy,
                removed_items: source.len(),
                summaries: grounded,
                ledger_json: options.ledger_json.clone(),
            },
        })
    }
}

/// Split raw model output into paragraphs, deterministically attach every source
/// item sharing a distinctive token, and discard unsupported paragraphs.
pub fn ground_summary<I: RegistryItem>(raw: &str, source: &[I]) -> Vec<GroundedSummary> {
    let source_tokens = source
        .iter()
        .map(|item| meaningful_tokens(&item.text()))
        .collect::<Vec<_>>();
    raw.split("\n\n")
        .map(str::trim)
        .filter(|paragraph| !paragraph.is_empty())
        .filter_map(|paragraph| {
            let tokens = meaningful_tokens(paragraph);
            if tokens.is_empty() {
                return None;
            }
            let source_indices = source_tokens
                .iter()
                .enumerate()
                .filter_map(|(index, source)| (!tokens.is_disjoint(source)).then_some(index))
                .collect::<Vec<_>>();
            (!source_indices.is_empty()).then(|| GroundedSummary {
                text: paragraph.to_owned(),
                source_indices,
            })
        })
        .collect()
}

fn render_grounded(entries: &[GroundedSummary]) -> String {
    entries
        .iter()
        .map(|entry| {
            let sources = entry
                .source_indices
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(",");
            format!("{}\n[compaction-sources: {sources}]", entry.text)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn meaningful_tokens(text: &str) -> BTreeSet<String> {
    text.split(|character: char| !character.is_alphanumeric() && character != '_')
        .map(|token| token.trim_matches('_').to_ascii_lowercase())
        .filter(|token| {
            token.len() >= 4
                && !matches!(
                    token.as_str(),
                    "this"
                        | "that"
                        | "with"
                        | "from"
                        | "have"
                        | "been"
                        | "were"
                        | "will"
                        | "would"
                        | "should"
                        | "summary"
                        | "request"
                        | "assistant"
                        | "user"
                        | "tool"
                        | "tools"
                        | "next"
                        | "step"
                        | "steps"
                        | "goal"
                        | "state"
                        | "decisions"
                        | "compaction"
                        | "sources"
                )
        })
        .collect()
}

/// The trailing pending round is excluded from source selection and compared
/// byte-for-byte after every strategy, including native compaction.
pub fn latest_unanswered_round_start<I: RegistryItem>(history: &[I]) -> Option<usize> {
    let mut answered = BTreeSet::new();
    let mut assistants = Vec::new();
    for (index, item) in history.iter().enumerate() {
        if let Some(id) = item.tool_result_id() {
            answered.insert(id.to_owned());
        }
        if !item.tool_call_ids().is_empty() {
            assistants.push(index);
        }
    }
    let latest = assistants.into_iter().rev().find(|index| {
        history[*index]
            .tool_call_ids()
            .iter()
            .any(|id| !answered.contains(id))
    });
    latest.map(|mut index| {
        while index > 0 && history[index - 1].kind() == RegistryItemKind::Reasoning {
            index -= 1;
        }
        index
    })
}

/// Shared four-invariant validation. Pairing applies to the rewritable prefix;
/// the protected pending round is checked verbatim by invariant three.
pub fn validate_output<I, B>(
    original: &[I],
    protected_start: Option<usize>,
    output: &CompactionOutput<I>,
    behavior: &B,
) -> Result<(), CompactionError>
where
    I: RegistryItem,
    B: BehaviorAdapter<I>,
{
    let protected_len = protected_start.map_or(0, |start| original.len().saturating_sub(start));
    if protected_len > output.history.len() {
        return Err(CompactionError::Invariant(
            "latest unanswered tool round was removed".into(),
        ));
    }
    let rewritable_len = output.history.len() - protected_len;
    let mut calls = BTreeMap::<String, usize>::new();
    let mut results = BTreeSet::<String>::new();
    for item in output.history.iter().take(rewritable_len) {
        for id in item.tool_call_ids() {
            if calls.insert(id.clone(), calls.len()).is_some() {
                return Err(CompactionError::Invariant(format!(
                    "duplicate tool call {id}"
                )));
            }
        }
        if let Some(id) = item.tool_result_id() {
            if !calls.contains_key(id) {
                return Err(CompactionError::Invariant(format!(
                    "tool result {id} has no preceding call"
                )));
            }
            results.insert(id.to_owned());
        }
    }
    if let Some(missing) = calls.keys().find(|id| !results.contains(*id)) {
        return Err(CompactionError::Invariant(format!(
            "tool call {missing} has no result"
        )));
    }

    if let Some(item) = output
        .history
        .iter()
        .find(|item| !behavior.permits_replay(item))
    {
        return Err(CompactionError::Invariant(format!(
            "reasoning replay rejected {:?}",
            item.kind()
        )));
    }

    if let Some(start) = protected_start {
        let expected = &original[start..];
        let actual = &output.history[rewritable_len..];
        if actual.len() != expected.len()
            || !actual
                .iter()
                .zip(expected)
                .all(|(actual, expected)| actual.verbatim_eq(expected))
        {
            return Err(CompactionError::Invariant(
                "latest unanswered tool round changed".into(),
            ));
        }
    }

    for summary in &output.removed.summaries {
        if summary.text.trim().is_empty() || summary.source_indices.is_empty() {
            return Err(CompactionError::Invariant(
                "summary entry has no supporting source".into(),
            ));
        }
    }
    Ok(())
}

fn summary_bounds<I: RegistryItem>(
    history: &[I],
    body_end: usize,
    tail_tokens: usize,
) -> (usize, usize) {
    let source_start = usize::from(
        history
            .first()
            .is_some_and(|item| item.kind() == RegistryItemKind::System),
    );
    let byte_budget = tail_tokens.max(1).saturating_mul(4);
    let mut bytes = 0usize;
    let mut tail_start = body_end;
    for (index, item) in history[..body_end].iter().enumerate().rev() {
        if index < source_start {
            break;
        }
        bytes = bytes.saturating_add(item.text().len());
        if bytes > byte_budget {
            break;
        }
        tail_start = index;
    }
    while tail_start < body_end
        && matches!(
            history[tail_start].kind(),
            RegistryItemKind::ToolResult | RegistryItemKind::Reasoning
        )
    {
        tail_start += 1;
    }
    (source_start, tail_start.max(source_start))
}

fn evict_tool_rounds<I: RegistryItem>(history: &[I], protected_start: Option<usize>) -> Vec<I> {
    let end = protected_start.unwrap_or(history.len());
    let mut output = Vec::with_capacity(history.len());
    let mut index = 0;
    while index < history.len() {
        if index < end && !history[index].tool_call_ids().is_empty() {
            if output
                .last()
                .is_some_and(|item: &I| item.kind() == RegistryItemKind::Reasoning)
            {
                output.pop();
            }
            index += 1;
            while index < end && history[index].kind() == RegistryItemKind::ToolResult {
                index += 1;
            }
            continue;
        }
        output.push(history[index].clone());
        index += 1;
    }
    output
}

#[cfg(test)]
mod tests;
