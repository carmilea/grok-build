use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::{Mutex, broadcast, mpsc, oneshot};

use crate::reader::StateReader;
use crate::store::Store;
use crate::types::*;
use crate::{Result, StateError};

type WriteResult = Result<Box<dyn Any + Send>>;
type WriteOperation = Box<dyn FnOnce(&mut Store) -> WriteResult + Send>;

enum Command {
    Write {
        operation: WriteOperation,
        reply: oneshot::Sender<WriteResult>,
    },
    Barrier(oneshot::Sender<()>),
    Shutdown(oneshot::Sender<()>),
}

struct WriterInner {
    tx: mpsc::Sender<Command>,
    path: PathBuf,
    board_events: broadcast::Sender<BoardPost>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// Cloneable async handle to the one blocking thread that owns every write.
/// All operations on all clones pass through one FIFO channel.
#[derive(Clone)]
pub struct StateWriter {
    inner: Arc<WriterInner>,
}

impl std::fmt::Debug for StateWriter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StateWriter")
            .field("path", &self.path())
            .finish_non_exhaustive()
    }
}

impl StateWriter {
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let store = tokio::task::spawn_blocking({
            let path = path.clone();
            move || Store::open(&path)
        })
        .await??;
        let (tx, mut rx) = mpsc::channel(256);
        let (board_events, _) = broadcast::channel(256);
        let worker = std::thread::spawn(move || {
            let mut store = store;
            while let Some(command) = rx.blocking_recv() {
                match command {
                    Command::Write { operation, reply } => {
                        let _ = reply.send(operation(&mut store));
                    }
                    Command::Barrier(reply) => {
                        let _ = reply.send(());
                    }
                    Command::Shutdown(reply) => {
                        let _ = reply.send(());
                        break;
                    }
                }
            }
        });
        Ok(Self {
            inner: Arc::new(WriterInner {
                tx,
                path,
                board_events,
                worker: Mutex::new(Some(worker)),
            }),
        })
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    pub fn reader(&self) -> StateReader {
        StateReader::new(self.inner.path.clone())
    }

    /// Subscribe to committed posts. Slow consumers must replay by sequence after `Lagged`.
    pub fn subscribe_board(&self) -> broadcast::Receiver<BoardPost> {
        self.inner.board_events.subscribe()
    }

    /// Resolves after every command enqueued before this barrier has been processed.
    /// A failed earlier command does not make the barrier fail; its own caller receives that error.
    pub async fn barrier(&self) -> Result<()> {
        let (reply, response) = oneshot::channel();
        self.inner
            .tx
            .send(Command::Barrier(reply))
            .await
            .map_err(|_| StateError::WriterClosed)?;
        response.await.map_err(|_| StateError::WriterClosed)
    }

    /// Flush preceding commands and stop the writer. Readers remain usable.
    pub async fn shutdown(&self) -> Result<()> {
        let mut worker = self.inner.worker.lock().await;
        if let Some(worker) = worker.take() {
            let (reply, response) = oneshot::channel();
            self.inner
                .tx
                .send(Command::Shutdown(reply))
                .await
                .map_err(|_| StateError::WriterClosed)?;
            response.await.map_err(|_| StateError::WriterClosed)?;
            tokio::task::spawn_blocking(move || {
                worker
                    .join()
                    .map_err(|_| StateError::Invalid("writer thread panicked".into()))
            })
            .await??;
        }
        Ok(())
    }

    async fn write<T, F>(&self, operation: F) -> Result<T>
    where
        T: Any + Send,
        F: FnOnce(&mut Store) -> Result<T> + Send + 'static,
    {
        let (reply, response) = oneshot::channel();
        let operation = Box::new(move |store: &mut Store| {
            operation(store).map(|value| Box::new(value) as Box<dyn Any + Send>)
        });
        self.inner
            .tx
            .send(Command::Write { operation, reply })
            .await
            .map_err(|_| StateError::WriterClosed)?;
        response
            .await
            .map_err(|_| StateError::WriterClosed)?
            .and_then(|value| {
                value
                    .downcast::<T>()
                    .map(|value| *value)
                    .map_err(|_| StateError::Invalid("writer response type mismatch".into()))
            })
    }

    pub async fn create_run(&self, run: NewRun) -> Result<Run> {
        self.write(move |store| store.create_run(run)).await
    }

    pub async fn fail_interrupted_swarms(&self, ended_at_ms: i64) -> Result<Vec<String>> {
        self.write(move |store| store.fail_interrupted_swarms(ended_at_ms))
            .await
    }

    pub async fn update_run(&self, run_id: impl Into<String>, update: RunUpdate) -> Result<Run> {
        let run_id = run_id.into();
        self.write(move |store| store.update_run(&run_id, update))
            .await
    }

    pub async fn create_agent(&self, agent: NewAgent) -> Result<Agent> {
        self.write(move |store| store.create_agent(agent)).await
    }

    pub async fn update_agent(
        &self,
        agent_id: impl Into<String>,
        status: impl Into<String>,
        checkpoint: Option<String>,
        updated_at_ms: i64,
    ) -> Result<Agent> {
        let agent_id = agent_id.into();
        let status = status.into();
        self.write(move |store| {
            store.update_agent(&agent_id, &status, checkpoint.as_deref(), updated_at_ms)
        })
        .await
    }

    pub async fn create_task(&self, task: NewTask) -> Result<Task> {
        self.write(move |store| store.create_task(task)).await
    }

    pub async fn claim_task(
        &self,
        task_id: impl Into<String>,
        agent_id: impl Into<String>,
        claimed_at_ms: i64,
    ) -> Result<ClaimOutcome> {
        let task_id = task_id.into();
        let agent_id = agent_id.into();
        self.write(move |store| store.claim_task(&task_id, &agent_id, claimed_at_ms))
            .await
    }

    pub async fn heartbeat_task(
        &self,
        task_id: impl Into<String>,
        agent_id: impl Into<String>,
        heartbeat_at_ms: i64,
    ) -> Result<bool> {
        let task_id = task_id.into();
        let agent_id = agent_id.into();
        self.write(move |store| store.heartbeat_task(&task_id, &agent_id, heartbeat_at_ms))
            .await
    }

    pub async fn release_task(
        &self,
        task_id: impl Into<String>,
        agent_id: impl Into<String>,
        updated_at_ms: i64,
    ) -> Result<bool> {
        let task_id = task_id.into();
        let agent_id = agent_id.into();
        self.write(move |store| store.release_task(&task_id, &agent_id, updated_at_ms))
            .await
    }

    pub async fn set_task_status(
        &self,
        task_id: impl Into<String>,
        agent_id: impl Into<String>,
        status: TaskStatus,
        updated_at_ms: i64,
    ) -> Result<Task> {
        let task_id = task_id.into();
        let agent_id = agent_id.into();
        self.write(move |store| store.set_task_status(&task_id, &agent_id, status, updated_at_ms))
            .await
    }

    /// Inserts and commits before publishing to subscribers. A failed commit never notifies.
    pub async fn post_board(&self, post: NewBoardPost) -> Result<BoardPost> {
        let committed = self.write(move |store| store.post_board(post)).await?;
        let _ = self.inner.board_events.send(committed.clone());
        Ok(committed)
    }

    /// Idempotent by `attempt_id`; rejected attempts use `accepted = false`.
    pub async fn record_usage(&self, usage: UsageAttempt) -> Result<()> {
        self.write(move |store| store.record_usage(usage)).await
    }

    pub async fn put_catalog(&self, catalog: ModelCatalog) -> Result<()> {
        self.write(move |store| store.put_catalog(catalog)).await
    }

    pub async fn upsert_session(&self, session: SessionMetadata) -> Result<()> {
        self.write(move |store| store.upsert_session(session)).await
    }

    pub async fn put_ledger(
        &self,
        session_id: impl Into<String>,
        ledger: SessionLedger,
    ) -> Result<()> {
        let session_id = session_id.into();
        self.write(move |store| store.put_ledger(&session_id, ledger))
            .await
    }

    pub async fn put_shared_ledger(
        &self,
        branch_session_id: impl Into<String>,
        ledger: SessionLedger,
    ) -> Result<()> {
        let branch_session_id = branch_session_id.into();
        self.write(move |store| store.put_shared_ledger(&branch_session_id, ledger))
            .await
    }

    pub async fn put_branch_summary(&self, summary: BranchSummary) -> Result<()> {
        self.write(move |store| store.put_branch_summary(summary))
            .await
    }

    pub async fn set_active_branch(&self, session_id: impl Into<String>) -> Result<SessionTree> {
        let session_id = session_id.into();
        self.write(move |store| store.set_active_branch(&session_id))
            .await
    }
}
