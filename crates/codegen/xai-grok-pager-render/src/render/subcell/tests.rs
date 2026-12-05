use pretty_assertions::assert_eq;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use super::*;

const BLACK: Color = Color::Rgb(8, 12, 20);
const RED: Color = Color::Rgb(240, 64, 72);
const GREEN: Color = Color::Rgb(64, 220, 144);
const BLUE: Color = Color::Rgb(80, 144, 255);
const WHITE: Color = Color::Rgb(240, 240, 240);

fn cell(buffer: &Buffer, x: u16, y: u16) -> &ratatui::buffer::Cell {
    buffer.cell((x, y)).expect("test cell is in bounds")
}

fn sample_buffer(glyphs: GlyphSet, color_level: ColorLevel) -> Buffer {
    let area = Rect::new(0, 0, 3, 2);
    let mut canvas = SubcellCanvas::new(area, BLACK, glyphs, color_level);
    canvas.fill_rect(0, 0, 2, canvas.pixel_height(), RED);
    canvas.draw_line(
        0,
        0,
        canvas.pixel_width() as i32 - 1,
        canvas.pixel_height() as i32 - 1,
        GREEN,
    );
    canvas.set_pixel(
        canvas.pixel_width() as i32 - 1,
        canvas.pixel_height() as i32 - 1,
        BLUE,
    );
    let mut buffer = Buffer::empty(area);
    canvas.draw(&mut buffer);
    buffer
}

fn format_buffer(buffer: &Buffer) -> String {
    let mut output = String::new();
    for y in buffer.area.y..buffer.area.bottom() {
        let mut row = String::new();
        for x in buffer.area.x..buffer.area.right() {
            let cell = cell(buffer, x, y);
            row.push_str(cell.symbol());
        }
        output.push_str(row.trim_end());
        output.push('\n');
    }
    output.push_str("styles (fg/bg):\n");
    for y in buffer.area.y..buffer.area.bottom() {
        for x in buffer.area.x..buffer.area.right() {
            let cell = cell(buffer, x, y);
            output.push_str(&format!("{:?}/{:?}", cell.fg, cell.bg));
            if x + 1 < buffer.area.right() {
                output.push_str(" | ");
            }
        }
        output.push('\n');
    }
    output
}

fn snapshot_fixture(glyphs: GlyphSet) -> String {
    let mut snapshot = String::new();
    for level in [
        ColorLevel::TrueColor,
        ColorLevel::Ansi256,
        ColorLevel::Basic,
        ColorLevel::None,
    ] {
        snapshot.push_str(&format!("{glyphs} / {level}\n"));
        snapshot.push_str(&format_buffer(&sample_buffer(glyphs, level)));
    }
    snapshot
}

#[test]
fn snapshots_cover_every_glyph_set_and_color_depth() {
    for glyphs in GlyphSet::ALL {
        insta::assert_snapshot!(glyphs.as_str(), snapshot_fixture(glyphs));
    }
}

#[test]
fn all_unicode_tables_cover_every_mask() {
    for (table, name) in [
        (OCTANTS.as_slice(), "octants"),
        (SEXTANTS.as_slice(), "sextants"),
        (QUADRANTS.as_slice(), "quadrants"),
        (HALF_BLOCKS.as_slice(), "half blocks"),
    ] {
        assert_eq!(table.first(), Some(&' '), "{name} empty mask");
        assert!(table.iter().skip(1).all(|glyph| *glyph != ' '), "{name}");
        let unique = table.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), table.len(), "{name} duplicate glyphs");
    }
    for mask in 1..=u8::MAX {
        assert_eq!(
            braille_glyph(mask),
            char::from_u32(0x2800 + mask as u32).unwrap()
        );
    }
}

#[test]
fn single_pixel_patterns_use_the_expected_coordinate_order() {
    for (glyphs, expected) in [
        (GlyphSet::Octants, '\u{1cea8}'),
        (GlyphSet::Sextants, '\u{1fb00}'),
        (GlyphSet::Quadrants, '▘'),
        (GlyphSet::HalfBlocks, '▀'),
        (GlyphSet::Braille, '⠁'),
    ] {
        let area = Rect::new(0, 0, 1, 1);
        let mut canvas = SubcellCanvas::new(area, BLACK, glyphs, ColorLevel::TrueColor);
        canvas.set_pixel(0, 0, WHITE);
        let mut buffer = Buffer::empty(area);
        canvas.draw(&mut buffer);
        assert_eq!(cell(&buffer, 0, 0).symbol(), expected.to_string());
    }
}

#[test]
fn braille_line_maps_both_dot_columns() {
    let area = Rect::new(0, 0, 1, 1);
    let mut canvas = SubcellCanvas::new(area, BLACK, GlyphSet::Braille, ColorLevel::TrueColor);
    canvas.draw_line(0, 0, 1, 1, WHITE);
    let mut buffer = Buffer::empty(area);
    canvas.draw(&mut buffer);
    assert_eq!(cell(&buffer, 0, 0).symbol(), "⠑");
    assert_eq!(cell(&buffer, 0, 0).fg, WHITE);
    assert_eq!(cell(&buffer, 0, 0).bg, BLACK);
}

#[test]
fn bresenham_line_includes_both_endpoints() {
    let area = Rect::new(0, 0, 2, 1);
    let mut canvas = SubcellCanvas::new(area, BLACK, GlyphSet::Quadrants, ColorLevel::TrueColor);
    canvas.draw_line(0, 0, 3, 0, WHITE);
    let mut buffer = Buffer::empty(area);
    canvas.draw(&mut buffer);
    assert_eq!(cell(&buffer, 0, 0).symbol(), "▀");
    assert_eq!(cell(&buffer, 1, 0).symbol(), "▀");
}

#[test]
fn best_pair_reduction_minimizes_error_and_keeps_the_mask() {
    let mut pixels = [Color::Black; 8];
    pixels[6] = Color::Red;
    pixels[7] = Color::White;
    let reduced = reduce_cell(&pixels, GlyphSet::Octants);
    assert_eq!(
        reduced,
        ReducedCell {
            background: Color::Black,
            foreground: Color::White,
            mask: 0x80,
        }
    );
}

#[test]
fn reversed_patterns_choose_the_same_color_pair() {
    let pixels = [RED, BLACK, GREEN, BLUE, BLACK, RED, BLACK, GREEN];
    let mut reversed = pixels;
    reversed.reverse();
    let forward = reduce_cell(&pixels, GlyphSet::Octants);
    let backward = reduce_cell(&reversed, GlyphSet::Octants);
    assert_eq!(forward.background, backward.background);
    assert_eq!(forward.foreground, backward.foreground);
    assert_eq!(forward.mask, backward.mask.reverse_bits());
}

#[test]
fn no_color_preserves_shapes_while_resetting_both_colors() {
    let buffer = sample_buffer(GlyphSet::Quadrants, ColorLevel::None);
    assert!(buffer.content.iter().any(|cell| cell.symbol() != " "));
    assert!(buffer.content.iter().all(|cell| cell.fg == Color::Reset));
    assert!(buffer.content.iter().all(|cell| cell.bg == Color::Reset));
}

#[test]
fn theme_constructor_uses_theme_background() {
    let area = Rect::new(0, 0, 1, 1);
    let canvas = SubcellCanvas::themed(
        area,
        &Theme::groknight(),
        GlyphSet::HalfBlocks,
        ColorLevel::TrueColor,
    );
    let mut buffer = Buffer::empty(area);
    canvas.draw(&mut buffer);
    assert_eq!(cell(&buffer, 0, 0).bg, Theme::groknight().bg_base);
}

#[test]
fn forced_override_wins_over_terminal_and_legacy_fallbacks() {
    for terminal in [
        TerminalName::Foot,
        TerminalName::Ghostty,
        TerminalName::Unknown,
    ] {
        for legacy in [false, true] {
            assert_eq!(
                select_glyph_set(terminal, legacy, GlyphSetOverride::Force(GlyphSet::Braille)),
                GlyphSet::Braille
            );
        }
    }
}

#[test]
fn automatic_terminal_selection_is_conservative() {
    assert_eq!(
        select_glyph_set(TerminalName::Foot, false, GlyphSetOverride::Auto),
        GlyphSet::Octants
    );
    assert_eq!(
        select_glyph_set(TerminalName::Vte, false, GlyphSetOverride::Auto),
        GlyphSet::Sextants
    );
    assert_eq!(
        select_glyph_set(TerminalName::Alacritty, false, GlyphSetOverride::Auto),
        GlyphSet::Quadrants
    );
    assert_eq!(
        select_glyph_set(TerminalName::Unknown, false, GlyphSetOverride::Auto),
        GlyphSet::Quadrants
    );
    assert_eq!(
        select_glyph_set(TerminalName::Unknown, true, GlyphSetOverride::Auto),
        GlyphSet::HalfBlocks
    );
}

#[test]
fn glyph_names_parse_for_configuration_adapters() {
    for glyphs in GlyphSet::ALL {
        assert_eq!(GlyphSet::from_name(glyphs.as_str()), Some(glyphs));
        assert_eq!(
            GlyphSetOverride::from_name(glyphs.as_str()),
            Some(GlyphSetOverride::Force(glyphs))
        );
    }
    assert_eq!(
        GlyphSetOverride::from_name("auto"),
        Some(GlyphSetOverride::Auto)
    );
    assert_eq!(GlyphSet::from_name("unknown"), None);
}

#[test]
fn drawing_clips_pixels_and_destination_buffer() {
    let canvas_area = Rect::new(2, 1, 2, 2);
    let mut canvas = SubcellCanvas::new(
        canvas_area,
        BLACK,
        GlyphSet::Quadrants,
        ColorLevel::TrueColor,
    );
    canvas.set_pixel(-1, -1, RED);
    canvas.fill_rect(-2, -2, 100, 100, GREEN);
    canvas.set_pixel(0, 0, RED);
    let mut buffer = Buffer::empty(Rect::new(0, 0, 3, 2));
    canvas.draw(&mut buffer);
    assert_eq!(cell(&buffer, 2, 1).symbol(), "▘");
    assert!(
        buffer
            .content
            .iter()
            .enumerate()
            .all(|(index, cell)| { index == 5 || cell.symbol() == " " })
    );
}

#[test]
fn clear_restores_the_theme_background() {
    let area = Rect::new(0, 0, 1, 1);
    let mut canvas = SubcellCanvas::new(area, BLACK, GlyphSet::HalfBlocks, ColorLevel::TrueColor);
    canvas.set_pixel(0, 0, WHITE);
    canvas.clear();
    let mut buffer = Buffer::empty(area);
    canvas.draw(&mut buffer);
    assert_eq!(cell(&buffer, 0, 0).symbol(), " ");
    assert_eq!(cell(&buffer, 0, 0).bg, BLACK);
}
