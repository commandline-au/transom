//! Reading and writing text files the way Windows Notepad does: the
//! encoding (UTF-8, UTF-8 with a BOM, UTF-16, or the Windows code page for
//! old files) and the line endings are found when opening and kept when
//! saving.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Windows-1252, for files that aren't valid UTF-8.
    Ansi,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 with BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Ansi => "ANSI",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    CrLf,
    Lf,
    Cr,
}

impl Eol {
    pub fn name(self) -> &'static str {
        match self {
            Eol::CrLf => "Windows (CRLF)",
            Eol::Lf => "Unix (LF)",
            Eol::Cr => "Macintosh (CR)",
        }
    }
}

/// Windows-1252's characters for bytes 0x80-0x9F (the rest match Latin-1).
const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// The text (with '\n' line endings), its encoding and its line endings.
pub fn decode(bytes: &[u8]) -> (String, Encoding, Eol) {
    let (raw, enc) = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        (String::from_utf8_lossy(rest).into_owned(), Encoding::Utf8Bom)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        (utf16(rest, false), Encoding::Utf16Le)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        (utf16(rest, true), Encoding::Utf16Be)
    } else {
        match std::str::from_utf8(bytes) {
            Ok(s) => (s.to_string(), Encoding::Utf8),
            Err(_) => (bytes.iter().map(|&b| if (0x80..0xA0).contains(&b) { CP1252[(b - 0x80) as usize] } else { b as char }).collect(), Encoding::Ansi),
        }
    };
    let crlf = raw.matches("\r\n").count();
    let lf = raw.matches('\n').count() - crlf;
    let cr = raw.matches('\r').count() - crlf;
    // New files and files without line breaks get Windows endings, as on Windows.
    let eol = if lf > crlf && lf >= cr { Eol::Lf } else if cr > crlf && cr > lf { Eol::Cr } else { Eol::CrLf };
    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    (text, enc, eol)
}

fn utf16(b: &[u8], big: bool) -> String {
    let units: Vec<u16> = b.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
    String::from_utf16_lossy(&units)
}

/// The bytes to save. Characters ANSI can't hold become '?', as on Windows.
pub fn encode(text: &str, enc: Encoding, eol: Eol) -> Vec<u8> {
    let t = match eol {
        Eol::CrLf => text.replace('\n', "\r\n"),
        Eol::Lf => text.to_string(),
        Eol::Cr => text.replace('\n', "\r"),
    };
    match enc {
        Encoding::Utf8 => t.into_bytes(),
        Encoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], t.as_bytes()].concat(),
        Encoding::Utf16Le => [0xFF, 0xFE].into_iter().chain(t.encode_utf16().flat_map(u16::to_le_bytes)).collect(),
        Encoding::Utf16Be => [0xFE, 0xFF].into_iter().chain(t.encode_utf16().flat_map(u16::to_be_bytes)).collect(),
        Encoding::Ansi => t
            .chars()
            .map(|c| match c as u32 {
                n @ (0..=0x7F | 0xA0..=0xFF) => n as u8,
                _ => CP1252.iter().position(|&x| x == c).map_or(b'?', |i| 0x80 + i as u8),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for (bytes, enc, eol) in [
            (b"a\r\nb\r\n".to_vec(), Encoding::Utf8, Eol::CrLf),
            (b"a\nb".to_vec(), Encoding::Utf8, Eol::Lf),
            (vec![0xEF, 0xBB, 0xBF, b'x', b'\r', b'\n'], Encoding::Utf8Bom, Eol::CrLf),
            (vec![0xFF, 0xFE, b'h', 0, b'\n', 0], Encoding::Utf16Le, Eol::Lf),
            (vec![b'c', b'a', b'f', 0xE9, 0x80], Encoding::Ansi, Eol::CrLf),
        ] {
            let (text, e, l) = decode(&bytes);
            assert_eq!((e, l), (enc, eol), "{bytes:?}");
            assert_eq!(encode(&text, e, l), bytes);
        }
        assert_eq!(decode(&[b'c', 0xE9, 0x80]).0, "cé€");
    }
}
