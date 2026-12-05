//! Stage 3b options-panel state and input. Writes use the existing typed actions.

use std::collections::{HashMap, HashSet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::Rect;

use super::state::{
    RowEntry, SettingsKeyOutcome, SettingsModalState, SettingsModeKind, action_for_setting_value,
};
use crate::settings::{SettingCategory, SettingKey, SettingValue, default_value_for};

#[derive(Debug, Clone, Default)]
pub struct OptionSources {
    pub user: HashSet<SettingKey>,
    pub project: HashSet<SettingKey>,
}

pub(super) const NARROW_WIDTH: u16 = 88;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelPane {
    Tree,
    Options,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelAction {
    Help,
    Done,
    Toml,
    Edit,
    CopyDefault,
    Compare,
    Menu,
    Quit,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderKeyDisplay {
    pub provider: String,
    pub suffix: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptionsLiveStrip {
    pub context_percent: Option<u8>,
    pub cache_percent: Option<u8>,
    pub cache_history: Vec<u8>,
    pub primary_tokens: u64,
    pub other_role_tokens: u64,
    pub primary_model: Option<String>,
    pub provider_keys: Vec<ProviderKeyDisplay>,
    pub selected_provider_key: usize,
    pub cost_usd_ticks: Option<i64>,
    pub role_tokens: std::collections::BTreeMap<String, u64>,
    pub role_models: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComparisonTarget {
    Default,
    Profile(String),
    Mode(String),
}

impl ComparisonTarget {
    pub fn label(&self) -> String {
        match self {
            Self::Default => "default".to_string(),
            Self::Profile(name) => format!("profile:{name}"),
            Self::Mode(name) => format!("mode:{name}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OptionComparison {
    pub target: ComparisonTarget,
    pub values: HashMap<crate::settings::SettingKey, SettingValue>,
}

#[derive(Debug)]
pub(super) struct OptionsPanelState {
    pub enabled: bool,
    pub pane: PanelPane,
    pub compare: bool,
    pub help: bool,
    pub menu_open: bool,
    pub toml_preview: bool,
    pub live: OptionsLiveStrip,
    pub sources: OptionSources,
    pub comparisons: Vec<OptionComparison>,
    pub comparison_index: usize,
    pub live_refresh_at: Option<std::time::Instant>,
    pub category_rects: Vec<(Rect, SettingCategory)>,
    pub action_rects: Vec<(Rect, PanelAction)>,
    pub menu_item_rects: Vec<(Rect, PanelAction)>,
    pub menu_bar_rect: Rect,
    pub mode_rect: Rect,
    pub model_rect: Rect,
    pub context_rect: Rect,
    pub cache_rect: Rect,
    pub roles_rect: Rect,
}

impl Default for OptionsPanelState {
    fn default() -> Self {
        Self {
            enabled: false,
            pane: PanelPane::Options,
            compare: false,
            help: true,
            menu_open: false,
            toml_preview: false,
            live: OptionsLiveStrip::default(),
            sources: OptionSources::default(),
            comparisons: vec![OptionComparison {
                target: ComparisonTarget::Default,
                values: HashMap::new(),
            }],
            comparison_index: 0,
            live_refresh_at: None,
            category_rects: Vec::new(),
            action_rects: Vec::new(),
            menu_item_rects: Vec::new(),
            menu_bar_rect: Rect::default(),
            mode_rect: Rect::default(),
            model_rect: Rect::default(),
            context_rect: Rect::default(),
            cache_rect: Rect::default(),
            roles_rect: Rect::default(),
        }
    }
}

impl OptionsPanelState {
    fn reset_geometry(&mut self) {
        self.category_rects.clear();
        self.action_rects.clear();
        self.menu_item_rects.clear();
        self.menu_bar_rect = Rect::default();
        self.mode_rect = Rect::default();
        self.model_rect = Rect::default();
        self.context_rect = Rect::default();
        self.cache_rect = Rect::default();
        self.roles_rect = Rect::default();
    }
}

pub(super) fn active_mode(state: &SettingsModalState) -> &'static str {
    if state.pager_snapshot.yolo_mode {
        "always-approve"
    } else if state.pager_snapshot.auto_mode {
        "auto"
    } else if state.pager_snapshot.plan_mode_active {
        "plan"
    } else {
        "default"
    }
}

pub(super) fn config_path(meta: &crate::settings::SettingMeta) -> Option<Vec<&'static str>> {
    if meta.owner == crate::settings::SettingOwner::Pager || meta.key == "coding_data_sharing" {
        return None;
    }
    let path = match meta.key {
        "default_profile" | "default_mode" | "orchestration" | "outside_voice" => vec![meta.key],
        "compaction_strategy" => vec!["compaction", "strategy"],
        "show_tips" | "auto_update" => vec!["cli", meta.key],
        "subagent_model_inheritance" => vec!["features", meta.key],
        "display_refresh_auto_cadence" => vec!["ui", "display_refresh", "auto_cadence_enabled"],
        "toolset.ask_user_question.timeout_enabled" => {
            vec!["toolset", "ask_user_question", "timeout_enabled"]
        }
        key => {
            if let Some(leaf) = key.strip_prefix("contextual_hints.") {
                vec!["ui", "contextual_hints", leaf]
            } else {
                vec!["ui", key]
            }
        }
    };
    Some(path)
}

pub(crate) fn config_contains(root: &toml::Value, meta: &crate::settings::SettingMeta) -> bool {
    let Some(path) = config_path(meta) else {
        return false;
    };
    let mut value = root;
    for segment in path {
        let Some(next) = value.get(segment) else {
            return false;
        };
        value = next;
    }
    true
}

pub(super) fn source_tag(
    state: &SettingsModalState,
    key: crate::settings::SettingKey,
) -> &'static str {
    if key == "permission_mode"
        && (state.pager_snapshot.yolo_mode
            || state.pager_snapshot.auto_mode
            || state.pager_snapshot.plan_mode_active)
    {
        return "mode";
    }
    let Some(meta) = state.registry.find(key) else {
        return "default";
    };
    if state.options.sources.project.contains(key) {
        "project"
    } else if state.options.sources.user.contains(key) {
        "user"
    } else if state.value_for(key) == Some(default_value_for(meta)) {
        "default"
    } else {
        "user"
    }
}

pub(super) fn toml_preview(state: &SettingsModalState, key: crate::settings::SettingKey) -> String {
    let Some(meta) = state.registry.find(key) else {
        return String::new();
    };
    let Some(value) = state.value_for(key) else {
        return format!("# {key} is a group; select one of its options.");
    };
    let value = match value {
        SettingValue::Bool(value) => value.to_string(),
        SettingValue::Int(value) => value.to_string(),
        SettingValue::String(value) => toml::Value::String(value).to_string(),
        SettingValue::Enum(value) => toml::Value::String(value.to_string()).to_string(),
    };
    if meta.key == "coding_data_sharing" {
        return format!("# {key} = {value}\n# Stored in account metadata, never in config.toml.");
    }
    let Some(path) = config_path(meta) else {
        return format!("# {key} = {value}\n# Pager-local setting; no TOML write is required.");
    };
    let Some((&leaf, table)) = path.split_last() else {
        return String::new();
    };
    if table.is_empty() {
        format!("{leaf} = {value}")
    } else {
        format!("[{}]\n{leaf} = {value}", table.join("."))
    }
}

fn enter_focused(state: &mut SettingsModalState) -> SettingsKeyOutcome {
    if state.try_enter_picking_group() {
        return SettingsKeyOutcome::Changed;
    }
    if let Some(action) = state.toggle_focused_bool() {
        return SettingsKeyOutcome::Action(action);
    }
    if state.try_enter_picking_enum() || state.try_enter_editing_value() {
        return SettingsKeyOutcome::Changed;
    }
    SettingsKeyOutcome::Unchanged
}

pub(super) fn comparison_value(
    state: &SettingsModalState,
    key: crate::settings::SettingKey,
) -> Option<SettingValue> {
    if !state.options.compare {
        return None;
    }
    let comparison = state
        .options
        .comparisons
        .get(state.options.comparison_index)?;
    let meta = state.registry.find(key)?;
    match comparison.target {
        ComparisonTarget::Default => Some(default_value_for(meta)),
        ComparisonTarget::Profile(_) | ComparisonTarget::Mode(_) => {
            comparison.values.get(key).cloned()
        }
    }
}

fn copy_comparison(state: &mut SettingsModalState) -> SettingsKeyOutcome {
    let Some((key, meta)) = state.focused_setting() else {
        return SettingsKeyOutcome::Unchanged;
    };
    if matches!(meta.kind, crate::settings::SettingKind::Group { .. })
        || state.row_lock(key).is_some()
    {
        return SettingsKeyOutcome::Unchanged;
    }
    let was_comparing = state.options.compare;
    state.options.compare = true;
    let value = comparison_value(state, key);
    state.options.compare = was_comparing;
    value
        .and_then(|value| action_for_setting_value(key, value, &state.pager_snapshot))
        .map_or(SettingsKeyOutcome::Unchanged, SettingsKeyOutcome::Action)
}

fn advance_comparison(state: &mut SettingsModalState) {
    if !state.options.compare {
        state.options.compare = true;
        state.options.comparison_index = 0;
    } else if state.options.comparison_index + 1 < state.options.comparisons.len() {
        state.options.comparison_index += 1;
    } else {
        state.options.compare = false;
        state.options.comparison_index = 0;
    }
}

fn perform_action(state: &mut SettingsModalState, action: PanelAction) -> SettingsKeyOutcome {
    match action {
        PanelAction::Help => {
            state.options.help = !state.options.help;
            SettingsKeyOutcome::Changed
        }
        PanelAction::Done | PanelAction::Quit => SettingsKeyOutcome::Close,
        PanelAction::Toml => {
            state.options.toml_preview = !state.options.toml_preview;
            SettingsKeyOutcome::Changed
        }
        PanelAction::Edit => enter_focused(state),
        PanelAction::CopyDefault => copy_comparison(state),
        PanelAction::Compare => {
            advance_comparison(state);
            SettingsKeyOutcome::Changed
        }
        PanelAction::Menu => {
            state.options.menu_open = !state.options.menu_open;
            SettingsKeyOutcome::Changed
        }
    }
}

fn remove_selected_provider_key(state: &mut SettingsModalState, home: &std::path::Path) {
    let Some(selected) = state
        .options
        .live
        .provider_keys
        .get(state.options.live.selected_provider_key)
    else {
        return;
    };
    let provider = selected.provider.clone();
    if xai_grok_login::provider_api_key::clear_provider_api_key(home, &provider).is_ok() {
        state
            .options
            .live
            .provider_keys
            .remove(state.options.live.selected_provider_key);
        state.options.live.selected_provider_key = state
            .options
            .live
            .selected_provider_key
            .min(state.options.live.provider_keys.len().saturating_sub(1));
    }
}

pub(super) fn handle_options_key(
    state: &mut SettingsModalState,
    key: &KeyEvent,
) -> Option<SettingsKeyOutcome> {
    if !state.options.enabled || state.state.mode_kind() != SettingsModeKind::Browse {
        return None;
    }
    let action = match key.code {
        KeyCode::F(1) => Some(PanelAction::Help),
        KeyCode::F(2) => Some(PanelAction::Done),
        KeyCode::F(3) => Some(PanelAction::Toml),
        KeyCode::F(4) => Some(PanelAction::Edit),
        KeyCode::F(5) => Some(PanelAction::CopyDefault),
        KeyCode::F(6) => Some(PanelAction::Compare),
        KeyCode::F(9) => Some(PanelAction::Menu),
        KeyCode::F(10) => Some(PanelAction::Quit),
        _ => None,
    };
    if let Some(action) = action {
        return Some(perform_action(state, action));
    }
    if matches!(key.code, KeyCode::Char('K')) && !state.options.live.provider_keys.is_empty() {
        state.options.live.selected_provider_key =
            (state.options.live.selected_provider_key + 1) % state.options.live.provider_keys.len();
        return Some(SettingsKeyOutcome::Changed);
    }
    if matches!(key.code, KeyCode::Delete | KeyCode::Char('x'))
        && state.options.live.selected_provider_key < state.options.live.provider_keys.len()
    {
        remove_selected_provider_key(state, &xai_grok_shell::util::grok_home::grok_home());
        return Some(SettingsKeyOutcome::Changed);
    }
    if key.code == KeyCode::Esc && (state.options.toml_preview || state.options.menu_open) {
        state.options.toml_preview = false;
        state.options.menu_open = false;
        return Some(SettingsKeyOutcome::Changed);
    }
    if state.options.menu_open {
        let action = match key.code {
            KeyCode::Char('h') => Some(PanelAction::Help),
            KeyCode::Char('t') => Some(PanelAction::Toml),
            KeyCode::Char('e') => Some(PanelAction::Edit),
            KeyCode::Char('c') => Some(PanelAction::CopyDefault),
            KeyCode::Char('p') => Some(PanelAction::Compare),
            KeyCode::Char('q') => Some(PanelAction::Quit),
            _ => None,
        };
        state.options.menu_open = false;
        return Some(action.map_or(SettingsKeyOutcome::Changed, |action| {
            perform_action(state, action)
        }));
    }
    match key.code {
        KeyCode::Tab | KeyCode::BackTab => {
            state.options.pane = match state.options.pane {
                PanelPane::Tree => PanelPane::Options,
                PanelPane::Options => PanelPane::Tree,
            };
            Some(SettingsKeyOutcome::Changed)
        }
        KeyCode::Char('1') => {
            state.options.pane = PanelPane::Tree;
            Some(SettingsKeyOutcome::Changed)
        }
        KeyCode::Char('2') => {
            state.options.pane = PanelPane::Options;
            Some(SettingsKeyOutcome::Changed)
        }
        KeyCode::Char('m') if key.modifiers.is_empty() => {
            state.options.pane = PanelPane::Options;
            if state.focus_key("permission_mode") && state.try_enter_picking_enum() {
                Some(SettingsKeyOutcome::Changed)
            } else {
                Some(SettingsKeyOutcome::Unchanged)
            }
        }
        _ => None,
    }
}

fn contains(rect: Rect, column: u16, row: u16) -> bool {
    rect.width > 0
        && rect.height > 0
        && column >= rect.x
        && column < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

fn select_category(state: &mut SettingsModalState, category: SettingCategory) {
    if let Some(index) = state.rows.iter().position(|row| {
        matches!(row, RowEntry::Setting { meta_index, .. }
            if state.registry.all().get(*meta_index).is_some_and(|meta| meta.category == category))
    }) {
        state.selected = index;
    }
    state.options.pane = PanelPane::Options;
}

pub(super) fn handle_options_mouse(
    state: &mut SettingsModalState,
    kind: MouseEventKind,
    column: u16,
    row: u16,
) -> Option<SettingsKeyOutcome> {
    if !state.options.enabled || state.state.mode_kind() != SettingsModeKind::Browse {
        return None;
    }
    if !matches!(kind, MouseEventKind::Down(MouseButton::Left)) {
        return None;
    }
    if let Some((_, action)) = state
        .options
        .menu_item_rects
        .iter()
        .find(|(rect, _)| state.options.menu_open && contains(*rect, column, row))
        .copied()
    {
        state.options.menu_open = false;
        return Some(perform_action(state, action));
    }
    if contains(state.options.menu_bar_rect, column, row) {
        return Some(perform_action(state, PanelAction::Menu));
    }
    if state.options.menu_open {
        state.options.menu_open = false;
        return Some(SettingsKeyOutcome::Changed);
    }
    if let Some((_, action)) = state
        .options
        .action_rects
        .iter()
        .find(|(rect, _)| contains(*rect, column, row))
        .copied()
    {
        return Some(perform_action(state, action));
    }
    if contains(state.options.mode_rect, column, row) {
        return handle_options_key(
            state,
            &KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE),
        );
    }
    if contains(state.options.model_rect, column, row) {
        select_category(state, SettingCategory::Models);
        return Some(SettingsKeyOutcome::Changed);
    }
    if let Some((_, category)) = state
        .options
        .category_rects
        .iter()
        .find(|(rect, _)| contains(*rect, column, row))
        .copied()
    {
        select_category(state, category);
        return Some(SettingsKeyOutcome::Changed);
    }
    if contains(state.options.context_rect, column, row) {
        select_category(state, SettingCategory::Session);
        return Some(SettingsKeyOutcome::Changed);
    }
    if contains(state.options.cache_rect, column, row)
        || contains(state.options.roles_rect, column, row)
    {
        select_category(state, SettingCategory::Models);
        return Some(SettingsKeyOutcome::Changed);
    }
    None
}

pub(super) fn clear_options_geometry(state: &mut SettingsModalState) {
    state.options.reset_geometry();
}

#[cfg(test)]
mod provider_key_tests {
    use super::*;

    #[test]
    fn credential_state_contains_only_last_four_and_removal_preserves_other_scopes() {
        let home = tempfile::tempdir().unwrap();
        xai_grok_login::provider_api_key::store_provider_api_key(
            home.path(),
            "openai",
            "options-full-secret",
        )
        .unwrap();
        xai_grok_login::provider_api_key::store_provider_api_key(
            home.path(),
            "anthropic",
            "keep-anthropic-secret",
        )
        .unwrap();
        let mut state = SettingsModalState::new(
            std::sync::Arc::new(crate::settings::SettingsRegistry::defaults()),
            Default::default(),
            Default::default(),
        );
        state.enable_options_panel(OptionsLiveStrip {
            provider_keys: vec![ProviderKeyDisplay {
                provider: "openai".to_owned(),
                suffix: "cret".to_owned(),
            }],
            ..OptionsLiveStrip::default()
        });
        let debug = format!("{:?}", state.options.live);
        assert!(debug.contains("cret"));
        assert!(!debug.contains("options-full-secret"));
        remove_selected_provider_key(&mut state, home.path());
        assert!(state.options.live.provider_keys.is_empty());
        assert!(
            xai_grok_login::provider_api_key::read_provider_api_key(home.path(), "openai")
                .is_none()
        );
        assert_eq!(
            xai_grok_login::provider_api_key::read_provider_api_key(home.path(), "anthropic")
                .as_deref(),
            Some("keep-anthropic-secret")
        );
    }
}
