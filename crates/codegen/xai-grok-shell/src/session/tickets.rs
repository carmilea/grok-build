use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use xai_grokzilla_state::{ClaimOutcome, NewTask, StateWriter, Task, TaskStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketBackendKind {
    Tk,
    SharedState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub id: String,
    pub title: String,
    pub position: String,
    pub status: String,
}

#[derive(Debug)]
enum TicketBackend {
    Tk { cwd: PathBuf, binary: PathBuf },
    State { writer: StateWriter, scope: String },
}

#[derive(Debug)]
pub struct TicketService {
    backend: TicketBackend,
}

#[derive(Debug, thiserror::Error)]
pub enum TicketError {
    #[error("ticket command failed: {0}")]
    Command(String),
    #[error("ticket queue is blocked: {0}")]
    Blocked(String),
    #[error("ticket state error: {0}")]
    State(#[from] xai_grokzilla_state::StateError),
    #[error("ticket title cannot be empty")]
    EmptyTitle,
    #[error("ticket `{0}` is not ready to start")]
    NotStartable(String),
    #[error("ticket `{0}` is not in progress and owned by this queue")]
    NotClosable(String),
}

impl TicketService {
    pub async fn open(cwd: &Path, grok_home: &Path) -> Result<Self, TicketError> {
        if cwd.join(".tickets").is_dir()
            && let Some(binary) = executable_on_path("tk")
        {
            return Ok(Self {
                backend: TicketBackend::Tk {
                    cwd: cwd.to_path_buf(),
                    binary,
                },
            });
        }
        let writer = xai_grokzilla_state::open_default(grok_home).await?;
        let digest = blake3::hash(cwd.to_string_lossy().as_bytes()).to_hex();
        Ok(Self {
            backend: TicketBackend::State {
                writer,
                scope: format!("tickets:{}:{}", cwd.display(), &digest.as_str()[..16]),
            },
        })
    }

    pub fn kind(&self) -> TicketBackendKind {
        match self.backend {
            TicketBackend::Tk { .. } => TicketBackendKind::Tk,
            TicketBackend::State { .. } => TicketBackendKind::SharedState,
        }
    }

    pub async fn add(&self, title: &str, parent: Option<&str>) -> Result<String, TicketError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(TicketError::EmptyTitle);
        }
        match &self.backend {
            TicketBackend::Tk { cwd, binary } => {
                let mut args = vec!["new".to_owned(), title.to_owned()];
                if let Some(parent) = parent {
                    args.extend(["--under".to_owned(), parent.to_owned()]);
                }
                self.run_tk(cwd, binary, &args, None).await
            }
            TicketBackend::State { writer, scope } => {
                let now = now_ms();
                let existing = writer.reader().tasks_for_session(scope.clone()).await?;
                let position = existing
                    .iter()
                    .filter(|task| task.parent_task_id.as_deref() == parent)
                    .map(|task| task.position)
                    .max()
                    .unwrap_or(-1)
                    .saturating_add(1);
                let task = writer
                    .create_task(NewTask {
                        task_id: format!("ticket_{}", uuid::Uuid::now_v7().simple()),
                        run_id: None,
                        session_id: Some(scope.clone()),
                        parent_task_id: parent.map(str::to_owned),
                        title: title.to_owned(),
                        description: String::new(),
                        position,
                        depends_on: Vec::new(),
                        created_at_ms: now,
                    })
                    .await?;
                Ok(task.task_id)
            }
        }
    }

    pub async fn next(&self) -> Result<Option<Ticket>, TicketError> {
        match &self.backend {
            TicketBackend::Tk { cwd, binary } => {
                match self
                    .run_tk(cwd, binary, &["ready".to_owned()], Some(&[0, 1, 2]))
                    .await
                {
                    Ok(output) if output.is_empty() => Ok(None),
                    Ok(output) => Ok(Some(parse_ready(&output))),
                    Err(TicketError::Blocked(message)) => Err(TicketError::Blocked(message)),
                    Err(error) => Err(error),
                }
            }
            TicketBackend::State { writer, scope } => {
                let tasks = writer.reader().tasks_for_session(scope.clone()).await?;
                next_state_ticket(&tasks)
            }
        }
    }

    pub async fn start(&self, id: &str) -> Result<Ticket, TicketError> {
        match &self.backend {
            TicketBackend::Tk { cwd, binary } => {
                self.run_tk(cwd, binary, &["start".to_owned(), id.to_owned()], None)
                    .await?;
                Ok(Ticket {
                    id: id.to_owned(),
                    title: String::new(),
                    position: String::new(),
                    status: "in_progress".to_owned(),
                })
            }
            TicketBackend::State { writer, scope } => {
                let owner = format!("ticket-worker:{scope}");
                match writer.claim_task(id, owner, now_ms()).await? {
                    ClaimOutcome::Claimed(task) => Ok(state_ticket(&task)),
                    ClaimOutcome::AlreadyClaimed { .. } => writer
                        .reader()
                        .task(id)
                        .await?
                        .map(|task| state_ticket(&task))
                        .ok_or_else(|| TicketError::NotStartable(id.to_owned())),
                    ClaimOutcome::Blocked {
                        pending_dependencies,
                    } => Err(TicketError::Blocked(pending_dependencies.join(", "))),
                    _ => Err(TicketError::NotStartable(id.to_owned())),
                }
            }
        }
    }

    pub async fn close(&self, id: &str) -> Result<Ticket, TicketError> {
        match &self.backend {
            TicketBackend::Tk { cwd, binary } => {
                self.run_tk(cwd, binary, &["close".to_owned(), id.to_owned()], None)
                    .await?;
                Ok(Ticket {
                    id: id.to_owned(),
                    title: String::new(),
                    position: String::new(),
                    status: "closed".to_owned(),
                })
            }
            TicketBackend::State { writer, scope } => {
                let owner = format!("ticket-worker:{scope}");
                let children = writer
                    .reader()
                    .tasks_for_session(scope.clone())
                    .await?
                    .into_iter()
                    .filter(|candidate| candidate.parent_task_id.as_deref() == Some(id))
                    .any(|child| !matches!(child.status, TaskStatus::Done | TaskStatus::Cancelled));
                if children {
                    return Err(TicketError::Command(
                        "cannot close a ticket with unfinished children".to_owned(),
                    ));
                }
                let task = writer
                    .set_task_status(id, owner, TaskStatus::Done, now_ms())
                    .await
                    .map_err(|_| TicketError::NotClosable(id.to_owned()))?;
                Ok(state_ticket(&task))
            }
        }
    }

    pub async fn list(&self) -> Result<String, TicketError> {
        match &self.backend {
            TicketBackend::Tk { cwd, binary } => {
                self.run_tk(cwd, binary, &["ls".to_owned(), "--all".to_owned()], None)
                    .await
            }
            TicketBackend::State { writer, scope } => {
                let tasks = writer.reader().tasks_for_session(scope.clone()).await?;
                let mut lines = Vec::new();
                append_task_lines(&tasks, None, 0, &mut lines);
                Ok(if lines.is_empty() {
                    "No tickets.".to_owned()
                } else {
                    lines.join("\n")
                })
            }
        }
    }

    async fn run_tk(
        &self,
        cwd: &Path,
        binary: &Path,
        args: &[String],
        allowed: Option<&[i32]>,
    ) -> Result<String, TicketError> {
        let output = tokio::process::Command::new(binary)
            .args(args)
            .current_dir(cwd)
            .output()
            .await
            .map_err(|error| TicketError::Command(error.to_string()))?;
        let code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let accepted = allowed.map_or(code == 0, |codes| codes.contains(&code));
        if !accepted {
            return Err(TicketError::Command(if stderr.is_empty() {
                stdout
            } else {
                stderr
            }));
        }
        if code == 2 {
            return Err(TicketError::Blocked(if stderr.is_empty() {
                stdout
            } else {
                stderr
            }));
        }
        Ok(stdout)
    }
}

fn executable_on_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|path| path.join(name))
        .find(|path| {
            path.is_file()
                && (cfg!(windows)
                    || std::fs::metadata(path)
                        .map(|metadata| {
                            #[cfg(unix)]
                            {
                                use std::os::unix::fs::PermissionsExt;
                                metadata.permissions().mode() & 0o111 != 0
                            }
                            #[cfg(not(unix))]
                            {
                                metadata.is_file()
                            }
                        })
                        .unwrap_or(false))
        })
}

fn parse_ready(output: &str) -> Ticket {
    let mut parts = output.split_whitespace();
    let id = parts.next().unwrap_or_default().to_owned();
    let position = parts.next().unwrap_or_default().to_owned();
    let title = parts.collect::<Vec<_>>().join(" ");
    Ticket {
        id,
        title,
        position,
        status: "open".to_owned(),
    }
}

fn next_state_ticket(tasks: &[Task]) -> Result<Option<Ticket>, TicketError> {
    let by_id: BTreeMap<_, _> = tasks
        .iter()
        .map(|task| (task.task_id.as_str(), task))
        .collect();
    let mut ordered = Vec::new();
    append_ready_leaves(tasks, None, &mut ordered);
    let selected = ordered
        .iter()
        .copied()
        .find(|task| task.status == TaskStatus::InProgress)
        .or_else(|| {
            ordered
                .iter()
                .copied()
                .find(|task| task.status == TaskStatus::Pending)
        });
    let Some(task) = selected else {
        return Ok(None);
    };
    let blockers: Vec<_> = task
        .depends_on
        .iter()
        .filter(|dependency| {
            by_id
                .get(dependency.as_str())
                .is_some_and(|task| task.status != TaskStatus::Done)
        })
        .cloned()
        .collect();
    if !blockers.is_empty() && task.status != TaskStatus::InProgress {
        return Err(TicketError::Blocked(blockers.join(", ")));
    }
    Ok(Some(state_ticket(task)))
}

fn append_ready_leaves<'a>(tasks: &'a [Task], parent: Option<&str>, output: &mut Vec<&'a Task>) {
    let mut children: Vec<_> = tasks
        .iter()
        .filter(|task| task.parent_task_id.as_deref() == parent)
        .collect();
    children.sort_by(|left, right| {
        left.position
            .cmp(&right.position)
            .then(left.task_id.cmp(&right.task_id))
    });
    for child in children {
        let unfinished = tasks.iter().any(|candidate| {
            candidate.parent_task_id.as_deref() == Some(child.task_id.as_str())
                && !matches!(candidate.status, TaskStatus::Done | TaskStatus::Cancelled)
        });
        if !unfinished {
            output.push(child);
        }
        append_ready_leaves(tasks, Some(&child.task_id), output);
    }
}

fn append_task_lines(tasks: &[Task], parent: Option<&str>, depth: usize, output: &mut Vec<String>) {
    let mut children: Vec<_> = tasks
        .iter()
        .filter(|task| task.parent_task_id.as_deref() == parent)
        .collect();
    children.sort_by(|left, right| {
        left.position
            .cmp(&right.position)
            .then(left.task_id.cmp(&right.task_id))
    });
    for child in children {
        let marker = match child.status {
            TaskStatus::Done => "x",
            TaskStatus::InProgress => "~",
            _ => " ",
        };
        output.push(format!(
            "{}[{}] {} {}",
            "  ".repeat(depth),
            marker,
            child.task_id,
            child.title
        ));
        append_task_lines(tasks, Some(&child.task_id), depth + 1, output);
    }
}

fn state_ticket(task: &Task) -> Ticket {
    Ticket {
        id: task.task_id.clone(),
        title: task.title.clone(),
        position: task.position.to_string(),
        status: match task.status {
            TaskStatus::Pending => "pending",
            TaskStatus::InProgress => "in_progress",
            TaskStatus::Done => "done",
            TaskStatus::Failed => "failed",
            TaskStatus::Cancelled => "cancelled",
        }
        .to_owned(),
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn state_service(root: &Path) -> TicketService {
        TicketService::open(root, &root.join("grok-home"))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn shared_state_uses_ordered_leaves_and_real_status_transitions() {
        let root = tempfile::tempdir().unwrap();
        let service = state_service(root.path()).await;
        let epic = service.add("Epic", None).await.unwrap();
        let first = service.add("First", Some(&epic)).await.unwrap();
        let second = service.add("Second", Some(&epic)).await.unwrap();
        assert_eq!(service.next().await.unwrap().unwrap().id, first);
        service.start(&first).await.unwrap();
        service.close(&first).await.unwrap();
        assert_eq!(service.next().await.unwrap().unwrap().id, second);
        service.start(&second).await.unwrap();
        service.close(&second).await.unwrap();
        assert_eq!(service.next().await.unwrap().unwrap().id, epic);
        service.start(&epic).await.unwrap();
        service.close(&epic).await.unwrap();
        assert!(service.next().await.unwrap().is_none());

        let reopened = state_service(root.path()).await;
        assert!(reopened.list().await.unwrap().contains("Epic"));
    }

    #[cfg(unix)]
    #[tokio::test]
    #[serial_test::serial]
    async fn real_tk_process_is_used_only_with_path_and_tickets_directory() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let log = root.path().join("calls");
        let script = bin.join("tk");
        std::fs::write(&script, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nif [ \"$1\" = ready ]; then printf 'abc 1 Task\\n'; fi\n", log.display())).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let old_path = std::env::var_os("PATH");
        unsafe { std::env::set_var("PATH", &bin) };
        let no_dir = TicketService::open(root.path(), &root.path().join("home"))
            .await
            .unwrap();
        assert_eq!(no_dir.kind(), TicketBackendKind::SharedState);
        std::fs::create_dir(root.path().join(".tickets")).unwrap();
        let service = TicketService::open(root.path(), &root.path().join("home"))
            .await
            .unwrap();
        assert_eq!(service.kind(), TicketBackendKind::Tk);
        assert_eq!(service.next().await.unwrap().unwrap().id, "abc");
        service.start("abc").await.unwrap();
        service.close("abc").await.unwrap();
        if let Some(path) = old_path {
            unsafe { std::env::set_var("PATH", path) }
        } else {
            unsafe { std::env::remove_var("PATH") }
        }
        let calls = std::fs::read_to_string(log).unwrap();
        assert!(calls.contains("ready"));
        assert!(calls.contains("start abc"));
        assert!(calls.contains("close abc"));
    }
}
