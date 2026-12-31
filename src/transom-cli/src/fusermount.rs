//! fusermount3 for Transom: what FUSE programs run to mount a file system
//! of their own (the desktop portal's document store, for Flatpak apps'
//! file pickers). Elsewhere it is a setuid program; Transom has none, so it
//! asks transom-authd, which makes the mount for the person's own folder
//! and hands back the FUSE device (src/transom-authd/src/fuse.rs).
//!
//!   fusermount3 [-o OPTIONS] [--] MOUNTPOINT   (with _FUSE_COMMFD set by libfuse)
//!   fusermount3 -u [-q] [-z] [--] MOUNTPOINT

use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
use transom_config::proto;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut unmount, mut quiet, mut opts, mut point) = (false, false, String::new(), None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-u" => unmount = true,
            "-q" => quiet = true,
            "-z" => {}
            "-o" => opts = it.next().cloned().unwrap_or_default(),
            "-V" | "--version" => {
                println!("fusermount3 version: 3.17 (Transom)");
                return;
            }
            "-h" | "--help" => {
                println!("usage: fusermount3 [-o OPTIONS] MOUNTPOINT | fusermount3 -u [-q] [-z] MOUNTPOINT");
                return;
            }
            "--" => {
                point = it.next().cloned();
                break;
            }
            s if s.starts_with("-o") && s.len() > 2 => opts = s[2..].to_string(),
            s if !s.starts_with('-') => point = Some(s.to_string()),
            _ => {}
        }
    }
    let Some(point) = point else { fail("no mount point given") };
    let point = std::path::absolute(&point).map(|p| p.to_string_lossy().into_owned()).unwrap_or(point);
    let code = if unmount { do_unmount(&point) } else { do_mount(&point, &opts) };
    if let Err(e) = code {
        if !quiet || !unmount {
            eprintln!("fusermount3: {e}");
        }
        std::process::exit(1);
    }
}

fn fail(msg: &str) -> ! {
    eprintln!("fusermount3: {msg}");
    std::process::exit(1)
}

fn connect() -> Result<UnixStream, String> {
    UnixStream::connect(proto::SOCKET).map_err(|e| format!("transom-authd: {e}"))
}

fn do_mount(point: &str, opts: &str) -> Result<(), String> {
    let commfd: RawFd = std::env::var("_FUSE_COMMFD").ok().and_then(|v| v.parse().ok()).ok_or("not started by a FUSE program (_FUSE_COMMFD is not set)")?;
    let conn = connect()?;
    proto::send(&conn, &["fuse-mount", point, opts]).map_err(|e| e.to_string())?;
    let (msg, fd) = proto::recv_with_fd(&conn).map_err(|e| e.to_string())?;
    match (msg.first().map(String::as_str), fd) {
        (Some("ok"), Some(dev)) => {
            // The FUSE device goes to the program, over the socket libfuse gave.
            let comm = unsafe { UnixStream::from_raw_fd(commfd) };
            proto::send_with_fd(&comm, &[], dev.as_raw_fd()).map_err(|e| e.to_string())?;
            drop(dev);
            if opts.split(',').any(|o| o.trim() == "auto_unmount") {
                // Unmounted when the program goes (it closes the socket).
                // This process stays, as the real fusermount3 does: libfuse
                // doesn't wait for it with auto_unmount, so a forked child's
                // parent would be left a zombie.
                drop(conn);
                let mut b = [0u8; 16];
                while matches!(std::io::Read::read(&mut &comm, &mut b), Ok(n) if n > 0) {}
                let _ = do_unmount(point);
            }
            std::mem::forget(comm);
            Ok(())
        }
        _ => Err(msg.get(1).cloned().unwrap_or_else(|| "the mount was refused".into())),
    }
}

fn do_unmount(point: &str) -> Result<(), String> {
    let conn = connect()?;
    proto::send(&conn, &["fuse-unmount", point]).map_err(|e| e.to_string())?;
    let mut r = std::io::BufReader::new(&conn);
    match proto::recv(&mut r).map_err(|e| e.to_string())? {
        Some(m) if m.first().map(String::as_str) == Some("ok") => Ok(()),
        Some(m) => Err(m.get(1).cloned().unwrap_or_default()),
        None => Err("no answer from transom-authd".into()),
    }
}
