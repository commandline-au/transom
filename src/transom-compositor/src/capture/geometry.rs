//! Screen capture's arithmetic, kept apart so it can be unit-tested
//! without a GPU: rectangles drawn by the person, cropping and joining
//! pictures, the picker's layout, pixel formats.
//!
//! Pictures in memory are DRM ABGR8888 (bytes R, G, B, A in memory), what
//! GLES reads back without extensions and what PNG wants.

/// A rectangle in whole pixels (logical or physical, as the caller says).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    /// The rectangle between two corners, in any order (a drag up and left).
    pub fn from_corners(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
        Rect { x: x0.min(x1), y: y0.min(y1), w: (x1 - x0).abs(), h: (y1 - y0).abs() }
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = (self.x + self.w).min(o.x + o.w);
        let b = (self.y + self.h).min(o.y + o.h);
        (r > x && b > y).then(|| Rect::new(x, y, r - x, b - y))
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// Scaled by `s`, edges rounded outwards (so nothing is cut off).
    pub fn scale_out(&self, s: f64) -> Rect {
        let x0 = (self.x as f64 * s).floor() as i32;
        let y0 = (self.y as f64 * s).floor() as i32;
        let x1 = ((self.x + self.w) as f64 * s).ceil() as i32;
        let y1 = ((self.y + self.h) as f64 * s).ceil() as i32;
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

/// A picture in memory, ABGR8888.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Bytes per row (at least width * 4).
    pub stride: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

impl Picture {
    pub fn new(width: u32, height: u32) -> Picture {
        Picture { width, height, stride: width * 4, pixels: vec![0; (width * height * 4) as usize] }
    }

    /// From rows read back with their own stride (copied, so the mapping
    /// can be freed at once).
    pub fn from_rows(width: u32, height: u32, stride: u32, data: &[u8]) -> Option<Picture> {
        if stride < width * 4 || data.len() < (stride as usize) * (height as usize).saturating_sub(1) + width as usize * 4 {
            return None;
        }
        let mut p = Picture::new(width, height);
        for y in 0..height as usize {
            let src = &data[y * stride as usize..y * stride as usize + width as usize * 4];
            p.pixels[y * p.stride as usize..y * p.stride as usize + width as usize * 4].copy_from_slice(src);
        }
        Some(p)
    }

    /// The colour at a point (R, G, B), or None outside.
    pub fn pixel(&self, x: u32, y: u32) -> Option<(u8, u8, u8)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = y as usize * self.stride as usize + x as usize * 4;
        Some((self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]))
    }

    /// The part inside `r` (clipped to the picture); None if nothing is left.
    pub fn crop(&self, r: Rect) -> Option<Picture> {
        let r = r.intersect(&Rect::new(0, 0, self.width as i32, self.height as i32))?;
        let mut out = Picture::new(r.w as u32, r.h as u32);
        for row in 0..r.h as usize {
            let s = (r.y as usize + row) * self.stride as usize + r.x as usize * 4;
            let d = row * out.stride as usize;
            out.pixels[d..d + r.w as usize * 4].copy_from_slice(&self.pixels[s..s + r.w as usize * 4]);
        }
        Some(out)
    }

    /// Copies `src` in at (x, y), clipped.
    pub fn paste(&mut self, src: &Picture, x: i32, y: i32) {
        let Some(r) = Rect::new(x, y, src.width as i32, src.height as i32).intersect(&Rect::new(0, 0, self.width as i32, self.height as i32)) else { return };
        for row in 0..r.h {
            let sy = (r.y - y + row) as usize;
            let sx = (r.x - x) as usize;
            let s = sy * src.stride as usize + sx * 4;
            let d = (r.y + row) as usize * self.stride as usize + r.x as usize * 4;
            self.pixels[d..d + r.w as usize * 4].copy_from_slice(&src.pixels[s..s + r.w as usize * 4]);
        }
    }

    /// Every pixel opaque (screens are; the read-back alpha may not be).
    pub fn make_opaque(&mut self) {
        for y in 0..self.height as usize {
            let row = &mut self.pixels[y * self.stride as usize..y * self.stride as usize + self.width as usize * 4];
            for px in row.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }
    }
}

/// One screen's picture and where it is on the desktop.
pub struct Placed<'a> {
    /// Logical position and size of the screen.
    pub geometry: Rect,
    pub picture: &'a Picture,
}

/// The whole desktop as one picture (Print Screen with several screens,
/// as Windows makes it). Each screen goes in at its logical position times
/// the largest scale, at its own picture's size: screens of mixed scale
/// keep their own pixels (no resampling), with gaps where they don't fill
/// their place. Returns the picture and the scale used.
pub fn join(screens: &[Placed<'_>]) -> Option<(Picture, f64)> {
    let first = screens.first()?;
    let scale = screens.iter().map(|s| s.picture.width as f64 / s.geometry.w.max(1) as f64).fold(0.0, f64::max).max(1.0);
    let (mut x0, mut y0, mut x1, mut y1) = (first.geometry.x, first.geometry.y, i32::MIN, i32::MIN);
    for s in screens {
        x0 = x0.min(s.geometry.x);
        y0 = y0.min(s.geometry.y);
    }
    for s in screens {
        let px = ((s.geometry.x - x0) as f64 * scale).round() as i32;
        let py = ((s.geometry.y - y0) as f64 * scale).round() as i32;
        x1 = x1.max(px + s.picture.width as i32);
        y1 = y1.max(py + s.picture.height as i32);
    }
    let mut out = Picture::new(x1.max(1) as u32, y1.max(1) as u32);
    for s in screens {
        let px = ((s.geometry.x - x0) as f64 * scale).round() as i32;
        let py = ((s.geometry.y - y0) as f64 * scale).round() as i32;
        out.paste(s.picture, px, py);
    }
    out.make_opaque();
    Some((out, scale))
}

/// The pixel formats Transom hands out for shm captures, and how to write
/// an ABGR8888 picture's row into each (wl_shm format codes).
pub const SHM_ARGB8888: u32 = 0;
pub const SHM_XRGB8888: u32 = 1;
pub const SHM_ABGR8888: u32 = 0x3432_4241;
pub const SHM_XBGR8888: u32 = 0x3432_4258;

/// Formats offered, best first: Chromium, OBS and the rest take BGRx/BGRA
/// (ARGB8888/XRGB8888) without converting.
pub const SHM_FORMATS: [u32; 4] = [SHM_XRGB8888, SHM_ARGB8888, SHM_XBGR8888, SHM_ABGR8888];

/// Writes ABGR8888 rows into a buffer of `format` with `dst_stride`.
/// Returns false if the format is unknown or the buffer too small.
pub fn write_rows(src: &[u8], src_stride: usize, width: usize, height: usize, format: u32, dst: &mut [u8], dst_stride: usize) -> bool {
    let swap = match format {
        SHM_ARGB8888 | SHM_XRGB8888 => true,
        SHM_ABGR8888 | SHM_XBGR8888 => false,
        _ => return false,
    };
    let opaque = matches!(format, SHM_XRGB8888 | SHM_XBGR8888);
    if dst_stride < width * 4 || src_stride < width * 4 || height == 0 || dst.len() < dst_stride * (height - 1) + width * 4 || src.len() < src_stride * (height - 1) + width * 4 {
        return false;
    }
    for y in 0..height {
        let s = &src[y * src_stride..y * src_stride + width * 4];
        let d = &mut dst[y * dst_stride..y * dst_stride + width * 4];
        if !swap && !opaque {
            d.copy_from_slice(s);
            continue;
        }
        for (dp, sp) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
            if swap {
                dp[0] = sp[2];
                dp[1] = sp[1];
                dp[2] = sp[0];
            } else {
                dp[..3].copy_from_slice(&sp[..3]);
            }
            dp[3] = if opaque { 255 } else { sp[3] };
        }
    }
    true
}

/// Where a window's picture goes inside a screen's card on the picker:
/// the screen (logical `screen`) shrunk to fit `card`, centred, and the
/// window's place on it.
pub fn place_in_card(card: Rect, screen: Rect, window: Rect) -> Option<Rect> {
    if screen.is_empty() || card.is_empty() {
        return None;
    }
    let k = (card.w as f64 / screen.w as f64).min(card.h as f64 / screen.h as f64);
    let fit_w = (screen.w as f64 * k).round() as i32;
    let fit_h = (screen.h as f64 * k).round() as i32;
    let ox = card.x + (card.w - fit_w) / 2;
    let oy = card.y + (card.h - fit_h) / 2;
    let w = window.intersect(&screen)?;
    let x = ox + ((w.x - screen.x) as f64 * k).round() as i32;
    let y = oy + ((w.y - screen.y) as f64 * k).round() as i32;
    let r = Rect::new(x, y, ((w.w as f64) * k).round().max(1.0) as i32, ((w.h as f64) * k).round().max(1.0) as i32);
    Some(r)
}

/// The picker's layout: a panel in the middle of the screen with the
/// screens' cards in one row and the windows' cards in a grid below.
#[derive(Debug, Clone, PartialEq)]
pub struct PickerLayout {
    pub panel: Rect,
    /// One per card: screens first, then windows. The picture area.
    pub cards: Vec<Rect>,
    /// Where the "Screens" and "Windows" headings go (y of each, or None).
    pub screens_label: Option<i32>,
    pub windows_label: Option<i32>,
}

pub const PICKER_HEAD: i32 = 92;
pub const PICKER_FOOT: i32 = 64;
pub const PICKER_LABEL: i32 = 28;
pub const CARD_TITLE: i32 = 26;

pub fn picker_layout(screen_w: i32, screen_h: i32, screens: usize, windows: usize) -> PickerLayout {
    let gap = 12;
    let panel_w = (screen_w - 80).clamp(320, 900);
    let inner = panel_w - 40;
    // Screens: one row, at most 4 wide.
    let scols = screens.clamp(1, 4) as i32;
    let sw = ((inner - (scols - 1) * gap) / scols).min(240);
    let sh = sw * 9 / 16 + CARD_TITLE;
    let srows = if screens == 0 { 0 } else { (screens as i32 + scols - 1) / scols };
    // Windows: a grid, 4 across, as many rows as fit; the rest scroll off
    // (the picker shows the 16 most recent windows).
    let wcols = 4;
    let ww = (inner - (wcols - 1) * gap) / wcols;
    let wh = ww * 3 / 4 + CARD_TITLE;
    let wrows = if windows == 0 { 0 } else { (windows.min(16) as i32 + wcols - 1) / wcols };
    let mut h = PICKER_HEAD + PICKER_FOOT;
    if srows > 0 {
        h += PICKER_LABEL + srows * (sh + gap);
    }
    if wrows > 0 {
        h += PICKER_LABEL + wrows * (wh + gap);
    }
    let h = h.min(screen_h - 40).max(200);
    let panel = Rect::new((screen_w - panel_w) / 2, (screen_h - h) / 2, panel_w, h);
    let mut y = panel.y + PICKER_HEAD;
    let mut cards = Vec::new();
    let mut screens_label = None;
    let mut windows_label = None;
    if srows > 0 {
        screens_label = Some(y);
        y += PICKER_LABEL;
        for i in 0..screens as i32 {
            let (c, r) = (i % scols, i / scols);
            cards.push(Rect::new(panel.x + 20 + c * (sw + gap), y + r * (sh + gap), sw, sh));
        }
        y += srows * (sh + gap);
    }
    if wrows > 0 {
        windows_label = Some(y);
        y += PICKER_LABEL;
        for i in 0..windows.min(16) as i32 {
            let (c, r) = (i % wcols, i / wcols);
            cards.push(Rect::new(panel.x + 20 + c * (ww + gap), y + r * (wh + gap), ww, wh));
        }
    }
    PickerLayout { panel, cards, screens_label, windows_label }
}

/// The size of a window's capture buffer: its outline in logical pixels
/// times the scale of the screen it is on, rounded up, at least 1x1.
/// The sharing border's width (Windows' yellow, 3 pixels).
pub const BORDER: i32 = 3;

/// The strips of the sharing border round `shared` that fall on `screen`
/// (desktop coordinates). A shared screen's border is inside its own edge
/// (so nothing of it falls on a neighbouring screen); a window's is round
/// its outline, kept inside `home`, the screen the window is mostly on (a
/// maximised window's border is then at that screen's edge, not off it).
pub fn border_strips(shared: Rect, is_screen: bool, home: Rect, screen: Rect) -> Vec<Rect> {
    let r = if is_screen {
        shared
    } else {
        let grown = Rect::new(shared.x - BORDER, shared.y - BORDER, shared.w + 2 * BORDER, shared.h + 2 * BORDER);
        match grown.intersect(&home) {
            Some(r) => r,
            None => return Vec::new(),
        }
    };
    let w = BORDER.min(r.w).min(r.h);
    [
        Rect::new(r.x, r.y, r.w, w),
        Rect::new(r.x, r.y + r.h - w, r.w, w),
        Rect::new(r.x, r.y, w, r.h),
        Rect::new(r.x + r.w - w, r.y, w, r.h),
    ]
    .iter()
    .filter_map(|e| e.intersect(&screen))
    .collect()
}

pub fn window_buffer_size(w: i32, h: i32, scale: f64) -> (u32, u32) {
    (((w as f64 * scale).ceil() as i64).clamp(1, 16384) as u32, ((h as f64 * scale).ceil() as i64).clamp(1, 16384) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Picture {
        let mut p = Picture::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = (y * p.stride + x * 4) as usize;
                p.pixels[i..i + 4].copy_from_slice(&f(x, y));
            }
        }
        p
    }

    #[test]
    fn corners_any_way_round() {
        assert_eq!(Rect::from_corners(50, 40, 10, 20), Rect::new(10, 20, 40, 20));
        assert!(Rect::from_corners(5, 5, 5, 9).is_empty());
        assert_eq!(Rect::new(0, 0, 10, 10).intersect(&Rect::new(5, 5, 10, 10)), Some(Rect::new(5, 5, 5, 5)));
        assert_eq!(Rect::new(0, 0, 10, 10).intersect(&Rect::new(10, 0, 5, 5)), None);
        assert_eq!(Rect::new(1, 1, 3, 3).scale_out(1.5), Rect::new(1, 1, 5, 5));
    }

    #[test]
    fn crop_and_paste() {
        let p = pic(8, 6, |x, y| [x as u8, y as u8, 0, 255]);
        let c = p.crop(Rect::new(2, 3, 4, 10)).unwrap();
        assert_eq!((c.width, c.height), (4, 3));
        assert_eq!(c.pixel(0, 0), Some((2, 3, 0)));
        assert_eq!(c.pixel(3, 2), Some((5, 5, 0)));
        assert!(p.crop(Rect::new(9, 0, 3, 3)).is_none());
        let mut big = Picture::new(10, 10);
        big.paste(&c, 8, 8);
        assert_eq!(big.pixel(8, 8), Some((2, 3, 0)));
        assert_eq!(big.pixel(9, 9), Some((3, 4, 0)));
    }

    #[test]
    fn from_rows_with_padding() {
        let data: Vec<u8> = (0..(3 * 12)).map(|i| i as u8).collect();
        let p = Picture::from_rows(2, 3, 12, &data).unwrap();
        assert_eq!(p.stride, 8);
        assert_eq!(p.pixel(0, 1), Some((12, 13, 14)));
        assert!(Picture::from_rows(4, 3, 12, &data).is_none());
    }

    #[test]
    fn join_two_screens_side_by_side() {
        let a = pic(4, 2, |_, _| [255, 0, 0, 0]);
        let b = pic(8, 4, |_, _| [0, 255, 0, 0]);
        // b is at 200% (8x4 pixels for a 4x2 logical screen), to the right.
        let (j, s) = join(&[Placed { geometry: Rect::new(0, 0, 4, 2), picture: &a }, Placed { geometry: Rect::new(4, 0, 4, 2), picture: &b }]).unwrap();
        assert_eq!(s, 2.0);
        assert_eq!((j.width, j.height), (16, 4));
        assert_eq!(j.pixel(0, 0), Some((255, 0, 0)));
        assert_eq!(j.pixel(8, 0), Some((0, 255, 0)));
        // opaque everywhere, gaps black
        assert_eq!(j.pixels[3], 255);
        assert_eq!(j.pixel(0, 3), Some((0, 0, 0)));
    }

    #[test]
    fn rows_in_each_format() {
        let src = [10u8, 20, 30, 40, 50, 60, 70, 80];
        let mut d = [0u8; 8];
        assert!(write_rows(&src, 8, 2, 1, SHM_ARGB8888, &mut d, 8));
        assert_eq!(d, [30, 20, 10, 40, 70, 60, 50, 80]);
        assert!(write_rows(&src, 8, 2, 1, SHM_XRGB8888, &mut d, 8));
        assert_eq!(d, [30, 20, 10, 255, 70, 60, 50, 255]);
        assert!(write_rows(&src, 8, 2, 1, SHM_ABGR8888, &mut d, 8));
        assert_eq!(d, src);
        assert!(write_rows(&src, 8, 2, 1, SHM_XBGR8888, &mut d, 8));
        assert_eq!(d, [10, 20, 30, 255, 50, 60, 70, 255]);
        assert!(!write_rows(&src, 8, 2, 1, 0x1234, &mut d, 8));
        let mut small = [0u8; 4];
        assert!(!write_rows(&src, 8, 2, 1, SHM_ARGB8888, &mut small, 8));
        // A wider destination stride keeps its padding untouched.
        let mut padded = [9u8; 24];
        assert!(write_rows(&[1, 2, 3, 4, 5, 6, 7, 8], 4, 1, 2, SHM_ABGR8888, &mut padded, 12));
        assert_eq!(&padded[..4], &[1, 2, 3, 4]);
        assert_eq!(&padded[4..12], &[9; 8]);
        assert_eq!(&padded[12..16], &[5, 6, 7, 8]);
    }

    #[test]
    fn windows_in_screen_cards() {
        // A 1920x1080 screen in a 192x108 card: a tenth.
        let r = place_in_card(Rect::new(0, 0, 192, 108), Rect::new(0, 0, 1920, 1080), Rect::new(100, 50, 800, 600)).unwrap();
        assert_eq!(r, Rect::new(10, 5, 80, 60));
        // A window on another screen isn't in this one's card.
        assert!(place_in_card(Rect::new(0, 0, 192, 108), Rect::new(0, 0, 1920, 1080), Rect::new(2000, 0, 100, 100)).is_none());
        // Letterboxed: a 4:3 screen in a 16:9 card is centred.
        let r = place_in_card(Rect::new(0, 0, 160, 90), Rect::new(0, 0, 1024, 768), Rect::new(0, 0, 1024, 768)).unwrap();
        assert_eq!(r, Rect::new(20, 0, 120, 90));
    }

    #[test]
    fn picker_fits_the_screen() {
        for (w, h, s, n) in [(1366, 768, 1, 3), (1024, 600, 2, 16), (3840, 2160, 3, 40), (800, 600, 1, 0)] {
            let l = picker_layout(w, h, s, n);
            assert!(l.panel.x >= 0 && l.panel.y >= 0 && l.panel.x + l.panel.w <= w && l.panel.y + l.panel.h <= h, "{l:?}");
            assert_eq!(l.cards.len(), s + n.min(16));
            for c in &l.cards {
                assert!(c.x >= l.panel.x && c.x + c.w <= l.panel.x + l.panel.w, "card outside the panel: {c:?} {l:?}");
            }
        }
        let l = picker_layout(1366, 768, 1, 0);
        assert!(l.windows_label.is_none() && l.screens_label.is_some());
    }

    #[test]
    fn sharing_borders() {
        let left = Rect::new(0, 0, 1280, 800);
        let right = Rect::new(1280, 0, 1024, 768);
        // A shared screen: inside its edge, nothing on the screen beside it
        // (found in the VM: a 3-pixel line on the neighbour's edge).
        let on_right = border_strips(right, true, right, right);
        assert_eq!(on_right.len(), 4);
        assert!(on_right.iter().all(|e| right.intersect(e) == Some(*e)));
        assert!(on_right.contains(&Rect::new(1280, 0, 3, 768)));
        assert!(border_strips(right, true, right, left).is_empty());
        // A window: round its outline.
        let win = Rect::new(160, 94, 900, 632);
        let strips = border_strips(win, false, left, left);
        assert!(strips.contains(&Rect::new(157, 91, 906, 3)));
        assert!(strips.contains(&Rect::new(157, 91, 3, 638)));
        assert!(border_strips(win, false, left, right).is_empty());
        // A maximised window: at the edge of its screen, all four sides.
        let max = Rect::new(0, 0, 1280, 752);
        let strips = border_strips(max, false, left, left);
        assert_eq!(strips.len(), 4);
        assert!(strips.contains(&Rect::new(0, 0, 1280, 3)));
        assert!(strips.contains(&Rect::new(0, 0, 3, 755)));
        // A window maximised on the right screen draws nothing on the left.
        let max_r = Rect::new(1280, 0, 1024, 720);
        assert!(border_strips(max_r, false, right, left).is_empty());
    }

    #[test]
    fn names_and_sizes() {
        assert_eq!(window_buffer_size(801, 601, 1.25), (1002, 752));
        assert_eq!(window_buffer_size(0, 10, 1.0), (1, 10));
    }
}
