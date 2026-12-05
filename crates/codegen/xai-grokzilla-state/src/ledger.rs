//! Mechanical session-ledger updates. No model output is interpreted here.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::owner_only::{create_owner_only, create_parent};
use crate::{Result, SessionLedger};

const MAX_ENTRIES: usize = 64;
const MAX_ENTRY_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerTodo {
    pub content: String,
    pub status: LedgerTodoStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerTodoStatus {
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct ToolActivity<'a> {
    pub tool_name: &'a str,
    pub arguments: &'a Value,
    pub succeeded: bool,
}

pub fn apply_tool_activity(ledger: &mut SessionLedger, activity: ToolActivity<'_>, now_ms: i64) {
    if !activity.succeeded {
        return;
    }
    if matches!(activity.tool_name, "update_goal" | "goal_update")
        && let Some(objective) = activity
            .arguments
            .get("objective")
            .or_else(|| activity.arguments.get("goal"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|objective| !objective.is_empty())
    {
        ledger.objective = bounded(objective);
    }
    let mut paths = BTreeSet::new();
    collect_paths(activity.arguments, &mut paths);
    for path in paths {
        push_unique(&mut ledger.files_touched, path);
    }
    push_unique(
        &mut ledger.verified_facts,
        format!("Tool `{}` completed successfully", activity.tool_name),
    );
    ledger.updated_at_ms = now_ms;
}

pub fn apply_todo_snapshot(
    ledger: &mut SessionLedger,
    todos: impl IntoIterator<Item = LedgerTodo>,
    now_ms: i64,
) {
    let mut open = Vec::new();
    let mut completed = Vec::new();
    for todo in todos {
        let content = bounded(todo.content.trim());
        if content.is_empty() {
            continue;
        }
        match todo.status {
            LedgerTodoStatus::Pending | LedgerTodoStatus::InProgress => open.push(content),
            LedgerTodoStatus::Completed => completed.push(format!("Completed: {content}")),
            LedgerTodoStatus::Cancelled => {}
        }
    }
    open.sort();
    open.dedup();
    completed.sort();
    completed.dedup();
    ledger.open_tasks = open.into_iter().take(MAX_ENTRIES).collect();
    for decision in completed {
        push_unique(&mut ledger.decisions, decision);
    }
    ledger.updated_at_ms = now_ms;
}

pub fn ledger_json(ledger: &SessionLedger) -> Result<String> {
    Ok(serde_json::to_string_pretty(ledger)?)
}

/// Atomically exports beside the canonical JSONL transcript. The ledger is
/// recovered from this file when SQLite is rebuilt.
pub async fn export_json(path: impl AsRef<Path>, ledger: SessionLedger) -> Result<()> {
    let path = path.as_ref().to_path_buf();
    tokio::task::spawn_blocking(move || {
        create_parent(&path)?;
        let bytes = serde_json::to_vec_pretty(&ledger)?;
        let temporary = path.with_extension("json.tmp");
        create_owner_only(&temporary)?;
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(&temporary, &path)?;
        Ok(())
    })
    .await?
}

fn collect_paths(value: &Value, paths: &mut BTreeSet<String>) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                if matches!(
                    key.as_str(),
                    "path" | "file_path" | "target_file" | "target_directory" | "filePath"
                ) && let Some(path) = value
                    .as_str()
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                {
                    paths.insert(bounded(path));
                }
                collect_paths(value, paths);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_paths(value, paths);
            }
        }
        _ => {}
    }
}

fn push_unique(entries: &mut Vec<String>, entry: String) {
    let entry = bounded(entry.trim());
    if entry.is_empty() || entries.contains(&entry) {
        return;
    }
    entries.push(entry);
    if entries.len() > MAX_ENTRIES {
        entries.remove(0);
    }
}

fn bounded(value: &str) -> String {
    value.chars().take(MAX_ENTRY_CHARS).collect()
}
