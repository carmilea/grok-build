use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use pretty_assertions::assert_eq;
use tokio::sync::Mutex;
use xai_grok_swarm::{
    AgentOutput, AgentRequest, AgentRole, Board, CacheIdentity, CacheScope, LaunchRequest,
    OrchestrationMode, SwarmError, SwarmManager, SwarmProfile, SwarmRuntime, TaskSpec,
    Verification, cache_key,
};
use xai_grokzilla_state::{ClaimOutcome, RunStatus, StateWriter, TaskStatus};

#[derive(Default)]
struct TestRuntime {
    active: AtomicUsize,
    peak: AtomicUsize,
    calls: Mutex<Vec<AgentRequest>>,
    delay: Duration,
    fail_workers: AtomicUsize,
    messages: Mutex<HashMap<String, Vec<String>>>,
    board_posts: Mutex<Vec<u64>>,
}

impl TestRuntime {
    fn with_delay(delay: Duration) -> Self {
        Self {
            delay,
            ..Self::default()
        }
    }
}

#[async_trait]
impl SwarmRuntime for TestRuntime {
    async fn run(&self, request: AgentRequest) -> Result<AgentOutput, String> {
        let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(active, Ordering::SeqCst);
        self.calls.lock().await.push(request.clone());
        if !self.delay.is_zero() {
            tokio::select! {
                _ = tokio::time::sleep(self.delay) => {}
                _ = request.cancel.cancelled() => {
                    self.active.fetch_sub(1, Ordering::SeqCst);
                    return Err("cancelled".into());
                }
            }
        }
        self.active.fetch_sub(1, Ordering::SeqCst);
        let fail = request.role == AgentRole::Worker
            && self
                .fail_workers
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |value| {
                    value.checked_sub(1)
                })
                .is_ok();
        Ok(AgentOutput {
            success: !fail,
            output: format!("{} complete", request.agent_id),
            input_tokens: 30,
            output_tokens: 12,
            cache_read_tokens: 4,
            cache_write_tokens: 2,
            reasoning_tokens: 3,
        })
    }

    async fn send_message(&self, agent_id: &str, text: String) -> Result<(), String> {
        self.messages
            .lock()
            .await
            .entry(agent_id.to_owned())
            .or_default()
            .push(text);
        Ok(())
    }

    async fn board_posted(&self, post: &xai_grokzilla_state::BoardPost) {
        self.board_posts.lock().await.push(post.sequence);
    }
}

fn launch(profile: SwarmProfile, tasks: Vec<TaskSpec>) -> LaunchRequest {
    LaunchRequest {
        session_id: "session".into(),
        objective: "test objective".into(),
        tasks,
        profile,
        subagent_limit: 32,
        orchestration: OrchestrationMode::Explicit,
        explicit_command: true,
        approved: false,
    }
}

async fn start_manager(
    profile: SwarmProfile,
    tasks: Vec<TaskSpec>,
    runtime: Arc<TestRuntime>,
) -> (SwarmManager, String, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let state = StateWriter::open(directory.path().join("state.sqlite"))
        .await
        .unwrap();
    let mut manager = SwarmManager::new(state, runtime);
    let run = manager.launch(launch(profile, tasks)).await.unwrap();
    (manager, run.run_id, directory)
}

async fn wait_for_status(manager: &SwarmManager, run_id: &str, expected: RunStatus) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if manager.status(run_id).await.unwrap() == Some(expected) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("run did not reach {expected:?}"));
}

#[tokio::test]
async fn lifecycle_honors_dependencies_verifies_and_folds_usage() {
    let runtime = Arc::new(TestRuntime::default());
    let mut second = TaskSpec::new("second", "dependent work");
    second.depends_on.push(0);
    let (manager, run_id, _directory) = start_manager(
        SwarmProfile::default(),
        vec![TaskSpec::new("first", "initial work"), second],
        runtime.clone(),
    )
    .await;
    wait_for_status(&manager, &run_id, RunStatus::Complete).await;
    let run = manager
        .state()
        .reader()
        .run(run_id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.agents_used, 3);
    assert_eq!(run.tokens_used, 126);
    let tasks = manager
        .state()
        .reader()
        .tasks_for_run(run_id.clone())
        .await
        .unwrap();
    assert!(tasks.iter().all(|task| task.status == TaskStatus::Done));
    let agents = manager.state().reader().agents(run_id).await.unwrap();
    assert_eq!(
        agents
            .iter()
            .filter(|agent| agent.role == "verifier" && agent.status == "verified")
            .count(),
        1
    );
    assert_eq!(runtime.calls.lock().await.len(), 3);
    assert!(!runtime.board_posts.lock().await.is_empty());
}

#[tokio::test]
async fn concurrency_is_bounded_by_profile() {
    let runtime = Arc::new(TestRuntime::with_delay(Duration::from_millis(40)));
    let profile = SwarmProfile {
        concurrency: 2,
        verification: Verification::None,
        ..SwarmProfile::default()
    };
    let tasks = (0..6)
        .map(|index| TaskSpec::new(format!("task {index}"), "work"))
        .collect();
    let (manager, run_id, _directory) = start_manager(profile, tasks, runtime.clone()).await;
    wait_for_status(&manager, &run_id, RunStatus::Complete).await;
    assert_eq!(runtime.peak.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn pause_restart_resume_releases_claims_and_finishes() {
    let runtime = Arc::new(TestRuntime::with_delay(Duration::from_secs(30)));
    let profile = SwarmProfile {
        verification: Verification::None,
        ..SwarmProfile::default()
    };
    let (mut manager, run_id, directory) =
        start_manager(profile, vec![TaskSpec::new("one", "work")], runtime.clone()).await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    manager.pause(&run_id).await.unwrap();
    wait_for_status(&manager, &run_id, RunStatus::Paused).await;
    drop(manager);

    let state = StateWriter::open(directory.path().join("state.sqlite"))
        .await
        .unwrap();
    let task = state
        .reader()
        .tasks_for_run(run_id.clone())
        .await
        .unwrap()
        .remove(0);
    assert_eq!(task.status, TaskStatus::InProgress);
    let mut restarted = SwarmManager::new(state, Arc::new(TestRuntime::default()));
    restarted.resume(&run_id).await.unwrap();
    wait_for_status(&restarted, &run_id, RunStatus::Complete).await;
    let run = restarted
        .state()
        .reader()
        .run(run_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.agents_used, 1);
}

#[tokio::test]
async fn agent_and_token_budgets_pause_without_overspend() {
    let profile = SwarmProfile {
        agent_budget: 1,
        verification: Verification::None,
        ..SwarmProfile::default()
    };
    let (manager, run_id, _directory) = start_manager(
        profile,
        vec![TaskSpec::new("one", "work"), TaskSpec::new("two", "work")],
        Arc::new(TestRuntime::default()),
    )
    .await;
    wait_for_status(&manager, &run_id, RunStatus::Paused).await;
    let run = manager.state().reader().run(run_id).await.unwrap().unwrap();
    assert_eq!(run.agents_used, 1);
    assert_eq!(run.failure_reason.as_deref(), Some("budget_limited"));

    let profile = SwarmProfile {
        token_budget: 20,
        verification: Verification::None,
        ..SwarmProfile::default()
    };
    let (manager, run_id, _directory) = start_manager(
        profile,
        vec![TaskSpec::new("one", "work"), TaskSpec::new("two", "work")],
        Arc::new(TestRuntime::default()),
    )
    .await;
    wait_for_status(&manager, &run_id, RunStatus::Paused).await;
    let run = manager.state().reader().run(run_id).await.unwrap().unwrap();
    assert_eq!(run.tokens_used, 42);
}

#[tokio::test]
async fn board_commit_wakes_addressee_and_claim_is_exclusive() {
    let runtime = Arc::new(TestRuntime::with_delay(Duration::from_millis(50)));
    let profile = SwarmProfile {
        concurrency: 2,
        verification: Verification::None,
        ..SwarmProfile::default()
    };
    let (manager, run_id, _directory) = start_manager(
        profile,
        vec![TaskSpec::new("one", "work"), TaskSpec::new("two", "work")],
        runtime.clone(),
    )
    .await;
    let agents = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let agents = manager
                .state()
                .reader()
                .agents(run_id.clone())
                .await
                .unwrap();
            if !agents.is_empty() {
                break agents;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let target = &agents[0].agent_id;
    let board = Board::new(
        manager.state().clone(),
        run_id.clone(),
        "coordinator".into(),
    );
    board
        .post("new evidence".into(), Some(target.clone()))
        .await
        .unwrap();
    wait_for_status(&manager, &run_id, RunStatus::Complete).await;
    assert_eq!(
        runtime.messages.lock().await.get(target).unwrap(),
        &vec!["new evidence"]
    );

    let tasks = manager
        .state()
        .reader()
        .tasks_for_run(run_id.clone())
        .await
        .unwrap();
    let task_id = tasks[0].task_id.clone();
    let first = Board::new(manager.state().clone(), run_id.clone(), "first".into());
    let second = Board::new(manager.state().clone(), run_id, "second".into());
    assert!(matches!(
        second.claim(task_id).await.unwrap(),
        ClaimOutcome::AlreadyClaimed { .. } | ClaimOutcome::NotPending { .. }
    ));
    drop(first);
}

#[tokio::test]
async fn explicit_ask_auto_gates_are_enforced() {
    let directory = tempfile::tempdir().unwrap();
    let state = StateWriter::open(directory.path().join("state.sqlite"))
        .await
        .unwrap();
    let mut manager = SwarmManager::new(state, Arc::new(TestRuntime::default()));
    let mut request = launch(SwarmProfile::default(), vec![TaskSpec::new("one", "work")]);
    request.explicit_command = false;
    assert!(matches!(
        manager.launch(request.clone()).await,
        Err(SwarmError::ExplicitApprovalRequired)
    ));
    request.orchestration = OrchestrationMode::Ask;
    assert!(matches!(
        manager.launch(request.clone()).await,
        Err(SwarmError::ExplicitApprovalRequired)
    ));
    request.approved = true;
    assert!(manager.launch(request.clone()).await.is_ok());
    request.orchestration = OrchestrationMode::Auto;
    request.approved = false;
    assert!(manager.launch(request).await.is_ok());
}

#[tokio::test]
async fn stop_cancels_active_workers_without_later_completion() {
    let runtime = Arc::new(TestRuntime::with_delay(Duration::from_secs(30)));
    let (mut manager, run_id, _directory) = start_manager(
        SwarmProfile {
            verification: Verification::None,
            ..SwarmProfile::default()
        },
        vec![TaskSpec::new("one", "work")],
        runtime,
    )
    .await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    let stopped = manager.stop(&run_id).await.unwrap();
    assert_eq!(stopped.status, RunStatus::Cancelled);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(
        manager.status(&run_id).await.unwrap(),
        Some(RunStatus::Cancelled)
    );
}

#[test]
fn hard_limits_reject_zero_and_excessive_values() {
    assert!(
        SwarmProfile {
            concurrency: 0,
            ..SwarmProfile::default()
        }
        .validate(8)
        .is_err()
    );
    assert!(
        SwarmProfile {
            concurrency: xai_grok_swarm::MAX_PARALLEL + 1,
            ..SwarmProfile::default()
        }
        .validate(8)
        .is_err()
    );
    assert!(
        SwarmProfile {
            agent_budget: 0,
            ..SwarmProfile::default()
        }
        .validate(8)
        .is_err()
    );
    assert!(
        SwarmProfile {
            agent_budget: xai_grok_swarm::MAX_AGENT_BUDGET + 1,
            ..SwarmProfile::default()
        }
        .validate(8)
        .is_err()
    );
    assert_eq!(SwarmProfile::default().validate(3).unwrap(), 3);
}

#[test]
fn shared_cache_requires_identical_siblings() {
    let identity = CacheIdentity {
        model: "m",
        behavior: "b",
        prefix_hash: "p",
    };
    let other = CacheIdentity {
        model: "other",
        ..identity
    };
    let shared = cache_key(
        CacheScope::SharedSiblings,
        "run",
        "a",
        &identity,
        Some(&identity),
    );
    assert_eq!(
        shared,
        cache_key(
            CacheScope::SharedSiblings,
            "run",
            "b",
            &identity,
            Some(&identity)
        )
    );
    assert_ne!(
        shared,
        cache_key(
            CacheScope::SharedSiblings,
            "run",
            "b",
            &other,
            Some(&identity)
        )
    );
    assert_ne!(
        shared,
        cache_key(CacheScope::PerAgent, "run", "b", &identity, Some(&identity))
    );
}
