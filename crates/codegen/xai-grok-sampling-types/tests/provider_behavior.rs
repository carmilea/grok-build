use indexmap::IndexMap;
use xai_grok_sampling_types::{
    ApiBackend, BUILTIN_BEHAVIOR_IDS, BehaviorConfig, BehaviorResolutionError, BehaviorTransport,
    CacheMechanism, EditFormat, HarnessWeight, NudgePolicy, ReasoningReplayClass, SessionTreeMode,
    behavior_inheritance_chain, builtin_behavior, default_behavior_id, resolve_behavior,
    validate_behaviors,
};

#[test]
fn every_builtin_has_complete_typed_wire_tool_prompt_loop_and_harness_data() {
    for id in BUILTIN_BEHAVIOR_IDS {
        let resolved = resolve_behavior(&IndexMap::new(), id, None, None).unwrap();
        assert_eq!(resolved.id, id);
        assert!(
            resolved
                .wire
                .transport
                .matches_backend(match resolved.wire.transport {
                    BehaviorTransport::Responses => &ApiBackend::Responses,
                    BehaviorTransport::Messages => &ApiBackend::Messages,
                    BehaviorTransport::ChatCompletions => &ApiBackend::ChatCompletions,
                })
        );
        assert!(!resolved.prompt.system_prompt_template.is_empty());
        assert!(resolved.loop_policy.empty_response_retry_bound <= 10);
    }
}

#[test]
fn provider_specific_replay_cache_and_dialects_are_pinned() {
    let xai = resolve_behavior(&IndexMap::new(), "xai-responses", None, None).unwrap();
    assert_eq!(xai.wire.reasoning_replay, ReasoningReplayClass::Encrypted);
    assert_eq!(xai.wire.cache_mechanism, CacheMechanism::Implicit);
    assert!(xai.wire.server_side_compaction);

    let anthropic = resolve_behavior(&IndexMap::new(), "anthropic", None, None).unwrap();
    assert_eq!(
        anthropic.wire.reasoning_replay,
        ReasoningReplayClass::Signed
    );
    assert_eq!(anthropic.wire.cache_mechanism, CacheMechanism::Breakpoints);
    assert_eq!(anthropic.tools.edit_format, EditFormat::StringReplace);

    let openai = resolve_behavior(&IndexMap::new(), "openai-responses", None, None).unwrap();
    assert_eq!(openai.tools.edit_format, EditFormat::ApplyPatch);
    assert!(openai.tools.plan_tool);
    assert!(!openai.prompt.planning_instructions);

    let kimi = resolve_behavior(&IndexMap::new(), "kimi", None, None).unwrap();
    assert_eq!(
        kimi.wire.reasoning_replay,
        ReasoningReplayClass::VisibleRequired
    );
    assert_eq!(kimi.wire.cache_mechanism, CacheMechanism::Key);

    let deepseek = resolve_behavior(&IndexMap::new(), "deepseek", None, None).unwrap();
    assert_eq!(
        deepseek.wire.reasoning_replay,
        ReasoningReplayClass::VisibleForbidden
    );
    let h2o = resolve_behavior(&IndexMap::new(), "h2ogpte", None, None).unwrap();
    assert_eq!(h2o.wire.reasoning_replay, ReasoningReplayClass::None);
    assert_eq!(h2o.wire.omit_sampling_parameters, ["reasoning_effort"]);
}

#[test]
fn single_parent_inheritance_and_model_then_mode_overrides_compose() {
    let configured = IndexMap::from([(
        "local".to_owned(),
        BehaviorConfig {
            inherits: Some("openai-responses".to_owned()),
            harness: Some(HarnessWeight::Full),
            ..BehaviorConfig::default()
        },
    )]);
    let model = BehaviorConfig {
        harness: Some(HarnessWeight::Lean),
        session_tree: Some(SessionTreeMode::Off),
        ..BehaviorConfig::default()
    };
    let mode = BehaviorConfig {
        nudge_policy: Some(NudgePolicy::Full),
        ..BehaviorConfig::default()
    };
    let resolved = resolve_behavior(&configured, "local", Some(&model), Some(&mode)).unwrap();
    assert_eq!(resolved.harness, HarnessWeight::Lean);
    assert_eq!(resolved.session_tree, SessionTreeMode::Off);
    assert_eq!(resolved.loop_policy.nudge_policy, NudgePolicy::Full);
    assert_eq!(
        resolved.wire.reasoning_replay,
        ReasoningReplayClass::Encrypted
    );
}

#[test]
fn cycles_unknown_parents_and_empty_parents_are_load_errors() {
    let cyclic = IndexMap::from([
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
    assert!(matches!(
        validate_behaviors(&cyclic),
        Err(BehaviorResolutionError::InheritanceCycle(_))
    ));
    assert!(matches!(
        behavior_inheritance_chain(&IndexMap::new(), "missing"),
        Err(BehaviorResolutionError::UnknownEntry(_))
    ));
    let empty = IndexMap::from([(
        "empty".to_owned(),
        BehaviorConfig {
            inherits: Some(" ".to_owned()),
            ..BehaviorConfig::default()
        },
    )]);
    assert!(matches!(
        validate_behaviors(&empty),
        Err(BehaviorResolutionError::EmptyParent(_))
    ));
}

#[test]
fn detectors_cover_provider_families_and_respect_backend_family() {
    assert_eq!(
        default_behavior_id(
            "https://api.moonshot.ai/v1",
            "kimi-k3",
            &ApiBackend::ChatCompletions
        ),
        "kimi"
    );
    assert_eq!(
        default_behavior_id(
            "https://generativelanguage.googleapis.com/v1beta/openai",
            "gemini-4-neon",
            &ApiBackend::ChatCompletions,
        ),
        "gemini-openai"
    );
    assert_eq!(
        default_behavior_id(
            "https://api.deepseek.com/v1",
            "deepseek-reasoner",
            &ApiBackend::ChatCompletions
        ),
        "deepseek"
    );
    assert_eq!(
        default_behavior_id(
            "https://h2o.example/openai_api/v1",
            "h2o",
            &ApiBackend::ChatCompletions
        ),
        "h2ogpte"
    );
    assert_eq!(
        default_behavior_id(
            "https://api.openai.com/v1",
            "gpt-5.2",
            &ApiBackend::Responses
        ),
        "openai-responses"
    );
    assert_eq!(
        default_behavior_id("https://api.x.ai/v1", "grok-4", &ApiBackend::Responses),
        "xai-responses"
    );
    assert_eq!(
        default_behavior_id("https://api.anthropic.com", "claude", &ApiBackend::Messages),
        "anthropic"
    );
}

#[test]
fn replay_rules_never_treat_sealed_or_forbidden_reasoning_as_plain_text() {
    assert!(ReasoningReplayClass::Signed.replays_native());
    assert!(!ReasoningReplayClass::Signed.exposes_readable_text());
    assert!(ReasoningReplayClass::VisibleRequired.exposes_readable_text());
    assert!(!ReasoningReplayClass::VisibleForbidden.replays_native());
    assert!(ReasoningReplayClass::VisibleForbidden.exposes_readable_text());
    assert!(!ReasoningReplayClass::None.replays_native());
}

#[test]
fn every_replay_class_pair_has_native_and_plain_text_rules() {
    let classes = [
        ReasoningReplayClass::Signed,
        ReasoningReplayClass::Encrypted,
        ReasoningReplayClass::VisibleRequired,
        ReasoningReplayClass::VisibleIgnored,
        ReasoningReplayClass::VisibleForbidden,
        ReasoningReplayClass::None,
    ];
    for outgoing in classes {
        for incoming in classes {
            let native_replay = outgoing.native_replay_between(incoming);
            assert_eq!(
                native_replay,
                outgoing == incoming && outgoing.replays_native()
            );
            let tagged_text = outgoing.tagged_text_handoff(incoming);
            assert!(!(native_replay && tagged_text));
            if matches!(
                outgoing,
                ReasoningReplayClass::Signed | ReasoningReplayClass::Encrypted
            ) {
                assert!(!tagged_text);
            }
        }
    }
}

#[test]
fn builtin_lookup_is_closed() {
    assert_eq!(builtin_behavior("generic-chat").id, "generic-chat");
}
