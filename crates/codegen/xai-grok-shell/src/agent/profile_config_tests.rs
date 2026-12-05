use super::config::Config;
use super::profile::ModelRole;
use xai_grok_sampling_types::ReasoningEffort;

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
