//! Session-local reasoning replay projection and cross-family handoff artifacts.
//!
//! Canonical history is never rewritten to remove reasoning. A model switch records
//! the origin of existing reasoning, writes any handoff once, and later requests
//! project only the reasoning native to the incoming family.

use std::collections::HashMap;

use xai_grok_sampling_types::{
    ContentPart, ConversationItem, ConversationRequest, SyntheticReason, reasoning_item_text,
};

use crate::agent::profile::{ModelSwitchConfig, ModelSwitchReasoning, ReasoningReplayClass};
use xai_grok_sampling_types::BehaviorResolutionError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReplayBehavior {
    pub family: String,
    pub reasoning_replay: ReasoningReplayClass,
    pub model_switch: ModelSwitchConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelSwitchReplay {
    pub previous: ReplayBehavior,
    pub incoming: ReplayBehavior,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelSwitchHandoff {
    pub id: String,
    pub previous: ReplayBehavior,
    pub incoming: ReplayBehavior,
}

#[derive(Debug, Default)]
pub(crate) struct SessionReplayProjection {
    current: Option<ReplayBehavior>,
    origins: HashMap<String, ReplayBehavior>,
    pending_handoff: Option<ModelSwitchHandoff>,
    next_handoff_id: u64,
}

impl SessionReplayProjection {
    pub(crate) fn restore_native_history(
        &mut self,
        canonical: &[ConversationItem],
        current: ReplayBehavior,
        mut behavior_for_model: impl FnMut(&str) -> Option<ReplayBehavior>,
    ) {
        let handoffs = canonical
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                handoff_metadata(item)
                    .map(|(sequence, previous, incoming)| (index, sequence, previous, incoming))
            })
            .collect::<Vec<_>>();
        self.next_handoff_id = handoffs
            .iter()
            .map(|(_, sequence, _, _)| *sequence)
            .max()
            .unwrap_or(0);
        self.origins = reasoning_keys(canonical)
            .into_iter()
            .map(|(key, index)| {
                let origin = canonical[index + 1..]
                    .iter()
                    .take_while(|item| {
                        !matches!(item, ConversationItem::User(user) if user.synthetic_reason.starts_prompt_turn())
                    })
                    .find_map(|item| match item {
                        ConversationItem::Assistant(assistant) => assistant
                            .model_id
                            .as_deref()
                            .and_then(&mut behavior_for_model),
                        _ => None,
                    })
                    .or_else(|| {
                        let active = handoffs
                            .iter()
                            .take_while(|(handoff_index, _, _, _)| *handoff_index < index)
                            .last();
                        let family = active.map_or_else(
                            || handoffs.first().map(|(_, _, previous, _)| previous),
                            |(_, _, _, incoming)| Some(incoming),
                        )?;
                        Some(ReplayBehavior {
                            family: family.clone(),
                            ..current.clone()
                        })
                    })
                    .unwrap_or_else(|| current.clone());
                (key, origin)
            })
            .collect();
        self.current = Some(current);
        self.pending_handoff = None;
    }

    pub(crate) fn record_switch(
        &mut self,
        canonical: &[ConversationItem],
        switch: ModelSwitchReplay,
        turn_in_flight: bool,
    ) -> Option<ModelSwitchHandoff> {
        for (key, _) in reasoning_keys(canonical) {
            self.origins
                .entry(key)
                .or_insert_with(|| switch.previous.clone());
        }
        self.current = Some(switch.incoming.clone());
        if switch.previous.family == switch.incoming.family {
            return None;
        }
        self.next_handoff_id = self.next_handoff_id.saturating_add(1);
        let handoff = ModelSwitchHandoff {
            id: format!(
                "{}:{}:{}",
                self.next_handoff_id, switch.previous.family, switch.incoming.family
            ),
            previous: switch.previous,
            incoming: switch.incoming,
        };
        if turn_in_flight {
            self.pending_handoff = Some(handoff);
            None
        } else {
            Some(handoff)
        }
    }

    pub(crate) fn take_pending_handoff(&mut self) -> Option<ModelSwitchHandoff> {
        self.pending_handoff.take()
    }

    pub(crate) fn append_handoff_once(
        &self,
        canonical: &mut Vec<ConversationItem>,
        handoff: &ModelSwitchHandoff,
        ledger: Option<&xai_grokzilla_state::SessionLedger>,
    ) -> bool {
        append_handoff_once(canonical, handoff, &self.origins, ledger)
    }

    #[cfg(test)]
    pub(crate) fn has_pending_handoff(&self) -> bool {
        self.pending_handoff.is_some()
    }

    pub(crate) fn project(&self, items: Vec<ConversationItem>) -> Vec<ConversationItem> {
        let Some(current) = self.current.as_ref() else {
            return items;
        };
        let origins = reasoning_keys(&items)
            .into_iter()
            .map(|(key, _)| self.origins.get(&key).cloned())
            .collect::<Vec<_>>();
        let mut reasoning_index = 0;
        items
            .into_iter()
            .filter(|item| {
                let ConversationItem::Reasoning(reasoning) = item else {
                    return true;
                };
                let origin = origins[reasoning_index].as_ref().unwrap_or(current);
                reasoning_index += 1;
                should_replay_native(
                    &origin.reasoning_replay,
                    &current.reasoning_replay,
                    origin.family == current.family,
                    reasoning.encrypted_content.is_some(),
                )
            })
            .collect()
    }

    pub(crate) fn project_request(&self, mut request: ConversationRequest) -> ConversationRequest {
        request.items = self.project(request.items);
        request
    }
}

/// Same-family native replay is governed by the incoming class. Every cross-class
/// or cross-family pair is dropped; `signed` additionally requires its signature.
pub(crate) fn should_replay_native(
    source: &ReasoningReplayClass,
    incoming: &ReasoningReplayClass,
    same_family: bool,
    has_signature: bool,
) -> bool {
    if !same_family || source != incoming {
        return false;
    }
    match incoming {
        ReasoningReplayClass::Signed => has_signature,
        ReasoningReplayClass::Encrypted
        | ReasoningReplayClass::VisibleRequired
        | ReasoningReplayClass::VisibleIgnored => true,
        ReasoningReplayClass::VisibleForbidden | ReasoningReplayClass::None => false,
    }
}

pub(crate) fn append_handoff_once(
    canonical: &mut Vec<ConversationItem>,
    handoff: &ModelSwitchHandoff,
    origins: &HashMap<String, ReplayBehavior>,
    ledger: Option<&xai_grokzilla_state::SessionLedger>,
) -> bool {
    if canonical
        .iter()
        .any(|item| handoff_item_matches(item, &handoff.id))
    {
        return false;
    }
    let items = build_handoff_items(canonical, handoff, origins, ledger);
    if items.is_empty() {
        return false;
    }
    let insertion = handoff_insertion_index(canonical);
    canonical.splice(insertion..insertion, items);
    true
}

fn handoff_item_matches(item: &ConversationItem, id: &str) -> bool {
    matches!(item, ConversationItem::User(user)
        if user.synthetic_reason == SyntheticReason::ModelSwitchHandoff
            && user.content.iter().any(|part| matches!(part, ContentPart::Text { text }
                if text.starts_with(&format!("[model-switch-handoff:{id}")))))
}

fn handoff_metadata(item: &ConversationItem) -> Option<(u64, String, String)> {
    let ConversationItem::User(user) = item else {
        return None;
    };
    if user.synthetic_reason != SyntheticReason::ModelSwitchHandoff {
        return None;
    }
    user.content.iter().find_map(|part| {
        let ContentPart::Text { text } = part else {
            return None;
        };
        let marker = text
            .strip_prefix("[model-switch-handoff:")?
            .split(']')
            .next()?
            .split(":turn-")
            .next()?;
        let mut fields = marker.splitn(3, ':');
        let sequence = fields.next()?.parse().ok()?;
        let previous = fields.next()?.to_owned();
        let incoming = fields.next()?.to_owned();
        Some((sequence, previous, incoming))
    })
}

fn build_handoff_items(
    canonical: &[ConversationItem],
    handoff: &ModelSwitchHandoff,
    origins: &HashMap<String, ReplayBehavior>,
    ledger: Option<&xai_grokzilla_state::SessionLedger>,
) -> Vec<ConversationItem> {
    if handoff.incoming.model_switch.reasoning == ModelSwitchReasoning::Drop
        || handoff.incoming.model_switch.note_max_tokens == 0
    {
        return Vec::new();
    }
    let mut keyed = reasoning_keys(canonical).into_iter().peekable();
    let mut turns: Vec<Vec<String>> = Vec::new();
    let mut turn = 0;
    for (index, item) in canonical.iter().enumerate() {
        if matches!(item, ConversationItem::User(user) if user.synthetic_reason.starts_prompt_turn())
        {
            turn += 1;
        }
        if keyed
            .peek()
            .is_none_or(|(_, reasoning_index)| *reasoning_index != index)
        {
            continue;
        }
        let (key, _) = keyed.next().expect("peeked reasoning key");
        let Some(origin) = origins.get(&key) else {
            continue;
        };
        if origin.family != handoff.previous.family {
            continue;
        }
        let ConversationItem::Reasoning(reasoning) = item else {
            continue;
        };
        let text = reasoning_item_text(reasoning);
        if text.trim().is_empty() {
            continue;
        }
        if turns.len() <= turn {
            turns.resize_with(turn + 1, Vec::new);
        }
        turns[turn].push(text);
    }
    let budget = handoff.incoming.model_switch.note_max_tokens as usize;
    match handoff.incoming.model_switch.reasoning {
        ModelSwitchReasoning::Drop => Vec::new(),
        ModelSwitchReasoning::Note => {
            let mut recent = turns.iter().rev().take(8).collect::<Vec<_>>();
            recent.reverse();
            let readable = recent
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("\n\n");
            let ledger = ledger_note(ledger);
            if readable.is_empty() && ledger.is_empty() {
                return Vec::new();
            }
            let notes = [ledger, readable]
                .into_iter()
                .filter(|section| !section.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            let text = format!(
                "[model-switch-handoff:{}]\n[Notes from the previous model; not the current model's reasoning.]\n{}",
                handoff.id, notes
            );
            vec![handoff_user(truncate_to_tokens(&text, budget))]
        }
        ModelSwitchReasoning::Text => turns
            .into_iter()
            .filter(|turn| !turn.is_empty())
            .enumerate()
            .map(|(turn, readable)| {
                let text = format!(
                    "[model-switch-handoff:{}:turn-{}]\n<previous-model-reasoning>\n{}\n</previous-model-reasoning>",
                    handoff.id,
                    turn + 1,
                    readable.join("\n\n")
                );
                handoff_user(truncate_to_tokens(&text, budget))
            })
            .collect(),
    }
}

fn ledger_note(ledger: Option<&xai_grokzilla_state::SessionLedger>) -> String {
    let Some(ledger) = ledger else {
        return String::new();
    };
    let mut sections = Vec::new();
    if !ledger.objective.trim().is_empty() {
        sections.push(format!("Goal: {}", ledger.objective.trim()));
    }
    for (label, entries) in [
        ("Decisions", &ledger.decisions),
        ("Files touched", &ledger.files_touched),
        ("Next steps", &ledger.open_tasks),
        ("Verified facts", &ledger.verified_facts),
    ] {
        if !entries.is_empty() {
            sections.push(format!("{label}:\n- {}", entries.join("\n- ")));
        }
    }
    sections.join("\n\n")
}

fn handoff_user(text: String) -> ConversationItem {
    ConversationItem::User(xai_grok_sampling_types::UserItem {
        content: vec![ContentPart::Text {
            text: std::sync::Arc::<str>::from(text),
        }],
        synthetic_reason: SyntheticReason::ModelSwitchHandoff,
        ..Default::default()
    })
}

fn handoff_insertion_index(canonical: &[ConversationItem]) -> usize {
    let unfinished_tool_round = match canonical.last() {
        Some(ConversationItem::ToolResult(_)) => true,
        Some(ConversationItem::Assistant(assistant)) => !assistant.tool_calls.is_empty(),
        _ => false,
    };
    if unfinished_tool_round {
        canonical
            .iter()
            .rposition(|item| matches!(item, ConversationItem::User(user) if user.synthetic_reason.starts_prompt_turn()))
            .unwrap_or(canonical.len())
    } else {
        canonical.len()
    }
}

fn truncate_to_tokens(text: &str, max_tokens: usize) -> String {
    let max_bytes = max_tokens.saturating_mul(xai_token_estimation::BYTES_PER_TOKEN as usize);
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    const MARKER: &str = "\n[... handoff truncated ...]";
    let keep = max_bytes.saturating_sub(MARKER.len());
    let mut end = keep.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut result = String::with_capacity(end + MARKER.len().min(max_bytes));
    result.push_str(&text[..end]);
    if result.len() + MARKER.len() <= max_bytes {
        result.push_str(MARKER);
    }
    result
}

fn reasoning_keys(canonical: &[ConversationItem]) -> Vec<(String, usize)> {
    let mut occurrences: HashMap<String, usize> = HashMap::new();
    canonical
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let ConversationItem::Reasoning(reasoning) = item else {
                return None;
            };
            let fingerprint =
                serde_json::to_string(reasoning).unwrap_or_else(|_| reasoning.id.clone());
            let occurrence = occurrences.entry(fingerprint.clone()).or_insert(0);
            let key = format!("{fingerprint}#{occurrence}");
            *occurrence += 1;
            Some((key, index))
        })
        .collect()
}

pub(crate) fn resolve_replay_behavior(
    config: &crate::agent::config::Config,
    model: &crate::agent::config::ModelInfo,
) -> Result<ReplayBehavior, BehaviorResolutionError> {
    resolve_replay_behavior_with_profile(config, model, None)
}

pub(crate) fn resolve_replay_behavior_with_profile(
    config: &crate::agent::config::Config,
    model: &crate::agent::config::ModelInfo,
    profile: Option<&crate::agent::profile::ResolvedProfile>,
) -> Result<ReplayBehavior, BehaviorResolutionError> {
    let resolved = match (profile, model.resolved_behavior.as_ref()) {
        (None, Some(behavior)) => behavior.clone(),
        _ => {
            let detected = xai_grok_sampling_types::default_behavior_id(
                &model.base_url,
                &model.model,
                &model.api_backend,
            );
            let id = profile
                .and_then(|profile| profile.behavior.as_deref())
                .or(model.behavior.as_deref())
                .unwrap_or(detected);
            xai_grok_sampling_types::resolve_behavior(
                &config.behaviors,
                id,
                Some(&model.behavior_overrides),
                profile.and_then(|profile| profile.behavior_override.as_ref()),
            )?
        }
    };
    Ok(ReplayBehavior {
        family: model
            .model_family
            .clone()
            .unwrap_or_else(|| resolved.id.clone()),
        reasoning_replay: resolved.wire.reasoning_replay,
        model_switch: resolved.model_switch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::profile::BehaviorConfig;
    use xai_grok_sampling_types::{ToolCall, ToolResultItem, synthesized_reasoning_item};

    const CLASSES: [ReasoningReplayClass; 6] = [
        ReasoningReplayClass::Signed,
        ReasoningReplayClass::Encrypted,
        ReasoningReplayClass::VisibleRequired,
        ReasoningReplayClass::VisibleIgnored,
        ReasoningReplayClass::VisibleForbidden,
        ReasoningReplayClass::None,
    ];

    fn behavior(family: &str, class: ReasoningReplayClass) -> ReplayBehavior {
        ReplayBehavior {
            family: family.to_owned(),
            reasoning_replay: class,
            model_switch: ModelSwitchConfig::default(),
        }
    }

    #[test]
    fn replay_resolution_uses_the_model_resolved_registry_entry() {
        let mut model = crate::agent::config::ModelInfo::fallback("custom");
        model.model_family = Some("custom-family".to_owned());
        model.resolved_behavior = Some(
            xai_grok_sampling_types::resolve_behavior(
                &Default::default(),
                "deepseek",
                Some(&BehaviorConfig {
                    model_switch: Some(ModelSwitchConfig {
                        reasoning: ModelSwitchReasoning::Text,
                        note_max_tokens: 73,
                    }),
                    ..Default::default()
                }),
                None,
            )
            .unwrap(),
        );
        let replay = resolve_replay_behavior(&Default::default(), &model).unwrap();
        assert_eq!(replay.family, "custom-family");
        assert_eq!(
            replay.reasoning_replay,
            ReasoningReplayClass::VisibleForbidden
        );
        assert_eq!(replay.model_switch.reasoning, ModelSwitchReasoning::Text);
        assert_eq!(replay.model_switch.note_max_tokens, 73);
    }

    #[test]
    fn pure_six_by_six_class_pair_matrix() {
        for source in CLASSES {
            for incoming in CLASSES {
                let same = source == incoming;
                let expected = same
                    && match incoming {
                        ReasoningReplayClass::Signed
                        | ReasoningReplayClass::Encrypted
                        | ReasoningReplayClass::VisibleRequired
                        | ReasoningReplayClass::VisibleIgnored => true,
                        ReasoningReplayClass::VisibleForbidden | ReasoningReplayClass::None => {
                            false
                        }
                    };
                assert_eq!(
                    should_replay_native(&source, &incoming, true, true),
                    expected,
                    "source={source:?}, incoming={incoming:?}"
                );
                assert!(!should_replay_native(&source, &incoming, false, true));
            }
        }
        assert!(!should_replay_native(
            &ReasoningReplayClass::Signed,
            &ReasoningReplayClass::Signed,
            true,
            false
        ));
    }

    #[test]
    fn projection_preserves_canonical_and_switch_back_restores_native() {
        let reasoning_a = ConversationItem::Reasoning(synthesized_reasoning_item("from a"));
        let reasoning_b = ConversationItem::Reasoning(synthesized_reasoning_item("from b"));
        let mut projection = SessionReplayProjection::default();
        let a = behavior("a", ReasoningReplayClass::VisibleRequired);
        let b = behavior("b", ReasoningReplayClass::VisibleIgnored);
        projection.record_switch(
            std::slice::from_ref(&reasoning_a),
            ModelSwitchReplay {
                previous: a.clone(),
                incoming: b.clone(),
            },
            false,
        );
        let mut canonical = vec![reasoning_a.clone(), reasoning_b.clone()];
        projection.record_switch(
            &canonical,
            ModelSwitchReplay {
                previous: b,
                incoming: a,
            },
            false,
        );
        let projected = projection.project(canonical.clone());
        assert_eq!(projected.len(), 1);
        assert!(
            matches!(&projected[0], ConversationItem::Reasoning(reasoning)
            if reasoning_item_text(reasoning) == "from a")
        );
        assert_eq!(
            canonical.len(),
            2,
            "projection must not mutate canonical history"
        );
        canonical.clear();
    }

    #[test]
    fn handoff_is_capped_deduplicated_and_leaves_latest_tool_round_intact() {
        let previous = behavior("a", ReasoningReplayClass::VisibleRequired);
        let mut incoming = behavior("b", ReasoningReplayClass::VisibleIgnored);
        incoming.model_switch.reasoning = ModelSwitchReasoning::Text;
        incoming.model_switch.note_max_tokens = 32;
        let handoff = ModelSwitchHandoff {
            id: "switch-1".to_owned(),
            previous: previous.clone(),
            incoming,
        };
        let reasoning = synthesized_reasoning_item("readable ".repeat(100));
        let mut canonical = vec![
            ConversationItem::user("do work"),
            ConversationItem::Reasoning(reasoning.clone()),
            ConversationItem::assistant_tool_calls(vec![ToolCall {
                id: std::sync::Arc::<str>::from("call-1"),
                name: "tool".to_owned(),
                arguments: std::sync::Arc::<str>::from("{}"),
                thought_signature: None,
            }]),
            ConversationItem::ToolResult(ToolResultItem {
                tool_call_id: "call-1".to_owned(),
                content: std::sync::Arc::<str>::from("result"),
                images: Vec::new(),
            }),
        ];
        let origins = reasoning_keys(&canonical)
            .into_iter()
            .map(|(key, _)| (key, previous.clone()))
            .collect();
        assert!(append_handoff_once(
            &mut canonical,
            &handoff,
            &origins,
            None
        ));
        assert!(!append_handoff_once(
            &mut canonical,
            &handoff,
            &origins,
            None
        ));
        let handoffs = canonical
            .iter()
            .filter(|item| matches!(item, ConversationItem::User(user) if user.synthetic_reason == SyntheticReason::ModelSwitchHandoff))
            .count();
        assert_eq!(handoffs, 1);
        let text = canonical[0].text_content();
        assert!(text.len() <= 32 * xai_token_estimation::BYTES_PER_TOKEN as usize);
        assert!(
            matches!(canonical.last(), Some(ConversationItem::ToolResult(result)) if result.tool_call_id == "call-1")
        );
        let projection = SessionReplayProjection {
            current: Some(handoff.incoming.clone()),
            origins,
            ..Default::default()
        };
        let projected = projection.project(canonical);
        assert!(
            projected
                .iter()
                .any(|item| matches!(item, ConversationItem::Assistant(assistant)
            if assistant.tool_calls.iter().any(|call| call.id.as_ref() == "call-1")))
        );
        assert!(
            projected
                .iter()
                .any(|item| matches!(item, ConversationItem::ToolResult(result)
            if result.tool_call_id == "call-1"))
        );
    }
}
