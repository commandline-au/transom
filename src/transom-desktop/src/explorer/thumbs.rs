//! Pictures' thumbnails for File Explorer's Large icons view (the maintainer's,
//! 2026-11-23: each picture shows a small preview of itself, as on Windows).
//! Made in a background thread from the pictures Photos opens (PNG, JPEG
//! turned by its orientation tag, GIF's first frame, BMP, WebP) and kept in
//! `~/.cache/transom/thumbnails`, named after the file's path, size and date,
//! so a folder seen before shows at once.

use image::{DynamicImage, ImageDecoder};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// The longest side, in pixels (Large icons draws them at 56).
pub const SIZE: u32 = 96;
/// The thumbnails kept, at most (the maintainer, 2026-11-24: room for at least
/// 25,000 pictures' thumbnails; one is about 15-30 KB). Past it, the ones
/// used longest ago go (those of pictures since deleted or changed among
/// them), down to `CACHE_TARGET`.
pub const CACHE_LIMIT: u64 = 1 << 30;
const CACHE_TARGET: u64 = 900 << 20;
/// New thumbnails between checks of the cache's size.
const CHECK_EVERY: usize = 200;
static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Pictures larger than this aren't read for a thumbnail (a slow drive, a
/// huge scan): they keep the picture icon.
const MAX_BYTES: u64 = 64 << 20;

fn cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| crate::fsview::home().join(".cache"));
    base.join("transom").join("thumbnails")
}

/// Whether a file is one of the thumbnails themselves (they get none: each
/// new one would be a new picture in the folder shown).
pub fn is_cache(p: &Path) -> bool {
    p.starts_with(cache_dir())
}

/// The cache file for a picture as it is now.
fn cached(path: &Path, meta: &std::fs::Metadata) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok().hash(&mut h);
    cache_dir().join(format!("{:016x}.png", h.finish()))
}

fn decode(path: &Path) -> Option<DynamicImage> {
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    // A huge picture, or a small file that unpacks to one, isn't decoded:
    // it would take hundreds of megabytes in Explorer for a 96-pixel picture.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12000);
    limits.max_image_height = Some(12000);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Some(img)
}

/// A picture's thumbnail: from the cache, or made (and kept) now.
pub fn make(path: &Path) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let file = cached(path, &meta);
    let thumb = match image::open(&file) {
        Ok(t) => {
            // Used now: its date keeps it among the ones kept.
            if let Ok(f) = std::fs::File::options().write(true).open(&file) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
            t
        }
        Err(_) => {
            let t = decode(path)?.thumbnail(SIZE, SIZE);
            if std::fs::create_dir_all(cache_dir()).is_ok() {
                let _ = t.save_with_format(&file, image::ImageFormat::Png);
                // The first one this run, and every CHECK_EVERY after.
                if MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % CHECK_EVERY == 0 {
                    prune(&cache_dir(), CACHE_LIMIT, CACHE_TARGET);
                }
            }
            t
        }
    };
    let rgba = thumb.to_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
}

/// Keeps the thumbnails in `dir` under `limit` bytes: past it, the ones
/// used longest ago go until `target` is left. Returns how many went.
pub fn prune(dir: &Path, limit: u64, target: u64) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let mut all: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = all.iter().map(|a| a.1).sum();
    if total <= limit {
        return 0;
    }
    all.sort();
    let mut gone = 0;
    for (_, len, p) in all {
        if total <= target {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= len;
            gone += 1;
        }
    }
    gone
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_cache_keeps_the_ones_used_last() {
        let d = std::env::temp_dir().join(format!("transom-prune-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let t0 = std::time::SystemTime::now() - std::time::Duration::from_secs(1000);
        for i in 0..10u64 {
            let p = d.join(format!("{i}.png"));
            std::fs::write(&p, vec![0u8; 1000]).unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(t0 + std::time::Duration::from_secs(i)).unwrap();
        }
        // Under the limit: nothing goes.
        assert_eq!(super::prune(&d, 20_000, 5_000), 0);
        // Over it: the five oldest go.
        assert_eq!(super::prune(&d, 9_000, 5_000), 5);
        assert!(!d.join("4.png").exists() && d.join("5.png").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_thumbnail_is_made_and_kept() {
        let d = std::env::temp_dir().join(format!("transom-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // SAFETY: the test sets its own cache folder before anything reads it.
        unsafe { std::env::set_var("XDG_CACHE_HOME", d.join("cache")) };
        let pic = d.join("wide.png");
        image::RgbaImage::from_pixel(400, 200, image::Rgba([10, 200, 30, 255])).save(&pic).unwrap();
        let t = super::make(&pic).unwrap();
        assert_eq!((t.width(), t.height()), (96, 48));
        assert_eq!(std::fs::read_dir(d.join("cache/transom/thumbnails")).unwrap().count(), 1);
        let again = super::make(&pic).unwrap();
        assert_eq!((again.width(), again.height()), (96, 48));
        let _ = std::fs::remove_dir_all(&d);
    }
}
