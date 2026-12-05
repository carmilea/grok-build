use std::path::{Path, PathBuf};

use xai_sqlite_journal::JournalMode;

use crate::owner_only::create_parent;
use crate::rebuild::RebuildPaths;
use crate::{Result, StateError, StateWriter, load_recovery, rebuild};

/// Open a healthy database, or preserve a corrupt file and rebuild derived state from disk.
pub async fn open_with_recovery(
    db_path: impl AsRef<Path>,
    paths: RebuildPaths,
) -> Result<StateWriter> {
    let path = db_path.as_ref().to_path_buf();
    let effective = JournalMode::for_db_path(&path).effective_db_path(&path);
    if effective.exists() {
        match StateWriter::open(&path).await {
            Ok(writer) => {
                writer
                    .fail_interrupted_swarms(chrono::Utc::now().timestamp_millis())
                    .await?;
                return Ok(writer);
            }
            Err(StateError::Unusable(_)) => {}
            Err(error) => return Err(error),
        }
    }

    let recovered = tokio::task::spawn_blocking({
        let paths = paths.clone();
        move || load_recovery(&paths)
    })
    .await??;
    quarantine_corrupt(&path)?;
    rebuild(&path, recovered).await?;
    StateWriter::open(path).await
}

fn quarantine_corrupt(path: &Path) -> Result<()> {
    let effective = JournalMode::for_db_path(path).effective_db_path(path);
    if !effective.exists() {
        return Ok(());
    }
    create_parent(path)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let name = effective
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let parent = effective.parent().unwrap_or_else(|| Path::new("."));
    let mut sequence = 0u32;
    let backup_dir = loop {
        let suffix = if sequence == 0 {
            String::new()
        } else {
            format!("-{sequence}")
        };
        let candidate = parent.join(format!(
            "{name}.corrupt-{stamp}-{}{suffix}",
            std::process::id()
        ));
        if !candidate.exists() {
            break candidate;
        }
        sequence += 1;
    };
    std::fs::create_dir(&backup_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&backup_dir)?.permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(&backup_dir, permissions)?;
    }
    for source in [
        effective.clone(),
        sidecar(&effective, "-wal"),
        sidecar(&effective, "-shm"),
        sidecar(&effective, "-journal"),
    ] {
        if !source.exists() {
            continue;
        }
        let file_name = source
            .file_name()
            .ok_or_else(|| StateError::Invalid("corrupt database has no filename".into()))?;
        std::fs::rename(&source, backup_dir.join(file_name))?;
    }
    tracing::warn!(backup = %backup_dir.display(), "preserved corrupt Grokzilla state database");
    Ok(())
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}
