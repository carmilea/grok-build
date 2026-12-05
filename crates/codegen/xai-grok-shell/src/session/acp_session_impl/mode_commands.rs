use super::*;
use serde_json::Value;

pub(crate) const FLOW_DRAFT_INSTRUCTION: &str = r#"Design the requested process as a fixed, straight-line typed flow. Return only a JSON object with:
- name: lowercase workflow name
- description: concise process description
- input_schema: JSON Schema for the complete run input
- steps: 1-64 entries, each {id, prompt, input, input_schema, output_schema}
A step id starts with a lowercase ASCII letter and contains only lowercase letters, digits, and underscores.
input is either a literal JSON value or {"from":"args"|"previous_step_id", "path":"optional.property"}. A referenced input schema must exactly match its source schema (or the selected property schema).
Do not add loops, conditionals, dynamic dispatch, or model-controlled control flow. The draft will be shown for explicit `/flow approve <json-input>` approval before any step runs."#;

impl SessionActor {
    pub(super) async fn apply_agent_mode_boundary(self: &Arc<Self>) {
        let transition = self.agent_mode.lock().begin_turn();
        let profile = self.agent_mode.lock().active().clone();
        if (transition.is_some() || profile.mode != crate::agent::mode::DEFAULT_MODE)
            && let Some(permission) = profile.permission_mode.as_deref()
        {
            match permission {
                "always_approve" | "bypass_permissions" => {
                    self.permissions.set_yolo_mode(true);
                    self.permissions.set_auto_mode(false);
                }
                "auto" => {
                    self.permissions.set_yolo_mode(false);
                    self.permissions.set_auto_mode(true);
                }
                "plan" => {
                    self.handle_session_mode(acp::SessionModeId::new("plan"))
                        .await;
                }
                _ => {
                    self.permissions.set_yolo_mode(false);
                    self.permissions.set_auto_mode(false);
                }
            }
        }
        if transition.is_some()
            && let Err(error) = self.apply_mode_primary_role(&profile).await
        {
            tracing::warn!(%error, "mode primary model could not be applied");
            self.send_host_turn_slash_command_output(&format!(
                "Mode primary model was not applied: {error}"
            ))
            .await;
        }
        if let Some(compaction) = profile.compaction.as_deref()
            && let Some(mode) = xai_chat_state::CompactionMode::parse(compaction)
        {
            self.compaction.compaction_mode.set(mode);
        }
        self.apply_mode_memory(&profile).await;
        if let Some(transition) = transition {
            self.dispatch_mode_switch(Some(transition.from.clone()), transition.to.clone())
                .await;
            self.send_host_turn_slash_command_output(&format!(
                "Mode '{}' is active for this turn. {}",
                transition.to, transition.cache_notice
            ))
            .await;
        }
        self.inject_active_agent_mode_directive().await;
    }

    async fn apply_mode_memory(self: &Arc<Self>, profile: &crate::agent::profile::ResolvedProfile) {
        let Some(enabled) = profile.memory_override else {
            return;
        };
        if self.memory.is_enabled() != enabled {
            let message = self.memory_toggle(enabled).await;
            tracing::info!(%message, mode = %profile.mode, "applied mode memory policy");
        }
    }

    async fn apply_mode_primary_role(
        self: &Arc<Self>,
        profile: &crate::agent::profile::ResolvedProfile,
    ) -> Result<(), acp::Error> {
        let role = profile.role(crate::agent::profile::ModelRole::Primary);
        let Some(current) = self.chat_state_handle.get_sampling_config().await else {
            return Ok(());
        };
        let models = self.models_manager.models();
        let requested = acp::ModelId::new(role.model.clone());
        let key = crate::agent::remote_config::resolve_catalog_key(&models, &requested)
            .ok_or_else(|| acp::Error::invalid_params().data("unknown mode primary model"))?;
        let model = models
            .get(key.0.as_ref())
            .ok_or_else(|| acp::Error::invalid_params().data("unknown mode primary model"))?
            .clone();
        if current.model == model.info().model {
            if let Some(effort) = role.effort {
                self.handle_set_reasoning_effort(effort).await?;
            }
            return Ok(());
        }
        let session = self
            .auth_manager
            .as_ref()
            .and_then(|manager| manager.current_or_expired());
        let credentials = crate::agent::config::resolve_credentials(
            &model,
            session.as_ref().map(|auth| auth.key.as_str()),
        );
        let mut sampling = crate::agent::config::sampling_config_for_model(
            &model,
            credentials,
            None,
            None,
            None,
            session
                .filter(|auth| auth.is_xai_auth())
                .map(|auth| auth.user_id),
        );
        sampling.reasoning_effort = role.effort;
        let previous = models
            .values()
            .find(|entry| entry.info().model == current.model)
            .map(|entry| entry.info().clone())
            .unwrap_or_else(|| crate::agent::config::ModelInfo::fallback(&current.model));
        let is_family_switch = previous.model_family != model.info().model_family;
        let config = self.agent_mode.lock().active_config();
        let replay = Some(crate::session::replay_projection::ModelSwitchReplay {
            previous: crate::session::replay_projection::resolve_replay_behavior_with_profile(
                &config,
                &previous,
                Some(profile),
            )
            .map_err(|error| {
                acp::Error::internal_error().data(format!(
                    "previous mode model behavior resolution failed: {error}"
                ))
            })?,
            incoming: crate::session::replay_projection::resolve_replay_behavior_with_profile(
                &config,
                model.info(),
                Some(profile),
            )
            .map_err(|error| {
                acp::Error::internal_error().data(format!(
                    "incoming mode model behavior resolution failed: {error}"
                ))
            })?,
        });
        self.handle_set_session_model(crate::session::SessionModelSwitch {
            sampling_config: sampling,
            use_concise: false,
            is_family_switch,
            replay,
            apply_prompt_override: false,
            skip_prompt_rewrite: true,
            auto_compact_threshold_percent: self.compaction.threshold_percent.get(),
            system_prompt_label: self
                .agent
                .borrow()
                .prompt_context()
                .system_prompt_label
                .clone(),
            context_window_selection: crate::session::SwitchContextWindow::Preserve,
            supported_context_windows: std::iter::once(model.info().context_window)
                .chain(model.info().context_windows.iter().copied())
                .collect(),
        })
        .await?;
        Ok(())
    }

    async fn inject_active_agent_mode_directive(&self) {
        let profile = self.agent_mode.lock().active().clone();
        if let Some(directive) = self.agent_mode.lock().directive() {
            self.push_system_reminder(directive);
        }
        if profile.mode == crate::agent::mode::TICKETS_MODE {
            let service = crate::session::tickets::TicketService::open(
                self.tool_context.cwd.as_path(),
                crate::util::grok_home::grok_home().as_path(),
            )
            .await;
            match service {
                Ok(service) => match service.next().await {
                    Ok(Some(ticket)) => self.push_system_reminder(&format!(
                        "Next ready ticket: {} {} {}. Start it, complete only that leaf, close it, then request the next ticket.",
                        ticket.id, ticket.position, ticket.title
                    )),
                    Ok(None) => self.push_system_reminder("The ticket queue has no unfinished ready leaves."),
                    Err(error) => self.push_system_reminder(&format!("Ticket queue: {error}")),
                },
                Err(error) => self.push_system_reminder(&format!("Ticket queue unavailable: {error}")),
            }
        }
    }

    pub(super) async fn execute_mode_command(&self, name: String) -> PromptTurnResult {
        let message = if name.is_empty() {
            let mode = self.agent_mode.lock();
            format!(
                "Active mode: {}\nPending mode: {}\nAvailable modes: {}",
                mode.active().mode,
                mode.pending_name().unwrap_or("none"),
                mode.names().join(", ")
            )
        } else {
            match self.agent_mode.lock().request(&name) {
                Ok(switch) => format!(
                    "Mode '{}' will replace '{}' at the next turn boundary. {}",
                    switch.to, switch.from, switch.cache_notice
                ),
                Err(error) => format!("Could not switch mode: {error}"),
            }
        };
        self.send_host_turn_slash_command_output(&message).await;
        ok_end_turn(0, None)
    }

    pub(super) async fn execute_tickets_command(
        &self,
        op: String,
        input: String,
    ) -> PromptTurnResult {
        let service = match crate::session::tickets::TicketService::open(
            self.tool_context.cwd.as_path(),
            crate::util::grok_home::grok_home().as_path(),
        )
        .await
        {
            Ok(service) => service,
            Err(error) => {
                self.send_host_turn_slash_command_output(&error.to_string())
                    .await;
                return ok_end_turn(0, None);
            }
        };
        let result = match op.as_str() {
            "" | "list" | "ls" => service.list().await,
            "next" | "ready" => service.next().await.map(|ticket| {
                ticket.map_or_else(
                    || "No ready tickets.".to_owned(),
                    |ticket| format!("{} {} {}", ticket.id, ticket.position, ticket.title),
                )
            }),
            "add" | "new" => {
                let (title, parent) = parse_ticket_add(&input);
                service.add(title, parent).await
            }
            "start" => service.start(&input).await.map(|ticket| ticket.id),
            "done" | "close" => service.close(&input).await.map(|ticket| ticket.id),
            _ => Err(crate::session::tickets::TicketError::Command(
                "usage: /tickets add <title> [--under ID] | list | next | start ID | done ID"
                    .to_owned(),
            )),
        };
        let message = match result {
            Ok(text) => format!("{:?} backend\n{text}", service.kind()),
            Err(error) => error.to_string(),
        };
        self.send_host_turn_slash_command_output(&message).await;
        ok_end_turn(0, None)
    }

    pub(super) async fn execute_flow_command(&self, op: String, input: String) -> PromptTurnResult {
        match op.as_str() {
            "draft" => {
                let latest_assistant;
                let source = if input.trim().is_empty() {
                    latest_assistant = self
                        .chat_state_handle
                        .get_conversation()
                        .await
                        .into_iter()
                        .rev()
                        .find_map(|item| match item {
                            ConversationItem::Assistant(assistant) => {
                                Some(assistant.content.to_string())
                            }
                            _ => None,
                        })
                        .unwrap_or_default();
                    latest_assistant.as_str()
                } else {
                    input.as_str()
                };
                let mut flow = self.typed_flow.lock();
                let result = flow.draft_json(source);
                let message = match result {
                    Ok(draft) => format!(
                        "Draft '{}' has {} typed steps. Review it, then run /flow approve <json-input>. No steps have run.",
                        draft.name,
                        draft.steps.len()
                    ),
                    Err(error) => error.to_string(),
                };
                self.send_host_turn_slash_command_output(&message).await;
            }
            "approve" => {
                let args = match serde_json::from_str::<Value>(if input.trim().is_empty() {
                    "{}"
                } else {
                    input.trim()
                }) {
                    Ok(args) => args,
                    Err(error) => {
                        self.send_host_turn_slash_command_output(&format!(
                            "Invalid flow input JSON: {error}"
                        ))
                        .await;
                        return ok_end_turn(0, None);
                    }
                };
                let compiled = match self.typed_flow.lock().approve(args) {
                    Ok(compiled) => compiled.clone(),
                    Err(error) => {
                        self.send_host_turn_slash_command_output(&error.to_string())
                            .await;
                        return ok_end_turn(0, None);
                    }
                };
                let meta = match xai_workflow::extract_meta(&compiled.script) {
                    Ok(meta) => meta,
                    Err(error) => {
                        self.send_host_turn_slash_command_output(&error.to_string())
                            .await;
                        return ok_end_turn(0, None);
                    }
                };
                let profile = self.agent_mode.lock().active().clone();
                let spec = crate::session::workflow::manager::LaunchSpec {
                    objective: compiled.draft.description.clone(),
                    args: compiled.args,
                    agent_budget: Some(u64::from(profile.execution_profile.agent_budget)),
                    effort: profile
                        .role(crate::agent::profile::ModelRole::Primary)
                        .effort,
                    profile: Some(profile.execution_profile_name.clone()),
                    concurrency: Some(profile.execution_profile.concurrency),
                    resume_run_id: None,
                };
                let resolved = crate::session::workflow::registry::ResolvedWorkflow {
                    meta,
                    script: compiled.script,
                    source: crate::session::workflow::registry::WorkflowSource::Inline,
                };
                match self.workflow_manager.lock().await.launch(resolved, spec) {
                    Ok((run_id, _)) => {
                        self.send_host_turn_slash_command_output(&format!(
                            "Approved flow started as {run_id}; only its fixed typed steps can execute."
                        ))
                        .await;
                    }
                    Err(error) => {
                        self.send_host_turn_slash_command_output(&format!(
                            "Could not start flow: {error}"
                        ))
                        .await;
                    }
                }
            }
            "status" => {
                let flow = self.typed_flow.lock();
                let message = if let Some(draft) = flow.pending() {
                    if flow.approved().is_ok() {
                        format!(
                            "Approved flow: {} ({} steps)",
                            draft.name,
                            draft.steps.len()
                        )
                    } else {
                        format!(
                            "Draft awaiting explicit approval: {} ({} steps)",
                            draft.name,
                            draft.steps.len()
                        )
                    }
                } else {
                    "No typed flow draft.".to_owned()
                };
                self.send_host_turn_slash_command_output(&message).await;
            }
            "clear" => {
                self.typed_flow.lock().clear();
                self.send_host_turn_slash_command_output(
                    "Cleared the typed flow draft and approval.",
                )
                .await;
            }
            _ => {
                self.send_host_turn_slash_command_output("Usage: /flow <description> | draft <JSON> | approve <JSON input> | status | clear").await;
            }
        }
        ok_end_turn(0, None)
    }

    pub(super) async fn next_ticket_continuation(&self, completed_rounds: u64) -> Option<String> {
        let profile = self.agent_mode.lock().active().clone();
        let current_tokens = self.chat_state_handle.get_total_tokens().await;
        if profile.mode != crate::agent::mode::TICKETS_MODE {
            return None;
        }
        let service = match crate::session::tickets::TicketService::open(
            self.tool_context.cwd.as_path(),
            crate::util::grok_home::grok_home().as_path(),
        )
        .await
        {
            Ok(service) => service,
            Err(error) => {
                self.send_host_turn_slash_command_output(&format!(
                    "Ticket continuation stopped: {error}"
                ))
                .await;
                return None;
            }
        };
        match service.next().await {
            Ok(ticket) => ticket_continuation_directive(
                &profile,
                ticket.as_ref(),
                current_tokens,
                completed_rounds,
            ),
            Err(error) => {
                self.send_host_turn_slash_command_output(&format!(
                    "Ticket continuation stopped: {error}"
                ))
                .await;
                None
            }
        }
    }

    pub(super) fn effective_max_turns(&self) -> Option<usize> {
        let mode_limit = self
            .agent_mode
            .lock()
            .active()
            .limits
            .max_turns
            .and_then(|limit| usize::try_from(limit).ok())
            .filter(|limit| *limit > 0);
        match (self.max_turns, mode_limit) {
            (Some(base), Some(mode)) => Some(base.min(mode)),
            (None, Some(mode)) => Some(mode),
            (base, None) => base,
        }
    }
}

fn ticket_continuation_directive(
    profile: &crate::agent::profile::ResolvedProfile,
    ticket: Option<&crate::session::tickets::Ticket>,
    current_tokens: u64,
    completed_rounds: u64,
) -> Option<String> {
    let turn_limit = [
        profile.limits.max_turns,
        Some(profile.execution_profile.max_turns),
    ]
    .into_iter()
    .flatten()
    .filter(|limit| *limit > 0)
    .min();
    if profile.mode != crate::agent::mode::TICKETS_MODE
        || profile
            .limits
            .token_budget
            .is_some_and(|budget| current_tokens >= budget)
        || turn_limit.is_some_and(|limit| completed_rounds >= limit)
    {
        return None;
    }
    let ticket = ticket?;
    Some(format!(
        "Continue ticket mode autonomously. The next ready leaf is {} {} {}. Start it, complete only that leaf, close it, and continue to the next ready leaf. Do not stop while ready leaves remain.",
        ticket.id, ticket.position, ticket.title
    ))
}

fn parse_ticket_add(input: &str) -> (&str, Option<&str>) {
    if let Some((title, tail)) = input.rsplit_once("--under") {
        let parent = tail.trim();
        if !title.trim().is_empty() && !parent.is_empty() && !parent.contains(char::is_whitespace) {
            return (title.trim(), Some(parent));
        }
    }
    (input.trim(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_add_parser_preserves_titles_and_parent() {
        assert_eq!(parse_ticket_add("fix parser"), ("fix parser", None));
        assert_eq!(
            parse_ticket_add("fix parser --under epic1"),
            ("fix parser", Some("epic1"))
        );
        assert_eq!(
            parse_ticket_add("use --under in title"),
            ("use --under in title", None)
        );
    }

    fn resolved_mode(mode: &str) -> crate::agent::profile::ResolvedProfile {
        crate::agent::profile::ResolvedProfile {
            mode: mode.to_owned(),
            execution_profile_name: "default".to_owned(),
            execution_profile: Default::default(),
            roles: Default::default(),
            assignments: Default::default(),
            behavior: None,
            behavior_override: None,
            tools: Default::default(),
            permission_mode: None,
            mid_turn_input: None,
            compaction: None,
            memory: true,
            memory_override: None,
            outside_voice: None,
            limits: Default::default(),
            session_tree: Default::default(),
            credential_fallback: None,
        }
    }

    #[test]
    fn ticket_continuations_cover_ready_leaves_exhaustion_budgets_and_default_off() {
        let profile = resolved_mode(crate::agent::mode::TICKETS_MODE);
        let ticket = crate::session::tickets::Ticket {
            id: "ready-leaf".into(),
            title: "ready leaf".into(),
            position: "0".into(),
            status: "pending".into(),
        };

        let directive = ticket_continuation_directive(&profile, Some(&ticket), 0, 1).unwrap();
        assert!(directive.contains("ready-leaf"));
        assert!(directive.contains("next ready leaf"));
        assert!(ticket_continuation_directive(&profile, None, 0, 1).is_none());

        let mut limited = profile.clone();
        limited.limits.token_budget = Some(100);
        assert!(ticket_continuation_directive(&limited, Some(&ticket), 99, 1).is_some());
        assert!(ticket_continuation_directive(&limited, Some(&ticket), 100, 1).is_none());
        limited.limits.token_budget = None;
        limited.limits.max_turns = Some(2);
        assert!(ticket_continuation_directive(&limited, Some(&ticket), 0, 1).is_some());
        assert!(ticket_continuation_directive(&limited, Some(&ticket), 0, 2).is_none());
        let default = resolved_mode(crate::agent::mode::DEFAULT_MODE);
        assert!(ticket_continuation_directive(&default, Some(&ticket), 0, 1).is_none());
    }

    #[test]
    fn real_mode_model_switch_constructs_replay_projection() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                tokio::task::LocalSet::new().block_on(&runtime, async {
                    let raw: toml::Value = toml::from_str(
                        r#"
                    [model.xai]
                    model = "xai-mode-test"
                    model_family = "xai"
                    api_backend = "responses"
                    base_url = "http://localhost"

                    [model.anthropic]
                    model = "anthropic-mode-test"
                    model_family = "anthropic"
                    api_backend = "messages"
                    base_url = "http://localhost"

                    [modes.research.roles]
                    primary = "anthropic"
                    "#,
                    )
                    .unwrap();
                    let config = crate::agent::config::Config::new_from_toml_cfg(&raw).unwrap();
                    let (actor, _gateway) =
                        crate::session::acp_session::support::build_actor().await;
                    actor.models_manager.apply_config(config.clone());
                    *actor.agent_mode.lock() =
                        crate::agent::mode::ModeSession::new(config).unwrap();
                    let models = actor.models_manager.models();
                    let xai =
                        crate::agent::config::find_model_by_id(&models, "xai-mode-test").unwrap();
                    let mut sampling = actor.chat_state_handle.get_sampling_config().await.unwrap();
                    sampling.model = xai.info().model.clone();
                    sampling.behavior = xai.info().resolved_behavior.clone();
                    actor.chat_state_handle.update_sampling_config(sampling);
                    actor.chat_state_handle.replace_conversation(vec![
                        ConversationItem::user("hello"),
                        ConversationItem::Reasoning(
                            xai_grok_sampling_types::synthesized_reasoning_item("xai reasoning"),
                        ),
                        ConversationItem::assistant_with_model("answer", "xai-mode-test"),
                    ]);

                    actor
                        .execute_mode_command("research".to_owned())
                        .await
                        .unwrap();
                    actor.apply_agent_mode_boundary().await;

                    let current = actor.chat_state_handle.get_sampling_config().await.unwrap();
                    assert_eq!(current.model, "anthropic-mode-test");
                    let canonical = actor.chat_state_handle.get_conversation().await;
                    assert!(canonical.iter().any(|item| {
                        matches!(item, ConversationItem::User(user)
                        if user.synthetic_reason == SyntheticReason::ModelSwitchHandoff)
                    }));
                    assert!(
                        actor
                            .apply_replay_projection(ConversationRequest::from_items(canonical))
                            .items
                            .iter()
                            .all(|item| !matches!(item, ConversationItem::Reasoning(_)))
                    );
                });
            })
            .expect("spawn large-stack mode-switch test")
            .join()
            .expect("mode-switch test thread");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn session_applies_requested_mode_only_at_next_boundary() {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let (actor, _gateway) = crate::session::acp_session::support::build_actor().await;
                actor.execute_mode_command("flow".to_owned()).await.unwrap();
                assert_eq!(actor.agent_mode.lock().active().mode, "default");
                assert_eq!(actor.agent_mode.lock().pending_name(), Some("flow"));
                actor.apply_agent_mode_boundary().await;
                assert_eq!(actor.agent_mode.lock().active().mode, "flow");
                assert_eq!(actor.agent_mode.lock().pending_name(), None);
                assert_eq!(actor.agent_mode.lock().turns(), 1);
            })
            .await;
    }
}
