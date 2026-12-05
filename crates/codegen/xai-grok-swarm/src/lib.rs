//! Nonblocking swarm runs persisted through `xai-grokzilla-state`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use xai_grokzilla_state::{
    ClaimOutcome, NewAgent, NewBoardPost, NewRun, NewTask, Result as StateResult, Run, RunKind,
    RunStatus, RunUpdate, StateError, StateWriter, Task, TaskStatus, UsageAttempt,
};

pub const MAX_AGENT_BUDGET: u32 = 1_024;
pub const MAX_PARALLEL: usize = 1_024;
pub const MAX_SUBAGENT_DEPTH: u32 = 1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrchestrationMode {
    #[default]
    Explicit,
    Ask,
    Auto,
}

impl OrchestrationMode {
    pub fn permits_model_launch(self, approved: bool) -> bool {
        match self {
            Self::Explicit => false,
            Self::Ask => approved,
            Self::Auto => true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheScope {
    PerAgent,
    #[default]
    SharedSiblings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    None,
    Verifier,
    OutsideVoice,
    Both,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmProfile {
    pub concurrency: usize,
    pub agent_budget: u32,
    pub token_budget: u64,
    pub max_turns: u64,
    pub retry_limit: u32,
    pub verification: Verification,
    pub cache_scope: CacheScope,
    pub worktree_isolated: bool,
    pub fork_context: bool,
    #[serde(default)]
    pub executor_model: Option<String>,
    #[serde(default)]
    pub verifier_model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

impl Default for SwarmProfile {
    fn default() -> Self {
        Self {
            concurrency: 8,
            agent_budget: 128,
            token_budget: 0,
            max_turns: 0,
            retry_limit: 1,
            verification: Verification::Verifier,
            cache_scope: CacheScope::SharedSiblings,
            worktree_isolated: true,
            fork_context: false,
            executor_model: None,
            verifier_model: None,
            effort: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SwarmError {
    #[error("invalid swarm profile: {0}")]
    InvalidProfile(String),
    #[error("swarm objective must not be empty")]
    EmptyObjective,
    #[error("swarm run not found: {0}")]
    UnknownRun(String),
    #[error("swarm run {0} is not active")]
    NotActive(String),
    #[error("swarm run {0} is not paused")]
    NotPaused(String),
    #[error("orchestration requires an explicit /swarm command or user approval")]
    ExplicitApprovalRequired,
    #[error("state error: {0}")]
    State(#[from] StateError),
}

impl SwarmProfile {
    pub fn validate(&self, subagent_limit: usize) -> Result<usize, SwarmError> {
        if self.concurrency == 0 || self.concurrency > MAX_PARALLEL {
            return Err(SwarmError::InvalidProfile(format!(
                "concurrency must be in 1..={MAX_PARALLEL}"
            )));
        }
        if self.agent_budget == 0 || self.agent_budget > MAX_AGENT_BUDGET {
            return Err(SwarmError::InvalidProfile(format!(
                "agent_budget must be in 1..={MAX_AGENT_BUDGET}"
            )));
        }
        if subagent_limit == 0 || subagent_limit > MAX_PARALLEL {
            return Err(SwarmError::InvalidProfile(format!(
                "subagent concurrency must be in 1..={MAX_PARALLEL}"
            )));
        }
        Ok(self.concurrency.min(subagent_limit))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheIdentity<'a> {
    pub model: &'a str,
    pub behavior: &'a str,
    pub prefix_hash: &'a str,
}

/// Only equal siblings may share a cache scope. A mismatch gets its own agent key.
pub fn cache_key(
    scope: CacheScope,
    run_id: &str,
    agent_id: &str,
    identity: &CacheIdentity<'_>,
    first_identity: Option<&CacheIdentity<'_>>,
) -> String {
    match scope {
        CacheScope::PerAgent => format!("swarm:{run_id}:{agent_id}"),
        CacheScope::SharedSiblings if first_identity == Some(identity) => {
            format!(
                "swarm:{run_id}:shared:{}:{}:{}",
                identity.model, identity.behavior, identity.prefix_hash
            )
        }
        CacheScope::SharedSiblings => format!("swarm:{run_id}:{agent_id}"),
    }
}

#[derive(Debug, Clone)]
pub struct AgentRequest {
    pub run_id: String,
    pub agent_id: String,
    pub role: AgentRole,
    pub prompt: String,
    pub resume_from: Option<String>,
    pub isolated_worktree: bool,
    pub fork_context: bool,
    pub max_turns: u64,
    pub cache_key: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub verification: Verification,
    pub cancel: CancellationToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRole {
    Worker,
    Verifier,
}

impl AgentRole {
    fn as_str(self) -> &'static str {
        match self {
            Self::Worker => "worker",
            Self::Verifier => "verifier",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AgentOutput {
    pub success: bool,
    pub output: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
}

impl AgentOutput {
    pub fn billed_tokens(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }
}

#[async_trait]
pub trait SwarmRuntime: Send + Sync + 'static {
    async fn run(&self, request: AgentRequest) -> Result<AgentOutput, String>;

    async fn send_message(&self, _agent_id: &str, _text: String) -> Result<(), String> {
        Ok(())
    }

    async fn board_posted(&self, _post: &xai_grokzilla_state::BoardPost) {}
}

#[derive(Debug, Clone)]
pub struct TaskSpec {
    pub title: String,
    pub description: String,
    pub depends_on: Vec<usize>,
}

impl TaskSpec {
    pub fn new(title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            depends_on: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LaunchRequest {
    pub session_id: String,
    pub objective: String,
    pub tasks: Vec<TaskSpec>,
    pub profile: SwarmProfile,
    pub subagent_limit: usize,
    pub orchestration: OrchestrationMode,
    pub explicit_command: bool,
    pub approved: bool,
}

#[derive(Clone)]
pub struct Board {
    state: StateWriter,
    pub run_id: String,
    pub agent_id: String,
}

impl Board {
    pub fn new(state: StateWriter, run_id: String, agent_id: String) -> Self {
        Self {
            state,
            run_id,
            agent_id,
        }
    }

    pub async fn read(
        &self,
        after_sequence: u64,
        limit: usize,
    ) -> StateResult<Vec<xai_grokzilla_state::BoardPost>> {
        self.state
            .reader()
            .board_since(self.run_id.clone(), after_sequence, limit)
            .await
    }

    pub async fn post(
        &self,
        body: String,
        addressee_agent_id: Option<String>,
    ) -> StateResult<xai_grokzilla_state::BoardPost> {
        self.state
            .post_board(NewBoardPost {
                run_id: self.run_id.clone(),
                author_agent_id: self.agent_id.clone(),
                addressee_agent_id,
                body,
                created_at_ms: now_ms(),
            })
            .await
    }

    pub async fn claim(&self, task_id: String) -> StateResult<ClaimOutcome> {
        self.state
            .claim_task(task_id, self.agent_id.clone(), now_ms())
            .await
    }

    pub async fn mark_done(&self, task_id: String) -> StateResult<Task> {
        self.state
            .set_task_status(task_id, self.agent_id.clone(), TaskStatus::Done, now_ms())
            .await
    }
}

struct ActiveRun {
    cancel: CancellationToken,
    done: tokio::sync::watch::Receiver<RunStatus>,
}

pub struct SwarmManager {
    state: StateWriter,
    runtime: Arc<dyn SwarmRuntime>,
    active: HashMap<String, ActiveRun>,
}

impl SwarmManager {
    pub fn new(state: StateWriter, runtime: Arc<dyn SwarmRuntime>) -> Self {
        Self {
            state,
            runtime,
            active: HashMap::new(),
        }
    }

    pub fn state(&self) -> &StateWriter {
        &self.state
    }

    pub fn board(&self, run_id: &str, agent_id: &str) -> Board {
        Board::new(self.state.clone(), run_id.to_owned(), agent_id.to_owned())
    }

    /// Creates durable state and returns before planning, workers, or verifiers finish.
    pub async fn launch(&mut self, request: LaunchRequest) -> Result<Run, SwarmError> {
        if request.objective.trim().is_empty() {
            return Err(SwarmError::EmptyObjective);
        }
        if !request.explicit_command
            && !request.orchestration.permits_model_launch(request.approved)
        {
            return Err(SwarmError::ExplicitApprovalRequired);
        }
        let concurrency = request.profile.validate(request.subagent_limit)?;
        let mut profile = request.profile.clone();
        profile.concurrency = concurrency;
        if request.tasks.is_empty() {
            return Err(SwarmError::InvalidProfile(
                "at least one task is required".into(),
            ));
        }
        if request.tasks.iter().any(|task| {
            task.depends_on
                .iter()
                .any(|dependency| *dependency >= request.tasks.len())
        }) {
            return Err(SwarmError::InvalidProfile(
                "task dependency index is out of range".into(),
            ));
        }
        let run_id = format!("sw_{}", uuid::Uuid::now_v7().simple());
        let created_at_ms = now_ms();
        let run = self
            .state
            .create_run(NewRun {
                run_id: run_id.clone(),
                kind: RunKind::Swarm,
                session_id: Some(request.session_id),
                profile: serde_json::to_value(&profile)
                    .map_err(|error| SwarmError::InvalidProfile(error.to_string()))?,
                status: RunStatus::Running,
                agent_budget: Some(u64::from(profile.agent_budget)),
                token_budget: (profile.token_budget > 0).then_some(profile.token_budget),
                created_at_ms,
            })
            .await?;
        let mut ids = Vec::with_capacity(request.tasks.len());
        for (index, _task) in request.tasks.iter().enumerate() {
            ids.push(format!("{run_id}-task-{}", index + 1));
        }
        for (index, task) in request.tasks.into_iter().enumerate() {
            self.state
                .create_task(NewTask {
                    task_id: ids[index].clone(),
                    run_id: Some(run_id.clone()),
                    session_id: run.session_id.clone(),
                    parent_task_id: None,
                    title: task.title,
                    description: task.description,
                    position: index as i64,
                    depends_on: task
                        .depends_on
                        .into_iter()
                        .map(|dependency| ids[dependency].clone())
                        .collect(),
                    created_at_ms,
                })
                .await?;
        }
        self.spawn_driver(run.clone(), profile, concurrency, false)
            .await;
        Ok(run)
    }

    pub async fn runs(&self) -> Result<Vec<Run>, SwarmError> {
        Ok(self
            .state
            .reader()
            .runs()
            .await?
            .into_iter()
            .filter(|run| run.kind == RunKind::Swarm)
            .collect())
    }

    pub async fn pause(&mut self, run_id: &str) -> Result<Run, SwarmError> {
        self.control(run_id, RunStatus::Paused).await
    }

    pub async fn stop(&mut self, run_id: &str) -> Result<Run, SwarmError> {
        self.control(run_id, RunStatus::Cancelled).await
    }

    async fn control(&mut self, run_id: &str, status: RunStatus) -> Result<Run, SwarmError> {
        let run = self
            .state
            .reader()
            .run(run_id.to_owned())
            .await?
            .ok_or_else(|| SwarmError::UnknownRun(run_id.to_owned()))?;
        if run.status != RunStatus::Running {
            return Err(SwarmError::NotActive(run_id.to_owned()));
        }
        let updated = update_run(&self.state, &run, status, None).await?;
        if let Some(active) = self.active.remove(run_id) {
            active.cancel.cancel();
        }
        Ok(updated)
    }

    /// Reopens a paused run from SQLite. Done work and usage are retained; stale claims are released.
    pub async fn resume(&mut self, run_id: &str) -> Result<Run, SwarmError> {
        let run = self
            .state
            .reader()
            .run(run_id.to_owned())
            .await?
            .ok_or_else(|| SwarmError::UnknownRun(run_id.to_owned()))?;
        if run.status != RunStatus::Paused {
            return Err(SwarmError::NotPaused(run_id.to_owned()));
        }
        let profile: SwarmProfile = serde_json::from_value(run.profile.clone())
            .map_err(|error| SwarmError::InvalidProfile(error.to_string()))?;
        let concurrency = profile.concurrency.clamp(1, MAX_PARALLEL);
        for task in self.state.reader().tasks_for_run(run_id.to_owned()).await? {
            if task.status == TaskStatus::InProgress
                && let Some(owner) = task.owner_agent_id
            {
                self.state
                    .release_task(task.task_id, owner, now_ms())
                    .await?;
            }
        }
        let run = update_run(&self.state, &run, RunStatus::Running, None).await?;
        self.spawn_driver(run.clone(), profile, concurrency, true)
            .await;
        Ok(run)
    }

    pub async fn status(&self, run_id: &str) -> Result<Option<RunStatus>, SwarmError> {
        if let Some(active) = self.active.get(run_id) {
            return Ok(Some(*active.done.borrow()));
        }
        Ok(self
            .state
            .reader()
            .run(run_id.to_owned())
            .await?
            .map(|run| run.status))
    }

    async fn spawn_driver(
        &mut self,
        run: Run,
        profile: SwarmProfile,
        concurrency: usize,
        recovering: bool,
    ) {
        let cancel = CancellationToken::new();
        let (done_tx, done_rx) = tokio::sync::watch::channel(RunStatus::Running);
        self.active.insert(
            run.run_id.clone(),
            ActiveRun {
                cancel: cancel.clone(),
                done: done_rx,
            },
        );
        let state = self.state.clone();
        let runtime = self.runtime.clone();
        tokio::spawn(async move {
            let final_status = drive(
                state,
                runtime,
                run,
                profile,
                concurrency,
                recovering,
                cancel,
            )
            .await;
            let _ = done_tx.send(final_status);
        });
    }
}

struct Completion {
    agent_id: String,
    model: String,
    role: AgentRole,
    task_ids: Vec<String>,
    result: Result<AgentOutput, String>,
}

#[allow(clippy::too_many_lines)]
async fn drive(
    state: StateWriter,
    runtime: Arc<dyn SwarmRuntime>,
    mut run: Run,
    profile: SwarmProfile,
    concurrency: usize,
    recovering: bool,
    cancel: CancellationToken,
) -> RunStatus {
    let mut jobs = JoinSet::new();
    let mut board = state.subscribe_board();
    let mut board_cursor = 0_u64;
    let mut verification_queue = Vec::<String>::new();
    let mut verified = HashSet::<String>::new();
    let mut attempts = HashMap::<String, u32>::new();
    let mut first_cache_identity: Option<(String, String, String)> = None;
    let reader = state.reader();

    if recovering {
        if let Ok(agents) = reader.agents(run.run_id.clone()).await {
            for agent in agents {
                if agent.role == AgentRole::Verifier.as_str()
                    && agent.status == "verified"
                    && let Some(checkpoint) = agent.checkpoint.clone()
                {
                    verified.extend(checkpoint.split(',').map(str::to_owned));
                }
                if agent.role == AgentRole::Worker.as_str()
                    && let Some(task_id) = agent.checkpoint
                {
                    *attempts.entry(task_id).or_default() += 1;
                }
            }
        }
        if profile.verification != Verification::None
            && let Ok(tasks) = reader.tasks_for_run(run.run_id.clone()).await
        {
            verification_queue.extend(
                tasks
                    .into_iter()
                    .filter(|task| {
                        task.status == TaskStatus::Done && !verified.contains(&task.task_id)
                    })
                    .map(|task| task.task_id),
            );
        }
    }

    let final_run = loop {
        if cancel.is_cancelled() {
            jobs.abort_all();
            while jobs.join_next().await.is_some() {}
            break reader
                .run(run.run_id.clone())
                .await
                .ok()
                .flatten()
                .unwrap_or(run);
        }

        let tasks = match reader.tasks_for_run(run.run_id.clone()).await {
            Ok(tasks) => tasks,
            Err(error) => {
                break update_run(&state, &run, RunStatus::Failed, Some(error.to_string()))
                    .await
                    .unwrap_or_else(|_| run.clone());
            }
        };
        if !tasks.is_empty()
            && tasks.iter().all(|task| task.status == TaskStatus::Done)
            && tasks.iter().all(|task| {
                verified.contains(&task.task_id) || profile.verification == Verification::None
            })
            && jobs.is_empty()
        {
            break update_run(&state, &run, RunStatus::Complete, None)
                .await
                .unwrap_or_else(|_| run.clone());
        }

        if run
            .token_budget
            .is_some_and(|budget| run.tokens_used >= budget)
            || run
                .agent_budget
                .is_some_and(|budget| run.agents_used >= budget)
        {
            if jobs.is_empty() {
                break update_run(
                    &state,
                    &run,
                    RunStatus::Paused,
                    Some("budget_limited".into()),
                )
                .await
                .unwrap_or_else(|_| run.clone());
            }
        } else if jobs.len() < concurrency {
            let should_verify = !verification_queue.is_empty()
                && (verification_queue.len() >= 4
                    || (!tasks.iter().any(|task| task.status == TaskStatus::Pending)
                        && jobs.is_empty()));
            if profile.verification != Verification::None && should_verify {
                let task_ids = verification_queue
                    .drain(..verification_queue.len().min(4))
                    .collect::<Vec<_>>();
                match spawn_agent(
                    &state,
                    &runtime,
                    &mut run,
                    &profile,
                    &mut jobs,
                    AgentRole::Verifier,
                    task_ids,
                    None,
                    &mut first_cache_identity,
                    &cancel,
                )
                .await
                {
                    Ok(()) => {}
                    Err(status) => {
                        break update_run(&state, &run, status, Some("budget_limited".into()))
                            .await
                            .unwrap_or_else(|_| run.clone());
                    }
                }
            } else {
                let done = tasks
                    .iter()
                    .filter(|task| task.status == TaskStatus::Done)
                    .map(|task| task.task_id.clone())
                    .collect::<HashSet<_>>();
                let next = tasks
                    .iter()
                    .find(|task| {
                        task.status == TaskStatus::Pending
                            && task
                                .depends_on
                                .iter()
                                .all(|dependency| done.contains(dependency))
                            && attempts.get(&task.task_id).copied().unwrap_or(0)
                                <= profile.retry_limit
                    })
                    .cloned();
                if let Some(task) = next {
                    match spawn_agent(
                        &state,
                        &runtime,
                        &mut run,
                        &profile,
                        &mut jobs,
                        AgentRole::Worker,
                        vec![task.task_id.clone()],
                        Some(task),
                        &mut first_cache_identity,
                        &cancel,
                    )
                    .await
                    {
                        Ok(()) => {}
                        Err(status) => {
                            break update_run(&state, &run, status, Some("budget_limited".into()))
                                .await
                                .unwrap_or_else(|_| run.clone());
                        }
                    }
                } else if jobs.is_empty() {
                    if tasks.iter().any(|task| task.status == TaskStatus::Pending) {
                        let reason = if tasks.iter().any(|task| {
                            task.status == TaskStatus::Pending
                                && attempts.get(&task.task_id).copied().unwrap_or(0)
                                    > profile.retry_limit
                        }) {
                            "retry_limit_exhausted"
                        } else {
                            "dependencies_cannot_make_progress"
                        };
                        break update_run(&state, &run, RunStatus::Failed, Some(reason.into()))
                            .await
                            .unwrap_or_else(|_| run.clone());
                    }
                    if !verification_queue.is_empty() && profile.verification != Verification::None
                    {
                        continue;
                    }
                }
            }
        }

        tokio::select! {
            biased;
            _ = cancel.cancelled() => {}
            completed = jobs.join_next(), if !jobs.is_empty() => {
                if cancel.is_cancelled() { continue; }
                let Some(Ok(completion)) = completed else { continue; };
                let tokens = completion.result.as_ref().map_or(0, AgentOutput::billed_tokens);
                run.agents_used = run.agents_used.saturating_add(1);
                run.tokens_used = run.tokens_used.saturating_add(tokens);
                if let Ok(output) = &completion.result {
                    let _ = state.record_usage(UsageAttempt {
                        attempt_id: completion.agent_id.clone(),
                        session_id: run.session_id.clone(),
                        run_id: Some(run.run_id.clone()),
                        agent_id: Some(completion.agent_id.clone()),
                        role: completion.role.as_str().into(),
                        provider: "task".into(),
                        model: completion.model.clone(),
                        accepted: output.success,
                        input_tokens: output.input_tokens,
                        output_tokens: output.output_tokens,
                        cache_read_tokens: output.cache_read_tokens,
                        cache_write_tokens: output.cache_write_tokens,
                        reasoning_tokens: output.reasoning_tokens,
                        cost_usd_ticks: None,
                        created_at_ms: now_ms(),
                    }).await;
                }
                let checkpoint = completion.task_ids.join(",");
                let success = completion.result.as_ref().is_ok_and(|output| output.success);
                let agent_status = match (completion.role, success) {
                    (AgentRole::Verifier, true) => "verified",
                    (_, true) => "complete",
                    (_, false) => "failed",
                };
                let _ = state.update_agent(completion.agent_id.clone(), agent_status, Some(checkpoint), now_ms()).await;
                run = update_run(&state, &run, RunStatus::Running, None).await.unwrap_or(run);
                match completion.role {
                    AgentRole::Worker => {
                        let task_id = &completion.task_ids[0];
                        *attempts.entry(task_id.clone()).or_default() += 1;
                        if let Some(task) = reader.task(task_id.clone()).await.ok().flatten()
                            && let Some(owner) = task.owner_agent_id.clone()
                        {
                            if success {
                                let _ = state.set_task_status(task_id.clone(), owner, TaskStatus::Done, now_ms()).await;
                                let _ = state.post_board(NewBoardPost {
                                    run_id: run.run_id.clone(), author_agent_id: completion.agent_id.clone(),
                                    addressee_agent_id: None, body: format!("completed {task_id}"), created_at_ms: now_ms(),
                                }).await;
                                verification_queue.push(task_id.clone());
                            } else {
                                let _ = state.release_task(task_id.clone(), owner, now_ms()).await;
                            }
                        }
                    }
                    AgentRole::Verifier => {
                        if success {
                            verified.extend(completion.task_ids);
                        } else {
                            for task_id in completion.task_ids {
                                if let Some(task) = reader.task(task_id.clone()).await.ok().flatten()
                                    && let Some(owner) = task.owner_agent_id
                                {
                                    let _ = state.set_task_status(task_id.clone(), owner.clone(), TaskStatus::InProgress, now_ms()).await;
                                    let _ = state.release_task(task_id, owner, now_ms()).await;
                                }
                            }
                        }
                    }
                }
            }
            event = board.recv() => {
                match event {
                    Ok(post) => {
                        board_cursor = board_cursor.max(post.sequence);
                        runtime.board_posted(&post).await;
                        if let Some(addressee) = post.addressee_agent_id {
                            let _ = runtime.send_message(&addressee, post.body).await;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        if let Ok(posts) = reader.board_since(run.run_id.clone(), board_cursor, 256).await {
                            for post in posts {
                                board_cursor = board_cursor.max(post.sequence);
                                runtime.board_posted(&post).await;
                                if let Some(addressee) = post.addressee_agent_id {
                                    let _ = runtime.send_message(&addressee, post.body).await;
                                }
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => {}
                }
            }
        }
    };
    final_run.status
}

#[allow(clippy::too_many_arguments)]
async fn spawn_agent(
    state: &StateWriter,
    runtime: &Arc<dyn SwarmRuntime>,
    run: &mut Run,
    profile: &SwarmProfile,
    jobs: &mut JoinSet<Completion>,
    role: AgentRole,
    task_ids: Vec<String>,
    worker_task: Option<Task>,
    first_cache_identity: &mut Option<(String, String, String)>,
    run_cancel: &CancellationToken,
) -> Result<(), RunStatus> {
    if run
        .agent_budget
        .is_some_and(|budget| run.agents_used + jobs.len() as u64 >= budget)
        || run
            .token_budget
            .is_some_and(|budget| run.tokens_used >= budget)
    {
        return Err(RunStatus::Paused);
    }
    let agent_id = format!(
        "{}-{}-{}",
        run.run_id,
        role.as_str(),
        uuid::Uuid::now_v7().simple()
    );
    if role == AgentRole::Worker {
        match state
            .claim_task(task_ids[0].clone(), agent_id.clone(), now_ms())
            .await
        {
            Ok(ClaimOutcome::Claimed(_)) => {}
            Ok(_) => return Ok(()),
            Err(_) => return Err(RunStatus::Failed),
        }
    }
    let checkpoint = task_ids.join(",");
    let model = match role {
        AgentRole::Worker => profile.executor_model.clone(),
        AgentRole::Verifier => profile.verifier_model.clone(),
    };
    state
        .create_agent(NewAgent {
            agent_id: agent_id.clone(),
            run_id: run.run_id.clone(),
            role: role.as_str().into(),
            model: model.clone(),
            worktree: profile
                .worktree_isolated
                .then(|| format!("swarm:{agent_id}")),
            created_at_ms: now_ms(),
        })
        .await
        .map_err(|_| RunStatus::Failed)?;
    state
        .update_agent(agent_id.clone(), "running", Some(checkpoint), now_ms())
        .await
        .map_err(|_| RunStatus::Failed)?;
    let prompt = match role {
        AgentRole::Worker => format!(
            "You are swarm worker {agent_id}. Complete task {}. Your task is already claimed to you. Use swarm_board to read posts, post progress, and mark it done only after the work is complete. Task:\n{}",
            task_ids[0],
            worker_task
                .as_ref()
                .map_or("", |task| task.description.as_str())
        ),
        AgentRole::Verifier => format!(
            "You are swarm verifier {agent_id}. Inspect diffs and run checks for tasks: {}. Read the board and post concrete problems to the responsible worker. Return success only when every listed task is verified.",
            task_ids.join(", ")
        ),
    };
    let identity = (
        model.clone().unwrap_or_else(|| "inherit".into()),
        "default".to_owned(),
        if profile.fork_context {
            "fork"
        } else {
            "fresh"
        }
        .to_owned(),
    );
    let shared = first_cache_identity.get_or_insert_with(|| identity.clone()) == &identity;
    let cache_key = if profile.cache_scope == CacheScope::SharedSiblings && shared {
        format!(
            "swarm:{}:shared:{}:{}:{}",
            run.run_id, identity.0, identity.1, identity.2
        )
    } else {
        format!("swarm:{}:{agent_id}", run.run_id)
    };
    let request = AgentRequest {
        run_id: run.run_id.clone(),
        agent_id: agent_id.clone(),
        role,
        prompt,
        resume_from: None,
        isolated_worktree: profile.worktree_isolated,
        fork_context: profile.fork_context,
        max_turns: profile.max_turns,
        cache_key,
        model,
        effort: profile.effort.clone(),
        verification: profile.verification,
        cancel: run_cancel.child_token(),
    };
    let runtime = runtime.clone();
    let completion_model = request.model.clone().unwrap_or_else(|| "inherit".into());
    let request_cancel = request.cancel.clone();
    jobs.spawn(async move {
        let result = tokio::select! {
            result = runtime.run(request) => result,
            _ = request_cancel.cancelled() => Err("cancelled".into()),
        };
        Completion {
            agent_id,
            model: completion_model,
            role,
            task_ids,
            result,
        }
    });
    Ok(())
}

async fn update_run(
    state: &StateWriter,
    run: &Run,
    status: RunStatus,
    failure_reason: Option<String>,
) -> StateResult<Run> {
    state
        .update_run(
            run.run_id.clone(),
            RunUpdate {
                status,
                agents_used: run.agents_used,
                tokens_used: run.tokens_used,
                failure_reason,
                updated_at_ms: now_ms(),
                ended_at_ms: status.is_terminal().then(now_ms),
            },
        )
        .await
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
        })
}
