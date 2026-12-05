use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::Mutex;
use xai_grok_swarm::{
    AgentOutput, AgentRequest, AgentRole, CacheScope, LaunchRequest, OrchestrationMode,
    SwarmManager, SwarmProfile, SwarmRuntime, TaskSpec, Verification,
};
use xai_grok_tools::implementations::grok_build::task::backend::{ChannelBackend, SubagentBackend};
use xai_grok_tools::implementations::grok_build::task::types::{
    ActiveAgentMessageOperation, ActiveAgentMessageRequest, ModelOverrideProvenance, SubagentEvent,
    SubagentOwner, SubagentRequest, SubagentRuntimeOverrides,
};
use xai_grok_tools::implementations::grok_build::{register_swarm_board, unregister_swarm_board};

#[derive(Clone)]
struct SessionSwarm {
    manager: Arc<Mutex<SwarmManager>>,
    config: crate::agent::config::Config,
    subagent_limit: usize,
}

static SESSIONS: std::sync::LazyLock<Mutex<HashMap<String, SessionSwarm>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static STATE: std::sync::LazyLock<Mutex<Option<xai_grokzilla_state::StateWriter>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

struct TaskRuntime {
    backend: ChannelBackend,
    parent_session_id: String,
    state: xai_grokzilla_state::StateWriter,
    executor_model: Option<String>,
    verifier_model: Option<String>,
    effort: Option<String>,
    session_cmd_tx: tokio::sync::mpsc::UnboundedSender<crate::session::SessionCommand>,
}

#[async_trait]
impl SwarmRuntime for TaskRuntime {
    async fn run(&self, request: AgentRequest) -> Result<AgentOutput, String> {
        let outside_only = request.role == AgentRole::Verifier
            && request.verification == Verification::OutsideVoice;
        let verification = request.verification;
        let task_statement = request.prompt.clone();
        let run_id = request.run_id.clone();
        let agent_id = request.agent_id.clone();
        let mut output = if outside_only {
            AgentOutput {
                success: true,
                ..AgentOutput::default()
            }
        } else {
            register_swarm_board(
                request.agent_id.clone(),
                xai_grok_swarm::Board::new(
                    self.state.clone(),
                    request.run_id.clone(),
                    request.agent_id.clone(),
                ),
            );
            let result = self
                .backend
                .spawn(
                    SubagentRequest {
                        id: request.agent_id.clone(),
                        prompt: request.prompt,
                        description: format!("swarm {:?}", request.role),
                        subagent_type: "general-purpose".into(),
                        parent_session_id: self.parent_session_id.clone(),
                        parent_prompt_id: None,
                        resume_from: request.resume_from,
                        cwd: None,
                        runtime_overrides: SubagentRuntimeOverrides {
                            model: request.model.or_else(|| match request.role {
                                AgentRole::Worker => self.executor_model.clone(),
                                AgentRole::Verifier => self.verifier_model.clone(),
                            }),
                            model_override_provenance: ModelOverrideProvenance::Harness,
                            reasoning_effort: request.effort.or_else(|| self.effort.clone()),
                            isolation: request
                                .isolated_worktree
                                .then_some(xai_tool_types::SubagentIsolationMode::Worktree),
                            spawn_depth: Some(xai_grok_swarm::MAX_SUBAGENT_DEPTH),
                            ..Default::default()
                        },
                        run_in_background: false,
                        surface_completion: false,
                        await_to_completion: true,
                        fork_context: request.fork_context,
                        owner: SubagentOwner::workflow(request.run_id),
                        cancel_token: request.cancel,
                        spawn_root: Default::default(),
                        tool_call_id: None,
                    },
                    None,
                )
                .await;
            unregister_swarm_board(&request.agent_id);
            let result = result.map_err(|error| error.to_string())?;
            AgentOutput {
                success: result.success,
                output: result.error.unwrap_or_else(|| result.output.to_string()),
                input_tokens: result
                    .total_tokens_used
                    .saturating_sub(result.output_tokens_used),
                output_tokens: result.output_tokens_used,
                ..AgentOutput::default()
            }
        };
        if request.role == AgentRole::Verifier
            && matches!(
                verification,
                Verification::OutsideVoice | Verification::Both
            )
        {
            let artifact = if output.output.is_empty() {
                "Inspect the current workspace and swarm board for the listed task artifacts."
                    .to_owned()
            } else {
                output.output.clone()
            };
            let review = crate::outside_voice::ReviewRequest::new(
                crate::outside_voice::ReviewGate::SwarmVerification,
                task_statement,
                artifact,
            );
            let verification = match verification {
                Verification::OutsideVoice => crate::agent::profile::VerificationMode::OutsideVoice,
                _ => crate::agent::profile::VerificationMode::Both,
            };
            let (respond_to, response) = tokio::sync::oneshot::channel();
            self.session_cmd_tx
                .send(crate::session::SessionCommand::ReviewSwarmVerification {
                    request: review,
                    verification,
                    respond_to,
                })
                .map_err(|_| "swarm verification session is unavailable".to_owned())?;
            if let Ok(Some(report)) = response.await {
                if !output.output.is_empty() {
                    output.output.push_str("\n\n");
                }
                output.output.push_str(&report);
                let _ = self
                    .state
                    .post_board(xai_grokzilla_state::NewBoardPost {
                        run_id,
                        author_agent_id: agent_id,
                        addressee_agent_id: None,
                        body: report,
                        created_at_ms: chrono::Utc::now().timestamp_millis(),
                    })
                    .await;
            }
        }
        Ok(output)
    }

    async fn board_posted(&self, post: &xai_grokzilla_state::BoardPost) {
        let _ =
            self.session_cmd_tx
                .send(crate::session::SessionCommand::DispatchSwarmBoardPostHook {
                    post: post.clone(),
                });
    }

    async fn send_message(&self, agent_id: &str, text: String) -> Result<(), String> {
        let request = ActiveAgentMessageRequest::try_new_with_operation(
            agent_id.to_owned(),
            text,
            ActiveAgentMessageOperation::Queue,
        )
        .map_err(|error| format!("{error:?}"))?;
        let outcome = self.backend.send_active_message(request).await;
        match outcome {
            xai_grok_tools::implementations::grok_build::task::types::ActiveAgentMessageOutcome::Accepted { .. } => Ok(()),
            other => Err(format!("{other:?}")),
        }
    }
}

pub(crate) async fn register_session(
    session_id: String,
    config: crate::agent::config::Config,
    subagent_tx: tokio::sync::mpsc::UnboundedSender<SubagentEvent>,
    session_cmd_tx: tokio::sync::mpsc::UnboundedSender<crate::session::SessionCommand>,
    subagent_limit: usize,
) {
    let state = {
        let mut shared = STATE.lock().await;
        if shared.is_none() {
            match xai_grokzilla_state::open_default(&crate::util::grok_home::grok_home()).await {
                Ok(state) => *shared = Some(state),
                Err(error) => {
                    tracing::warn!(%error, "swarm state unavailable; /swarm is disabled for this session");
                    return;
                }
            }
        }
        shared.as_ref().expect("initialized above").clone()
    };
    let resolved = match config.resolve_profile() {
        Ok(profile) => profile,
        Err(error) => {
            tracing::warn!(%error, "swarm execution profile is invalid; /swarm is disabled for this session");
            return;
        }
    };
    let runtime = Arc::new(TaskRuntime {
        backend: ChannelBackend::new(subagent_tx),
        parent_session_id: session_id.clone(),
        state: state.clone(),
        executor_model: Some(
            resolved
                .role(crate::agent::profile::ModelRole::Executor)
                .model
                .clone(),
        ),
        verifier_model: Some(
            resolved
                .role(crate::agent::profile::ModelRole::Verifier)
                .model
                .clone(),
        ),
        effort: resolved
            .role(crate::agent::profile::ModelRole::Executor)
            .effort
            .map(|effort| effort.to_string()),
        session_cmd_tx,
    });
    let manager = Arc::new(Mutex::new(SwarmManager::new(state, runtime)));
    SESSIONS.lock().await.insert(
        session_id,
        SessionSwarm {
            manager,
            config,
            subagent_limit,
        },
    );
}

pub(crate) async fn goal_execution_profile(
    session_id: &str,
    profile: Option<&str>,
) -> Result<crate::agent::profile::ResolvedProfile, String> {
    let session = SESSIONS
        .lock()
        .await
        .get(session_id)
        .cloned()
        .ok_or_else(|| "execution profile service is unavailable".to_owned())?;
    session
        .config
        .resolve_profile_for(profile)
        .map_err(|error| error.to_string())
}

pub(crate) async fn execute(session_id: &str, input: &str) -> String {
    let Some(session) = SESSIONS.lock().await.get(session_id).cloned() else {
        return "Swarm is unavailable: durable state or the execution profile could not be initialized.".into();
    };
    let manager = session.manager;
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("runs") {
        return match manager.lock().await.runs().await {
            Ok(runs) if runs.is_empty() => "No swarm runs. Start one with /swarm <task>.".into(),
            Ok(runs) => runs
                .into_iter()
                .map(|run| {
                    format!(
                        "{}  {:?}  agents={} tokens={}",
                        run.run_id, run.status, run.agents_used, run.tokens_used
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Err(error) => format!("Could not list swarm runs: {error}"),
        };
    }
    let (operation, run_id) = trimmed
        .split_once(char::is_whitespace)
        .map_or((trimmed, ""), |(a, b)| (a, b.trim()));
    if matches!(operation, "pause" | "resume" | "stop") && !run_id.is_empty() {
        let result = match operation {
            "pause" => manager.lock().await.pause(run_id).await,
            "resume" => manager.lock().await.resume(run_id).await,
            _ => manager.lock().await.stop(run_id).await,
        };
        return match result {
            Ok(run) => format!("Swarm {} is {:?}.", run.run_id, run.status),
            Err(error) => error.to_string(),
        };
    }

    let mut config = session.config;
    let parsed = match parse_launch_flags(trimmed) {
        Ok(parsed) => parsed,
        Err(error) => return error,
    };
    let (profile_name, concurrency, agent_budget, effort, objective) = (
        parsed.profile,
        parsed.concurrency,
        parsed.agent_budget,
        parsed.effort,
        parsed.objective,
    );
    if objective.is_empty() {
        return "Usage: /swarm [--profile NAME] [--concurrency N] [--agent-budget N] <task>".into();
    }
    config.reasoning_effort_override = effort;
    let resolved = match config.resolve_profile_for(profile_name.as_deref()) {
        Ok(profile) => profile,
        Err(error) => return format!("Could not resolve swarm profile: {error}"),
    };
    let source = resolved.execution_profile.clone();
    let profile = SwarmProfile {
        concurrency: concurrency.unwrap_or(source.concurrency),
        agent_budget: agent_budget.unwrap_or(source.agent_budget),
        token_budget: source.token_budget,
        max_turns: source.max_turns,
        retry_limit: source.retry_limit,
        verification: match source.verification {
            crate::agent::profile::VerificationMode::None => Verification::None,
            crate::agent::profile::VerificationMode::Verifier => Verification::Verifier,
            crate::agent::profile::VerificationMode::OutsideVoice => Verification::OutsideVoice,
            crate::agent::profile::VerificationMode::Both => Verification::Both,
        },
        cache_scope: match source.cache_scope {
            crate::agent::profile::CacheScope::PerAgent => CacheScope::PerAgent,
            crate::agent::profile::CacheScope::SharedSiblings => CacheScope::SharedSiblings,
        },
        worktree_isolated: source.worktree != crate::agent::profile::WorktreeMode::None,
        fork_context: source.context == crate::agent::profile::ContextMode::Fork,
        executor_model: Some(
            resolved
                .role(crate::agent::profile::ModelRole::Executor)
                .model
                .clone(),
        ),
        verifier_model: Some(
            resolved
                .role(crate::agent::profile::ModelRole::Verifier)
                .model
                .clone(),
        ),
        effort: resolved
            .role(crate::agent::profile::ModelRole::Executor)
            .effort
            .map(|effort| effort.to_string()),
    };
    let tasks = objective
        .lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
        .map(|(index, line)| TaskSpec::new(format!("Task {}", index + 1), line.trim()))
        .collect();
    let request = LaunchRequest {
        session_id: session_id.to_owned(),
        objective: objective.to_owned(),
        tasks,
        profile,
        subagent_limit: session.subagent_limit,
        orchestration: config.orchestration,
        explicit_command: true,
        approved: true,
    };
    match manager.lock().await.launch(request).await {
        Ok(run) => format!(
            "Swarm {} started in the background. Use /swarm runs, or /swarm pause|resume|stop {}.",
            run.run_id, run.run_id
        ),
        Err(error) => format!("Could not start swarm: {error}"),
    }
}

#[derive(Default)]
struct SwarmLaunchFlags<'a> {
    profile: Option<String>,
    concurrency: Option<usize>,
    agent_budget: Option<u32>,
    effort: Option<xai_grok_sampling_types::ReasoningEffort>,
    objective: &'a str,
}

fn parse_launch_flags(input: &str) -> Result<SwarmLaunchFlags<'_>, String> {
    let mut parsed = SwarmLaunchFlags {
        objective: input,
        ..Default::default()
    };
    loop {
        let mut matched = false;
        for (name, kind) in [
            ("profile", 0),
            ("concurrency", 1),
            ("agent-budget", 2),
            ("effort", 3),
        ] {
            let prefix = format!("--{name}");
            let Some(rest) = parsed.objective.strip_prefix(&prefix) else {
                continue;
            };
            let rest = if let Some(rest) = rest.strip_prefix('=') {
                rest
            } else if rest.starts_with(char::is_whitespace) {
                rest.trim_start()
            } else {
                continue;
            };
            if rest.is_empty() {
                return Err(format!("--{name} requires a value"));
            }
            let (value, remaining) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if value.is_empty() {
                return Err(format!("--{name} requires a value"));
            }
            match kind {
                0 if parsed.profile.is_none() => parsed.profile = Some(value.to_owned()),
                0 => return Err("set --profile once".into()),
                1 => {
                    parsed.concurrency = Some(
                        value
                            .parse()
                            .map_err(|_| "--concurrency must be a positive integer".to_owned())?,
                    )
                }
                2 => {
                    parsed.agent_budget = Some(
                        value
                            .parse()
                            .map_err(|_| "--agent-budget must be a positive integer".to_owned())?,
                    )
                }
                3 => {
                    parsed.effort = Some(value.parse().map_err(|_| "invalid --effort".to_owned())?)
                }
                _ => unreachable!(),
            }
            parsed.objective = remaining.trim_start();
            matched = true;
            break;
        }
        if !matched {
            return Ok(parsed);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn launch_flags_accept_equals_and_preserve_task_text() {
        let parsed = super::parse_launch_flags(
            "--profile=review --concurrency 2 --agent-budget=9 --effort high ship --carefully",
        )
        .unwrap();
        assert_eq!(parsed.profile.as_deref(), Some("review"));
        assert_eq!(parsed.concurrency, Some(2));
        assert_eq!(parsed.agent_budget, Some(9));
        assert_eq!(
            parsed.effort,
            Some(xai_grok_sampling_types::ReasoningEffort::High)
        );
        assert_eq!(parsed.objective, "ship --carefully");
        assert_eq!(
            super::parse_launch_flags("do --profile later")
                .unwrap()
                .objective,
            "do --profile later"
        );
    }
}
