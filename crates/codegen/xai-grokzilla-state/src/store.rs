use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use xai_sqlite_journal::JournalMode;

use crate::error::classify_open;
use crate::owner_only::{create_owner_only, create_parent, sibling_path, tighten_owner_only};
use crate::schema::{USER_VERSION, migrate, user_version};
use crate::types::*;
use crate::{Result, StateError};

#[derive(Debug)]
pub(crate) struct Store {
    conn: Connection,
    effective_path: PathBuf,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        create_parent(path)?;
        let mode = JournalMode::for_db_path(path);
        let effective = mode.effective_db_path(path);
        create_owner_only(&effective)?;
        let mut conn = mode
            .open(path)
            .map_err(StateError::from)
            .map_err(classify_open)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut conn).map_err(classify_open)?;
        tighten_owner_only(&effective)?;
        for suffix in ["-wal", "-shm", "-journal"] {
            tighten_owner_only(&sibling_path(&effective, suffix))?;
        }
        Ok(Self {
            conn,
            effective_path: effective,
        })
    }

    pub(crate) fn open_readonly(path: &Path) -> Result<Self> {
        let mode = JournalMode::for_db_path(path);
        let conn = mode
            .open_readonly(path)
            .map_err(StateError::from)
            .map_err(classify_open)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let found = user_version(&conn).map_err(classify_open)?;
        if found != USER_VERSION {
            return Err(StateError::NewerSchema {
                found,
                supported: USER_VERSION,
            });
        }
        Ok(Self {
            conn,
            effective_path: mode.effective_db_path(path),
        })
    }

    pub(crate) fn effective_path(&self) -> &Path {
        &self.effective_path
    }

    pub(crate) fn write<T>(
        &mut self,
        operation: impl FnOnce(&Transaction<'_>) -> Result<T>,
    ) -> Result<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = user_version(&tx)?;
        if found > USER_VERSION {
            return Err(StateError::NewerSchema {
                found,
                supported: USER_VERSION,
            });
        }
        match operation(&tx) {
            Ok(value) => {
                tx.commit()?;
                Ok(value)
            }
            Err(error) => {
                tx.rollback()?;
                Err(error)
            }
        }
    }

    pub(crate) fn create_run(&mut self, run: NewRun) -> Result<Run> {
        self.write(|tx| {
            let profile = serde_json::to_string(&run.profile)?;
            tx.execute(
                "INSERT INTO runs (run_id, kind, session_id, profile_json, status,
                         agent_budget, token_budget, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![
                    run.run_id,
                    run.kind.as_str(),
                    run.session_id,
                    profile,
                    run.status.as_str(),
                    optional_i64(run.agent_budget)?,
                    optional_i64(run.token_budget)?,
                    run.created_at_ms,
                ],
            )?;
            read_run(tx, &run.run_id)?.ok_or_else(|| StateError::NotFound(run.run_id))
        })
    }

    pub(crate) fn fail_interrupted_swarms(&mut self, ended_at_ms: i64) -> Result<Vec<String>> {
        self.write(|tx| {
            let mut statement = tx.prepare(
                "SELECT run_id FROM runs
                 WHERE kind = 'swarm' AND status IN ('running', 'paused')
                 ORDER BY created_at_ms, run_id",
            )?;
            let run_ids = statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            drop(statement);
            tx.execute(
                "UPDATE runs SET status = 'failed', failure_reason = ?1,
                        updated_at_ms = ?2, ended_at_ms = ?2
                 WHERE kind = 'swarm' AND status IN ('running', 'paused')",
                params![crate::INTERRUPTED_SWARM_REASON, ended_at_ms],
            )?;
            Ok(run_ids)
        })
    }

    pub(crate) fn update_run(&mut self, run_id: &str, update: RunUpdate) -> Result<Run> {
        self.write(|tx| {
            let changed = tx.execute(
                "UPDATE runs SET status = ?2, agents_used = ?3, tokens_used = ?4,
                        failure_reason = ?5, updated_at_ms = ?6, ended_at_ms = ?7
                 WHERE run_id = ?1",
                params![
                    run_id,
                    update.status.as_str(),
                    as_i64(update.agents_used)?,
                    as_i64(update.tokens_used)?,
                    update.failure_reason,
                    update.updated_at_ms,
                    update.ended_at_ms,
                ],
            )?;
            if changed == 0 {
                return Err(StateError::NotFound(run_id.to_owned()));
            }
            read_run(tx, run_id)?.ok_or_else(|| StateError::NotFound(run_id.to_owned()))
        })
    }

    pub(crate) fn run(&self, run_id: &str) -> Result<Option<Run>> {
        read_run(&self.conn, run_id)
    }

    pub(crate) fn runs(&self) -> Result<Vec<Run>> {
        let mut statement = self.conn.prepare(
            "SELECT run_id, kind, session_id, profile_json, status, agent_budget,
                    token_budget, agents_used, tokens_used, failure_reason,
                    created_at_ms, updated_at_ms, ended_at_ms
             FROM runs ORDER BY created_at_ms, run_id",
        )?;
        let rows = statement.query_map([], decode_run)?;
        collect_rows(rows)
    }

    pub(crate) fn create_agent(&mut self, agent: NewAgent) -> Result<Agent> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO agents (agent_id, run_id, role, model, worktree,
                         created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![
                    agent.agent_id,
                    agent.run_id,
                    agent.role,
                    agent.model,
                    agent.worktree,
                    agent.created_at_ms,
                ],
            )?;
            read_agent(tx, &agent.agent_id)?.ok_or_else(|| StateError::NotFound(agent.agent_id))
        })
    }

    pub(crate) fn update_agent(
        &mut self,
        agent_id: &str,
        status: &str,
        checkpoint: Option<&str>,
        updated_at_ms: i64,
    ) -> Result<Agent> {
        self.write(|tx| {
            let changed = tx.execute(
                "UPDATE agents SET status = ?2, checkpoint = ?3, updated_at_ms = ?4
                 WHERE agent_id = ?1",
                params![agent_id, status, checkpoint, updated_at_ms],
            )?;
            if changed == 0 {
                return Err(StateError::NotFound(agent_id.to_owned()));
            }
            read_agent(tx, agent_id)?.ok_or_else(|| StateError::NotFound(agent_id.to_owned()))
        })
    }

    pub(crate) fn agents(&self, run_id: &str) -> Result<Vec<Agent>> {
        let mut statement = self.conn.prepare(
            "SELECT agent_id, run_id, role, model, worktree, checkpoint, status,
                    created_at_ms, updated_at_ms
             FROM agents WHERE run_id = ?1 ORDER BY created_at_ms, agent_id",
        )?;
        let rows = statement.query_map([run_id], decode_agent)?;
        collect_rows(rows)
    }

    pub(crate) fn create_task(&mut self, task: NewTask) -> Result<Task> {
        self.write(|tx| {
            insert_task(tx, &task)?;
            read_task(tx, &task.task_id)?.ok_or_else(|| StateError::NotFound(task.task_id))
        })
    }

    pub(crate) fn claim_task(
        &mut self,
        task_id: &str,
        agent_id: &str,
        claimed_at_ms: i64,
    ) -> Result<ClaimOutcome> {
        self.write(|tx| {
            let Some(task) = read_task(tx, task_id)? else {
                return Ok(ClaimOutcome::NotFound);
            };
            if let Some(owner) = task.owner_agent_id {
                return Ok(ClaimOutcome::AlreadyClaimed {
                    owner_agent_id: owner,
                });
            }
            if task.status != TaskStatus::Pending {
                return Ok(ClaimOutcome::NotPending {
                    status: task.status,
                });
            }
            let mut statement = tx.prepare(
                "SELECT d.depends_on_task_id
                 FROM task_dependencies d JOIN tasks t ON t.task_id = d.depends_on_task_id
                 WHERE d.task_id = ?1 AND t.status <> 'done'
                 ORDER BY d.depends_on_task_id",
            )?;
            let pending = statement
                .query_map([task_id], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            drop(statement);
            if !pending.is_empty() {
                return Ok(ClaimOutcome::Blocked {
                    pending_dependencies: pending,
                });
            }
            let changed = tx.execute(
                "UPDATE tasks SET status = 'in_progress', owner_agent_id = ?2,
                        claimed_at_ms = ?3, heartbeat_at_ms = ?3, updated_at_ms = ?3
                 WHERE task_id = ?1 AND status = 'pending' AND owner_agent_id IS NULL",
                params![task_id, agent_id, claimed_at_ms],
            )?;
            if changed != 1 {
                return Err(StateError::Invalid(
                    "task claim changed after its read".into(),
                ));
            }
            Ok(ClaimOutcome::Claimed(Box::new(
                read_task(tx, task_id)?.ok_or_else(|| StateError::NotFound(task_id.to_owned()))?,
            )))
        })
    }

    pub(crate) fn heartbeat_task(
        &mut self,
        task_id: &str,
        agent_id: &str,
        heartbeat_at_ms: i64,
    ) -> Result<bool> {
        self.write(|tx| {
            Ok(tx.execute(
                "UPDATE tasks SET heartbeat_at_ms = ?3, updated_at_ms = ?3
                 WHERE task_id = ?1 AND owner_agent_id = ?2 AND status = 'in_progress'",
                params![task_id, agent_id, heartbeat_at_ms],
            )? == 1)
        })
    }

    pub(crate) fn release_task(
        &mut self,
        task_id: &str,
        agent_id: &str,
        updated_at_ms: i64,
    ) -> Result<bool> {
        self.write(|tx| {
            Ok(tx.execute(
                "UPDATE tasks SET status = 'pending', owner_agent_id = NULL,
                        claimed_at_ms = NULL, heartbeat_at_ms = NULL, updated_at_ms = ?3
                 WHERE task_id = ?1 AND owner_agent_id = ?2 AND status = 'in_progress'",
                params![task_id, agent_id, updated_at_ms],
            )? == 1)
        })
    }

    pub(crate) fn set_task_status(
        &mut self,
        task_id: &str,
        agent_id: &str,
        status: TaskStatus,
        updated_at_ms: i64,
    ) -> Result<Task> {
        self.write(|tx| {
            let ended = status
                .as_str()
                .starts_with("done")
                .then_some(updated_at_ms)
                .or(match status {
                    TaskStatus::Failed | TaskStatus::Cancelled => Some(updated_at_ms),
                    _ => None,
                });
            let changed = tx.execute(
                "UPDATE tasks SET status = ?3, owner_agent_id = NULL,
                        heartbeat_at_ms = NULL, updated_at_ms = ?4, ended_at_ms = ?5
                 WHERE task_id = ?1 AND owner_agent_id = ?2 AND status = 'in_progress'",
                params![task_id, agent_id, status.as_str(), updated_at_ms, ended],
            )?;
            if changed == 0 {
                return Err(StateError::Invalid(format!(
                    "task {task_id} is not in progress and owned by {agent_id}"
                )));
            }
            read_task(tx, task_id)?.ok_or_else(|| StateError::NotFound(task_id.to_owned()))
        })
    }

    pub(crate) fn task(&self, task_id: &str) -> Result<Option<Task>> {
        read_task(&self.conn, task_id)
    }

    pub(crate) fn tasks_for_run(&self, run_id: &str) -> Result<Vec<Task>> {
        self.tasks_where("run_id", run_id)
    }

    pub(crate) fn tasks_for_session(&self, session_id: &str) -> Result<Vec<Task>> {
        self.tasks_where("session_id", session_id)
    }

    fn tasks_where(&self, column: &'static str, value: &str) -> Result<Vec<Task>> {
        let sql =
            format!("SELECT task_id FROM tasks WHERE {column} = ?1 ORDER BY position, task_id");
        let mut statement = self.conn.prepare(&sql)?;
        let ids = statement
            .query_map([value], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(statement);
        ids.into_iter()
            .map(|id| read_task(&self.conn, &id)?.ok_or_else(|| StateError::NotFound(id)))
            .collect()
    }

    pub(crate) fn post_board(&mut self, post: NewBoardPost) -> Result<BoardPost> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO board (run_id, author_agent_id, addressee_agent_id,
                         body, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    post.run_id,
                    post.author_agent_id,
                    post.addressee_agent_id,
                    post.body,
                    post.created_at_ms,
                ],
            )?;
            let sequence = tx.last_insert_rowid();
            read_board_post(tx, sequence)?.ok_or_else(|| {
                StateError::Invalid("committed board sequence cannot be read".into())
            })
        })
    }

    pub(crate) fn board_since(
        &self,
        run_id: &str,
        after_sequence: u64,
        limit: usize,
    ) -> Result<Vec<BoardPost>> {
        if limit == 0 || limit > 1000 {
            return Err(StateError::Invalid(
                "board replay limit must be between 1 and 1000".into(),
            ));
        }
        let mut statement = self.conn.prepare(
            "SELECT sequence, run_id, author_agent_id, addressee_agent_id, body, created_at_ms
             FROM board WHERE run_id = ?1 AND sequence > ?2
             ORDER BY sequence LIMIT ?3",
        )?;
        let rows = statement.query_map(
            params![run_id, as_i64(after_sequence)?, as_i64(limit as u64)?],
            decode_board_post,
        )?;
        collect_rows(rows)
    }

    pub(crate) fn record_usage(&mut self, usage: UsageAttempt) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO usage_attempts (attempt_id, session_id, run_id, agent_id,
                         role, provider, model, accepted, input_tokens, output_tokens,
                         cache_read_tokens, cache_write_tokens, reasoning_tokens,
                         cost_usd_ticks, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(attempt_id) DO NOTHING",
                params![
                    usage.attempt_id,
                    usage.session_id,
                    usage.run_id,
                    usage.agent_id,
                    usage.role,
                    usage.provider,
                    usage.model,
                    usage.accepted,
                    as_i64(usage.input_tokens)?,
                    as_i64(usage.output_tokens)?,
                    as_i64(usage.cache_read_tokens)?,
                    as_i64(usage.cache_write_tokens)?,
                    as_i64(usage.reasoning_tokens)?,
                    usage.cost_usd_ticks,
                    usage.created_at_ms,
                ],
            )?;
            Ok(())
        })
    }

    pub(crate) fn usage_totals(&self, since_ms: Option<i64>) -> Result<UsageTotals> {
        self.conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(accepted), 0),
                        COALESCE(SUM(CASE WHEN accepted = 0 THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(input_tokens), 0), COALESCE(SUM(output_tokens), 0),
                        COALESCE(SUM(cache_read_tokens), 0),
                        COALESCE(SUM(cache_write_tokens), 0),
                        COALESCE(SUM(reasoning_tokens), 0),
                        CASE WHEN COUNT(*) > 0 AND COUNT(cost_usd_ticks) = COUNT(*)
                             THEN SUM(cost_usd_ticks) END
                 FROM usage_attempts WHERE (?1 IS NULL OR created_at_ms >= ?1)",
                [since_ms],
                |row| {
                    Ok(UsageTotals {
                        attempts: nonnegative(row.get::<_, i64>(0)?),
                        accepted_attempts: nonnegative(row.get::<_, i64>(1)?),
                        rejected_attempts: nonnegative(row.get::<_, i64>(2)?),
                        input_tokens: nonnegative(row.get::<_, i64>(3)?),
                        output_tokens: nonnegative(row.get::<_, i64>(4)?),
                        cache_read_tokens: nonnegative(row.get::<_, i64>(5)?),
                        cache_write_tokens: nonnegative(row.get::<_, i64>(6)?),
                        reasoning_tokens: nonnegative(row.get::<_, i64>(7)?),
                        cost_usd_ticks: row.get(8)?,
                    })
                },
            )
            .map_err(Into::into)
    }

    pub(crate) fn recent_usage_attempts(
        &self,
        since_ms: Option<i64>,
        limit: usize,
    ) -> Result<Vec<UsageAttempt>> {
        if limit == 0 || limit > 1000 {
            return Err(StateError::Invalid(
                "usage history limit must be between 1 and 1000".into(),
            ));
        }
        let mut statement = self.conn.prepare(
            "SELECT attempt_id, session_id, run_id, agent_id, role, provider, model, accepted,
                    input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                    reasoning_tokens, cost_usd_ticks, created_at_ms
             FROM usage_attempts WHERE (?1 IS NULL OR created_at_ms >= ?1)
             ORDER BY created_at_ms DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![since_ms, as_i64(limit as u64)?], |row| {
            Ok(UsageAttempt {
                attempt_id: row.get(0)?,
                session_id: row.get(1)?,
                run_id: row.get(2)?,
                agent_id: row.get(3)?,
                role: row.get(4)?,
                provider: row.get(5)?,
                model: row.get(6)?,
                accepted: row.get::<_, i64>(7)? != 0,
                input_tokens: nonnegative(row.get::<_, i64>(8)?),
                output_tokens: nonnegative(row.get::<_, i64>(9)?),
                cache_read_tokens: nonnegative(row.get::<_, i64>(10)?),
                cache_write_tokens: nonnegative(row.get::<_, i64>(11)?),
                reasoning_tokens: nonnegative(row.get::<_, i64>(12)?),
                cost_usd_ticks: row.get(13)?,
                created_at_ms: row.get(14)?,
            })
        })?;
        let mut attempts = collect_rows(rows)?;
        attempts.reverse();
        Ok(attempts)
    }

    pub(crate) fn put_catalog(&mut self, catalog: ModelCatalog) -> Result<()> {
        self.write(|tx| {
            let json = serde_json::to_string(&catalog.catalog)?;
            tx.execute(
                "INSERT INTO model_catalog (provider, fetched_at_ms, catalog_json)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(provider) DO UPDATE SET
                    fetched_at_ms = excluded.fetched_at_ms,
                    catalog_json = excluded.catalog_json
                 WHERE excluded.fetched_at_ms >= model_catalog.fetched_at_ms",
                params![catalog.provider, catalog.fetched_at_ms, json],
            )?;
            Ok(())
        })
    }

    pub(crate) fn catalog(&self, provider: &str) -> Result<Option<ModelCatalog>> {
        self.conn
            .query_row(
                "SELECT provider, fetched_at_ms, catalog_json FROM model_catalog
                 WHERE provider = ?1",
                [provider],
                |row| {
                    let json: String = row.get(2)?;
                    Ok(ModelCatalog {
                        provider: row.get(0)?,
                        fetched_at_ms: row.get(1)?,
                        catalog: decode_json_column(2, &json)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub(crate) fn upsert_session(&mut self, session: SessionMetadata) -> Result<()> {
        self.write(|tx| upsert_session(tx, &session))
    }

    pub(crate) fn session(&self, session_id: &str) -> Result<Option<SessionMetadata>> {
        read_session(&self.conn, session_id)
    }

    pub(crate) fn sessions(&self) -> Result<Vec<SessionMetadata>> {
        let mut statement = self.conn.prepare(
            "SELECT session_id, transcript_path, cwd, title, model, parent_session_id,
                    branch_point, branch_label, created_at_ms, updated_at_ms
             FROM sessions ORDER BY updated_at_ms DESC, session_id",
        )?;
        let rows = statement.query_map([], decode_session)?;
        collect_rows(rows)
    }

    pub(crate) fn put_ledger(&mut self, session_id: &str, ledger: SessionLedger) -> Result<()> {
        self.write(|tx| put_ledger(tx, session_id, &ledger))
    }

    pub(crate) fn ledger(&self, session_id: &str) -> Result<Option<SessionLedger>> {
        read_ledger(&self.conn, session_id)
    }

    pub(crate) fn put_shared_ledger(
        &mut self,
        session_id: &str,
        ledger: SessionLedger,
    ) -> Result<()> {
        self.write(|tx| {
            let root = root_session_id(tx, session_id)?;
            put_ledger(tx, &root, &ledger)
        })
    }

    pub(crate) fn shared_ledger(&self, session_id: &str) -> Result<Option<SessionLedger>> {
        let root = root_session_id(&self.conn, session_id)?;
        read_ledger(&self.conn, &root)
    }

    pub(crate) fn put_branch_summary(&mut self, summary: BranchSummary) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO session_branch_summaries (session_id, summary, model, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(session_id) DO UPDATE SET summary = excluded.summary,
                    model = excluded.model, updated_at_ms = excluded.updated_at_ms",
                params![
                    summary.session_id,
                    summary.summary,
                    summary.model,
                    summary.updated_at_ms
                ],
            )?;
            Ok(())
        })
    }

    pub(crate) fn set_active_branch(&mut self, session_id: &str) -> Result<SessionTree> {
        self.write(|tx| {
            let root = root_session_id(tx, session_id)?;
            tx.execute(
                "INSERT INTO session_tree_active (root_session_id, active_session_id)
                 VALUES (?1, ?2)
                 ON CONFLICT(root_session_id) DO UPDATE SET active_session_id = excluded.active_session_id",
                params![root, session_id],
            )?;
            read_tree(tx, &root)
        })
    }

    pub(crate) fn tree(&self, session_id: &str) -> Result<SessionTree> {
        let root = root_session_id(&self.conn, session_id)?;
        read_tree(&self.conn, &root)
    }
}

fn root_session_id(conn: &Connection, session_id: &str) -> Result<String> {
    conn.query_row(
        "WITH RECURSIVE ancestors(session_id, parent_session_id) AS (
             SELECT session_id, parent_session_id FROM sessions WHERE session_id = ?1
             UNION ALL
             SELECT s.session_id, s.parent_session_id FROM sessions s
             JOIN ancestors a ON s.session_id = a.parent_session_id
         )
         SELECT session_id FROM ancestors WHERE parent_session_id IS NULL
         ORDER BY session_id LIMIT 1",
        [session_id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| StateError::NotFound(session_id.to_owned()))
}

fn read_tree(conn: &Connection, root: &str) -> Result<SessionTree> {
    let mut statement = conn.prepare(
        "WITH RECURSIVE descendants(session_id) AS (
             SELECT ?1
             UNION
             SELECT s.session_id FROM sessions s
             JOIN descendants d ON s.parent_session_id = d.session_id
         )
         SELECT s.session_id, s.transcript_path, s.cwd, s.title, s.model,
                s.parent_session_id, s.branch_point, s.branch_label, s.created_at_ms, s.updated_at_ms
         FROM sessions s JOIN descendants d ON s.session_id = d.session_id
         ORDER BY s.created_at_ms, s.session_id",
    )?;
    let branches = statement
        .query_map([root], decode_session)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(statement);
    let mut statement = conn.prepare(
        "WITH RECURSIVE descendants(session_id) AS (
             SELECT ?1
             UNION
             SELECT s.session_id FROM sessions s
             JOIN descendants d ON s.parent_session_id = d.session_id
         )
         SELECT b.session_id, b.summary, b.model, b.updated_at_ms
         FROM session_branch_summaries b JOIN descendants d ON b.session_id = d.session_id
         ORDER BY b.updated_at_ms, b.session_id",
    )?;
    let summaries = statement
        .query_map([root], |row| {
            Ok(BranchSummary {
                session_id: row.get(0)?,
                summary: row.get(1)?,
                model: row.get(2)?,
                updated_at_ms: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let active_session_id = conn
        .query_row(
            "SELECT active_session_id FROM session_tree_active WHERE root_session_id = ?1",
            [root],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_else(|| root.to_owned());
    Ok(SessionTree {
        root_session_id: root.to_owned(),
        active_session_id,
        branches,
        summaries,
    })
}

pub(crate) fn insert_task(tx: &Transaction<'_>, task: &NewTask) -> Result<()> {
    tx.execute(
        "INSERT INTO tasks (task_id, run_id, session_id, parent_task_id, title,
                 description, position, created_at_ms, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
         ON CONFLICT(task_id) DO NOTHING",
        params![
            task.task_id,
            task.run_id,
            task.session_id,
            task.parent_task_id,
            task.title,
            task.description,
            task.position,
            task.created_at_ms,
        ],
    )?;
    for dependency in &task.depends_on {
        tx.execute(
            "INSERT OR IGNORE INTO task_dependencies (task_id, depends_on_task_id)
             VALUES (?1, ?2)",
            params![task.task_id, dependency],
        )?;
    }
    Ok(())
}

pub(crate) fn upsert_session(tx: &Transaction<'_>, session: &SessionMetadata) -> Result<()> {
    tx.execute(
        "INSERT INTO sessions (session_id, transcript_path, cwd, title, model,
                 parent_session_id, branch_point, branch_label, created_at_ms, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(session_id) DO UPDATE SET transcript_path = excluded.transcript_path,
            cwd = excluded.cwd, title = excluded.title, model = excluded.model,
            parent_session_id = COALESCE(excluded.parent_session_id, sessions.parent_session_id),
            branch_point = COALESCE(excluded.branch_point, sessions.branch_point),
            branch_label = COALESCE(excluded.branch_label, sessions.branch_label),
            updated_at_ms = excluded.updated_at_ms",
        params![
            session.session_id,
            session.transcript_path,
            session.cwd,
            session.title,
            session.model,
            session.parent_session_id,
            session.branch_point,
            session.branch_label,
            session.created_at_ms,
            session.updated_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn put_ledger(
    tx: &Transaction<'_>,
    session_id: &str,
    ledger: &SessionLedger,
) -> Result<()> {
    tx.execute(
        "INSERT INTO session_ledger (session_id, objective, decisions_json, files_json,
                 open_tasks_json, facts_json, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(session_id) DO UPDATE SET objective = excluded.objective,
            decisions_json = excluded.decisions_json, files_json = excluded.files_json,
            open_tasks_json = excluded.open_tasks_json, facts_json = excluded.facts_json,
            updated_at_ms = excluded.updated_at_ms",
        params![
            session_id,
            ledger.objective,
            serde_json::to_string(&ledger.decisions)?,
            serde_json::to_string(&ledger.files_touched)?,
            serde_json::to_string(&ledger.open_tasks)?,
            serde_json::to_string(&ledger.verified_facts)?,
            ledger.updated_at_ms,
        ],
    )?;
    Ok(())
}

fn read_run(conn: &Connection, run_id: &str) -> Result<Option<Run>> {
    conn.query_row(
        "SELECT run_id, kind, session_id, profile_json, status, agent_budget,
                token_budget, agents_used, tokens_used, failure_reason,
                created_at_ms, updated_at_ms, ended_at_ms
         FROM runs WHERE run_id = ?1",
        [run_id],
        decode_run,
    )
    .optional()
    .map_err(Into::into)
}

fn decode_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    let profile: String = row.get(3)?;
    Ok(Run {
        run_id: row.get(0)?,
        kind: RunKind::from_stored(&row.get::<_, String>(1)?),
        session_id: row.get(2)?,
        profile: decode_json_column(3, &profile)?,
        status: RunStatus::from_stored(&row.get::<_, String>(4)?),
        agent_budget: row.get::<_, Option<i64>>(5)?.map(nonnegative),
        token_budget: row.get::<_, Option<i64>>(6)?.map(nonnegative),
        agents_used: nonnegative(row.get::<_, i64>(7)?),
        tokens_used: nonnegative(row.get::<_, i64>(8)?),
        failure_reason: row.get(9)?,
        created_at_ms: row.get(10)?,
        updated_at_ms: row.get(11)?,
        ended_at_ms: row.get(12)?,
    })
}

fn read_agent(conn: &Connection, agent_id: &str) -> Result<Option<Agent>> {
    conn.query_row(
        "SELECT agent_id, run_id, role, model, worktree, checkpoint, status,
                created_at_ms, updated_at_ms FROM agents WHERE agent_id = ?1",
        [agent_id],
        decode_agent,
    )
    .optional()
    .map_err(Into::into)
}

fn decode_agent(row: &rusqlite::Row<'_>) -> rusqlite::Result<Agent> {
    Ok(Agent {
        agent_id: row.get(0)?,
        run_id: row.get(1)?,
        role: row.get(2)?,
        model: row.get(3)?,
        worktree: row.get(4)?,
        checkpoint: row.get(5)?,
        status: row.get(6)?,
        created_at_ms: row.get(7)?,
        updated_at_ms: row.get(8)?,
    })
}

fn read_task(conn: &Connection, task_id: &str) -> Result<Option<Task>> {
    let Some(mut task) = conn
        .query_row(
            "SELECT task_id, run_id, session_id, parent_task_id, title, description,
                    status, position, owner_agent_id, claimed_at_ms, heartbeat_at_ms,
                    created_at_ms, updated_at_ms, ended_at_ms
             FROM tasks WHERE task_id = ?1",
            [task_id],
            |row| {
                Ok(Task {
                    task_id: row.get(0)?,
                    run_id: row.get(1)?,
                    session_id: row.get(2)?,
                    parent_task_id: row.get(3)?,
                    title: row.get(4)?,
                    description: row.get(5)?,
                    status: TaskStatus::from_stored(&row.get::<_, String>(6)?),
                    position: row.get(7)?,
                    owner_agent_id: row.get(8)?,
                    claimed_at_ms: row.get(9)?,
                    heartbeat_at_ms: row.get(10)?,
                    depends_on: Vec::new(),
                    created_at_ms: row.get(11)?,
                    updated_at_ms: row.get(12)?,
                    ended_at_ms: row.get(13)?,
                })
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    let mut statement = conn.prepare(
        "SELECT depends_on_task_id FROM task_dependencies
         WHERE task_id = ?1 ORDER BY depends_on_task_id",
    )?;
    task.depends_on = statement
        .query_map([task_id], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(task))
}

fn read_board_post(conn: &Connection, sequence: i64) -> Result<Option<BoardPost>> {
    conn.query_row(
        "SELECT sequence, run_id, author_agent_id, addressee_agent_id, body, created_at_ms
         FROM board WHERE sequence = ?1",
        [sequence],
        decode_board_post,
    )
    .optional()
    .map_err(Into::into)
}

fn decode_board_post(row: &rusqlite::Row<'_>) -> rusqlite::Result<BoardPost> {
    Ok(BoardPost {
        sequence: nonnegative(row.get(0)?),
        run_id: row.get(1)?,
        author_agent_id: row.get(2)?,
        addressee_agent_id: row.get(3)?,
        body: row.get(4)?,
        created_at_ms: row.get(5)?,
    })
}

fn read_session(conn: &Connection, session_id: &str) -> Result<Option<SessionMetadata>> {
    conn.query_row(
        "SELECT session_id, transcript_path, cwd, title, model, parent_session_id,
                branch_point, branch_label, created_at_ms, updated_at_ms
         FROM sessions WHERE session_id = ?1",
        [session_id],
        decode_session,
    )
    .optional()
    .map_err(Into::into)
}

fn decode_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionMetadata> {
    Ok(SessionMetadata {
        session_id: row.get(0)?,
        transcript_path: row.get(1)?,
        cwd: row.get(2)?,
        title: row.get(3)?,
        model: row.get(4)?,
        parent_session_id: row.get(5)?,
        branch_point: row.get(6)?,
        branch_label: row.get(7)?,
        created_at_ms: row.get(8)?,
        updated_at_ms: row.get(9)?,
    })
}

fn read_ledger(conn: &Connection, session_id: &str) -> Result<Option<SessionLedger>> {
    conn.query_row(
        "SELECT objective, decisions_json, files_json, open_tasks_json, facts_json, updated_at_ms
         FROM session_ledger WHERE session_id = ?1",
        [session_id],
        |row| {
            let decisions: String = row.get(1)?;
            let files: String = row.get(2)?;
            let open_tasks: String = row.get(3)?;
            let facts: String = row.get(4)?;
            Ok(SessionLedger {
                objective: row.get(0)?,
                decisions: decode_json_column(1, &decisions)?,
                files_touched: decode_json_column(2, &files)?,
                open_tasks: decode_json_column(3, &open_tasks)?,
                verified_facts: decode_json_column(4, &facts)?,
                updated_at_ms: row.get(5)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

fn decode_json_column<T: serde::de::DeserializeOwned>(
    index: usize,
    value: &str,
) -> rusqlite::Result<T> {
    serde_json::from_str(value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn collect_rows<T>(
    rows: rusqlite::MappedRows<'_, impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>>,
) -> Result<Vec<T>> {
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn as_i64(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(|_| StateError::Invalid("integer exceeds SQLite range".into()))
}

fn optional_i64(value: Option<u64>) -> Result<Option<i64>> {
    value.map(as_i64).transpose()
}

fn nonnegative(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}
