use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use pretty_assertions::assert_eq;
use tempfile::TempDir;
use xai_grokzilla_state::*;

fn new_run(run_id: &str, kind: RunKind) -> NewRun {
    NewRun {
        run_id: run_id.into(),
        kind,
        session_id: None,
        profile: serde_json::json!({"concurrency": 8}),
        status: RunStatus::Running,
        agent_budget: Some(16),
        token_budget: Some(100_000),
        created_at_ms: 100,
    }
}

fn new_task(task_id: &str, run_id: &str, depends_on: Vec<String>) -> NewTask {
    NewTask {
        task_id: task_id.into(),
        run_id: Some(run_id.into()),
        session_id: None,
        parent_task_id: None,
        title: format!("Task {task_id}"),
        description: "work".into(),
        position: 1,
        depends_on,
        created_at_ms: 100,
    }
}

fn agent(agent_id: &str, run_id: &str) -> NewAgent {
    NewAgent {
        agent_id: agent_id.into(),
        run_id: run_id.into(),
        role: "worker".into(),
        model: Some("grok-test".into()),
        worktree: None,
        created_at_ms: 100,
    }
}

#[test]
fn default_path_is_under_grok_state() {
    assert_eq!(
        default_db_path(Path::new("/home/test/.grok")),
        Path::new("/home/test/.grok/state/grokzilla.sqlite")
    );
}

#[tokio::test]
async fn migrates_v1_preserves_rows_and_reopens_idempotently() {
    let temp = TempDir::new().unwrap();
    let db = default_db_path(temp.path());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    {
        let connection = rusqlite::Connection::open(&db).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE sessions (
                    session_id TEXT PRIMARY KEY, transcript_path TEXT, cwd TEXT, title TEXT,
                    model TEXT, parent_session_id TEXT, branch_point TEXT, branch_label TEXT,
                    created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL
                 ) STRICT;
                 INSERT INTO sessions (session_id, title, created_at_ms, updated_at_ms)
                 VALUES ('old-session', 'preserved', 10, 20);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
    }

    let writer = StateWriter::open(&db).await.unwrap();
    let reader = writer.reader();
    assert_eq!(
        reader.session("old-session").await.unwrap().unwrap().title,
        Some("preserved".into())
    );
    assert_eq!(reader.effective_path().await.unwrap(), db);
    writer.shutdown().await.unwrap();

    let raw = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(
        raw.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        i64::from(USER_VERSION)
    );
    let tables: i64 = raw
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN
             ('runs', 'agents', 'tasks', 'board', 'usage_attempts', 'model_catalog',
              'sessions', 'session_ledger', 'session_branch_summaries', 'session_tree_active')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 10);
    drop(raw);

    let writer = StateWriter::open(&db).await.unwrap();
    assert_eq!(writer.reader().runs().await.unwrap(), Vec::new());
    writer.shutdown().await.unwrap();

    let raw = rusqlite::Connection::open(&db).unwrap();
    raw.pragma_update(None, "user_version", USER_VERSION + 1)
        .unwrap();
    drop(raw);
    assert!(matches!(
        StateWriter::open(&db).await,
        Err(StateError::NewerSchema { found, .. }) if found == USER_VERSION + 1
    ));
}

#[tokio::test]
async fn claims_are_atomic_dependencies_gate_and_only_owner_finishes() {
    let temp = TempDir::new().unwrap();
    let writer = StateWriter::open(temp.path().join("state.sqlite"))
        .await
        .unwrap();
    writer
        .create_run(new_run("run", RunKind::Swarm))
        .await
        .unwrap();
    writer.create_agent(agent("worker", "run")).await.unwrap();
    writer
        .create_task(new_task("dependency", "run", vec![]))
        .await
        .unwrap();
    writer
        .create_task(new_task("task", "run", vec!["dependency".into()]))
        .await
        .unwrap();
    assert_eq!(
        writer.claim_task("task", "worker", 200).await.unwrap(),
        ClaimOutcome::Blocked {
            pending_dependencies: vec!["dependency".into()]
        }
    );

    let claimants = (0..24)
        .map(|index| {
            let writer = writer.clone();
            tokio::spawn(async move {
                writer
                    .claim_task("dependency", &format!("worker-{index}"), 200)
                    .await
                    .unwrap()
            })
        })
        .collect::<Vec<_>>();
    let mut claimed = Vec::new();
    for claimant in claimants {
        if let ClaimOutcome::Claimed(task) = claimant.await.unwrap() {
            claimed.push(task.owner_agent_id.unwrap());
        }
    }
    assert_eq!(claimed.len(), 1);
    let owner = claimed.first().unwrap().clone();
    assert!(
        writer
            .set_task_status("dependency", "not-the-owner", TaskStatus::Done, 300)
            .await
            .is_err()
    );
    writer
        .set_task_status("dependency", &owner, TaskStatus::Done, 300)
        .await
        .unwrap();
    assert!(matches!(
        writer.claim_task("task", "worker", 400).await.unwrap(),
        ClaimOutcome::Claimed(_)
    ));
    writer.shutdown().await.unwrap();
}

#[tokio::test]
async fn board_commits_before_notify_and_replays_after_restart() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("state.sqlite");
    let writer = StateWriter::open(&db).await.unwrap();
    writer
        .create_run(new_run("run", RunKind::Swarm))
        .await
        .unwrap();
    writer.create_agent(agent("author", "run")).await.unwrap();
    let mut events = writer.subscribe_board();
    let post = writer
        .post_board(NewBoardPost {
            run_id: "run".into(),
            author_agent_id: "author".into(),
            addressee_agent_id: Some("worker".into()),
            body: "committed".into(),
            created_at_ms: 200,
        })
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap(),
        post
    );
    let failed = writer
        .post_board(NewBoardPost {
            run_id: "missing".into(),
            author_agent_id: "author".into(),
            addressee_agent_id: None,
            body: "must not notify".into(),
            created_at_ms: 201,
        })
        .await;
    assert!(failed.is_err());
    assert!(
        tokio::time::timeout(Duration::from_millis(50), events.recv())
            .await
            .is_err()
    );

    let mut posters = Vec::new();
    for index in 0..32 {
        let writer = writer.clone();
        posters.push(tokio::spawn(async move {
            writer
                .post_board(NewBoardPost {
                    run_id: "run".into(),
                    author_agent_id: "author".into(),
                    addressee_agent_id: None,
                    body: index.to_string(),
                    created_at_ms: 300 + index,
                })
                .await
                .unwrap()
        }));
    }
    for poster in posters {
        poster.await.unwrap();
    }
    writer.barrier().await.unwrap();
    let reader = StateReader::open(&db).await.unwrap();
    let replay = reader.board_since("run", 0, 100).await.unwrap();
    assert_eq!(replay.len(), 33);
    assert!(
        replay
            .windows(2)
            .all(|pair| pair[0].sequence < pair[1].sequence)
    );
    let after = replay.first().unwrap().sequence;
    assert_eq!(
        reader.board_since("run", after, 100).await.unwrap().len(),
        32
    );
    writer.shutdown().await.unwrap();
    assert_eq!(
        StateReader::open(&db)
            .await
            .unwrap()
            .board_since("run", 0, 100)
            .await
            .unwrap()
            .len(),
        33
    );
}

#[tokio::test]
async fn usage_catalog_sessions_and_ledger_survive_reopen() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("state.sqlite");
    let writer = StateWriter::open(&db).await.unwrap();
    writer
        .upsert_session(SessionMetadata {
            session_id: "session".into(),
            transcript_path: Some("/tmp/updates.jsonl".into()),
            cwd: Some("/tmp".into()),
            title: Some("Title".into()),
            model: Some("model".into()),
            parent_session_id: None,
            branch_point: None,
            branch_label: None,
            created_at_ms: 1,
            updated_at_ms: 2,
        })
        .await
        .unwrap();
    writer
        .put_ledger(
            "session",
            SessionLedger {
                objective: "ship".into(),
                decisions: vec!["use sqlite".into()],
                files_touched: vec!["state.rs".into()],
                open_tasks: vec!["test".into()],
                verified_facts: vec!["committed".into()],
                updated_at_ms: 3,
            },
        )
        .await
        .unwrap();
    for (attempt_id, accepted, tokens, cost, role) in [
        ("accepted", true, 10, Some(5), "primary"),
        ("rejected", false, 20, Some(7), "compaction"),
    ] {
        let usage = UsageAttempt {
            attempt_id: attempt_id.into(),
            session_id: Some("session".into()),
            run_id: None,
            agent_id: None,
            role: role.into(),
            provider: "xai".into(),
            model: "model".into(),
            accepted,
            input_tokens: tokens,
            output_tokens: 2,
            cache_read_tokens: 3,
            cache_write_tokens: 4,
            reasoning_tokens: 5,
            cost_usd_ticks: cost,
            created_at_ms: 10,
        };
        writer.record_usage(usage.clone()).await.unwrap();
        writer.record_usage(usage).await.unwrap();
    }
    writer
        .put_catalog(ModelCatalog {
            provider: "xai".into(),
            fetched_at_ms: 10,
            catalog: serde_json::json!([{"id": "model"}]),
        })
        .await
        .unwrap();
    writer.shutdown().await.unwrap();

    let reader = StateReader::open(&db).await.unwrap();
    assert_eq!(
        reader.usage_totals(None).await.unwrap(),
        UsageTotals {
            attempts: 2,
            accepted_attempts: 1,
            rejected_attempts: 1,
            input_tokens: 30,
            output_tokens: 4,
            cache_read_tokens: 6,
            cache_write_tokens: 8,
            reasoning_tokens: 10,
            cost_usd_ticks: Some(12),
        }
    );
    assert!(reader.catalog("xai").await.unwrap().is_some());
    let recent = reader.recent_usage_blocking(None, 24).unwrap();
    assert_eq!(recent.len(), 2);
    assert_eq!(
        recent
            .iter()
            .find(|attempt| attempt.attempt_id == "rejected")
            .map(|attempt| attempt.role.as_str()),
        Some("compaction")
    );
    assert!(
        recent
            .iter()
            .any(|attempt| attempt.attempt_id == "accepted")
    );
    assert!(
        recent
            .iter()
            .any(|attempt| attempt.attempt_id == "rejected")
    );
    assert_eq!(reader.recent_usage_blocking(None, 1).unwrap().len(), 1);
    assert!(reader.recent_usage_blocking(None, 0).is_err());
    assert_eq!(reader.sessions().await.unwrap().len(), 1);
    assert_eq!(
        reader.ledger("session").await.unwrap().unwrap().objective,
        "ship"
    );
}

#[tokio::test]
async fn rebuild_reads_transcript_metadata_and_fails_interrupted_swarms() {
    let temp = TempDir::new().unwrap();
    let session_dir = temp.path().join("sessions/session-a");
    std::fs::create_dir_all(&session_dir).unwrap();
    std::fs::write(
        session_dir.join("updates.jsonl"),
        "{\"timestamp\":1,\"method\":\"session/update\",\"params\":{}}\n",
    )
    .unwrap();
    std::fs::write(
        session_dir.join("summary.json"),
        serde_json::to_string(&serde_json::json!({
            "info": {"cwd": "/work"},
            "session_summary": "Recovered title",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-02T00:00:00Z",
            "current_model_id": "grok-test"
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        session_dir.join("ledger.json"),
        serde_json::to_string(&SessionLedger {
            objective: "recover".into(),
            updated_at_ms: 123,
            ..SessionLedger::default()
        })
        .unwrap(),
    )
    .unwrap();
    let recovered = RecoveredRun {
        run: NewRun {
            run_id: "swarm-a".into(),
            kind: RunKind::Swarm,
            session_id: Some("session-a".into()),
            profile: serde_json::json!({"concurrency": 4}),
            status: RunStatus::Running,
            agent_budget: Some(4),
            token_budget: None,
            created_at_ms: 100,
        },
        agents: vec![agent("worker", "swarm-a")],
        tasks: vec![new_task("task", "swarm-a", vec![])],
    };
    let run_path = temp.path().join("swarm.json");
    std::fs::write(&run_path, serde_json::to_vec(&recovered).unwrap()).unwrap();

    let db = temp.path().join("state.sqlite");
    let report = rebuild_from_disk(
        &db,
        RebuildPaths {
            session_dirs: vec![session_dir],
            run_metadata: vec![run_path],
        },
    )
    .await
    .unwrap();
    assert_eq!(report.sessions, 1);
    assert_eq!(report.runs, 1);
    assert_eq!(report.agents, 1);
    assert_eq!(report.tasks, 1);
    assert_eq!(report.interrupted_swarms, vec!["swarm-a"]);

    let reader = StateReader::open(&db).await.unwrap();
    let run = reader.run("swarm-a").await.unwrap().unwrap();
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(
        run.failure_reason.as_deref(),
        Some(INTERRUPTED_SWARM_REASON)
    );
    assert_eq!(
        reader.session("session-a").await.unwrap().unwrap().cwd,
        Some("/work".into())
    );
    assert_eq!(
        reader.ledger("session-a").await.unwrap().unwrap().objective,
        "recover"
    );
    assert!(
        reader
            .board_since("swarm-a", 0, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        rebuild(&db, RecoveredState::default()).await,
        Err(StateError::RebuildNotEmpty)
    ));
}

#[tokio::test]
async fn rebuild_reads_existing_workflow_manifest() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("workflow-state.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "version": 4,
            "state": {
                "run_id": "workflow-a",
                "name": "workflow",
                "objective": "test",
                "status": "complete",
                "agent_budget": 2,
                "agents_used": 1,
                "history": [{"event": "started", "at": "2026-01-01T00:00:00Z"}],
                "agents": [{"agent_id": "agent-a", "label": "one", "state": "complete"}]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let db = temp.path().join("state.sqlite");
    rebuild_from_disk(
        &db,
        RebuildPaths {
            session_dirs: vec![],
            run_metadata: vec![path],
        },
    )
    .await
    .unwrap();
    let reader = StateReader::open(&db).await.unwrap();
    assert_eq!(
        reader.run("workflow-a").await.unwrap().unwrap().status,
        RunStatus::Complete
    );
    assert_eq!(reader.agents("workflow-a").await.unwrap().len(), 1);
}

#[test]
fn crash_child() {
    let Ok(db) = std::env::var("GROKZILLA_TEST_CRASH_DB") else {
        return;
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let effective = runtime.block_on(async {
        let writer = StateWriter::open(&db).await.unwrap();
        writer
            .create_run(new_run("crash", RunKind::Swarm))
            .await
            .unwrap();
        writer
            .post_board(NewBoardPost {
                run_id: "crash".into(),
                author_agent_id: "author".into(),
                addressee_agent_id: None,
                body: "durable".into(),
                created_at_ms: 100,
            })
            .await
            .unwrap();
        writer.barrier().await.unwrap();
        writer.reader().effective_path().await.unwrap()
    });
    let raw = rusqlite::Connection::open(effective).unwrap();
    raw.execute_batch(
        "BEGIN IMMEDIATE;
         INSERT INTO board (run_id, author_agent_id, body, created_at_ms)
         VALUES ('crash', 'author', 'uncommitted', 101);",
    )
    .unwrap();
    std::process::exit(0);
}

#[tokio::test]
async fn abrupt_process_exit_preserves_commits_and_rolls_back_partial_transaction() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("crash.sqlite");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child", "--test-threads=1"])
        .env("GROKZILLA_TEST_CRASH_DB", &db)
        .env("GROK_SQLITE_JOURNAL_MODE", "wal")
        .status()
        .unwrap();
    assert!(status.success());

    let reader = StateReader::open(&db).await.unwrap();
    assert_eq!(
        reader.run("crash").await.unwrap().unwrap().status,
        RunStatus::Running
    );
    let board = reader.board_since("crash", 0, 10).await.unwrap();
    assert_eq!(board.len(), 1);
    assert_eq!(board.first().unwrap().body, "durable");

    let raw = xai_sqlite_journal::JournalMode::Wal
        .open_readonly(&db)
        .unwrap();
    assert!(raw.execute("CREATE TABLE nope(value TEXT)", []).is_err());
    drop(raw);

    let writer = open_with_recovery(&db, RebuildPaths::default())
        .await
        .unwrap();
    let reopened = writer.reader().run("crash").await.unwrap().unwrap();
    assert_eq!(reopened.status, RunStatus::Failed);
    assert_eq!(
        reopened.failure_reason.as_deref(),
        Some(INTERRUPTED_SWARM_REASON)
    );
    writer.shutdown().await.unwrap();
}

#[tokio::test]
async fn startup_recreates_missing_database() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("state.sqlite");
    let writer = open_with_recovery(&db, RebuildPaths::default())
        .await
        .unwrap();
    writer
        .upsert_session(SessionMetadata {
            session_id: "new".into(),
            transcript_path: None,
            cwd: None,
            title: None,
            model: None,
            parent_session_id: None,
            branch_point: None,
            branch_label: None,
            created_at_ms: 1,
            updated_at_ms: 1,
        })
        .await
        .unwrap();
    assert!(writer.reader().session("new").await.unwrap().is_some());
    writer.shutdown().await.unwrap();
}

#[tokio::test]
async fn corrupt_database_is_not_replaced() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("state.sqlite");
    std::fs::write(&db, vec![b'x'; 512]).unwrap();
    assert!(StateWriter::open(&db).await.is_err());
    assert_eq!(std::fs::read(&db).unwrap(), vec![b'x'; 512]);
}

#[tokio::test]
async fn many_independent_readers_observe_barrier_without_blocking_each_other() {
    let temp = TempDir::new().unwrap();
    let writer = StateWriter::open(temp.path().join("state.sqlite"))
        .await
        .unwrap();
    writer
        .create_run(new_run("run", RunKind::Goal))
        .await
        .unwrap();
    writer.barrier().await.unwrap();
    let readers = Arc::new(writer.reader());
    let tasks = (0..20)
        .map(|_| {
            let reader = readers.clone();
            tokio::spawn(async move { reader.run("run").await.unwrap().unwrap().run_id })
        })
        .collect::<Vec<_>>();
    for task in tasks {
        assert_eq!(task.await.unwrap(), "run");
    }
    writer.shutdown().await.unwrap();
}

fn session(id: &str, parent: Option<&str>, label: Option<&str>) -> SessionMetadata {
    SessionMetadata {
        session_id: id.into(),
        transcript_path: Some(format!("/sessions/{id}/updates.jsonl")),
        cwd: Some("/work".into()),
        title: None,
        model: Some("grok-test".into()),
        parent_session_id: parent.map(str::to_owned),
        branch_point: parent.map(|_| "head".into()),
        branch_label: label.map(str::to_owned),
        created_at_ms: 100,
        updated_at_ms: 100,
    }
}

#[tokio::test]
async fn tree_summaries_and_shared_ledger_survive_restart() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("state.sqlite");
    let writer = StateWriter::open(&db).await.unwrap();
    writer
        .upsert_session(session("root", None, Some("main")))
        .await
        .unwrap();
    writer
        .upsert_session(session("side", Some("root"), Some("investigation")))
        .await
        .unwrap();
    writer
        .upsert_session(session("return", Some("side"), Some("rewind")))
        .await
        .unwrap();
    writer.set_active_branch("return").await.unwrap();
    writer
        .put_branch_summary(BranchSummary {
            session_id: "side".into(),
            summary: "Investigated the parser; no changes landed.".into(),
            model: "summary-model".into(),
            updated_at_ms: 200,
        })
        .await
        .unwrap();
    writer
        .put_shared_ledger(
            "return",
            SessionLedger {
                objective: "shared objective".into(),
                decisions: vec!["keep transcripts immutable".into()],
                ..SessionLedger::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        writer
            .reader()
            .ledger("root")
            .await
            .unwrap()
            .unwrap()
            .objective,
        "shared objective"
    );
    writer.shutdown().await.unwrap();

    let reader = StateReader::open(&db).await.unwrap();
    let tree = reader.tree("return").await.unwrap();
    assert_eq!(tree.root_session_id, "root");
    assert_eq!(tree.active_session_id, "return");
    assert_eq!(tree.branches.len(), 3);
    assert_eq!(tree.summaries[0].model, "summary-model");
    assert_eq!(
        reader
            .shared_ledger("side")
            .await
            .unwrap()
            .unwrap()
            .decisions,
        vec!["keep transcripts immutable"]
    );
    assert_eq!(
        reader
            .session("side")
            .await
            .unwrap()
            .unwrap()
            .transcript_path
            .unwrap(),
        "/sessions/side/updates.jsonl"
    );
}
