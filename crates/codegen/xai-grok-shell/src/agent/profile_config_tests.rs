use super::config::Config;
use super::profile::ModelRole;
use xai_grok_sampling_types::ReasoningEffort;

#[test]
fn orchestration_defaults_to_explicit_and_deserializes_opt_ins() {
    assert_eq!(
        Config::default().orchestration,
        xai_grok_swarm::OrchestrationMode::Explicit
    );
    let raw: toml::Value = toml::from_str("orchestration = \"ask\"").unwrap();
    let config = Config::new_from_toml_cfg(&raw).unwrap();
    assert_eq!(config.orchestration, xai_grok_swarm::OrchestrationMode::Ask);
}

#[test]
fn mid_turn_input_resolves_behavior_inheritance_mode_override_and_queue_default() {
    let raw: toml::Value = toml::from_str(
        r#"
        [models]
        default = "primary"
        [behaviors.base]
        mid_turn_input = "steer"
        [behaviors.child]
        inherits = "base"
        [modes.work]
        behavior = { id = "child" }
        "#,
    )
    .unwrap();
    let mut config = Config::new_from_toml_cfg(&raw).unwrap();
    config.default_mode = Some("work".into());
    let resolved = config.resolve_profile().unwrap();
    assert_eq!(resolved.mid_turn_input.as_deref(), Some("steer"));
    assert_eq!(
        crate::util::config::follow_up_behavior_from_config(&config),
        "steer"
    );

    let plain =
        Config::new_from_toml_cfg(&toml::from_str("[models]\ndefault='p'\n").unwrap()).unwrap();
    assert_eq!(plain.resolve_profile().unwrap().mid_turn_input, None);
    assert_eq!(
        crate::util::config::follow_up_behavior_from_config(&plain),
        "queue"
    );
}

#[test]
fn typed_roles_and_modes_resolve_from_real_config_parser() {
    let raw: toml::Value = toml::from_str(
        r#"
        [models]
        default = "legacy-primary"
        session_summary = "legacy-summary"

        [roles]
        primary = "typed-primary"
        compaction = { model = "typed-compaction", effort = "low" }

        [modes.review]
        roles = { summaries = "mode-summary" }
        memory = true

        [profiles.default]
        concurrency = 6
        "#,
    )
    .unwrap();
    let mut config = Config::new_from_toml_cfg(&raw).unwrap();
    config.default_mode = Some("review".to_owned());
    let resolved = config.resolve_profile().unwrap();
    assert_eq!(resolved.role(ModelRole::Primary).model, "typed-primary");
    assert_eq!(
        resolved.role(ModelRole::Compaction).model,
        "typed-compaction"
    );
    assert_eq!(
        resolved.role(ModelRole::Compaction).effort,
        Some(ReasoningEffort::Low)
    );
    assert_eq!(resolved.role(ModelRole::Summaries).model, "mode-summary");
    assert_eq!(resolved.role(ModelRole::Executor).model, "typed-primary");
    assert!(resolved.memory);
    assert_eq!(resolved.execution_profile.concurrency, 6);
}

#[test]
fn default_mode_setting_and_complete_mode_policy_parse_from_toml() {
    let raw: toml::Value = toml::from_str(
        r#"
        default_mode = "work"
        default_profile = "safe"
        [modes.work]
        inherits = "tickets"
        effort = "high"
        tools = { allow = ["read*"], deny = ["read_secret"] }
        permission_mode = "plan"
        profile = "safe"
        compaction = "evict"
        memory = false
        limits = { max_turns = 4, token_budget = 900 }
        [profiles.safe]
        concurrency = 2
        "#,
    )
    .unwrap();
    let config = Config::new_from_toml_cfg(&raw).unwrap();
    let resolved = config.resolve_profile().unwrap();
    assert_eq!(resolved.mode, "work");
    assert_eq!(resolved.execution_profile_name, "safe");
    assert_eq!(resolved.execution_profile.concurrency, 2);
    assert_eq!(resolved.permission_mode.as_deref(), Some("plan"));
    assert_eq!(resolved.compaction.as_deref(), Some("evict"));
    assert_eq!(resolved.limits.max_turns, Some(4));
    assert_eq!(resolved.limits.token_budget, Some(900));
    assert!(!resolved.memory);
    assert_eq!(resolved.tools.allow, ["read*"]);
}

#[test]
fn built_in_default_tickets_and_flow_resolve_without_config_entries() {
    let config = Config::default();
    assert_eq!(config.resolve_profile().unwrap().mode, "default");
    assert!(config.resolve_profile_for_mode("tickets").unwrap().memory);
    assert_eq!(
        config.resolve_profile_for_mode("flow").unwrap().mode,
        "flow"
    );
}

#[test]
fn legacy_model_pins_alias_into_roles_without_changing_resolution() {
    let raw: toml::Value = toml::from_str(
        r#"
        [models]
        default = "legacy-primary"
        session_summary = "legacy-summary"
        web_search = "legacy-search"
        image_description = "legacy-image"

        [compaction]
        model = "legacy-compaction"
        effort = "xHigh"
        "#,
    )
    .unwrap();
    let config = Config::new_from_toml_cfg(&raw).unwrap();
    let resolved = config.resolve_profile().unwrap();
    assert_eq!(resolved.role(ModelRole::Primary).model, "legacy-primary");
    assert_eq!(
        resolved.role(ModelRole::Compaction).model,
        "legacy-compaction"
    );
    assert_eq!(
        resolved.role(ModelRole::Compaction).effort,
        Some(ReasoningEffort::Xhigh)
    );
    assert_eq!(resolved.role(ModelRole::Summaries).model, "legacy-summary");
    assert_eq!(resolved.role(ModelRole::WebSearch).model, "legacy-search");
    assert_eq!(resolved.role(ModelRole::Image).model, "legacy-image");
    assert_eq!(resolved.role(ModelRole::Subagent).model, "legacy-primary");
}

#[test]
fn divergent_legacy_roles_retain_models_efforts_and_goal_harnesses() {
    let raw: toml::Value = toml::from_str(
        r#"
        [models]
        default = "primary"
        prompt_suggestion = "suggest"
        [turn_summary]
        model = "turn"
        reasoning_effort = "medium"
        [session_recap]
        model = "recap"
        reasoning_effort = "high"
        [auto_mode]
        classifier_model = "classifier"
        reasoning_effort = "low"
        [ui]
        fork_secondary_model = "fork"
        [subagents.models]
        reviewer = "agent-review"
        [goal]
        planner_model = { model = "plan", agent_type = "plan-harness" }
        strategist_model = { model = "strategy", agent_type = "strategy-harness" }
        skeptic_models = [{ model = "skeptic", agent_type = "skeptic-harness" }]
        [compaction.memory_flush]
        flush_model = "memory"
        "#,
    )
    .unwrap();
    let resolved = Config::new_from_toml_cfg(&raw)
        .unwrap()
        .resolve_profile()
        .unwrap();
    assert_eq!(resolved.role(ModelRole::TurnSummary).model, "turn");
    assert_eq!(
        resolved.role(ModelRole::TurnSummary).effort,
        Some(ReasoningEffort::Medium)
    );
    assert_eq!(resolved.role(ModelRole::SessionRecap).model, "recap");
    assert_eq!(resolved.role(ModelRole::PromptSuggestion).model, "suggest");
    assert_eq!(resolved.role(ModelRole::Classifier).model, "classifier");
    assert_eq!(resolved.role(ModelRole::ForkSecondary).model, "fork");
    assert_eq!(resolved.role(ModelRole::Memory).model, "memory");
    assert_eq!(resolved.role(ModelRole::Planner).model, "plan");
    assert_eq!(
        resolved.role(ModelRole::Planner).agent_type.as_deref(),
        Some("plan-harness")
    );
    assert_eq!(resolved.role(ModelRole::Strategist).model, "strategy");
    assert_eq!(
        resolved.assignments.agents["reviewer"].model(),
        Some("agent-review")
    );
    assert_eq!(resolved.assignments.skeptics.len(), 1);
    assert_eq!(
        resolved.assignments.skeptics[0].agent_type(),
        Some("skeptic-harness")
    );
}

#[test]
fn behavior_cycles_and_unknown_model_parents_fail_config_load() {
    let cyclic: toml::Value = toml::from_str(
        r#"
        [behaviors.a]
        inherits = "b"
        [behaviors.b]
        inherits = "a"
        "#,
    )
    .unwrap();
    assert!(
        Config::new_from_toml_cfg(&cyclic)
            .unwrap_err()
            .contains("cycle")
    );

    let unknown: toml::Value = toml::from_str(
        r#"
        [model.bad]
        behavior = "missing"
        "#,
    )
    .unwrap();
    assert!(
        Config::new_from_toml_cfg(&unknown)
            .unwrap_err()
            .contains("model.bad.behavior")
    );
}

#[test]
fn cli_primary_overrides_mode_and_legacy_configuration() {
    let raw: toml::Value = toml::from_str(
        r#"
        [models]
        default = "legacy"
        [roles]
        primary = "typed"
        [modes.work]
        roles = { primary = "mode" }
        "#,
    )
    .unwrap();
    let mut config = Config::new_from_toml_cfg(&raw).unwrap();
    config.default_mode = Some("work".to_owned());
    config.default_model_override = Some("flag".to_owned());
    config.reasoning_effort_override = Some(ReasoningEffort::Max);
    let resolved = config.resolve_profile().unwrap();
    assert_eq!(resolved.role(ModelRole::Primary).model, "flag");
    assert_eq!(resolved.role(ModelRole::Verifier).model, "flag");
    assert_eq!(
        resolved.role(ModelRole::Verifier).effort,
        Some(ReasoningEffort::Max)
    );
}

#[test]
fn session_tree_defaults_to_manual_and_agent_mode_is_explicit() {
    let config =
        crate::agent::config::Config::new_from_toml_cfg(&toml::Value::Table(toml::map::Map::new()))
            .unwrap();
    assert_eq!(
        config.resolve_profile().unwrap().session_tree,
        crate::agent::profile::SessionTreeMode::Manual
    );

    let config = crate::agent::config::Config::new_from_toml_cfg(
        &toml::toml! {
            session_tree = "agent"
        }
        .into(),
    )
    .unwrap();
    assert!(
        config
            .resolve_profile()
            .unwrap()
            .session_tree
            .allows_agent()
    );
}

#[test]
fn behavior_overrides_session_tree_mode() {
    let config = crate::agent::config::Config::new_from_toml_cfg(
        &toml::toml! {
            session_tree = "agent"
            default_mode = "careful"
            [behaviors.base]
            session_tree = "agent"
            [behaviors.restricted]
            inherits = "base"
            session_tree = "off"
            [modes.careful]
            behavior = { id = "restricted" }
        }
        .into(),
    )
    .unwrap();
    assert_eq!(
        config.resolve_profile().unwrap().session_tree,
        crate::agent::profile::SessionTreeMode::Off
    );
}

#[test]
fn all_stage_one_legacy_role_aliases_resolve() {
    let raw: toml::Value = toml::from_str(
        r#"
        [models]
        default = "legacy-primary"
        default_reasoning_effort = "high"
        prompt_suggestion = "legacy-prompt"

        [turn_summary]
        model = "legacy-turn"
        reasoning_effort = "medium"

        [session_recap]
        model = "legacy-recap"
        reasoning_effort = "low"

        [subagents.models]
        explore = "legacy-explore"

        [ui]
        fork_secondary_model = "legacy-fork"

        [goal]
        planner_model = { model = "legacy-planner", agent_type = "planner-agent" }
        strategist_model = { model = "legacy-strategist", agent_type = "strategist-agent" }
        skeptic_models = [{ model = "legacy-skeptic", agent_type = "skeptic-agent" }]

        [auto_mode]
        classifier_model = "legacy-classifier"
        reasoning_effort = "minimal"

        [compaction.memory_flush]
        flush_model = "legacy-memory"
        "#,
    )
    .unwrap();
    let config = Config::new_from_toml_cfg(&raw).unwrap();
    let resolved = config.resolve_profile().unwrap();
    assert_eq!(resolved.role(ModelRole::Primary).model, "legacy-primary");
    assert_eq!(
        resolved.role(ModelRole::Primary).effort,
        Some(ReasoningEffort::High)
    );
    assert_eq!(resolved.role(ModelRole::TurnSummary).model, "legacy-turn");
    assert_eq!(resolved.role(ModelRole::SessionRecap).model, "legacy-recap");
    assert_eq!(
        resolved.role(ModelRole::PromptSuggestion).model,
        "legacy-prompt"
    );
    assert_eq!(resolved.role(ModelRole::ForkSecondary).model, "legacy-fork");
    assert_eq!(resolved.role(ModelRole::Planner).model, "legacy-planner");
    assert_eq!(
        resolved.role(ModelRole::Strategist).model,
        "legacy-strategist"
    );
    assert_eq!(
        resolved.role(ModelRole::Classifier).model,
        "legacy-classifier"
    );
    assert_eq!(resolved.role(ModelRole::Memory).model, "legacy-memory");
    assert_eq!(
        resolved.role(ModelRole::Classifier).effort,
        Some(ReasoningEffort::Minimal)
    );
    assert_eq!(config.roles.agents.get("explore"), None);
    assert_eq!(
        config.subagents.models.get("explore").map(String::as_str),
        Some("legacy-explore")
    );
}

#[test]
fn canonical_roles_win_and_each_conflict_warns_once_per_load() {
    let raw: toml::Value = toml::from_str(
        r#"
        [models]
        default = "legacy-primary"
        session_summary = "legacy-summary"
        [roles]
        primary = "canonical-primary"
        summaries = "canonical-summary"
        "#,
    )
    .unwrap();
    let config = Config::new_from_toml_cfg(&raw).unwrap();
    let resolved = config.resolve_profile().unwrap();
    assert_eq!(resolved.role(ModelRole::Primary).model, "canonical-primary");
    assert_eq!(
        resolved.role(ModelRole::TurnSummary).model,
        "canonical-summary"
    );
    let conflicts: Vec<_> = config
        .config_warnings
        .iter()
        .filter(|warning| {
            warning.kind == super::config_model_override_parse::ConfigWarningKind::DuplicateAlias
        })
        .collect();
    assert_eq!(conflicts.len(), 2);
}

#[test]
fn canonical_model_keeps_unconflicted_legacy_effort() {
    let raw: toml::Value = toml::from_str(
        "[compaction]\nmodel = \"legacy\"\neffort = \"low\"\n[roles]\ncompaction = \"canonical\"\n",
    )
    .unwrap();
    let config = Config::new_from_toml_cfg(&raw).unwrap();
    let role = config
        .resolve_profile()
        .unwrap()
        .role(ModelRole::Compaction)
        .clone();
    assert_eq!(role.model, "canonical");
    assert_eq!(role.effort, Some(ReasoningEffort::Low));
}

#[test]
fn detailed_inherit_keeps_session_primary_and_role_effort() {
    let raw: toml::Value =
        toml::from_str("[roles]\nclassifier = { model = \"inherit\", effort = \"high\" }\n")
            .unwrap();
    let mut config = Config::new_from_toml_cfg(&raw).unwrap();
    config.default_model_override = Some("live-primary".to_owned());
    let resolved = config.resolve_profile().unwrap();
    assert_eq!(resolved.role(ModelRole::Classifier).model, "live-primary");
    assert!(resolved.role(ModelRole::Classifier).inherited_primary);
    assert_eq!(
        resolved.role(ModelRole::Classifier).effort,
        Some(ReasoningEffort::High)
    );
}
