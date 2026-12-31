//! Windows Installer packages (`.msi`, OLE compound files): where their
//! Authenticode signature is (the root's `\u{5}DigitalSignature` stream)
//! and the hash it signs: every other stream's contents, storages
//! depth-first, entries in signtool's order (their UTF-16LE names compared
//! byte by byte, then by length), each storage's CLSID after its entries;
//! with `\u{5}MsiDigitalSignatureEx` present, its pre-hash of the entries'
//! metadata first (as osslsigncode and signtool do).

use crate::x509::Hash;

const SIG: &str = "\u{5}DigitalSignature";
const SIG_EX: &str = "\u{5}MsiDigitalSignatureEx";
const FREE: u32 = 0xFFFF_FFFF;
const END: u32 = 0xFFFF_FFFE;

pub fn is_msi(head: &[u8]) -> bool {
    head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
}

struct Entry {
    name: Vec<u8>,
    kind: u8,
    left: u32,
    right: u32,
    child: u32,
    clsid: [u8; 16],
    start: u32,
    size: u64,
}

pub struct Cfb<'a> {
    data: &'a [u8],
    sector: usize,
    fat: Vec<u32>,
    minifat: Vec<u32>,
    ministream: Vec<u8>,
    entries: Vec<Entry>,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

impl<'a> Cfb<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Cfb<'a>, String> {
        let bad = || "the package's structure can't be read".to_string();
        if !is_msi(data) || data.len() < 512 {
            return Err("it isn't a Windows Installer package".into());
        }
        let shift = u16_at(data, 0x1E).ok_or_else(bad)?;
        if shift != 9 && shift != 12 {
            return Err(bad());
        }
        let sector = 1usize << shift;
        let n_fat = u32_at(data, 0x2C).ok_or_else(bad)? as usize;
        let dir_start = u32_at(data, 0x30).ok_or_else(bad)?;
        let minifat_start = u32_at(data, 0x3C).ok_or_else(bad)?;
        let mut difat_next = u32_at(data, 0x44).ok_or_else(bad)?;
        let mut fat_sectors: Vec<u32> = (0..109).filter_map(|i| u32_at(data, 0x4C + 4 * i)).filter(|&s| s != FREE).collect();
        let sec = |s: u32| -> Option<&[u8]> {
            let off = (s as usize + 1).checked_mul(sector)?;
            data.get(off..off + sector)
        };
        let mut guard = 0;
        while difat_next != END && difat_next != FREE && guard < 100_000 {
            let b = sec(difat_next).ok_or_else(bad)?;
            let per = sector / 4 - 1;
            fat_sectors.extend((0..per).filter_map(|i| u32_at(b, 4 * i)).filter(|&s| s != FREE));
            difat_next = u32_at(b, 4 * per).ok_or_else(bad)?;
            guard += 1;
        }
        fat_sectors.truncate(n_fat);
        let mut fat = Vec::with_capacity(fat_sectors.len() * sector / 4);
        for s in fat_sectors {
            let b = sec(s).ok_or_else(bad)?;
            fat.extend((0..sector / 4).filter_map(|i| u32_at(b, 4 * i)));
        }
        let mut cfb = Cfb { data, sector, fat, minifat: Vec::new(), ministream: Vec::new(), entries: Vec::new() };
        let dir = cfb.chain(dir_start, None)?;
        for e in dir.chunks_exact(128) {
            let len = (u16_at(e, 64).unwrap_or(0) as usize).min(64);
            cfb.entries.push(Entry {
                name: e[..len.saturating_sub(2)].to_vec(),
                kind: e[66],
                left: u32_at(e, 68).unwrap_or(FREE),
                right: u32_at(e, 72).unwrap_or(FREE),
                child: u32_at(e, 76).unwrap_or(FREE),
                clsid: e[80..96].try_into().unwrap(),
                start: u32_at(e, 116).unwrap_or(END),
                size: if sector == 512 { u32_at(e, 120).unwrap_or(0) as u64 } else { u64::from_le_bytes(e[120..128].try_into().unwrap()) },
            });
        }
        let root = cfb.entries.first().ok_or_else(bad)?;
        if root.kind != 5 {
            return Err(bad());
        }
        let (rs, rsize) = (root.start, root.size);
        if minifat_start != END && minifat_start != FREE {
            let mf = cfb.chain(minifat_start, None)?;
            cfb.minifat = mf.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        }
        cfb.ministream = if rs != END { cfb.chain(rs, Some(rsize))? } else { Vec::new() };
        Ok(cfb)
    }

    /// A chain of sectors from the FAT, cut to `size`.
    fn chain(&self, start: u32, size: Option<u64>) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut s = start;
        let mut n = 0usize;
        while s != END {
            let off = (s as usize + 1).checked_mul(self.sector).ok_or("a sector is out of range")?;
            let b = self.data.get(off..off + self.sector).ok_or("a sector lies outside the package")?;
            out.extend_from_slice(b);
            s = *self.fat.get(s as usize).ok_or("a sector chain is broken")?;
            n += 1;
            if n > self.fat.len() + 1 {
                return Err("a sector chain loops".into());
            }
            if size.is_some_and(|z| out.len() as u64 >= z) {
                break;
            }
        }
        if let Some(z) = size {
            out.truncate(z as usize);
        }
        Ok(out)
    }

    fn stream(&self, e: &Entry) -> Result<Vec<u8>, String> {
        if e.size < 4096 {
            let mut out = Vec::with_capacity(e.size as usize);
            let mut s = e.start;
            let mut n = 0;
            while s != END && (out.len() as u64) < e.size {
                let off = s as usize * 64;
                out.extend_from_slice(self.ministream.get(off..off + 64).ok_or("a mini stream sector lies outside")?);
                s = *self.minifat.get(s as usize).ok_or("a mini stream chain is broken")?;
                n += 1;
                if n > self.minifat.len() + 1 {
                    return Err("a mini stream chain loops".into());
                }
            }
            out.truncate(e.size as usize);
            Ok(out)
        } else {
            self.chain(e.start, Some(e.size))
        }
    }

    /// The entries of a storage (its child's red-black tree), in tree order.
    fn children(&self, dir: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![self.entries[dir].child];
        let mut seen = std::collections::HashSet::new();
        while let Some(i) = stack.pop() {
            if i == FREE || i as usize >= self.entries.len() || !seen.insert(i) {
                continue;
            }
            out.push(i as usize);
            stack.push(self.entries[i as usize].left);
            stack.push(self.entries[i as usize].right);
        }
        out
    }

    fn name(&self, i: usize) -> String {
        let n = &self.entries[i].name;
        String::from_utf16_lossy(&n.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
    }

    /// The signature (the root's DigitalSignature stream), if signed.
    pub fn signature(&self) -> Option<Vec<u8>> {
        let i = self.children(0).into_iter().find(|&i| self.name(i) == SIG && self.entries[i].kind == 2)?;
        self.stream(&self.entries[i]).ok()
    }

    fn sorted(&self, dir: usize) -> Vec<usize> {
        let mut c = self.children(dir);
        c.sort_by(|&a, &b| {
            let (x, y) = (&self.entries[a].name, &self.entries[b].name);
            let n = x.len().min(y.len());
            x[..n].cmp(&y[..n]).then(x.len().cmp(&y.len()))
        });
        c
    }

    fn hash_dir(&self, dir: usize, ctx: &mut ring::digest::Context, root: bool) -> Result<(), String> {
        for i in self.sorted(dir) {
            let name = self.name(i);
            if root && (name == SIG || name == SIG_EX) {
                continue;
            }
            match self.entries[i].kind {
                2 => ctx.update(&self.stream(&self.entries[i])?),
                1 => self.hash_dir(i, ctx, false)?,
                _ => {}
            }
        }
        ctx.update(&self.entries[dir].clsid);
        Ok(())
    }

    /// The hash the signature signs, with `h`.
    pub fn hash(&self, h: Hash) -> Result<Vec<u8>, String> {
        let mut ctx = ring::digest::Context::new(h.algorithm());
        // The extended signature's pre-hash of the metadata, first.
        if let Some(i) = self.children(0).into_iter().find(|&i| self.name(i) == SIG_EX && self.entries[i].kind == 2) {
            ctx.update(&self.stream(&self.entries[i])?);
        }
        self.hash_dir(0, &mut ctx, true)?;
        Ok(ctx.finish().as_ref().to_vec())
    }
}
