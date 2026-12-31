//! Terminal helpers for prompts: reading a line with or without echo, raw
//! mode for relaying a shell, and the window size.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, RawFd};

/// The controlling terminal, opened for reading and writing.
pub fn open_tty() -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open("/dev/tty")
}

/// Restores a terminal's settings when dropped.
pub struct Restore {
    fd: RawFd,
    saved: libc::termios,
}

impl Drop for Restore {
    fn drop(&mut self) {
        unsafe { libc::tcsetattr(self.fd, libc::TCSAFLUSH, &self.saved) };
    }
}

fn get(fd: RawFd) -> io::Result<libc::termios> {
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(fd, &mut t) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(t)
}

/// Turns echo off until the guard is dropped.
pub fn no_echo(fd: RawFd) -> io::Result<Restore> {
    let saved = get(fd)?;
    let mut t = saved;
    t.c_lflag &= !(libc::ECHO | libc::ECHONL);
    t.c_lflag |= libc::ICANON;
    unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &t) };
    Ok(Restore { fd, saved })
}

/// Raw mode (every key goes straight through) until the guard is dropped.
pub fn raw(fd: RawFd) -> io::Result<Restore> {
    let saved = get(fd)?;
    let mut t = saved;
    unsafe { libc::cfmakeraw(&mut t) };
    unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &t) };
    Ok(Restore { fd, saved })
}

/// Shows `prompt` and reads one line from the terminal; None at end of input
/// (Ctrl-D). With `echo` false the typed text isn't shown (passwords).
pub fn prompt(tty: &File, text: &str, echo: bool) -> io::Result<Option<String>> {
    let mut w = tty;
    w.write_all(text.as_bytes())?;
    w.flush()?;
    let guard = if echo { None } else { no_echo(tty.as_raw_fd()).ok() };
    let mut line = String::new();
    let n = BufReader::new(tty).read_line(&mut line)?;
    drop(guard);
    if !echo {
        w.write_all(b"\n")?;
    }
    if n == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim_end_matches(['\n', '\r']).to_string()))
}

/// The terminal's size as (rows, columns), if it has one.
pub fn size(fd: RawFd) -> Option<(u16, u16)> {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    (unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } == 0 && ws.ws_row > 0).then_some((ws.ws_row, ws.ws_col))
}

pub fn set_size(fd: RawFd, rows: u16, cols: u16) {
    let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
    unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &ws) };
}
