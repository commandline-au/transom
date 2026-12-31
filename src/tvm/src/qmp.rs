//! A minimal QEMU Machine Protocol client: screenshots, key presses, quit.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

pub struct Qmp {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Qmp {
    pub fn connect(sock: &Path, wait: Duration) -> Result<Qmp, String> {
        let deadline = Instant::now() + wait;
        let stream = loop {
            match UnixStream::connect(sock) {
                Ok(s) => break s,
                Err(e) if Instant::now() > deadline => return Err(format!("connecting to QEMU's control socket: {e} (see qemu.log)")),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        stream.set_read_timeout(Some(Duration::from_secs(30))).map_err(|e| e.to_string())?;
        let mut q = Qmp { reader: BufReader::new(stream.try_clone().map_err(|e| e.to_string())?), writer: stream };
        q.read_message()?; // greeting
        q.execute("qmp_capabilities", json!({}))?;
        Ok(q)
    }

    fn read_message(&mut self) -> Result<Value, String> {
        let mut line = String::new();
        self.reader.read_line(&mut line).map_err(|e| format!("reading from QEMU: {e}"))?;
        if line.is_empty() {
            return Err("QEMU closed its control socket".into());
        }
        serde_json::from_str(&line).map_err(|e| format!("bad reply from QEMU: {e}"))
    }

    pub fn execute(&mut self, command: &str, arguments: Value) -> Result<Value, String> {
        let msg = json!({ "execute": command, "arguments": arguments });
        writeln!(self.writer, "{msg}").map_err(|e| format!("sending to QEMU: {e}"))?;
        loop {
            let reply = self.read_message()?;
            if let Some(r) = reply.get("return") {
                return Ok(r.clone());
            }
            if let Some(e) = reply.get("error") {
                return Err(format!("QEMU refused {command}: {}", e["desc"]));
            }
            // Anything else is an asynchronous event; skip it.
        }
    }

    /// A screenshot of one screen of the first display device (`video0`).
    pub fn screenshot_head(&mut self, file: &Path, head: Option<u32>) -> Result<(), String> {
        match head {
            None => self.screenshot(file),
            Some(h) => self.execute("screendump", json!({ "filename": file.to_string_lossy(), "format": "png", "device": "video0", "head": h })).map(|_| ()),
        }
    }

    pub fn screenshot(&mut self, file: &Path) -> Result<(), String> {
        self.execute("screendump", json!({ "filename": file.to_string_lossy(), "format": "png" })).map(|_| ())
    }

    /// The screen as (width, height, RGB bytes), through a PPM screendump.
    pub fn screen(&mut self, scratch: &Path) -> Result<(usize, usize, Vec<u8>), String> {
        self.execute("screendump", json!({ "filename": scratch.to_string_lossy(), "format": "ppm" }))?;
        let data = std::fs::read(scratch).map_err(|e| format!("reading {}: {e}", scratch.display()))?;
        parse_ppm(&data)
    }

    /// Presses a combination such as `ctrl-alt-delete`, `ret` or `shift-a`
    /// (QEMU key codes joined by '-').
    pub fn send_key(&mut self, combo: &str) -> Result<(), String> {
        // Presses, then releases, as two events of our own: QEMU's send-key
        // queues the release on a timer of its own, and the guest saw it
        // only with the next input event (the last key typed then repeated
        // in the guest until the test's next click).
        let keys: Vec<&str> = combo.split('-').collect();
        let event = |k: &str, down: bool| json!({ "type": "key", "data": { "down": down, "key": { "type": "qcode", "data": k } } });
        let down: Vec<Value> = keys.iter().map(|k| event(k, true)).collect();
        self.execute("input-send-event", json!({ "events": down }))?;
        std::thread::sleep(Duration::from_millis(30));
        let up: Vec<Value> = keys.iter().rev().map(|k| event(k, false)).collect();
        self.execute("input-send-event", json!({ "events": up })).map(|_| ())
    }

    /// Types text on the emulated keyboard (US layout).
    pub fn type_text(&mut self, text: &str) -> Result<(), String> {
        for c in text.chars() {
            let combo = key_for(c).ok_or_else(|| format!("can't type '{c}' on the emulated keyboard"))?;
            self.send_key(&combo)?;
            // Longer than the hold time, so keys never overlap.
            std::thread::sleep(Duration::from_millis(45));
        }
        Ok(())
    }

    /// Moves the pointer to screen pixel (x, y) on a `w` x `h` screen, through
    /// the USB tablet (absolute positions, 0..32767 across the screen).
    pub fn pointer_to(&mut self, x: usize, y: usize, w: usize, h: usize) -> Result<(), String> {
        let ax = (x * 32767 / w.max(1)).min(32767);
        let ay = (y * 32767 / h.max(1)).min(32767);
        let events = json!([
            { "type": "abs", "data": { "axis": "x", "value": ax } },
            { "type": "abs", "data": { "axis": "y", "value": ay } },
        ]);
        self.execute("input-send-event", json!({ "events": events })).map(|_| ())
    }

    /// A finger on the multitouch screen (virtio-multitouch-pci): `kind`
    /// begin, update or end, for touch slot `slot`, at screen pixel (x, y).
    pub fn touch(&mut self, slot: i64, kind: &str, x: usize, y: usize, w: usize, h: usize) -> Result<(), String> {
        let ax = (x * 32767 / w.max(1)).min(32767);
        let ay = (y * 32767 / h.max(1)).min(32767);
        let id = slot + 1;
        let mut events = vec![json!({ "type": "mtt", "data": { "type": kind, "slot": slot, "tracking-id": if kind == "end" { -1 } else { id }, "axis": "x", "value": ax } })];
        if kind != "end" {
            events.push(json!({ "type": "mtt", "data": { "type": "data", "slot": slot, "tracking-id": id, "axis": "x", "value": ax } }));
            events.push(json!({ "type": "mtt", "data": { "type": "data", "slot": slot, "tracking-id": id, "axis": "y", "value": ay } }));
        }
        self.execute("input-send-event", json!({ "events": events })).map(|_| ())
    }

    /// Presses or releases a pointer button: left, right, middle, wheel-up, wheel-down.
    pub fn button(&mut self, button: &str, down: bool) -> Result<(), String> {
        let events = json!([{ "type": "btn", "data": { "down": down, "button": button } }]);
        self.execute("input-send-event", json!({ "events": events })).map(|_| ())
    }

    pub fn quit(&mut self) -> Result<(), String> {
        let _ = self.execute("quit", json!({}));
        Ok(())
    }
}

fn key_for(c: char) -> Option<String> {
    let plain = |s: &str| Some(s.to_string());
    let shifted = |s: &str| Some(format!("shift-{s}"));
    match c {
        'a'..='z' | '0'..='9' => plain(&c.to_string()),
        'A'..='Z' => shifted(&c.to_ascii_lowercase().to_string()),
        ' ' => plain("spc"),
        '\n' => plain("ret"),
        '\t' => plain("tab"),
        '-' => plain("minus"),
        '_' => shifted("minus"),
        '=' => plain("equal"),
        '+' => shifted("equal"),
        '.' => plain("dot"),
        '>' => shifted("dot"),
        ',' => plain("comma"),
        '<' => shifted("comma"),
        '/' => plain("slash"),
        '?' => shifted("slash"),
        ';' => plain("semicolon"),
        ':' => shifted("semicolon"),
        '\'' => plain("apostrophe"),
        '"' => shifted("apostrophe"),
        '[' => plain("bracket_left"),
        ']' => plain("bracket_right"),
        '\\' => plain("backslash"),
        '|' => shifted("backslash"),
        '!' => shifted("1"),
        '@' => shifted("2"),
        '#' => shifted("3"),
        '$' => shifted("4"),
        '%' => shifted("5"),
        '^' => shifted("6"),
        '&' => shifted("7"),
        '*' => shifted("8"),
        '(' => shifted("9"),
        ')' => shifted("0"),
        _ => None,
    }
}

/// Parses a binary PPM (P6, 8-bit) image.
fn parse_ppm(data: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 && i < data.len() {
        while i < data.len() && data[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < data.len() && data[i] == b'#' {
            while i < data.len() && data[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < data.len() && !data[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(String::from_utf8_lossy(&data[start..i]).into_owned());
    }
    if fields.len() < 4 || fields[0] != "P6" || fields[3] != "255" {
        return Err("screendump is not an 8-bit P6 image".into());
    }
    let (w, h): (usize, usize) = (fields[1].parse().map_err(|_| "bad width")?, fields[2].parse().map_err(|_| "bad height")?);
    let pixels = data.get(i + 1..i + 1 + w * h * 3).ok_or("screendump is cut short")?.to_vec();
    Ok((w, h, pixels))
}
