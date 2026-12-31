//! Bottles: each Windows program in its own folder, `C:\Programs\<app>`
//! (`/apps/<app>`), with its `app.ini` and Wine prefix (design 5.1,
//! docs/bottles.md). A bottle is installed once for every account; whoever
//! runs it gets their own copy-on-write layer over it, in
//! `C:\Users\<name>\AppData\Bottles\<app>`.
//!
//! ```ini
//! [app]
//! name = Privateer
//! exe = C:\Programs\Privateer\Privateer.exe
//! arguments =
//! folder =                ; working folder; the exe's own folder if empty
//! game = no               ; yes: Game Mode is on while it runs
//!
//! [graphics]
//! direct3d = auto         ; auto, dxvk (Vulkan) or wine (OpenGL)
//! gpu = auto              ; auto, discrete or integrated
//! upscale = none          ; none, fsr or nis: drawn at `render`, scaled up by gamescope
//! render = 1280x720
//!
//! [permissions]
//! folders = desktop, documents, downloads, music, pictures, videos
//! drives = yes            ; D:, E: ... (USB sticks, other disks)
//! network = yes
//! controllers = yes
//! webcam = no
//! ```

use crate::only_keys;
use std::fs;
use std::path::{Path, PathBuf};
use transom_ini::{Document, Entry, Error, Section};

/// Where bottles are installed (`C:\Programs`).
pub const APPS: &str = "/apps";
/// The Wine prefix inside a bottle folder.
pub const PREFIX: &str = ".wine";
pub const APP_INI: &str = "app.ini";
/// The program's icon, taken from its exe when it is installed.
pub const ICON: &str = ".icon.png";
/// The folder of the desktop shell's socket for links from programs in
/// bottles, in the person's runtime folder (`$XDG_RUNTIME_DIR`); bottles see
/// it at the same place, read-only. A line with one web address sent to the
/// socket opens it in the web browser. (A folder, so a shell started again
/// is reached by bottles already running.)
pub const LINKS_DIR: &str = "transom-links";
/// Programs found before `/usr/bin` in a bottle (`xdg-open`, which Wine's
/// winebrowser runs for a program's web links).
pub const BIN: &str = "/usr/lib/transom/bottle-bin";

/// The links socket's path for a runtime folder.
pub fn links_socket(runtime: &Path) -> PathBuf {
    runtime.join(LINKS_DIR).join("socket")
}

/// Whether a bottled program may have this address opened outside its
/// bottle: an http or https address, short, with no spaces or control
/// characters (nothing that could be taken for a switch or a file).
pub fn link_allowed(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")) && url.len() > 8 && url.len() <= 8192 && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direct3d {
    /// DXVK when there is a Vulkan GPU, otherwise Wine's own (OpenGL).
    Auto,
    Dxvk,
    Wine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gpu {
    Auto,
    Discrete,
    Integrated,
}

/// Running a game inside gamescope at a lower resolution, scaled up to the
/// screen (design 7: upscaling for old GPUs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Upscale {
    None,
    /// AMD FidelityFX Super Resolution.
    Fsr,
    /// NVIDIA Image Scaling.
    Nis,
}

impl App {
    /// The command line that runs `argv` (wine and the program) inside
    /// gamescope when the app upscales, full screen, drawn at `render`.
    pub fn with_upscale(&self, argv: Vec<String>) -> Vec<String> {
        let filter = match self.upscale {
            Upscale::None => return argv,
            Upscale::Fsr => "fsr",
            Upscale::Nis => "nis",
        };
        let (w, h) = self.render;
        let mut v: Vec<String> = ["/usr/bin/gamescope", "-w", &w.to_string(), "-h", &h.to_string(), "-f", "-F", filter, "--"].iter().map(|s| s.to_string()).collect();
        v.extend(argv);
        v
    }
}

/// The person's folders a program may see. `Home` is the whole of
/// `C:\Users\<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Folder {
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
    Home,
}

impl Folder {
    pub const STANDARD: [Folder; 6] = [Folder::Desktop, Folder::Documents, Folder::Downloads, Folder::Music, Folder::Pictures, Folder::Videos];

    pub fn word(self) -> &'static str {
        match self {
            Folder::Desktop => "desktop",
            Folder::Documents => "documents",
            Folder::Downloads => "downloads",
            Folder::Music => "music",
            Folder::Pictures => "pictures",
            Folder::Videos => "videos",
            Folder::Home => "home",
        }
    }

    /// The folder's name in the home folder (Transom's names are Windows').
    pub fn dir(self) -> &'static str {
        match self {
            Folder::Desktop => "Desktop",
            Folder::Documents => "Documents",
            Folder::Downloads => "Downloads",
            Folder::Music => "Music",
            Folder::Pictures => "Pictures",
            Folder::Videos => "Videos",
            Folder::Home => "",
        }
    }

    fn parse(s: &str) -> Option<Folder> {
        [Folder::Home].iter().chain(Folder::STANDARD.iter()).copied().find(|f| f.word() == s)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Permissions {
    pub folders: Vec<Folder>,
    pub drives: bool,
    pub network: bool,
    pub controllers: bool,
    pub webcam: bool,
}

impl Default for Permissions {
    /// What a newly installed program may use: the standard folders, other
    /// drives, the network and game controllers, as on Windows; not the
    /// webcam.
    fn default() -> Permissions {
        Permissions { folders: Folder::STANDARD.to_vec(), drives: true, network: true, controllers: true, webcam: false }
    }
}

impl Permissions {
    /// What a program may use, in words, for the prompt that approves its
    /// install: "each person's Desktop and Documents folders, other drives,
    /// the network and game controllers".
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if self.folders.contains(&Folder::Home) {
            parts.push("each person's whole home folder".to_string());
        } else if !self.folders.is_empty() {
            let names: Vec<&str> = self.folders.iter().map(|f| f.dir()).collect();
            parts.push(format!("each person's {} folder{}", and_list(&names), if names.len() > 1 { "s" } else { "" }));
        }
        for (on, what) in [(self.drives, "other drives"), (self.network, "the network"), (self.controllers, "game controllers"), (self.webcam, "the webcam")] {
            if on {
                parts.push(what.to_string());
            }
        }
        if parts.is_empty() {
            return "nothing outside its own folder".to_string();
        }
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        and_list(&parts)
    }
}

/// "a", "a and b", "a, b and c".
fn and_list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    /// The folder name in /apps.
    pub id: String,
    pub name: String,
    /// A Windows path (`C:\Programs\<app>\Game.exe`).
    pub exe: String,
    pub arguments: String,
    pub folder: Option<String>,
    /// A game: Game Mode is on while it runs (`game = yes`).
    pub game: bool,
    pub direct3d: Direct3d,
    pub gpu: Gpu,
    /// gamescope's upscaling, and the size the game draws at.
    pub upscale: Upscale,
    pub render: (u32, u32),
    pub permissions: Permissions,
    /// What the first-run check found when it was installed, and whether
    /// it runs in trial mode (docs/security.md).
    pub trust: Trust,
}

/// How an installed program runs after the first-run check
/// (docs/security.md, "Trial mode").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustMode {
    /// Its permissions as given (validly signed, or installed before R12).
    Normal,
    /// Only its own folder (not validly signed).
    Trial,
    /// An administrator trusted it: its permissions as given, whatever its
    /// files' signatures say later.
    Trusted,
}

/// `[trust]` in app.ini.
#[derive(Debug, Clone, PartialEq)]
pub struct Trust {
    pub mode: TrustMode,
    /// What the check found: signed, unsigned or invalid (empty: never
    /// checked, installed before R12).
    pub check: String,
    /// The check in words ("signed by ...").
    pub detail: String,
}

impl Default for Trust {
    fn default() -> Trust {
        Trust { mode: TrustMode::Normal, check: String::new(), detail: String::new() }
    }
}

impl TrustMode {
    pub fn word(self) -> &'static str {
        match self {
            TrustMode::Normal => "normal",
            TrustMode::Trial => "trial",
            TrustMode::Trusted => "trusted",
        }
    }
}

impl Permissions {
    /// What a program in trial mode may use: nothing outside its own
    /// folder, and the network if `[security] trial_network` says so.
    pub fn trial(network: bool) -> Permissions {
        Permissions { folders: Vec::new(), drives: false, network, controllers: false, webcam: false }
    }
}

/// A bottle's folder name: letters, digits, spaces and `-_.()`, as a
/// Windows folder name, but never `.` or `..` or a leading dot.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('.')
        && !id.starts_with(' ')
        && !id.ends_with(' ')
        && id.chars().all(|c| c.is_alphanumeric() || " -_.()+&'".contains(c))
}

/// A folder name for a program called `name`.
pub fn id_for(name: &str) -> String {
    let s: String = name.chars().filter(|c| c.is_alphanumeric() || " -_.()+&'".contains(*c)).collect();
    let s = s.trim().trim_start_matches('.').trim().to_string();
    let s: String = s.chars().take(64).collect();
    if s.is_empty() { "Program".into() } else { s.trim_end().to_string() }
}

/// Installers say what made them; programs rarely contain these.
const INSTALLER_MARKS: &[&[u8]] = &[b"Inno Setup", b"Nullsoft.NSIS", b"NullsoftInst", b"InstallShield", b"WiX Toolset", b"Setup Factory", b"InstallAware", b"7zS.sfx", b"Wise Installation"];

/// Whether a Windows program is an installer (setup.exe, a Windows Installer
/// package): by its name, or by what made it.
pub fn is_installer(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if name.ends_with(".msi") || ["setup", "install", "installer"].iter().any(|w| name.contains(w)) {
        return true;
    }
    let Ok(data) = fs::read(path) else { return false };
    let head = &data[..data.len().min(8 << 20)];
    INSTALLER_MARKS.iter().any(|m| head.windows(m.len()).any(|w| w == *m))
}

/// A program run without installing it: its bottle's name, from its own
/// and its full path (two copies in different folders are two programs).
pub fn portable_id(file: &Path) -> String {
    let stem = file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // FNV-1a of the full path: stable across versions of Transom.
    let mut h: u32 = 0x811c9dc5;
    for b in file.to_string_lossy().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    format!("{}-p{h:08x}", id_for(&stem))
}

/// Whether a program of this person's runs in trial mode: run without
/// installing (its portable.ini) or installed (its app.ini) (docs/security.md).
pub fn in_trial(home: &Path, file: &Path) -> bool {
    if let Some(id) = owning(file) {
        return App::load(&id).is_ok_and(|a| a.trust.mode == TrustMode::Trial);
    }
    let ini = portable_dir(home).join(portable_id(file)).join("portable.ini");
    std::fs::read_to_string(ini).is_ok_and(|t| t.lines().any(|l| l.split_once('=').is_some_and(|(k, v)| k.trim() == "mode" && v.trim() == "trial")))
}

/// Where a person's programs run without installing keep their bottles
/// (docs/bottles.md, Running a program without installing it): one each,
/// a layer over a shared base made once.
pub fn portable_dir(home: &Path) -> PathBuf {
    home.join("AppData").join("Bottles").join("Portable")
}

/// The shared base of those bottles: a fresh Wine prefix.
pub fn portable_base(home: &Path) -> PathBuf {
    portable_dir(home).join(".base")
}

/// Whether the shared base has been made (the first program run without
/// installing makes it, in about a minute).
pub fn portable_ready(home: &Path) -> bool {
    portable_base(home).join(PREFIX).join("drive_c").is_dir()
}

pub fn dir(id: &str) -> PathBuf {
    Path::new(APPS).join(id)
}

/// A person's layer over a bottle.
pub fn layer(home: &Path, id: &str) -> PathBuf {
    home.join("AppData").join("Bottles").join(id)
}

fn yes_no(s: &Section, key: &str, default: bool) -> Result<bool, Error> {
    s.get(key).map_or(Ok(default), Entry::as_bool)
}

impl App {
    pub fn parse(doc: &Document, id: &str) -> Result<App, Error> {
        let empty = Section::empty();
        let app = doc.section("app").unwrap_or(&empty);
        only_keys(app, &["name", "exe", "arguments", "folder", "game"])?;
        let g = doc.section("graphics").unwrap_or(&empty);
        only_keys(g, &["direct3d", "gpu", "upscale", "render"])?;
        let p = doc.section("permissions").unwrap_or(&empty);
        only_keys(p, &["folders", "drives", "network", "controllers", "webcam"])?;
        let t = doc.section("trust").unwrap_or(&empty);
        only_keys(t, &["mode", "check", "detail"])?;
        for s in doc.sections() {
            if !["app", "graphics", "permissions", "trust"].contains(&s.name.to_ascii_lowercase().as_str()) {
                return Err(s.error(format!("app.ini has no section [{}] (known: app, graphics, permissions, trust)", s.name)));
            }
        }
        let trust = Trust {
            mode: match t.value("mode").map(|v| v.trim().to_ascii_lowercase()) {
                None => TrustMode::Normal,
                Some(v) => match v.as_str() {
                    "normal" | "" => TrustMode::Normal,
                    "trial" => TrustMode::Trial,
                    "trusted" => TrustMode::Trusted,
                    _ => return Err(t.get("mode").unwrap().error("mode must be normal, trial or trusted")),
                },
            },
            check: t.value("check").unwrap_or("").trim().to_string(),
            detail: t.value("detail").unwrap_or("").trim().to_string(),
        };
        let exe = app.require("exe")?;
        if !is_windows_path(&exe.value) {
            return Err(exe.error("exe must be a Windows path, like C:\\Programs\\Game\\Game.exe"));
        }
        let direct3d = match g.get("direct3d") {
            None => Direct3d::Auto,
            Some(e) => match e.value.trim().to_ascii_lowercase().as_str() {
                "auto" => Direct3d::Auto,
                "dxvk" => Direct3d::Dxvk,
                "wine" => Direct3d::Wine,
                _ => return Err(e.error("direct3d must be auto, dxvk or wine")),
            },
        };
        let gpu = match g.get("gpu") {
            None => Gpu::Auto,
            Some(e) => match e.value.trim().to_ascii_lowercase().as_str() {
                "auto" => Gpu::Auto,
                "discrete" => Gpu::Discrete,
                "integrated" => Gpu::Integrated,
                _ => return Err(e.error("gpu must be auto, discrete or integrated")),
            },
        };
        let upscale = match g.get("upscale") {
            None => Upscale::None,
            Some(e) => match e.value.trim().to_ascii_lowercase().as_str() {
                "none" | "no" => Upscale::None,
                "fsr" => Upscale::Fsr,
                "nis" => Upscale::Nis,
                _ => return Err(e.error("upscale must be none, fsr or nis")),
            },
        };
        let render = match g.get("render") {
            None => (1280, 720),
            Some(e) => {
                let v = e.value.trim().to_ascii_lowercase();
                let parsed = v.split_once('x').and_then(|(w, h)| Some((w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?)));
                match parsed {
                    Some((w, h)) if (320..=7680).contains(&w) && (200..=4320).contains(&h) => (w, h),
                    _ => return Err(e.error("render must be a size like 1280x720")),
                }
            }
        };
        let mut folders = Vec::new();
        match p.get("folders") {
            None => folders = Folder::STANDARD.to_vec(),
            Some(e) => {
                for w in e.as_list() {
                    let w = w.to_ascii_lowercase();
                    if w == "none" {
                        continue;
                    }
                    match Folder::parse(&w) {
                        Some(f) if !folders.contains(&f) => folders.push(f),
                        Some(_) => {}
                        None => return Err(e.error(format!("'{w}' isn't a folder a program can be given (home, desktop, documents, downloads, music, pictures, videos, or none)"))),
                    }
                }
            }
        }
        folders.sort();
        let d = Permissions::default();
        Ok(App {
            id: id.to_string(),
            name: app.value("name").map(str::trim).filter(|n| !n.is_empty()).unwrap_or(id).to_string(),
            exe: exe.value.trim().to_string(),
            arguments: app.value("arguments").unwrap_or("").trim().to_string(),
            folder: app.value("folder").map(str::trim).filter(|f| !f.is_empty()).map(String::from),
            game: yes_no(app, "game", false)?,
            direct3d,
            gpu,
            upscale,
            render,
            permissions: Permissions {
                folders,
                drives: yes_no(p, "drives", d.drives)?,
                network: yes_no(p, "network", d.network)?,
                controllers: yes_no(p, "controllers", d.controllers)?,
                webcam: yes_no(p, "webcam", d.webcam)?,
            },
            trust,
        })
    }

    pub fn load(id: &str) -> Result<App, Error> {
        let path = dir(id).join(APP_INI);
        let doc = Document::load(&path)?;
        App::parse(&doc, id)
    }

    /// app.ini's text.
    pub fn to_ini(&self) -> String {
        let yn = |b: bool| if b { "yes" } else { "no" };
        let d3d = match self.direct3d {
            Direct3d::Auto => "auto",
            Direct3d::Dxvk => "dxvk",
            Direct3d::Wine => "wine",
        };
        let gpu = match self.gpu {
            Gpu::Auto => "auto",
            Gpu::Discrete => "discrete",
            Gpu::Integrated => "integrated",
        };
        let folders = if self.permissions.folders.is_empty() { "none".to_string() } else { self.permissions.folders.iter().map(|f| f.word()).collect::<Vec<_>>().join(", ") };
        format!(
            "; {name}, a Windows program in a bottle (C:\\Programs\\{id}).\n\
             ; Written by transom-bottle; see docs/bottles.md. Changing it needs an\n\
             ; administrator: transom admin bottle set {id} SECTION KEY VALUE\n\
             \n[app]\nname = {name}\nexe = {exe}\narguments = {args}\n\
             ; The working folder; the exe's own folder when empty.\nfolder = {folder}\n\
             ; yes: a game, and Game Mode is on while it runs.\ngame = {game}\n\
             \n[graphics]\n; auto (DXVK on a Vulkan GPU, otherwise Wine's own), dxvk or wine\ndirect3d = {d3d}\n\
             ; auto, discrete or integrated (laptops with two GPUs)\ngpu = {gpu}\n\
             ; none, fsr or nis: the game draws at render and gamescope scales it\n; up to the screen (for old GPUs)\nupscale = {upscale}\nrender = {rw}x{rh}\n\
             \n[permissions]\n; Your folders it may see: desktop, documents, downloads, music, pictures,\n; videos, home (all of them), or none.\nfolders = {folders}\n\
             ; Other drives (D:, E: ...).\ndrives = {drives}\nnetwork = {network}\ncontrollers = {controllers}\nwebcam = {webcam}\n",
            name = self.name,
            id = self.id,
            exe = self.exe,
            args = self.arguments,
            folder = self.folder.as_deref().unwrap_or(""),
            game = yn(self.game),
            upscale = match self.upscale {
                Upscale::None => "none",
                Upscale::Fsr => "fsr",
                Upscale::Nis => "nis",
            },
            rw = self.render.0,
            rh = self.render.1,
            drives = yn(self.permissions.drives),
            network = yn(self.permissions.network),
            controllers = yn(self.permissions.controllers),
            webcam = yn(self.permissions.webcam),
        ) + &format!(
            "\n[trust]\n; What the first-run check found when it was installed (docs/security.md):\n\
             ; signed, unsigned or invalid. mode: normal, trial (only its own folder)\n\
             ; or trusted (an administrator trusted it).\nmode = {}\ncheck = {}\ndetail = {}\n",
            self.trust.mode.word(),
            self.trust.check,
            self.trust.detail.replace(['\n', '\r'], " ")
        )
    }
}

/// `C:\...` or `D:\...`.
pub fn is_windows_path(p: &str) -> bool {
    let b = p.trim().as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

/// Every installed bottle, by name, with the error for any whose app.ini is
/// broken.
pub fn list() -> Vec<Result<App, (String, Error)>> {
    let Ok(rd) = std::fs::read_dir(APPS) else { return Vec::new() };
    let mut ids: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().join(APP_INI).is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|id| valid_id(id))
        .collect();
    ids.sort_by_key(|i| i.to_lowercase());
    ids.into_iter().map(|id| App::load(&id).map_err(|e| (id, e))).collect()
}

/// The bottle a file belongs to, from its path (`/apps/<id>/...`).
pub fn owning(path: &Path) -> Option<String> {
    let rest = path.strip_prefix(APPS).ok()?;
    let id = rest.components().next()?.as_os_str().to_string_lossy().into_owned();
    (valid_id(&id) && dir(&id).join(APP_INI).is_file()).then_some(id)
}

/// Whether an exe is a windowed program (PE subsystem 2, Windows GUI),
/// not a console one (3) or something else: read from its header.
pub fn is_windowed_exe(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = fs::File::open(path) else { return false };
    let mut dos = [0u8; 64];
    if f.read_exact(&mut dos).is_err() || &dos[..2] != b"MZ" {
        return false;
    }
    let pe = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]) as u64;
    let mut head = [0u8; 24 + 70];
    if f.seek(SeekFrom::Start(pe)).is_err() || f.read_exact(&mut head).is_err() || &head[..4] != b"PE\0\0" {
        return false;
    }
    // The optional header follows the 20-byte file header; its subsystem
    // field is at offset 68 in both PE32 and PE32+.
    u16::from_le_bytes([head[24 + 68], head[24 + 69]]) == 2
}

/// The other windowed programs at the top of a bottle's folder, besides
/// its main one (Quill's folder also has qupid.exe): each gets a start-menu
/// entry of its own. Console programs and uninstallers don't.
pub fn other_programs(id: &str, main_exe: &str) -> Vec<String> {
    let main = main_exe.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
    let Ok(rd) = fs::read_dir(dir(id)) else { return Vec::new() };
    let mut v: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_ascii_lowercase() != main && !n.to_ascii_lowercase().starts_with("unins"))
        .filter(|n| is_windowed_exe(&dir(id).join(n)))
        .collect();
    v.sort_by_key(|n| n.to_ascii_lowercase());
    v
}

/// One action a Windows program registered for a file type (its registry's
/// `shell\VERB`): "open" (Run), "edit" (Edit with qupid) ...
#[derive(Debug, Clone, PartialEq)]
pub struct Verb {
    pub key: String,
    /// The menu text, without its `&` access key.
    pub label: String,
    /// The command line, `"C:\Programs\Quill\Quill.exe" "%1"`.
    pub command: String,
}

/// A file type a bottled program registered (`Software\Classes\.qll`):
/// its verbs, the default first.
#[derive(Debug, Clone, PartialEq)]
pub struct FileType {
    pub bottle: String,
    /// The extension, lower case, without the dot.
    pub ext: String,
    pub verbs: Vec<Verb>,
}

/// A Wine registry file's keys under `Software\Classes` (key, lower case,
/// without that prefix -> name -> value). Wine writes `[Software\\Classes\\.qll]`
/// headers and `@="..."` / `"Name"="..."` lines, strings escaped with `\`.
fn reg_classes(text: &str, into: &mut std::collections::HashMap<String, std::collections::HashMap<String, String>>) {
    let mut key: Option<String> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix('[') {
            let name = rest.split(']').next().unwrap_or("").replace("\\\\", "\\");
            key = name.strip_prefix("Software\\Classes\\").map(|k| k.to_ascii_lowercase());
            continue;
        }
        let Some(k) = &key else { continue };
        let (name, value) = if let Some(v) = line.strip_prefix("@=") {
            (String::new(), v)
        } else if let Some(r) = line.strip_prefix('"') {
            let Some((n, v)) = r.split_once("\"=") else { continue };
            (n.to_ascii_lowercase(), v)
        } else {
            continue;
        };
        let Some(v) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) else { continue };
        let mut out = String::new();
        let mut esc = false;
        for c in v.chars() {
            if esc {
                out.push(c);
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else {
                out.push(c);
            }
        }
        into.entry(k.clone()).or_default().insert(name, out);
    }
}

/// The file types a bottle's programs registered, as `home` sees them: the
/// person's layer's registry over the bottle's own (HKLM and HKCU classes).
pub fn bottle_file_types(home: &Path, id: &str) -> Vec<FileType> {
    let mut classes = std::collections::HashMap::new();
    for file in ["system.reg", "user.reg"] {
        let mine = layer(home, id).join("upper/.wine").join(file);
        let base = dir(id).join(".wine").join(file);
        let path = if mine.is_file() { mine } else { base };
        if let Ok(text) = fs::read_to_string(&path) {
            reg_classes(&text, &mut classes);
        }
    }
    let mut types = Vec::new();
    for (key, values) in &classes {
        let Some(ext) = key.strip_prefix('.') else { continue };
        if ext.is_empty() || ext.contains('\\') {
            continue;
        }
        let Some(progid) = values.get("").map(|p| p.to_ascii_lowercase()) else { continue };
        let shell = format!("{progid}\\shell\\");
        let mut verbs: Vec<Verb> = classes
            .iter()
            .filter_map(|(k, v)| {
                let verb = k.strip_prefix(&shell)?.strip_suffix("\\command")?;
                if verb.contains('\\') {
                    return None;
                }
                let command = v.get("")?.clone();
                let label = classes.get(&format!("{shell}{verb}")).and_then(|m| m.get("")).cloned().unwrap_or_else(|| verb.to_string()).replace('&', "");
                Some(Verb { key: verb.to_string(), label, command })
            })
            .collect();
        if verbs.is_empty() {
            continue;
        }
        let default = classes.get(&format!("{progid}\\shell")).and_then(|m| m.get("")).map(|d| d.to_ascii_lowercase()).unwrap_or_else(|| "open".into());
        verbs.sort_by_key(|v| (v.key != default, v.key.clone()));
        types.push(FileType { bottle: id.to_string(), ext: ext.to_string(), verbs });
    }
    types.sort_by(|a, b| a.ext.cmp(&b.ext));
    types
}

/// The bottled programs' file types for a file's extension (several
/// bottles may register the same one).
pub fn file_types_for(home: &Path, file: &Path) -> Vec<FileType> {
    let Some(ext) = file.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) else { return Vec::new() };
    list().into_iter().flatten().flat_map(|b| bottle_file_types(home, &b.id)).filter(|t| t.ext == ext).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn registered_file_types() {
        let reg = "WINE REGISTRY Version 2\n\n[Software\\\\Classes\\\\.qll] 1763712000\n#time=1dc\n@=\"Quill.Script\"\n\"Content Type\"=\"text/plain\"\n\n[Software\\\\Classes\\\\Quill.Script\\\\shell] 1763712000\n@=\"open\"\n\n[Software\\\\Classes\\\\Quill.Script\\\\shell\\\\edit] 1763712000\n@=\"Edit with qupid\"\n\n[Software\\\\Classes\\\\Quill.Script\\\\shell\\\\edit\\\\command] 1763712000\n@=\"\\\"C:\\\\Programs\\\\Quill\\\\qupid.exe\\\" \\\"%1\\\"\"\n\n[Software\\\\Classes\\\\Quill.Script\\\\shell\\\\open] 1763712000\n@=\"&Run\"\n\n[Software\\\\Classes\\\\Quill.Script\\\\shell\\\\open\\\\command] 1763712000\n@=\"\\\"C:\\\\Programs\\\\Quill\\\\Quill.exe\\\" \\\"%1\\\"\"\n";
        let mut classes = std::collections::HashMap::new();
        super::reg_classes(reg, &mut classes);
        assert_eq!(classes[".qll"][""], "Quill.Script");
        assert_eq!(classes["quill.script\\shell\\open\\command"][""], "\"C:\\Programs\\Quill\\Quill.exe\" \"%1\"");
        assert_eq!(classes["quill.script\\shell\\open"][""], "&Run");
    }

    #[test]
    fn windowed_or_console_exe() {
        let d = std::env::temp_dir().join(format!("transom-pe-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = |subsystem: u16| {
            let mut b = vec![0u8; 0x80 + 24 + 96];
            b[0] = b'M';
            b[1] = b'Z';
            b[60] = 0x80;
            b[0x80..0x84].copy_from_slice(b"PE\0\0");
            b[0x80 + 24 + 68..0x80 + 24 + 70].copy_from_slice(&subsystem.to_le_bytes());
            b
        };
        std::fs::write(d.join("gui.exe"), exe(2)).unwrap();
        std::fs::write(d.join("cli.exe"), exe(3)).unwrap();
        std::fs::write(d.join("text.exe"), b"not a program").unwrap();
        assert!(super::is_windowed_exe(&d.join("gui.exe")));
        assert!(!super::is_windowed_exe(&d.join("cli.exe")));
        assert!(!super::is_windowed_exe(&d.join("text.exe")));
        let _ = std::fs::remove_dir_all(&d);
    }

    use super::*;

    #[test]
    fn links() {
        assert!(link_allowed("https://example.com/a?b=c#d"));
        assert!(link_allowed("HTTP://10.0.2.2:8079/page"));
        assert!(!link_allowed("file:///users/robin/a.html"));
        assert!(!link_allowed("javascript:alert(1)"));
        assert!(!link_allowed("https://a.com/ --flag"));
        assert!(!link_allowed("https://a.com/\nx"));
        assert!(!link_allowed("https://"));
        assert!(!link_allowed(&format!("https://a.com/{}", "x".repeat(9000))));
    }

    #[test]
    fn permissions_in_words() {
        assert_eq!(
            Permissions::default().describe(),
            "each person's Desktop, Documents, Downloads, Music, Pictures and Videos folders, other drives, the network and game controllers"
        );
        let p = Permissions { folders: vec![Folder::Documents], drives: false, network: false, controllers: false, webcam: true };
        assert_eq!(p.describe(), "each person's Documents folder and the webcam");
        let p = Permissions { folders: vec![Folder::Home, Folder::Music], drives: false, network: true, controllers: false, webcam: false };
        assert_eq!(p.describe(), "each person's whole home folder and the network");
        let p = Permissions { folders: vec![], drives: false, network: false, controllers: false, webcam: false };
        assert_eq!(p.describe(), "nothing outside its own folder");
    }

    #[test]
    fn app_ini() {
        let d = Document::parse("[app]\nname = Privateer\nexe = C:\\Programs\\Privateer\\Privateer.exe\n[permissions]\nfolders = documents, none, documents\nnetwork = no\n", "app.ini").unwrap();
        let a = App::parse(&d, "Privateer").unwrap();
        assert_eq!(a.permissions.folders, vec![Folder::Documents]);
        assert!(!a.permissions.network && a.permissions.drives && !a.permissions.webcam);
        assert_eq!((a.direct3d, a.gpu), (Direct3d::Auto, Gpu::Auto));
        // What it writes reads back the same.
        let again = App::parse(&Document::parse(&a.to_ini(), "app.ini").unwrap(), "Privateer").unwrap();
        assert_eq!(again, a);
        let bad = Document::parse("[app]\nexe = /usr/bin/x\n", "app.ini").unwrap();
        assert!(App::parse(&bad, "x").unwrap_err().message.contains("Windows path"));
        let bad = Document::parse("[app]\nexe = C:\\x.exe\n[permissions]\nfolders = secrets\n", "app.ini").unwrap();
        assert!(App::parse(&bad, "x").is_err());
        let defaults = App::parse(&Document::parse("[app]\nexe = C:\\x.exe\n", "app.ini").unwrap(), "x").unwrap();
        assert_eq!(defaults.permissions, Permissions::default());
        assert_eq!(defaults.name, "x");
        assert_eq!(defaults.with_upscale(vec!["wine".into()]), vec!["wine".to_string()]);
        // Upscaling: the game inside gamescope, drawn at its render size.
        let up = App::parse(&Document::parse("[app]\nexe = C:\\x.exe\ngame = yes\n[graphics]\nupscale = fsr\nrender = 960x540\n", "app.ini").unwrap(), "x").unwrap();
        assert!(up.game);
        assert_eq!(up.with_upscale(vec!["/usr/bin/wine".into(), "C:\\x.exe".into()]).join(" "), "/usr/bin/gamescope -w 960 -h 540 -f -F fsr -- /usr/bin/wine C:\\x.exe");
        let again = App::parse(&Document::parse(&up.to_ini(), "app.ini").unwrap(), "x").unwrap();
        assert_eq!(again, up);
        let bad = Document::parse("[app]\nexe = C:\\x.exe\n[graphics]\nrender = huge\n", "app.ini").unwrap();
        assert!(App::parse(&bad, "x").unwrap_err().message.contains("1280x720"));
    }

    #[test]
    fn names() {
        assert!(valid_id("Privateer") && valid_id("Notepad++") && valid_id("C&C Remastered"));
        assert!(!valid_id("..") && !valid_id(".wine") && !valid_id("a/b") && !valid_id(""));
        assert_eq!(id_for("Star Trek Online: Launcher"), "Star Trek Online Launcher");
        assert_eq!(id_for("../../etc"), "etc");
        assert_eq!(id_for("???"), "Program");
        assert_eq!(owning(Path::new("/users/x/a.exe")), None);
    }
}
