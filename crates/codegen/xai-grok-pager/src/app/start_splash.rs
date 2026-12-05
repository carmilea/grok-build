//! Start-splash policy and wall-clock lifecycle. Session loading is owned by
//! the ordinary event loop and is never gated on this animation.

use std::time::{Duration, Instant};

use crate::render::subcell::{GlyphSet, GlyphSetOverride, detect_glyph_set};
use crate::theme::color_support::{self, ColorLevel};

pub(crate) const SPLASH_DURATION: Duration = Duration::from_millis(1200);
const VERSION_FILE: &str = "splash-version";
const LAST_RUN_VERSION_FILE: &str = "last-run-version";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SplashMode {
    Always,
    #[default]
    PerVersion,
    Never,
}

impl SplashMode {
    pub(crate) fn from_config(config: Option<&toml::Value>) -> Self {
        let value = config
            .and_then(|root| root.get("ui")?.get("splash"))
            .or_else(|| config.and_then(|root| root.get("splash")))
            .and_then(toml::Value::as_str);
        match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("always") => Self::Always,
            Some("never") => Self::Never,
            Some("per_version") => Self::PerVersion,
            _ => Self::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SkipConditions {
    pub output_is_terminal: bool,
    pub interactive: bool,
    pub quiet_startup: bool,
    pub no_color: bool,
    pub reduced_motion: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SkipReason {
    NonTerminal,
    NonInteractive,
    QuietStartup,
    NoColor,
    ReducedMotion,
    Disabled,
    AlreadyShownForVersion,
}

pub(crate) fn skip_reason(
    mode: SplashMode,
    conditions: SkipConditions,
    last_version: Option<&str>,
    current_version: &str,
) -> Option<SkipReason> {
    if !conditions.output_is_terminal {
        return Some(SkipReason::NonTerminal);
    }
    if !conditions.interactive {
        return Some(SkipReason::NonInteractive);
    }
    if conditions.quiet_startup {
        return Some(SkipReason::QuietStartup);
    }
    if conditions.no_color {
        return Some(SkipReason::NoColor);
    }
    if conditions.reduced_motion {
        return Some(SkipReason::ReducedMotion);
    }
    match mode {
        SplashMode::Always => None,
        SplashMode::Never => Some(SkipReason::Disabled),
        SplashMode::PerVersion if last_version == Some(current_version) => {
            Some(SkipReason::AlreadyShownForVersion)
        }
        SplashMode::PerVersion => None,
    }
}

#[derive(Debug)]
pub(crate) struct StartSplash {
    started_at: Instant,
    duration: Duration,
    pub(crate) glyphs: GlyphSet,
    pub(crate) color_level: ColorLevel,
}

impl StartSplash {
    pub(crate) fn start() -> Self {
        Self {
            started_at: Instant::now(),
            duration: configured_duration(),
            glyphs: detect_glyph_set(GlyphSetOverride::Auto),
            color_level: color_support::get(),
        }
    }

    #[cfg(test)]
    pub(crate) fn pinned_for_test() -> Self {
        Self {
            started_at: Instant::now(),
            duration: SPLASH_DURATION,
            glyphs: GlyphSet::Quadrants,
            color_level: ColorLevel::TrueColor,
        }
    }

    pub(crate) fn elapsed(&self) -> Duration {
        self.started_at.elapsed().min(self.duration)
    }

    pub(crate) fn finished(&self) -> bool {
        self.started_at.elapsed() >= self.duration
    }
}

fn configured_duration() -> Duration {
    if let Ok(raw) = std::env::var("GROK_TEST_SPLASH_DURATION_MS")
        && let Ok(millis) = raw.parse::<u64>()
    {
        return Duration::from_millis(millis.clamp(100, 60_000));
    }
    SPLASH_DURATION
}

pub(crate) fn config_bool(config: Option<&toml::Value>, key: &str) -> bool {
    config
        .and_then(|root| root.get("ui")?.get(key))
        .or_else(|| config.and_then(|root| root.get(key)))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false)
}

pub(crate) fn reduced_motion_from_env() -> bool {
    ["GROK_REDUCE_MOTION", "GROK_REDUCED_MOTION", "REDUCE_MOTION"]
        .into_iter()
        .any(|key| {
            std::env::var(key)
                .ok()
                .is_some_and(|value| env_bool(&value))
        })
}

fn env_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub(crate) fn last_splash_version() -> Option<String> {
    read_version_at(&version_path())
}

fn read_version_at(path: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

pub(crate) fn record_splash_version(version: &str) {
    write_version_at(&version_path(), version);
}

pub(crate) fn last_run_version() -> Option<String> {
    read_version_at(&version_path_for(LAST_RUN_VERSION_FILE))
}

pub(crate) fn record_last_run_version(version: &str) {
    write_version_at(&version_path_for(LAST_RUN_VERSION_FILE), version);
}

fn version_path_for(name: &str) -> std::path::PathBuf {
    xai_grok_shell::util::grok_home::grok_home().join(name)
}

fn write_version_at(path: &std::path::Path, version: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    if std::fs::write(&temporary, format!("{version}\n")).is_ok() {
        let _ = std::fs::rename(temporary, path);
    }
}

fn version_path() -> std::path::PathBuf {
    xai_grok_shell::util::grok_home::grok_home().join(VERSION_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ELIGIBLE: SkipConditions = SkipConditions {
        output_is_terminal: true,
        interactive: true,
        quiet_startup: false,
        no_color: false,
        reduced_motion: false,
    };

    #[test]
    fn every_automatic_skip_condition_wins_over_always() {
        for (conditions, expected) in [
            (
                SkipConditions {
                    output_is_terminal: false,
                    ..ELIGIBLE
                },
                SkipReason::NonTerminal,
            ),
            (
                SkipConditions {
                    interactive: false,
                    ..ELIGIBLE
                },
                SkipReason::NonInteractive,
            ),
            (
                SkipConditions {
                    quiet_startup: true,
                    ..ELIGIBLE
                },
                SkipReason::QuietStartup,
            ),
            (
                SkipConditions {
                    no_color: true,
                    ..ELIGIBLE
                },
                SkipReason::NoColor,
            ),
            (
                SkipConditions {
                    reduced_motion: true,
                    ..ELIGIBLE
                },
                SkipReason::ReducedMotion,
            ),
        ] {
            assert_eq!(
                skip_reason(SplashMode::Always, conditions, None, "1.2.3"),
                Some(expected)
            );
        }
    }

    #[test]
    fn mode_and_version_policy_is_deterministic() {
        assert_eq!(skip_reason(SplashMode::Always, ELIGIBLE, None, "1"), None);
        assert_eq!(
            skip_reason(SplashMode::Never, ELIGIBLE, None, "1"),
            Some(SkipReason::Disabled)
        );
        assert_eq!(
            skip_reason(SplashMode::PerVersion, ELIGIBLE, Some("1"), "1"),
            Some(SkipReason::AlreadyShownForVersion)
        );
        assert_eq!(
            skip_reason(SplashMode::PerVersion, ELIGIBLE, Some("1"), "2"),
            None
        );
        assert_eq!(SplashMode::default(), SplashMode::PerVersion);
    }

    #[test]
    fn config_accepts_ui_and_top_level_keys() {
        let ui: toml::Value =
            toml::from_str("[ui]\nsplash = 'always'\nquiet_startup = true\n").unwrap();
        assert_eq!(SplashMode::from_config(Some(&ui)), SplashMode::Always);
        assert!(config_bool(Some(&ui), "quiet_startup"));
        let root: toml::Value =
            toml::from_str("splash = 'never'\nreduced_motion = true\n").unwrap();
        assert_eq!(SplashMode::from_config(Some(&root)), SplashMode::Never);
        assert!(config_bool(Some(&root), "reduced_motion"));
        let empty = toml::Value::Table(Default::default());
        assert_eq!(
            SplashMode::from_config(Some(&empty)),
            SplashMode::PerVersion
        );
    }

    #[test]
    fn per_version_marker_round_trips_and_ignores_empty_files() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("state").join(VERSION_FILE);
        assert_eq!(read_version_at(&path), None);
        write_version_at(&path, "1.2.3");
        assert_eq!(read_version_at(&path).as_deref(), Some("1.2.3"));
        std::fs::write(&path, " \n").unwrap();
        assert_eq!(read_version_at(&path), None);
    }

    #[test]
    fn reduced_motion_values_are_explicit() {
        for value in ["1", "true", "TRUE", "yes", "on"] {
            assert!(env_bool(value), "{value}");
        }
        for value in ["", "0", "false", "off", "unexpected"] {
            assert!(!env_bool(value), "{value}");
        }
    }
}
