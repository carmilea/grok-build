use super::*;
use crate::outside_voice::{
    OutsideVoiceMode, OutsideVoiceProvider, ProviderDisclosure, ReviewGate, ReviewOutcome,
    ReviewRequest,
};
use std::str::FromStr;
use xai_grok_tools::implementations::grok_build::task::backend::{ChannelBackend, SubagentBackend};
use xai_grok_tools::implementations::grok_build::task::types::{
    SubagentOwner, SubagentRequest, SubagentRuntimeOverrides,
};

struct SubagentOutsideVoiceProvider {
    event_tx: Option<
        tokio::sync::mpsc::UnboundedSender<
            xai_grok_tools::implementations::grok_build::task::types::SubagentEvent,
        >,
    >,
    parent_session_id: String,
    cwd: String,
    model: String,
    effort: Option<String>,
}

#[async_trait::async_trait]
impl OutsideVoiceProvider for SubagentOutsideVoiceProvider {
    async fn review(&self, request: &ReviewRequest) -> Result<String, String> {
        let id = format!("outside-voice-{}", uuid::Uuid::now_v7());
        let request = SubagentRequest {
            id,
            prompt: request.curated_brief(),
            description: "independent outside-voice review".to_owned(),
            subagent_type: "general-purpose".to_owned(),
            parent_session_id: self.parent_session_id.clone(),
            parent_prompt_id: None,
            resume_from: None,
            cwd: Some(self.cwd.clone()),
            runtime_overrides: SubagentRuntimeOverrides {
                model: Some(self.model.clone()),
                reasoning_effort: self.effort.clone(),
                capability_mode: Some(xai_tool_types::SubagentCapabilityMode::ReadOnly),
                ..Default::default()
            },
            run_in_background: false,
            surface_completion: false,
            await_to_completion: true,
            fork_context: false,
            owner: SubagentOwner::Task,
            cancel_token: tokio_util::sync::CancellationToken::new(),
            spawn_root: Default::default(),
            tool_call_id: None,
        };
        let event_tx = self
            .event_tx
            .clone()
            .ok_or_else(|| "subagent support is disabled".to_owned())?;
        let result = ChannelBackend::new(event_tx)
            .spawn(request, None)
            .await
            .map_err(|error| error.to_string())?;
        if result.backgrounded {
            return Err("outside-voice subagent unexpectedly backgrounded".to_owned());
        }
        if !result.success {
            return Err(result
                .error
                .unwrap_or_else(|| "outside-voice subagent failed".to_owned()));
        }
        Ok(result.output.to_string())
    }
}

impl SessionActor {
    fn outside_voice_model(&self) -> (String, Option<String>) {
        let primary = self.models_manager.current_model_id().0.to_string();
        let Ok(raw) = crate::config::load_effective_config() else {
            return (primary, None);
        };
        let Ok(config) = crate::agent::config::Config::new_from_toml_cfg(&raw) else {
            return (primary, None);
        };
        let assignment = config
            .roles
            .get(crate::agent::profile::ModelRole::OutsideVoice);
        (
            assignment
                .and_then(crate::agent::profile::RoleAssignment::model)
                .unwrap_or(&primary)
                .to_owned(),
            assignment
                .and_then(crate::agent::profile::RoleAssignment::effort)
                .map(|effort| effort.to_string()),
        )
    }

    fn outside_voice_disclosure(&self, model: &str) -> ProviderDisclosure {
        let models = self.models_manager.models();
        let outside = crate::agent::config::find_model_by_id(&models, model);
        let primary_id = self.models_manager.current_model_id();
        let primary = crate::agent::config::find_model_by_id(&models, primary_id.0.as_ref());
        let family = outside.and_then(|entry| entry.info.model_family.as_deref());
        let primary_family = primary.and_then(|entry| entry.info.model_family.as_deref());
        let provider = outside
            .map(|entry| {
                let family = entry
                    .info
                    .model_family
                    .as_deref()
                    .unwrap_or("custom provider");
                format!("{family} at {}", entry.info.base_url)
            })
            .unwrap_or_else(|| "the configured outside-voice provider".to_owned());
        ProviderDisclosure {
            provider,
            model: model.to_owned(),
            same_family_as_primary: family.is_some() && family == primary_family,
        }
    }

    fn outside_voice_project_notice(&self, ignored: bool) -> Option<String> {
        if !ignored {
            return None;
        }
        static NOTICES: std::sync::OnceLock<parking_lot::Mutex<std::collections::HashSet<String>>> =
            std::sync::OnceLock::new();
        let cwd = self.session_info.cwd.clone();
        let mut notified = NOTICES.get_or_init(Default::default).lock();
        notified.insert(cwd).then(|| {
            "Project `outside_voice` is ignored for data-egress safety; set it only in user or managed configuration.".to_owned()
        })
    }

    pub(super) async fn review_outside_voice(
        &self,
        request: ReviewRequest,
        automatic: bool,
    ) -> Option<String> {
        let resolution =
            crate::outside_voice::load_mode(Some(std::path::Path::new(&self.session_info.cwd)));
        let project_notice = self.outside_voice_project_notice(resolution.project_value_ignored);
        let (model, effort) = self.outside_voice_model();
        let disclosure = self.outside_voice_disclosure(&model);
        let provider = SubagentOutsideVoiceProvider {
            event_tx: self.tool_context.subagent_event_tx.clone(),
            parent_session_id: self.session_id_string(),
            cwd: self.session_info.cwd.clone(),
            model,
            effort,
        };
        let outcome = if automatic {
            crate::outside_voice::review_automatic_gate(
                resolution.mode,
                &provider,
                disclosure,
                request,
            )
            .await
        } else {
            crate::outside_voice::review_on_demand(resolution.mode, &provider, disclosure, request)
                .await
        };
        let body = match outcome {
            ReviewOutcome::SkippedDisabled => (!automatic).then(|| {
                "Outside voice is off. Enable it with `/outside-voice on` or `/outside-voice auto`; no content was sent."
                    .to_owned()
            }),
            ReviewOutcome::SkippedGate
            | ReviewOutcome::SkippedVerificationSelection => None,
            ReviewOutcome::Completed(opinion) => Some(opinion.labeled()),
            ReviewOutcome::Failed(error) => Some(error),
        };
        match (project_notice, body) {
            (Some(notice), Some(body)) => Some(format!("{notice}\n\n{body}")),
            (Some(notice), None) => Some(notice),
            (None, body) => body,
        }
    }

    pub(super) async fn review_execution_verification(
        &self,
        request: ReviewRequest,
        verification: crate::agent::profile::VerificationMode,
        swarm: bool,
    ) -> Option<String> {
        let resolution =
            crate::outside_voice::load_mode(Some(std::path::Path::new(&self.session_info.cwd)));
        let project_notice = self.outside_voice_project_notice(resolution.project_value_ignored);
        let (model, effort) = self.outside_voice_model();
        let disclosure = self.outside_voice_disclosure(&model);
        let provider = SubagentOutsideVoiceProvider {
            event_tx: self.tool_context.subagent_event_tx.clone(),
            parent_session_id: self.session_id_string(),
            cwd: self.session_info.cwd.clone(),
            model,
            effort,
        };
        let outcome = if swarm {
            crate::outside_voice::review_swarm_verification(
                resolution.mode,
                verification,
                &provider,
                disclosure,
                request,
            )
            .await
        } else {
            crate::outside_voice::review_workflow_verification(
                resolution.mode,
                verification,
                &provider,
                disclosure,
                request,
            )
            .await
        };
        let body = match outcome {
            ReviewOutcome::SkippedDisabled
            | ReviewOutcome::SkippedGate
            | ReviewOutcome::SkippedVerificationSelection => None,
            ReviewOutcome::Completed(opinion) => Some(opinion.labeled()),
            ReviewOutcome::Failed(error) => Some(error),
        };
        match (project_notice, body) {
            (Some(notice), Some(body)) => Some(format!("{notice}\n\n{body}")),
            (Some(notice), None) => Some(notice),
            (None, body) => body,
        }
    }

    pub(super) async fn outside_voice_task_statement(&self) -> String {
        self.chat_state_handle
            .get_conversation()
            .await
            .iter()
            .rev()
            .find_map(|item| {
                let ConversationItem::User(user) = item else {
                    return None;
                };
                if !user.synthetic_reason.is_human() {
                    return None;
                }
                let text = user
                    .content
                    .iter()
                    .filter_map(|part| match part {
                        crate::sampling::ContentPart::Text { text } => Some(text.as_ref()),
                        crate::sampling::ContentPart::Image { .. } => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                (!text.trim().is_empty()).then_some(text)
            })
            .unwrap_or_else(|| "Review the supplied artifact against the current task.".to_owned())
    }

    pub(super) async fn run_outside_voice_command(&self, args: &str) -> String {
        let trimmed = args.trim();
        if let Ok(mode) = OutsideVoiceMode::from_str(trimmed) {
            if let Err(error) = crate::outside_voice::persist_mode(mode).await {
                return format!("Failed to save outside voice setting: {error}");
            }
            let (model, _) = self.outside_voice_model();
            let disclosure = self.outside_voice_disclosure(&model);
            return match mode {
                OutsideVoiceMode::Off => {
                    "Outside voice is off. No task or artifact content will be sent.".to_owned()
                }
                OutsideVoiceMode::On | OutsideVoiceMode::Auto => {
                    format!("Outside voice is {mode}.\n{}", disclosure.enabling_notice())
                }
            };
        }
        if !trimmed.is_empty() {
            let request = ReviewRequest::new(
                ReviewGate::OnDemand,
                trimmed.to_owned(),
                "Answer the question independently. Read-only repository inspection is permitted when needed.",
            );
            return self
                .review_outside_voice(request, false)
                .await
                .unwrap_or_else(|| "Outside voice did not run.".to_owned());
        }
        let resolution =
            crate::outside_voice::load_mode(Some(std::path::Path::new(&self.session_info.cwd)));
        let notice = self
            .outside_voice_project_notice(resolution.project_value_ignored)
            .map(|notice| format!("{notice}\n\n"))
            .unwrap_or_default();
        format!(
            "{notice}Outside voice is {}. Usage: `/outside-voice off|on|auto` or `/outside-voice <question>`.",
            resolution.mode
        )
    }

    pub(super) async fn run_precommit_outside_voice(&self, command: &str) {
        if !crate::outside_voice::command_contains_git_commit(command) {
            return;
        }
        let artifact = match tokio::process::Command::new("git")
            .args(["diff", "--cached", "--no-ext-diff", "--binary"])
            .current_dir(&self.session_info.cwd)
            .output()
            .await
        {
            Ok(output) if output.status.success() => {
                let diff = String::from_utf8_lossy(&output.stdout);
                if diff.trim().is_empty() {
                    "No staged diff was available for the outside-voice pre-commit review."
                        .to_owned()
                } else {
                    xai_grok_sampling_types::truncate_bytes(&diff, 256 * 1024).to_owned()
                }
            }
            Ok(output) => format!(
                "Could not capture the staged diff: {}",
                String::from_utf8_lossy(&output.stderr)
            ),
            Err(error) => format!("Could not capture the staged diff: {error}"),
        };
        let task = self.outside_voice_task_statement().await;
        if let Some(report) = self
            .review_outside_voice(
                ReviewRequest::new(ReviewGate::PreCommit, task, artifact),
                true,
            )
            .await
        {
            self.send_host_turn_slash_command_output(&report).await;
        }
    }
}
