use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{DateTime, Utc};
use indexmap::IndexMap;
use xai_grok_cloud_config::remote_settings::{
    CacheResult, ModelsCache, ModelsCacheScope, scope_hash,
};
use xai_grokzilla_state::{
    ModelCatalog, RebuildPaths, SessionMetadata, StateWriter, UsageAttempt, default_db_path,
};

use super::persistence::Summary;
use crate::agent::config::ModelEntry;

type WriterCell = Arc<tokio::sync::OnceCell<StateWriter>>;

fn writer_cells() -> &'static Mutex<HashMap<PathBuf, WriterCell>> {
    static CELLS: OnceLock<Mutex<HashMap<PathBuf, WriterCell>>> = OnceLock::new();
    CELLS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn writer_cell(grok_home: &Path) -> WriterCell {
    let mut cells = writer_cells()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cells.entry(default_db_path(grok_home)).or_default().clone()
}

pub(crate) async fn shared_writer(grok_home: &Path) -> Option<StateWriter> {
    let path = default_db_path(grok_home);
    let paths = recovery_paths(grok_home);
    match writer_cell(grok_home)
        .get_or_try_init(|| xai_grokzilla_state::open_with_recovery(&path, paths))
        .await
    {
        Ok(writer) => Some(writer.clone()),
        Err(error) => {
            tracing::warn!(%error, db = %path.display(), "Grokzilla state is unavailable");
            None
        }
    }
}

pub(crate) async fn record_session(grok_home: &Path, summary: &Summary, transcript: Option<&Path>) {
    let title = summary
        .generated_title
        .clone()
        .or_else(|| (!summary.session_summary.is_empty()).then(|| summary.session_summary.clone()));
    let mut metadata = SessionMetadata {
        session_id: summary.info.id.to_string(),
        transcript_path: transcript.map(|path| path.to_string_lossy().into_owned()),
        cwd: Some(summary.info.cwd.clone()),
        title,
        model: Some(summary.current_model_id.to_string()),
        parent_session_id: summary.parent_session_id.clone(),
        branch_point: summary.fork_parent_prompt_id.clone(),
        branch_label: summary.worktree_label.clone(),
        created_at_ms: summary.created_at.timestamp_millis(),
        updated_at_ms: summary.updated_at.timestamp_millis(),
    };
    if let Some(writer) = shared_writer(grok_home).await {
        if let Ok(Some(existing)) = writer.reader().session(metadata.session_id.clone()).await {
            if metadata.branch_label.is_none() {
                metadata.branch_label = existing.branch_label;
            }
            if metadata.branch_point.is_none() {
                metadata.branch_point = existing.branch_point;
            }
            if metadata.parent_session_id.is_none() {
                metadata.parent_session_id = existing.parent_session_id;
            }
            metadata.created_at_ms = existing.created_at_ms;
        }
        if let Err(error) = writer.upsert_session(metadata).await {
            tracing::warn!(%error, "failed to persist Grokzilla session metadata");
        }
    }
}

pub(crate) async fn record_usage(grok_home: &Path, usage: UsageAttempt) {
    if let Some(writer) = shared_writer(grok_home).await
        && let Err(error) = writer.record_usage(usage).await
    {
        tracing::warn!(%error, "failed to persist Grokzilla usage attempt");
    }
}

pub(crate) async fn catalog(grok_home: &Path, provider: &str) -> Option<ModelCatalog> {
    let writer = shared_writer(grok_home).await?;
    match writer.reader().catalog(provider).await {
        Ok(catalog) => catalog,
        Err(error) => {
            tracing::warn!(%error, "failed to read Grokzilla model catalog cache");
            None
        }
    }
}

pub(crate) fn catalog_blocking(grok_home: &Path, provider: &str) -> Option<ModelCatalog> {
    let home = grok_home.to_path_buf();
    let provider = provider.to_owned();
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?
            .block_on(catalog(&home, &provider))
    })
    .join()
    .ok()
    .flatten()
}

pub(crate) fn put_catalog(grok_home: &Path, catalog: ModelCatalog) {
    let home = grok_home.to_path_buf();
    let write = async move {
        if let Some(writer) = shared_writer(&home).await
            && let Err(error) = writer.put_catalog(catalog).await
        {
            tracing::warn!(%error, "failed to persist Grokzilla model catalog cache");
        }
    };
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(write);
    } else {
        let _ = std::thread::spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                runtime.block_on(write);
            }
        });
    }
}

fn catalog_provider(scope: &ModelsCacheScope) -> String {
    format!(
        "models:{}",
        scope_hash(&[
            &format!("{:?}", scope.auth_method),
            &scope.origin,
            &scope.identity,
        ])
    )
}

pub(crate) fn cached_models(
    grok_home: &Path,
    scope: &ModelsCacheScope,
) -> Option<CacheResult<ModelEntry>> {
    let cached = catalog_blocking(grok_home, &catalog_provider(scope))?;
    let cache: ModelsCache<ModelEntry> = serde_json::from_value(cached.catalog).ok()?;
    if cache.grok_version.as_deref() != Some(xai_grok_version::VERSION)
        || cache.auth_method.as_ref() != Some(&scope.auth_method)
        || cache.origin.as_deref() != Some(scope.origin.as_str())
        || cache.identity.as_deref() != Some(scope.identity.as_str())
    {
        return None;
    }
    // Unlike the JSON cache, the SQLite copy remains available when stale so an
    // offline restart still has the last complete provider catalog.
    Some(CacheResult {
        models: cache.models,
        etag: cache.etag,
    })
}

pub(crate) fn persist_models(
    grok_home: &Path,
    models: &IndexMap<String, ModelEntry>,
    etag: Option<&str>,
    scope: &ModelsCacheScope,
    fetched_at: DateTime<Utc>,
) {
    let cache = ModelsCache {
        fetched_at,
        renewed_at: None,
        grok_version: Some(xai_grok_version::VERSION.to_owned()),
        auth_method: Some(scope.auth_method.clone()),
        origin: Some(scope.origin.clone()),
        identity: Some(scope.identity.clone()),
        etag: etag.map(str::to_owned),
        models: models.clone(),
    };
    let Ok(catalog) = serde_json::to_value(cache) else {
        return;
    };
    put_catalog(
        grok_home,
        ModelCatalog {
            provider: catalog_provider(scope),
            fetched_at_ms: fetched_at.timestamp_millis(),
            catalog,
        },
    );
}

fn recovery_paths(grok_home: &Path) -> RebuildPaths {
    let mut paths = RebuildPaths::default();
    let sessions = grok_home.join("sessions");
    for entry in walkdir::WalkDir::new(&sessions)
        .follow_links(false)
        .into_iter()
        .filter_map(std::result::Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        match entry.file_name().to_string_lossy().as_ref() {
            "updates.jsonl" => {
                if let Some(parent) = entry.path().parent() {
                    paths.session_dirs.push(parent.to_path_buf());
                }
            }
            "state.json"
                if entry
                    .path()
                    .parent()
                    .and_then(Path::parent)
                    .is_some_and(|dir| dir.file_name().is_some_and(|name| name == "workflows")) =>
            {
                paths.run_metadata.push(entry.into_path());
            }
            _ => {}
        }
    }
    for entry in walkdir::WalkDir::new(grok_home.join("runs"))
        .follow_links(false)
        .into_iter()
        .filter_map(std::result::Result::ok)
    {
        if entry.file_type().is_file()
            && matches!(
                entry.file_name().to_string_lossy().as_ref(),
                "state.json" | "run.json"
            )
        {
            paths.run_metadata.push(entry.into_path());
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use agent_client_protocol as acp;
    use xai_grokzilla_state::{
        INTERRUPTED_SWARM_REASON, ModelCatalog, RunKind, RunStatus, SessionLedger, StateReader,
        UsageAttempt,
    };

    use super::*;
    use crate::sampling::Client as OaiCompatClient;
    use crate::session::info::Info;
    use crate::session::persistence::{
        ExplicitSessionOpen, Summary, default_model_id, new_with_explicit_dir,
    };

    fn summary(id: &str, home: &Path) -> Summary {
        Summary::new(
            &Info {
                id: acp::SessionId::new(id),
                cwd: home.to_string_lossy().into_owned(),
            },
            default_model_id(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn session_updates_preserve_existing_branch_metadata() {
        let home = tempfile::TempDir::new().unwrap();
        let writer = shared_writer(home.path()).await.unwrap();
        writer
            .upsert_session(SessionMetadata {
                session_id: "branch-session".into(),
                transcript_path: None,
                cwd: None,
                title: None,
                model: None,
                parent_session_id: Some("root-session".into()),
                branch_point: Some("head".into()),
                branch_label: Some("side investigation".into()),
                created_at_ms: 42,
                updated_at_ms: 42,
            })
            .await
            .unwrap();
        record_session(home.path(), &summary("branch-session", home.path()), None).await;
        let saved = writer
            .reader()
            .session("branch-session")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.branch_label.as_deref(), Some("side investigation"));
        assert_eq!(saved.parent_session_id.as_deref(), Some("root-session"));
        assert_eq!(saved.branch_point.as_deref(), Some("head"));
        assert_eq!(saved.created_at_ms, 42);
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn real_session_open_shares_writer_and_persists_metadata_usage_and_ledger() {
        let home = tempfile::TempDir::new().unwrap();
        let _home = xai_grok_test_support::EnvGuard::set("GROK_HOME", home.path());
        let info = Info {
            id: acp::SessionId::new("real-session"),
            cwd: home.path().to_string_lossy().into_owned(),
        };
        let session_dir = home.path().join("sessions/project/real-session");
        let _persistence = new_with_explicit_dir(
            &info,
            session_dir.clone(),
            default_model_id(),
            OaiCompatClient::new(xai_grok_sampler::SamplerConfig::default()).unwrap(),
            "test-model".into(),
            ExplicitSessionOpen::New {
                identity: None,
                next_trace_turn: None,
            },
        )
        .await
        .unwrap();

        let first = shared_writer(home.path()).await.unwrap();
        let second = shared_writer(home.path()).await.unwrap();
        first
            .record_usage(UsageAttempt {
                attempt_id: "accepted".into(),
                session_id: Some("real-session".into()),
                run_id: None,
                agent_id: None,
                role: "primary".into(),
                provider: "xai".into(),
                model: "test-model".into(),
                accepted: true,
                input_tokens: 10,
                output_tokens: 4,
                cache_read_tokens: 3,
                cache_write_tokens: 2,
                reasoning_tokens: 1,
                cost_usd_ticks: Some(7),
                created_at_ms: 1,
            })
            .await
            .unwrap();
        second
            .record_usage(UsageAttempt {
                attempt_id: "rejected".into(),
                session_id: Some("real-session".into()),
                run_id: None,
                agent_id: None,
                role: "primary".into(),
                provider: "xai".into(),
                model: "test-model".into(),
                accepted: false,
                input_tokens: 20,
                output_tokens: 5,
                cache_read_tokens: 6,
                cache_write_tokens: 7,
                reasoning_tokens: 8,
                cost_usd_ticks: None,
                created_at_ms: 2,
            })
            .await
            .unwrap();
        first
            .put_ledger(
                "real-session",
                SessionLedger {
                    objective: "integration".into(),
                    updated_at_ms: 3,
                    ..SessionLedger::default()
                },
            )
            .await
            .unwrap();
        first
            .put_catalog(ModelCatalog {
                provider: "xai".into(),
                fetched_at_ms: 4,
                catalog: serde_json::json!({"models": []}),
            })
            .await
            .unwrap();

        let reader = StateReader::open(default_db_path(home.path()))
            .await
            .unwrap();
        assert_eq!(
            reader
                .session("real-session")
                .await
                .unwrap()
                .unwrap()
                .transcript_path,
            Some(
                session_dir
                    .join("updates.jsonl")
                    .to_string_lossy()
                    .into_owned()
            )
        );
        let totals = reader.usage_totals(None).await.unwrap();
        assert_eq!(totals.attempts, 2);
        assert_eq!(totals.accepted_attempts, 1);
        assert_eq!(totals.rejected_attempts, 1);
        assert_eq!(totals.cache_read_tokens, 9);
        assert_eq!(totals.cache_write_tokens, 9);
        assert_eq!(
            reader
                .ledger("real-session")
                .await
                .unwrap()
                .unwrap()
                .objective,
            "integration"
        );
        assert!(reader.catalog("xai").await.unwrap().is_some());
        assert!(!session_dir.join("usage.json").exists());
        first.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn stale_sqlite_catalog_remains_available_offline() {
        let home = tempfile::TempDir::new().unwrap();
        let scope = ModelsCacheScope {
            auth_method: xai_grok_cloud_config::remote_settings::CacheAuthMethod::ApiKey,
            origin: "https://example.invalid".into(),
            identity: "account".into(),
        };
        persist_models(
            home.path(),
            &IndexMap::new(),
            Some("etag"),
            &scope,
            DateTime::from_timestamp_millis(1).unwrap(),
        );
        tokio::task::yield_now().await;
        let writer = shared_writer(home.path()).await.unwrap();
        writer.barrier().await.unwrap();
        assert_eq!(
            cached_models(home.path(), &scope).unwrap().etag.as_deref(),
            Some("etag")
        );
        writer.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn missing_and_corrupt_databases_recover_sessions_and_interrupted_swarms() {
        for corrupt in [false, true] {
            let home = tempfile::TempDir::new().unwrap();
            let session_dir = home.path().join("sessions/project/recovered");
            std::fs::create_dir_all(&session_dir).unwrap();
            let recovered = summary("recovered", home.path());
            std::fs::write(
                session_dir.join("summary.json"),
                serde_json::to_vec(&recovered).unwrap(),
            )
            .unwrap();
            std::fs::write(session_dir.join("updates.jsonl"), "{}\n").unwrap();
            std::fs::create_dir_all(home.path().join("runs/swarm-a")).unwrap();
            std::fs::write(
                home.path().join("runs/swarm-a/run.json"),
                serde_json::to_vec(&xai_grokzilla_state::RecoveredRun {
                    run: xai_grokzilla_state::NewRun {
                        run_id: "swarm-a".into(),
                        kind: RunKind::Swarm,
                        session_id: Some("recovered".into()),
                        profile: serde_json::json!({}),
                        status: RunStatus::Running,
                        agent_budget: None,
                        token_budget: None,
                        created_at_ms: 1,
                    },
                    agents: vec![],
                    tasks: vec![],
                })
                .unwrap(),
            )
            .unwrap();
            let db = default_db_path(home.path());
            std::fs::create_dir_all(db.parent().unwrap()).unwrap();
            let original = if corrupt { vec![b'x'; 512] } else { Vec::new() };
            if corrupt {
                std::fs::write(&db, &original).unwrap();
            }

            let writer = xai_grokzilla_state::open_with_recovery(&db, recovery_paths(home.path()))
                .await
                .unwrap();
            writer.shutdown().await.unwrap();
            let reader = StateReader::open(&db).await.unwrap();
            assert!(reader.session("recovered").await.unwrap().is_some());
            let run = reader
                .run("swarm-a")
                .await
                .unwrap()
                .unwrap_or_else(|| panic!("missing recovered swarm (corrupt={corrupt})"));
            assert_eq!(run.status, RunStatus::Failed);
            assert_eq!(
                run.failure_reason.as_deref(),
                Some(INTERRUPTED_SWARM_REASON)
            );
            if corrupt {
                assert!(!db.exists() || std::fs::read(&db).unwrap() != original);
                let preserved = std::fs::read_dir(db.parent().unwrap())
                    .unwrap()
                    .filter_map(std::result::Result::ok)
                    .find(|entry| entry.file_name().to_string_lossy().contains(".corrupt-"))
                    .unwrap();
                assert_eq!(
                    std::fs::read(preserved.path().join("grokzilla.sqlite")).unwrap(),
                    original
                );
            }
        }
    }
}
