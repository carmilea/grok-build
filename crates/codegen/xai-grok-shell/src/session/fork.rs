//! Forks a saved session to a new working directory with a new session ID.
//! This creates new session files but does not start the session.

use crate::remote::BackendClient;
const FORK_LOG: &str = "xai_fork";
use crate::session::export::ExportedMetadata;
use crate::session::info::Info;
use crate::session::storage::{CopySessionOptions, JsonlStorageAdapter};
use crate::util::grok_home::grok_home;
use agent_client_protocol as acp;
use std::io;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkSessionRequest {
    pub source_session_id: String,
    pub source_cwd: String,
    pub new_cwd: String,
    /// If None, a new ID will be auto-generated.
    #[serde(default)]
    pub new_session_id: Option<String>,
    /// If None, the source session's model will be used.
    #[serde(default)]
    pub new_model_id: Option<String>,
    #[serde(default)]
    pub target_prompt_index: Option<usize>,
    /// Override `session_kind` in the forked summary. Defaults to `"fork"`.
    /// Worktree forks set this to `"worktree"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_kind: Option<String>,
    /// Original workspace directory this worktree session was spawned from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_workspace_dir: Option<String>,
    /// Display label for a session-tree branch. Ordinary forks leave this unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_label: Option<String>,
    /// Authority marker for agent-initiated branches; requires `session_tree = "agent"`.
    #[serde(default)]
    pub agent_initiated: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkSessionResponse {
    pub new_session_id: String,
    pub chat_messages_copied: usize,
    pub updates_copied: usize,
    pub plan_state_copied: bool,
    pub new_cwd: String,
    pub parent_session_id: String,
    /// The model ID of the forked session (may differ from source if overridden)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_model_id: Option<String>,
    /// Summary of the abandoned source tail, generated only for rewind branches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_summary: Option<String>,
}

/// Uses a plain UUIDv7 with no prefix or source embedding, so IDs stay a constant 36 chars no matter how many fork rounds occur.
fn generate_fork_session_id(_source_id: &str) -> String {
    uuid::Uuid::now_v7().to_string()
}

pub async fn fork_session(
    request: ForkSessionRequest,
    agent_id: &str,
    auth_manager: Option<std::sync::Arc<xai_grok_login::AuthManager>>,
) -> io::Result<ForkSessionResponse> {
    let t0 = std::time::Instant::now();

    let root_dir = grok_home();
    let storage = JsonlStorageAdapter::with_root(root_dir.clone());

    // Build source and target Info
    let source_info = Info {
        id: acp::SessionId::new(request.source_session_id.clone()),
        cwd: request.source_cwd.clone(),
    };

    let new_session_id = request
        .new_session_id
        .clone()
        .unwrap_or_else(|| generate_fork_session_id(&request.source_session_id));

    let target_info = Info {
        id: acp::SessionId::new(new_session_id.clone()),
        cwd: request.new_cwd.clone(),
    };

    let is_tree_branch = matches!(request.session_kind.as_deref(), Some("branch" | "rewind"));
    if is_tree_branch {
        let mode = crate::config::load_agent_config_disk_only()
            .and_then(|config| config.resolve_profile().map_err(|error| error.to_string()))
            .map(|profile| profile.session_tree)
            .unwrap_or_default();
        use crate::agent::profile::SessionTreeMode;
        let allowed = match mode {
            SessionTreeMode::Off => false,
            SessionTreeMode::Manual => !request.agent_initiated,
            SessionTreeMode::Agent => true,
        };
        if !allowed {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                if request.agent_initiated {
                    "agent-initiated session branches require session_tree = \"agent\""
                } else {
                    "session tree is disabled by session_tree = \"off\""
                },
            ));
        }
    }
    let branch_summary = if request.session_kind.as_deref() == Some("rewind")
        && let Some(target_prompt_index) = request.target_prompt_index
    {
        crate::session::session_tree::summarize_rewind(
            &storage,
            &source_info,
            target_prompt_index,
            auth_manager.clone(),
        )
        .await
    } else {
        None
    };

    // Copy session data with parent tracking.
    // Runs on the blocking thread pool so concurrent fork copies can execute truly in parallel
    // On a LocalSet, async copy_session_data serializes because the sync disk I/O blocks the single-threaded runtime
    let options = CopySessionOptions {
        mint_session_identity: true,
        parent_session_id: Some(request.source_session_id.clone()),
        new_model_id: request.new_model_id.clone(),
        target_prompt_index: request.target_prompt_index,
        session_kind: request.session_kind.clone(),
        source_workspace_dir: request.source_workspace_dir.clone(),
        prompt_display_cwd: request
            .source_workspace_dir
            .clone()
            .filter(|display| display != &request.new_cwd),
        skip_cwd_transform: request.session_kind.as_deref() == Some("worktree"),
        // Carry the parent's compaction segment archive into the fork so the child retains pre-compaction history
        // The live summary is already copied via chat_history.jsonl
        copy_compaction_segments: true,
        ..Default::default()
    };

    let copy_storage = storage.clone();
    let copy_source_info = source_info.clone();
    let copy_target_info = target_info.clone();
    let result = tokio::task::spawn_blocking(move || {
        copy_storage.copy_session_data_sync(&copy_source_info, &copy_target_info, options)
    })
    .await
    .map_err(|e| io::Error::other(format!("spawn_blocking panicked: {e}")))??;

    let copy_ms = t0.elapsed().as_millis() as u64;

    if is_tree_branch {
        use crate::session::storage::StorageAdapter as _;
        let source_summary = storage.load_summary(&source_info).await?;
        let mut target_summary = storage.load_summary(&target_info).await?;
        if let Some(branch_summary) = &branch_summary {
            crate::session::session_tree::append_summary_note(
                &storage,
                &target_info,
                &source_info.id,
                branch_summary,
            )?;
            target_summary.num_chat_messages += 1;
            storage.write_summary_sync(&target_info, &target_summary)?;
        }
        crate::session::session_tree::persist_branch(
            &storage,
            &source_info,
            &target_info,
            source_summary,
            target_summary,
            request.branch_label.clone(),
            request.target_prompt_index,
            branch_summary.clone(),
        )
        .await?;
    }

    // Register the fork with the backend from a spawned task
    // The local fork works without it: all fork state is in session files on disk, and the backend learns of the session when the task completes
    // Spawning keeps the network round-trip (~200-400ms) off the critical path
    if let Some(am) = auth_manager {
        let sid = new_session_id.clone();
        let cwd = request.new_cwd.clone();
        let parent = request.source_session_id.clone();
        let model = request.new_model_id.clone();
        let aid = agent_id.to_string();
        let session_agent_id = result.agent_id.clone();
        tokio::spawn(async move {
            if let Err(e) = sync_forked_session_to_backend(
                &sid,
                &cwd,
                parent,
                model,
                &aid,
                session_agent_id.as_deref(),
                am,
            )
            .await
            {
                tracing::warn!(
                    session_id = %sid,
                    error = %e,
                    "Failed to register forked session with backend (background)"
                );
            }
        });
    }

    let total_ms = t0.elapsed().as_millis() as u64;
    tracing::info!(
        target: FORK_LOG,
        session_id = %new_session_id,
        source_session = %request.source_session_id,
        copy_ms,
        total_ms,
        chat_copied = result.chat_messages_copied,
        updates_copied = result.updates_copied,
        "FORK_COPY: session data copied (backend sync spawned in background)"
    );

    Ok(ForkSessionResponse {
        new_session_id,
        chat_messages_copied: result.chat_messages_copied,
        updates_copied: result.updates_copied,
        plan_state_copied: result.plan_state_copied,
        new_cwd: request.new_cwd,
        parent_session_id: request.source_session_id,
        new_model_id: request.new_model_id,
        branch_summary: branch_summary.map(|summary| summary.summary),
    })
}

/// Sync a forked session to the backend (for writeback mode).
async fn sync_forked_session_to_backend(
    session_id: &str,
    cwd: &str,
    parent_session_id: String,
    model_id: Option<String>,
    agent_id: &str,
    session_agent_id: Option<&str>,
    auth_manager: std::sync::Arc<xai_grok_login::AuthManager>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = BackendClient::new().with_auth_manager(auth_manager);
    let metadata = ExportedMetadata {
        title: None, // The title is generated later when the session runs
        cwd: cwd.to_string(),
        model_id,
        created_at: Some(chrono::Utc::now().to_rfc3339()),
        updated_at: Some(chrono::Utc::now().to_rfc3339()),
        total_messages: Some(0),
        parent_session_id: Some(parent_session_id),
        agent_id: session_agent_id.map(str::to_owned),
        session_kind: None,
        subagent_type: None,
        subagent_persona: None,
        subagent_role: None,
        fork_context_source: None,
        subagent_depth: None,
        title_is_manual: None,
    };

    client
        .upsert_session(session_id, &metadata, agent_id)
        .await?;
    tracing::info!(
        session_id = %session_id,
        "Forked session registered with backend"
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_fork_session_id_format() {
        let fork_id = generate_fork_session_id("abc123");

        assert_eq!(
            fork_id.len(),
            36,
            "Fork ID should be a standard UUID length"
        );
        assert!(
            uuid::Uuid::parse_str(&fork_id).is_ok(),
            "Fork ID should be a valid UUID"
        );
    }

    #[test]
    fn test_generate_fork_session_id_uniqueness() {
        let mut ids = std::collections::HashSet::new();
        for _ in 0..100 {
            let fork_id = generate_fork_session_id("any-source");
            assert_eq!(fork_id.len(), 36);
            ids.insert(fork_id);
        }

        assert_eq!(ids.len(), 100, "All generated IDs should be unique");
    }

    #[test]
    fn test_generate_fork_session_id_constant_length() {
        let id1 = generate_fork_session_id("019c43b5-c4ae-7190-b058-693e24669ba9");
        let id2 = generate_fork_session_id(&id1);
        let id3 = generate_fork_session_id(&id2);

        assert_eq!(id1.len(), 36);
        assert_eq!(id2.len(), 36);
        assert_eq!(id3.len(), 36);
    }

    #[test]
    fn test_fork_session_request_serialization() {
        let request = ForkSessionRequest {
            source_session_id: "abc123".to_string(),
            source_cwd: "/old/project".to_string(),
            new_cwd: "/new/project".to_string(),
            new_session_id: Some("custom-session-id".to_string()),
            new_model_id: Some("grok-3".to_string()),
            target_prompt_index: None,
            ..Default::default()
        };

        let json = serde_json::to_string(&request).unwrap();
        let deserialized: ForkSessionRequest = serde_json::from_str(&json).unwrap();

        assert_eq!(deserialized.source_session_id, "abc123");
        assert_eq!(deserialized.source_cwd, "/old/project");
        assert_eq!(deserialized.new_cwd, "/new/project");
        assert_eq!(
            deserialized.new_session_id,
            Some("custom-session-id".to_string())
        );
        assert_eq!(deserialized.new_model_id, Some("grok-3".to_string()));
    }

    #[test]
    fn test_fork_session_request_without_optional_fields() {
        let json = r#"{"sourceSessionId":"abc123","sourceCwd":"/old","newCwd":"/new"}"#;
        let deserialized: ForkSessionRequest = serde_json::from_str(json).unwrap();

        assert_eq!(deserialized.source_session_id, "abc123");
        assert_eq!(deserialized.new_session_id, None);
        assert_eq!(deserialized.new_model_id, None);
    }

    #[test]
    fn test_fork_session_response_serialization() {
        let response = ForkSessionResponse {
            new_session_id: "fork-abc123-12345678".to_string(),
            chat_messages_copied: 42,
            updates_copied: 156,
            plan_state_copied: true,
            new_cwd: "/new/project".to_string(),
            parent_session_id: "abc123".to_string(),
            new_model_id: Some("grok-3".to_string()),
            branch_summary: None,
        };

        let json = serde_json::to_string(&response).unwrap();
        let deserialized: ForkSessionResponse = serde_json::from_str(&json).unwrap();

        assert_eq!(deserialized.new_session_id, "fork-abc123-12345678");
        assert_eq!(deserialized.chat_messages_copied, 42);
        assert_eq!(deserialized.updates_copied, 156);
        assert!(deserialized.plan_state_copied);
        assert_eq!(deserialized.new_cwd, "/new/project");
        assert_eq!(deserialized.parent_session_id, "abc123");
        assert_eq!(deserialized.new_model_id, Some("grok-3".to_string()));
    }

    #[test]
    fn test_fork_session_response_without_model_override() {
        let response = ForkSessionResponse {
            new_session_id: "fork-abc123-12345678".to_string(),
            chat_messages_copied: 42,
            updates_copied: 156,
            plan_state_copied: true,
            new_cwd: "/new/project".to_string(),
            parent_session_id: "abc123".to_string(),
            new_model_id: None,
            branch_summary: None,
        };

        let json = serde_json::to_string(&response).unwrap();
        assert!(!json.contains("new_model_id"));
    }

    #[tokio::test]
    async fn fork_request_kind_materializes_on_child() {
        use crate::session::persistence::default_model_id;
        use crate::session::storage::StorageAdapter;
        use tempfile::TempDir;

        let tmp = TempDir::new().unwrap();
        let adapter = JsonlStorageAdapter::with_root(tmp.path().to_path_buf());
        let source = Info {
            id: acp::SessionId::new("parent-kind"),
            cwd: "/src".to_string(),
        };
        adapter
            .init_session(&source, default_model_id())
            .await
            .unwrap();

        for (wire, expected) in [
            (Some("headless"), "headless"),
            (Some("fork"), "fork"),
            (None, "fork"),
        ] {
            let mut body = serde_json::json!({
                "sourceSessionId": source.id.to_string(),
                "sourceCwd": source.cwd,
                "newCwd": "/dst",
                "newSessionId": format!("child-{expected}-{}", wire.unwrap_or("omit")),
            });
            if let Some(kind) = wire
                && let Some(obj) = body.as_object_mut()
            {
                obj.insert("sessionKind".into(), serde_json::Value::String(kind.into()));
            }
            let request: ForkSessionRequest = serde_json::from_value(body).unwrap();
            let target = Info {
                id: acp::SessionId::new(request.new_session_id.clone().unwrap()),
                cwd: request.new_cwd.clone(),
            };
            adapter
                .copy_session_data(
                    &source,
                    &target,
                    CopySessionOptions {
                        parent_session_id: Some(request.source_session_id),
                        session_kind: request.session_kind,
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            let loaded = adapter.load_session(&target).await.unwrap();
            assert_eq!(
                loaded.summary.session_kind.as_deref(),
                Some(expected),
                "wire sessionKind={wire:?}"
            );
        }
    }
}
