//! The markup window's drawing (docs/screen-sharing.md, "The screenshot
//! tool"): arrows, rectangles, a highlighter, text, redaction, and a pen
//! for freehand drawing (R16), with undo and redo.
//!
//! A snip is a list of marks over the picture; the window shows, copies
//! and saves `render()`, which draws them all into a fresh copy of the
//! picture. Redaction is part of that flattening, never a layer: a black
//! box sets every pixel inside it to black, and a blur replaces each
//! 16-pixel block inside it by the block's average colour (a mosaic, then
//! nothing of the detail is left to recover; a true blur can be partly
//! undone). What is copied or saved is only ever the flattened picture,
//! so no original pixel of a redacted area survives in a PNG or on the
//! clipboard (the tests check both).

use image::{Rgba, RgbaImage};

/// The mosaic's block size for blurring (pixels).
pub const BLOCK: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Arrow,
    Rectangle,
    Highlighter,
    Text,
    Blur,
    BlackOut,
    /// Freehand, solid (R16).
    Pen,
}

impl Tool {
    pub fn from_index(i: i32) -> Tool {
        match i {
            0 => Tool::Arrow,
            1 => Tool::Rectangle,
            2 => Tool::Highlighter,
            3 => Tool::Text,
            4 => Tool::Blur,
            6 => Tool::Pen,
            _ => Tool::BlackOut,
        }
    }
}

/// One mark, in picture pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Arrow { from: (f32, f32), to: (f32, f32), color: [u8; 3], width: f32 },
    Rectangle { a: (f32, f32), b: (f32, f32), color: [u8; 3], width: f32 },
    /// A freehand stroke, see-through (a highlighter pen).
    Highlight { points: Vec<(f32, f32)>, color: [u8; 3], width: f32 },
    /// A freehand stroke, solid (the pen).
    Pen { points: Vec<(f32, f32)>, color: [u8; 3], width: f32 },
    Text { at: (f32, f32), text: String, color: [u8; 3], size: f32 },
    Blur { a: (i32, i32), b: (i32, i32) },
    BlackOut { a: (i32, i32), b: (i32, i32) },
}

/// A picture with its marks, and what undo took off.
pub struct Doc {
    pub base: RgbaImage,
    pub marks: Vec<Mark>,
    undone: Vec<Mark>,
}

impl Doc {
    pub fn new(base: RgbaImage) -> Doc {
        Doc { base, marks: Vec::new(), undone: Vec::new() }
    }

    pub fn add(&mut self, m: Mark) {
        self.marks.push(m);
        self.undone.clear();
    }

    pub fn undo(&mut self) -> bool {
        match self.marks.pop() {
            Some(m) => {
                self.undone.push(m);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.undone.pop() {
            Some(m) => {
                self.marks.push(m);
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.marks.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// Whether a redaction is among the marks (the window then reminds that
    /// the original snip is still in Pictures\Screenshots until saved over).
    pub fn has_redaction(&self) -> bool {
        self.marks.iter().any(|m| matches!(m, Mark::Blur { .. } | Mark::BlackOut { .. }))
    }

    /// The picture with every mark drawn in, in order (a mark drawn after a
    /// redaction shows over it; one before is redacted with the picture).
    pub fn render(&self) -> RgbaImage {
        self.render_with(None)
    }

    /// As render, with a mark being drawn (the drag in progress).
    pub fn render_with(&self, extra: Option<&Mark>) -> RgbaImage {
        let mut img = self.base.clone();
        let font = Font::load();
        for m in self.marks.iter().chain(extra) {
            draw(&mut img, m, font.as_ref());
        }
        img
    }
}

/// A rectangle from two corners, clipped to the picture: (x0, y0, x1, y1),
/// x1 and y1 exclusive.
fn clip(a: (i32, i32), b: (i32, i32), w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let x0 = a.0.min(b.0).clamp(0, w as i32) as u32;
    let x1 = a.0.max(b.0).clamp(0, w as i32) as u32;
    let y0 = a.1.min(b.1).clamp(0, h as i32) as u32;
    let y1 = a.1.max(b.1).clamp(0, h as i32) as u32;
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

/// Sets every pixel in the rectangle to opaque black.
pub fn black_out(img: &mut RgbaImage, a: (i32, i32), b: (i32, i32)) {
    let Some((x0, y0, x1, y1)) = clip(a, b, img.width(), img.height()) else { return };
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
        }
    }
}

/// Replaces each BLOCK-sized block of the rectangle (aligned to the
/// rectangle's corner) by its average colour.
pub fn mosaic(img: &mut RgbaImage, a: (i32, i32), b: (i32, i32)) {
    let Some((x0, y0, x1, y1)) = clip(a, b, img.width(), img.height()) else { return };
    let mut by = y0;
    while by < y1 {
        let ey = (by + BLOCK).min(y1);
        let mut bx = x0;
        while bx < x1 {
            let ex = (bx + BLOCK).min(x1);
            let mut sum = [0u64; 3];
            let n = ((ex - bx) * (ey - by)) as u64;
            for y in by..ey {
                for x in bx..ex {
                    let p = img.get_pixel(x, y).0;
                    sum[0] += p[0] as u64;
                    sum[1] += p[1] as u64;
                    sum[2] += p[2] as u64;
                }
            }
            let avg = Rgba([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255]);
            for y in by..ey {
                for x in bx..ex {
                    img.put_pixel(x, y, avg);
                }
            }
            bx = ex;
        }
        by = ey;
    }
}

/// Blends a colour into a pixel with coverage `a` (0..1).
fn blend(img: &mut RgbaImage, x: i32, y: i32, c: [u8; 3], a: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || a <= 0.0 {
        return;
    }
    let a = a.min(1.0);
    let p = img.get_pixel_mut(x as u32, y as u32);
    for i in 0..3 {
        p.0[i] = (c[i] as f32 * a + p.0[i] as f32 * (1.0 - a)).round() as u8;
    }
}

/// Distance from p to the segment ab.
fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

/// A thick line, antialiased, with coverage times `alpha`; `cover`
/// marks pixels already drawn (so a highlighter stroke doesn't darken
/// where its segments overlap).
fn line(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), width: f32, c: [u8; 3], alpha: f32, cover: &mut Option<Vec<f32>>) {
    let r = width / 2.0;
    let x0 = (a.0.min(b.0) - r - 1.0).floor() as i32;
    let x1 = (a.0.max(b.0) + r + 1.0).ceil() as i32;
    let y0 = (a.1.min(b.1) - r - 1.0).floor() as i32;
    let y1 = (a.1.max(b.1) + r + 1.0).ceil() as i32;
    let w = img.width() as i32;
    for y in y0.max(0)..=y1.min(img.height() as i32 - 1) {
        for x in x0.max(0)..=x1.min(w - 1) {
            let d = seg_dist((x as f32 + 0.5, y as f32 + 0.5), a, b);
            let cov = (r + 0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            match cover {
                Some(cv) => {
                    let i = (y * w + x) as usize;
                    if cov > cv[i] {
                        cv[i] = cov;
                    }
                }
                None => blend(img, x, y, c, cov * alpha),
            }
        }
    }
}

fn draw(img: &mut RgbaImage, m: &Mark, font: Option<&Font>) {
    match m {
        Mark::Arrow { from, to, color, width } => {
            line(img, *from, *to, *width, *color, 1.0, &mut None);
            // The head: two strokes back from the tip, 30 degrees out.
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let len = (dx * dx + dy * dy).sqrt().max(1.0);
            let head = (width * 4.0).max(12.0).min(len * 0.6);
            let (ux, uy) = (dx / len, dy / len);
            for s in [-1.0f32, 1.0] {
                let (c, si) = (0.866f32, 0.5f32 * s);
                let (hx, hy) = (ux * c - uy * si, ux * si + uy * c);
                line(img, *to, (to.0 - hx * head, to.1 - hy * head), *width, *color, 1.0, &mut None);
            }
        }
        Mark::Rectangle { a, b, color, width } => {
            let (x0, y0, x1, y1) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
            for (p, q) in [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))] {
                line(img, p, q, *width, *color, 1.0, &mut None);
            }
        }
        Mark::Highlight { points, color, width } => stroke(img, points, *color, *width, 0.4),
        Mark::Pen { points, color, width } => stroke(img, points, *color, *width, 1.0),
        Mark::Text { at, text, color, size } => {
            if let Some(f) = font {
                f.draw(img, *at, text, *color, *size);
            }
        }
        Mark::Blur { a, b } => mosaic(img, *a, *b),
        Mark::BlackOut { a, b } => black_out(img, *a, *b),
    }
}

/// A freehand stroke through the points, its segments joined without
/// darkening where they overlap; `alpha` below 1 lets the picture show
/// through (the highlighter).
fn stroke(img: &mut RgbaImage, points: &[(f32, f32)], color: [u8; 3], width: f32, alpha: f32) {
    let n = (img.width() * img.height()) as usize;
    let mut cover = Some(vec![0.0f32; n]);
    if points.len() == 1 {
        line(img, points[0], points[0], width, color, 1.0, &mut cover);
    }
    for p in points.windows(2) {
        line(img, p[0], p[1], width, color, 1.0, &mut cover);
    }
    let cover = cover.unwrap();
    let w = img.width();
    for (i, cv) in cover.iter().enumerate() {
        if *cv > 0.0 {
            blend(img, (i as u32 % w) as i32, (i as u32 / w) as i32, color, cv * alpha);
        }
    }
}

/// Text in Transom's interface font (Selawik), drawn with swash.
pub struct Font {
    data: Vec<u8>,
}

const FONTS: &[&str] = &["/usr/share/fonts/selawik/selawksb.ttf", "/usr/share/fonts/selawik/selawk.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/dejavu/DejaVuSans.ttf"];

impl Font {
    pub fn load() -> Option<Font> {
        FONTS.iter().find_map(|p| std::fs::read(p).ok()).filter(|d| swash::FontRef::from_index(d, 0).is_some()).map(|data| Font { data })
    }

    /// Draws `text` with its top-left corner at `at` (lines split at \n).
    pub fn draw(&self, img: &mut RgbaImage, at: (f32, f32), text: &str, color: [u8; 3], size: f32) {
        use swash::scale::{Render, ScaleContext, Source};
        use swash::zeno::Format;
        let Some(font) = swash::FontRef::from_index(&self.data, 0) else { return };
        let m = font.metrics(&[]).scale(size);
        let line_h = (m.ascent + m.descent + m.leading).ceil();
        let gm = font.glyph_metrics(&[]).scale(size);
        let mut ctx = ScaleContext::new();
        let mut scaler = ctx.builder(font).size(size).hint(true).build();
        for (li, l) in text.lines().enumerate() {
            let mut x = at.0;
            let base = at.1 + m.ascent + li as f32 * line_h;
            for ch in l.chars() {
                let gid = font.charmap().map(ch);
                if let Some(g) = Render::new(&[Source::Outline]).format(Format::Alpha).render(&mut scaler, gid) {
                    let gx = x.round() as i32 + g.placement.left;
                    let gy = base.round() as i32 - g.placement.top;
                    for yy in 0..g.placement.height as i32 {
                        for xx in 0..g.placement.width as i32 {
                            let a = g.data[(yy as u32 * g.placement.width + xx as u32) as usize] as f32 / 255.0;
                            blend(img, gx + xx, gy + yy, color, a);
                        }
                    }
                }
                x += gm.advance_width(gid);
            }
        }
    }
}

/// The picture as PNG bytes (what is saved and put on the clipboard).
pub fn png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of noise (every pixel different from its neighbours).
    fn noise(w: u32, h: u32) -> RgbaImage {
        let mut s: u32 = 0x1234_5678;
        RgbaImage::from_fn(w, h, |_, _| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            Rgba([s as u8, (s >> 8) as u8, (s >> 16) as u8, 255])
        })
    }

    #[test]
    fn black_out_leaves_no_original_pixel_in_png() {
        let base = noise(100, 80);
        let mut d = Doc::new(base.clone());
        d.add(Mark::BlackOut { a: (60, 50), b: (10, 20) });
        let bytes = png(&d.render()).unwrap();
        let back = image::load_from_memory(&bytes).unwrap().to_rgba8();
        for y in 0..80 {
            for x in 0..100 {
                let inside = (10..60).contains(&x) && (20..50).contains(&y);
                if inside {
                    assert_eq!(back.get_pixel(x, y).0, [0, 0, 0, 255], "pixel {x},{y} not black");
                } else {
                    assert_eq!(back.get_pixel(x, y), base.get_pixel(x, y), "pixel {x},{y} outside changed");
                }
            }
        }
        // The base itself is untouched (undo brings the picture back in the
        // window), but nothing written out contains it.
        assert!(d.undo());
        assert_eq!(d.render(), base);
    }

    #[test]
    fn blur_keeps_only_block_averages() {
        let base = noise(70, 45);
        let mut d = Doc::new(base.clone());
        d.add(Mark::Blur { a: (5, 5), b: (69, 44) });
        let bytes = png(&d.render()).unwrap();
        let out = image::load_from_memory(&bytes).unwrap().to_rgba8();
        let mut same = 0;
        let mut total = 0;
        let mut by = 5;
        while by < 44 {
            let mut bx = 5;
            while bx < 69 {
                let first = *out.get_pixel(bx, by);
                for y in by..(by + BLOCK).min(44) {
                    for x in bx..(bx + BLOCK).min(69) {
                        assert_eq!(*out.get_pixel(x, y), first, "block at {bx},{by} isn't one colour");
                        total += 1;
                        if out.get_pixel(x, y) == base.get_pixel(x, y) {
                            same += 1;
                        }
                    }
                }
                bx += BLOCK;
            }
            by += BLOCK;
        }
        // With noise underneath, an original pixel matching its block's
        // average is a coincidence: almost none.
        assert!(same * 100 < total, "{same} of {total} original pixels survived");
        // Outside, unchanged.
        assert_eq!(out.get_pixel(2, 2), base.get_pixel(2, 2));
    }

    #[test]
    fn marks_under_a_later_redaction_are_redacted_too() {
        let mut d = Doc::new(RgbaImage::from_pixel(40, 40, Rgba([255, 255, 255, 255])));
        d.add(Mark::Rectangle { a: (5.0, 5.0), b: (30.0, 30.0), color: [255, 0, 0], width: 3.0 });
        d.add(Mark::BlackOut { a: (0, 0), b: (40, 40) });
        assert!(d.render().pixels().all(|p| p.0 == [0, 0, 0, 255]));
        assert!(d.has_redaction());
    }

    #[test]
    fn undo_and_redo() {
        let mut d = Doc::new(RgbaImage::new(10, 10));
        assert!(!d.can_undo() && !d.can_redo());
        d.add(Mark::BlackOut { a: (0, 0), b: (5, 5) });
        d.add(Mark::Blur { a: (0, 0), b: (5, 5) });
        assert!(d.undo());
        assert_eq!(d.marks.len(), 1);
        assert!(d.can_redo());
        assert!(d.redo());
        assert_eq!(d.marks.len(), 2);
        assert!(d.undo());
        // a new mark forgets what was undone
        d.add(Mark::Highlight { points: vec![(1.0, 1.0)], color: [255, 255, 0], width: 4.0 });
        assert!(!d.can_redo());
    }

    #[test]
    fn strokes_land_where_drawn() {
        let mut d = Doc::new(RgbaImage::from_pixel(60, 60, Rgba([255, 255, 255, 255])));
        d.add(Mark::Arrow { from: (5.0, 30.0), to: (50.0, 30.0), color: [255, 0, 0], width: 4.0 });
        let img = d.render();
        assert_eq!(img.get_pixel(25, 30).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(25, 10).0, [255, 255, 255, 255]);
        // the head's strokes go back and out from the tip
        assert_ne!(img.get_pixel(44, 26).0, [255, 255, 255, 255]);
        // a highlighter is see-through: yellowish, not solid yellow
        let mut d = Doc::new(RgbaImage::from_pixel(30, 30, Rgba([0, 0, 255, 255])));
        d.add(Mark::Highlight { points: vec![(2.0, 15.0), (28.0, 15.0), (2.0, 15.0)], color: [255, 255, 0], width: 8.0 });
        let p = d.render().get_pixel(15, 15).0;
        assert!(p[0] > 50 && p[0] < 255 && p[2] > 50, "highlight {p:?}");
        // the pen is solid, going back over itself too, and nowhere else
        let mut d = Doc::new(RgbaImage::from_pixel(30, 30, Rgba([0, 0, 255, 255])));
        d.add(Mark::Pen { points: vec![(2.0, 15.0), (28.0, 15.0), (2.0, 15.0)], color: [255, 0, 0], width: 4.0 });
        let img = d.render();
        assert_eq!(img.get_pixel(15, 15).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(15, 25).0, [0, 0, 255, 255]);
        assert_eq!(Tool::from_index(6), Tool::Pen);
        // overlapping segments don't darken: the same as a single pass
        let mut single = Doc::new(RgbaImage::from_pixel(30, 30, Rgba([0, 0, 255, 255])));
        single.add(Mark::Highlight { points: vec![(2.0, 15.0), (28.0, 15.0)], color: [255, 255, 0], width: 8.0 });
        assert_eq!(single.render().get_pixel(15, 15).0, p);
    }

    #[test]
    fn text_draws_when_a_font_is_there() {
        let Some(_) = Font::load() else { return };
        let mut d = Doc::new(RgbaImage::from_pixel(120, 40, Rgba([255, 255, 255, 255])));
        d.add(Mark::Text { at: (4.0, 4.0), text: "Bug".into(), color: [0, 0, 0], size: 24.0 });
        assert!(d.render().pixels().any(|p| p.0[0] < 128));
    }
}
