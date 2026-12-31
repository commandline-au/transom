//! Terminal: a text console window running bash (or the command given:
//! `transom-terminal -- COMMAND ...`).
//!
//! The terminal itself (escape codes, scrollback, the shell's pty) is
//! alacritty_terminal; this draws its grid (draw.rs) and passes keys, the
//! mouse and the window size to it. Keys follow Windows Terminal: Ctrl+C
//! copies when text is selected and interrupts otherwise; Ctrl+V and
//! Ctrl+Shift+V paste; right-click pastes, or copies a selection.

mod draw;

use crate::TerminalWindow;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use slint::platform::Key;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::Arc;

#[derive(Clone)]
struct Listener;

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = slint::invoke_from_event_loop(move || with(|t| t.event(event)));
    }
}

struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

struct Terminal {
    window: slint::Weak<TerminalWindow>,
    term: Arc<FairMutex<Term<Listener>>>,
    tx: EventLoopSender,
    painter: draw::Painter,
    size: (usize, usize),
    pixels: (u32, u32),
    selecting: bool,
    dirty_timer: slint::Timer,
}

thread_local! {
    static T: RefCell<Option<Terminal>> = const { RefCell::new(None) };
}

fn with(f: impl FnOnce(&mut Terminal)) {
    T.with(|t| {
        if let Ok(mut t) = t.try_borrow_mut() {
            if let Some(t) = t.as_mut() {
                f(t);
            }
        }
    });
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    // A limited account gets no shell (R13): Terminal opens only to show a
    // command the desktop runs (an install's progress).
    if crate::fsview::installed_only_me() && !args.iter().any(|a| a == "--") {
        transom_config::accounts::note_refusal("Terminal");
        let _ = std::process::Command::new("transom-notify").args(["Terminal isn't available", "Your account uses installed programs only, so it has no Terminal."]).status();
        return Ok(());
    }
    let w = TerminalWindow::new().map_err(|e| e.to_string())?;
    let painter = draw::Painter::new(14.0)?;
    let (cols, rows) = (100usize, 30usize);
    let ws = WindowSize { num_lines: rows as u16, num_cols: cols as u16, cell_width: painter.cell_w as u16, cell_height: painter.cell_h as u16 };
    // The command: what follows `--`, or the user's shell.
    let shell = match args.iter().position(|a| a == "--") {
        Some(i) if i + 1 < args.len() => Some(tty::Shell::new(args[i + 1].clone(), args[i + 2..].to_vec())),
        _ => None,
    };
    let mut env = std::collections::HashMap::new();
    env.insert("TERM".to_string(), "xterm-256color".to_string());
    env.insert("COLORTERM".to_string(), "truecolor".to_string());
    // Where it starts: the folder `--dir` names (File Explorer's Open in
    // Terminal), else the home folder. (It was always the home folder,
    // whatever File Explorer asked for: found by someone trying Transom.)
    let before = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let dir = args[..before].iter().position(|a| a == "--dir").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from).filter(|d| d.is_dir());
    let opts = tty::Options { shell, working_directory: Some(dir.unwrap_or_else(crate::fsview::home)), drain_on_exit: false, env };
    let pty = tty::new(&opts, ws, 0).map_err(|e| format!("can't start the shell: {e}"))?;
    let term = Arc::new(FairMutex::new(Term::new(Config::default(), &Size { cols, rows }, Listener)));
    let lp = EventLoop::new(term.clone(), Listener, pty, false, false).map_err(|e| e.to_string())?;
    let tx = lp.channel();
    lp.spawn();

    T.with(|t| {
        *t.borrow_mut() = Some(Terminal {
            window: w.as_weak(),
            term,
            tx,
            pixels: (painter.cell_w * cols as u32, painter.cell_h * rows as u32),
            painter,
            size: (cols, rows),
            selecting: false,
            dirty_timer: slint::Timer::default(),
        })
    });

    w.on_key(|text, ctrl, alt, shift| {
        let mut handled = false;
        with(|t| handled = t.key(&text, ctrl, alt, shift));
        handled
    });
    w.on_resized(|width, height| with(|t| t.resize(width as u32, height as u32)));
    w.on_scrolled(|dy| {
        with(|t| {
            let lines = (dy / t.painter.cell_h as f32 * 1.0).round() as i32;
            let lines = if lines == 0 { dy.signum() as i32 } else { lines };
            t.term.lock().scroll_display(Scroll::Delta(lines));
            t.redraw();
        })
    });
    w.on_mouse(|kind, x, y| with(|t| t.mouse(kind, x, y)));
    w.window().on_close_requested(|| {
        with(|t| {
            let _ = t.tx.send(Msg::Shutdown);
        });
        transom_ui::quit();
        slint::CloseRequestResponse::HideWindow
    });
    with(|t| t.redraw());
    w.run().map_err(|e| e.to_string())
}

impl Terminal {
    fn event(&mut self, e: Event) {
        match e {
            Event::Wakeup => self.schedule(),
            Event::Title(title) => {
                if let Some(w) = self.window.upgrade() {
                    w.set_heading(title.into());
                }
            }
            Event::ResetTitle => {
                if let Some(w) = self.window.upgrade() {
                    w.set_heading("Terminal".into());
                }
            }
            Event::PtyWrite(text) => self.write(text.into_bytes()),
            Event::ClipboardStore(_, text) => transom_ui::set_clipboard(&text),
            Event::ClipboardLoad(_, format) => {
                let text = transom_ui::clipboard().unwrap_or_default();
                self.write(format(&text).into_bytes());
            }
            Event::TextAreaSizeRequest(format) => {
                let ws = self.window_size();
                self.write(format(ws).into_bytes());
            }
            Event::ColorRequest(i, format) => {
                let c = self.term.lock().colors()[i].unwrap_or(draw::FG);
                self.write(format(c).into_bytes());
            }
            Event::ChildExit(_) | Event::Exit => transom_ui::quit(),
            _ => {}
        }
    }

    fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.tx.send(Msg::Input(Cow::Owned(bytes)));
        }
    }

    fn window_size(&self) -> WindowSize {
        WindowSize { num_lines: self.size.1 as u16, num_cols: self.size.0 as u16, cell_width: self.painter.cell_w as u16, cell_height: self.painter.cell_h as u16 }
    }

    /// Output arrives in bursts: draw at most every 16 ms.
    fn schedule(&mut self) {
        if self.dirty_timer.running() {
            return;
        }
        self.dirty_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(16), || with(|t| t.redraw()));
    }

    fn resize(&mut self, width: u32, height: u32) {
        let cols = (width / self.painter.cell_w).max(2) as usize;
        let rows = (height / self.painter.cell_h).max(1) as usize;
        self.pixels = (width.max(1), height.max(1));
        if (cols, rows) != self.size {
            self.size = (cols, rows);
            self.term.lock().resize(Size { cols, rows });
            let _ = self.tx.send(Msg::Resize(self.window_size()));
        }
        self.redraw();
    }

    fn redraw(&mut self) {
        let (pw, ph) = self.pixels;
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(pw, ph);
        let px = buf.make_mut_bytes();
        for p in px.chunks_exact_mut(4) {
            p.copy_from_slice(&[draw::BG.r, draw::BG.g, draw::BG.b, 255]);
        }
        let focused = self.window.upgrade().is_some_and(|w| w.window().is_visible());
        let term = self.term.clone();
        let t = term.lock();
        let content = t.renderable_content();
        let offset = content.display_offset as i32;
        let colors = content.colors;
        let selection = content.selection;
        let cursor = content.cursor;
        let mode = content.mode;
        for cell in content.display_iter {
            let row = cell.point.line.0 + offset;
            if row < 0 || cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let (row, col) = (row as u32, cell.point.column.0 as u32);
            let bold = cell.flags.contains(Flags::BOLD);
            let dim = cell.flags.contains(Flags::DIM);
            let mut fg = draw::rgb(cell.fg, colors, bold, dim);
            let mut bg = draw::rgb(cell.bg, colors, false, false);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if selection.is_some_and(|s| s.contains(cell.point)) {
                bg = draw::selection_colour();
                fg = draw::FG;
            }
            self.painter.cell(px, pw, col, row, cell.c, fg, bg, cell.flags, cell.flags.contains(Flags::WIDE_CHAR));
        }
        if mode.contains(TermMode::SHOW_CURSOR) && offset == 0 {
            let row = cursor.point.line.0;
            if row >= 0 {
                self.painter.cursor(px, pw, cursor.point.column.0 as u32, row as u32, focused);
            }
        }
        drop(t);
        if let Some(w) = self.window.upgrade() {
            w.set_frame(Image::from_rgba8(buf));
        }
    }

    fn point_at(&self, x: f32, y: f32) -> (Point, Side) {
        let offset = self.term.lock().grid().display_offset() as i32;
        let col = (x.max(0.0) / self.painter.cell_w as f32) as usize;
        let row = (y.max(0.0) / self.painter.cell_h as f32) as i32;
        let side = if (x / self.painter.cell_w as f32).fract() < 0.5 { Side::Left } else { Side::Right };
        (Point::new(Line(row.min(self.size.1 as i32 - 1) - offset), Column(col.min(self.size.0 - 1))), side)
    }

    /// 0 press, 1 move, 2 release (left button), 3 right click.
    fn mouse(&mut self, kind: i32, x: f32, y: f32) {
        let (p, side) = self.point_at(x, y);
        match kind {
            0 => {
                self.term.lock().selection = None;
                self.selecting = true;
                self.term.lock().selection = Some(Selection::new(SelectionType::Simple, p, side));
            }
            1 if self.selecting => {
                if let Some(s) = self.term.lock().selection.as_mut() {
                    s.update(p, side);
                }
            }
            2 => {
                self.selecting = false;
                let empty = self.term.lock().selection.as_ref().is_none_or(|s| s.is_empty());
                if empty {
                    self.term.lock().selection = None;
                }
            }
            3 => {
                // Right click: copy the selection, or paste (Windows Terminal).
                let text = self.term.lock().selection_to_string();
                match text {
                    Some(t) if !t.is_empty() => {
                        transom_ui::set_clipboard(&t);
                        self.term.lock().selection = None;
                    }
                    _ => self.paste(),
                }
            }
            _ => return,
        }
        self.redraw();
    }

    fn paste(&mut self) {
        let Some(text) = transom_ui::clipboard() else { return };
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if bracketed {
            self.write(format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes());
        } else {
            self.write(text.into_bytes());
        }
    }

    /// A key: true if it was used.
    fn key(&mut self, text: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
        let k = |key: Key| -> String { slint::SharedString::from(key).to_string() };
        // Modifier keys on their own send nothing.
        if [Key::Shift, Key::ShiftR, Key::Control, Key::ControlR, Key::Alt, Key::AltGr, Key::Meta, Key::MetaR, Key::CapsLock].into_iter().any(|m| text == k(m)) {
            return true;
        }
        let lower = text.to_lowercase();
        if ctrl && (lower == "c") {
            let sel = self.term.lock().selection_to_string().filter(|s| !s.is_empty());
            if let Some(s) = sel {
                transom_ui::set_clipboard(&s);
                self.term.lock().selection = None;
                self.redraw();
                return true;
            }
            if shift {
                return true;
            }
        }
        if ctrl && lower == "v" {
            self.paste();
            return true;
        }
        if ctrl && shift && lower == "n" {
            let _ = transom_ui::spawn("transom-terminal", &[]);
            return true;
        }
        if shift && (text == k(Key::PageUp) || text == k(Key::PageDown)) {
            self.term.lock().scroll_display(if text == k(Key::PageUp) { Scroll::PageUp } else { Scroll::PageDown });
            self.redraw();
            return true;
        }
        let app = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        let arrow = |c: char| if app { format!("\x1bO{c}") } else { format!("\x1b[{c}") };
        let m = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
        let with_mods = |base: &str, end: char| if m > 1 { format!("\x1b[{base};{m}{end}") } else if base == "1" { arrow(end) } else { format!("\x1b[{base}{end}") };
        let tilde = |n: u8| if m > 1 { format!("\x1b[{n};{m}~") } else { format!("\x1b[{n}~") };
        let seq: Option<String> = match text {
            t if t == k(Key::Return) => Some("\r".into()),
            t if t == k(Key::Backspace) => Some(if ctrl { "\x08".into() } else { "\x7f".into() }),
            t if t == k(Key::Tab) => Some("\t".into()),
            t if t == k(Key::Backtab) => Some("\x1b[Z".into()),
            t if t == k(Key::Escape) => Some("\x1b".into()),
            t if t == k(Key::UpArrow) => Some(with_mods("1", 'A')),
            t if t == k(Key::DownArrow) => Some(with_mods("1", 'B')),
            t if t == k(Key::RightArrow) => Some(with_mods("1", 'C')),
            t if t == k(Key::LeftArrow) => Some(with_mods("1", 'D')),
            t if t == k(Key::Home) => Some(with_mods("1", 'H')),
            t if t == k(Key::End) => Some(with_mods("1", 'F')),
            t if t == k(Key::Insert) => Some(tilde(2)),
            t if t == k(Key::Delete) => Some(tilde(3)),
            t if t == k(Key::PageUp) => Some(tilde(5)),
            t if t == k(Key::PageDown) => Some(tilde(6)),
            t if t == k(Key::F1) => Some("\x1bOP".into()),
            t if t == k(Key::F2) => Some("\x1bOQ".into()),
            t if t == k(Key::F3) => Some("\x1bOR".into()),
            t if t == k(Key::F4) => Some("\x1bOS".into()),
            t if t == k(Key::F5) => Some(tilde(15)),
            t if t == k(Key::F6) => Some(tilde(17)),
            t if t == k(Key::F7) => Some(tilde(18)),
            t if t == k(Key::F8) => Some(tilde(19)),
            t if t == k(Key::F9) => Some(tilde(20)),
            t if t == k(Key::F10) => Some(tilde(21)),
            t if t == k(Key::F11) => Some(tilde(23)),
            t if t == k(Key::F12) => Some(tilde(24)),
            t => {
                let mut chars = t.chars();
                match (chars.next(), chars.next()) {
                    // Slint's other special keys are private-use characters.
                    (Some(c), None) if ('\u{f700}'..='\u{f8ff}').contains(&c) => None,
                    (Some(c), None) if ctrl && c.is_ascii_alphabetic() => Some(((c.to_ascii_lowercase() as u8 - b'a' + 1) as char).to_string()),
                    (Some(c), None) if ctrl && "@[\\]^_".contains(c) => Some(((c as u8) & 0x1f).to_string()),
                    (Some(' '), None) if ctrl => Some("\0".into()),
                    _ if t.is_empty() => None,
                    _ => Some(t.to_string()),
                }
                .map(|s| if alt && !ctrl { format!("\x1b{s}") } else { s })
            }
        };
        let Some(seq) = seq else { return false };
        // Typing scrolls back to the bottom and ends a selection.
        {
            let mut t = self.term.lock();
            t.scroll_display(Scroll::Bottom);
            t.selection = None;
        }
        self.write(seq.into_bytes());
        true
    }
}
