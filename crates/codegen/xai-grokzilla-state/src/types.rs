use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunKind {
    Workflow,
    Swarm,
    Goal,
}

impl RunKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Workflow => "workflow",
            Self::Swarm => "swarm",
            Self::Goal => "goal",
        }
    }

    pub(crate) fn from_stored(value: &str) -> Self {
        match value {
            "swarm" => Self::Swarm,
            "goal" => Self::Goal,
            _ => Self::Workflow,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Paused,
    Complete,
    Failed,
    Cancelled,
}

impl RunStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Complete => "complete",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub(crate) fn from_stored(value: &str) -> Self {
        match value {
            "complete" | "completed" => Self::Complete,
            "failed" | "interrupted" => Self::Failed,
            "cancelled" | "canceled" => Self::Cancelled,
            "paused" | "user_paused" | "back_off_paused" | "no_progress_paused"
            | "infra_paused" | "blocked" | "budget_limited" => Self::Paused,
            _ => Self::Running,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Complete | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRun {
    pub run_id: String,
    pub kind: RunKind,
    pub session_id: Option<String>,
    pub profile: serde_json::Value,
    pub status: RunStatus,
    pub agent_budget: Option<u64>,
    pub token_budget: Option<u64>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub run_id: String,
    pub kind: RunKind,
    pub session_id: Option<String>,
    pub profile: serde_json::Value,
    pub status: RunStatus,
    pub agent_budget: Option<u64>,
    pub token_budget: Option<u64>,
    pub agents_used: u64,
    pub tokens_used: u64,
    pub failure_reason: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub ended_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunUpdate {
    pub status: RunStatus,
    pub agents_used: u64,
    pub tokens_used: u64,
    pub failure_reason: Option<String>,
    pub updated_at_ms: i64,
    pub ended_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAgent {
    pub agent_id: String,
    pub run_id: String,
    pub role: String,
    pub model: Option<String>,
    pub worktree: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub agent_id: String,
    pub run_id: String,
    pub role: String,
    pub model: Option<String>,
    pub worktree: Option<String>,
    pub checkpoint: Option<String>,
    pub status: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    InProgress,
    Done,
    Failed,
    Cancelled,
}

impl TaskStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub(crate) fn from_stored(value: &str) -> Self {
        match value {
            "in_progress" => Self::InProgress,
            "done" => Self::Done,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTask {
    pub task_id: String,
    pub run_id: Option<String>,
    pub session_id: Option<String>,
    pub parent_task_id: Option<String>,
    pub title: String,
    pub description: String,
    pub position: i64,
    pub depends_on: Vec<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub task_id: String,
    pub run_id: Option<String>,
    pub session_id: Option<String>,
    pub parent_task_id: Option<String>,
    pub title: String,
    pub description: String,
    pub status: TaskStatus,
    pub position: i64,
    pub owner_agent_id: Option<String>,
    pub claimed_at_ms: Option<i64>,
    pub heartbeat_at_ms: Option<i64>,
    pub depends_on: Vec<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub ended_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimOutcome {
    Claimed(Box<Task>),
    NotFound,
    Blocked { pending_dependencies: Vec<String> },
    AlreadyClaimed { owner_agent_id: String },
    NotPending { status: TaskStatus },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBoardPost {
    pub run_id: String,
    pub author_agent_id: String,
    pub addressee_agent_id: Option<String>,
    pub body: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardPost {
    pub sequence: u64,
    pub run_id: String,
    pub author_agent_id: String,
    pub addressee_agent_id: Option<String>,
    pub body: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageAttempt {
    pub attempt_id: String,
    pub session_id: Option<String>,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
    /// Resolved model role (`primary`, `compaction`, `verifier`, and so on).
    pub role: String,
    pub provider: String,
    pub model: String,
    pub accepted: bool,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    pub cost_usd_ticks: Option<i64>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageTotals {
    pub attempts: u64,
    pub accepted_attempts: u64,
    pub rejected_attempts: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    pub cost_usd_ticks: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCatalog {
    pub provider: String,
    pub fetched_at_ms: i64,
    pub catalog: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMetadata {
    pub session_id: String,
    pub transcript_path: Option<String>,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub model: Option<String>,
    pub parent_session_id: Option<String>,
    pub branch_point: Option<String>,
    pub branch_label: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchSummary {
    pub session_id: String,
    pub summary: String,
    pub model: String,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionTree {
    pub root_session_id: String,
    pub active_session_id: String,
    pub branches: Vec<SessionMetadata>,
    pub summaries: Vec<BranchSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionLedger {
    pub objective: String,
    pub decisions: Vec<String>,
    pub files_touched: Vec<String>,
    pub open_tasks: Vec<String>,
    pub verified_facts: Vec<String>,
    pub updated_at_ms: i64,
}
