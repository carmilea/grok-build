//! Independent, opt-in second opinions with an explicit data-egress boundary.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutsideVoiceMode {
    #[default]
    Off,
    On,
    Auto,
}

impl OutsideVoiceMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
            Self::Auto => "auto",
        }
    }
}

impl fmt::Display for OutsideVoiceMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for OutsideVoiceMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "on" => Ok(Self::On),
            "auto" => Ok(Self::Auto),
            _ => Err(format!(
                "invalid outside voice mode `{value}`; expected off, on, or auto"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutsideVoiceModeResolution {
    pub mode: OutsideVoiceMode,
    pub project_value_ignored: bool,
}

fn mode_from_value(value: &toml::Value) -> Option<OutsideVoiceMode> {
    value
        .get("outside_voice")?
        .as_str()
        .and_then(|mode| OutsideVoiceMode::from_str(mode).ok())
}

/// Resolve only trusted user/managed layers. Project configuration never participates.
pub fn resolve_mode(
    layers: &xai_grok_config::ConfigLayers,
    project: Option<&toml::Value>,
) -> OutsideVoiceModeResolution {
    let mut mode = OutsideVoiceMode::Off;
    for layer in [
        Some(&layers.system_managed),
        Some(&layers.managed),
        Some(&layers.user),
        layers.user_requirements.as_ref(),
        layers.system_requirements.as_ref(),
        layers.mdm_requirements.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(configured) = mode_from_value(layer) {
            mode = configured;
        }
    }
    OutsideVoiceModeResolution {
        mode,
        project_value_ignored: project.is_some_and(|value| value.get("outside_voice").is_some()),
    }
}

pub fn load_mode(cwd: Option<&std::path::Path>) -> OutsideVoiceModeResolution {
    let Ok(layers) = xai_grok_config::ConfigLayers::load() else {
        return OutsideVoiceModeResolution {
            mode: OutsideVoiceMode::Off,
            project_value_ignored: false,
        };
    };
    let project = cwd.and_then(|cwd| {
        crate::config::find_project_configs(cwd)
            .into_iter()
            .find_map(|path| {
                let source = std::fs::read_to_string(path).ok()?;
                toml::from_str::<toml::Value>(&source).ok()
            })
    });
    resolve_mode(&layers, project.as_ref())
}

/// Standalone disclosure for the settings UI; live sessions use their active catalog instead.
pub fn configured_disclosure() -> ProviderDisclosure {
    let fallback = crate::models::default_model().to_owned();
    let Ok(raw) = crate::config::load_effective_config() else {
        return ProviderDisclosure {
            provider: "the configured outside-voice provider".to_owned(),
            model: fallback,
            same_family_as_primary: false,
        };
    };
    let Ok(config) = crate::agent::config::Config::new_from_toml_cfg(&raw) else {
        return ProviderDisclosure {
            provider: "the configured outside-voice provider".to_owned(),
            model: fallback,
            same_family_as_primary: false,
        };
    };
    let primary = config
        .roles
        .primary
        .as_ref()
        .and_then(crate::agent::profile::RoleAssignment::model)
        .unwrap_or(&fallback)
        .to_owned();
    let model = config
        .roles
        .outside_voice
        .as_ref()
        .and_then(crate::agent::profile::RoleAssignment::model)
        .unwrap_or(&primary)
        .to_owned();
    let models = crate::agent::config::resolve_model_list(&config, None);
    let outside = crate::agent::config::find_model_by_id(&models, &model);
    let primary_entry = crate::agent::config::find_model_by_id(&models, &primary);
    let family = outside.and_then(|entry| entry.info.model_family.as_deref());
    let primary_family = primary_entry.and_then(|entry| entry.info.model_family.as_deref());
    ProviderDisclosure {
        provider: outside
            .map(|entry| {
                format!(
                    "{} at {}",
                    entry
                        .info
                        .model_family
                        .as_deref()
                        .unwrap_or("custom provider"),
                    entry.info.base_url
                )
            })
            .unwrap_or_else(|| "the configured outside-voice provider".to_owned()),
        model,
        same_family_as_primary: family.is_some() && family == primary_family,
    }
}

pub async fn persist_mode(mode: OutsideVoiceMode) -> Result<(), String> {
    crate::util::config::set_outside_voice(mode.as_str().to_owned())
        .await
        .map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewGate {
    OnDemand,
    PlanApproval,
    PreCommit,
    WorkflowVerification,
    SwarmVerification,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewRequest {
    pub gate: ReviewGate,
    pub task_statement: String,
    pub artifact: String,
}

impl ReviewRequest {
    pub fn new(
        gate: ReviewGate,
        task_statement: impl Into<String>,
        artifact: impl Into<String>,
    ) -> Self {
        Self {
            gate,
            task_statement: task_statement.into(),
            artifact: artifact.into(),
        }
    }

    /// The only content offered to the independent provider. There is deliberately no
    /// main-agent answer, recommendation, transcript, or conclusion field.
    pub fn curated_brief(&self) -> String {
        format!(
            "You are an independent outside-voice reviewer in a read-only subagent.\n\
             Review only the task statement and artifact below. Do not edit files, run mutating\n\
             commands, or apply recommendations. Return a concise second opinion and a separate\n\
             `Disagreements:` section listing concrete risks, omissions, or disagreements; write\n\
             `Disagreements: none` when appropriate.\n\n\
             <task_statement>\n{}\n</task_statement>\n\n\
             <artifact>\n{}\n</artifact>",
            self.task_statement, self.artifact
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDisclosure {
    pub provider: String,
    pub model: String,
    pub same_family_as_primary: bool,
}

impl ProviderDisclosure {
    pub fn enabling_notice(&self) -> String {
        let independence = if self.same_family_as_primary {
            "\nWarning: this model is in the same family as the primary model, so the review is not independent across model families."
        } else {
            ""
        };
        format!(
            "Outside voice will send the curated task statement and artifact to {} using model `{}`.{}",
            self.provider, self.model, independence
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecondOpinion {
    pub disclosure: ProviderDisclosure,
    pub body: String,
}

impl SecondOpinion {
    pub fn labeled(&self) -> String {
        let independence = if self.disclosure.same_family_as_primary {
            " [same model family as primary; independence warning]"
        } else {
            ""
        };
        format!(
            "Outside voice — second opinion from {} / {}{}\n{}\n\nNo recommendations were applied automatically.",
            self.disclosure.provider, self.disclosure.model, independence, self.body
        )
    }
}

#[async_trait::async_trait]
pub trait OutsideVoiceProvider: Send + Sync {
    async fn review(&self, request: &ReviewRequest) -> Result<String, String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewOutcome {
    SkippedDisabled,
    SkippedGate,
    SkippedVerificationSelection,
    Completed(SecondOpinion),
    Failed(String),
}

async fn run_review(
    provider: &dyn OutsideVoiceProvider,
    disclosure: ProviderDisclosure,
    request: ReviewRequest,
) -> ReviewOutcome {
    match provider.review(&request).await {
        Ok(body) => ReviewOutcome::Completed(SecondOpinion { disclosure, body }),
        Err(error) => ReviewOutcome::Failed(format!(
            "Outside voice unavailable: {error}. The operation continued without applying a second opinion."
        )),
    }
}

pub async fn review_on_demand(
    mode: OutsideVoiceMode,
    provider: &dyn OutsideVoiceProvider,
    disclosure: ProviderDisclosure,
    request: ReviewRequest,
) -> ReviewOutcome {
    if mode == OutsideVoiceMode::Off {
        return ReviewOutcome::SkippedDisabled;
    }
    run_review(provider, disclosure, request).await
}

pub async fn review_automatic_gate(
    mode: OutsideVoiceMode,
    provider: &dyn OutsideVoiceProvider,
    disclosure: ProviderDisclosure,
    request: ReviewRequest,
) -> ReviewOutcome {
    match mode {
        OutsideVoiceMode::Off => ReviewOutcome::SkippedDisabled,
        OutsideVoiceMode::On => ReviewOutcome::SkippedGate,
        OutsideVoiceMode::Auto => run_review(provider, disclosure, request).await,
    }
}

fn verification_selected(verification: crate::agent::profile::VerificationMode) -> bool {
    matches!(
        verification,
        crate::agent::profile::VerificationMode::OutsideVoice
            | crate::agent::profile::VerificationMode::Both
    )
}

pub async fn review_workflow_verification(
    mode: OutsideVoiceMode,
    verification: crate::agent::profile::VerificationMode,
    provider: &dyn OutsideVoiceProvider,
    disclosure: ProviderDisclosure,
    request: ReviewRequest,
) -> ReviewOutcome {
    if mode == OutsideVoiceMode::Off {
        return ReviewOutcome::SkippedDisabled;
    }
    if !verification_selected(verification) {
        return ReviewOutcome::SkippedVerificationSelection;
    }
    run_review(provider, disclosure, request).await
}

pub async fn review_swarm_verification(
    mode: OutsideVoiceMode,
    verification: crate::agent::profile::VerificationMode,
    provider: &dyn OutsideVoiceProvider,
    disclosure: ProviderDisclosure,
    request: ReviewRequest,
) -> ReviewOutcome {
    review_workflow_verification(mode, verification, provider, disclosure, request).await
}

/// Conservative shell-command recognizer for the automatic commit gate. It intentionally
/// ignores prose and quoted commit messages containing the words `git commit`.
pub fn command_contains_git_commit(command: &str) -> bool {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut escaped = false;
    for character in command.chars() {
        if escaped {
            word.push(character);
            escaped = false;
            continue;
        }
        if character == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if matches!(character, '\'' | '"') {
            if quote == Some(character) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(character);
                word.push('\0');
            } else {
                word.push(character);
            }
            continue;
        }
        if quote.is_none() && (character.is_whitespace() || matches!(character, ';' | '|' | '&')) {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            word.push(character);
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
        .windows(2)
        .any(|pair| pair[0] == "git" && pair[1] == "commit")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MockProvider {
        calls: Mutex<Vec<String>>,
        response: Mutex<Option<Result<String, String>>>,
    }

    impl MockProvider {
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl OutsideVoiceProvider for Arc<MockProvider> {
        async fn review(&self, request: &ReviewRequest) -> Result<String, String> {
            self.calls.lock().unwrap().push(request.curated_brief());
            self.response
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| Ok("Disagreements: add a rollback test.".to_owned()))
        }
    }

    fn disclosure() -> ProviderDisclosure {
        ProviderDisclosure {
            provider: "anthropic".to_owned(),
            model: "claude-sonnet".to_owned(),
            same_family_as_primary: false,
        }
    }

    fn request(gate: ReviewGate) -> ReviewRequest {
        ReviewRequest::new(gate, "Ship a safe parser", "diff --git a/parser.rs")
    }

    #[tokio::test]
    async fn off_and_project_only_values_cannot_send_content() {
        let project = toml::Value::Table(toml::map::Map::from_iter([(
            "outside_voice".to_owned(),
            toml::Value::String("auto".to_owned()),
        )]));
        let layers = xai_grok_config::ConfigLayers::default();
        let resolution = resolve_mode(&layers, Some(&project));
        assert_eq!(resolution.mode, OutsideVoiceMode::Off);
        assert!(resolution.project_value_ignored);

        let provider = Arc::new(MockProvider::default());
        for gate in [
            ReviewGate::OnDemand,
            ReviewGate::PlanApproval,
            ReviewGate::PreCommit,
        ] {
            let outcome = match gate {
                ReviewGate::OnDemand => {
                    review_on_demand(resolution.mode, &provider, disclosure(), request(gate)).await
                }
                _ => {
                    review_automatic_gate(resolution.mode, &provider, disclosure(), request(gate))
                        .await
                }
            };
            assert_eq!(outcome, ReviewOutcome::SkippedDisabled);
        }
        assert!(provider.calls().is_empty());
    }

    #[tokio::test]
    async fn auto_runs_both_gates_and_on_runs_neither() {
        for (mode, expected_calls) in [(OutsideVoiceMode::On, 0), (OutsideVoiceMode::Auto, 2)] {
            let provider = Arc::new(MockProvider::default());
            for gate in [ReviewGate::PlanApproval, ReviewGate::PreCommit] {
                let outcome =
                    review_automatic_gate(mode, &provider, disclosure(), request(gate)).await;
                if mode == OutsideVoiceMode::Auto {
                    let ReviewOutcome::Completed(opinion) = outcome else {
                        panic!("auto gate should complete");
                    };
                    assert!(opinion.labeled().contains("second opinion"));
                    assert!(opinion.labeled().contains("Disagreements:"));
                } else {
                    assert_eq!(outcome, ReviewOutcome::SkippedGate);
                }
            }
            assert_eq!(provider.calls().len(), expected_calls);
        }
    }

    #[tokio::test]
    async fn curated_brief_excludes_main_conclusion_and_is_labeled() {
        let provider = Arc::new(MockProvider::default());
        let ReviewOutcome::Completed(_) = review_on_demand(
            OutsideVoiceMode::On,
            &provider,
            disclosure(),
            request(ReviewGate::OnDemand),
        )
        .await
        else {
            panic!("on-demand review should run")
        };
        let calls = provider.calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("Ship a safe parser"));
        assert!(calls[0].contains("diff --git"));
        assert!(calls[0].contains("read-only subagent"));
        assert!(!calls[0].contains("main agent"));
        assert!(!calls[0].contains("main conclusion"));
    }

    #[tokio::test]
    async fn workflow_and_swarm_verification_require_opt_in_and_selection() {
        async fn verify(workflow: bool) {
            let provider = Arc::new(MockProvider::default());
            let outcome = if workflow {
                review_workflow_verification(
                    OutsideVoiceMode::On,
                    crate::agent::profile::VerificationMode::Verifier,
                    &provider,
                    disclosure(),
                    request(ReviewGate::WorkflowVerification),
                )
                .await
            } else {
                review_swarm_verification(
                    OutsideVoiceMode::On,
                    crate::agent::profile::VerificationMode::Verifier,
                    &provider,
                    disclosure(),
                    request(ReviewGate::SwarmVerification),
                )
                .await
            };
            assert_eq!(outcome, ReviewOutcome::SkippedVerificationSelection);
            let outcome = if workflow {
                review_workflow_verification(
                    OutsideVoiceMode::On,
                    crate::agent::profile::VerificationMode::Both,
                    &provider,
                    disclosure(),
                    request(ReviewGate::WorkflowVerification),
                )
                .await
            } else {
                review_swarm_verification(
                    OutsideVoiceMode::On,
                    crate::agent::profile::VerificationMode::Both,
                    &provider,
                    disclosure(),
                    request(ReviewGate::SwarmVerification),
                )
                .await
            };
            assert!(matches!(outcome, ReviewOutcome::Completed(_)));
            assert_eq!(provider.calls().len(), 1);
        }
        verify(true).await;
        verify(false).await;
    }

    #[test]
    fn managed_layers_override_user_and_invalid_project_does_not_enable() {
        let mut layers = xai_grok_config::ConfigLayers::default();
        layers
            .user
            .as_table_mut()
            .unwrap()
            .insert("outside_voice".into(), "auto".into());
        layers
            .system_requirements
            .get_or_insert_with(|| toml::Value::Table(Default::default()))
            .as_table_mut()
            .unwrap()
            .insert("outside_voice".into(), "off".into());
        let project: toml::Value = toml::from_str("outside_voice = \"on\"").unwrap();
        let resolved = resolve_mode(&layers, Some(&project));
        assert_eq!(resolved.mode, OutsideVoiceMode::Off);
        assert!(resolved.project_value_ignored);
    }

    #[test]
    fn commit_recognizer_ignores_commit_message_prose() {
        assert!(command_contains_git_commit(
            "git add . && git commit -m 'ship'"
        ));
        assert!(command_contains_git_commit("env X=1 git commit --amend"));
        assert!(!command_contains_git_commit("echo 'git commit'"));
        assert!(!command_contains_git_commit("printf git\\ commit"));
    }
}
