use rusqlite::TransactionBehavior;

use crate::{Result, StateError};

pub const USER_VERSION: u32 = 4;

const V1: &str = "
CREATE TABLE sessions (
    session_id        TEXT PRIMARY KEY,
    transcript_path   TEXT,
    cwd               TEXT,
    title             TEXT,
    model             TEXT,
    parent_session_id TEXT,
    branch_point      TEXT,
    branch_label      TEXT,
    created_at_ms     INTEGER NOT NULL,
    updated_at_ms     INTEGER NOT NULL
) STRICT;
";

const V2: &str = "
CREATE TABLE runs (
    run_id          TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    session_id      TEXT,
    profile_json    TEXT NOT NULL,
    status          TEXT NOT NULL,
    agent_budget    INTEGER,
    token_budget    INTEGER,
    agents_used     INTEGER NOT NULL DEFAULT 0,
    tokens_used     INTEGER NOT NULL DEFAULT 0,
    failure_reason  TEXT,
    created_at_ms   INTEGER NOT NULL,
    updated_at_ms   INTEGER NOT NULL,
    ended_at_ms     INTEGER
) STRICT;

CREATE TABLE agents (
    agent_id      TEXT PRIMARY KEY,
    run_id        TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
    role          TEXT NOT NULL,
    model         TEXT,
    worktree      TEXT,
    checkpoint    TEXT,
    status        TEXT NOT NULL DEFAULT 'running',
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX agents_run ON agents(run_id);

CREATE TABLE tasks (
    task_id         TEXT PRIMARY KEY,
    run_id          TEXT REFERENCES runs(run_id) ON DELETE CASCADE,
    session_id      TEXT,
    parent_task_id  TEXT REFERENCES tasks(task_id) ON DELETE CASCADE,
    title           TEXT NOT NULL,
    description     TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'pending',
    position        INTEGER NOT NULL DEFAULT 0,
    owner_agent_id  TEXT,
    claimed_at_ms   INTEGER,
    heartbeat_at_ms INTEGER,
    created_at_ms   INTEGER NOT NULL,
    updated_at_ms   INTEGER NOT NULL,
    ended_at_ms     INTEGER
) STRICT;
CREATE INDEX tasks_run_order ON tasks(run_id, position, task_id);
CREATE INDEX tasks_session_order ON tasks(session_id, position, task_id);
CREATE INDEX tasks_owner ON tasks(owner_agent_id);

CREATE TABLE task_dependencies (
    task_id          TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE CASCADE,
    depends_on_task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE RESTRICT,
    PRIMARY KEY (task_id, depends_on_task_id),
    CHECK (task_id <> depends_on_task_id)
) STRICT;
CREATE INDEX task_dependencies_blocker ON task_dependencies(depends_on_task_id);

CREATE TABLE board (
    sequence           INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id             TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
    author_agent_id    TEXT NOT NULL,
    addressee_agent_id TEXT,
    body               TEXT NOT NULL,
    created_at_ms      INTEGER NOT NULL
) STRICT;
CREATE INDEX board_run_sequence ON board(run_id, sequence);

CREATE TABLE usage_attempts (
    attempt_id        TEXT PRIMARY KEY,
    session_id        TEXT,
    run_id            TEXT,
    agent_id          TEXT,
    provider          TEXT NOT NULL,
    model             TEXT NOT NULL,
    accepted          INTEGER NOT NULL,
    input_tokens      INTEGER NOT NULL,
    output_tokens     INTEGER NOT NULL,
    cache_read_tokens INTEGER NOT NULL,
    cache_write_tokens INTEGER NOT NULL,
    reasoning_tokens  INTEGER NOT NULL,
    cost_usd_ticks    INTEGER,
    created_at_ms     INTEGER NOT NULL
) STRICT;
CREATE INDEX usage_session_time ON usage_attempts(session_id, created_at_ms);
CREATE INDEX usage_run_agent ON usage_attempts(run_id, agent_id);
CREATE INDEX usage_time ON usage_attempts(created_at_ms);

CREATE TABLE model_catalog (
    provider       TEXT PRIMARY KEY,
    fetched_at_ms  INTEGER NOT NULL,
    catalog_json   TEXT NOT NULL
) STRICT;

CREATE TABLE session_ledger (
    session_id       TEXT PRIMARY KEY REFERENCES sessions(session_id) ON DELETE CASCADE,
    objective        TEXT NOT NULL,
    decisions_json   TEXT NOT NULL,
    files_json       TEXT NOT NULL,
    open_tasks_json  TEXT NOT NULL,
    facts_json       TEXT NOT NULL,
    updated_at_ms    INTEGER NOT NULL
) STRICT;
";

const V3: &str = "
CREATE TABLE session_branch_summaries (
    session_id   TEXT PRIMARY KEY REFERENCES sessions(session_id) ON DELETE CASCADE,
    summary      TEXT NOT NULL,
    model        TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE session_tree_active (
    root_session_id   TEXT PRIMARY KEY REFERENCES sessions(session_id) ON DELETE CASCADE,
    active_session_id TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE
) STRICT;
";

const V4: &str = "
ALTER TABLE usage_attempts ADD COLUMN role TEXT NOT NULL DEFAULT 'primary';
CREATE INDEX usage_role_time ON usage_attempts(role, created_at_ms);
";

pub(crate) fn migrate(conn: &mut rusqlite::Connection) -> Result<()> {
    let found = user_version(conn)?;
    if found > USER_VERSION {
        return Err(StateError::NewerSchema {
            found,
            supported: USER_VERSION,
        });
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut version = user_version(&tx)?;
    if version > USER_VERSION {
        return Err(StateError::NewerSchema {
            found: version,
            supported: USER_VERSION,
        });
    }
    while version < USER_VERSION {
        match version {
            0 => tx.execute_batch(V1)?,
            1 => tx.execute_batch(V2)?,
            2 => tx.execute_batch(V3)?,
            3 => tx.execute_batch(V4)?,
            _ => unreachable!("version was checked against USER_VERSION"),
        }
        version += 1;
        tx.pragma_update(None, "user_version", version)?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn user_version(conn: &rusqlite::Connection) -> Result<u32> {
    let value: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    u32::try_from(value).map_err(|_| StateError::Invalid("negative user_version".into()))
}
