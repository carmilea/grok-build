#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigAlias {
    pub legacy: &'static str,
    pub canonical: &'static str,
    pub environment: Option<&'static str>,
}

pub const CONFIG_ALIASES: &[ConfigAlias] = &[
    ConfigAlias {
        legacy: "models.default",
        canonical: "roles.primary",
        environment: Some("GROK_MODEL"),
    },
    ConfigAlias {
        legacy: "models.default_reasoning_effort",
        canonical: "roles.primary.effort",
        environment: Some("GROK_REASONING_EFFORT"),
    },
    ConfigAlias {
        legacy: "compaction.model",
        canonical: "roles.compaction.model",
        environment: Some("GROK_COMPACTION_MODEL"),
    },
    ConfigAlias {
        legacy: "compaction.effort",
        canonical: "roles.compaction.effort",
        environment: Some("GROK_COMPACTION_EFFORT"),
    },
    ConfigAlias {
        legacy: "models.session_summary",
        canonical: "roles.summaries",
        environment: Some("GROK_SESSION_SUMMARY_MODEL"),
    },
    ConfigAlias {
        legacy: "turn_summary.model",
        canonical: "roles.turn_summary",
        environment: Some("GROK_TURN_SUMMARY_MODEL"),
    },
    ConfigAlias {
        legacy: "turn_summary.reasoning_effort",
        canonical: "roles.turn_summary.effort",
        environment: Some("GROK_TURN_SUMMARY_EFFORT"),
    },
    ConfigAlias {
        legacy: "session_recap.model",
        canonical: "roles.session_recap",
        environment: Some("GROK_SESSION_RECAP_MODEL"),
    },
    ConfigAlias {
        legacy: "session_recap.reasoning_effort",
        canonical: "roles.session_recap.effort",
        environment: Some("GROK_SESSION_RECAP_EFFORT"),
    },
    ConfigAlias {
        legacy: "models.prompt_suggestion",
        canonical: "roles.prompt_suggestion",
        environment: Some("GROK_PROMPT_SUGGESTION_MODEL"),
    },
    ConfigAlias {
        legacy: "models.web_search",
        canonical: "roles.web_search",
        environment: Some("GROK_WEB_SEARCH_MODEL"),
    },
    ConfigAlias {
        legacy: "models.image_description",
        canonical: "roles.image",
        environment: Some("GROK_IMAGE_DESCRIPTION_MODEL"),
    },
    ConfigAlias {
        legacy: "subagents.models",
        canonical: "roles.agents",
        environment: None,
    },
    ConfigAlias {
        legacy: "ui.fork_secondary_model",
        canonical: "roles.fork_secondary",
        environment: None,
    },
    ConfigAlias {
        legacy: "ui.follow_up_behavior",
        canonical: "behaviors.<id>.mid_turn_input",
        environment: None,
    },
    ConfigAlias {
        legacy: "goal.planner_model",
        canonical: "roles.planner",
        environment: None,
    },
    ConfigAlias {
        legacy: "goal.strategist_model",
        canonical: "roles.strategist",
        environment: None,
    },
    ConfigAlias {
        legacy: "goal.skeptic_models",
        canonical: "roles.skeptics",
        environment: None,
    },
    ConfigAlias {
        legacy: "auto_mode.classifier_model",
        canonical: "roles.classifier",
        environment: None,
    },
    ConfigAlias {
        legacy: "auto_mode.reasoning_effort",
        canonical: "roles.classifier.effort",
        environment: None,
    },
    ConfigAlias {
        legacy: "compaction.memory_flush.flush_model",
        canonical: "roles.memory",
        environment: None,
    },
];

fn value_at_path<'a>(root: &'a toml::Value, path: &str) -> Option<&'a toml::Value> {
    path.split('.').try_fold(root, |value, key| value.get(key))
}

pub(crate) fn conflict_warnings(
    raw: &toml::Value,
) -> Vec<super::config_model_override_parse::ConfigWarning> {
    CONFIG_ALIASES
        .iter()
        .filter(|alias| {
            value_at_path(raw, alias.legacy).is_some()
                && value_at_path(raw, alias.canonical).is_some()
        })
        .map(|alias| {
            super::config_model_override_parse::ConfigWarning::config_key(
                alias.legacy.to_owned(),
                super::config_model_override_parse::ConfigWarningKind::DuplicateAlias,
                format!(
                    "both `{}` and `{}` are set; the canonical role value wins",
                    alias.legacy, alias.canonical
                ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn alias_inventory_has_unique_legacy_and_canonical_paths() {
        let mut legacy = BTreeSet::new();
        let mut canonical = BTreeSet::new();
        for alias in CONFIG_ALIASES {
            assert!(
                legacy.insert(alias.legacy),
                "duplicate legacy path: {}",
                alias.legacy
            );
            assert!(
                canonical.insert(alias.canonical),
                "duplicate canonical path: {}",
                alias.canonical
            );
        }
    }
}
