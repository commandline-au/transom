//! png-check FILE size | pixel X Y | region X Y W H [#RRGGBB]: reads a PNG
//! for the screenshot tests (tests/vm/screenshot.ini) and prints
//!   PNG-SIZE WxH
//!   PNG-PIXEL X Y #rrggbb
//!   PNG-REGION colours=N most=#rrggbb same=M of=T [has=K]
//! where colours is the number of distinct colours in the region, most the
//! commonest, same how many pixels have it, and has how many pixels have
//! the colour given (0 proves no pixel of it survived).

use std::collections::HashMap;

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn parse(s: &str) -> [u8; 3] {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).expect("colour as #RRGGBB");
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let file = a.first().expect("usage: png-check FILE size|pixel|region ...");
    let data = std::fs::read(file).unwrap_or_else(|e| {
        println!("PNG-UNREADABLE {e}");
        std::process::exit(1)
    });
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().expect("a PNG");
    let mut buf = vec![0; r.output_buffer_size().expect("size")];
    let info = r.next_frame(&mut buf).expect("a picture");
    let ch = info.color_type.samples();
    let (w, h) = (info.width as i64, info.height as i64);
    let px = |x: i64, y: i64| -> [u8; 3] {
        let i = ((y * w + x) as usize) * ch;
        if ch >= 3 { [buf[i], buf[i + 1], buf[i + 2]] } else { [buf[i], buf[i], buf[i]] }
    };
    let n = |i: usize| -> i64 { a.get(i).and_then(|v| v.parse().ok()).expect("a number") };
    match a.get(1).map(String::as_str) {
        Some("size") => println!("PNG-SIZE {w}x{h}"),
        Some("pixel") => {
            let (x, y) = (n(2), n(3));
            if x < 0 || y < 0 || x >= w || y >= h {
                println!("PNG-OUTSIDE {w}x{h}");
                std::process::exit(1);
            }
            println!("PNG-PIXEL {x} {y} {}", hex(px(x, y)));
        }
        Some("region") => {
            let (x0, y0, rw, rh) = (n(2), n(3), n(4), n(5));
            let want = a.get(6).map(|s| parse(s));
            let mut counts: HashMap<[u8; 3], u64> = HashMap::new();
            for y in y0.max(0)..(y0 + rh).min(h) {
                for x in x0.max(0)..(x0 + rw).min(w) {
                    *counts.entry(px(x, y)).or_default() += 1;
                }
            }
            let total: u64 = counts.values().sum();
            let (most, same) = counts.iter().max_by_key(|(_, n)| **n).map(|(c, n)| (*c, *n)).unwrap_or(([0; 3], 0));
            let has = want.map(|c| format!(" has={}", counts.get(&c).copied().unwrap_or(0))).unwrap_or_default();
            println!("PNG-REGION colours={} most={} same={same} of={total}{has}", counts.len(), hex(most));
        }
        _ => {
            eprintln!("usage: png-check FILE size|pixel X Y|region X Y W H [#RRGGBB]");
            std::process::exit(2);
        }
    }
}
