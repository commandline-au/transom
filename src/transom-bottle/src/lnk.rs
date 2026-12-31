//! Windows shortcuts (.lnk, the Shell Link format [MS-SHLLINK]): enough to
//! learn which program a shortcut an installer made starts.

#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    /// The program's Windows path (`C:\Program Files\...\x.exe`).
    pub target: String,
    pub arguments: String,
    pub working_dir: String,
}

const HAS_ID_LIST: u32 = 0x1;
const HAS_LINK_INFO: u32 = 0x2;
const HAS_NAME: u32 = 0x4;
const HAS_RELATIVE_PATH: u32 = 0x8;
const HAS_WORKING_DIR: u32 = 0x10;
const HAS_ARGUMENTS: u32 = 0x20;
const HAS_ICON_LOCATION: u32 = 0x40;
const IS_UNICODE: u32 = 0x80;
const LINK_CLSID: [u8; 16] = [0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46];

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// A NUL-ended single-byte string (Windows-1252; ASCII in practice).
fn cstr_at(b: &[u8], o: usize) -> Option<String> {
    let s = b.get(o..)?;
    let end = s.iter().position(|&c| c == 0)?;
    Some(s[..end].iter().map(|&c| c as char).collect())
}

/// A NUL-ended UTF-16 string.
fn wstr_at(b: &[u8], o: usize) -> Option<String> {
    let mut v = Vec::new();
    let mut i = o;
    loop {
        let c = u16_at(b, i)?;
        if c == 0 {
            break;
        }
        v.push(c);
        i += 2;
    }
    Some(String::from_utf16_lossy(&v))
}

pub fn parse(b: &[u8]) -> Option<Shortcut> {
    if u32_at(b, 0)? != 0x4c || b.get(4..20)? != LINK_CLSID {
        return None;
    }
    let flags = u32_at(b, 0x14)?;
    let mut o = 0x4c;
    if flags & HAS_ID_LIST != 0 {
        o += 2 + u16_at(b, o)? as usize;
    }
    let mut target = None;
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(b, o)? as usize;
        let header = u32_at(b, o + 4)? as usize;
        let info_flags = u32_at(b, o + 8)?;
        if info_flags & 1 != 0 {
            let suffix = |off: usize, unicode: bool| if unicode { wstr_at(b, o + off) } else { cstr_at(b, o + off) };
            let (base, rest) = if header >= 0x24 {
                (suffix(u32_at(b, o + 0x1c)? as usize, true), suffix(u32_at(b, o + 0x20)? as usize, true))
            } else {
                (suffix(u32_at(b, o + 0x10)? as usize, false), suffix(u32_at(b, o + 0x18)? as usize, false))
            };
            if let Some(base) = base.filter(|s| !s.is_empty()) {
                target = Some(format!("{base}{}", rest.unwrap_or_default()));
            }
        }
        o += size;
    }
    let unicode = flags & IS_UNICODE != 0;
    let mut strings = Vec::new();
    for bit in [HAS_NAME, HAS_RELATIVE_PATH, HAS_WORKING_DIR, HAS_ARGUMENTS, HAS_ICON_LOCATION] {
        if flags & bit == 0 {
            strings.push(None);
            continue;
        }
        let n = u16_at(b, o)? as usize;
        o += 2;
        let s = if unicode {
            let w: Vec<u16> = (0..n).filter_map(|i| u16_at(b, o + 2 * i)).collect();
            o += 2 * n;
            String::from_utf16_lossy(&w)
        } else {
            let s: String = b.get(o..o + n)?.iter().map(|&c| c as char).collect();
            o += n;
            s
        };
        strings.push(Some(s));
    }
    let working_dir = strings[2].clone().unwrap_or_default();
    // Without a stored full path, the relative one from the shortcut's
    // working folder.
    let target = target.or_else(|| {
        let rel = strings[1].clone()?;
        if transom_config::bottle::is_windows_path(&rel) {
            return Some(rel);
        }
        let name = rel.rsplit('\\').next()?.to_string();
        (!working_dir.is_empty()).then(|| format!("{}\\{name}", working_dir.trim_end_matches('\\')))
    })?;
    Some(Shortcut { target, arguments: strings[3].clone().unwrap_or_default(), working_dir })
}

#[cfg(test)]
mod tests {
    /// A shortcut as Windows (and Wine) write it: link info with a local
    /// path, then Unicode working folder and arguments.
    fn sample() -> Vec<u8> {
        let mut b = vec![0u8; 0x4c];
        b[0] = 0x4c;
        b[4..20].copy_from_slice(&super::LINK_CLSID);
        let flags = super::HAS_LINK_INFO | super::HAS_WORKING_DIR | super::HAS_ARGUMENTS | super::IS_UNICODE;
        b[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
        let base = b"C:\\Games\\Pinball\\pinball.exe\0";
        let header = 0x1cu32;
        let base_off = header + 4; // a tiny volume ID first
        let suffix_off = base_off + base.len() as u32;
        let size = suffix_off + 1;
        let mut info = Vec::new();
        for v in [size, header, 1, header, base_off, 0, suffix_off] {
            info.extend_from_slice(&v.to_le_bytes());
        }
        info.extend_from_slice(&[4, 0, 0, 0]);
        info.extend_from_slice(base);
        info.push(0);
        b.extend_from_slice(&info);
        for s in ["C:\\Games\\Pinball", "-full"] {
            let w: Vec<u16> = s.encode_utf16().collect();
            b.extend_from_slice(&(w.len() as u16).to_le_bytes());
            for c in w {
                b.extend_from_slice(&c.to_le_bytes());
            }
        }
        b
    }

    #[test]
    fn shortcut() {
        let s = super::parse(&sample()).unwrap();
        assert_eq!(s.target, "C:\\Games\\Pinball\\pinball.exe");
        assert_eq!((s.working_dir.as_str(), s.arguments.as_str()), ("C:\\Games\\Pinball", "-full"));
        assert!(super::parse(b"not a shortcut").is_none());
    }
}
