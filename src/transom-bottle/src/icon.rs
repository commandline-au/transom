//! A program's icon, from its exe (the PE resources), as PNG for the start
//! menu: the largest image in its first icon group.

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;

struct Resources<'a> {
    file: &'a [u8],
    /// File offset of the resource section.
    base: usize,
    sections: Vec<(u32, u32, u32)>,
}

impl<'a> Resources<'a> {
    fn new(file: &'a [u8]) -> Option<Resources<'a>> {
        if file.get(0..2)? != b"MZ" {
            return None;
        }
        let pe = u32_at(file, 0x3c)? as usize;
        if file.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let coff = pe + 4;
        let nsect = u16_at(file, coff + 2)? as usize;
        let opt_size = u16_at(file, coff + 16)? as usize;
        let opt = coff + 20;
        let dirs = match u16_at(file, opt)? {
            0x10b => opt + 96,
            0x20b => opt + 112,
            _ => return None,
        };
        let rva = u32_at(file, dirs + 2 * 8)?;
        if rva == 0 {
            return None;
        }
        let st = opt + opt_size;
        let sections: Vec<(u32, u32, u32)> =
            (0..nsect).filter_map(|i| { let s = st + i * 40; Some((u32_at(file, s + 12)?, u32_at(file, s + 8)?.max(u32_at(file, s + 16)?), u32_at(file, s + 20)?)) }).collect();
        let mut r = Resources { file, base: 0, sections };
        r.base = r.offset(rva)?;
        Some(r)
    }

    /// A loaded address as a file offset.
    fn offset(&self, rva: u32) -> Option<usize> {
        self.sections.iter().find(|(va, size, _)| rva >= *va && rva < va + size).map(|(va, _, raw)| (rva - va + raw) as usize)
    }

    /// The entries of the resource folder at `dir` (relative to the
    /// section): (id or name flag, offset, is a folder).
    fn entries(&self, dir: usize) -> Vec<(u32, usize, bool)> {
        let o = self.base + dir;
        let n = u16_at(self.file, o + 12).unwrap_or(0) as usize + u16_at(self.file, o + 14).unwrap_or(0) as usize;
        (0..n.min(4096))
            .filter_map(|i| {
                let e = o + 16 + i * 8;
                let id = u32_at(self.file, e)?;
                let off = u32_at(self.file, e + 4)?;
                Some((id, (off & 0x7fff_ffff) as usize, off & 0x8000_0000 != 0))
            })
            .collect()
    }

    /// The first data of a resource of `kind`, optionally with a given id.
    fn find(&self, kind: u32, id: Option<u32>) -> Option<&'a [u8]> {
        let (_, types, _) = self.entries(0).into_iter().find(|(t, _, d)| *t == kind && *d)?;
        let names = self.entries(types);
        let (_, langs, _) = names.into_iter().find(|(n, _, d)| *d && id.is_none_or(|want| *n == want))?;
        let (_, data, folder) = *self.entries(langs).first()?;
        if folder {
            return None;
        }
        let d = self.base + data;
        let at = self.offset(u32_at(self.file, d)?)?;
        let size = u32_at(self.file, d + 4)? as usize;
        self.file.get(at..at + size)
    }
}

/// The exe's icon as PNG, if it has one.
pub fn png(exe: &[u8]) -> Option<Vec<u8>> {
    let r = Resources::new(exe)?;
    let group = r.find(RT_GROUP_ICON, None)?;
    let count = u16_at(group, 4)? as usize;
    // The largest, then the deepest colour.
    let best = (0..count)
        .filter_map(|i| {
            let e = 6 + i * 14;
            let w = *group.get(e)? as u32;
            let bits = u16_at(group, e + 6)?;
            Some(((if w == 0 { 256 } else { w }), bits, u16_at(group, e + 12)?))
        })
        .max_by_key(|(w, bits, _)| (*w, *bits))?;
    let image = r.find(RT_ICON, Some(best.2 as u32))?;
    if image.starts_with(b"\x89PNG") {
        return Some(image.to_vec());
    }
    let (w, h, rgba) = dib(image)?;
    Some(encode(w, h, &rgba))
}

/// A Windows icon bitmap (BITMAPINFOHEADER, bottom-up, colour then the AND
/// mask) as top-down RGBA.
fn dib(b: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let hsize = u32_at(b, 0)? as usize;
    let w = u32_at(b, 4)? as usize;
    let h = (u32_at(b, 8)? / 2) as usize;
    let bits = u16_at(b, 14)? as usize;
    if w == 0 || h == 0 || w > 1024 || h > 1024 || ![1, 4, 8, 24, 32].contains(&bits) {
        return None;
    }
    let colours = if bits <= 8 { match u32_at(b, 32)? { 0 => 1usize << bits, n => n as usize } } else { 0 };
    let palette = hsize;
    let pixels = palette + colours * 4;
    let stride = (w * bits).div_ceil(32) * 4;
    let mask_stride = w.div_ceil(32) * 4;
    let mask = pixels + stride * h;
    let mut out = vec![0u8; w * h * 4];
    let mut any_alpha = false;
    for y in 0..h {
        let row = pixels + (h - 1 - y) * stride;
        for x in 0..w {
            let (r, g, bl, a) = match bits {
                32 => {
                    let p = row + x * 4;
                    let a = *b.get(p + 3)?;
                    any_alpha |= a != 0;
                    (*b.get(p + 2)?, *b.get(p + 1)?, *b.get(p)?, a)
                }
                24 => {
                    let p = row + x * 3;
                    (*b.get(p + 2)?, *b.get(p + 1)?, *b.get(p)?, 255)
                }
                _ => {
                    let per = 8 / bits;
                    let byte = *b.get(row + x / per)?;
                    let shift = 8 - bits * (x % per + 1);
                    let i = ((byte >> shift) as usize) & ((1 << bits) - 1);
                    let p = palette + i * 4;
                    (*b.get(p + 2)?, *b.get(p + 1)?, *b.get(p)?, 255)
                }
            };
            let o = (y * w + x) * 4;
            out[o..o + 4].copy_from_slice(&[r, g, bl, a]);
        }
    }
    // Without its own transparency, the AND mask says which pixels show.
    if !any_alpha {
        for y in 0..h {
            let row = mask + (h - 1 - y) * mask_stride;
            for x in 0..w {
                let hidden = b.get(row + x / 8).is_some_and(|m| m & (0x80 >> (x % 8)) != 0);
                out[(y * w + x) * 4 + 3] = if hidden { 0 } else { 255 };
            }
        }
    }
    Some((w as u32, h as u32, out))
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut c = kind.to_vec();
    c.extend_from_slice(data);
    out.extend_from_slice(&c);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

/// RGBA as PNG, uncompressed (zlib stored blocks): icons are small.
pub fn encode(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgba.len() + h as usize);
    for row in rgba.chunks(w as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, blk) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let n = blk.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(blk);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn png_and_bitmap() {
        // A 2x2 32-bit icon bitmap: bottom row first, BGRA.
        let mut b = vec![0u8; 40];
        b[0] = 40;
        b[4] = 2;
        b[8] = 4;
        b[14] = 32;
        b.extend_from_slice(&[0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0]);
        b.extend_from_slice(&[0; 8]);
        let (w, h, rgba) = super::dib(&b).unwrap();
        assert_eq!((w, h), (2, 2));
        // Top-left was stored second-to-last row: blue, then transparent.
        assert_eq!(&rgba[0..8], &[0, 0, 255, 255, 0, 0, 0, 0]);
        assert_eq!(&rgba[8..16], &[255, 0, 0, 255, 0, 255, 0, 255]);
        let png = super::encode(w, h, &rgba);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n") && png.ends_with(&[0xae, 0x42, 0x60, 0x82]));
        assert_eq!(super::crc32(b"IEND"), 0xae42_6082);
        assert!(super::png(b"MZ not really").is_none());
    }
}
