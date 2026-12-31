//! The analogue clock faces (R16): path data on a 200 x 200 grid, centre
//! (100, 100). Five styles: classic (numerals, minute and hour ticks),
//! minimal (shown as Basic: hour ticks only, slim hands), bare (shown as
//! Minimal: the slim hands alone, no rim or marks), station (bold bars, as
//! railway clocks have; a red seconds hand with a disc) and dotted (a dot a
//! minute, larger at the hours). The face's marks are fixed; the hands are made
//! for each time.

use std::f32::consts::PI;
use std::fmt::Write;

const C: f32 = 100.0;

/// A point at `r` from the centre, `deg` clockwise from twelve.
fn at(deg: f32, r: f32) -> (f32, f32) {
    let a = deg * PI / 180.0;
    (C + r * a.sin(), C - r * a.cos())
}

/// A filled quadrilateral along an angle: from `back` behind the centre to
/// `len` in front, `w0` wide at the back and `w1` at the tip.
fn bar(out: &mut String, deg: f32, back: f32, len: f32, w0: f32, w1: f32) {
    let a = deg * PI / 180.0;
    let (dx, dy) = (a.sin(), -a.cos());
    let (px, py) = (-dy, dx);
    let (bx, by) = (C - dx * back, C - dy * back);
    let (tx, ty) = (C + dx * len, C + dy * len);
    let _ = write!(
        out,
        "M {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2} Z ",
        bx + px * w0 / 2.0,
        by + py * w0 / 2.0,
        tx + px * w1 / 2.0,
        ty + py * w1 / 2.0,
        tx - px * w1 / 2.0,
        ty - py * w1 / 2.0,
        bx - px * w0 / 2.0,
        by - py * w0 / 2.0
    );
}

/// A filled disc.
fn disc(out: &mut String, (x, y): (f32, f32), r: f32) {
    let _ = write!(out, "M {:.2} {:.2} A {r:.2} {r:.2} 0 1 0 {:.2} {:.2} A {r:.2} {r:.2} 0 1 0 {:.2} {:.2} Z ", x - r, y, x + r, y, x - r, y);
}

/// The face's stroked and filled marks.
pub fn face(style: &str) -> (String, String) {
    let mut strokes = String::new();
    let mut fills = String::new();
    // The rim (not for the dotted face, whose dots are its edge).
    if style != "dotted" && style != "bare" {
        let _ = write!(strokes, "M 4 100 A 96 96 0 1 0 196 100 A 96 96 0 1 0 4 100 Z ");
    }
    match style {
        "bare" => {}
        "minimal" => {
            for h in 0..12 {
                bar(&mut fills, h as f32 * 30.0, -84.0, 92.0, 3.0, 3.0);
            }
        }
        "station" => {
            for m in 0..60 {
                if m % 5 == 0 {
                    bar(&mut fills, m as f32 * 6.0, -66.0, 92.0, 7.0, 7.0);
                } else {
                    bar(&mut fills, m as f32 * 6.0, -85.0, 92.0, 2.2, 2.2);
                }
            }
        }
        "dotted" => {
            for m in 0..60 {
                disc(&mut fills, at(m as f32 * 6.0, 90.0), if m % 5 == 0 { 4.5 } else { 1.8 });
            }
        }
        // classic
        _ => {
            for m in 0..60 {
                if m % 5 == 0 {
                    bar(&mut fills, m as f32 * 6.0, -80.0, 92.0, 3.5, 3.5);
                } else {
                    bar(&mut fills, m as f32 * 6.0, -87.0, 92.0, 1.2, 1.2);
                }
            }
        }
    }
    (strokes, fills)
}

/// The hour and minute hands (one path), and the seconds hand.
pub fn hands(style: &str, h: u32, m: u32, s: u32) -> (String, String) {
    let hour_deg = (h % 12) as f32 * 30.0 + m as f32 * 0.5;
    let min_deg = m as f32 * 6.0 + s as f32 * 0.1;
    let sec_deg = s as f32 * 6.0;
    let mut hands = String::new();
    let mut second = String::new();
    match style {
        "station" => {
            bar(&mut hands, hour_deg, 18.0, 56.0, 9.0, 7.0);
            bar(&mut hands, min_deg, 18.0, 84.0, 7.0, 5.0);
            bar(&mut second, sec_deg, 26.0, 60.0, 2.4, 2.4);
            disc(&mut second, at(sec_deg, 62.0), 8.0);
        }
        "minimal" | "dotted" | "bare" => {
            bar(&mut hands, hour_deg, 6.0, 50.0, 4.0, 4.0);
            bar(&mut hands, min_deg, 6.0, 78.0, 3.0, 3.0);
            bar(&mut second, sec_deg, 14.0, 84.0, 1.4, 1.4);
            disc(&mut second, (C, C), 3.5);
        }
        _ => {
            bar(&mut hands, hour_deg, 10.0, 52.0, 7.0, 3.0);
            bar(&mut hands, min_deg, 10.0, 78.0, 5.0, 2.0);
            disc(&mut hands, (C, C), 5.0);
            bar(&mut second, sec_deg, 18.0, 82.0, 1.6, 1.6);
            disc(&mut second, (C, C), 3.0);
        }
    }
    (hands, second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_points_up_and_three_right() {
        let (x, y) = at(0.0, 50.0);
        assert!((x - 100.0).abs() < 0.01 && (y - 50.0).abs() < 0.01);
        let (x, y) = at(90.0, 50.0);
        assert!((x - 150.0).abs() < 0.01 && (y - 100.0).abs() < 0.01);
    }

    #[test]
    fn every_style_draws() {
        for style in ["classic", "minimal", "bare", "station", "dotted"] {
            let (s, f) = face(style);
            assert_eq!(f.is_empty(), style == "bare", "{style}");
            assert_eq!(s.is_empty(), style == "dotted" || style == "bare");
            let (h, sec) = hands(style, 10, 8, 30);
            assert!(h.starts_with('M') && sec.starts_with('M'));
            // Every number in the paths stays on the grid (nothing NaN).
            for n in h.split_whitespace().chain(f.split_whitespace()).filter_map(|w| w.parse::<f32>().ok()) {
                assert!((-1.0..=201.0).contains(&n), "{style}: {n}");
            }
        }
    }
}
