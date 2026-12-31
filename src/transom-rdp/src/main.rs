//! transom-rdp: the remote desktop (roadmap step 12; docs/remote.md).
//!
//! `transom-rdp serve` is the RDP server (serve.rs), the service
//! remote-desktop.
//!
//! `transom-rdp probe [--click X Y]` connects to a remote desktop
//! compositor (transom-compositor --remote, headless.rs) as its server
//! would, waits for a frame and describes it: for tests.

mod serve;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn remote_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into())).join("transom-remote")
}

/// Reads lines until `done` (a frame was drawn); returns the changed area.
fn wait_frame(r: &mut BufReader<UnixStream>, deadline: Instant) -> Result<u64, String> {
    let mut area = 0u64;
    loop {
        if Instant::now() > deadline {
            return Err("no frame came".into());
        }
        let mut line = String::new();
        match r.read_line(&mut line) {
            Ok(0) => return Err("the compositor closed the connection".into()),
            Ok(_) => {
                let f: Vec<&str> = line.split_whitespace().collect();
                match f.first().copied() {
                    Some("frame") if f.len() == 5 => area += f[3].parse::<u64>().unwrap_or(0) * f[4].parse::<u64>().unwrap_or(0),
                    Some("done") => return Ok(area),
                    _ => {}
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn probe(args: &[String]) -> Result<(), String> {
    let dir = remote_dir();
    let stream = UnixStream::connect(dir.join("control.sock")).map_err(|e| format!("{}: {e}", dir.join("control.sock").display()))?;
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok();
    let mut w = stream.try_clone().map_err(|e| e.to_string())?;
    let mut r = BufReader::new(stream);
    let mut first = String::new();
    r.read_line(&mut first).map_err(|e| e.to_string())?;
    let f: Vec<&str> = first.split_whitespace().collect();
    let (width, height): (usize, usize) = match f.as_slice() {
        ["size", w, h] => (w.parse().unwrap_or(0), h.parse().unwrap_or(0)),
        _ => return Err(format!("unexpected greeting: {first}")),
    };
    let area = wait_frame(&mut r, Instant::now() + Duration::from_secs(20))?;
    writeln!(w, "ack").map_err(|e| e.to_string())?;
    let mut clicked = 0u64;
    let click = args.iter().position(|a| a == "--click").map(|i| format!("move {} {}\nbutton 272 1\nbutton 272 0", args.get(i + 1).cloned().unwrap_or_default(), args.get(i + 2).cloned().unwrap_or_default()));
    let key = args.iter().position(|a| a == "--key").map(|i| {
        let k = args.get(i + 1).cloned().unwrap_or_default();
        format!("key {k} 1\nkey {k} 0")
    });
    if let Some(input) = click.or(key) {
        writeln!(w, "{input}").map_err(|e| e.to_string())?;
        // Whatever the click changed, over the next few frames.
        let until = Instant::now() + Duration::from_secs(6);
        while Instant::now() < until {
            match wait_frame(&mut r, until) {
                Ok(a) => {
                    clicked += a;
                    let _ = writeln!(w, "ack");
                }
                Err(_) => break,
            }
        }
    }
    let data = std::fs::read(dir.join("frame")).map_err(|e| e.to_string())?;
    if data.len() < width * height * 4 {
        return Err("the frame is shorter than its size".into());
    }
    let px = |x: usize, y: usize| {
        let i = (y * width + x) * 4;
        (data[i + 2], data[i + 1], data[i])
    };
    let mut colours = std::collections::HashSet::new();
    for y in (0..height).step_by(7) {
        for x in (0..width).step_by(7) {
            colours.insert(px(x, y));
        }
    }
    let bar = px(width / 3, height - 8);
    let at = match args.iter().position(|a| a == "--at") {
        Some(i) => {
            let (x, y) = (args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(0usize), args.get(i + 2).and_then(|v| v.parse().ok()).unwrap_or(0usize));
            let c = px(x.min(width - 1), y.min(height - 1));
            format!(" at=#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
        }
        None => String::new(),
    };
    println!("REMOTE-FRAME {width}x{height} first-area={area} colours={} bottom=#{:02x}{:02x}{:02x} clicked-area={clicked}{at}", colours.len(), bar.0, bar.1, bar.2);
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let r = match args.get(1).map(String::as_str) {
        Some("probe") => probe(&args[2..]),
        Some("serve") => serve::run().map_err(|e| format!("{e:#}")),
        _ => Err("usage: transom-rdp serve | probe [--click X Y] [--key CODE] [--at X Y]".into()),
    };
    if let Err(e) = r {
        eprintln!("transom-rdp: {e}");
        std::process::exit(1);
    }
}
