use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};

use crate::store::{Store, insert_task, put_ledger, upsert_session};
use crate::types::*;
use crate::{Result, StateError};

pub const INTERRUPTED_SWARM_REASON: &str =
    "live board state cannot be rebuilt from transcripts; interrupted swarm marked failed";

#[derive(Debug, Clone, Default)]
pub struct RebuildPaths {
    /// Session directories containing `updates.jsonl` and optionally `summary.json` and `ledger.json`.
    pub session_dirs: Vec<PathBuf>,
    /// Generic `RecoveredRun` JSON or an existing workflow `state.json` manifest.
    pub run_metadata: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecoveredState {
    #[serde(default)]
    pub sessions: Vec<SessionMetadata>,
    #[serde(default)]
    pub ledgers: BTreeMap<String, SessionLedger>,
    #[serde(default)]
    pub runs: Vec<RecoveredRun>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveredRun {
    pub run: NewRun,
    #[serde(default)]
    pub agents: Vec<NewAgent>,
    #[serde(default)]
    pub tasks: Vec<NewTask>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RebuildReport {
    pub sessions: usize,
    pub runs: usize,
    pub agents: usize,
    pub tasks: usize,
    pub interrupted_swarms: Vec<String>,
}

pub async fn rebuild_from_disk(
    db_path: impl AsRef<Path>,
    paths: RebuildPaths,
) -> Result<RebuildReport> {
    let recovered = tokio::task::spawn_blocking(move || load_recovery(&paths)).await??;
    rebuild(db_path, recovered).await
}

/// Rebuild derived operational state in one transaction. JSONL transcripts are never modified.
/// The destination must contain no recoverable rows, preventing a partial rebuild from being
/// layered over live board state.
pub async fn rebuild(
    db_path: impl AsRef<Path>,
    recovered: RecoveredState,
) -> Result<RebuildReport> {
    let path = db_path.as_ref().to_path_buf();
    tokio::task::spawn_blocking(move || rebuild_sync(&path, recovered)).await?
}

pub fn load_recovery(paths: &RebuildPaths) -> Result<RecoveredState> {
    let mut recovered = RecoveredState::default();
    for directory in &paths.session_dirs {
        let transcript = directory.join("updates.jsonl");
        let summary_path = directory.join("summary.json");
        let summary = match std::fs::read_to_string(&summary_path) {
            Ok(raw) => Some(parse_json(&summary_path, &raw)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let fallback_time = std::fs::metadata(&transcript)
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|duration| i64::try_from(duration.as_millis()).ok())
            .unwrap_or(0);
        let session_id = summary
            .as_ref()
            .and_then(|summary| string_at(summary, &["info", "session_id"]))
            .or_else(|| {
                directory
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .ok_or_else(|| StateError::InvalidRecovery {
                path: directory.display().to_string(),
                message: "session id is unavailable".into(),
            })?;
        let created_at_ms = summary
            .as_ref()
            .and_then(|summary| timestamp_at(summary, &["created_at"]))
            .unwrap_or(fallback_time);
        let updated_at_ms = summary
            .as_ref()
            .and_then(|summary| timestamp_at(summary, &["updated_at"]))
            .unwrap_or(fallback_time);
        let title = summary.as_ref().and_then(|summary| {
            string_at(summary, &["generated_title"])
                .or_else(|| string_at(summary, &["session_summary"]))
                .filter(|title| !title.is_empty())
        });
        recovered.sessions.push(SessionMetadata {
            session_id,
            transcript_path: transcript
                .exists()
                .then(|| transcript.display().to_string()),
            cwd: summary
                .as_ref()
                .and_then(|summary| string_at(summary, &["info", "cwd"])),
            title,
            model: summary
                .as_ref()
                .and_then(|summary| string_at(summary, &["current_model_id"])),
            parent_session_id: summary
                .as_ref()
                .and_then(|summary| string_at(summary, &["parent_session_id"])),
            branch_point: summary
                .as_ref()
                .and_then(|summary| string_at(summary, &["fork_parent_prompt_id"])),
            branch_label: summary
                .as_ref()
                .and_then(|summary| string_at(summary, &["worktree_label"])),
            created_at_ms,
            updated_at_ms,
        });
        let ledger_path = directory.join("ledger.json");
        match std::fs::read_to_string(&ledger_path) {
            Ok(raw) => {
                let ledger = parse_json(&ledger_path, &raw)?;
                let session_id = recovered
                    .sessions
                    .last()
                    .map(|session| session.session_id.clone())
                    .ok_or_else(|| StateError::Invalid("session recovery lost its row".into()))?;
                recovered.ledgers.insert(session_id, ledger);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    for path in &paths.run_metadata {
        let raw = std::fs::read_to_string(path)?;
        let value: serde_json::Value = parse_json(path, &raw)?;
        recovered.runs.push(parse_run(path, value)?);
    }
    Ok(recovered)
}

fn rebuild_sync(path: &Path, recovered: RecoveredState) -> Result<RebuildReport> {
    let mut store = Store::open(path)?;
    store.write(|tx| {
        ensure_empty(tx)?;
        let mut report = RebuildReport::default();
        for session in &recovered.sessions {
            upsert_session(tx, session)?;
            report.sessions += 1;
        }
        for (session_id, ledger) in &recovered.ledgers {
            put_ledger(tx, session_id, ledger)?;
        }
        for recovered_run in &recovered.runs {
            let interrupted =
                recovered_run.run.kind == RunKind::Swarm && !recovered_run.run.status.is_terminal();
            let status = if interrupted {
                RunStatus::Failed
            } else {
                recovered_run.run.status
            };
            let failure_reason = interrupted.then(|| INTERRUPTED_SWARM_REASON.to_owned());
            insert_recovered_run(tx, &recovered_run.run, status, failure_reason)?;
            report.runs += 1;
            if interrupted {
                report
                    .interrupted_swarms
                    .push(recovered_run.run.run_id.clone());
            }
            for agent in &recovered_run.agents {
                tx.execute(
                    "INSERT INTO agents (agent_id, run_id, role, model, worktree, status,
                             created_at_ms, updated_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'recovered', ?6, ?6)",
                    params![
                        agent.agent_id,
                        agent.run_id,
                        agent.role,
                        agent.model,
                        agent.worktree,
                        agent.created_at_ms,
                    ],
                )?;
                report.agents += 1;
            }
            // Parent links and dependency edges are added only after every task row exists.
            for task in &recovered_run.tasks {
                let mut detached = task.clone();
                detached.parent_task_id = None;
                detached.depends_on.clear();
                insert_task(tx, &detached)?;
                report.tasks += 1;
            }
            for task in &recovered_run.tasks {
                tx.execute(
                    "UPDATE tasks SET parent_task_id = ?2 WHERE task_id = ?1",
                    params![task.task_id, task.parent_task_id],
                )?;
                insert_task(tx, task)?;
            }
        }
        Ok(report)
    })
}

fn ensure_empty(tx: &Transaction<'_>) -> Result<()> {
    for table in [
        "runs",
        "agents",
        "tasks",
        "board",
        "usage_attempts",
        "sessions",
        "session_ledger",
        "session_branch_summaries",
        "session_tree_active",
    ] {
        let count: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })?;
        if count != 0 {
            return Err(StateError::RebuildNotEmpty);
        }
    }
    Ok(())
}

fn insert_recovered_run(
    tx: &Transaction<'_>,
    run: &NewRun,
    status: RunStatus,
    failure_reason: Option<String>,
) -> Result<()> {
    let ended_at_ms = status.is_terminal().then_some(run.created_at_ms);
    tx.execute(
        "INSERT INTO runs (run_id, kind, session_id, profile_json, status, agent_budget,
                 token_budget, failure_reason, created_at_ms, updated_at_ms, ended_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10)",
        params![
            run.run_id,
            run.kind.as_str(),
            run.session_id,
            serde_json::to_string(&run.profile)?,
            status.as_str(),
            run.agent_budget
                .map(|value| i64::try_from(value).map_err(|_| {
                    StateError::Invalid("agent budget exceeds SQLite range".into())
                }))
                .transpose()?,
            run.token_budget
                .map(|value| i64::try_from(value).map_err(|_| {
                    StateError::Invalid("token budget exceeds SQLite range".into())
                }))
                .transpose()?,
            failure_reason,
            run.created_at_ms,
            ended_at_ms,
        ],
    )?;
    Ok(())
}

fn parse_run(path: &Path, value: serde_json::Value) -> Result<RecoveredRun> {
    if value.get("state").is_some() {
        return parse_workflow_manifest(path, value);
    }
    serde_json::from_value(value).map_err(|error| StateError::InvalidRecovery {
        path: path.display().to_string(),
        message: error.to_string(),
    })
}

fn parse_workflow_manifest(path: &Path, value: serde_json::Value) -> Result<RecoveredRun> {
    let state = value
        .get("state")
        .cloned()
        .ok_or_else(|| StateError::InvalidRecovery {
            path: path.display().to_string(),
            message: "workflow manifest has no state".into(),
        })?;
    let run_id = required_string(path, &state, "run_id")?;
    let status = RunStatus::from_stored(&required_string(path, &state, "status")?);
    let history = state
        .get("history")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let created_at_ms = history
        .first()
        .and_then(|entry| timestamp_at(entry, &["at"]))
        .unwrap_or(0);
    let agents = state
        .get("agents")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|agent| {
            let agent_id = agent.get("agent_id")?.as_str()?.to_owned();
            Some(NewAgent {
                agent_id,
                run_id: run_id.clone(),
                role: agent
                    .get("phase")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("executor")
                    .to_owned(),
                model: agent
                    .get("model")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                worktree: None,
                created_at_ms,
            })
        })
        .collect();
    let agent_budget = state
        .get("agent_budget")
        .and_then(serde_json::Value::as_u64);
    Ok(RecoveredRun {
        run: NewRun {
            run_id,
            kind: RunKind::Workflow,
            session_id: None,
            profile: state,
            status,
            agent_budget,
            token_budget: None,
            created_at_ms,
        },
        agents,
        tasks: Vec::new(),
    })
}

fn parse_json<T: serde::de::DeserializeOwned>(path: &Path, raw: &str) -> Result<T> {
    serde_json::from_str(raw).map_err(|error| StateError::InvalidRecovery {
        path: path.display().to_string(),
        message: error.to_string(),
    })
}

fn required_string(path: &Path, value: &serde_json::Value, field: &str) -> Result<String> {
    value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| StateError::InvalidRecovery {
            path: path.display().to_string(),
            message: format!("missing string field {field}"),
        })
}

fn string_at(value: &serde_json::Value, path: &[&str]) -> Option<String> {
    let mut current = value;
    for part in path {
        current = current.get(part)?;
    }
    current
        .as_str()
        .map(str::to_owned)
        .or_else(|| current.as_i64().map(|value| value.to_string()))
}

fn timestamp_at(value: &serde_json::Value, path: &[&str]) -> Option<i64> {
    let mut current = value;
    for part in path {
        current = current.get(part)?;
    }
    current.as_i64().or_else(|| {
        current.as_str().and_then(|value| {
            chrono::DateTime::parse_from_rfc3339(value)
                .ok()
                .map(|timestamp| timestamp.timestamp_millis())
        })
    })
}
