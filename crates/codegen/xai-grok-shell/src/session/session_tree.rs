//! Branch metadata, rewind summaries, and the shared session ledger.

use std::io::Write;
use std::sync::Arc;

use agent_client_protocol as acp;
use xai_grokzilla_state::{
    BranchSummary, SessionMetadata, SessionTree, StateReader, StateWriter, open_default,
};

use crate::agent::config::{resolve_aux_model_sampling_config, resolve_model_list};
use crate::agent::profile::ModelRole;
use crate::sampling::{ConversationItem, ConversationRequest, conversation_truncate_for_prompt};
use crate::session::info::Info;
use crate::session::persistence::Summary;
use crate::session::storage::jsonl::JsonlStorageAdapter;
use crate::util::grok_home::grok_home;

const SUMMARY_SYSTEM: &str = "Summarize the abandoned session branch for the conversation that \
returns to its branch point. Preserve concrete decisions, changes, verification, and unfinished \
work. Output plain text only. Do not invent work or include hidden reasoning.";

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn metadata(summary: &Summary, transcript_path: Option<String>) -> SessionMetadata {
    SessionMetadata {
        session_id: summary.info.id.to_string(),
        transcript_path,
        cwd: Some(summary.info.cwd.clone()),
        title: summary.display_title_opt(),
        model: Some(summary.current_model_id.to_string()),
        parent_session_id: summary.parent_session_id.clone(),
        branch_point: summary.fork_parent_prompt_id.clone(),
        branch_label: summary.worktree_label.clone(),
        created_at_ms: summary.created_at.timestamp_millis(),
        updated_at_ms: summary.updated_at.timestamp_millis(),
    }
}

pub(crate) async fn persist_branch(
    storage: &JsonlStorageAdapter,
    source: &Info,
    target: &Info,
    source_summary: Summary,
    target_summary: Summary,
    branch_label: Option<String>,
    target_prompt_index: Option<usize>,
    summary: Option<BranchSummary>,
) -> std::io::Result<SessionTree> {
    let writer = open_default(&grok_home())
        .await
        .map_err(std::io::Error::other)?;
    let mut source_metadata = metadata(
        &source_summary,
        Some(storage.updates_file(source).display().to_string()),
    );
    let existing_source = writer
        .reader()
        .session(source.id.to_string())
        .await
        .map_err(std::io::Error::other)?;
    if let Some(existing) = existing_source {
        source_metadata.branch_label = existing.branch_label;
        source_metadata.branch_point = existing.branch_point;
        source_metadata.created_at_ms = existing.created_at_ms;
    } else if source_metadata.branch_label.is_none() {
        source_metadata.branch_label = Some("main".to_owned());
    }
    writer
        .upsert_session(source_metadata)
        .await
        .map_err(std::io::Error::other)?;

    let mut target_metadata = metadata(
        &target_summary,
        Some(storage.updates_file(target).display().to_string()),
    );
    target_metadata.parent_session_id = Some(source.id.to_string());
    target_metadata.branch_point = Some(
        target_prompt_index
            .map(|index| index.to_string())
            .unwrap_or_else(|| "head".to_owned()),
    );
    target_metadata.branch_label = branch_label;
    let target_id = target.id.to_string();
    writer
        .upsert_session(target_metadata)
        .await
        .map_err(std::io::Error::other)?;
    if let Some(summary) = summary {
        writer
            .put_branch_summary(summary)
            .await
            .map_err(std::io::Error::other)?;
    }
    writer
        .set_active_branch(target_id)
        .await
        .map_err(std::io::Error::other)
}

pub async fn load_tree(session_id: &str) -> std::io::Result<SessionTree> {
    let reader = StateReader::open(xai_grokzilla_state::default_db_path(&grok_home()))
        .await
        .map_err(std::io::Error::other)?;
    reader
        .tree(session_id.to_owned())
        .await
        .map_err(std::io::Error::other)
}

pub(crate) async fn summarize_rewind(
    storage: &JsonlStorageAdapter,
    source: &Info,
    target_prompt_index: usize,
    auth_manager: Option<Arc<xai_grok_login::AuthManager>>,
) -> Option<BranchSummary> {
    let source_id = source.id.to_string();
    let source = source.clone();
    let storage = storage.clone();
    let tail = tokio::task::spawn_blocking(move || {
        let conversation = storage.load_chat_history_from_dir(&storage.session_dir(&source))?;
        let prefix = conversation_truncate_for_prompt(&conversation, target_prompt_index + 1);
        Ok::<_, std::io::Error>(conversation.into_iter().skip(prefix).collect::<Vec<_>>())
    })
    .await
    .ok()?
    .ok()?;
    let transcript =
        crate::session::helpers::session_recap::recap_transcript(&tail, 4_000, 16_000, 100_000)?;
    let config = crate::config::load_agent_config_disk_only().ok()?;
    let role = config
        .resolve_profile()
        .ok()?
        .role(ModelRole::Summaries)
        .clone();
    let models = resolve_model_list(&config, None);
    let session_key = auth_manager
        .as_ref()
        .and_then(|manager| manager.current_or_expired().map(|auth| auth.key));
    let mut sampling = resolve_aux_model_sampling_config(
        &role.model,
        &models,
        &config.endpoints,
        session_key.as_deref(),
        config.grok_com_config.api_key_auth_disabled(),
        None,
        None,
    )?;
    sampling.reasoning_effort = role.effort;
    let model = role.model.clone();
    let client = xai_grok_sampler::SamplingClient::new(sampling).ok()?;
    let response = client
        .conversation_collect(ConversationRequest {
            items: vec![
                ConversationItem::system(SUMMARY_SYSTEM),
                ConversationItem::user(transcript),
            ],
            model: Some(model.clone()),
            reasoning_effort: role.effort,
            x_grok_conv_id: Some(format!("branch-summary-{}", uuid::Uuid::new_v4())),
            x_grok_req_id: Some(format!("xai-branch-summary-{}", uuid::Uuid::new_v4())),
            x_grok_session_id: Some(source_id.clone()),
            ..Default::default()
        })
        .await
        .ok()?;
    let summary = response.assistant_text();
    (!summary.trim().is_empty()).then(|| BranchSummary {
        session_id: source_id,
        summary,
        model,
        updated_at_ms: now_ms(),
    })
}

pub(crate) fn append_summary_note(
    storage: &JsonlStorageAdapter,
    target: &Info,
    source_id: &acp::SessionId,
    summary: &BranchSummary,
) -> std::io::Result<()> {
    let note = ConversationItem::system_reminder(format!(
        "Notes from abandoned session branch {source_id}:\n{}",
        summary.summary
    ));
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(storage.chat_file(target))?;
    serde_json::to_writer(&mut file, &note).map_err(std::io::Error::other)?;
    file.write_all(b"\n")?;
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_role_selects_branch_summary_model() {
        let config = crate::agent::config::Config::new_from_toml_cfg(
            &toml::toml! {
                [roles]
                primary = "primary-model"
                summaries = "summary-model"
            }
            .into(),
        )
        .unwrap();
        let resolved = config.resolve_profile().unwrap();
        assert_eq!(resolved.role(ModelRole::Summaries).model, "summary-model");
    }
}
