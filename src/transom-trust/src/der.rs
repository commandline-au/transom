//! Just enough DER (ASN.1's distinguished encoding) to read signatures and
//! certificates, and to write test ones: definite lengths only, which is
//! what Authenticode signatures and certificates use.

pub const BOOLEAN: u8 = 0x01;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;
pub const UTF8_STRING: u8 = 0x0c;
pub const PRINTABLE_STRING: u8 = 0x13;
pub const IA5_STRING: u8 = 0x16;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;
pub const BMP_STRING: u8 = 0x1e;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

/// A context-specific tag: `[n]`, constructed (EXPLICIT, or IMPLICIT of a
/// SEQUENCE or SET).
pub const fn ctx(n: u8) -> u8 {
    0xa0 | n
}

/// A context-specific primitive tag: `[n]` IMPLICIT of a primitive type.
pub const fn ctx_prim(n: u8) -> u8 {
    0x80 | n
}

#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn err<T>(what: &str) -> Result<T> {
    Err(Error(what.to_string()))
}

/// One element: its tag, its whole encoding and its contents.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tlv<'a> {
    pub tag: u8,
    /// Tag, length and contents.
    pub raw: &'a [u8],
    pub value: &'a [u8],
}

impl<'a> Tlv<'a> {
    /// The elements inside a constructed one.
    pub fn reader(&self) -> Reader<'a> {
        Reader::new(self.value)
    }

    pub fn expect(self, tag: u8, what: &str) -> Result<Tlv<'a>> {
        if self.tag == tag { Ok(self) } else { Err(Error(format!("{what}: expected tag {tag:#04x}, found {:#04x}", self.tag))) }
    }

    /// An OBJECT IDENTIFIER in dotted form.
    pub fn oid(&self) -> Result<String> {
        if self.tag != OID {
            return err("expected an object identifier");
        }
        oid_text(self.value)
    }

    /// The elements inside, all of them.
    pub fn children(&self) -> Result<Vec<Tlv<'a>>> {
        let mut r = self.reader();
        let mut v = Vec::new();
        while !r.is_empty() {
            v.push(r.next()?);
        }
        Ok(v)
    }
}

/// Reads elements one after another from a byte string.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data }
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn peek_tag(&self) -> Option<u8> {
        self.data.first().copied()
    }

    pub fn next(&mut self) -> Result<Tlv<'a>> {
        let d = self.data;
        if d.len() < 2 {
            return err("the encoding ends early");
        }
        let tag = d[0];
        if tag & 0x1f == 0x1f {
            return err("long tags aren't used here");
        }
        let (len, hdr) = match d[1] {
            n if n < 0x80 => (n as usize, 2),
            0x80 => return err("indefinite lengths aren't DER"),
            n => {
                let k = (n & 0x7f) as usize;
                if k > 4 || d.len() < 2 + k {
                    return err("a length is too long");
                }
                let mut len = 0usize;
                for &b in &d[2..2 + k] {
                    len = (len << 8) | b as usize;
                }
                (len, 2 + k)
            }
        };
        if d.len() < hdr + len {
            return err("an element is longer than what holds it");
        }
        let t = Tlv { tag, raw: &d[..hdr + len], value: &d[hdr..hdr + len] };
        self.data = &d[hdr + len..];
        Ok(t)
    }

    pub fn expect(&mut self, tag: u8, what: &str) -> Result<Tlv<'a>> {
        self.next()?.expect(tag, what)
    }

    /// The next element if it has this tag (an OPTIONAL one).
    pub fn optional(&mut self, tag: u8) -> Result<Option<Tlv<'a>>> {
        if self.peek_tag() == Some(tag) { self.next().map(Some) } else { Ok(None) }
    }
}

/// Parses `data` as exactly one element.
pub fn parse(data: &[u8]) -> Result<Tlv<'_>> {
    let mut r = Reader::new(data);
    let t = r.next()?;
    if !r.is_empty() {
        return err("bytes after the end of the encoding");
    }
    Ok(t)
}

pub fn oid_text(v: &[u8]) -> Result<String> {
    if v.is_empty() {
        return err("an empty object identifier");
    }
    let mut parts: Vec<u64> = Vec::new();
    let mut cur: u64 = 0;
    for (i, &b) in v.iter().enumerate() {
        if cur > (u64::MAX >> 8) {
            return err("an object identifier part is too big");
        }
        cur = (cur << 7) | (b & 0x7f) as u64;
        if b & 0x80 == 0 {
            if parts.is_empty() {
                let (a, b2) = if cur < 40 { (0, cur) } else if cur < 80 { (1, cur - 40) } else { (2, cur - 80) };
                parts.push(a);
                parts.push(b2);
            } else {
                parts.push(cur);
            }
            cur = 0;
        } else if i == v.len() - 1 {
            return err("an object identifier ends early");
        }
    }
    Ok(parts.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("."))
}

/// An INTEGER's contents without leading zero bytes (for comparing serial
/// numbers and reading small numbers).
pub fn uint_bytes(v: &[u8]) -> &[u8] {
    let mut v = v;
    while v.len() > 1 && v[0] == 0 {
        v = &v[1..];
    }
    v
}

pub fn small_int(t: &Tlv) -> Result<i64> {
    let t = t.expect(INTEGER, "a number")?;
    if t.value.is_empty() || t.value.len() > 8 {
        return err("a number doesn't fit");
    }
    let mut n: i64 = if t.value[0] & 0x80 != 0 { -1 } else { 0 };
    for &b in t.value {
        n = (n << 8) | b as i64;
    }
    Ok(n)
}

/// Text from a string type (directory names, certificate fields).
pub fn text(t: &Tlv) -> String {
    match t.tag {
        BMP_STRING => {
            let units: Vec<u16> = t.value.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units)
        }
        // Teletex and universal strings are read as Latin-1 and skipped.
        0x14 => t.value.iter().map(|&b| b as char).collect(),
        _ => String::from_utf8_lossy(t.value).into_owned(),
    }
}

// ---- Writing ---------------------------------------------------------------

pub fn tlv(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = value.len();
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes = n.to_be_bytes();
        let skip = bytes.iter().take_while(|&&b| b == 0).count();
        out.push(0x80 | (bytes.len() - skip) as u8);
        out.extend_from_slice(&bytes[skip..]);
    }
    out.extend_from_slice(value);
    out
}

pub fn seq(parts: &[&[u8]]) -> Vec<u8> {
    tlv(SEQUENCE, &parts.concat())
}

pub fn set(parts: &[&[u8]]) -> Vec<u8> {
    tlv(SET, &parts.concat())
}

/// A SET OF, its elements in DER's order (sorted by their encodings).
pub fn set_of(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut p: Vec<&Vec<u8>> = parts.iter().collect();
    p.sort();
    tlv(SET, &p.iter().map(|v| v.as_slice()).collect::<Vec<_>>().concat())
}

pub fn oid(dotted: &str) -> Vec<u8> {
    let parts: Vec<u64> = dotted.split('.').map(|p| p.parse().expect("an object identifier")).collect();
    let mut v = Vec::new();
    let mut push = |mut n: u64| {
        let mut tmp = vec![(n & 0x7f) as u8];
        n >>= 7;
        while n > 0 {
            tmp.push(0x80 | (n & 0x7f) as u8);
            n >>= 7;
        }
        tmp.reverse();
        v.extend(tmp);
    };
    push(parts[0] * 40 + parts[1]);
    for &p in &parts[2..] {
        push(p);
    }
    tlv(OID, &v)
}

/// An unsigned INTEGER (a leading zero byte added when the top bit is set).
pub fn uint(bytes: &[u8]) -> Vec<u8> {
    let b = uint_bytes(bytes);
    if b.first().is_some_and(|&x| x & 0x80 != 0) {
        let mut v = vec![0];
        v.extend_from_slice(b);
        tlv(INTEGER, &v)
    } else {
        tlv(INTEGER, b)
    }
}

pub fn int(n: i64) -> Vec<u8> {
    let bytes = n.to_be_bytes();
    let mut i = 0;
    while i < 7 && ((bytes[i] == 0 && bytes[i + 1] & 0x80 == 0) || (bytes[i] == 0xff && bytes[i + 1] & 0x80 != 0)) {
        i += 1;
    }
    tlv(INTEGER, &bytes[i..])
}

pub fn octets(v: &[u8]) -> Vec<u8> {
    tlv(OCTET_STRING, v)
}

pub fn bits(v: &[u8]) -> Vec<u8> {
    let mut b = vec![0];
    b.extend_from_slice(v);
    tlv(BIT_STRING, &b)
}

pub fn null() -> Vec<u8> {
    vec![NULL, 0]
}

pub fn utf8(s: &str) -> Vec<u8> {
    tlv(UTF8_STRING, s.as_bytes())
}

pub fn explicit(n: u8, inner: &[u8]) -> Vec<u8> {
    tlv(ctx(n), inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oids_round_trip() {
        for o in ["1.2.840.113549.1.7.2", "1.3.6.1.4.1.311.2.1.4", "2.5.4.3", "2.16.840.1.101.3.4.2.1"] {
            let enc = oid(o);
            assert_eq!(parse(&enc).unwrap().oid().unwrap(), o);
        }
    }

    #[test]
    fn lengths() {
        let long = vec![7u8; 300];
        let enc = octets(&long);
        assert_eq!(&enc[..4], &[0x04, 0x82, 0x01, 0x2c]);
        let t = parse(&enc).unwrap();
        assert_eq!(t.value.len(), 300);
        assert!(parse(&[0x30, 0x80, 0, 0]).is_err(), "indefinite length refused");
        assert!(parse(&[0x04, 0x05, 1, 2]).is_err(), "short contents refused");
    }

    #[test]
    fn integers() {
        for n in [0i64, 1, 127, 128, 255, 256, -1, -128, -129, 1 << 40] {
            assert_eq!(small_int(&parse(&int(n)).unwrap()).unwrap(), n, "{n}");
        }
        assert_eq!(uint(&[0x80]), vec![0x02, 0x02, 0x00, 0x80]);
    }
}
