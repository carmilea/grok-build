use super::persist::update_config;
use crate::agent::config::Feature;
use anyhow::{Context, Result};
use std::path::Path;
use std::str::FromStr;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::UNIX_EPOCH;
use xai_grok_config::fs_atomic::BoundDest;

// --------------------------------------------------------------------------- Settings helpers: typed disk-write wrappers for each setting
// All route through `update_config`, then `merge_section`, then `save_config` ---------------------------------------------------------------------------

// Process-wide cache for `[ui].follow_up_behavior == "steer"`. The shell agent is a separate process from the pager, so an in-process atomic updated in the pager never reaches the turn loop
// Key the cache on config.toml mtime instead A live settings write invalidates on the next safe-point drain (cheap stat; full parse only when the file changed) 0 = unknown, 1 = queue, 2 = steer.
const FOLLOW_UP_CACHE_UNKNOWN: u8 = 0;
const FOLLOW_UP_CACHE_QUEUE: u8 = 1;
const FOLLOW_UP_CACHE_STEER: u8 = 2;
static FOLLOW_UP_STEER_CACHE: AtomicU8 = AtomicU8::new(FOLLOW_UP_CACHE_UNKNOWN);
static FOLLOW_UP_STEER_MTIME_NS: AtomicU64 = AtomicU64::new(0);

/// Nanoseconds since epoch for the user `config.toml` mtime, or 0 if missing.
fn follow_up_config_mtime_ns() -> u64 {
    let path = crate::util::grok_home::grok_home().join("config.toml");
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// Update the hot-path Steer cache (same-process tests / after a local write).
pub fn set_follow_up_steer_cache(steer: bool) {
    FOLLOW_UP_STEER_CACHE.store(
        if steer {
            FOLLOW_UP_CACHE_STEER
        } else {
            FOLLOW_UP_CACHE_QUEUE
        },
        Ordering::Relaxed,
    );
    FOLLOW_UP_STEER_MTIME_NS.store(follow_up_config_mtime_ns(), Ordering::Relaxed);
}

/// Resolve the profile-layer `mid_turn_input` (`follow_up` | `steer`) to the legacy Queue/Steer value.
/// The legacy UI key remains the fallback, preserving Queue when neither setting is present.
pub fn follow_up_behavior_from_config(config: &crate::agent::config::Config) -> &'static str {
    match config.resolve_profile() {
        Ok(profile) => match profile.mid_turn_input.as_deref() {
            Some("steer") => "steer",
            Some("follow_up") => "queue",
            _ => config.ui.follow_up_behavior(),
        },
        Err(_) => config.ui.follow_up_behavior(),
    }
}

/// Disk-read entry point shared by the pager and shell, including profile-layer behavior resolution.
pub fn resolved_follow_up_behavior() -> String {
    match crate::config::load_effective_config() {
        Ok(root) => crate::agent::config::Config::new_from_toml_cfg(&root)
            .ok()
            .map(|config| follow_up_behavior_from_config(&config).to_string())
            .unwrap_or_else(|| "queue".to_string()),
        Err(_) => "queue".to_string(),
    }
}

/// Whether Steer is enabled in this process. Hits disk only when the cache is cold or the `config.toml` mtime has changed since the last resolve.
/// That lets the pager toggle Follow-up behavior live without restarting the shell agent. A failed effective-config load does not pin Queue: the previous cache is kept, or a cold failure returns false for this call only.
/// The cold failure writes neither QUEUE nor the mtime.
pub async fn follow_up_steer_enabled() -> bool {
    let mtime = follow_up_config_mtime_ns();
    let cached_mtime = FOLLOW_UP_STEER_MTIME_NS.load(Ordering::Relaxed);
    let cached = FOLLOW_UP_STEER_CACHE.load(Ordering::Relaxed);
    if cached != FOLLOW_UP_CACHE_UNKNOWN && mtime != 0 && mtime == cached_mtime {
        return cached == FOLLOW_UP_CACHE_STEER;
    }
    let root = match crate::config::load_effective_config() {
        Ok(root) => root,
        Err(_) => {
            // Transient load failure: do not cache Queue against this mtime.
            if cached != FOLLOW_UP_CACHE_UNKNOWN {
                return cached == FOLLOW_UP_CACHE_STEER;
            }
            return false;
        }
    };
    let enabled = crate::agent::config::Config::new_from_toml_cfg(&root)
        .map(|config| follow_up_behavior_from_config(&config) == "steer")
        .unwrap_or_else(|_| {
            super::load::load_config_from_toml(&root)
                .ui
                .follow_up_steer_enabled()
        });
    FOLLOW_UP_STEER_CACHE.store(
        if enabled {
            FOLLOW_UP_CACHE_STEER
        } else {
            FOLLOW_UP_CACHE_QUEUE
        },
        Ordering::Relaxed,
    );
    FOLLOW_UP_STEER_MTIME_NS.store(mtime, Ordering::Relaxed);
    enabled
}

/// Persist `[ui].compact_mode` via `update_config`.
pub async fn set_compact_mode(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.compact_mode = value).await
}

/// Persist `[ui].show_timestamps` via `update_config`.
/// `UiConfig::show_timestamps` is `Option<bool>` (pager-side `None` means "use default"), so we wrap.
pub async fn set_show_timestamps(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.show_timestamps = Some(value)).await
}

/// Persist `[ui].show_timeline` via `update_config`.
/// The `Option<bool>` shape matches `show_timestamps`.
pub async fn set_show_timeline(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.show_timeline = Some(value)).await
}

pub async fn set_page_flip_on_send(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.page_flip_on_send = Some(value)).await
}

pub async fn set_confirm_before_rewind(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.confirm_before_rewind = Some(value)).await
}

pub async fn set_dashboard_preview(value: bool) -> Result<()> {
    rewrite_user_config_locked("dashboard preview", move |path| {
        write_dashboard_preview(
            path,
            value,
            crate::util::config::persist::atomic_write_follow_bound,
        )
    })
    .await
}

pub(super) fn write_dashboard_preview(
    path: &Path,
    value: bool,
    write: impl FnOnce(&Path, &BoundDest, &str) -> std::io::Result<()>,
) -> Result<()> {
    rewrite_user_config_table(path, "dashboard preview", write, |root| {
        let ui = root
            .entry("ui".to_owned())
            .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
            .as_table_mut()
            .with_context(|| format!("{} [ui] must be a table", path.display()))?;
        ui.insert("dashboard_preview".to_owned(), toml::Value::Boolean(value));
        Ok(())
    })
}

/// Run a raw-table rewrite of the user `config.toml` under the config write guard.
/// For keys `update_config` cannot express (a deletion, or a table `save_config_locked` does not merge).
async fn rewrite_user_config_locked(
    what: &'static str,
    rewrite: impl FnOnce(&Path) -> Result<()> + Send + 'static,
) -> Result<()> {
    let guard = crate::util::config::persist::lock_config_writes()
        .await
        .map_err(|error| anyhow::anyhow!("lock config.toml to save {what}: {error}"))?;
    guard
        .run_blocking(move || rewrite(&crate::util::config::mcp::user_config_path()))
        .await
        .map_err(|error| anyhow::anyhow!("{what} persistence task failed: {error}"))?
}

/// Read `path`, hand its root table to `edit`, and publish the result with `write`; `what` names the setting in every error.
fn rewrite_user_config_table(
    path: &Path,
    what: &str,
    write: impl FnOnce(&Path, &BoundDest, &str) -> std::io::Result<()>,
    edit: impl FnOnce(&mut toml::map::Map<String, toml::Value>) -> Result<()>,
) -> Result<()> {
    let (destination, content) = crate::util::config::persist::read_follow_bound(path)
        .map_err(|error| anyhow::anyhow!("read {} to save {what}: {error}", path.display()))?;
    let mut document =
        crate::util::config::persist::parse_existing_config_toml(&content).map_err(|error| {
            anyhow::anyhow!(
                "parse {} to save {what}: {}",
                path.display(),
                xai_grok_config::toml_error_detail(&content, &error)
            )
        })?;
    let root = document
        .as_table_mut()
        .with_context(|| format!("{} must contain a TOML table", path.display()))?;
    edit(root)?;
    let content = toml::to_string_pretty(&document)
        .map_err(|error| anyhow::anyhow!("serialize {} for {what}: {error}", path.display()))?;
    write(path, &destination, &content)
        .map_err(|error| anyhow::anyhow!("write {} to save {what}: {error}", path.display()))
}

/// Persist `[ui].combine_queued_prompts` via `update_config`.
pub async fn set_combine_queued_prompts(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.combine_queued_prompts = Some(value)).await
}

/// Persist the user-only outside-voice opt-in without merging project configuration.
pub async fn set_outside_voice(value: String) -> Result<()> {
    crate::outside_voice::OutsideVoiceMode::from_str(&value).map_err(anyhow::Error::msg)?;
    rewrite_user_config_locked("outside voice", move |path| {
        rewrite_user_config_table(
            path,
            "outside voice",
            crate::util::config::persist::atomic_write_follow_bound,
            |root| {
                root.insert("outside_voice".to_owned(), toml::Value::String(value));
                Ok(())
            },
        )
    })
    .await
}

/// Persist `[ui].follow_up_behavior` (`"queue"` | `"steer"`).
pub async fn set_follow_up_behavior(value: String) -> Result<()> {
    // Keep the hot-path cache in sync before the disk write returns.
    set_follow_up_steer_cache(value == "steer");
    update_config(|cfg| cfg.ui.follow_up_behavior = Some(value)).await
}

/// Persist `[ui].simple_mode` via `update_config`.
/// The `Option<bool>` shape matches `show_timestamps`.
pub async fn set_simple_mode(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.simple_mode = Some(value)).await
}

/// Persist `[ui.contextual_hints].undo` via `update_config`.
/// The nested struct stays out of `config.toml` until a tip is toggled (`skip_serializing_if`).
pub async fn set_contextual_hint_undo(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.contextual_hints.undo = Some(value)).await
}

/// Persist `[ui.contextual_hints].plan_mode` via `update_config`.
pub async fn set_contextual_hint_plan_mode(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.contextual_hints.plan_mode = Some(value)).await
}

/// Persist `[ui.contextual_hints].image_input` via `update_config`.
pub async fn set_contextual_hint_image_input(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.contextual_hints.image_input = Some(value)).await
}

/// Persist `[ui.contextual_hints].send_now` via `update_config`.
pub async fn set_contextual_hint_send_now(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.contextual_hints.send_now = Some(value)).await
}

/// Persist `[ui.contextual_hints].small_screen` via `update_config`.
pub async fn set_contextual_hint_small_screen(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.contextual_hints.small_screen = Some(value)).await
}

/// Persist `[ui.contextual_hints].word_select` via `update_config`.
pub async fn set_contextual_hint_word_select(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.contextual_hints.word_select = Some(value)).await
}

/// Persist `[ui.contextual_hints].export_copy` via `update_config`.
pub async fn set_contextual_hint_export_copy(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.contextual_hints.export_copy = Some(value)).await
}

/// Persist `[ui.contextual_hints].ssh_wrap` via `update_config`.
pub async fn set_contextual_hint_ssh_wrap(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.contextual_hints.ssh_wrap = Some(value)).await
}

/// Persist `[ui].theme` via `update_config`.
/// Caller must pass the canonical theme name (`groknight`, `tokyonight`, `auto`, etc.).
pub async fn set_theme(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.theme = Some(value)).await
}

/// Persist `[ui].auto_dark_theme` via `update_config`.
/// `UiConfig::auto_dark_theme` is `Option<String>` holding a canonical theme name.
/// The pager's `load_auto_theme_config` filter rejects `auto` at read time to prevent a circular reference.
pub async fn set_auto_dark_theme(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.auto_dark_theme = Some(value)).await
}

/// Persist `[ui].auto_light_theme` via `update_config`.
/// The shape matches [`set_auto_dark_theme`].
pub async fn set_auto_light_theme(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.auto_light_theme = Some(value)).await
}

/// Persist non-secret provider/model metadata after an API-key login. The credential itself is
/// accepted only by `xai_grok_login::provider_api_key::store_provider_api_key`.
pub async fn persist_provider_login(
    provider: String,
    base_url: String,
    model: String,
    env_key: Option<String>,
    api_backend: String,
    auth_scheme: String,
) -> Result<()> {
    rewrite_user_config_locked("provider API-key login", move |path| {
        write_provider_login(
            path,
            &provider,
            &base_url,
            &model,
            env_key.as_deref(),
            &api_backend,
            &auth_scheme,
            crate::util::config::persist::atomic_write_follow_bound,
        )
    })
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_provider_login(
    path: &Path,
    provider: &str,
    base_url: &str,
    model: &str,
    env_key: Option<&str>,
    api_backend: &str,
    auth_scheme: &str,
    write: impl FnOnce(&Path, &BoundDest, &str) -> std::io::Result<()>,
) -> Result<()> {
    rewrite_user_config_table(path, "provider API-key login", write, |root| {
        let providers = root
            .entry("model_providers".to_owned())
            .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
            .as_table_mut()
            .context("[model_providers] must be a table")?;
        let provider_table = providers
            .entry(provider.to_owned())
            .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
            .as_table_mut()
            .context("model provider entry must be a table")?;
        provider_table.insert("base_url".into(), base_url.into());
        provider_table.insert("credential_provider".into(), provider.into());
        provider_table.insert("default_model".into(), model.into());
        provider_table.insert("api_backend".into(), api_backend.into());
        if let Some(env_key) = env_key {
            provider_table.insert("env_key".into(), env_key.into());
        }

        let models = root
            .entry("model".to_owned())
            .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
            .as_table_mut()
            .context("[model] must be a table")?;
        let model_table = models
            .entry(model.to_owned())
            .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
            .as_table_mut()
            .context("model entry must be a table")?;
        model_table.insert("model".into(), model.into());
        model_table.insert("model_family".into(), provider.into());
        model_table.insert("model_provider".into(), provider.into());
        model_table.insert("api_backend".into(), api_backend.into());
        model_table.insert("auth_scheme".into(), auth_scheme.into());
        model_table
            .entry("context_window")
            .or_insert_with(|| toml::Value::Integer(200_000));

        let has_primary = root
            .get("roles")
            .and_then(toml::Value::as_table)
            .and_then(|roles| roles.get("primary"))
            .is_some();
        let has_legacy_default = root
            .get("models")
            .and_then(toml::Value::as_table)
            .and_then(|models| models.get("default"))
            .is_some();
        if !has_primary && !has_legacy_default {
            let roles = root
                .entry("roles".to_owned())
                .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
                .as_table_mut()
                .context("[roles] must be a table")?;
            roles.insert("primary".into(), model.into());
        }
        Ok(())
    })
}

/// Maximum length (in bytes) accepted by [`set_default_model`].
/// It defends against callers bypassing catalog validation.
pub const MAX_DEFAULT_MODEL_LEN: usize = 256;

/// Persist `[models].default`. This is the only sanctioned writer of `models.default`. It routes through [`super::campaigns::persist_models_default`] so a user pick always dismisses an active campaign.
/// Do not persist `models.default` via raw `update_config`, or a campaign would keep overriding the user's choice. Caller must validate `value` against the model catalog first.
/// Empty string clears the field (falls back to remote/built-in default). Length over [`MAX_DEFAULT_MODEL_LEN`] returns `Err`.
pub async fn set_default_model(value: String) -> Result<()> {
    super::campaigns::persist_models_default(
        if value.is_empty() { None } else { Some(value) },
        None,
    )
    .await
}

pub(super) fn write_profile_setting(
    path: &Path,
    key: &'static str,
    value: String,
    write: impl FnOnce(&Path, &BoundDest, &str) -> std::io::Result<()>,
) -> Result<()> {
    rewrite_user_config_table(path, key, write, |root| {
        if key == "compaction_strategy" {
            let compaction = root
                .entry("compaction".to_owned())
                .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
                .as_table_mut()
                .context("[compaction] must be a table")?;
            compaction.insert("strategy".to_owned(), toml::Value::String(value));
        } else if value.is_empty() && matches!(key, "default_profile" | "default_mode") {
            root.remove(key);
        } else {
            root.insert(key.to_owned(), toml::Value::String(value));
        }
        Ok(())
    })
}

/// Persist the default execution profile. Empty restores the built-in `default` profile.
pub async fn set_default_profile(value: String) -> Result<()> {
    if value.chars().any(char::is_whitespace) {
        anyhow::bail!("default profile cannot contain whitespace");
    }
    rewrite_user_config_locked("default profile", move |path| {
        write_profile_setting(
            path,
            "default_profile",
            value,
            crate::util::config::persist::atomic_write_follow_bound,
        )
    })
    .await
}

/// Persist the default agent mode. Empty restores the built-in `default` mode.
pub async fn set_default_mode(value: String) -> Result<()> {
    if value.chars().any(char::is_whitespace) {
        anyhow::bail!("default mode cannot contain whitespace");
    }
    rewrite_user_config_locked("default mode", move |path| {
        write_profile_setting(
            path,
            "default_mode",
            value,
            crate::util::config::persist::atomic_write_follow_bound,
        )
    })
    .await
}

/// Persist `[compaction].strategy` after checking the closed strategy registry.
pub async fn set_compaction_strategy(value: String) -> Result<()> {
    let strategy = xai_grok_compaction::CompactionStrategy::parse(&value)
        .ok_or_else(|| anyhow::anyhow!("unknown compaction strategy `{value}`"))?;
    rewrite_user_config_locked("compaction strategy", move |path| {
        write_profile_setting(
            path,
            "compaction_strategy",
            strategy.as_str().to_owned(),
            crate::util::config::persist::atomic_write_follow_bound,
        )
    })
    .await
}

/// Persist the orchestration launch policy (`explicit`, `ask`, or `auto`).
pub async fn set_orchestration(value: String) -> Result<()> {
    if !matches!(value.as_str(), "explicit" | "ask" | "auto") {
        anyhow::bail!("unknown orchestration mode `{value}`");
    }
    rewrite_user_config_locked("orchestration", move |path| {
        write_profile_setting(
            path,
            "orchestration",
            value,
            crate::util::config::persist::atomic_write_follow_bound,
        )
    })
    .await
}

/// Persist a canonical `[roles]` model assignment. `"inherit"` explicitly selects the primary model.
pub async fn set_model_role(role: crate::agent::profile::ModelRole, value: String) -> Result<()> {
    if role == crate::agent::profile::ModelRole::Primary {
        return set_default_model(value).await;
    }
    if value.len() > MAX_DEFAULT_MODEL_LEN || (value != "inherit" && value.trim().is_empty()) {
        anyhow::bail!("invalid model role assignment");
    }
    rewrite_user_config_locked("model role", move |path| {
        write_model_role(
            path,
            role,
            value,
            crate::util::config::persist::atomic_write_follow_bound,
        )
    })
    .await
}

pub(super) fn write_model_role(
    path: &Path,
    role: crate::agent::profile::ModelRole,
    value: String,
    write: impl FnOnce(&Path, &BoundDest, &str) -> std::io::Result<()>,
) -> Result<()> {
    let key = role
        .setting_key()
        .and_then(|path| path.strip_prefix("roles."))
        .map(str::to_owned)
        .context("role is not individually configurable")?;
    rewrite_user_config_table(path, "model role", write, |root| {
        let roles = root
            .entry("roles".to_owned())
            .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
            .as_table_mut()
            .with_context(|| format!("{} [roles] must be a table", path.display()))?;
        if value != "inherit"
            && let Some(existing) = roles.get_mut(&key).and_then(toml::Value::as_table_mut)
        {
            existing.insert("model".to_owned(), toml::Value::String(value));
        } else {
            roles.insert(key, toml::Value::String(value));
        }
        Ok(())
    })
}

/// Persist `[privacy].privacy_banner_acked` (RFC 3339 UTC dismiss time).
pub async fn set_privacy_banner_acked(acked_at_rfc3339: String) -> Result<()> {
    update_config(|cfg| {
        cfg.privacy.privacy_banner_acked = Some(acked_at_rfc3339);
    })
    .await
}

/// Persist `[telemetry].trace_upload`.
pub async fn set_trace_upload(value: bool) -> Result<()> {
    update_config(|cfg| {
        cfg.telemetry.trace_upload = Some(value);
    })
    .await
}

/// Persist `[features].feedback_trace_card`.
pub async fn set_feedback_trace_card(value: bool) -> Result<()> {
    update_config(|cfg| {
        cfg.features.feedback_trace_card = Some(value);
    })
    .await
}

/// Persist or remove a registry `[features]` key in the user `config.toml`.
/// `None` deletes the key so the remote and default tiers apply again.
pub async fn set_feature_override(feature: Feature, value: Option<bool>) -> Result<()> {
    rewrite_user_config_locked(feature.path(), move |path| {
        write_feature_override(
            path,
            feature,
            value,
            crate::util::config::persist::atomic_write_follow_bound,
        )
    })
    .await
}

pub(super) fn write_feature_override(
    path: &Path,
    feature: Feature,
    value: Option<bool>,
    write: impl FnOnce(&Path, &BoundDest, &str) -> std::io::Result<()>,
) -> Result<()> {
    rewrite_user_config_table(path, feature.path(), write, |root| {
        match value {
            Some(flag) => {
                let features = root
                    .entry("features".to_owned())
                    .or_insert_with(|| toml::Value::Table(toml::map::Map::new()))
                    .as_table_mut()
                    .with_context(|| format!("{} [features] must be a table", path.display()))?;
                features.insert(feature.key().to_owned(), toml::Value::Boolean(flag));
            }
            None => {
                let table = root.get_mut("features").and_then(toml::Value::as_table_mut);
                if let Some(features) = table {
                    features.remove(feature.key());
                    if features.is_empty() {
                        root.remove("features");
                    }
                }
            }
        }
        Ok(())
    })
}

/// Persist `[ui].fork_secondary_model` via `update_config`. Caller must validate against the model catalog. Empty string restores the built-in default. A length over [`MAX_DEFAULT_MODEL_LEN`] returns `Err`.
pub async fn set_fork_secondary_model(value: String) -> Result<()> {
    if value.len() > MAX_DEFAULT_MODEL_LEN {
        anyhow::bail!(
            "fork_secondary_model name too long ({} > {} bytes)",
            value.len(),
            MAX_DEFAULT_MODEL_LEN
        );
    }
    update_config(|cfg| {
        cfg.ui.fork_secondary_model = if value.is_empty() {
            crate::models::default_model().to_string()
        } else {
            value
        };
    })
    .await
}

/// Bounds for [`set_max_thoughts_width`].
/// They mirror the pager's registry consts; a CI test pins the agreement.
const MAX_THOUGHTS_WIDTH_SHELL_MIN: i64 = 40;
const MAX_THOUGHTS_WIDTH_SHELL_MAX: i64 = 500;

/// Persist `[ui].max_thoughts_width` via `update_config`.
/// Defensively clamps to `[40, 500]` at the shell boundary.
pub async fn set_max_thoughts_width(value: i64) -> Result<()> {
    let clamped = value.clamp(MAX_THOUGHTS_WIDTH_SHELL_MIN, MAX_THOUGHTS_WIDTH_SHELL_MAX) as u16;
    update_config(|cfg| cfg.ui.max_thoughts_width = clamped).await
}

/// Persist `[ui].scroll_speed` via `update_config`.
/// Defensively clamps to `[1, 100]` at the shell boundary.
pub async fn set_scroll_speed(value: i64) -> Result<()> {
    let clamped = value.clamp(1, 100) as u8;
    update_config(|cfg| cfg.ui.scroll_speed = Some(clamped)).await
}

/// Persist `[ui].scroll_mode` (`auto` | `wheel` | `trackpad`) via `update_config`.
pub async fn set_scroll_mode(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.scroll_mode = Some(value)).await
}

/// Persist `[ui].invert_scroll` via `update_config`.
pub async fn set_invert_scroll(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.invert_scroll = Some(value)).await
}

/// Persist `[ui.display_refresh].auto_cadence_enabled` via `update_config`.
/// It writes only the nested field and does not replace the whole `display_refresh` object.
pub async fn set_display_refresh_auto_cadence(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.display_refresh.auto_cadence_enabled = Some(value)).await
}

/// Persist `[ui].scroll_lines` via `update_config`.
/// Defensively clamps to `[1, 10]` at the shell boundary.
pub async fn set_scroll_lines(value: i64) -> Result<()> {
    let clamped = value.clamp(1, 10) as u8;
    update_config(|cfg| cfg.ui.scroll_lines = Some(clamped)).await
}

/// Persist `[ui].vim_mode` via `update_config`.
pub async fn set_vim_mode(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.vim_mode = Some(value)).await
}

/// Persist `[ui].remember_tool_approvals` via `update_config`.
pub async fn set_remember_tool_approvals(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.remember_tool_approvals = Some(value)).await
}

/// Persist `[ui].show_thinking_blocks` via `update_config`.
pub async fn set_show_thinking_blocks(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.show_thinking_blocks = Some(value)).await
}

/// Persist `[ui].prompt_suggestions` via `update_config`.
pub async fn set_prompt_suggestions(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.prompt_suggestions = Some(value)).await
}

/// Persist `[toolset.ask_user_question].timeout_enabled` via `update_config` (the user tier of the shell's tiered resolver).
/// The effective value is re-resolved at agent build.
pub async fn set_ask_user_question_timeout_enabled(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ask_user_question.timeout_enabled = Some(value)).await
}

/// Persist `[ui].group_tool_verbs` via `update_config`.
pub async fn set_group_tool_verbs(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.group_tool_verbs = Some(value)).await
}

/// Persist `[ui].collapsed_edit_blocks` via `update_config`.
pub async fn set_collapsed_edit_blocks(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.collapsed_edit_blocks = Some(value)).await
}

/// Persist `[ui].keep_text_selection` (`flash` | `hold` | `word_select`).
/// Clears the legacy `selection_highlight_duration_ms` and the retired `double_click_action` keys it supersedes so the two can never drift.
/// This makes any Settings write a one-shot disk migration away from the legacy keys.
pub async fn set_keep_text_selection(value: String) -> Result<()> {
    update_config(|cfg| {
        cfg.ui.keep_text_selection = Some(value);
        cfg.ui.selection_highlight_duration_ms = None;
        cfg.ui.double_click_action = None;
    })
    .await
}

/// Persist `[ui].render_mermaid` via `update_config`.
/// Value is one of the canonical strings `auto` | `on` | `off`.
pub async fn set_render_mermaid(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.render_mermaid = Some(value)).await
}

/// Persist `[ui].hunk_tracker_mode` via `update_config`.
/// Value is one of the canonical strings `agent_only` | `all_dirty` | `off`.
/// Restart-required: the mode is read once at connect time.
pub async fn set_hunk_tracker_mode(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.hunk_tracker_mode = Some(value)).await
}

/// Persist `[ui].voice_capture_mode` via `update_config`.
/// Value is one of the canonical strings `toggle` | `hold`.
pub async fn set_voice_capture_mode(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.voice_capture_mode = Some(value)).await
}

/// Persist `[ui].voice_stt_language` via `update_config`.
/// Value is a canonical language code from the settings catalog (`en`, `es`, …) or `auto` (system locale, falling back to English).
pub async fn set_voice_stt_language(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.voice_stt_language = Some(value)).await
}

/// Persist `[ui].voice_keybind_enabled` via `update_config`.
/// When `false` the Ctrl+Space / F8 voice chord is ignored (`/voice` still works).
pub async fn set_voice_keybind_enabled(value: bool) -> Result<()> {
    update_config(|cfg| cfg.ui.voice_keybind_enabled = Some(value)).await
}

/// Persist `[ui].default_selected_permission` via `update_config`.
/// Value is one of the canonical strings from `DEFAULT_SELECTED_PERMISSION_CHOICES` (`default` | `allow_once` | `allow_always` | `reject`).
/// `default` is the "no preselection" sentinel.
pub async fn set_default_selected_permission(value: String) -> Result<()> {
    update_config(|cfg| cfg.ui.default_selected_permission = Some(value)).await
}

/// Persist `[ui].cancel_subagents_on_turn_cancel` via `update_config`.
/// Canonical values: `ask` (clear / prompt each time), `always_stop`, `always_continue`.
pub async fn set_cancel_subagents_on_turn_cancel(value: String) -> Result<()> {
    update_config(|cfg| {
        cfg.ui.cancel_subagents_on_turn_cancel = if value == "ask" { None } else { Some(value) };
    })
    .await
}

/// Persist `[ui].screen_mode` (`fullscreen` | `minimal`). Empty clears the key.
pub async fn set_screen_mode(value: String) -> Result<()> {
    update_config(|cfg| {
        cfg.ui.screen_mode = if value.is_empty() { None } else { Some(value) };
    })
    .await
}

/// Persist `[cli].show_tips` via `update_config`.
/// Restart-required: `resolve_tips` reads this once at startup.
pub async fn set_show_tips(value: bool) -> Result<()> {
    update_config(|cfg| cfg.cli.show_tips = Some(value)).await
}

/// Persist `[cli].auto_update` via `update_config`.
/// Restart-required: auto-update check fires once on startup.
pub async fn set_auto_update(value: bool) -> Result<()> {
    update_config(|cfg| cfg.cli.auto_update = Some(value)).await
}

#[cfg(test)]
mod provider_login_tests {
    use super::write_provider_login;

    #[test]
    fn provider_login_writes_only_metadata_and_preserves_existing_primary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[roles]\nprimary = \"existing-model\"\n").unwrap();
        write_provider_login(
            &path,
            "openai",
            "https://api.openai.com/v1",
            "gpt-test",
            Some("OPENAI_API_KEY"),
            "responses",
            "bearer",
            |path, _, contents| std::fs::write(path, contents),
        )
        .unwrap();
        let document: toml::Value =
            toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            document["roles"]["primary"].as_str(),
            Some("existing-model")
        );
        assert_eq!(
            document["model_providers"]["openai"]["credential_provider"].as_str(),
            Some("openai")
        );
        assert_eq!(
            document["model"]["gpt-test"]["model_provider"].as_str(),
            Some("openai")
        );
        assert!(
            document["model_providers"]["openai"]
                .get("api_key")
                .is_none()
        );
        assert!(document["model"]["gpt-test"].get("api_key").is_none());
    }
}
