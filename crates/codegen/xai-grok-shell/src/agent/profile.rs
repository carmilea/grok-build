use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use xai_grok_sampling_types::ReasoningEffort;
pub use xai_grok_sampling_types::{
    BehaviorConfig, ModelSwitchConfig, ModelSwitchReasoning, ReasoningReplayClass, ResolvedBehavior,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    Primary,
    Compaction,
    Summaries,
    Title,
    TurnSummary,
    SessionRecap,
    PromptSuggestion,
    Subagent,
    ForkSecondary,
    Planner,
    Strategist,
    Executor,
    Verifier,
    OutsideVoice,
    WebSearch,
    Image,
    Classifier,
    Memory,
}

impl ModelRole {
    pub const ALL: [Self; 18] = [
        Self::Primary,
        Self::Compaction,
        Self::Summaries,
        Self::Title,
        Self::TurnSummary,
        Self::SessionRecap,
        Self::PromptSuggestion,
        Self::Subagent,
        Self::ForkSecondary,
        Self::Planner,
        Self::Strategist,
        Self::Executor,
        Self::Verifier,
        Self::OutsideVoice,
        Self::WebSearch,
        Self::Image,
        Self::Classifier,
        Self::Memory,
    ];

    pub fn setting_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Primary => "roles.primary",
            Self::Compaction => "roles.compaction",
            Self::Summaries => "roles.summaries",
            Self::Title => "roles.title",
            Self::TurnSummary => "roles.turn_summary",
            Self::SessionRecap => "roles.session_recap",
            Self::PromptSuggestion => "roles.prompt_suggestion",
            Self::Subagent => "roles.subagent",
            Self::ForkSecondary => "roles.fork_secondary",
            Self::Planner => "roles.planner",
            Self::Strategist => "roles.strategist",
            Self::Executor => "roles.executor",
            Self::Verifier => "roles.verifier",
            Self::OutsideVoice => "roles.outside_voice",
            Self::WebSearch => "roles.web_search",
            Self::Image => "roles.image",
            Self::Classifier => "roles.classifier",
            Self::Memory => "roles.memory",
        })
    }

    pub fn from_setting_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|role| role.setting_key() == Some(key))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RoleAssignment {
    Inherit(String),
    Detailed {
        model: String,
        effort: Option<ReasoningEffort>,
        agent_type: Option<String>,
    },
}

impl RoleAssignment {
    pub fn model(&self) -> Option<&str> {
        match self {
            Self::Inherit(value) if value == "inherit" => None,
            Self::Inherit(value) => Some(value),
            Self::Detailed { model, .. } if model == "inherit" => None,
            Self::Detailed { model, .. } => Some(model),
        }
    }

    pub fn effort(&self) -> Option<ReasoningEffort> {
        match self {
            Self::Inherit(_) => None,
            Self::Detailed { effort, .. } => *effort,
        }
    }

    pub fn with_legacy_effort(self, legacy: Option<ReasoningEffort>) -> Self {
        if self.effort().is_some() || legacy.is_none() {
            return self;
        }
        let (model, agent_type) = match self {
            Self::Inherit(model) => (model, None),
            Self::Detailed {
                model, agent_type, ..
            } => (model, agent_type),
        };
        Self::Detailed {
            model,
            effort: legacy,
            agent_type,
        }
    }

    pub fn agent_type(&self) -> Option<&str> {
        match self {
            Self::Inherit(_) => None,
            Self::Detailed { agent_type, .. } => agent_type.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RolesConfig {
    pub primary: Option<RoleAssignment>,
    pub compaction: Option<RoleAssignment>,
    pub summaries: Option<RoleAssignment>,
    pub title: Option<RoleAssignment>,
    pub turn_summary: Option<RoleAssignment>,
    pub session_recap: Option<RoleAssignment>,
    pub prompt_suggestion: Option<RoleAssignment>,
    pub subagent: Option<RoleAssignment>,
    pub fork_secondary: Option<RoleAssignment>,
    pub agents: BTreeMap<String, RoleAssignment>,
    pub planner: Option<RoleAssignment>,
    pub strategist: Option<RoleAssignment>,
    pub skeptics: Vec<RoleAssignment>,
    pub executor: Option<RoleAssignment>,
    pub verifier: Option<RoleAssignment>,
    pub outside_voice: Option<RoleAssignment>,
    pub web_search: Option<RoleAssignment>,
    pub image: Option<RoleAssignment>,
    pub classifier: Option<RoleAssignment>,
    pub memory: Option<RoleAssignment>,
}

impl RolesConfig {
    pub fn get(&self, role: ModelRole) -> Option<&RoleAssignment> {
        match role {
            ModelRole::Primary => self.primary.as_ref(),
            ModelRole::Compaction => self.compaction.as_ref(),
            ModelRole::Summaries => self.summaries.as_ref(),
            ModelRole::Title => self.title.as_ref(),
            ModelRole::TurnSummary => self.turn_summary.as_ref(),
            ModelRole::SessionRecap => self.session_recap.as_ref(),
            ModelRole::PromptSuggestion => self.prompt_suggestion.as_ref(),
            ModelRole::Subagent => self.subagent.as_ref(),
            ModelRole::ForkSecondary => self.fork_secondary.as_ref(),
            ModelRole::Planner => self.planner.as_ref(),
            ModelRole::Strategist => self.strategist.as_ref(),
            ModelRole::Executor => self.executor.as_ref(),
            ModelRole::Verifier => self.verifier.as_ref(),
            ModelRole::OutsideVoice => self.outside_voice.as_ref(),
            ModelRole::WebSearch => self.web_search.as_ref(),
            ModelRole::Image => self.image.as_ref(),
            ModelRole::Classifier => self.classifier.as_ref(),
            ModelRole::Memory => self.memory.as_ref(),
        }
    }

    fn merged_over(&self, base: &Self) -> Self {
        let mut merged = base.clone();
        macro_rules! overlay {
            ($field:ident) => {
                if self.$field.is_some() {
                    merged.$field = self.$field.clone();
                }
            };
        }
        overlay!(primary);
        overlay!(compaction);
        overlay!(summaries);
        overlay!(title);
        overlay!(turn_summary);
        overlay!(session_recap);
        overlay!(prompt_suggestion);
        overlay!(subagent);
        overlay!(fork_secondary);
        overlay!(planner);
        overlay!(strategist);
        overlay!(executor);
        overlay!(verifier);
        overlay!(outside_voice);
        overlay!(web_search);
        overlay!(image);
        overlay!(classifier);
        overlay!(memory);
        for (name, assignment) in &self.agents {
            merged.agents.insert(name.clone(), assignment.clone());
        }
        if !self.skeptics.is_empty() {
            merged.skeptics.clone_from(&self.skeptics);
        }
        merged
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionTreeMode {
    Off,
    #[default]
    Manual,
    Agent,
}

impl SessionTreeMode {
    pub fn allows_agent(self) -> bool {
        self == Self::Agent
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextMode {
    Fresh,
    Fork,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeMode {
    Isolated,
    Shared,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationMode {
    None,
    Verifier,
    OutsideVoice,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheScope {
    PerAgent,
    SharedSiblings,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutionProfile {
    pub inherits: Option<String>,
    pub roles: RolesConfig,
    pub concurrency: Option<usize>,
    pub context: Option<ContextMode>,
    pub worktree: Option<WorktreeMode>,
    pub max_turns: Option<u64>,
    pub agent_budget: Option<u32>,
    pub token_budget: Option<u64>,
    pub verification: Option<VerificationMode>,
    pub retry_limit: Option<u32>,
    pub cache_scope: Option<CacheScope>,
    pub compaction: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedExecutionProfile {
    pub roles: RolesConfig,
    pub concurrency: usize,
    pub context: ContextMode,
    pub worktree: WorktreeMode,
    pub max_turns: u64,
    pub agent_budget: u32,
    pub token_budget: u64,
    pub verification: VerificationMode,
    pub retry_limit: u32,
    pub cache_scope: CacheScope,
    pub compaction: Option<String>,
}

impl Default for ResolvedExecutionProfile {
    fn default() -> Self {
        Self {
            roles: RolesConfig::default(),
            concurrency: 8,
            context: ContextMode::Fresh,
            worktree: WorktreeMode::Isolated,
            max_turns: 0,
            agent_budget: 128,
            token_budget: 0,
            verification: VerificationMode::Verifier,
            retry_limit: 1,
            cache_scope: CacheScope::SharedSiblings,
            compaction: None,
        }
    }
}

impl ResolvedExecutionProfile {
    fn overlay(&mut self, profile: &ExecutionProfile) {
        self.roles = profile.roles.merged_over(&self.roles);
        if let Some(value) = profile.concurrency {
            self.concurrency = value;
        }
        if let Some(value) = profile.context {
            self.context = value;
        }
        if let Some(value) = profile.worktree {
            self.worktree = value;
        }
        if let Some(value) = profile.max_turns {
            self.max_turns = value;
        }
        if let Some(value) = profile.agent_budget {
            self.agent_budget = value;
        }
        if let Some(value) = profile.token_budget {
            self.token_budget = value;
        }
        if let Some(value) = profile.verification {
            self.verification = value;
        }
        if let Some(value) = profile.retry_limit {
            self.retry_limit = value;
        }
        if let Some(value) = profile.cache_scope {
            self.cache_scope = value;
        }
        if profile.compaction.is_some() {
            self.compaction.clone_from(&profile.compaction);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolPolicy {
    pub allow: Vec<String>,
    pub deny: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeLimits {
    pub max_turns: Option<u64>,
    pub token_budget: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentModeProfile {
    pub inherits: Option<String>,
    pub roles: RolesConfig,
    pub effort: Option<ReasoningEffort>,
    pub tools: ToolPolicy,
    pub permission_mode: Option<String>,
    pub profile: Option<String>,
    pub compaction: Option<String>,
    pub memory: Option<bool>,
    pub outside_voice: Option<String>,
    pub limits: ModeLimits,
    pub behavior: IndexMap<String, toml::Value>,
}

impl AgentModeProfile {
    fn overlay(&mut self, child: &Self) {
        self.roles = child.roles.merged_over(&self.roles);
        if child.effort.is_some() {
            self.effort = child.effort;
        }
        if !child.tools.allow.is_empty() {
            self.tools.allow.clone_from(&child.tools.allow);
        }
        if !child.tools.deny.is_empty() {
            self.tools.deny.clone_from(&child.tools.deny);
        }
        if child.permission_mode.is_some() {
            self.permission_mode.clone_from(&child.permission_mode);
        }
        if child.profile.is_some() {
            self.profile.clone_from(&child.profile);
        }
        if child.compaction.is_some() {
            self.compaction.clone_from(&child.compaction);
        }
        if child.memory.is_some() {
            self.memory = child.memory;
        }
        if child.outside_voice.is_some() {
            self.outside_voice.clone_from(&child.outside_voice);
        }
        if child.limits.max_turns.is_some() {
            self.limits.max_turns = child.limits.max_turns;
        }
        if child.limits.token_budget.is_some() {
            self.limits.token_budget = child.limits.token_budget;
        }
        for (key, value) in &child.behavior {
            self.behavior.insert(key.clone(), value.clone());
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileRuntimeOverrides {
    pub model: Option<String>,
    pub effort: Option<ReasoningEffort>,
    pub mode: Option<String>,
    pub execution_profile: Option<String>,
    pub compaction: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRole {
    pub model: String,
    pub effort: Option<ReasoningEffort>,
    pub agent_type: Option<String>,
    pub inherited_primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProfile {
    pub mode: String,
    pub execution_profile_name: String,
    pub execution_profile: ResolvedExecutionProfile,
    pub roles: BTreeMap<ModelRole, ResolvedRole>,
    pub assignments: RolesConfig,
    pub behavior: Option<String>,
    pub behavior_override: Option<BehaviorConfig>,
    pub tools: ToolPolicy,
    pub permission_mode: Option<String>,
    /// Profile-layer spelling: `follow_up` maps to legacy Queue, `steer` to Steer.
    /// `None` lets the legacy `[ui].follow_up_behavior` alias supply the value.
    pub mid_turn_input: Option<String>,
    pub compaction: Option<String>,
    pub memory: bool,
    pub memory_override: Option<bool>,
    pub outside_voice: Option<String>,
    pub limits: ModeLimits,
    pub session_tree: SessionTreeMode,
    /// Present when an unauthenticated primary was replaced with a credential-backed provider model.
    pub credential_fallback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    #[error("unknown {kind} `{name}`")]
    UnknownEntry { kind: &'static str, name: String },
    #[error("inheritance cycle in {kind}: {chain}")]
    InheritanceCycle { kind: &'static str, chain: String },
    #[error("{kind} `{name}` has an empty inheritance parent")]
    EmptyParent { kind: &'static str, name: String },
    #[error("invalid mode behavior override: {0}")]
    InvalidBehaviorOverride(String),
    #[error("invalid session_tree `{value}`; expected off, manual, or agent")]
    InvalidSessionTree { value: String },
    #[error("invalid execution profile `{name}`: {reason}")]
    InvalidExecutionProfile { name: String, reason: String },
    #[error("mid_turn_input must be `follow_up` or `steer`, got `{0}`")]
    InvalidMidTurnInput(String),
}

fn inheritance_chain<T>(
    entries: &IndexMap<String, T>,
    name: &str,
    kind: &'static str,
    parent: impl Fn(&T) -> Option<&str>,
) -> Result<Vec<String>, ProfileError> {
    let mut chain = Vec::new();
    let mut seen = BTreeSet::new();
    let mut current = name.to_owned();
    loop {
        if !seen.insert(current.clone()) {
            chain.push(current);
            return Err(ProfileError::InheritanceCycle {
                kind,
                chain: chain.join(" -> "),
            });
        }
        let entry = entries
            .get(&current)
            .ok_or_else(|| ProfileError::UnknownEntry {
                kind,
                name: current.clone(),
            })?;
        chain.push(current.clone());
        match parent(entry) {
            Some(parent) if parent.trim().is_empty() => {
                return Err(ProfileError::EmptyParent {
                    kind,
                    name: current,
                });
            }
            Some(parent) => current = parent.to_owned(),
            None => return Ok(chain),
        }
    }
}

impl ResolvedProfile {
    pub fn resolve(
        roles: &RolesConfig,
        behaviors: &IndexMap<String, BehaviorConfig>,
        profiles: &IndexMap<String, ExecutionProfile>,
        modes: &IndexMap<String, AgentModeProfile>,
        default_primary: &str,
        default_profile: &str,
        overrides: &ProfileRuntimeOverrides,
    ) -> Result<Self, ProfileError> {
        let mode_name = overrides.mode.as_deref().unwrap_or("default");
        let mut resolved_mode = AgentModeProfile::default();
        if mode_name != "default" || modes.contains_key(mode_name) {
            let chain =
                inheritance_chain(modes, mode_name, "mode", |mode| mode.inherits.as_deref())?;
            for name in chain.iter().rev() {
                resolved_mode.overlay(&modes[name]);
            }
        }
        let inherited_roles = resolved_mode.roles.merged_over(roles);
        let profile_name = overrides
            .execution_profile
            .as_deref()
            .or(resolved_mode.profile.as_deref())
            .unwrap_or(default_profile);
        let mut execution_profile = ResolvedExecutionProfile::default();
        if !profiles.is_empty() || profile_name != "default" {
            let profile_chain =
                inheritance_chain(profiles, profile_name, "execution profile", |profile| {
                    profile.inherits.as_deref()
                })?;
            for name in profile_chain.iter().rev() {
                execution_profile.overlay(&profiles[name]);
            }
        }
        if execution_profile.concurrency == 0
            || execution_profile.concurrency > xai_workflow::MAX_PARALLEL
        {
            return Err(ProfileError::InvalidExecutionProfile {
                name: profile_name.to_owned(),
                reason: format!("concurrency must be in 1..={}", xai_workflow::MAX_PARALLEL),
            });
        }
        if execution_profile.agent_budget == 0
            || execution_profile.agent_budget > xai_workflow::MAX_AGENT_BUDGET as u32
        {
            return Err(ProfileError::InvalidExecutionProfile {
                name: profile_name.to_owned(),
                reason: format!(
                    "agent_budget must be in 1..={}",
                    xai_workflow::MAX_AGENT_BUDGET
                ),
            });
        }
        let primary_assignment = overrides
            .model
            .as_ref()
            .map(|model| RoleAssignment::Inherit(model.clone()))
            .or_else(|| inherited_roles.primary.clone());
        let primary_model = primary_assignment
            .as_ref()
            .and_then(RoleAssignment::model)
            .unwrap_or(default_primary)
            .to_owned();
        let primary_effort = overrides
            .effort
            .or(resolved_mode.effort)
            .or_else(|| primary_assignment.as_ref().and_then(RoleAssignment::effort));
        let effective_roles = inherited_roles.merged_over(&execution_profile.roles);
        let mut resolved_roles = BTreeMap::new();
        for role in ModelRole::ALL {
            let assignment = effective_roles.get(role).or_else(|| match role {
                ModelRole::Title
                | ModelRole::TurnSummary
                | ModelRole::SessionRecap
                | ModelRole::PromptSuggestion => effective_roles.get(ModelRole::Summaries),
                ModelRole::ForkSecondary => effective_roles.get(ModelRole::Subagent),
                _ => None,
            });
            let model = if role == ModelRole::Primary {
                primary_model.clone()
            } else {
                assignment
                    .and_then(RoleAssignment::model)
                    .unwrap_or(&primary_model)
                    .to_owned()
            };
            resolved_roles.insert(
                role,
                ResolvedRole {
                    model,
                    effort: assignment
                        .and_then(RoleAssignment::effort)
                        .or(primary_effort),
                    agent_type: assignment
                        .and_then(RoleAssignment::agent_type)
                        .map(str::to_owned),
                    inherited_primary: assignment.and_then(RoleAssignment::model).is_none(),
                },
            );
        }
        let behavior = resolved_mode
            .behavior
            .get("id")
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        let mut session_tree = SessionTreeMode::default();
        if let Some(behavior) = behavior.as_deref() {
            let chain = xai_grok_sampling_types::behavior_inheritance_chain(behaviors, behavior)
                .map_err(|error| match error {
                    xai_grok_sampling_types::BehaviorResolutionError::UnknownEntry(name) => {
                        ProfileError::UnknownEntry {
                            kind: "behavior",
                            name,
                        }
                    }
                    xai_grok_sampling_types::BehaviorResolutionError::InheritanceCycle(chain) => {
                        ProfileError::InheritanceCycle {
                            kind: "behavior",
                            chain,
                        }
                    }
                    xai_grok_sampling_types::BehaviorResolutionError::EmptyParent(name) => {
                        ProfileError::EmptyParent {
                            kind: "behavior",
                            name,
                        }
                    }
                })?;
            for name in chain.iter().rev() {
                if let Some(value) = behaviors[name].session_tree {
                    session_tree = match value {
                        xai_grok_sampling_types::SessionTreeMode::Off => SessionTreeMode::Off,
                        xai_grok_sampling_types::SessionTreeMode::Manual => SessionTreeMode::Manual,
                        xai_grok_sampling_types::SessionTreeMode::Agent => SessionTreeMode::Agent,
                    };
                }
            }
        }
        let mid_turn_input = if let Some(value) = resolved_mode
            .behavior
            .get("mid_turn_input")
            .and_then(toml::Value::as_str)
        {
            Some(value.to_owned())
        } else {
            behavior.as_deref().and_then(|id| {
                xai_grok_sampling_types::behavior_inheritance_chain(behaviors, id)
                    .ok()
                    .and_then(|chain| {
                        chain.iter().rev().find_map(|name| {
                            behaviors.get(name).and_then(|behavior| {
                                behavior.mid_turn_input.map(|value| match value {
                                    xai_grok_sampling_types::MidTurnInput::FollowUp => {
                                        "follow_up".to_owned()
                                    }
                                    xai_grok_sampling_types::MidTurnInput::Steer => {
                                        "steer".to_owned()
                                    }
                                })
                            })
                        })
                    })
            })
        };
        if let Some(value) = mid_turn_input.as_deref()
            && !matches!(value, "follow_up" | "steer")
        {
            return Err(ProfileError::InvalidMidTurnInput(value.to_owned()));
        }
        let behavior_override = if resolved_mode.behavior.is_empty() {
            None
        } else {
            let table = resolved_mode
                .behavior
                .iter()
                .filter(|(key, _)| key.as_str() != "id")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            Some(
                toml::Value::Table(table)
                    .try_into()
                    .map_err(|error: toml::de::Error| {
                        ProfileError::InvalidBehaviorOverride(error.to_string())
                    })?,
            )
        };
        Ok(Self {
            mode: mode_name.to_owned(),
            execution_profile_name: profile_name.to_owned(),
            mid_turn_input,
            compaction: overrides
                .compaction
                .clone()
                .or(resolved_mode.compaction.clone())
                .or(execution_profile.compaction.clone()),
            memory: resolved_mode.memory.unwrap_or(false),
            memory_override: resolved_mode.memory,
            outside_voice: resolved_mode.outside_voice.clone(),
            tools: resolved_mode.tools,
            permission_mode: resolved_mode.permission_mode,
            limits: resolved_mode.limits,
            credential_fallback: None,
            execution_profile,
            roles: resolved_roles,
            assignments: effective_roles,
            behavior,
            behavior_override,
            session_tree,
        })
    }

    pub fn role(&self, role: ModelRole) -> &ResolvedRole {
        &self.roles[&role]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub context_window: Option<u64>,
    pub supports_reasoning_effort: bool,
    pub accepts_images: Option<bool>,
    pub supports_backend_search: bool,
    pub stream_tool_calls: Option<bool>,
}

impl ModelCapabilities {
    pub fn from_meta(meta: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        let boolean = |key| {
            meta.and_then(|meta| meta.get(key))
                .and_then(serde_json::Value::as_bool)
        };
        Self {
            context_window: meta
                .and_then(|meta| meta.get("totalContextTokens"))
                .and_then(serde_json::Value::as_u64),
            supports_reasoning_effort: boolean("supportsReasoningEffort").unwrap_or(false),
            accepts_images: boolean("acceptsImages"),
            supports_backend_search: boolean("supportsBackendSearch").unwrap_or(false),
            stream_tool_calls: boolean("streamToolCalls"),
        }
    }

    pub fn supports_role(self, role: ModelRole) -> bool {
        match role {
            ModelRole::Image => self.accepts_images != Some(false),
            ModelRole::WebSearch => self.supports_backend_search,
            ModelRole::Subagent
            | ModelRole::Planner
            | ModelRole::Strategist
            | ModelRole::Executor
            | ModelRole::Verifier => self.stream_tool_calls != Some(false),
            ModelRole::Compaction => self.context_window.is_some_and(|window| window > 0),
            _ => true,
        }
    }
}

/// Apply an explicitly configured role to a legacy disk-resolved model and effort.
/// Unconfigured roles return without changing the legacy defaults or remote layers.
pub(crate) fn apply_role_to_legacy_settings(
    raw: &toml::Value,
    role: ModelRole,
    session_model: &str,
    model: &mut String,
    effort: &mut ReasoningEffort,
) {
    let roles: RolesConfig = raw
        .get("roles")
        .and_then(|value| value.clone().try_into().ok())
        .unwrap_or_default();
    let configured = roles.get(role).or_else(|| match role {
        ModelRole::Title
        | ModelRole::TurnSummary
        | ModelRole::SessionRecap
        | ModelRole::PromptSuggestion => roles.get(ModelRole::Summaries),
        _ => None,
    });
    if configured.is_none() {
        return;
    }
    let mut config = match crate::agent::config::Config::new_from_toml_cfg(raw) {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(error = %error, "profile layer: role resolution failed");
            return;
        }
    };
    if !session_model.is_empty() {
        config.default_model_override = Some(session_model.to_owned());
    }
    match config.resolve_profile() {
        Ok(profile) => {
            let resolved = profile.role(role);
            model.clone_from(&resolved.model);
            if let Some(value) = resolved.effort {
                *effort = value;
            }
        }
        Err(error) => tracing::warn!(error = %error, "profile layer: role resolution failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(value: &str) -> RoleAssignment {
        RoleAssignment::Inherit(value.to_owned())
    }

    #[test]
    fn roles_inherit_primary_and_keep_role_effort() {
        let roles = RolesConfig {
            primary: Some(model("primary-model")),
            compaction: Some(RoleAssignment::Detailed {
                model: "compact-model".to_owned(),
                effort: Some(ReasoningEffort::Low),
                agent_type: None,
            }),
            ..RolesConfig::default()
        };
        let profiles = IndexMap::from([("default".to_owned(), ExecutionProfile::default())]);
        let resolved = ResolvedProfile::resolve(
            &roles,
            &IndexMap::new(),
            &profiles,
            &IndexMap::new(),
            "fallback",
            "default",
            &ProfileRuntimeOverrides::default(),
        )
        .unwrap();
        assert_eq!(resolved.role(ModelRole::Summaries).model, "primary-model");
        assert!(resolved.role(ModelRole::Summaries).inherited_primary);
        assert_eq!(resolved.role(ModelRole::Compaction).model, "compact-model");
        assert_eq!(
            resolved.role(ModelRole::Compaction).effort,
            Some(ReasoningEffort::Low)
        );
    }

    #[test]
    fn cli_model_and_effort_override_mode_roles() {
        let roles = RolesConfig {
            primary: Some(model("user")),
            ..RolesConfig::default()
        };
        let modes = IndexMap::from([(
            "review".to_owned(),
            AgentModeProfile {
                roles: RolesConfig {
                    primary: Some(model("mode")),
                    ..RolesConfig::default()
                },
                ..AgentModeProfile::default()
            },
        )]);
        let profiles = IndexMap::from([("default".to_owned(), ExecutionProfile::default())]);
        let resolved = ResolvedProfile::resolve(
            &roles,
            &IndexMap::new(),
            &profiles,
            &modes,
            "fallback",
            "default",
            &ProfileRuntimeOverrides {
                model: Some("cli".to_owned()),
                effort: Some(ReasoningEffort::High),
                mode: Some("review".to_owned()),
                ..ProfileRuntimeOverrides::default()
            },
        )
        .unwrap();
        assert_eq!(resolved.role(ModelRole::Primary).model, "cli");
        assert_eq!(resolved.role(ModelRole::Executor).model, "cli");
        assert_eq!(
            resolved.role(ModelRole::Executor).effort,
            Some(ReasoningEffort::High)
        );
    }

    #[test]
    fn every_table_rejects_inheritance_cycles() {
        let behaviors = IndexMap::from([
            (
                "a".to_owned(),
                BehaviorConfig {
                    inherits: Some("b".to_owned()),
                    ..BehaviorConfig::default()
                },
            ),
            (
                "b".to_owned(),
                BehaviorConfig {
                    inherits: Some("a".to_owned()),
                    ..BehaviorConfig::default()
                },
            ),
        ]);
        let modes = IndexMap::from([(
            "cycle".to_owned(),
            AgentModeProfile {
                behavior: IndexMap::from([("id".to_owned(), toml::Value::String("a".to_owned()))]),
                ..AgentModeProfile::default()
            },
        )]);
        let profiles = IndexMap::from([("default".to_owned(), ExecutionProfile::default())]);
        let error = ResolvedProfile::resolve(
            &RolesConfig::default(),
            &behaviors,
            &profiles,
            &modes,
            "fallback",
            "default",
            &ProfileRuntimeOverrides {
                mode: Some("cycle".to_owned()),
                ..ProfileRuntimeOverrides::default()
            },
        )
        .unwrap_err();
        assert!(matches!(
            error,
            ProfileError::InheritanceCycle {
                kind: "behavior",
                ..
            }
        ));
    }

    #[test]
    fn execution_profile_enforces_hard_limits() {
        for profile in [
            ExecutionProfile {
                concurrency: Some(0),
                ..Default::default()
            },
            ExecutionProfile {
                concurrency: Some(xai_workflow::MAX_PARALLEL + 1),
                ..Default::default()
            },
            ExecutionProfile {
                agent_budget: Some(0),
                ..Default::default()
            },
            ExecutionProfile {
                agent_budget: Some(xai_workflow::MAX_AGENT_BUDGET as u32 + 1),
                ..Default::default()
            },
        ] {
            let error = ResolvedProfile::resolve(
                &RolesConfig::default(),
                &IndexMap::new(),
                &IndexMap::from([("invalid".into(), profile)]),
                &IndexMap::new(),
                "fallback",
                "invalid",
                &ProfileRuntimeOverrides::default(),
            )
            .unwrap_err();
            assert!(matches!(
                error,
                ProfileError::InvalidExecutionProfile { .. }
            ));
        }
    }

    #[test]
    fn capability_filter_rejects_only_known_role_mismatches() {
        let text_only = serde_json::json!({
            "totalContextTokens": 128_000,
            "acceptsImages": false,
            "supportsBackendSearch": false,
            "streamToolCalls": false,
        });
        let capabilities = ModelCapabilities::from_meta(text_only.as_object());
        assert!(!capabilities.supports_role(ModelRole::Image));
        assert!(!capabilities.supports_role(ModelRole::WebSearch));
        assert!(!capabilities.supports_role(ModelRole::Planner));
        assert!(capabilities.supports_role(ModelRole::Compaction));
        assert!(capabilities.supports_role(ModelRole::Summaries));
        let unknown = ModelCapabilities::from_meta(None);
        assert!(unknown.supports_role(ModelRole::Image));
        assert!(unknown.supports_role(ModelRole::Planner));
    }

    #[test]
    fn profile_inheritance_composes_parent_then_child() {
        let profiles = IndexMap::from([
            (
                "base".to_owned(),
                ExecutionProfile {
                    concurrency: Some(3),
                    roles: RolesConfig {
                        verifier: Some(model("reviewer")),
                        ..RolesConfig::default()
                    },
                    ..ExecutionProfile::default()
                },
            ),
            (
                "child".to_owned(),
                ExecutionProfile {
                    inherits: Some("base".to_owned()),
                    concurrency: Some(5),
                    ..ExecutionProfile::default()
                },
            ),
        ]);
        let resolved = ResolvedProfile::resolve(
            &RolesConfig::default(),
            &IndexMap::new(),
            &profiles,
            &IndexMap::new(),
            "fallback",
            "child",
            &ProfileRuntimeOverrides::default(),
        )
        .unwrap();
        assert_eq!(resolved.execution_profile.concurrency, 5);
        assert_eq!(
            resolved.execution_profile.roles.verifier,
            Some(model("reviewer"))
        );
    }
}
