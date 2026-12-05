//! Original mirehorn kaiju start splash, painted on the shared subcell canvas.
//!
//! The three full-colour character-art layers are converted to run-length data
//! by `build.rs`. Rise, fin charge, beam and wordmark burn-in are procedural.

mod art;

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use crate::render::subcell::{GlyphSet, SubcellCanvas};
use crate::theme::Theme;
use crate::theme::color_support::{ColorLevel, quantize_color};
use art::ArtLayer;

const ART_WIDTH: i32 = 60;
const ART_HEIGHT: i32 = 29;
const WORDMARK: &str = "GROKZILLA";
const WORDMARK_Y: i32 = 22;

/// Paint one deterministic instant. Non-truecolor terminals receive the final
/// composition in one theme colour instead of the charge and beam animation.
pub fn render_splash(
    area: Rect,
    buffer: &mut Buffer,
    theme: &Theme,
    glyphs: GlyphSet,
    color_level: ColorLevel,
    elapsed: Duration,
) {
    if area.is_empty() {
        return;
    }
    let animated = color_level.has_truecolor();
    let millis = if animated {
        elapsed.as_millis().min(1200) as u32
    } else {
        1200
    };
    let canvas = SubcellCanvas::new(area, theme.bg_base, glyphs, color_level);
    let scale = (canvas.pixel_width() as i32 / ART_WIDTH)
        .min(canvas.pixel_height() as i32 / ART_HEIGHT)
        .max(1);
    let mut surface = PixelSurface {
        canvas,
        scale,
        origin_x: 0,
        origin_y: 0,
    };
    surface.origin_x = (surface.canvas.pixel_width() as i32 - ART_WIDTH * scale) / 2;
    surface.origin_y = (surface.canvas.pixel_height() as i32 - ART_HEIGHT * scale) / 2;
    let mono = theme.accent_user;
    let rise = ((450_u32.saturating_sub(millis)) * 6 / 450) as i32;
    for layer in art::LAYERS {
        paint_layer(&mut surface, layer, rise, millis, mono, animated);
    }
    if animated {
        paint_beam(&mut surface, millis);
    }
    paint_wordmark(&mut surface, millis, mono, animated);
    surface.canvas.draw(buffer);

    let hint = "any key to continue · loading continues";
    let hint_x = area.x + area.width.saturating_sub(hint.len() as u16) / 2;
    let hint_y = area.bottom().saturating_sub(1);
    buffer.set_stringn(
        hint_x,
        hint_y,
        hint,
        area.width as usize,
        Style::default().fg(quantize_color(
            if animated { theme.gray } else { mono },
            color_level,
        )),
    );
}

struct PixelSurface {
    canvas: SubcellCanvas,
    scale: i32,
    origin_x: i32,
    origin_y: i32,
}

impl PixelSurface {
    fn plot(&mut self, x: i32, y: i32, color: Color) {
        for dy in 0..self.scale {
            for dx in 0..self.scale {
                self.canvas.set_pixel(
                    self.origin_x + x * self.scale + dx,
                    self.origin_y + y * self.scale + dy,
                    color,
                );
            }
        }
    }

    fn line(&mut self, from: (i32, i32), to: (i32, i32), color: Color) {
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
        for step in 0..=steps {
            self.plot(
                from.0 + (to.0 - from.0) * step / steps,
                from.1 + (to.1 - from.1) * step / steps,
                color,
            );
        }
    }
}

fn paint_layer(
    surface: &mut PixelSurface,
    layer: &ArtLayer,
    rise: i32,
    millis: u32,
    mono: Color,
    animated: bool,
) {
    let _ = (layer.width, layer.height);
    for run in layer.runs {
        for offset in 0..run.len {
            let x = run.x as i32 + offset as i32;
            let y = run.y as i32 + rise;
            let color = if animated {
                art_color(run.tone, x, millis)
            } else {
                mono
            };
            surface.plot(x, y, color);
        }
    }
}

fn art_color(tone: u8, x: i32, millis: u32) -> Color {
    match tone {
        b'b' | b't' => Color::Rgb(22, 52, 58),
        b'h' => Color::Rgb(53, 113, 111),
        b'e' => Color::Rgb(247, 244, 190),
        b'c' => Color::Rgb(106, 224, 238),
        b's' | b'f' => {
            let base = if tone == b's' {
                (65, 170, 154)
            } else {
                (39, 112, 109)
            };
            let charge = millis.saturating_sub(180).min(420) as i32;
            let wave_x = 6 + charge * 48 / 420;
            let strength = (1.0 - (x - wave_x).abs() as f32 / 9.0).clamp(0.0, 1.0);
            mix(base, (157, 255, 213), strength)
        }
        _ => Color::Reset,
    }
}

fn mix(from: (u8, u8, u8), to: (u8, u8, u8), amount: f32) -> Color {
    let channel = |a: u8, b: u8| {
        (f32::from(a) + (f32::from(b) - f32::from(a)) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::Rgb(
        channel(from.0, to.0),
        channel(from.1, to.1),
        channel(from.2, to.2),
    )
}

fn paint_beam(surface: &mut PixelSurface, millis: u32) {
    if !(560..=920).contains(&millis) {
        return;
    }
    let progress = (millis - 560) as i32;
    let reach = 45 + progress * 17 / 360;
    surface.line((43, 5), (reach, 20), Color::Rgb(159, 255, 226));
    if millis >= 650 {
        surface.line((43, 6), (reach, 20), Color::Rgb(55, 183, 201));
    }
}

fn paint_wordmark(surface: &mut PixelSurface, millis: u32, mono: Color, animated: bool) {
    let revealed = if animated {
        (millis.saturating_sub(720) as i32 * 60 / 480).clamp(0, 60)
    } else {
        60
    };
    for (index, character) in WORDMARK.chars().enumerate() {
        let glyph = wordmark_glyph(character);
        let base_x = index as i32 * 6;
        for (y, bits) in glyph.into_iter().enumerate() {
            for x in 0..5 {
                if bits & (1 << (4 - x)) == 0 {
                    continue;
                }
                let art_x = base_x + x;
                if art_x > revealed {
                    continue;
                }
                let frontier = (art_x - revealed).abs() <= 1 && animated;
                surface.plot(
                    art_x,
                    WORDMARK_Y + y as i32,
                    if frontier || !animated {
                        if animated {
                            Color::Rgb(178, 255, 224)
                        } else {
                            mono
                        }
                    } else {
                        Color::Rgb(90, 224, 190)
                    },
                );
            }
        }
    }
}

fn wordmark_glyph(character: char) -> [u8; 7] {
    match character {
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        'I' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(millis: u32, level: ColorLevel) -> Buffer {
        let area = Rect::new(0, 0, 64, 32);
        let mut buffer = Buffer::empty(area);
        render_splash(
            area,
            &mut buffer,
            &Theme::default(),
            GlyphSet::Quadrants,
            level,
            Duration::from_millis(u64::from(millis)),
        );
        buffer
    }

    fn symbols(buffer: &Buffer) -> String {
        let background = buffer.cell((0, 0)).map(|cell| cell.bg);
        let mut out = String::new();
        for y in 0..buffer.area.height {
            let mut row = String::new();
            for x in 0..buffer.area.width {
                let Some(cell) = buffer.cell((x, y)) else {
                    row.push('?');
                    continue;
                };
                if cell.symbol() == " " && cell.fg == cell.bg && Some(cell.bg) != background {
                    row.push('█');
                } else {
                    row.push_str(cell.symbol());
                }
            }
            out.push_str(row.trim_end());
            out.push('\n');
        }
        out
    }

    #[test]
    fn deterministic_animation_frames() {
        let mut snapshot = String::new();
        for millis in [0, 360, 640, 840, 1200] {
            snapshot.push_str(&format!("--- {millis}ms ---\n"));
            snapshot.push_str(&symbols(&frame(millis, ColorLevel::TrueColor)));
        }
        insta::assert_snapshot!(snapshot);
    }

    #[test]
    fn limited_color_fallback_is_static_and_monochrome() {
        let early = frame(0, ColorLevel::Ansi256);
        let late = frame(1200, ColorLevel::Ansi256);
        assert_eq!(symbols(&early), symbols(&late));
        for cell in early.content() {
            assert!(matches!(cell.fg, Color::Indexed(_) | Color::Reset));
        }
        let background = early.cell((0, 0)).map(|cell| cell.bg);
        let mut logo_colors = Vec::new();
        for color in early.content().iter().map(|cell| cell.fg) {
            if Some(color) != background && color != Color::Reset && !logo_colors.contains(&color) {
                logo_colors.push(color);
            }
        }
        assert_eq!(logo_colors.len(), 1, "static logo uses one theme color");
        insta::assert_snapshot!(symbols(&early));
    }
}
