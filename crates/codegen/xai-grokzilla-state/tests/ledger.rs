use serde_json::json;
use tempfile::TempDir;
use xai_grokzilla_state::ledger::*;
use xai_grokzilla_state::*;

#[test]
fn mechanical_updates_capture_paths_goal_todos_and_verified_tool_facts() {
    let mut ledger = SessionLedger::default();
    apply_tool_activity(
        &mut ledger,
        ToolActivity {
            tool_name: "update_goal",
            arguments: &json!({"objective": "Ship reliable compaction"}),
            succeeded: true,
        },
        10,
    );
    apply_tool_activity(
        &mut ledger,
        ToolActivity {
            tool_name: "search_replace",
            arguments: &json!({"file_path": "src/lib.rs", "nested": {"target_file": "src/new.rs"}}),
            succeeded: true,
        },
        20,
    );
    apply_tool_activity(
        &mut ledger,
        ToolActivity {
            tool_name: "write",
            arguments: &json!({"file_path": "must-not-appear.rs"}),
            succeeded: false,
        },
        30,
    );
    apply_todo_snapshot(
        &mut ledger,
        vec![
            LedgerTodo {
                content: "Run real path tests".into(),
                status: LedgerTodoStatus::Pending,
            },
            LedgerTodo {
                content: "Implement registry".into(),
                status: LedgerTodoStatus::Completed,
            },
            LedgerTodo {
                content: "Cancelled idea".into(),
                status: LedgerTodoStatus::Cancelled,
            },
        ],
        40,
    );
    assert_eq!(ledger.objective, "Ship reliable compaction");
    assert_eq!(ledger.files_touched, vec!["src/lib.rs", "src/new.rs"]);
    assert_eq!(ledger.open_tasks, vec!["Run real path tests"]);
    assert_eq!(ledger.decisions, vec!["Completed: Implement registry"]);
    assert!(
        ledger
            .verified_facts
            .iter()
            .any(|fact| fact.contains("search_replace"))
    );
    assert!(
        !ledger
            .files_touched
            .iter()
            .any(|path| path.contains("must-not"))
    );
    assert_eq!(ledger.updated_at_ms, 40);
}

#[tokio::test]
async fn sqlite_and_json_export_roundtrip_verbatim() {
    let temp = TempDir::new().unwrap();
    let writer = StateWriter::open(temp.path().join("state.sqlite"))
        .await
        .unwrap();
    writer
        .upsert_session(SessionMetadata {
            session_id: "session".into(),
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
    let ledger = SessionLedger {
        objective: "exact objective 🦖".into(),
        decisions: vec!["keep  byte-for-byte".into()],
        files_touched: vec!["a.rs".into()],
        open_tasks: vec!["next".into()],
        verified_facts: vec!["tests passed".into()],
        updated_at_ms: 42,
    };
    writer.put_ledger("session", ledger.clone()).await.unwrap();
    let export = temp.path().join("session/ledger.json");
    export_json(&export, ledger.clone()).await.unwrap();
    writer.barrier().await.unwrap();
    assert_eq!(
        writer.reader().ledger("session").await.unwrap(),
        Some(ledger.clone())
    );
    let exported: SessionLedger =
        serde_json::from_str(&std::fs::read_to_string(export).unwrap()).unwrap();
    assert_eq!(exported, ledger);
    writer.shutdown().await.unwrap();
}

#[test]
fn repeated_activity_is_deterministic_and_deduplicated() {
    let mut first = SessionLedger::default();
    let mut second = SessionLedger::default();
    for _ in 0..2 {
        apply_tool_activity(
            &mut first,
            ToolActivity {
                tool_name: "read_file",
                arguments: &json!({"target_file": "src/lib.rs"}),
                succeeded: true,
            },
            10,
        );
    }
    apply_tool_activity(
        &mut second,
        ToolActivity {
            tool_name: "read_file",
            arguments: &json!({"target_file": "src/lib.rs"}),
            succeeded: true,
        },
        10,
    );
    assert_eq!(first, second);
    assert_eq!(first.files_touched.len(), 1);
    assert_eq!(first.verified_facts.len(), 1);
}
