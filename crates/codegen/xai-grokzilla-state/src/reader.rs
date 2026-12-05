use std::path::{Path, PathBuf};

use crate::Result;
use crate::store::Store;
use crate::types::*;

/// Independent read-only access. Every operation uses its own SQLite connection,
/// so a slow reader cannot pin another reader's snapshot or write through this handle.
#[derive(Debug, Clone)]
pub struct StateReader {
    path: PathBuf,
}

impl StateReader {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        let reader = Self::new(path.as_ref().to_path_buf());
        reader.read(|_| Ok(())).await?;
        Ok(reader)
    }

    /// Synchronous read-only open for UI snapshot assembly outside a Tokio worker.
    pub fn open_blocking(path: impl AsRef<Path>) -> Result<Self> {
        let reader = Self::new(path.as_ref().to_path_buf());
        Store::open_readonly(&reader.path)?;
        Ok(reader)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    async fn read<T, F>(&self, operation: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Store) -> Result<T> + Send + 'static,
    {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let store = Store::open_readonly(&path)?;
            operation(&store)
        })
        .await?
    }

    pub async fn effective_path(&self) -> Result<PathBuf> {
        self.read(|store| Ok(store.effective_path().to_path_buf()))
            .await
    }

    pub async fn run(&self, run_id: impl Into<String>) -> Result<Option<Run>> {
        let run_id = run_id.into();
        self.read(move |store| store.run(&run_id)).await
    }

    pub async fn runs(&self) -> Result<Vec<Run>> {
        self.read(|store| store.runs()).await
    }

    pub async fn agents(&self, run_id: impl Into<String>) -> Result<Vec<Agent>> {
        let run_id = run_id.into();
        self.read(move |store| store.agents(&run_id)).await
    }

    pub async fn task(&self, task_id: impl Into<String>) -> Result<Option<Task>> {
        let task_id = task_id.into();
        self.read(move |store| store.task(&task_id)).await
    }

    pub async fn tasks_for_run(&self, run_id: impl Into<String>) -> Result<Vec<Task>> {
        let run_id = run_id.into();
        self.read(move |store| store.tasks_for_run(&run_id)).await
    }

    pub async fn tasks_for_session(&self, session_id: impl Into<String>) -> Result<Vec<Task>> {
        let session_id = session_id.into();
        self.read(move |store| store.tasks_for_session(&session_id))
            .await
    }

    /// Replay committed messages strictly after `after_sequence`, ordered globally by sequence.
    pub async fn board_since(
        &self,
        run_id: impl Into<String>,
        after_sequence: u64,
        limit: usize,
    ) -> Result<Vec<BoardPost>> {
        let run_id = run_id.into();
        self.read(move |store| store.board_since(&run_id, after_sequence, limit))
            .await
    }

    pub async fn usage_totals(&self, since_ms: Option<i64>) -> Result<UsageTotals> {
        self.read(move |store| store.usage_totals(since_ms)).await
    }

    /// Read aggregate usage without spawning work; intended for one-shot UI snapshots.
    pub fn usage_totals_blocking(&self, since_ms: Option<i64>) -> Result<UsageTotals> {
        Store::open_readonly(&self.path)?.usage_totals(since_ms)
    }

    /// Recent attempts in chronological order for meters and sparklines.
    pub fn recent_usage_blocking(
        &self,
        since_ms: Option<i64>,
        limit: usize,
    ) -> Result<Vec<UsageAttempt>> {
        Store::open_readonly(&self.path)?.recent_usage_attempts(since_ms, limit)
    }

    pub async fn catalog(&self, provider: impl Into<String>) -> Result<Option<ModelCatalog>> {
        let provider = provider.into();
        self.read(move |store| store.catalog(&provider)).await
    }

    pub async fn session(&self, session_id: impl Into<String>) -> Result<Option<SessionMetadata>> {
        let session_id = session_id.into();
        self.read(move |store| store.session(&session_id)).await
    }

    pub async fn sessions(&self) -> Result<Vec<SessionMetadata>> {
        self.read(|store| store.sessions()).await
    }

    pub async fn ledger(&self, session_id: impl Into<String>) -> Result<Option<SessionLedger>> {
        let session_id = session_id.into();
        self.read(move |store| store.ledger(&session_id)).await
    }

    pub async fn shared_ledger(
        &self,
        session_id: impl Into<String>,
    ) -> Result<Option<SessionLedger>> {
        let session_id = session_id.into();
        self.read(move |store| store.shared_ledger(&session_id))
            .await
    }

    pub async fn tree(&self, session_id: impl Into<String>) -> Result<SessionTree> {
        let session_id = session_id.into();
        self.read(move |store| store.tree(&session_id)).await
    }
}
