//! Durable Grokzilla operational state. JSONL remains the canonical conversation history.
//!
//! One [`StateWriter`] serializes all mutations on a dedicated blocking thread. [`StateReader`]
//! handles are independent and read-only. Board delivery is commit-then-notify, with sequence
//! replay as the recovery path for missed or lagged notifications.

#![deny(clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

mod error;
pub mod ledger;
mod owner_only;
mod reader;
mod rebuild;
mod schema;
mod startup;
mod store;
mod types;
mod writer;

pub use error::{Result, StateError};
pub use reader::StateReader;
pub use rebuild::{
    INTERRUPTED_SWARM_REASON, RebuildPaths, RebuildReport, RecoveredRun, RecoveredState,
    load_recovery, rebuild, rebuild_from_disk,
};
pub use schema::USER_VERSION;
pub use startup::open_with_recovery;
pub use types::*;
pub use writer::StateWriter;

/// Canonical stage 3 database location beneath a caller-resolved Grok home.
pub fn default_db_path(grok_home: &Path) -> PathBuf {
    grok_home.join("state").join("grokzilla.sqlite")
}

pub async fn open_default(grok_home: &Path) -> Result<StateWriter> {
    StateWriter::open(default_db_path(grok_home)).await
}
