//! Scan (`transom-scan`): scanning a page or a stack of pages, as Windows'
//! Scan app. Any scanner SANE reaches: network ones (eSCL / AirScan and
//! WSD, through sane-airscan) and USB ones with a SANE driver. Choose the
//! scanner, the glass or the document feeder, the paper size, colour or
//! greyscale and the resolution; preview from the glass; scan; saved as a
//! PDF (a feeder's pages in one PDF), JPEG or PNG in Documents or Pictures.
//!
//! The paper size is the area scanned (scanimage's `-l -t -x -y`): from the
//! glass's corner, or centred across a feeder (whose guides centre the
//! pages), and so a PDF's pages are that size too. Only the sizes the
//! source takes are offered; the one chosen is kept for next time
//! (`~/Settings/scan.ini`, `[scan] paper`), A4 at first (Letter in the
//! United States, Canada and Mexico). Without one (2026-12-28) a scanner
//! scanned its largest area: a feeder gave US Legal pages.
//!
//! The scanning itself is SANE's scanimage (the same driver code every SANE
//! program uses), run in the background; the PDF is written here (each
//! page a JPEG picture, sized by the resolution it was scanned at).
//!
//! A scanner's choices can differ from source to source (a network scanner's
//! glass going to 1200 dpi and its feeder to 600, say), so they are asked
//! for again when the source changes, keeping what was chosen where the new
//! source has it. Every scanimage command is written to the session's log
//! (desktop.log), with what it said when it failed.

use crate::ScanWindow;
use image::DynamicImage;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

const SCANIMAGE: &str = "/usr/bin/scanimage";

/// The resolutions offered (dots per inch), where the scanner has them.
const RESOLUTIONS: [u32; 5] = [100, 150, 200, 300, 600];
/// Where a scanner has it, the resolution chosen first.
const DEFAULT_DPI: u32 = 300;
/// The kinds of file saved: (label, extension).
const FORMATS: [(&str, &str); 3] = [("PDF", "pdf"), ("JPEG", "jpg"), ("PNG", "png")];
const FOLDERS: [&str; 2] = ["Documents", "Pictures"];
/// The paper sizes: (key in scan.ini, label, width and height in mm; 0 for
/// the source's whole area).
const PAPERS: [(&str, &str, f64, f64); 6] = [
    ("a4", "A4 (210 × 297 mm)", 210.0, 297.0),
    ("letter", "Letter (8.5 × 11 in)", 215.9, 279.4),
    ("legal", "Legal (8.5 × 14 in)", 215.9, 355.6),
    ("foolscap", "Foolscap (8 × 13 in)", 203.2, 330.2),
    ("a5", "A5 (148 × 210 mm)", 148.0, 210.0),
    ("whole", "The scanner's largest", 0.0, 0.0),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Scanner {
    /// SANE's device name (airscan:e0:Canon TS9500 series).
    pub device: String,
    pub label: String,
}

/// A scanner's choices, from `scanimage -A`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Caps {
    /// (SANE's value, what it is called here).
    pub sources: Vec<(String, String)>,
    pub modes: Vec<(String, String)>,
    pub resolutions: Vec<u32>,
    /// The lowest resolution it has, for previews.
    pub preview_dpi: u32,
    /// The source its choices were read for (SANE's value), if it said.
    pub source: Option<String>,
    /// The largest area it scans, width and height in mm (`-x`, `-y`).
    pub area: Option<(f64, f64)>,
}

/// A line in the session's log (desktop.log, in the runtime folder), where
/// a scanning problem can be read afterwards.
fn log(line: &str) {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(Path::new(&dir).join("desktop.log")) {
        let _ = writeln!(f, "transom-scan: {line}");
    }
}

/// A command line as it could be typed again (arguments with spaces or
/// quotes in single quotes).
pub fn shown(args: &[String]) -> String {
    let mut out = SCANIMAGE.to_string();
    for a in args {
        out.push(' ');
        if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_=./:%,@+".contains(c)) {
            out.push_str(a);
        } else {
            out.push('\'');
            out.push_str(&a.replace('\'', "'\\''"));
            out.push('\'');
        }
    }
    out
}

/// Runs scanimage to the end (logged; what it said on failure too).
fn scanimage(args: &[String]) -> std::io::Result<std::process::Output> {
    log(&shown(args));
    let mut out = Command::new(SCANIMAGE).args(args).stdin(Stdio::null()).output();
    // A network scanner not found yet by this scanimage's own search
    // ("open of device ... failed: Invalid argument") is asked once more.
    if let Ok(o) = &out {
        if !o.status.success() && not_found_yet(&String::from_utf8_lossy(&o.stderr)) {
            log_failure(&o.status, &String::from_utf8_lossy(&o.stderr));
            log(&format!("again: {}", shown(args)));
            out = Command::new(SCANIMAGE).args(args).stdin(Stdio::null()).output();
        }
    }
    if let Ok(o) = &out {
        if !o.status.success() {
            log_failure(&o.status, &String::from_utf8_lossy(&o.stderr));
        }
    }
    out
}

/// scanimage couldn't open the scanner because its search hadn't found it.
pub fn not_found_yet(stderr: &str) -> bool {
    stderr.contains("open of device") && stderr.contains("Invalid argument")
}

fn log_failure(status: &std::process::ExitStatus, stderr: &str) {
    let said: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    log(&format!("scanimage failed ({status}): {}", if said.is_empty() { "it said nothing".to_string() } else { said.join(" | ") }));
}

/// `scanimage -f '%d\t%v\t%m\t%t%n'`: the scanners found.
pub fn parse_scanners(text: &str) -> Vec<Scanner> {
    let mut v: Vec<Scanner> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let [device, vendor, model, kind] = f.as_slice() else { continue };
        if device.is_empty() || v.iter().any(|s| s.device == *device) {
            continue;
        }
        // sane-airscan's "vendor" is the protocol (eSCL, WSD); its model
        // is the scanner's network name.
        let name = if device.starts_with("airscan:") || vendor.is_empty() || model.to_lowercase().contains(&vendor.to_lowercase()) { model.to_string() } else { format!("{vendor} {model}") };
        let how = if device.starts_with("airscan:") {
            " (network)"
        } else if device.starts_with("test") {
            " (SANE's test scanner)"
        } else if kind.to_lowercase().contains("network") {
            " (network)"
        } else {
            " (USB)"
        };
        v.push(Scanner { device: device.to_string(), label: format!("{}{how}", name.trim()) });
    }
    v
}

/// One option line of `scanimage -A`: its values (`a|b|c`, or a range
/// `1..1200`) before the default in brackets.
fn option_values(line: &str, name: &str) -> Option<Vec<String>> {
    let rest = line.trim_start().strip_prefix(name)?.strip_prefix(' ')?;
    if rest.trim_end().ends_with("[inactive]") {
        return None;
    }
    let values = rest.rsplit_once(" [").map_or(rest, |(v, _)| v).trim();
    let values = values.split(" (").next().unwrap_or(values);
    Some(values.split('|').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

/// One option line's current value: what is in its last brackets.
fn option_default(line: &str) -> Option<String> {
    let (_, rest) = line.trim_end().rsplit_once(" [")?;
    rest.strip_suffix(']').map(str::to_string).filter(|v| !v.is_empty() && v != "inactive")
}

pub fn source_label(v: &str) -> String {
    let l = v.to_lowercase();
    if l.contains("flatbed") || l.contains("platen") || l == "normal" {
        "Glass".into()
    } else if (l.contains("adf") || l.contains("feeder")) && l.contains("duplex") {
        "Document feeder, both sides".into()
    } else if l.contains("adf") || l.contains("feeder") {
        "Document feeder".into()
    } else {
        v.to_string()
    }
}

pub fn is_feeder(v: &str) -> bool {
    let l = v.to_lowercase();
    l.contains("adf") || l.contains("feeder")
}

pub fn parse_caps(text: &str) -> Caps {
    let mut c = Caps::default();
    let (mut width, mut height) = (None, None);
    for line in text.lines() {
        if let Some(v) = option_values(line, "--source") {
            c.sources = v.iter().map(|s| (s.clone(), source_label(s))).collect();
            c.source = option_default(line);
        } else if let Some(v) = option_values(line, "--mode") {
            for m in v {
                let l = m.to_lowercase();
                let label = if l.starts_with("colo") { "Colour" } else if l.starts_with("gray") || l.starts_with("grey") { "Greyscale" } else { continue };
                if !c.modes.iter().any(|(_, x)| x == label) {
                    c.modes.push((m.clone(), label.into()));
                }
            }
        } else if let Some(v) = option_values(line, "-x") {
            width = range_top_mm(&v);
        } else if let Some(v) = option_values(line, "-y") {
            height = range_top_mm(&v);
        } else if let Some(v) = option_values(line, "--resolution") {
            let nums = |s: &str| s.trim_end_matches("dpi").trim().parse::<f64>().ok().map(|n| n.round() as u32);
            let (list, lowest): (Vec<u32>, u32) = match v.as_slice() {
                [range] if range.contains("..") => {
                    let (lo, hi) = range.split_once("..").unwrap_or(("0", "0"));
                    let (lo, hi) = (nums(lo).unwrap_or(0), nums(hi).unwrap_or(0));
                    (RESOLUTIONS.iter().copied().filter(|r| *r >= lo && *r <= hi).collect(), lo.max(75).min(hi.max(1)))
                }
                _ => {
                    let all: Vec<u32> = v.iter().filter_map(|s| nums(s)).collect();
                    (RESOLUTIONS.iter().copied().filter(|r| all.contains(r)).collect(), all.iter().copied().filter(|r| *r >= 50).min().or(all.iter().copied().min()).unwrap_or(75))
                }
            };
            c.resolutions = list;
            c.preview_dpi = lowest;
        }
    }
    if c.preview_dpi == 0 {
        c.preview_dpi = 75;
    }
    c.area = width.zip(height);
    c
}

/// The top of a range in millimetres (`0..215.9mm`).
fn range_top_mm(v: &[String]) -> Option<f64> {
    let [range] = v else { return None };
    let top = range.split_once("..")?.1.strip_suffix("mm")?;
    top.trim().parse::<f64>().ok().filter(|t| *t > 0.0)
}

/// The paper sizes a source of `area` takes (indices into PAPERS): those
/// that fit (half a millimetre spare, for rounding), and its whole area.
pub fn papers_for(area: Option<(f64, f64)>) -> Vec<usize> {
    (0..PAPERS.len())
        .filter(|&i| {
            let (_, _, w, h) = PAPERS[i];
            w == 0.0 || area.is_some_and(|(aw, ah)| w <= aw + 0.5 && h <= ah + 0.5)
        })
        .collect()
}

/// The paper size first chosen: A4, or Letter in the United States,
/// Canada and Mexico.
pub fn region_paper(region: &str) -> &'static str {
    if matches!(region, "US" | "CA" | "MX") { "letter" } else { "a4" }
}

fn scan_ini() -> PathBuf {
    crate::fsview::home().join("Settings").join("scan.ini")
}

/// The paper size kept from last time, or the region's.
fn kept_paper() -> String {
    let text = std::fs::read_to_string(scan_ini()).unwrap_or_default();
    transom_ini::Document::parse(&text, "scan.ini")
        .ok()
        .and_then(|d| d.value("scan", "paper").map(|v| v.trim().to_ascii_lowercase()))
        .filter(|v| PAPERS.iter().any(|p| p.0 == v))
        .unwrap_or_else(|| region_paper(transom_config::region::current().code).to_string())
}

fn keep_paper(key: &str) {
    let path = scan_ini();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, format!("; Scan's choices, kept for next time.\n[scan]\npaper = {key}\n"));
}

/// Which of `shown` (indices into PAPERS) to choose for `key`: it, or the
/// region's size, or the whole area.
pub fn paper_index(shown: &[usize], key: &str, region: &str) -> usize {
    let at = |k: &str| shown.iter().position(|&i| PAPERS[i].0 == k);
    at(key).or_else(|| at(region_paper(region))).or_else(|| at("whole")).unwrap_or(0)
}

/// scanimage's area options for a paper size: none for the whole area;
/// from the corner of the glass, centred across a feeder.
pub fn area_args(paper: usize, area: Option<(f64, f64)>, feeder: bool) -> Vec<String> {
    let (_, _, w, h) = PAPERS[paper.min(PAPERS.len() - 1)];
    let Some((aw, _)) = area.filter(|_| w > 0.0) else { return Vec::new() };
    let left = if feeder { ((aw - w) / 2.0).max(0.0) } else { 0.0 };
    let mm = |v: f64| format!("{:.1}", (v * 10.0).floor() / 10.0);
    vec!["-l".into(), mm(left), "-t".into(), "0".into(), "-x".into(), mm(w.min(aw)), "-y".into(), mm(h)]
}

/// "Scan 2026-12-01 1430": the name a new scan is given.
pub fn default_name(t: std::time::SystemTime) -> String {
    let (y, mo, d, h, mi, ..) = crate::time::local(t);
    format!("Scan {y}-{mo:02}-{d:02} {h:02}{mi:02}")
}

/// A file name as typed, made safe (no folders, nothing hidden).
pub fn clean_name(typed: &str) -> String {
    let s: String = typed.trim().chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '-' } else { c }).collect();
    let s = s.trim_start_matches('.').trim().to_string();
    if s.is_empty() { default_name(std::time::SystemTime::now()) } else { s }
}

/// `folder/name.ext`, or `name (2).ext` ... if that is taken.
pub fn free_path(folder: &Path, name: &str, ext: &str) -> PathBuf {
    let first = folder.join(format!("{name}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| folder.join(format!("{name} ({n}).{ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// A JPEG of a picture, greyscale (one channel) when it has no colour.
/// (The image crate's `encode_image` of a DynamicImage always writes
/// colour: its pixels are RGBA. A PDF that called that grey showed each
/// page's left third stretched three times wide, 2026-12-28.)
pub fn jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let pic = if img.color().has_color() { DynamicImage::ImageRgb8(img.to_rgb8()) } else { DynamicImage::ImageLuma8(img.to_luma8()) };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode(pic.as_bytes(), pic.width(), pic.height(), pic.color().into()).map_err(|e| e.to_string())?;
    Ok(out)
}

/// A PDF of pages, each a JPEG picture filling a page of its scanned size
/// (pixels at the resolution scanned). Greyscale pages stay greyscale.
pub fn write_pdf(pages: &[(DynamicImage, u32)], quality: u8) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    let n = pages.len();
    // Objects: 1 catalogue, 2 pages, 3 info, then per page: page, picture, contents.
    let obj = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut out, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 3 * i)).collect();
    obj(&mut out, &mut offsets, format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).as_bytes());
    let (y, mo, d, h, mi, s, _) = crate::time::local(std::time::SystemTime::now());
    obj(&mut out, &mut offsets, format!("<< /Producer (Transom Scan) /CreationDate (D:{y}{mo:02}{d:02}{h:02}{mi:02}{s:02}) >>").as_bytes());
    for (i, (img, dpi)) in pages.iter().enumerate() {
        let grey = !img.color().has_color();
        let jpeg = jpeg(img, quality)?;
        let dpi = (*dpi).max(1) as f64;
        let (w, h) = (img.width() as f64 * 72.0 / dpi, img.height() as f64 * 72.0 / dpi);
        let (page, picture, contents) = (4 + 3 * i, 5 + 3 * i, 6 + 3 * i);
        obj(&mut out, &mut offsets, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /XObject << /Im0 {picture} 0 R >> /ProcSet [/PDF /ImageB /ImageC] >> /Contents {contents} 0 R >>").as_bytes());
        debug_assert_eq!(offsets.len(), page);
        let mut body = format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /{} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", img.width(), img.height(), if grey { "DeviceGray" } else { "DeviceRGB" }, jpeg.len()).into_bytes();
        body.extend_from_slice(&jpeg);
        body.extend_from_slice(b"\nendstream");
        obj(&mut out, &mut offsets, &body);
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /Im0 Do Q");
        obj(&mut out, &mut offsets, format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes());
    Ok(out)
}

struct State {
    scanners: Vec<Scanner>,
    caps: Caps,
    /// The scanimage running (preview or scan), to cancel it.
    child: Arc<Mutex<Option<Child>>>,
    cancelled: Arc<Mutex<bool>>,
    saved: Option<PathBuf>,
    /// The folder saved to last (for Show in folder).
    work: PathBuf,
    /// Counts the reads of a scanner's choices, so an answer that came
    /// after a newer question (another scanner or source chosen) is dropped.
    reads: u64,
}

thread_local! {
    // The window's state, for work finished on other threads (it comes
    // back to the window's thread through invoke_from_event_loop).
    static ST: RefCell<Option<Rc<RefCell<State>>>> = const { RefCell::new(None) };
}

fn state() -> Option<Rc<RefCell<State>>> {
    ST.with(|s| s.borrow().clone())
}

fn to_slint(p: &DynamicImage) -> Image {
    let rgba = p.to_rgba8();
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height());
    Image::from_rgba8(buf)
}

fn labels(v: &[(String, String)]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(v.iter().map(|(_, l)| SharedString::from(l.as_str())).collect::<Vec<_>>()))
}

fn show_caps(w: &ScanWindow, c: &Caps) {
    w.set_sources(labels(&c.sources));
    // The source the scanner has chosen (the first, if it didn't say).
    w.set_source(c.source.as_ref().and_then(|v| c.sources.iter().position(|(s, _)| s == v)).unwrap_or(0) as i32);
    show_settings(w, c, None);
}

/// Colour and resolution from `c`; with `keep` (the colour's label and the
/// resolution chosen so far), each stays where `c` has it too.
fn show_settings(w: &ScanWindow, c: &Caps, keep: Option<(String, u32)>) {
    let (mode, dpi) = match &keep {
        Some((m, d)) => (Some(m.as_str()), Some(*d)),
        None => (None, None),
    };
    w.set_colours(labels(&c.modes));
    w.set_colour(mode.and_then(|m| c.modes.iter().position(|(_, l)| l == m)).unwrap_or(0) as i32);
    let res: Vec<SharedString> = c.resolutions.iter().map(|r| SharedString::from(format!("{r} dpi{}", match r { 150 => " (screen)", 300 => " (documents and photos)", 600 => " (fine detail)", _ => "" }))).collect();
    w.set_resolutions(ModelRc::new(VecModel::from(res)));
    w.set_resolution(resolution_index(&c.resolutions, dpi) as i32);
    show_papers(w, c);
    can_preview(w, c);
}

/// The paper sizes this source takes, the one kept chosen where it has it.
fn show_papers(w: &ScanWindow, c: &Caps) {
    let shown = papers_for(c.area);
    w.set_papers(ModelRc::new(VecModel::from(shown.iter().map(|&i| SharedString::from(PAPERS[i].1)).collect::<Vec<_>>())));
    w.set_paper(paper_index(&shown, &kept_paper(), transom_config::region::current().code) as i32);
}

/// The paper size chosen in the window (an index into PAPERS).
fn paper_chosen(w: &ScanWindow, c: &Caps) -> usize {
    papers_for(c.area).get(w.get_paper() as usize).copied().unwrap_or(PAPERS.len() - 1)
}

/// Which of `list` to choose: `kept` if it is there; otherwise the default
/// (300 dpi, or the next one up, or the highest).
pub fn resolution_index(list: &[u32], kept: Option<u32>) -> usize {
    kept.and_then(|d| list.iter().position(|r| *r == d))
        .or_else(|| list.iter().position(|r| *r == DEFAULT_DPI))
        .or_else(|| list.iter().position(|r| *r > DEFAULT_DPI))
        .unwrap_or(list.len().saturating_sub(1))
}

fn can_preview(w: &ScanWindow, c: &Caps) {
    let src = c.sources.get(w.get_source() as usize).map(|s| s.0.as_str()).unwrap_or("");
    w.set_feeder(is_feeder(src));
}

/// Looks for scanners (a few seconds: network scanners answer in that time).
fn look(w: &ScanWindow) {
    w.set_busy(true);
    w.set_status("Looking for scanners ...".into());
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let out = scanimage(&["-f".to_string(), "%d\t%v\t%m\t%t%n".to_string()]);
        let found = out.map(|o| parse_scanners(&String::from_utf8_lossy(&o.stdout))).map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || {
            let (Some(w), Some(st)) = (weak.upgrade(), state()) else { return };
            w.set_busy(false);
            match found {
                Err(e) => w.set_status(format!("Scanners can't be looked for: {SCANIMAGE}: {e}").into()),
                Ok(list) => {
                    w.set_scanners(ModelRc::new(VecModel::from(list.iter().map(|s| SharedString::from(s.label.as_str())).collect::<Vec<_>>())));
                    w.set_scanner(0);
                    let none = list.is_empty();
                    st.borrow_mut().scanners = list;
                    if none {
                        w.set_status("No scanners were found. A network scanner shows up once it is switched on and on the same network (discovery must be on); a USB scanner needs a SANE driver. Look again when it is ready.".into());
                        st.borrow_mut().caps = Caps::default();
                        show_caps(&w, &Caps::default());
                    } else {
                        choose(&w, &st, 0);
                    }
                }
            }
        });
    });
}

/// A scanner chosen: what it can do.
fn choose(w: &ScanWindow, st: &Rc<RefCell<State>>, i: usize) {
    let Some(s) = st.borrow().scanners.get(i).cloned() else { return };
    w.set_busy(true);
    w.set_status(format!("Asking {} what it can do ...", s.label).into());
    let weak = w.as_weak();
    let read = {
        let mut st = st.borrow_mut();
        st.reads += 1;
        st.reads
    };
    std::thread::spawn(move || {
        let out = scanimage(&["-d".to_string(), s.device.clone(), "-A".to_string()]);
        let _ = slint::invoke_from_event_loop(move || {
            let (Some(w), Some(st)) = (weak.upgrade(), state()) else { return };
            if st.borrow().reads != read {
                return;
            }
            w.set_busy(false);
            match out {
                Ok(o) if o.status.success() => {
                    let caps = parse_caps(&String::from_utf8_lossy(&o.stdout));
                    show_caps(&w, &caps);
                    let ready = !caps.modes.is_empty() && !caps.resolutions.is_empty();
                    st.borrow_mut().caps = caps;
                    w.set_status(if ready { "Ready. Put the page on the glass (face down) or the pages in the feeder.".into() } else { format!("{} doesn't offer colour or greyscale at the usual resolutions.", s.label).into() });
                }
                Ok(o) => w.set_status(format!("{} didn't answer: {}", s.label, String::from_utf8_lossy(&o.stderr).trim()).into()),
                Err(e) => w.set_status(format!("{SCANIMAGE}: {e}").into()),
            }
        });
    });
}

/// Another source chosen (the glass, the feeder): its choices are asked
/// for, as they can differ from the other source's, and the colour and
/// resolution chosen stay where it has them.
fn source_chosen(w: &ScanWindow, st: &Rc<RefCell<State>>) {
    let (scanner, source, label, keep) = {
        let s = st.borrow();
        let c = &s.caps;
        can_preview(w, c);
        let Some(scanner) = s.scanners.get(w.get_scanner() as usize).cloned() else { return };
        let Some((source, label)) = c.sources.get(w.get_source() as usize).cloned() else { return };
        let mode = c.modes.get(w.get_colour() as usize).map(|(_, l)| l.clone()).unwrap_or_default();
        let dpi = c.resolutions.get(w.get_resolution() as usize).copied().unwrap_or(DEFAULT_DPI);
        (scanner, source, label, (mode, dpi))
    };
    w.set_busy(true);
    w.set_status(format!("Asking {} what the {} can do ...", scanner.label, label.to_lowercase()).into());
    let read = {
        let mut st = st.borrow_mut();
        st.reads += 1;
        st.reads
    };
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let out = scanimage(&["-d".to_string(), scanner.device.clone(), "--source".to_string(), source.clone(), "-A".to_string()]);
        let _ = slint::invoke_from_event_loop(move || {
            let (Some(w), Some(st)) = (weak.upgrade(), state()) else { return };
            if st.borrow().reads != read {
                return;
            }
            w.set_busy(false);
            match out {
                Ok(o) if o.status.success() => {
                    let new = parse_caps(&String::from_utf8_lossy(&o.stdout));
                    if new.modes.is_empty() || new.resolutions.is_empty() {
                        w.set_status(format!("The {} doesn't offer colour or greyscale at the usual resolutions.", label.to_lowercase()).into());
                        return;
                    }
                    let mut s = st.borrow_mut();
                    // The sources stay as they were listed (and chosen).
                    s.caps.modes = new.modes;
                    s.caps.resolutions = new.resolutions;
                    s.caps.preview_dpi = new.preview_dpi;
                    s.caps.area = new.area;
                    show_settings(&w, &s.caps, Some(keep));
                    w.set_status("Ready. Put the page on the glass (face down) or the pages in the feeder.".into());
                }
                Ok(o) => w.set_status(format!("{} didn't answer: {}", scanner.label, String::from_utf8_lossy(&o.stderr).trim()).into()),
                Err(e) => w.set_status(format!("{SCANIMAGE}: {e}").into()),
            }
        });
    });
}

/// The settings chosen, as scanimage's options.
fn options(w: &ScanWindow, st: &State, dpi: Option<u32>) -> Option<(Vec<String>, u32, bool)> {
    let s = st.scanners.get(w.get_scanner() as usize)?;
    let c = &st.caps;
    let mut args = vec!["-d".to_string(), s.device.clone()];
    let mut feeder = false;
    if let Some((v, _)) = c.sources.get(w.get_source() as usize) {
        args.extend(["--source".into(), v.clone()]);
        feeder = is_feeder(v);
    }
    if let Some((v, _)) = c.modes.get(w.get_colour() as usize) {
        args.extend(["--mode".into(), v.clone()]);
    }
    let preview = dpi.is_some();
    let dpi = dpi.or_else(|| c.resolutions.get(w.get_resolution() as usize).copied())?;
    // (A preview shows the whole glass.)
    if !preview {
        args.extend(area_args(paper_chosen(w, c), c.area, feeder));
    }
    args.extend(["--resolution".into(), dpi.to_string(), "--format=png".into()]);
    Some((args, dpi, feeder))
}

fn work_dir() -> PathBuf {
    crate::fsview::home().join(".cache").join(format!("transom-scan-{}", std::process::id()))
}

enum Outcome {
    Preview(DynamicImage),
    Pages(Vec<(DynamicImage, u32)>),
}

/// Runs scanimage in the background; `pages` from the files it wrote.
fn run_scan(w: &ScanWindow, st: &Rc<RefCell<State>>, preview: bool) {
    let dpi_for = if preview { Some(st.borrow().caps.preview_dpi) } else { None };
    let Some((mut args, dpi, feeder)) = options(w, &st.borrow(), dpi_for) else {
        w.set_status("Choose a scanner first.".into());
        return;
    };
    let dir = work_dir();
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        w.set_message(format!("{}: {e}", dir.display()).into());
        return;
    }
    if feeder && !preview {
        args.push(format!("--batch={}/page-%03d.png", dir.display()));
    } else {
        args.extend(["-o".into(), format!("{}/page-001.png", dir.display())]);
    }
    w.set_busy(true);
    w.set_saved(false);
    w.set_status((if preview { "Previewing ..." } else if feeder { "Scanning page 1 ..." } else { "Scanning ..." }).into());
    log(&shown(&args));
    let child = match Command::new(SCANIMAGE).args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => {
            w.set_busy(false);
            w.set_status(format!("{SCANIMAGE}: {e}").into());
            return;
        }
    };
    let (slot, cancelled) = {
        let s = st.borrow();
        (s.child.clone(), s.cancelled.clone())
    };
    *cancelled.lock().unwrap() = false;
    let stderr = {
        let mut c = child;
        let e = c.stderr.take();
        *slot.lock().unwrap() = Some(c);
        e
    };
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let mut messages = Vec::new();
        if let Some(e) = stderr {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                if let Some(n) = line.strip_prefix("Scanning page ") {
                    let n = n.trim().to_string();
                    let weak = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = weak.upgrade() {
                            w.set_status(format!("Scanning page {n} ...").into());
                        }
                    });
                } else if !line.starts_with("Scanned page") && !line.starts_with("Batch terminated") && !line.trim().is_empty() {
                    messages.push(line);
                }
            }
        }
        let status = slot.lock().unwrap().take().and_then(|mut c| c.wait().ok());
        let was_cancelled = *cancelled.lock().unwrap();
        if let Some(st) = status.filter(|s| !s.success() && !was_cancelled) {
            log_failure(&st, &messages.join("\n"));
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "png")).collect()).unwrap_or_default();
        files.sort();
        let mut pages = Vec::new();
        let mut problem = None;
        for f in &files {
            match image::open(f) {
                Ok(i) => pages.push((i, dpi)),
                // A page cut short (cancelled, or the scanner stopped).
                Err(e) => problem = Some(format!("a page couldn't be read ({e})")),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        let result: Result<Outcome, String> = if was_cancelled {
            Err("Cancelled.".into())
        } else if pages.is_empty() {
            let why = messages.iter().rev().find(|m| m.contains("scanimage:")).or(messages.last()).cloned().unwrap_or_else(|| format!("scanimage ended with {}", status.map(|s| s.to_string()).unwrap_or_default()));
            let why = why.trim_start_matches("scanimage: ").to_string();
            Err(if why.contains("out of documents") || why.contains("Document feeder out") { "The feeder is empty: put the pages in it, face up, and scan again.".to_string() } else { format!("Nothing was scanned: {why}") })
        } else if preview {
            Ok(Outcome::Preview(pages.remove(0).0))
        } else {
            if let Some(p) = problem {
                messages.push(p);
            }
            Ok(Outcome::Pages(pages))
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_busy(false);
            match result {
                Err(e) => w.set_status(e.into()),
                Ok(Outcome::Preview(img)) => {
                    w.set_picture(to_slint(&img));
                    w.set_has_picture(true);
                    w.set_status("Preview from the glass. Scan when it looks right.".into());
                }
                Ok(Outcome::Pages(pages)) => {
                    if let Some(st) = state() {
                        save(&w, &st, pages);
                    }
                }
            }
        });
    });
}

/// Saves what was scanned, as chosen.
fn save(w: &ScanWindow, st: &Rc<RefCell<State>>, pages: Vec<(DynamicImage, u32)>) {
    if let Some((first, _)) = pages.first() {
        w.set_picture(to_slint(first));
        w.set_has_picture(true);
    }
    let (_, ext) = FORMATS[(w.get_format() as usize).min(FORMATS.len() - 1)];
    let folder = crate::fsview::home().join(FOLDERS[(w.get_folder() as usize).min(1)]);
    let name = clean_name(&w.get_file_name());
    let written: Result<Vec<PathBuf>, String> = (|| {
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        if ext == "pdf" {
            let path = free_path(&folder, &name, ext);
            let pdf = write_pdf(&pages, 85)?;
            write_file(&path, &pdf)?;
            return Ok(vec![path]);
        }
        let mut v = Vec::new();
        for (i, (img, _)) in pages.iter().enumerate() {
            let n = if pages.len() > 1 { format!("{name} - page {}", i + 1) } else { name.clone() };
            let path = free_path(&folder, &n, ext);
            let mut bytes = Vec::new();
            if ext == "jpg" {
                bytes = jpeg(img, 90)?;
            } else {
                img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).map_err(|e| e.to_string())?;
            }
            write_file(&path, &bytes)?;
            v.push(path);
        }
        Ok(v)
    })();
    match written {
        Ok(paths) => {
            let shown = paths.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let what = match (ext, pages.len(), paths.len()) {
                ("pdf", 1, _) => "1 page".to_string(),
                ("pdf", n, _) => format!("{n} pages"),
                (_, _, 1) => "1 picture".to_string(),
                (_, _, n) => format!("{n} pictures, one per page"),
            };
            w.set_status(format!("Saved “{shown}” in {} ({what}).", FOLDERS[(w.get_folder() as usize).min(1)]).into());
            w.set_saved(true);
            let mut s = st.borrow_mut();
            s.saved = paths.into_iter().next();
            s.work = folder;
            w.set_file_name(default_name(std::time::SystemTime::now()).into());
        }
        Err(e) => w.set_message(format!("The scan couldn't be saved: {e}").into()),
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn run(_args: Vec<String>) -> Result<(), String> {
    let w = ScanWindow::new().map_err(|e| e.to_string())?;
    let st = Rc::new(RefCell::new(State { scanners: Vec::new(), caps: Caps::default(), child: Arc::new(Mutex::new(None)), cancelled: Arc::new(Mutex::new(false)), saved: None, work: crate::fsview::home().join("Documents"), reads: 0 }));
    ST.with(|s| *s.borrow_mut() = Some(st.clone()));
    w.set_formats(ModelRc::new(VecModel::from(FORMATS.iter().map(|(l, _)| SharedString::from(*l)).collect::<Vec<_>>())));
    w.set_folders(ModelRc::new(VecModel::from(FOLDERS.iter().map(|f| SharedString::from(*f)).collect::<Vec<_>>())));
    w.set_file_name(default_name(std::time::SystemTime::now()).into());
    w.on_look_again({
        let ww = w.as_weak();
        move || look(&ww.unwrap())
    });
    w.on_scanner_chosen({
        let (ww, st) = (w.as_weak(), st.clone());
        move |i| choose(&ww.unwrap(), &st, i as usize)
    });
    w.on_source_chosen({
        let (ww, st) = (w.as_weak(), st.clone());
        move |_| source_chosen(&ww.unwrap(), &st)
    });
    // The size chosen is kept for next time.
    w.on_paper_chosen({
        let (ww, st) = (w.as_weak(), st.clone());
        move |_| keep_paper(PAPERS[paper_chosen(&ww.unwrap(), &st.borrow().caps)].0)
    });
    // A PDF goes to Documents, a picture to Pictures (until chosen otherwise).
    w.on_format_chosen({
        let ww = w.as_weak();
        move |i| ww.unwrap().set_folder(if i == 0 { 0 } else { 1 })
    });
    w.on_preview({
        let (ww, st) = (w.as_weak(), st.clone());
        move || run_scan(&ww.unwrap(), &st, true)
    });
    w.on_scan({
        let (ww, st) = (w.as_weak(), st.clone());
        move || run_scan(&ww.unwrap(), &st, false)
    });
    w.on_cancel({
        let st = st.clone();
        move || {
            let s = st.borrow();
            *s.cancelled.lock().unwrap() = true;
            if let Some(c) = s.child.lock().unwrap().as_ref() {
                // scanimage stops the scanner cleanly on SIGINT.
                unsafe { libc::kill(c.id() as i32, libc::SIGINT) };
            }
        }
    });
    w.on_open_saved({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            if let Some(p) = st.borrow().saved.clone() {
                if let Err(e) = crate::open::open(&p) {
                    ww.unwrap().set_message(e.into());
                }
            }
        }
    });
    w.on_show_saved({
        let st = st.clone();
        move || {
            let f = st.borrow().work.to_string_lossy().into_owned();
            let _ = transom_ui::spawn("transom-explorer", &[&f]);
        }
    });
    w.on_dismiss({
        let ww = w.as_weak();
        move || ww.unwrap().set_message(SharedString::new())
    });
    look(&w);
    let r = w.run().map_err(|e| e.to_string());
    // A scan still running is stopped with the window.
    if let Some(mut c) = st.borrow().child.lock().unwrap().take() {
        unsafe { libc::kill(c.id() as i32, libc::SIGINT) };
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(work_dir());
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanners_listed() {
        let t = "airscan:e0:Canon TS9500 series\tESCL\tCanon TS9500 series\teSCL network scanner\ntest:0\tNoname\tfrontend-tester\tvirtual device\nplustek:libusb:001:004\tCanon\tCanoScan LiDE 25\tflatbed scanner\nairscan:e0:Canon TS9500 series\tESCL\tCanon TS9500 series\teSCL network scanner\n";
        let s = parse_scanners(t);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].label, "Canon TS9500 series (network)");
        assert_eq!(s[1].label, "Noname frontend-tester (SANE's test scanner)");
        assert_eq!(s[2].label, "Canon CanoScan LiDE 25 (USB)");
    }

    #[test]
    fn options_read() {
        // sane-airscan's, and SANE's test backend's.
        let a = "All options specific to device `airscan:e0:X':\n  Standard:\n    --resolution 75|100|150|200|300|600|1200dpi [300]\n        Sets the resolution of the scanned image.\n    --mode Color|Gray [Color]\n        Selects the scan mode\n    --source Flatbed|ADF [Flatbed]\n";
        let c = parse_caps(a);
        assert_eq!(c.sources, vec![("Flatbed".to_string(), "Glass".to_string()), ("ADF".to_string(), "Document feeder".to_string())]);
        assert_eq!(c.modes, vec![("Color".to_string(), "Colour".to_string()), ("Gray".to_string(), "Greyscale".to_string())]);
        assert_eq!(c.resolutions, vec![100, 150, 200, 300, 600]);
        assert_eq!(c.preview_dpi, 75);
        let t = "    --mode Gray|Color [Gray]\n    --depth 1|8|16 [8]\n    --source Flatbed|Automatic Document Feeder [Flatbed]\n    --resolution 1..1200dpi (in steps of 1) [50]\n    --hand-scanner[=(yes|no)] [no]\n";
        let c = parse_caps(t);
        assert_eq!(c.sources[1].1, "Document feeder");
        assert_eq!(c.modes[0].1, "Greyscale");
        assert_eq!(c.resolutions, vec![100, 150, 200, 300, 600]);
        assert_eq!(c.preview_dpi, 75);
        assert!(parse_caps("    --source Flatbed|ADF Duplex [inactive]\n").sources.is_empty());
        assert_eq!(source_label("ADF Duplex"), "Document feeder, both sides");
        // The source the choices were read for.
        assert_eq!(parse_caps(a).source.as_deref(), Some("Flatbed"));
        assert_eq!(parse_caps("    --source Flatbed|ADF [ADF]\n").source.as_deref(), Some("ADF"));
        assert_eq!(parse_caps("    --resolution 75|300dpi [300]\n").source, None);
    }

    #[test]
    fn source_switch_keeps_choices() {
        // A feeder offering less than the glass (the Canon's eSCL feeder
        // stops at 600, the mock's at 300).
        let feeder = [150, 300];
        assert_eq!(resolution_index(&feeder, Some(300)), 1);
        assert_eq!(resolution_index(&feeder, Some(200)), 1, "200 isn't there: the default");
        assert_eq!(resolution_index(&[100, 150, 200], Some(600)), 2, "no 300 or more: the highest");
        assert_eq!(resolution_index(&[100, 150, 200, 300, 600], None), 3);
        assert_eq!(resolution_index(&[], Some(300)), 0);
    }

    #[test]
    fn logged_commands() {
        let a: Vec<String> = ["-d", "airscan:e0:Canon TS9500 series", "--source", "ADF", "-A"].iter().map(|s| s.to_string()).collect();
        assert_eq!(shown(&a), "/usr/bin/scanimage -d 'airscan:e0:Canon TS9500 series' --source ADF -A");
        assert_eq!(shown(&["it's".to_string()]), "/usr/bin/scanimage 'it'\\''s'");
        assert!(not_found_yet("scanimage: open of device airscan:e0:X failed: Invalid argument\n"));
        assert!(!not_found_yet("scanimage: sane_start: Invalid argument\n"));
    }

    /// The colour channels a JPEG holds (its frame header's count).
    fn jpeg_channels(j: &[u8]) -> u8 {
        let at = j.windows(2).position(|m| m[0] == 0xFF && (0xC0..=0xC2).contains(&m[1])).expect("a frame header");
        j[at + 9]
    }

    #[test]
    fn grey_jpegs_are_grey() {
        let grey = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(30, 20, image::Luma([90])));
        let red = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(30, 20, image::Rgb([200, 30, 30])));
        assert_eq!(jpeg_channels(&jpeg(&grey, 85).unwrap()), 1);
        assert_eq!(jpeg_channels(&jpeg(&red, 85).unwrap()), 3);
        // Each picture in a PDF holds the channels its colour space says.
        let pdf = write_pdf(&[(red, 10), (grey.clone(), 10), (grey, 10)], 85).unwrap();
        let mut rest = &pdf[..];
        let mut seen = Vec::new();
        while let Some(at) = rest.windows(12).position(|w| w == b"/ColorSpace ") {
            rest = &rest[at + 12..];
            let space = String::from_utf8_lossy(&rest[..rest.iter().position(|b| *b == b' ').unwrap()]).into_owned();
            let start = rest.windows(7).position(|w| w == b"stream\n").unwrap() + 7;
            rest = &rest[start..];
            seen.push((space, jpeg_channels(rest)));
        }
        assert_eq!(seen, [("/DeviceRGB".to_string(), 3), ("/DeviceGray".to_string(), 1), ("/DeviceGray".to_string(), 1)]);
    }

    #[test]
    fn paper_sizes() {
        // The Canon's feeder (Legal-long) and glass (A4-long), as sane-airscan tells them.
        let feeder = parse_caps("    -l 0..215.9mm (in steps of 0.0999985) [0]\n    -t 0..355.6mm (in steps of 0.0999985) [0]\n    -x 0..215.9mm (in steps of 0.0999985) [215.9]\n    -y 0..355.6mm (in steps of 0.0999985) [355.6]\n    --resolution 75|150|300|600dpi [300]\n");
        assert_eq!(feeder.area, Some((215.9, 355.6)));
        let glass = parse_caps("    -x 0..216.069mm [216.069]\n    -y 0..297.011mm [297.011]\n");
        let names = |v: Vec<usize>| v.into_iter().map(|i| PAPERS[i].0).collect::<Vec<_>>();
        assert_eq!(names(papers_for(feeder.area)), ["a4", "letter", "legal", "foolscap", "a5", "whole"]);
        assert_eq!(names(papers_for(glass.area)), ["a4", "letter", "a5", "whole"]);
        assert_eq!(names(papers_for(None)), ["whole"], "a scanner that tells no area: only its own");
        // First A4, Letter in North America; a size the source lacks falls back.
        let shown = papers_for(glass.area);
        assert_eq!(PAPERS[shown[paper_index(&shown, "legal", "AU")]].0, "a4");
        assert_eq!(PAPERS[shown[paper_index(&shown, "legal", "US")]].0, "letter");
        assert_eq!(PAPERS[shown[paper_index(&shown, "a5", "US")]].0, "a5");
        assert_eq!(paper_index(&[5], "a4", "AU"), 0, "only the whole area");
        // The area: the glass's corner; centred across a feeder.
        assert_eq!(area_args(0, glass.area, false), ["-l", "0.0", "-t", "0", "-x", "210.0", "-y", "297.0"]);
        assert_eq!(area_args(0, feeder.area, true), ["-l", "2.9", "-t", "0", "-x", "210.0", "-y", "297.0"]);
        assert!(area_args(5, feeder.area, true).is_empty(), "the whole area: no options");
        assert!(area_args(0, None, false).is_empty());
    }

    #[test]
    fn names_and_pdf() {
        assert_eq!(clean_name(" ../a/b "), "-a-b");
        assert!(clean_name("").starts_with("Scan "));
        let red = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(85, 110, image::Rgb([200, 30, 30])));
        let grey = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(85, 110, image::Luma([90])));
        let pdf = write_pdf(&[(red, 10), (grey, 10)], 85).unwrap();
        let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        for want in [&b"/Count 2"[..], b"/DeviceGray", b"/DeviceRGB", b"/MediaBox [0 0 612.00 792.00]"] {
            // (85 pixels at 10 dpi: 8.5 inches, 612 points.)
            assert!(find(&pdf, want).is_some(), "{}", String::from_utf8_lossy(want));
        }
        // The table of contents points at each object.
        let sx = find(&pdf, b"startxref\n").unwrap();
        let tail = String::from_utf8_lossy(&pdf[sx + 10..]).into_owned();
        let at: usize = tail.lines().next().unwrap().parse().unwrap();
        assert!(pdf[at..].starts_with(b"xref\n0 10\n"));
        let table = String::from_utf8_lossy(&pdf[at..]).into_owned();
        for (i, l) in table.lines().skip(3).take(9).enumerate() {
            let off: usize = l[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()), "object {}", i + 1);
        }
    }
}
