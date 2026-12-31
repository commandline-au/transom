//! Windows programs (PE files): where their Authenticode signature is, and
//! the hash it signs (the file without its checksum, its certificate table
//! entry and the table itself: Microsoft's "Windows Authenticode Portable
//! Executable Signature Format").

use crate::x509::Hash;
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// Offset of the optional header's CheckSum (4 bytes).
    pub checksum: u64,
    /// Offset of the certificate table's data directory entry (8 bytes).
    pub cert_dir: u64,
    /// The certificate table (file offset and size), if there is one.
    pub table: Option<(u64, u64)>,
    pub len: u64,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Whether the file starts like a Windows program (MZ, then PE).
pub fn is_pe(head: &[u8]) -> bool {
    head.starts_with(b"MZ") && u32_at(head, 0x3c).is_some_and(|o| head.get(o as usize..o as usize + 4) == Some(b"PE\0\0"))
}

/// Reads the headers (the first 64 KB are enough for them).
pub fn layout(head: &[u8], len: u64) -> Result<Layout, String> {
    if !head.starts_with(b"MZ") {
        return Err("it isn't a Windows program".into());
    }
    let pe = u32_at(head, 0x3c).ok_or("it isn't a Windows program")? as usize;
    if head.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err("it isn't a Windows program (no PE header)".into());
    }
    let opt = pe + 24;
    let magic = u16_at(head, opt).ok_or("the program's header is cut short")?;
    let (count_at, dirs_at) = match magic {
        0x10b => (opt + 92, opt + 96),
        0x20b => (opt + 108, opt + 112),
        _ => return Err("the program's header is of an unknown kind".into()),
    };
    let count = u32_at(head, count_at).ok_or("the program's header is cut short")?;
    let cert_dir = dirs_at + 4 * 8;
    let table = if count > 4 {
        let at = u32_at(head, cert_dir).ok_or("the program's header is cut short")? as u64;
        let size = u32_at(head, cert_dir + 4).ok_or("the program's header is cut short")? as u64;
        (at != 0 && size != 0).then_some((at, size))
    } else {
        None
    };
    if let Some((at, size)) = table {
        if at + size > len || at < (cert_dir + 8) as u64 {
            return Err("its signature lies outside the file".into());
        }
    }
    Ok(Layout { checksum: (opt + 64) as u64, cert_dir: cert_dir as u64, table, len })
}

/// The PKCS #7 signatures in the certificate table (WIN_CERTIFICATE
/// entries of type PKCS_SIGNED_DATA).
pub fn signatures(table: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut o = 0usize;
    while o + 8 <= table.len() {
        let len = u32_at(table, o).unwrap_or(0) as usize;
        let rev = u16_at(table, o + 4).unwrap_or(0);
        let kind = u16_at(table, o + 6).unwrap_or(0);
        if len < 8 || o + len > table.len() {
            break;
        }
        if kind == 2 && (rev == 0x0200 || rev == 0x0100) {
            // The signature, without the DER's own padding to 8 bytes.
            let body = &table[o + 8..o + len];
            let real = crate::der::Reader::new(body).next().map(|t| t.raw.len()).unwrap_or(body.len());
            out.push(body[..real].to_vec());
        }
        o += len.div_ceil(8) * 8;
    }
    out
}

/// The Authenticode hash of a program, read from `f`.
pub fn hash<R: Read + Seek>(f: &mut R, l: &Layout, h: Hash) -> std::io::Result<Vec<u8>> {
    let mut ctx = ring::digest::Context::new(h.algorithm());
    let end = l.table.map_or(l.len, |(at, _)| at);
    let ranges = [(0, l.checksum), (l.checksum + 4, l.cert_dir), (l.cert_dir + 8, end)];
    let mut buf = vec![0u8; 1 << 20];
    for (from, to) in ranges {
        f.seek(SeekFrom::Start(from))?;
        let mut left = to.saturating_sub(from);
        while left > 0 {
            let n = left.min(buf.len() as u64) as usize;
            f.read_exact(&mut buf[..n])?;
            ctx.update(&buf[..n]);
            left -= n as u64;
        }
    }
    Ok(ctx.finish().as_ref().to_vec())
}

/// SHA-256 of the whole file (for the known-bad list).
pub fn sha256<R: Read>(f: &mut R) -> std::io::Result<[u8; 32]> {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(ctx.finish().as_ref());
    Ok(out)
}
