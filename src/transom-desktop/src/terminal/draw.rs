//! Draws the terminal's text grid into a picture, a cell at a time, with
//! Cascadia Mono (Windows Terminal's font) and Windows Terminal's
//! "Campbell" colours.

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use std::collections::HashMap;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;
use swash::FontRef;

const FONT: &str = "/usr/share/fonts/cascadia-code/CascadiaMono.ttf";

/// Windows Terminal's Campbell scheme: the 16 colours, then foreground and
/// background. The cursor and selection are Transom's burnt orange.
const CAMPBELL: [u32; 16] = [
    0x0C0C0C, 0xC50F1F, 0x13A10E, 0xC19C00, 0x0037DA, 0x881798, 0x3A96DD, 0xCCCCCC, 0x767676, 0xE74856, 0x16C60C, 0xF9F1A5, 0x3B78FF, 0xB4009E, 0x61D6D6, 0xF2F2F2,
];
pub const FG: Rgb = Rgb { r: 0xCC, g: 0xCC, b: 0xCC };
pub const BG: Rgb = Rgb { r: 0x0C, g: 0x0C, b: 0x0C };
const CURSOR: Rgb = Rgb { r: 0xFF, g: 0x6B, b: 0x1A };
const SELECTION: Rgb = Rgb { r: 0x6B, g: 0x2E, b: 0x0C };

struct Glyph {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

pub struct Painter {
    data: Vec<u8>,
    size: f32,
    pub cell_w: u32,
    pub cell_h: u32,
    ascent: f32,
    ctx: ScaleContext,
    cache: HashMap<(char, bool), Option<Glyph>>,
}

impl Painter {
    pub fn new(size: f32) -> Result<Painter, String> {
        let data = std::fs::read(FONT).map_err(|e| format!("{FONT}: {e}"))?;
        let (cell_w, cell_h, ascent) = {
            let font = FontRef::from_index(&data, 0).ok_or("Cascadia Mono can't be read")?;
            let m = font.metrics(&[]).scale(size);
            let gid = font.charmap().map('M');
            let adv = font.glyph_metrics(&[]).scale(size).advance_width(gid);
            (adv.round().max(1.0) as u32, (m.ascent + m.descent + m.leading).ceil().max(1.0) as u32 + 2, m.ascent + 1.0)
        };
        Ok(Painter { data, size, cell_w, cell_h, ascent, ctx: ScaleContext::new(), cache: HashMap::new() })
    }

    fn glyph(&mut self, c: char, bold: bool) -> Option<&Glyph> {
        if !self.cache.contains_key(&(c, bold)) {
            let g = (|| {
                let font = FontRef::from_index(&self.data, 0)?;
                let gid = font.charmap().map(c);
                if gid == 0 {
                    return None;
                }
                let vars: &[(&str, f32)] = if bold { &[("wght", 700.0)] } else { &[] };
                let mut scaler = self.ctx.builder(font).size(self.size).hint(true).variations(vars.iter().copied()).build();
                let img = Render::new(&[Source::Outline]).format(Format::Alpha).render(&mut scaler, gid)?;
                Some(Glyph { left: img.placement.left, top: img.placement.top, width: img.placement.width, height: img.placement.height, alpha: img.data })
            })();
            self.cache.insert((c, bold), g);
        }
        self.cache.get(&(c, bold)).and_then(Option::as_ref)
    }

    /// Paints one cell at (col, row) into an RGBA picture `stride` pixels wide.
    #[allow(clippy::too_many_arguments)]
    pub fn cell(&mut self, px: &mut [u8], stride: u32, col: u32, row: u32, c: char, fg: Rgb, bg: Rgb, flags: Flags, wide: bool) {
        let (cw, ch) = (self.cell_w, self.cell_h);
        let w = if wide { cw * 2 } else { cw };
        let (x0, y0) = (col * cw, row * ch);
        let height = (px.len() as u32 / 4) / stride.max(1);
        for y in y0..(y0 + ch).min(height) {
            for x in x0..(x0 + w).min(stride) {
                let i = ((y * stride + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[bg.r, bg.g, bg.b, 255]);
            }
        }
        if flags.intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE) {
            let y = y0 + ch - 2;
            for x in x0..(x0 + w).min(stride) {
                let i = ((y * stride + x) * 4) as usize;
                if i + 4 <= px.len() {
                    px[i..i + 4].copy_from_slice(&[fg.r, fg.g, fg.b, 255]);
                }
            }
        }
        if c == ' ' || c == '\0' || flags.contains(Flags::HIDDEN) {
            return;
        }
        let ascent = self.ascent;
        let Some(g) = self.glyph(c, flags.contains(Flags::BOLD)) else { return };
        let gx = x0 as i32 + g.left;
        let gy = y0 as i32 + ascent.round() as i32 - g.top;
        for yy in 0..g.height as i32 {
            for xx in 0..g.width as i32 {
                let (x, y) = (gx + xx, gy + yy);
                if x < 0 || y < 0 || x as u32 >= stride || y as u32 >= height {
                    continue;
                }
                let a = g.alpha[(yy as u32 * g.width + xx as u32) as usize] as u32;
                if a == 0 {
                    continue;
                }
                let i = ((y as u32 * stride + x as u32) * 4) as usize;
                let blend = |f: u8, b: u8| ((f as u32 * a + b as u32 * (255 - a)) / 255) as u8;
                px[i] = blend(fg.r, px[i]);
                px[i + 1] = blend(fg.g, px[i + 1]);
                px[i + 2] = blend(fg.b, px[i + 2]);
            }
        }
    }

    /// The cursor: a block over the cell (an outline when the window
    /// doesn't have the keyboard).
    pub fn cursor(&self, px: &mut [u8], stride: u32, col: u32, row: u32, focused: bool) {
        let (cw, ch) = (self.cell_w, self.cell_h);
        let height = (px.len() as u32 / 4) / stride.max(1);
        for y in row * ch..((row + 1) * ch).min(height) {
            for x in col * cw..((col + 1) * cw).min(stride) {
                let edge = y == row * ch || y == (row + 1) * ch - 1 || x == col * cw || x == (col + 1) * cw - 1;
                let i = ((y * stride + x) * 4) as usize;
                if focused {
                    // An orange block with the character under it in the
                    // background colour, so it stays readable.
                    let lum = (px[i] as u32 * 3 + px[i + 1] as u32 * 6 + px[i + 2] as u32) / 10;
                    let t = lum.min(255);
                    let mix = |c: u8, b: u8| ((c as u32 * (255 - t) + b as u32 * t) / 255) as u8;
                    px[i] = mix(CURSOR.r, BG.r);
                    px[i + 1] = mix(CURSOR.g, BG.g);
                    px[i + 2] = mix(CURSOR.b, BG.b);
                } else if edge {
                    px[i..i + 3].copy_from_slice(&[CURSOR.r, CURSOR.g, CURSOR.b]);
                }
            }
        }
    }
}

/// A cell colour as RGB, with the terminal's own changes (OSC 4/10/11).
pub fn rgb(c: Color, colors: &Colors, bold: bool, dim: bool) -> Rgb {
    let v = match c {
        Color::Spec(rgb) => rgb,
        Color::Named(n) => {
            let idx = n as usize;
            if let Some(o) = colors[idx] {
                o
            } else {
                match n {
                    NamedColor::Foreground | NamedColor::BrightForeground => FG,
                    NamedColor::Background => BG,
                    NamedColor::Cursor => CURSOR,
                    NamedColor::DimForeground => dimmed(FG),
                    _ if idx < 16 => {
                        // Bold text in the first 8 colours shows bright, as on Windows.
                        let i = if bold && idx < 8 { idx + 8 } else { idx };
                        hex(CAMPBELL[i])
                    }
                    _ if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&idx) => dimmed(hex(CAMPBELL[idx - NamedColor::DimBlack as usize])),
                    _ => FG,
                }
            }
        }
        Color::Indexed(i) => colors[i as usize].unwrap_or_else(|| indexed(i)),
    };
    if dim { dimmed(v) } else { v }
}

fn hex(v: u32) -> Rgb {
    Rgb { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 }
}

fn dimmed(c: Rgb) -> Rgb {
    Rgb { r: (c.r as u32 * 2 / 3) as u8, g: (c.g as u32 * 2 / 3) as u8, b: (c.b as u32 * 2 / 3) as u8 }
}

/// The 256-colour palette: 16 named, a 6x6x6 cube, then 24 greys.
fn indexed(i: u8) -> Rgb {
    match i {
        0..=15 => hex(CAMPBELL[i as usize]),
        16..=231 => {
            let n = i - 16;
            let step = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Rgb { r: step(n / 36), g: step((n / 6) % 6), b: step(n % 6) }
        }
        _ => {
            let g = 8 + (i - 232) * 10;
            Rgb { r: g, g, b: g }
        }
    }
}

pub fn selection_colour() -> Rgb {
    SELECTION
}
