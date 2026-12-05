use std::collections::BTreeSet;

use indexmap::IndexMap;

use super::config::Config;
use super::profile::{AgentModeProfile, ProfileError, ResolvedProfile, ToolPolicy};

pub const DEFAULT_MODE: &str = "default";
pub const TICKETS_MODE: &str = "tickets";
pub const FLOW_MODE: &str = "flow";
pub const CACHE_NOTICE: &str = "The tool/request prefix may change, so the first turn after this switch can miss the prompt cache.";

pub fn builtin_modes() -> IndexMap<String, AgentModeProfile> {
    IndexMap::from([
        (
            DEFAULT_MODE.to_owned(),
            AgentModeProfile {
                permission_mode: Some("default".to_owned()),
                ..AgentModeProfile::default()
            },
        ),
        (
            TICKETS_MODE.to_owned(),
            AgentModeProfile {
                inherits: Some(DEFAULT_MODE.to_owned()),
                memory: Some(true),
                ..AgentModeProfile::default()
            },
        ),
        (
            FLOW_MODE.to_owned(),
            AgentModeProfile {
                inherits: Some(DEFAULT_MODE.to_owned()),
                ..AgentModeProfile::default()
            },
        ),
    ])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeSwitch {
    pub from: String,
    pub to: String,
    pub cache_notice: &'static str,
}

#[derive(Debug, Clone)]
pub struct ModeSession {
    config: Config,
    active: ResolvedProfile,
    pending: Option<ResolvedProfile>,
    turns: u64,
}

impl ModeSession {
    pub fn new(config: Config) -> Result<Self, ProfileError> {
        let active = config.resolve_profile()?;
        Ok(Self {
            config,
            active,
            pending: None,
            turns: 0,
        })
    }

    pub fn active(&self) -> &ResolvedProfile {
        &self.active
    }

    pub(crate) fn active_config(&self) -> Config {
        let mut config = self.config.clone();
        config.default_mode = Some(self.active.mode.clone());
        config
    }

    pub fn pending_name(&self) -> Option<&str> {
        self.pending.as_ref().map(|profile| profile.mode.as_str())
    }

    pub fn turns(&self) -> u64 {
        self.turns
    }

    pub fn names(&self) -> Vec<String> {
        let mut names = BTreeSet::from([
            DEFAULT_MODE.to_owned(),
            TICKETS_MODE.to_owned(),
            FLOW_MODE.to_owned(),
        ]);
        names.extend(self.config.modes.keys().cloned());
        names.into_iter().collect()
    }

    pub fn request(&mut self, name: &str) -> Result<ModeSwitch, ProfileError> {
        let name = name.trim();
        let selected = if name.is_empty() { DEFAULT_MODE } else { name };
        if !builtin_modes().contains_key(selected) && !self.config.modes.contains_key(selected) {
            return Err(ProfileError::UnknownEntry {
                kind: "mode",
                name: selected.to_owned(),
            });
        }
        let pending = self.config.resolve_profile_for_mode(selected)?;
        let from = self.active.mode.clone();
        self.pending = Some(pending);
        Ok(ModeSwitch {
            from,
            to: selected.to_owned(),
            cache_notice: CACHE_NOTICE,
        })
    }

    /// Commits a queued mode once, at the boundary before a new prompt is resolved.
    pub fn begin_turn(&mut self) -> Option<ModeSwitch> {
        self.turns = self.turns.saturating_add(1);
        let pending = self.pending.take()?;
        let switch = ModeSwitch {
            from: self.active.mode.clone(),
            to: pending.mode.clone(),
            cache_notice: CACHE_NOTICE,
        };
        self.active = pending;
        Some(switch)
    }

    pub fn directive(&self) -> Option<&'static str> {
        match self.active.mode.as_str() {
            TICKETS_MODE => Some(
                "Ticket mode is active. Work the ordered ticket tree one ready leaf at a time. \
                 Resume an in-progress leaf first, finish and close it before requesting another. \
                 Use subagents for children of an epic. Do not close a parent with unfinished children.",
            ),
            FLOW_MODE => Some(
                "Typed-flow mode is active. Draft a fixed sequence of typed steps and wait for \
                 explicit user approval. Never execute a draft or move model decisions into control flow.",
            ),
            _ => None,
        }
    }
}

pub fn tool_allowed(policy: &ToolPolicy, name: &str) -> bool {
    if policy
        .deny
        .iter()
        .any(|pattern| tool_matches(pattern, name))
    {
        return false;
    }
    policy.allow.is_empty()
        || policy
            .allow
            .iter()
            .any(|pattern| tool_matches(pattern, name))
}

fn tool_matches(pattern: &str, name: &str) -> bool {
    if pattern == "*" || pattern == name {
        return true;
    }
    let Some(prefix) = pattern.strip_suffix('*') else {
        return false;
    };
    name.starts_with(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::profile::{ModeLimits, ModelRole, RoleAssignment, RolesConfig};

    #[test]
    fn switch_is_pending_until_the_next_turn_boundary() {
        let mut session = ModeSession::new(Config::default()).unwrap();
        let notice = session.request("tickets").unwrap();
        assert_eq!(session.active().mode, "default");
        assert_eq!(session.pending_name(), Some("tickets"));
        assert!(notice.cache_notice.contains("prompt cache"));
        assert_eq!(session.begin_turn().unwrap().to, "tickets");
        assert_eq!(session.active().mode, "tickets");
        assert!(session.active().memory);
        assert!(session.begin_turn().is_none());
    }

    #[test]
    fn builtins_resolve_and_custom_modes_override_all_policy_fields() {
        let mut config = Config::default();
        config.modes.insert(
            "review".to_owned(),
            AgentModeProfile {
                inherits: Some("flow".to_owned()),
                roles: RolesConfig {
                    primary: Some(RoleAssignment::Inherit("review-model".to_owned())),
                    ..RolesConfig::default()
                },
                tools: ToolPolicy {
                    allow: vec!["read*".to_owned()],
                    deny: vec!["read_secret".to_owned()],
                },
                permission_mode: Some("plan".to_owned()),
                profile: Some("default".to_owned()),
                compaction: Some("evict".to_owned()),
                memory: Some(false),
                limits: ModeLimits {
                    max_turns: Some(3),
                    token_budget: Some(500),
                },
                ..AgentModeProfile::default()
            },
        );
        let session = ModeSession::new(config).unwrap();
        let mut session = session;
        session.request("review").unwrap();
        session.begin_turn();
        let resolved = session.active();
        assert_eq!(resolved.role(ModelRole::Primary).model, "review-model");
        assert_eq!(resolved.permission_mode.as_deref(), Some("plan"));
        assert_eq!(resolved.compaction.as_deref(), Some("evict"));
        assert!(!resolved.memory);
        assert_eq!(resolved.limits.max_turns, Some(3));
        assert!(tool_allowed(&resolved.tools, "read_file"));
        assert!(!tool_allowed(&resolved.tools, "read_secret"));
        assert!(!tool_allowed(&resolved.tools, "bash"));
    }

    #[test]
    fn unknown_mode_does_not_disturb_active_or_pending_mode() {
        let mut session = ModeSession::new(Config::default()).unwrap();
        session.request("tickets").unwrap();
        assert!(session.request("missing").is_err());
        assert_eq!(session.pending_name(), Some("tickets"));
    }
}
