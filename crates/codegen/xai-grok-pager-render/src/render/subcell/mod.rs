//! Deterministic pixel-addressed drawing into a ratatui [`Buffer`].
//!
//! Each terminal cell is reduced to two colors and a glyph whose subpixel mask
//! best approximates the source pixels. Callers can select capabilities
//! explicitly for reproducible output, or use [`SubcellCanvas::detected`].

mod glyph_tables;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use crate::render::color::resolve_to_rgb;
use crate::terminal::{TerminalName, terminal_context};
use crate::theme::Theme;
use crate::theme::color_support::{ColorLevel, quantize_color};
use glyph_tables::{HALF_BLOCKS, OCTANTS, QUADRANTS, SEXTANTS};

/// Unicode subcell encodings, in decreasing spatial fidelity except for
/// Braille, which is intended for thin single-color lines.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GlyphSet {
    Octants,
    Sextants,
    #[default]
    Quadrants,
    HalfBlocks,
    Braille,
}

impl GlyphSet {
    pub const ALL: [Self; 5] = [
        Self::Octants,
        Self::Sextants,
        Self::Quadrants,
        Self::HalfBlocks,
        Self::Braille,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Octants => "octants",
            Self::Sextants => "sextants",
            Self::Quadrants => "quadrants",
            Self::HalfBlocks => "half-blocks",
            Self::Braille => "braille",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "octants" | "octant" => Some(Self::Octants),
            "sextants" | "sextant" => Some(Self::Sextants),
            "quadrants" | "quadrant" => Some(Self::Quadrants),
            "half-blocks" | "half_blocks" | "halfblocks" | "half" => Some(Self::HalfBlocks),
            "braille" => Some(Self::Braille),
            _ => None,
        }
    }

    /// Horizontal and vertical subpixels in one terminal cell.
    pub const fn cell_size(self) -> (u32, u32) {
        match self {
            Self::Octants | Self::Braille => (2, 4),
            Self::Sextants => (2, 3),
            Self::Quadrants => (2, 2),
            Self::HalfBlocks => (1, 2),
        }
    }

    fn glyph(self, mask: u8) -> char {
        let index = usize::from(mask);
        let glyph = match self {
            Self::Octants => OCTANTS.get(index),
            Self::Sextants => SEXTANTS.get(index),
            Self::Quadrants => QUADRANTS.get(index),
            Self::HalfBlocks => HALF_BLOCKS.get(index),
            Self::Braille => return braille_glyph(mask),
        };
        glyph.copied().unwrap_or(' ')
    }
}

impl std::fmt::Display for GlyphSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An explicit override for terminal glyph detection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GlyphSetOverride {
    #[default]
    Auto,
    Force(GlyphSet),
}

impl GlyphSetOverride {
    pub fn from_name(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else {
            GlyphSet::from_name(name).map(Self::Force)
        }
    }
}

/// Select a glyph set without consulting process-global terminal state.
/// Unknown terminals deliberately stop at quadrants; legacy ConHost's raster
/// fonts only have the half-block subset.
pub fn select_glyph_set(
    terminal: TerminalName,
    legacy_console: bool,
    override_: GlyphSetOverride,
) -> GlyphSet {
    if let GlyphSetOverride::Force(glyphs) = override_ {
        return glyphs;
    }
    if legacy_console {
        return GlyphSet::HalfBlocks;
    }
    match terminal {
        TerminalName::Foot => GlyphSet::Octants,
        TerminalName::Ghostty
        | TerminalName::Kitty
        | TerminalName::Vte
        | TerminalName::Terminator
        | TerminalName::WezTerm => GlyphSet::Sextants,
        _ => GlyphSet::Quadrants,
    }
}

/// Select from the cached terminal context and legacy-console detector.
pub fn detect_glyph_set(override_: GlyphSetOverride) -> GlyphSet {
    select_glyph_set(
        terminal_context().brand,
        crate::glyphs::is_legacy_windows_console(),
        override_,
    )
}

/// A canvas whose coordinates are subpixels local to `area`'s upper-left cell.
/// Out-of-bounds writes are ignored, including negative coordinates.
#[derive(Clone, Debug)]
pub struct SubcellCanvas {
    area: Rect,
    background: Color,
    glyphs: GlyphSet,
    color_level: ColorLevel,
    pixels: Vec<Color>,
    pixel_width: usize,
}

impl SubcellCanvas {
    pub fn new(area: Rect, background: Color, glyphs: GlyphSet, color_level: ColorLevel) -> Self {
        let (cell_width, cell_height) = glyphs.cell_size();
        let pixel_width = usize::from(area.width) * cell_width as usize;
        let pixel_height = usize::from(area.height) * cell_height as usize;
        Self {
            area,
            background,
            glyphs,
            color_level,
            pixels: vec![background; pixel_width * pixel_height],
            pixel_width,
        }
    }

    /// Start with the theme's base background and caller-selected capabilities.
    pub fn themed(area: Rect, theme: &Theme, glyphs: GlyphSet, color_level: ColorLevel) -> Self {
        Self::new(area, theme.bg_base, glyphs, color_level)
    }

    /// Start with the current terminal's glyph and color capabilities.
    pub fn detected(area: Rect, theme: &Theme, override_: GlyphSetOverride) -> Self {
        Self::themed(
            area,
            theme,
            detect_glyph_set(override_),
            crate::theme::color_support::get(),
        )
    }

    pub const fn area(&self) -> Rect {
        self.area
    }

    pub const fn glyph_set(&self) -> GlyphSet {
        self.glyphs
    }

    pub const fn color_level(&self) -> ColorLevel {
        self.color_level
    }

    pub fn pixel_width(&self) -> u32 {
        self.area.width as u32 * self.glyphs.cell_size().0
    }

    pub fn pixel_height(&self) -> u32 {
        self.area.height as u32 * self.glyphs.cell_size().1
    }

    pub fn clear(&mut self) {
        self.pixels.fill(self.background);
    }

    pub fn set_pixel(&mut self, x: i32, y: i32, color: Color) {
        let Ok(x) = usize::try_from(x) else {
            return;
        };
        let Ok(y) = usize::try_from(y) else {
            return;
        };
        if x >= self.pixel_width() as usize || y >= self.pixel_height() as usize {
            return;
        }
        if let Some(index) = y
            .checked_mul(self.pixel_width)
            .and_then(|row| row.checked_add(x))
            && let Some(pixel) = self.pixels.get_mut(index)
        {
            *pixel = color;
        }
    }

    /// Inclusive Bresenham line in subpixel coordinates.
    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: Color) {
        let (mut x0, mut y0, x1, y1) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            if let (Ok(x), Ok(y)) = (i32::try_from(x0), i32::try_from(y0)) {
                self.set_pixel(x, y, color);
            }
            if x0 == x1 && y0 == y1 {
                break;
            }
            let doubled = error * 2;
            if doubled >= dy {
                error += dy;
                x0 += sx;
            }
            if doubled <= dx {
                error += dx;
                y0 += sy;
            }
        }
    }

    /// Fill a subpixel rectangle, clipped to the canvas.
    pub fn fill_rect(&mut self, x: i32, y: i32, width: u32, height: u32, color: Color) {
        let x_start = (x as i64).max(0);
        let y_start = (y as i64).max(0);
        let x_end = (x as i64 + width as i64).min(self.pixel_width() as i64);
        let y_end = (y as i64 + height as i64).min(self.pixel_height() as i64);
        for py in y_start..y_end {
            for px in x_start..x_end {
                self.set_pixel(px as i32, py as i32, color);
            }
        }
    }

    /// Reduce and paint every cell. Cells outside `buffer` are skipped.
    pub fn draw(&self, buffer: &mut Buffer) {
        if self.pixel_width == 0 || self.area.height == 0 {
            return;
        }
        let (cell_width, cell_height) = self.glyphs.cell_size();
        for cy in 0..self.area.height {
            for cx in 0..self.area.width {
                let (Some(x), Some(y)) = (self.area.x.checked_add(cx), self.area.y.checked_add(cy))
                else {
                    continue;
                };
                if x < buffer.area.x
                    || x >= buffer.area.right()
                    || y < buffer.area.y
                    || y >= buffer.area.bottom()
                {
                    continue;
                }
                let mut pixels = [Color::Reset; 8];
                let mut count = 0;
                for py in 0..cell_height as usize {
                    for px in 0..cell_width as usize {
                        let source_x = cx as usize * cell_width as usize + px;
                        let source_y = cy as usize * cell_height as usize + py;
                        let index = source_y * self.pixel_width + source_x;
                        if let (Some(color), Some(destination)) =
                            (self.pixels.get(index), pixels.get_mut(count))
                        {
                            *destination = *color;
                            count += 1;
                        }
                    }
                }
                let reduced = reduce_cell(pixels.get(..count).unwrap_or(&pixels), self.glyphs);
                let Some(cell) = buffer.cell_mut((x, y)) else {
                    continue;
                };
                cell.set_char(self.glyphs.glyph(reduced.mask));
                cell.set_fg(quantize_color(reduced.foreground, self.color_level));
                cell.set_bg(quantize_color(reduced.background, self.color_level));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReducedCell {
    background: Color,
    foreground: Color,
    mask: u8,
}

/// Exhaustive pair selection minimizes total squared RGB error. Strict
/// comparisons and sorted colors make ties independent of drawing order.
fn reduce_cell(pixels: &[Color], glyphs: GlyphSet) -> ReducedCell {
    let mut colors = Vec::new();
    for color in pixels {
        if !colors.contains(color) {
            colors.push(*color);
        }
    }
    colors.sort_by_key(|color| color_sort_key(*color));
    let Some(&only) = colors.first() else {
        return ReducedCell {
            background: Color::Reset,
            foreground: Color::Reset,
            mask: 0,
        };
    };
    if colors.len() == 1 {
        return ReducedCell {
            background: only,
            foreground: only,
            mask: 0,
        };
    }

    let mut best: Option<(u64, usize, usize, u8)> = None;
    for background in 0..colors.len() - 1 {
        for foreground in background + 1..colors.len() {
            let (Some(&background_color), Some(&foreground_color)) =
                (colors.get(background), colors.get(foreground))
            else {
                continue;
            };
            let (error, mask) = score_pair(pixels, glyphs, background_color, foreground_color);
            if best
                .as_ref()
                .is_none_or(|(best_error, _, _, _)| error < *best_error)
            {
                best = Some((error, background, foreground, mask));
            }
        }
    }
    match best {
        Some((_, background, foreground, mask)) => ReducedCell {
            background: colors.get(background).copied().unwrap_or(only),
            foreground: colors.get(foreground).copied().unwrap_or(only),
            mask,
        },
        None => ReducedCell {
            background: only,
            foreground: only,
            mask: 0,
        },
    }
}

fn score_pair(
    pixels: &[Color],
    glyphs: GlyphSet,
    background: Color,
    foreground: Color,
) -> (u64, u8) {
    let background_rgb = color_rgb(background);
    let foreground_rgb = color_rgb(foreground);
    let mut error = 0_u64;
    let mut mask = 0_u8;
    for (index, color) in pixels.iter().enumerate() {
        let rgb = color_rgb(*color);
        let background_error = squared_distance(rgb, background_rgb);
        let foreground_error = squared_distance(rgb, foreground_rgb);
        if foreground_error < background_error {
            mask |= bit_for_pixel(glyphs, index);
            error += foreground_error;
        } else {
            error += background_error;
        }
    }
    (error, mask)
}

fn bit_for_pixel(glyphs: GlyphSet, index: usize) -> u8 {
    if glyphs != GlyphSet::Braille {
        return 1_u8.checked_shl(index as u32).unwrap_or(0);
    }
    // Braille dots are numbered down the left column (1,2,3,7), then down
    // the right (4,5,6,8), unlike the row-major block glyphs.
    const BRAILLE_BITS: [u8; 8] = [0x01, 0x08, 0x02, 0x10, 0x04, 0x20, 0x40, 0x80];
    BRAILLE_BITS.get(index).copied().unwrap_or(0)
}

fn braille_glyph(mask: u8) -> char {
    if mask == 0 {
        ' '
    } else {
        char::from_u32(0x2800 + u32::from(mask)).unwrap_or(' ')
    }
}

fn color_rgb(color: Color) -> (u8, u8, u8) {
    // Reset has no portable RGB value. Black supplies a stable distance metric;
    // the emitted Reset itself is preserved and still follows terminal colors.
    resolve_to_rgb(color).unwrap_or((0, 0, 0))
}

fn squared_distance(a: (u8, u8, u8), b: (u8, u8, u8)) -> u64 {
    let dr = i32::from(a.0) - i32::from(b.0);
    let dg = i32::from(a.1) - i32::from(b.1);
    let db = i32::from(a.2) - i32::from(b.2);
    (dr * dr + dg * dg + db * db) as u64
}

fn color_sort_key(color: Color) -> (u8, u8, u8, u8) {
    match color {
        Color::Reset => (0, 0, 0, 0),
        Color::Rgb(r, g, b) => (1, r, g, b),
        Color::Indexed(index) => (2, index, 0, 0),
        Color::Black => (3, 0, 0, 0),
        Color::Red => (3, 1, 0, 0),
        Color::Green => (3, 2, 0, 0),
        Color::Yellow => (3, 3, 0, 0),
        Color::Blue => (3, 4, 0, 0),
        Color::Magenta => (3, 5, 0, 0),
        Color::Cyan => (3, 6, 0, 0),
        Color::Gray => (3, 7, 0, 0),
        Color::DarkGray => (3, 8, 0, 0),
        Color::LightRed => (3, 9, 0, 0),
        Color::LightGreen => (3, 10, 0, 0),
        Color::LightYellow => (3, 11, 0, 0),
        Color::LightBlue => (3, 12, 0, 0),
        Color::LightMagenta => (3, 13, 0, 0),
        Color::LightCyan => (3, 14, 0, 0),
        Color::White => (3, 15, 0, 0),
    }
}

#[cfg(test)]
mod tests;
