use std::collections::BTreeSet;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::{ApiBackend, ReasoningEffort};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BehaviorTransport {
    Responses,
    Messages,
    ChatCompletions,
}

impl BehaviorTransport {
    pub fn matches_backend(self, backend: &ApiBackend) -> bool {
        matches!(
            (self, backend),
            (Self::Responses, ApiBackend::Responses)
                | (Self::Messages, ApiBackend::Messages)
                | (Self::ChatCompletions, ApiBackend::ChatCompletions)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningReplayClass {
    Signed,
    Encrypted,
    VisibleRequired,
    VisibleIgnored,
    VisibleForbidden,
    None,
}

impl ReasoningReplayClass {
    /// Whether native reasoning from this class may be sent back to the same provider family.
    pub fn replays_native(self) -> bool {
        matches!(
            self,
            Self::Signed | Self::Encrypted | Self::VisibleRequired | Self::VisibleIgnored
        )
    }

    /// Whether readable reasoning may be carried across families as explicitly tagged plain text.
    pub fn exposes_readable_text(self) -> bool {
        matches!(
            self,
            Self::VisibleRequired | Self::VisibleIgnored | Self::VisibleForbidden
        )
    }

    pub fn native_replay_between(self, incoming: Self) -> bool {
        self == incoming && self.replays_native()
    }

    pub fn tagged_text_handoff(self, incoming: Self) -> bool {
        self != incoming && self.exposes_readable_text()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheMechanism {
    Implicit,
    Key,
    Breakpoints,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallPairing {
    CallId,
    ToolUseId,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditFormat {
    ApplyPatch,
    StringReplace,
    WholeFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellToolShape {
    Shell,
    ExecCommand,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptVerbosity {
    Terse,
    Standard,
    Detailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NudgePolicy {
    None,
    Standard,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessWeight {
    Lean,
    Standard,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionTreeMode {
    Off,
    Manual,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidTurnInput {
    Steer,
    FollowUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSwitchReasoning {
    Drop,
    Note,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelSwitchConfig {
    pub reasoning: ModelSwitchReasoning,
    pub note_max_tokens: u32,
}

impl Default for ModelSwitchConfig {
    fn default() -> Self {
        Self {
            reasoning: ModelSwitchReasoning::Note,
            note_max_tokens: 400,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BehaviorConfig {
    pub inherits: Option<String>,
    pub transport: Option<BehaviorTransport>,
    pub reasoning_replay: Option<ReasoningReplayClass>,
    pub cache_mechanism: Option<CacheMechanism>,
    pub tool_call_pairing: Option<ToolCallPairing>,
    pub server_side_compaction: Option<bool>,
    pub omit_sampling_parameters: Option<Vec<String>>,
    pub request_size_limit: Option<u64>,
    pub edit_format: Option<EditFormat>,
    pub shell_tool_shape: Option<ShellToolShape>,
    pub parallel_tool_calls: Option<bool>,
    pub plan_tool: Option<bool>,
    pub system_prompt_template: Option<String>,
    pub verbosity: Option<PromptVerbosity>,
    pub planning_instructions: Option<bool>,
    pub nudge_policy: Option<NudgePolicy>,
    pub empty_response_retry_bound: Option<u32>,
    pub effort_levels: Option<Vec<ReasoningEffort>>,
    pub default_effort: Option<ReasoningEffort>,
    pub harness: Option<HarnessWeight>,
    pub session_tree: Option<SessionTreeMode>,
    pub mid_turn_input: Option<MidTurnInput>,
    pub model_switch: Option<ModelSwitchConfig>,
}

impl BehaviorConfig {
    fn overlay(&self, base: &Self) -> Self {
        let mut merged = base.clone();
        macro_rules! overlay {
            ($field:ident) => {
                if self.$field.is_some() {
                    merged.$field.clone_from(&self.$field);
                }
            };
        }
        overlay!(transport);
        overlay!(reasoning_replay);
        overlay!(cache_mechanism);
        overlay!(tool_call_pairing);
        overlay!(server_side_compaction);
        overlay!(omit_sampling_parameters);
        overlay!(request_size_limit);
        overlay!(edit_format);
        overlay!(shell_tool_shape);
        overlay!(parallel_tool_calls);
        overlay!(plan_tool);
        overlay!(system_prompt_template);
        overlay!(verbosity);
        overlay!(planning_instructions);
        overlay!(nudge_policy);
        overlay!(empty_response_retry_bound);
        overlay!(effort_levels);
        overlay!(default_effort);
        overlay!(harness);
        overlay!(session_tree);
        overlay!(mid_turn_input);
        overlay!(model_switch);
        merged.inherits = None;
        merged
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireBehavior {
    pub transport: BehaviorTransport,
    pub reasoning_replay: ReasoningReplayClass,
    pub cache_mechanism: CacheMechanism,
    pub tool_call_pairing: ToolCallPairing,
    pub server_side_compaction: bool,
    pub omit_sampling_parameters: Vec<String>,
    pub request_size_limit: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDialect {
    pub edit_format: EditFormat,
    pub shell_tool_shape: ShellToolShape,
    pub parallel_tool_calls: bool,
    pub plan_tool: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptBehavior {
    pub system_prompt_template: String,
    pub verbosity: PromptVerbosity,
    pub planning_instructions: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopBehavior {
    pub nudge_policy: NudgePolicy,
    pub empty_response_retry_bound: u32,
    pub effort_levels: Vec<ReasoningEffort>,
    pub default_effort: Option<ReasoningEffort>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedBehavior {
    pub id: String,
    pub wire: WireBehavior,
    pub tools: ToolDialect,
    pub prompt: PromptBehavior,
    pub loop_policy: LoopBehavior,
    pub harness: HarnessWeight,
    pub session_tree: SessionTreeMode,
    pub mid_turn_input: MidTurnInput,
    pub model_switch: ModelSwitchConfig,
}

impl ResolvedBehavior {
    fn from_config(id: &str, config: &BehaviorConfig) -> Self {
        let generic = builtin_behavior("generic-chat");
        let config = config.overlay(&generic.config);
        Self {
            id: id.to_owned(),
            wire: WireBehavior {
                transport: config
                    .transport
                    .expect("generic behavior supplies transport"),
                reasoning_replay: config
                    .reasoning_replay
                    .expect("generic behavior supplies reasoning replay"),
                cache_mechanism: config
                    .cache_mechanism
                    .expect("generic behavior supplies cache mechanism"),
                tool_call_pairing: config
                    .tool_call_pairing
                    .expect("generic behavior supplies tool pairing"),
                server_side_compaction: config.server_side_compaction.unwrap_or(false),
                omit_sampling_parameters: config.omit_sampling_parameters.unwrap_or_default(),
                request_size_limit: config.request_size_limit,
            },
            tools: ToolDialect {
                edit_format: config
                    .edit_format
                    .expect("generic behavior supplies edit format"),
                shell_tool_shape: config
                    .shell_tool_shape
                    .expect("generic behavior supplies shell shape"),
                parallel_tool_calls: config.parallel_tool_calls.unwrap_or(true),
                plan_tool: config.plan_tool.unwrap_or(false),
            },
            prompt: PromptBehavior {
                system_prompt_template: config
                    .system_prompt_template
                    .expect("generic behavior supplies prompt template"),
                verbosity: config
                    .verbosity
                    .expect("generic behavior supplies verbosity"),
                planning_instructions: config.planning_instructions.unwrap_or(true),
            },
            loop_policy: LoopBehavior {
                nudge_policy: config
                    .nudge_policy
                    .expect("generic behavior supplies nudges"),
                empty_response_retry_bound: config.empty_response_retry_bound.unwrap_or(1),
                effort_levels: config.effort_levels.unwrap_or_default(),
                default_effort: config.default_effort,
            },
            harness: config.harness.unwrap_or(HarnessWeight::Standard),
            session_tree: config.session_tree.unwrap_or(SessionTreeMode::Manual),
            mid_turn_input: config.mid_turn_input.unwrap_or(MidTurnInput::FollowUp),
            model_switch: config.model_switch.unwrap_or_default(),
        }
    }
}

pub struct BuiltinBehavior {
    pub id: &'static str,
    pub config: BehaviorConfig,
}

pub const BUILTIN_BEHAVIOR_IDS: [&str; 8] = [
    "xai-responses",
    "anthropic",
    "openai-responses",
    "generic-chat",
    "kimi",
    "gemini-openai",
    "deepseek",
    "h2ogpte",
];

pub fn builtin_behavior(id: &str) -> BuiltinBehavior {
    let canonical_id = BUILTIN_BEHAVIOR_IDS
        .iter()
        .copied()
        .find(|candidate| *candidate == id)
        .unwrap_or_else(|| panic!("unknown built-in provider behavior `{id}`"));
    let mut config = BehaviorConfig {
        transport: Some(BehaviorTransport::ChatCompletions),
        reasoning_replay: Some(ReasoningReplayClass::None),
        cache_mechanism: Some(CacheMechanism::Implicit),
        tool_call_pairing: Some(ToolCallPairing::CallId),
        edit_format: Some(EditFormat::WholeFile),
        shell_tool_shape: Some(ShellToolShape::Shell),
        parallel_tool_calls: Some(true),
        plan_tool: Some(false),
        system_prompt_template: Some("standard".to_owned()),
        verbosity: Some(PromptVerbosity::Standard),
        planning_instructions: Some(true),
        nudge_policy: Some(NudgePolicy::Standard),
        empty_response_retry_bound: Some(1),
        harness: Some(HarnessWeight::Standard),
        session_tree: Some(SessionTreeMode::Manual),
        mid_turn_input: Some(MidTurnInput::FollowUp),
        ..BehaviorConfig::default()
    };
    match id {
        "xai-responses" => {
            config.transport = Some(BehaviorTransport::Responses);
            config.reasoning_replay = Some(ReasoningReplayClass::Encrypted);
            config.edit_format = Some(EditFormat::ApplyPatch);
            config.server_side_compaction = Some(true);
        }
        "anthropic" => {
            config.transport = Some(BehaviorTransport::Messages);
            config.reasoning_replay = Some(ReasoningReplayClass::Signed);
            config.cache_mechanism = Some(CacheMechanism::Breakpoints);
            config.tool_call_pairing = Some(ToolCallPairing::ToolUseId);
            config.edit_format = Some(EditFormat::StringReplace);
            config.plan_tool = Some(true);
        }
        "openai-responses" => {
            config.transport = Some(BehaviorTransport::Responses);
            config.reasoning_replay = Some(ReasoningReplayClass::Encrypted);
            config.cache_mechanism = Some(CacheMechanism::Key);
            config.edit_format = Some(EditFormat::ApplyPatch);
            config.shell_tool_shape = Some(ShellToolShape::ExecCommand);
            config.plan_tool = Some(true);
            config.system_prompt_template = Some("codex".to_owned());
            config.verbosity = Some(PromptVerbosity::Terse);
            config.planning_instructions = Some(false);
        }
        "generic-chat" => {}
        "kimi" => {
            config.reasoning_replay = Some(ReasoningReplayClass::VisibleRequired);
            config.cache_mechanism = Some(CacheMechanism::Key);
            config.default_effort = Some(ReasoningEffort::Low);
            config.effort_levels = Some(vec![
                ReasoningEffort::Low,
                ReasoningEffort::High,
                ReasoningEffort::Max,
            ]);
        }
        "gemini-openai" => {
            config.reasoning_replay = Some(ReasoningReplayClass::VisibleIgnored);
        }
        "deepseek" => {
            config.reasoning_replay = Some(ReasoningReplayClass::VisibleForbidden);
            config.omit_sampling_parameters = Some(vec!["reasoning_effort".to_owned()]);
        }
        "h2ogpte" => {
            config.omit_sampling_parameters = Some(vec!["reasoning_effort".to_owned()]);
        }
        _ => panic!("unknown built-in provider behavior `{id}`"),
    }
    BuiltinBehavior {
        id: canonical_id,
        config,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BehaviorResolutionError {
    #[error("unknown behavior `{0}`")]
    UnknownEntry(String),
    #[error("inheritance cycle in behavior: {0}")]
    InheritanceCycle(String),
    #[error("behavior `{0}` has an empty inheritance parent")]
    EmptyParent(String),
}

fn behavior_config<'a>(
    configured: &'a IndexMap<String, BehaviorConfig>,
    id: &str,
) -> Option<BehaviorConfig> {
    configured.get(id).cloned().or_else(|| {
        BUILTIN_BEHAVIOR_IDS
            .contains(&id)
            .then(|| builtin_behavior(id).config)
    })
}

pub fn behavior_inheritance_chain(
    configured: &IndexMap<String, BehaviorConfig>,
    id: &str,
) -> Result<Vec<String>, BehaviorResolutionError> {
    let mut chain = Vec::new();
    let mut seen = BTreeSet::new();
    let mut current = id.to_owned();
    loop {
        if !seen.insert(current.clone()) {
            chain.push(current);
            return Err(BehaviorResolutionError::InheritanceCycle(
                chain.join(" -> "),
            ));
        }
        let entry = behavior_config(configured, &current)
            .ok_or_else(|| BehaviorResolutionError::UnknownEntry(current.clone()))?;
        chain.push(current.clone());
        match entry.inherits {
            Some(parent) if parent.trim().is_empty() => {
                return Err(BehaviorResolutionError::EmptyParent(current));
            }
            Some(parent) => current = parent,
            None => return Ok(chain),
        }
    }
}

pub fn resolve_behavior(
    configured: &IndexMap<String, BehaviorConfig>,
    id: &str,
    model_override: Option<&BehaviorConfig>,
    mode_override: Option<&BehaviorConfig>,
) -> Result<ResolvedBehavior, BehaviorResolutionError> {
    let chain = behavior_inheritance_chain(configured, id)?;
    let mut config = BehaviorConfig::default();
    for entry in chain.iter().rev() {
        let entry = behavior_config(configured, entry).expect("validated behavior chain");
        config = entry.overlay(&config);
    }
    if let Some(override_config) = model_override {
        config = override_config.overlay(&config);
    }
    if let Some(override_config) = mode_override {
        config = override_config.overlay(&config);
    }
    Ok(ResolvedBehavior::from_config(id, &config))
}

pub fn validate_behaviors(
    configured: &IndexMap<String, BehaviorConfig>,
) -> Result<(), BehaviorResolutionError> {
    for id in configured.keys() {
        behavior_inheritance_chain(configured, id)?;
    }
    Ok(())
}

/// Detector defaults are deliberately lower precedence than provider and model configuration.
pub fn default_behavior_id(base_url: &str, model: &str, backend: &ApiBackend) -> &'static str {
    let parsed = reqwest::Url::parse(base_url).ok();
    let host = parsed
        .as_ref()
        .and_then(reqwest::Url::host_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let path = parsed.as_ref().map_or("", reqwest::Url::path);
    let model = model.to_ascii_lowercase();
    if path.trim_end_matches('/').ends_with("/openai_api/v1") || host.contains("h2ogpte") {
        "h2ogpte"
    } else if (matches!(host.as_str(), "api.moonshot.ai" | "api.moonshot.cn")
        && model.starts_with("kimi-"))
        || (host == "api.kimi.com" && model.starts_with("kimi-"))
    {
        "kimi"
    } else if host == "generativelanguage.googleapis.com" || model.starts_with("gemini-") {
        "gemini-openai"
    } else if host == "api.deepseek.com" || model.starts_with("deepseek-") {
        "deepseek"
    } else {
        match backend {
            ApiBackend::Responses if host == "api.openai.com" => "openai-responses",
            ApiBackend::Responses => "xai-responses",
            ApiBackend::Messages => "anthropic",
            ApiBackend::ChatCompletions => "generic-chat",
        }
    }
}
