//! The transom-authd protocol, shared by authd and its clients (the transom
//! command, transom-login).
//!
//! One message per line; fields separated by tabs, each percent-encoded so a
//! password or description can hold any character. A conversation:
//!
//!   client: request service restart udevd
//!   authd:  prompt self <what> robin        (or: none, live, admin)
//!   client: approve robin <password>        (sent for 'none' too, with empty fields)
//!   authd:  ok                            (or: refused <why> -> may approve again; error <why>)
//!
//! Other first messages: `login <user> <password> <tty>` (transom-login only),
//! `password <current> <new>` (change your own password), `check <password>`
//! (your own password is right: the lock screen) and `whoami`.
//! For `request shell`, authd answers `pty` with the terminal's master side
//! attached (SCM_RIGHTS), then `ok closed` when the shell has ended.

use std::io::{self, BufRead, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;

pub const SOCKET: &str = "/run/transom/authd.sock";

pub fn encode(field: &str) -> String {
    let mut s = String::with_capacity(field.len());
    for c in field.chars() {
        match c {
            '%' => s.push_str("%25"),
            '\t' => s.push_str("%09"),
            '\n' => s.push_str("%0A"),
            '\r' => s.push_str("%0D"),
            c => s.push(c),
        }
    }
    s
}

pub fn decode(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            // From the bytes: slicing the str panicked when a multi-byte
            // character followed the %.
            if let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Writes one message.
pub fn send(mut w: impl Write, fields: &[&str]) -> io::Result<()> {
    let line: Vec<String> = fields.iter().map(|f| encode(f)).collect();
    w.write_all(format!("{}\n", line.join("\t")).as_bytes())?;
    w.flush()
}

/// Reads one message; None at end of stream.
pub fn recv(r: &mut impl BufRead) -> io::Result<Option<Vec<String>>> {
    const LIMIT: u64 = 64 * 1024;
    let mut line = String::new();
    // Never more than the limit is read: an endless line no longer grows
    // the reader's memory until it runs out.
    if r.by_ref().take(LIMIT + 1).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    if line.len() as u64 > LIMIT {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too long"));
    }
    Ok(Some(line.trim_end_matches('\n').split('\t').map(decode).collect()))
}

/// Reads one short request line (up to `limit` bytes) within `within` in
/// all, for the system's services that answer on one thread: a client
/// sending a byte at a time, or never ending its line, mustn't hold them.
pub fn read_line_within(stream: &UnixStream, limit: usize, within: std::time::Duration) -> Option<String> {
    let deadline = std::time::Instant::now() + within;
    let mut buf = Vec::with_capacity(128);
    let mut r = stream;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() || buf.len() > limit {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        let mut b = [0u8; 256];
        match r.read(&mut b) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&b[..n]);
                if buf.contains(&b'\n') {
                    break;
                }
            }
            Err(_) => return None,
        }
    }
    let mut line = String::from_utf8_lossy(&buf).into_owned();
    if let Some(i) = line.find('\n') {
        line.truncate(i + 1);
    }
    Some(line)
}

/// Sends one message with a file descriptor attached.
pub fn send_with_fd(stream: &UnixStream, fields: &[&str], fd: RawFd) -> io::Result<()> {
    let line: Vec<String> = fields.iter().map(|f| encode(f)).collect();
    let data = format!("{}\n", line.join("\t"));
    unsafe {
        let mut iov = libc::iovec { iov_base: data.as_ptr() as *mut _, iov_len: data.len() };
        let space = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as usize;
        let mut cbuf = vec![0u8; space];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cbuf.as_mut_ptr().cast();
        msg.msg_controllen = space;
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as usize;
        std::ptr::write_unaligned(libc::CMSG_DATA(cmsg).cast::<RawFd>(), fd);
        if libc::sendmsg(stream.as_raw_fd(), &msg, 0) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Receives one message that carries a file descriptor. The message must be
/// read with this call (not through a buffered reader), since the descriptor
/// travels with its first byte.
pub fn recv_with_fd(stream: &UnixStream) -> io::Result<(Vec<String>, Option<OwnedFd>)> {
    let mut data = vec![0u8; 4096];
    unsafe {
        let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
        let space = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as usize;
        let mut cbuf = vec![0u8; space];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cbuf.as_mut_ptr().cast();
        msg.msg_controllen = space;
        let n = libc::recvmsg(stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC);
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut fd = None;
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        if !cmsg.is_null() && (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
            fd = Some(OwnedFd::from_raw_fd(std::ptr::read_unaligned(libc::CMSG_DATA(cmsg).cast::<RawFd>())));
        }
        let text = String::from_utf8_lossy(&data[..n as usize]).into_owned();
        Ok((text.trim_end_matches('\n').split('\t').map(decode).collect(), fd))
    }
}

/// The user ID and process of whoever is on the other end of a Unix socket.
pub fn peer(stream: &UnixStream) -> io::Result<(u32, i32)> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((cred.uid, cred.pid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for s in ["plain", "tab\there", "100% sure\nnext", "%41 stays", ""] {
            assert_eq!(decode(&encode(s)), s);
        }
        let mut buf = Vec::new();
        send(&mut buf, &["approve", "robin", "p\ta%ss"]).unwrap();
        let mut r = std::io::BufReader::new(&buf[..]);
        assert_eq!(recv(&mut r).unwrap().unwrap(), vec!["approve", "robin", "p\ta%ss"]);
        assert!(recv(&mut r).unwrap().is_none());
    }
}
