//! Generic startup warnings displayed on the welcome screen.
//!
//! Any subsystem (terminal diagnostics, auth, config migration, etc.) can produce [`StartupWarning`]s.

pub(crate) const DOCTOR_ACTION: &str = "Run /doctor for details and fixes.";

/// Print the informational header before entering the alternate screen. No discovery in this
/// path performs network I/O; resource discovery uses the same local trust gates as `gz inspect`.
pub async fn emit_session_header(
    config: &xai_grok_shell::agent::config::Config,
    cwd: &std::path::Path,
) {
    let current_version = xai_grok_version::VERSION;
    let previous_version = crate::app::start_splash::last_run_version();
    crate::app::start_splash::record_last_run_version(current_version);
    if config.cli.quiet_startup == Some(true) {
        return;
    }
    let theme = crate::theme::Theme::current();
    if crate::theme::color_support::get() == crate::theme::color_support::ColorLevel::None {
        eprintln!("Grokzilla {current_version}");
    } else if let ratatui::style::Color::Rgb(red, green, blue) = theme.accent_model {
        use std::io::Write as _;
        let mut stderr = std::io::stderr();
        let _ = crossterm::queue!(
            stderr,
            crossterm::style::SetForegroundColor(crossterm::style::Color::Rgb {
                r: red,
                g: green,
                b: blue,
            })
        );
        let _ = write!(stderr, "Grokzilla {current_version}");
        let _ = crossterm::queue!(stderr, crossterm::style::ResetColor);
        let _ = writeln!(stderr);
    } else {
        eprintln!("Grokzilla {current_version}");
    }
    if previous_version.as_deref() != Some(current_version) {
        let cached = xai_grok_shell::util::changelog::ChangelogManager::new().cached();
        let bullets = xai_grok_shell::util::changelog::bullets_from_entries(
            cached.entries.as_deref().unwrap_or_default(),
            3,
        );
        if !bullets.is_empty() {
            eprintln!(
                "since {}:",
                previous_version.as_deref().unwrap_or("first run")
            );
            for bullet in bullets {
                eprintln!("  • {bullet}");
            }
        }
    }
    match config.resolve_profile() {
        Ok(profile) => {
            if let Some(primary) = profile
                .roles
                .get(&xai_grok_shell::agent::profile::ModelRole::Primary)
            {
                let behavior = profile.behavior.as_deref().unwrap_or("default");
                let harness = config
                    .behaviors
                    .get(behavior)
                    .and_then(|behavior| behavior.harness)
                    .map(|value| format!("{value:?}").to_ascii_lowercase())
                    .unwrap_or_else(|| "standard".to_owned());
                eprintln!(
                    "mode: {} · model: {} · behavior: {behavior} · harness: {harness}",
                    profile.mode.as_str(),
                    primary.model
                );
                let overridden = profile
                    .roles
                    .iter()
                    .filter(|(role, assignment)| {
                        **role != xai_grok_shell::agent::profile::ModelRole::Primary
                            && assignment.model != primary.model
                    })
                    .map(|(role, assignment)| format!("{role:?}={}", assignment.model))
                    .collect::<Vec<_>>();
                if !overridden.is_empty() {
                    eprintln!("roles: {}", overridden.join(", "));
                }
            }
            if let Some(reason) = profile.credential_fallback.as_deref() {
                eprintln!("model fallback: {reason}");
            }
            if let Some(outside_voice) = profile.outside_voice.as_deref()
                && outside_voice != "off"
            {
                eprintln!("outside voice: {outside_voice}");
            }
        }
        Err(error) => eprintln!("warning: profile resolution failed: {error}"),
    }
    for line in xai_grok_shell::inspect::startup_resource_lines(cwd).await {
        eprintln!("{line}");
    }
    eprintln!("folder: {} · context: 0% · cost: $0.0000", cwd.display());
}

pub fn emit_no_model_guidance() {
    eprintln!(
        "No model has usable credentials. Sign in with `gz login`, or supply an API key with `gz login --provider <id> --api-key-stdin`."
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActionableStartupWarning {
    warning: StartupWarning,
    ids: Vec<crate::diagnostics::DiagnosticId>,
}

impl ActionableStartupWarning {
    pub(crate) fn new(
        severity: WarningSeverity,
        message: impl Into<String>,
        ids: impl IntoIterator<Item = crate::diagnostics::DiagnosticId>,
    ) -> Self {
        let ids = ids.into_iter().collect::<Vec<_>>();
        assert!(
            !ids.is_empty(),
            "doctor-linked startup notice requires an ID"
        );
        Self {
            warning: StartupWarning {
                severity,
                message: message.into(),
                action: Some(DOCTOR_ACTION.to_owned()),
            },
            ids,
        }
    }

    #[cfg(test)]
    pub(crate) fn ids(&self) -> &[crate::diagnostics::DiagnosticId] {
        &self.ids
    }

    pub(crate) fn into_warning(self) -> StartupWarning {
        self.warning
    }
}

/// A non-fatal startup warning from any subsystem.
/// This is a **display contract only**: the subsystem formats the message and optional action hint.
/// Actionable diagnostic notices link to `/doctor`, which owns detailed evidence and remediation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupWarning {
    /// Severity controls rendering color (yellow for warnings, dim for info).
    pub severity: WarningSeverity,
    /// Short, user-facing message (fits in ~60 columns).
    pub message: String,
    /// Optional action hint (e.g. "Run /doctor for details and fixes.").
    pub action: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarningSeverity {
    /// Rendered in warning color (yellow). Something is misconfigured.
    Warning,
    /// Rendered in dim/gray. Informational, not actionable.
    Info,
}

/// Pick the warning the single-slot welcome banner shows: the first `Warning`-severity entry, else the last entry.
/// A plain `first()` would let an old Info at index 0 hide a Warning pushed behind it. A Warning-less list falls
/// back to the last entry because the newest Info is direct feedback on what the user just did.
pub fn banner_warning(warnings: &[StartupWarning]) -> Option<&StartupWarning> {
    warnings
        .iter()
        .find(|w| w.severity == WarningSeverity::Warning)
        .or_else(|| warnings.last())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(severity: WarningSeverity, message: &str) -> StartupWarning {
        StartupWarning {
            severity,
            message: message.to_owned(),
            action: None,
        }
    }

    #[test]
    fn banner_warning_empty_is_none() {
        assert!(banner_warning(&[]).is_none());
    }

    #[test]
    fn banner_warning_lone_info_shows() {
        let list = [entry(WarningSeverity::Info, "info note")];
        assert_eq!(banner_warning(&list).unwrap().message, "info note");
    }

    #[test]
    fn banner_warning_runtime_pushed_warning_displaces_info() {
        // An Info entry holds index 0 (e.g. a Claude import result).
        // A Warning pushed later (e.g. "Not inside a git repository") must still win the single banner slot.
        let list = [
            entry(WarningSeverity::Info, "info note"),
            entry(WarningSeverity::Warning, "real problem"),
        ];
        assert_eq!(banner_warning(&list).unwrap().message, "real problem");
    }

    #[test]
    fn banner_warning_runtime_pushed_info_displaces_earlier_info() {
        // Warning-less list: a later Info push is direct feedback on a user action (e.g. a Claude import result) and wins over an older Info.
        let list = [
            entry(WarningSeverity::Info, "info note"),
            entry(WarningSeverity::Info, "import result"),
        ];
        assert_eq!(banner_warning(&list).unwrap().message, "import result");
    }

    #[test]
    fn banner_warning_first_warning_wins_among_warnings() {
        let list = [
            entry(WarningSeverity::Warning, "first"),
            entry(WarningSeverity::Warning, "second"),
            entry(WarningSeverity::Info, "info note"),
        ];
        assert_eq!(banner_warning(&list).unwrap().message, "first");
    }
}
