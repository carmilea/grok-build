use std::path::PathBuf;

use xai_grokzilla_state::ledger::{
    LedgerTodo, LedgerTodoStatus, ToolActivity, apply_todo_snapshot, apply_tool_activity,
    export_json, ledger_json,
};
use xai_grokzilla_state::{SessionLedger, SessionMetadata, StateWriter};

use super::*;

pub(crate) struct SessionLedgerRuntime {
    session_id: String,
    ledger: SessionLedger,
    writer: Option<StateWriter>,
    export_path: PathBuf,
}

impl SessionLedgerRuntime {
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self {
            session_id: "test-auto-compact".into(),
            ledger: SessionLedger::default(),
            writer: None,
            export_path: std::env::temp_dir()
                .join(format!("grokzilla-test-ledger-{}", uuid::Uuid::new_v4()))
                .join("ledger.json"),
        }
    }

    pub(crate) async fn load(session_info: &SessionInfo) -> Self {
        let export_path =
            crate::session::persistence::session_dir(session_info).join("ledger.json");
        let disk = std::fs::read_to_string(&export_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<SessionLedger>(&raw).ok());
        let writer =
            match xai_grokzilla_state::open_default(&crate::util::grok_home::grok_home()).await {
                Ok(writer) => Some(writer),
                Err(error) => {
                    tracing::warn!(
                        ?error,
                        "Grokzilla state unavailable; session ledger is JSON-only"
                    );
                    None
                }
            };
        let mut ledger = disk.unwrap_or_default();
        if let Some(writer) = writer.as_ref() {
            let now = chrono::Utc::now().timestamp_millis();
            let session_id = session_info.id.0.to_string();
            if let Some(saved) = writer
                .reader()
                .ledger(session_id.clone())
                .await
                .ok()
                .flatten()
            {
                ledger = saved;
            }
            let metadata = SessionMetadata {
                session_id,
                transcript_path: Some(
                    crate::session::persistence::session_dir(session_info)
                        .join("updates.jsonl")
                        .to_string_lossy()
                        .into_owned(),
                ),
                cwd: Some(session_info.cwd.clone()),
                title: None,
                model: None,
                parent_session_id: None,
                branch_point: None,
                branch_label: None,
                created_at_ms: now,
                updated_at_ms: now,
            };
            if let Err(error) = writer.upsert_session(metadata).await {
                tracing::warn!(?error, "could not register session for Grokzilla ledger");
            }
        }
        Self {
            session_id: session_info.id.0.to_string(),
            ledger,
            writer,
            export_path,
        }
    }

    pub(crate) fn snapshot(&self) -> SessionLedger {
        self.ledger.clone()
    }

    pub(crate) fn snapshot_json(&self) -> Option<String> {
        ledger_json(&self.ledger).ok()
    }

    pub(crate) async fn record_tool(
        &mut self,
        tool_name: &str,
        arguments: &serde_json::Value,
        succeeded: bool,
    ) {
        let now = chrono::Utc::now().timestamp_millis();
        apply_tool_activity(
            &mut self.ledger,
            ToolActivity {
                tool_name,
                arguments,
                succeeded,
            },
            now,
        );
        self.persist().await;
    }

    pub(crate) async fn replace_todos(&mut self, todos: Vec<LedgerTodo>) {
        apply_todo_snapshot(
            &mut self.ledger,
            todos,
            chrono::Utc::now().timestamp_millis(),
        );
        self.persist().await;
    }

    async fn persist(&self) {
        if let Some(writer) = self.writer.as_ref()
            && let Err(error) = writer
                .put_ledger(self.session_id.clone(), self.ledger.clone())
                .await
        {
            tracing::warn!(?error, "could not persist Grokzilla session ledger");
        }
        if let Err(error) = export_json(&self.export_path, self.ledger.clone()).await {
            tracing::warn!(?error, "could not export Grokzilla session ledger");
        }
    }
}

impl SessionActor {
    pub(super) async fn update_session_ledger_from_tool(
        &self,
        tool_name: &str,
        arguments: &serde_json::Value,
        succeeded: bool,
        todo_tool: bool,
    ) {
        let mut runtime = self.session_ledger.lock().await;
        runtime.record_tool(tool_name, arguments, succeeded).await;
        if !todo_tool {
            return;
        }
        use crate::tools::todo::TodoState;
        use xai_grok_tools::types::resources::State;
        let bridge = self.agent.borrow().tool_bridge().clone();
        let todos = bridge
            .read_resource::<State<TodoState>>()
            .await
            .map(|state| {
                state
                    .0
                    .todo_items()
                    .map(|item| LedgerTodo {
                        content: item.content.clone(),
                        status: match item.status {
                            crate::tools::todo::TodoStatus::Pending => LedgerTodoStatus::Pending,
                            crate::tools::todo::TodoStatus::InProgress => {
                                LedgerTodoStatus::InProgress
                            }
                            crate::tools::todo::TodoStatus::Completed => {
                                LedgerTodoStatus::Completed
                            }
                            crate::tools::todo::TodoStatus::Cancelled => {
                                LedgerTodoStatus::Cancelled
                            }
                        },
                    })
                    .collect()
            })
            .unwrap_or_default();
        runtime.replace_todos(todos).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runtime_updates_and_exports_mechanical_ledger() {
        let mut runtime = SessionLedgerRuntime::for_tests();
        runtime
            .record_tool(
                "search_replace",
                &serde_json::json!({"file_path": "src/lib.rs"}),
                true,
            )
            .await;
        runtime
            .replace_todos(vec![
                LedgerTodo {
                    content: "write tests".into(),
                    status: LedgerTodoStatus::Completed,
                },
                LedgerTodo {
                    content: "run suite".into(),
                    status: LedgerTodoStatus::Pending,
                },
            ])
            .await;
        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.files_touched, vec!["src/lib.rs"]);
        assert_eq!(snapshot.open_tasks, vec!["run suite"]);
        assert_eq!(snapshot.decisions, vec!["Completed: write tests"]);
        export_json(&runtime.export_path, snapshot.clone())
            .await
            .expect("ledger JSON export");
        let exported: SessionLedger = serde_json::from_str(
            &std::fs::read_to_string(&runtime.export_path).expect("ledger JSON export"),
        )
        .unwrap();
        assert_eq!(exported, snapshot);
        let _ = std::fs::remove_file(runtime.export_path);
    }
}
