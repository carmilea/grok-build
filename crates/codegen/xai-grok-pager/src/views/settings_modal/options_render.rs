//! Rendering for the stage 3b options panel.

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Widget, Wrap};
use unicode_width::UnicodeWidthStr;
use xai_grok_pager_render::render::subcell::{GlyphSet, SubcellCanvas};
use xai_grok_pager_render::theme::color_support::{self, ColorLevel};

use super::options_panel::{
    NARROW_WIDTH, OptionsLiveStrip, PanelAction, PanelPane, active_mode, comparison_value,
    source_tag, toml_preview,
};
use super::state::{RowEntry, SettingsModalState};
use crate::settings::{SettingCategory, SettingKind, SettingValue};
use crate::theme::Theme;

fn paint(color: Color) -> Color {
    color_support::quantize_color(color, color_support::get())
}

fn panel_block<'a>(title: &'a str, accent: Color, focused: bool, theme: &Theme) -> Block<'a> {
    Block::default()
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(paint(accent))
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(paint(if focused { accent } else { theme.gray_dim })))
        .style(Style::default().bg(paint(theme.bg_base)))
}

fn accent_for(category: SettingCategory, theme: &Theme) -> Color {
    match category {
        SettingCategory::Appearance => theme.accent_user,
        SettingCategory::Mouse => theme.accent_skill,
        SettingCategory::Editor => theme.accent_assistant,
        SettingCategory::Agent => theme.accent_plan,
        SettingCategory::Privacy => theme.accent_verify,
        SettingCategory::Models | SettingCategory::ModelRoles => theme.accent_model,
        SettingCategory::Session => theme.accent_running,
        SettingCategory::Advanced => theme.accent_system,
    }
}

fn selected_category(state: &SettingsModalState) -> SettingCategory {
    state
        .focused_setting()
        .map(|(_, meta)| meta.category)
        .unwrap_or(SettingCategory::Appearance)
}

fn value_text(value: &SettingValue) -> String {
    match value {
        SettingValue::Bool(value) => if *value { "on" } else { "off" }.to_string(),
        SettingValue::Int(value) => value.to_string(),
        SettingValue::String(value) => if value.is_empty() {
            "(no override)"
        } else {
            value
        }
        .to_string(),
        SettingValue::Enum(value) => value.to_string(),
    }
}

fn write_line(buf: &mut Buffer, area: Rect, line: Line<'_>) {
    if area.width > 0 && area.height > 0 {
        buf.set_line(area.x, area.y, &line, area.width);
    }
}

fn source_style(source: &str, theme: &Theme) -> Style {
    let color = match source {
        "user" => theme.accent_user,
        "project" => theme.accent_success,
        "mode" => theme.accent_plan,
        _ => theme.gray,
    };
    Style::default().fg(paint(color))
}

pub(super) fn render_options_panel(buf: &mut Buffer, area: Rect, state: &mut SettingsModalState) {
    use super::options_panel::clear_options_geometry;
    clear_options_geometry(state);
    state.reset_hit_rects();
    if area.width < 20 || area.height < 7 {
        return;
    }
    let theme = Theme::current();
    buf.set_style(area, Style::default().bg(paint(theme.bg_base)));
    let narrow = area.width < NARROW_WIDTH;
    let live_height = (state.options.live.role_tokens.len().max(1) as u16)
        .saturating_add(2)
        .min(area.height.saturating_sub(8))
        .max(3);
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints(if narrow {
            vec![
                Constraint::Length(1),
                Constraint::Min(4),
                Constraint::Length(1),
            ]
        } else {
            vec![
                Constraint::Length(1),
                Constraint::Min(5),
                Constraint::Length(live_height),
                Constraint::Length(1),
            ]
        })
        .split(area);
    let Some(&header) = vertical.first() else {
        return;
    };
    let Some(&body) = vertical.get(1) else { return };
    let footer = vertical.last().copied().unwrap_or_default();
    render_header(buf, header, state, &theme);
    if narrow {
        match state.options.pane {
            PanelPane::Tree => render_tree(buf, body, state, &theme, true),
            PanelPane::Options => render_options(buf, body, state, &theme, true),
        }
    } else {
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(31), Constraint::Percentage(69)])
            .split(body);
        if let (Some(&tree), Some(&options)) = (panes.first(), panes.get(1)) {
            render_tree(
                buf,
                tree,
                state,
                &theme,
                state.options.pane == PanelPane::Tree,
            );
            render_options(
                buf,
                options,
                state,
                &theme,
                state.options.pane == PanelPane::Options,
            );
        }
        if let Some(&live) = vertical.get(2) {
            render_live_strip(buf, live, state, &theme);
        }
    }
    render_key_bar(buf, footer, state, &theme);
    if state.options.menu_open {
        render_menu(buf, header, state, &theme);
    }
}

fn render_header(buf: &mut Buffer, area: Rect, state: &mut SettingsModalState, theme: &Theme) {
    let left = " Left   File   Profile   View   Help";
    write_line(
        buf,
        area,
        Line::from(Span::styled(
            left,
            Style::default().fg(paint(theme.text_primary)),
        )),
    );
    state.options.menu_bar_rect = Rect::new(
        area.x.saturating_add(6),
        area.y,
        29.min(area.width.saturating_sub(6)),
        1,
    );
    let mode = format!("mode: {} ", active_mode(state));
    let width = mode.width().min(area.width as usize) as u16;
    let rect = Rect::new(area.right().saturating_sub(width), area.y, width, 1);
    let model = format!(
        "model: {} ",
        state
            .options
            .live
            .primary_model
            .as_deref()
            .unwrap_or("default")
    );
    let model_width = model.width().min(rect.x.saturating_sub(area.x) as usize) as u16;
    let model_rect = Rect::new(rect.x.saturating_sub(model_width), area.y, model_width, 1);
    state.options.model_rect = model_rect;
    write_line(
        buf,
        model_rect,
        Line::from(Span::styled(
            model,
            Style::default()
                .fg(paint(theme.accent_model))
                .add_modifier(Modifier::UNDERLINED),
        )),
    );
    state.options.mode_rect = rect;
    write_line(
        buf,
        rect,
        Line::from(Span::styled(
            mode,
            Style::default()
                .fg(paint(theme.accent_plan))
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
    );
}

fn render_tree(
    buf: &mut Buffer,
    area: Rect,
    state: &mut SettingsModalState,
    theme: &Theme,
    focused: bool,
) {
    let selected = selected_category(state);
    let block = panel_block("¹ tables", theme.accent_user, focused, theme);
    let inner = block.inner(area);
    block.render(area, buf);
    for (index, category) in SettingCategory::ALL.iter().copied().enumerate() {
        let Some(y) = inner.y.checked_add(index as u16) else {
            continue;
        };
        if y >= inner.bottom() {
            break;
        }
        let rect = Rect::new(inner.x, y, inner.width, 1);
        state.options.category_rects.push((rect, category));
        let active = category == selected;
        let arrow = if active { "▾" } else { "▸" };
        let mut style = Style::default().fg(paint(accent_for(category, theme)));
        if active {
            style = style
                .bg(paint(theme.bg_visual))
                .add_modifier(Modifier::BOLD);
        }
        write_line(
            buf,
            rect,
            Line::from(Span::styled(format!("{arrow} {}", category.label()), style)),
        );
    }
    if inner.height > SettingCategory::ALL.len() as u16 + 1 {
        let note = Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1);
        write_line(
            buf,
            note,
            Line::from(Span::styled(
                "Tab switch · / search",
                Style::default().fg(paint(theme.gray)),
            )),
        );
    }
}

fn render_options(
    buf: &mut Buffer,
    area: Rect,
    state: &mut SettingsModalState,
    theme: &Theme,
    focused: bool,
) {
    let category = selected_category(state);
    let title = format!("² options: {}", category.label());
    let block = panel_block(&title, accent_for(category, theme), focused, theme);
    let inner = block.inner(area);
    block.render(area, buf);
    if state.options.toml_preview {
        let preview = state
            .focused_setting()
            .map(|(key, _)| toml_preview(state, key))
            .unwrap_or_default();
        Paragraph::new(preview)
            .wrap(Wrap { trim: false })
            .style(Style::default().fg(paint(theme.accent_success)))
            .render(inner, buf);
        return;
    }
    let help_height = if state.options.help && inner.height >= 7 {
        4
    } else {
        0
    };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(help_height)])
        .split(inner);
    let Some(&list) = rows.first() else { return };
    state.list_area = list;
    let category_rows: Vec<usize> = state
        .rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| match row {
            RowEntry::Setting { meta_index, .. }
                if state.filtered_cache.contains(&index)
                    && state
                        .registry
                        .all()
                        .get(*meta_index)
                        .is_some_and(|meta| meta.category == category) =>
            {
                Some(index)
            }
            _ => None,
        })
        .collect();
    let selected_position = category_rows
        .iter()
        .position(|index| *index == state.selected)
        .unwrap_or(0);
    let offset = selected_position.saturating_sub(list.height.saturating_sub(1) as usize);
    state.row_rects.clear();
    state.row_rects.resize(state.rows.len(), Rect::default());
    state.value_hit_rects.clear();
    state
        .value_hit_rects
        .resize(state.rows.len(), Rect::default());
    for (line_index, row_index) in category_rows.iter().skip(offset).enumerate() {
        if line_index >= list.height as usize {
            break;
        }
        let Some(RowEntry::Setting { key, meta_index }) = state.rows.get(*row_index) else {
            continue;
        };
        let Some(meta) = state.registry.all().get(*meta_index) else {
            continue;
        };
        let rect = Rect::new(list.x, list.y + line_index as u16, list.width, 1);
        state.row_rects[*row_index] = rect;
        let selected = *row_index == state.selected;
        let source = source_tag(state, key);
        let current = state
            .value_for(key)
            .map(|value| super::render::value_display(meta, &value, state.row_lock(key)));
        let comparison_value = comparison_value(state, key);
        let current = current.unwrap_or_else(|| "open".to_string());
        let mut current = current;
        if state.row_lock(key).is_none() && !matches!(meta.kind, SettingKind::Bool { .. }) {
            current.push(' ');
            current.push_str(crate::glyphs::chevron());
        }
        let compare = state.options.compare && !matches!(meta.kind, SettingKind::Group { .. });
        let comparison_text = comparison_value
            .as_ref()
            .map(|value| super::render::value_display(meta, value, None))
            .unwrap_or_else(|| "n/a".to_string());
        let value_width =
            if state.row_lock(key) == Some(crate::settings::CodingDataSharingLock::TeamManaged) {
                34
            } else if compare {
                30
            } else {
                22
            }
            .min(rect.width as usize / 2) as u16;
        let value_rect = Rect::new(
            rect.right().saturating_sub(value_width),
            rect.y,
            value_width,
            1,
        );
        state.value_hit_rects[*row_index] = value_rect;
        let marker = if selected && state.row_lock(key).is_none() {
            "›"
        } else {
            " "
        };
        let label_width = rect.width.saturating_sub(value_width) as usize;
        let label = format!("{marker} {}", meta.label);
        let label = if label.width() > label_width {
            label
                .chars()
                .take(label_width.saturating_sub(1))
                .collect::<String>()
                + "…"
        } else {
            label
        };
        let mut row_style = Style::default().fg(paint(theme.text_primary));
        if selected {
            row_style = row_style
                .bg(paint(theme.bg_visual))
                .add_modifier(Modifier::BOLD);
        }
        write_line(
            buf,
            Rect::new(rect.x, rect.y, rect.width - value_width, 1),
            Line::from(Span::styled(label, row_style)),
        );
        let mut spans = vec![Span::styled(
            current,
            Style::default()
                .fg(paint(if selected {
                    theme.accent_user
                } else {
                    theme.text_secondary
                }))
                .bg(paint(if selected {
                    theme.bg_visual
                } else {
                    theme.bg_base
                })),
        )];
        if compare {
            spans.push(Span::styled(
                format!("  ↔ {comparison_text}"),
                Style::default().fg(paint(theme.gray)),
            ));
        }
        spans.push(Span::styled(
            format!("  {source}"),
            source_style(source, theme),
        ));
        write_line(buf, value_rect, Line::from(spans));
    }
    if help_height > 0 {
        if let (Some(&help), Some((key, meta))) = (rows.get(1), state.focused_setting()) {
            let block = panel_block("help", theme.accent_skill, false, theme);
            let help_inner = block.inner(help);
            block.render(help, buf);
            let text = state.detail_text(key, meta);
            Paragraph::new(text)
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(paint(theme.text_secondary)))
                .render(help_inner, buf);
        }
    }
}

fn meter_color(percent: u8, theme: &Theme) -> Color {
    match percent {
        0..=59 => theme.accent_success,
        60..=79 => theme.warning,
        _ => theme.accent_error,
    }
}

fn render_meter(buf: &mut Buffer, area: Rect, percent: u8, theme: &Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let no_color = color_support::get() == ColorLevel::None;
    let cells = area
        .width
        .saturating_sub(if no_color { 7 } else { 5 })
        .max(1);
    let filled = (u32::from(cells) * u32::from(percent) / 100) as u16;
    if no_color {
        let text = format!(
            "[{}{}] {percent:>3}%",
            "#".repeat(filled as usize),
            "-".repeat(cells.saturating_sub(filled) as usize)
        );
        write_line(buf, area, Line::from(text));
        return;
    }
    let canvas_area = Rect::new(area.x, area.y, cells, 1);
    let mut canvas = SubcellCanvas::themed(
        canvas_area,
        theme,
        GlyphSet::HalfBlocks,
        color_support::get(),
    );
    canvas.fill_rect(
        0,
        0,
        (canvas.pixel_width() * u32::from(percent) / 100).max(u32::from(percent > 0)),
        canvas.pixel_height(),
        meter_color(percent, theme),
    );
    canvas.draw(buf);
    write_line(
        buf,
        Rect::new(area.x + cells, area.y, area.width - cells, 1),
        Line::from(format!(" {percent:>3}%")),
    );
}

fn render_live_strip(buf: &mut Buffer, area: Rect, state: &mut SettingsModalState, theme: &Theme) {
    let has_provider_keys = !state.options.live.provider_keys.is_empty();
    let panels = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(if has_provider_keys {
            vec![
                Constraint::Percentage(24),
                Constraint::Percentage(24),
                Constraint::Percentage(26),
                Constraint::Percentage(26),
            ]
        } else {
            vec![
                Constraint::Percentage(29),
                Constraint::Percentage(31),
                Constraint::Percentage(40),
            ]
        })
        .split(area);
    if let Some(&context) = panels.first() {
        state.options.context_rect = context;
        let block = panel_block("³ context", theme.accent_success, false, theme);
        let inner = block.inner(context);
        block.render(context, buf);
        if let Some(percent) = state.options.live.context_percent {
            render_meter(buf, inner, percent, theme);
        } else {
            write_line(buf, inner, Line::from("no session sample"));
        }
    }
    if let Some(&cache) = panels.get(1) {
        state.options.cache_rect = cache;
        let block = panel_block("⁴ cache", theme.accent_user, false, theme);
        let inner = block.inner(cache);
        block.render(cache, buf);
        render_cache(buf, inner, &state.options.live, theme);
    }
    if let Some(&roles) = panels.get(2) {
        state.options.roles_rect = roles;
        let block = panel_block(
            "⁵ roles (tokens today)",
            theme.accent_assistant,
            false,
            theme,
        );
        let inner = block.inner(roles);
        block.render(roles, buf);
        let live = &state.options.live;
        if live.role_tokens.is_empty() {
            let model = live.primary_model.as_deref().unwrap_or("primary");
            write_line(
                buf,
                inner,
                Line::from(format!(
                    "{model} {}  other roles {}",
                    live.primary_tokens, live.other_role_tokens
                )),
            );
        } else {
            let total = live.role_tokens.values().copied().sum::<u64>().max(1);
            let label_width = (inner.width as usize * 3 / 5).min(48);
            for (index, (role, tokens)) in live.role_tokens.iter().enumerate() {
                if index >= inner.height as usize {
                    break;
                }
                let row = Rect::new(inner.x, inner.y + index as u16, inner.width, 1);
                let model = live.role_models.get(role).map(String::as_str).unwrap_or("");
                write_line(
                    buf,
                    Rect::new(row.x, row.y, label_width as u16, 1),
                    Line::from(format!("{role} {model} {tokens}")),
                );
                let percent = tokens.saturating_mul(100).saturating_div(total).min(100) as u8;
                render_meter(
                    buf,
                    Rect::new(
                        row.x.saturating_add(label_width as u16),
                        row.y,
                        row.width.saturating_sub(label_width as u16),
                        1,
                    ),
                    percent,
                    theme,
                );
            }
        }
        if let Some(ticks) = live.cost_usd_ticks
            && inner.height > 0
        {
            write_line(
                buf,
                Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
                Line::from(format!(
                    "cost ${:.4}",
                    xai_grok_shell::extensions::notification::ticks_to_usd(ticks)
                )),
            );
        }
    }
    if let Some(&keys) = panels.get(3) {
        let block = panel_block("⁶ API keys", theme.accent_verify, false, theme);
        let inner = block.inner(keys);
        block.render(keys, buf);
        let live = &state.options.live;
        let text = if let Some(selected) = live.provider_keys.get(live.selected_provider_key) {
            format!(
                "{} ••••{}  Shift-K next · x remove",
                selected.provider, selected.suffix
            )
        } else {
            "no stored provider keys".to_owned()
        };
        write_line(buf, inner, Line::from(text));
    }
}

fn render_cache(buf: &mut Buffer, area: Rect, live: &OptionsLiveStrip, theme: &Theme) {
    let Some(percent) = live.cache_percent else {
        write_line(buf, area, Line::from("no persisted samples"));
        return;
    };
    if live.cache_history.is_empty() || color_support::get() == ColorLevel::None {
        write_line(
            buf,
            area,
            Line::from(format!("hit {percent}% · recent requests")),
        );
        return;
    }
    let graph_width = area.width.saturating_sub(9);
    let graph = Rect::new(area.x, area.y, graph_width, 1);
    let mut canvas = SubcellCanvas::themed(graph, theme, GlyphSet::Braille, color_support::get());
    let history = &live.cache_history;
    let denominator = history.len().saturating_sub(1).max(1) as i32;
    for index in 1..history.len() {
        let x0 = ((index - 1) as i32 * canvas.pixel_width() as i32 / denominator).max(0);
        let x1 = (index as i32 * canvas.pixel_width() as i32 / denominator).max(0);
        let y0 = canvas.pixel_height() as i32
            - 1
            - i32::from(history[index - 1].min(100)) * (canvas.pixel_height() as i32 - 1) / 100;
        let y1 = canvas.pixel_height() as i32
            - 1
            - i32::from(history[index].min(100)) * (canvas.pixel_height() as i32 - 1) / 100;
        canvas.draw_line(x0, y0, x1, y1, theme.accent_user);
    }
    canvas.draw(buf);
    write_line(
        buf,
        Rect::new(area.x + graph_width, area.y, area.width - graph_width, 1),
        Line::from(format!(" hit {percent:>3}%")),
    );
}

fn render_key_bar(buf: &mut Buffer, area: Rect, state: &mut SettingsModalState, theme: &Theme) {
    let actions = [
        ("1Help", PanelAction::Help),
        ("2Done", PanelAction::Done),
        ("3TOML", PanelAction::Toml),
        ("4Edit", PanelAction::Edit),
        ("5Copy", PanelAction::CopyDefault),
        ("6Compare", PanelAction::Compare),
        ("9Menu", PanelAction::Menu),
        ("10Quit", PanelAction::Quit),
    ];
    let mut x = area.x;
    for (label, action) in actions {
        let text = format!(" {label} ");
        let width = text.width() as u16;
        if x.saturating_add(width) > area.right() {
            break;
        }
        let rect = Rect::new(x, area.y, width, 1);
        state.options.action_rects.push((rect, action));
        write_line(
            buf,
            rect,
            Line::from(Span::styled(
                text,
                Style::default()
                    .fg(paint(theme.text_primary))
                    .bg(paint(theme.bg_highlight)),
            )),
        );
        x = x.saturating_add(width);
    }
    if state.options.compare && x < area.right() {
        let target = state
            .options
            .comparisons
            .get(state.options.comparison_index)
            .map(|comparison| comparison.target.label())
            .unwrap_or_else(|| "default".to_string());
        write_line(
            buf,
            Rect::new(x, area.y, area.right() - x, 1),
            Line::from(Span::styled(
                format!(" comparing: user ↔ {target} · F6 next"),
                source_style("user", theme),
            )),
        );
    }
}

fn render_menu(buf: &mut Buffer, header: Rect, state: &mut SettingsModalState, theme: &Theme) {
    let area = Rect::new(header.x + 7, header.y + 1, 34.min(buf.area.width), 7);
    let block = panel_block("menu", theme.accent_user, true, theme);
    let inner = block.inner(area);
    block.render(area, buf);
    for (index, (text, action)) in [
        ("h  Toggle inline help", PanelAction::Help),
        ("t  Preview TOML", PanelAction::Toml),
        ("e  Edit selected option", PanelAction::Edit),
        ("c  Copy comparison to user", PanelAction::CopyDefault),
        ("p  Toggle comparison", PanelAction::Compare),
        ("q  Quit options", PanelAction::Quit),
    ]
    .iter()
    .enumerate()
    {
        if index >= inner.height as usize {
            break;
        }
        let rect = Rect::new(inner.x, inner.y + index as u16, inner.width, 1);
        state.options.menu_item_rects.push((rect, *action));
        write_line(buf, rect, Line::from(*text));
    }
    state.options.menu_open = true;
}
