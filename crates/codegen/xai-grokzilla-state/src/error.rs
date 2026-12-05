pub type Result<T> = std::result::Result<T, StateError>;

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("state database is schema v{found}; this build supports v{supported}")]
    NewerSchema { found: u32, supported: u32 },
    #[error("state database is corrupt or unreadable: {0}")]
    Unusable(#[source] rusqlite::Error),
    #[error("state writer is closed")]
    WriterClosed,
    #[error("state background task failed: {0}")]
    Join(#[from] tokio::task::JoinError),
    #[error(
        "state database has existing recovery destinations; rebuild requires an empty database"
    )]
    RebuildNotEmpty,
    #[error("invalid recovery metadata at {path}: {message}")]
    InvalidRecovery { path: String, message: String },
    #[error("record not found: {0}")]
    NotFound(String),
    #[error("invalid state: {0}")]
    Invalid(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub(crate) fn classify_open(error: StateError) -> StateError {
    match error {
        StateError::Sqlite(source @ rusqlite::Error::SqliteFailure(_, _))
            if is_unusable(&source) =>
        {
            StateError::Unusable(source)
        }
        other => other,
    }
}

fn is_unusable(error: &rusqlite::Error) -> bool {
    match error {
        rusqlite::Error::SqliteFailure(failure, message) => {
            matches!(
                failure.code,
                rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
            ) || message.as_deref().is_some_and(|message| {
                let message = message.to_ascii_lowercase();
                message.contains("malformed") || message.contains("not a database")
            })
        }
        _ => false,
    }
}
