//! Desktop widgets (R16, docs/desktop.md "Widgets"; the maintainer's
//! design, 2026-12-15): on the desktop, over the wallpaper, where the
//! person puts them (as Windows 7's gadgets; no widgets panel). Added from
//! the desktop's right-click menu (a gallery); each has its own menu
//! (settings, remove). Dragged by mouse or touch, kept per account and
//! per screen in ~/Settings/widgets.ini; seen when windows are moved aside
//! or with Windows+D.
//!
//! A widget is a kind plus its settings, so a later kind (a Quill page)
//! fits without rework. The kinds: a clock, the weather (MET Norway), a
//! Sonos room, a system monitor and sticky notes. Every one has a
//! background whose transparency is set freely, can be borderless, and
//! keeps its text readable over any wallpaper with a soft shadow.
//!
//! Nothing is asked or redrawn while the widgets can't be seen (a window
//! maximised or full screen in front of them): the clock and the monitor
//! stop ticking, and the weather and Sonos aren't asked for news.

mod face;
use crate::sonos;
pub mod weather;

use crate::{DayCast, GalleryItem, Wallpaper, WidgetData, WidgetGallery, WidgetSettings, WsRow, ZoneTime};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use transom_ui::{Anchor, KeyboardMode, Layer, LayerOptions, Role};

/// The kinds, as the gallery offers them.
const KINDS: [(&str, &str, &str); 5] = [
    ("clock", "Clock", "The time, analogue or digital, with the date, other cities' times and the next alarm."),
    ("weather", "Weather", "Now and the next days for a place you choose (MET Norway)."),
    ("sonos", "Sonos", "What a Sonos room is playing: play, pause, skip and volume."),
    ("sysmon", "System monitor", "Processor, memory, graphics and network, as Task Manager reads them."),
    ("note", "Sticky note", "A note on the desktop, kept as a file in Documents."),
];

const SIZES: [&str; 3] = ["Small", "Medium", "Large"];
// "minimal" is shown as Basic and "bare" (the hands alone) as Minimal: the
// names in widgets.ini stay as they were when Basic was called Minimal.
const FACES: [(&str, &str); 6] = [("classic", "Analogue, with numerals"), ("minimal", "Analogue, basic"), ("bare", "Analogue, minimal (the hands alone)"), ("station", "Analogue, station clock"), ("dotted", "Analogue, dotted"), ("digital", "Digital")];
/// The digital clock's fonts, all shipped with Transom: (family, weight, name).
const FONTS: [(&str, i32, &str); 4] = [("Selawik", 400, "Transom's own (Selawik)"), ("Selawik", 300, "Light (Selawik Light)"), ("Cascadia Mono", 400, "Monospaced (Cascadia Mono)"), ("DSEG7 Classic", 400, "Seven-segment (DSEG7)")];
const NOTE_COLOURS: [(&str, u32); 6] = [("yellow", 0xfff1a6), ("green", 0xcdeec0), ("pink", 0xffc9dc), ("blue", 0xc6e0ff), ("purple", 0xe2d0ff), ("grey", 0xe6e6e6)];

fn file() -> PathBuf {
    crate::fsview::home().join("Settings/widgets.ini")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub id: String,
    pub kind: String,
    /// The screen's connector name (HDMI-A-1); shown on the main screen
    /// while that screen isn't there.
    pub screen: String,
    pub x: f32,
    pub y: f32,
    /// 0 small, 1 medium, 2 large.
    pub size: usize,
    /// The background's transparency, 0 (solid) to 100 (none).
    pub transparency: u32,
    pub borderless: bool,
    pub shadow: bool,
    /// The kind's own settings.
    pub set: BTreeMap<String, String>,
}

impl Widget {
    fn get(&self, k: &str) -> &str {
        self.set.get(k).map(String::as_str).unwrap_or("")
    }

    fn flag(&self, k: &str, default: bool) -> bool {
        match self.get(k) {
            "yes" => true,
            "no" => false,
            _ => default,
        }
    }

    fn put(&mut self, k: &str, v: impl Into<String>) {
        self.set.insert(k.to_string(), v.into());
    }

    fn scale(&self) -> f32 {
        [0.75, 1.0, 1.4][self.size.min(2)]
    }

    fn zones(&self) -> Vec<String> {
        self.get("zones").split(',').map(|z| z.trim().to_string()).filter(|z| !z.is_empty()).take(3).collect()
    }

    /// Its size on screen, logical pixels (a clock's with a line for the
    /// next alarm when there is one).
    fn extent(&self) -> (f32, f32) {
        self.extent_with(false)
    }

    fn extent_with(&self, alarm_line: bool) -> (f32, f32) {
        let k = self.scale();
        let (w, h) = match self.kind.as_str() {
            "clock" => {
                let extra = if self.get("date") != "no" { 18.0 } else { 0.0 } + self.zones().len() as f32 * 18.0 + if alarm_line { 18.0 } else { 0.0 };
                // The date in full needs room even on a small clock.
                let least = if self.get("date") == "full" { 170.0 } else { 0.0 };
                if self.get("face") == "digital" {
                    ((260.0 * k).max(least), 96.0 * k + extra + 20.0)
                } else {
                    ((190.0 * k).max(least), 190.0 * k + extra + 20.0)
                }
            }
            "weather" => (300.0 * k, 200.0 * k),
            "sonos" => ((330.0 * k).max(300.0), 150.0),
            "sysmon" => ((300.0 * k).max(260.0), 4.0 * 34.0 + 24.0),
            "note" => (230.0 * k, 210.0 * k),
            _ => (200.0, 120.0),
        };
        (w.round(), h.round())
    }
}

/// Widgets from widgets.ini's text.
pub fn parse(text: &str) -> Vec<Widget> {
    let Ok(doc) = transom_ini::Document::parse(text, "widgets.ini") else { return Vec::new() };
    let mut out = Vec::new();
    for (id, sec) in doc.sections_under("widget") {
        let v = |k: &str| sec.value(k).unwrap_or("").to_string();
        let kind = v("kind");
        if kind.is_empty() {
            continue;
        }
        let mut w = Widget {
            id: id.to_string(),
            kind,
            screen: v("screen"),
            x: v("x").parse().unwrap_or(40.0),
            y: v("y").parse().unwrap_or(40.0),
            size: ["small", "medium", "large"].iter().position(|s| *s == v("size")).unwrap_or(1),
            transparency: v("transparency").parse::<u32>().unwrap_or(0).min(100),
            borderless: v("borderless") == "yes",
            shadow: v("shadow") != "no",
            set: BTreeMap::new(),
        };
        for e in sec.entries() {
            if !["kind", "screen", "x", "y", "size", "transparency", "borderless", "shadow"].contains(&e.key.as_str()) {
                w.set.insert(e.key.clone(), e.value.clone());
            }
        }
        out.push(w);
    }
    out
}

/// widgets.ini's text for these widgets.
pub fn render(ws: &[Widget]) -> String {
    let mut s = String::from("; The desktop's widgets (R16), written by the desktop shell: kind, where it\n; is, its look and its own settings. Changes here show at the next sign-in.\n");
    for w in ws {
        s += &format!(
            "\n[widget.{}]\nkind = {}\nscreen = {}\nx = {:.0}\ny = {:.0}\nsize = {}\ntransparency = {}\nborderless = {}\nshadow = {}\n",
            w.id,
            w.kind,
            w.screen,
            w.x,
            w.y,
            ["small", "medium", "large"][w.size.min(2)],
            w.transparency,
            if w.borderless { "yes" } else { "no" },
            if w.shadow { "yes" } else { "no" }
        );
        for (k, v) in &w.set {
            s += &format!("{k} = {}\n", v.replace('\n', " "));
        }
    }
    s
}

/// What a widget shows, besides its settings: fetched or measured.
#[derive(Default)]
struct Live {
    forecast: Option<weather::Forecast>,
    weather_error: String,
    weather_busy: bool,
    playing: Option<sonos::Playing>,
    cover: Option<Image>,
    cover_url: String,
    sonos_error: String,
    sonos_busy: bool,
    /// When it was last asked.
    asked: Option<Instant>,
}

/// The system monitor's last minute (shared by every monitor widget).
#[derive(Default)]
struct SysHist {
    last: Option<crate::taskmgr::Sample>,
    cpu: Vec<f32>,
    mem: Vec<f32>,
    gpu: Vec<f32>,
    net: Vec<f32>,
    cpu_now: f32,
    mem_text: String,
    gpu_now: Option<f32>,
    net_now: f64,
}

/// One wallpaper (a screen) and the widgets drawn on it.
struct Wall {
    screen: String,
    wall: slint::Weak<Wallpaper>,
    model: Rc<VecModel<WidgetData>>,
    ids: Vec<String>,
}

struct St {
    widgets: Vec<Widget>,
    walls: Vec<Wall>,
    live: HashMap<String, Live>,
    sys: SysHist,
    /// Whether the desktop can be seen (no maximised or full-screen window).
    seen: bool,
    tick: Timer,
    gallery: Option<WidgetGallery>,
    gallery_at: (String, f32, f32),
    settings: Option<WidgetSettings>,
    settings_id: String,
    /// Search results behind the settings' choice rows: places, zones;
    /// and what was typed.
    places: Vec<weather::Place>,
    zone_list: Vec<(String, String)>,
    typed: String,
    /// The settings window's rows, and whose they are.
    rows_model: Option<Rc<VecModel<WsRow>>>,
    rows_for: String,
    /// Sonos: the speakers found and the household's groups.
    groups: Vec<sonos::Group>,
    finding: bool,
    found_at: Option<Instant>,
    /// Notes being saved a moment after the last key.
    note_timers: HashMap<String, Timer>,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut St) -> R) -> Option<R> {
    ST.with(|s| {
        let mut s = s.try_borrow_mut().ok()?;
        if s.is_none() {
            *s = Some(St {
                widgets: std::fs::read_to_string(file()).map(|t| parse(&t)).unwrap_or_default(),
                walls: Vec::new(),
                live: HashMap::new(),
                sys: SysHist::default(),
                seen: true,
                tick: Timer::default(),
                gallery: None,
                gallery_at: (String::new(), 0.0, 0.0),
                settings: None,
                settings_id: String::new(),
                places: Vec::new(),
                zone_list: Vec::new(),
                typed: String::new(),
                rows_model: None,
                rows_for: String::new(),
                groups: Vec::new(),
                finding: false,
                found_at: None,
                note_timers: HashMap::new(),
            });
        }
        s.as_mut().map(f)
    })
}

/// Runs `f` once the current event is handled (callbacks come while the
/// state may be borrowed).
fn later(f: impl FnOnce(&mut St) + 'static) {
    Timer::single_shot(Duration::ZERO, move || {
        with(f);
    });
}

/// Back on the event loop from a thread.
fn from_thread(f: impl FnOnce(&mut St) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        with(f);
    });
}

/// A wallpaper (one screen) to draw the widgets on; again whenever the
/// shell makes one.
pub fn attach(wall: &Wallpaper, screen: &str) {
    let model = Rc::new(VecModel::<WidgetData>::default());
    wall.set_widgets(ModelRc::from(model.clone()));
    let screen_s = screen.to_string();
    let index_id = move |i: i32| with(|s| s.walls.iter().find(|w| w.screen == screen_s).and_then(|w| w.ids.get(i as usize).cloned())).flatten();
    let ids = index_id.clone();
    wall.on_widget_moved(move |i, x, y| {
        if let Some(id) = ids(i) {
            later(move |s| s.moved(&id, x, y));
        }
    });
    let ids = index_id.clone();
    let scr = screen.to_string();
    wall.on_widget_menu(move |i, x, y| {
        if let Some(id) = ids(i) {
            let scr = scr.clone();
            later(move |s| s.menu(&id, &scr, x, y));
        }
    });
    let ids = index_id.clone();
    wall.on_widget_action(move |i, a| {
        if let Some(id) = ids(i) {
            let a = a.to_string();
            later(move |s| s.action(&id, &a));
        }
    });
    let ids = index_id.clone();
    wall.on_note_edited(move |i, t| {
        if let Some(id) = ids(i) {
            let t = t.to_string();
            later(move |s| s.note_edited(&id, t));
        }
    });
    wall.on_note_focused(move |_| super::close_flyouts());
    let screen = screen.to_string();
    let weak = wall.as_weak();
    later(move |s| {
        s.walls.retain(|w| w.screen != screen && w.wall.upgrade().is_some());
        s.walls.push(Wall { screen, wall: weak, model, ids: Vec::new() });
        s.layout();
    });
}

/// The windows changed: whether the widgets can be seen now.
pub fn windows_changed() {
    let covered = super::toplevels::windows().iter().any(|w| !w.info.minimized && (w.info.maximized || w.info.fullscreen));
    later(move |s| {
        if s.seen != !covered {
            s.seen = !covered;
            s.refresh_all();
        }
    });
}

/// The gallery, from the desktop's menu (where it was opened).
pub fn gallery(screen: Option<String>, x: f32, y: f32) {
    later(move |s| s.open_gallery(screen.unwrap_or_default(), x, y));
}

/// A command from a widget's menu (MenuAction::Widget).
pub fn command(id: String, cmd: String) {
    later(move |s| s.command(&id, &cmd));
}

/// The shell's flyouts closed (a click elsewhere): the gallery and
/// settings go too.
pub fn close() {
    // At once, not later: the menu's Add widgets closes the flyouts and then
    // opens the gallery, and two queued steps may run in either order (the
    // gallery was closed as it opened).
    fn shut(s: &mut St) {
        if let Some(g) = s.gallery.take() {
            let _ = g.hide();
        }
        s.close_settings();
    }
    if with(shut).is_none() {
        later(shut);
    }
}

impl St {
    fn save(&self) {
        let path = file();
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = path.with_extension("ini.new");
        if std::fs::write(&tmp, render(&self.widgets)).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    fn widget(&mut self, id: &str) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    /// Which wall a widget is drawn on: its own screen's, else the main one
    /// (the first attached).
    fn wall_of(&self, w: &Widget) -> usize {
        self.walls.iter().position(|x| x.screen == w.screen).unwrap_or(0)
    }

    /// Every wall's list again (a widget added, removed or moved screen).
    fn layout(&mut self) {
        let mut per: Vec<Vec<String>> = vec![Vec::new(); self.walls.len()];
        if !self.walls.is_empty() {
            for w in &self.widgets {
                per[self.wall_of(w)].push(w.id.clone());
            }
        }
        for (i, ids) in per.into_iter().enumerate() {
            self.walls[i].ids = ids;
        }
        let rows: Vec<(usize, Vec<WidgetData>)> = (0..self.walls.len()).map(|i| (i, self.walls[i].ids.clone().iter().filter_map(|id| self.data(id)).collect())).collect();
        for (i, data) in rows {
            self.walls[i].model.set_vec(data);
        }
        // A sticky note takes typing: the wallpaper takes the keyboard when
        // it is clicked, while there is one.
        let notes = self.widgets.iter().any(|w| w.kind == "note");
        for w in &self.walls {
            if let Some(wall) = w.wall.upgrade() {
                set_keyboard(&wall, &w.screen, notes);
            }
        }
        self.refresh_all();
    }

    /// One widget's row again.
    fn show(&mut self, id: &str) {
        let Some(d) = self.data(id) else { return };
        for w in &self.walls {
            if let Some(i) = w.ids.iter().position(|x| x == id) {
                if w.model.row_data(i).as_ref() != Some(&d) {
                    w.model.set_row_data(i, d.clone());
                }
            }
        }
    }

    /// Everything again, and the ticking (only while seen, and only for
    /// what changes by itself: clocks and monitors).
    fn refresh_all(&mut self) {
        let ids: Vec<String> = self.widgets.iter().map(|w| w.id.clone()).collect();
        for id in &ids {
            self.fetch_if_due(id);
            self.show(id);
        }
        let ticking = self.seen && self.widgets.iter().any(|w| matches!(w.kind.as_str(), "clock" | "sysmon" | "sonos" | "weather"));
        if ticking && !self.tick.running() {
            self.tick.start(TimerMode::Repeated, Duration::from_secs(1), || {
                with(|s| s.tick());
            });
        } else if !ticking {
            self.tick.stop();
        }
    }

    fn tick(&mut self) {
        if self.widgets.iter().any(|w| w.kind == "sysmon") {
            self.sample();
        }
        let ids: Vec<String> = self.widgets.iter().filter(|w| w.kind != "note").map(|w| w.id.clone()).collect();
        for id in &ids {
            self.fetch_if_due(id);
            self.show(id);
        }
    }

    // ---- What each kind shows ------------------------------------------

    fn data(&self, id: &str) -> Option<WidgetData> {
        let w = self.widgets.iter().find(|w| w.id == id)?;
        let alarm = if w.kind == "clock" && w.flag("alarm", true) { next_alarm_text(SystemTime::now()) } else { String::new() };
        let (width, height) = w.extent_with(!alarm.is_empty());
        // (Not before the wallpaper has its size: just after the shell
        // starts it can be 0, which put every note at the top for good.)
        let screen = self.walls.get(self.wall_of(w)).and_then(|x| x.wall.upgrade()).map(|x| x.window().size().to_logical(x.window().scale_factor())).filter(|s| s.width > 0.0 && s.height > 0.0);
        // Kept on its screen (a smaller screen, a bigger widget).
        let (sw, sh) = screen.map_or((f32::MAX, f32::MAX), |s| (s.width, s.height));
        let x = w.x.min(sw - width).max(0.0);
        let y = w.y.min(sh - height - 48.0).max(0.0);
        let mut d = WidgetData {
            id: w.id.clone().into(),
            kind: w.kind.clone().into(),
            x: x.into(),
            y: y.into(),
            width: width.into(),
            height: height.into(),
            alpha: 1.0 - w.transparency as f32 / 100.0,
            borderless: w.borderless,
            shadow: w.shadow,
            ..Default::default()
        };
        let live = self.live.get(id);
        match w.kind.as_str() {
            "clock" => self.clock_data(w, &mut d),
            "weather" => weather_data(w, live, &mut d),
            "sonos" => sonos_data(w, live, &mut d, self.group_for(w).map(sonos::Group::name)),
            "sysmon" => self.sysmon_data(&mut d),
            "note" => {
                d.text = note_text(w).into();
                let c = NOTE_COLOURS.iter().find(|c| c.0 == w.get("colour")).map_or(NOTE_COLOURS[0].1, |c| c.1);
                d.colour = slint::Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8);
                d.label = "Sticky note".into();
            }
            _ => {}
        }
        Some(d)
    }

    fn clock_data(&self, w: &Widget, d: &mut WidgetData) {
        let now = SystemTime::now();
        let (_, _, _, h, m, s, _) = crate::time::local(now);
        let face = w.get("face");
        let face = if FACES.iter().any(|f| f.0 == face) { face } else { "classic" };
        d.face = face.into();
        d.show_seconds = w.flag("seconds", false);
        // The date: "yes" (short, 16/12/2026), "full" (16 December 2026) or "no".
        d.show_date = w.get("date") != "no";
        let font = FONTS.get(w.get("font").parse::<usize>().unwrap_or(0)).unwrap_or(&FONTS[0]);
        d.font = font.0.into();
        d.font_weight = font.1;
        // Without seconds the picture changes once a minute.
        let s = if d.show_seconds { s } else { 0 };
        if face != "digital" {
            let (strokes, fills) = face::face(face);
            let (hands, second) = face::hands(face, h, m, s);
            d.face_strokes = strokes.into();
            d.face_fills = fills.into();
            d.hands = hands.into();
            d.second_hand = second.into();
        }
        let region = crate::time::region();
        let text = region.clock(h, m);
        let (t, ampm) = match text.rsplit_once(' ') {
            Some((t, a)) if region.ampm.is_some() => (t.to_string(), a.to_string()),
            _ => (text, String::new()),
        };
        d.time_text = if d.show_seconds { format!("{t}:{s:02}") } else { t }.into();
        d.ampm = ampm.into();
        d.date_text = if w.get("date") == "full" { crate::time::long_date(now) } else { crate::time::date(now) }.into();
        let zones: Vec<ZoneTime> = w
            .zones()
            .iter()
            .filter_map(|z| {
                let off = crate::clock::tz::offset(z, now)?;
                let t = now.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64 + off as i64;
                let (zh, zm) = ((t.rem_euclid(86400) / 3600) as u32, (t.rem_euclid(3600) / 60) as u32);
                let diff_days = t.div_euclid(86400) - (now.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64 + local_offset(now)).div_euclid(86400);
                let note = match diff_days {
                    1 => "tomorrow",
                    -1 => "yesterday",
                    _ => "",
                };
                Some(ZoneTime { city: city_of(z).into(), time: region.clock(zh, zm).into(), note: note.into() })
            })
            .collect();
        d.zones = ModelRc::new(VecModel::from(zones));
        if w.flag("alarm", true) {
            d.next_alarm = next_alarm_text(now).into();
        }
        // (The widget's height allowed for the line, data().)
        d.label = format!("Clock, {}", d.time_text).into();
    }

    fn sysmon_data(&self, d: &mut WidgetData) {
        let h = &self.sys;
        let path = |v: &[f32]| graph(v);
        d.cpu = h.cpu_now;
        d.cpu_text = format!("{:.0}%", h.cpu_now * 100.0).into();
        d.mem_text = h.mem_text.clone().into();
        d.has_gpu = h.gpu_now.is_some();
        d.gpu_text = h.gpu_now.map(|g| format!("{:.0}%", g * 100.0)).unwrap_or_default().into();
        d.net_text = format!("{}/s", crate::fsview::size_text(h.net_now as u64)).into();
        d.cpu_path = path(&h.cpu).into();
        d.mem_path = path(&h.mem).into();
        d.gpu_path = path(&h.gpu).into();
        d.net_path = path(&h.net).into();
        d.label = format!("System monitor: processor {}, memory {}", d.cpu_text, d.mem_text).into();
    }

    /// The monitor's sample, once a second while seen.
    fn sample(&mut self) {
        let s = crate::taskmgr::read_sample();
        let h = &mut self.sys;
        if let Some(last) = &h.last {
            let dt = s.total_ticks.saturating_sub(last.total_ticks).max(1);
            let busy = 1.0 - s.idle_ticks.saturating_sub(last.idle_ticks) as f32 / dt as f32;
            let net = (s.net_bytes.0 + s.net_bytes.1).saturating_sub(last.net_bytes.0 + last.net_bytes.1) as f64;
            let (total, avail) = crate::taskmgr::mem_info();
            h.cpu_now = busy.clamp(0.0, 1.0);
            push(&mut h.cpu, busy);
            push(&mut h.mem, 1.0 - avail as f32 / total.max(1) as f32);
            h.mem_text = format!("{} of {}", crate::fsview::size_text(total.saturating_sub(avail)), crate::fsview::size_text(total));
            // The network scaled to 10 MB/s, as Task Manager's.
            push(&mut h.net, (net / 10e6) as f32);
            h.net_now = net;
            h.gpu_now = gpu_busy();
            if let Some(g) = h.gpu_now {
                push(&mut h.gpu, g);
            }
        }
        h.last = Some(s);
    }

    // ---- Fetching (weather, Sonos), only while seen ------------------

    fn fetch_if_due(&mut self, id: &str) {
        if !self.seen {
            return;
        }
        let Some(w) = self.widgets.iter().find(|w| w.id == id).cloned() else { return };
        let live = self.live.entry(id.to_string()).or_default();
        let since = live.asked.map(|t| t.elapsed());
        match w.kind.as_str() {
            "weather" => {
                if live.weather_busy || since.is_some_and(|s| s < if live.forecast.is_some() { weather::EVERY } else { Duration::from_secs(120) }) {
                    return;
                }
                let Some(place) = place_of(&w) else { return };
                live.weather_busy = true;
                live.asked = Some(Instant::now());
                let id = id.to_string();
                std::thread::spawn(move || {
                    let zone = place.zone.clone();
                    let r = weather::fetch(place.lat, place.lon, move |t| crate::clock::tz::offset(&zone, UNIX_EPOCH + Duration::from_secs(t)).unwrap_or(0) as i64);
                    from_thread(move |s| {
                        let live = s.live.entry(id.clone()).or_default();
                        live.weather_busy = false;
                        match r {
                            Ok(f) => {
                                live.forecast = Some(f);
                                live.weather_error.clear();
                            }
                            Err(e) => live.weather_error = e,
                        }
                        s.show(&id);
                    });
                });
            }
            "sonos" => {
                // Every 5 s while seen; the household again every 5 minutes.
                if live.sonos_busy || since.is_some_and(|s| s < Duration::from_secs(5)) {
                    return;
                }
                live.asked = Some(Instant::now());
                if self.groups.is_empty() || self.found_at.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) {
                    self.find_speakers();
                }
                let Some(addr) = self.group_for(&w).map(|g| g.coordinator.addr.clone()) else { return };
                let live = self.live.entry(id.to_string()).or_default();
                live.sonos_busy = true;
                let old_cover = live.cover_url.clone();
                let id = id.to_string();
                std::thread::spawn(move || {
                    let r = sonos::playing(&addr);
                    let cover = match &r {
                        Ok(p) if !p.art.is_empty() && p.art != old_cover => Some((p.art.clone(), sonos::cover(&p.art))),
                        _ => None,
                    };
                    from_thread(move |s| {
                        let live = s.live.entry(id.clone()).or_default();
                        live.sonos_busy = false;
                        match r {
                            Ok(p) => {
                                if p.art.is_empty() {
                                    live.cover = None;
                                    live.cover_url.clear();
                                }
                                live.playing = Some(p);
                                live.sonos_error.clear();
                            }
                            Err(e) => live.sonos_error = format!("The speaker didn't answer: {e}"),
                        }
                        if let Some((url, img)) = cover {
                            live.cover_url = url;
                            live.cover = img.map(|i| Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(i.as_raw(), i.width(), i.height())));
                        }
                        s.show(&id);
                    });
                });
            }
            _ => {}
        }
    }

    /// The Sonos household: speakers by mDNS, then its groups from one.
    fn find_speakers(&mut self) {
        if self.finding {
            return;
        }
        self.finding = true;
        std::thread::spawn(|| {
            let found = sonos::discover();
            let groups = found.iter().find_map(|(_, addr)| sonos::groups(addr).ok()).unwrap_or_default();
            from_thread(move |s| {
                s.finding = false;
                s.found_at = Some(Instant::now());
                s.groups = groups;
                let ids: Vec<String> = s.widgets.iter().filter(|w| w.kind == "sonos").map(|w| w.id.clone()).collect();
                for id in ids {
                    s.show(&id);
                }
            });
        });
    }

    /// A Sonos widget's group: the one whose coordinator or member is its
    /// room, or the first.
    fn group_for(&self, w: &Widget) -> Option<&sonos::Group> {
        let room = w.get("room");
        self.groups.iter().find(|g| g.coordinator.room == room || g.members.iter().any(|m| m == room)).or_else(|| self.groups.first())
    }

    // ---- The person's doing ------------------------------------------

    fn moved(&mut self, id: &str, x: f32, y: f32) {
        let Some(w) = self.widget(id) else { return };
        w.x = x.max(0.0).round();
        w.y = y.max(0.0).round();
        self.save();
        self.show(id);
    }

    fn action(&mut self, id: &str, a: &str) {
        let Some(w) = self.widgets.iter().find(|w| w.id == id).cloned() else { return };
        match (w.kind.as_str(), a) {
            ("clock", "open") => {
                let _ = transom_ui::spawn("transom-clock", &[]);
            }
            ("sysmon", "open") => {
                let _ = transom_ui::spawn("transom-taskmgr", &[]);
            }
            ("sonos", "open") => {
                // Speakers, on this widget's room.
                let room = self.group_for(&w).map(|g| g.coordinator.room.clone()).unwrap_or_default();
                let _ = transom_ui::spawn("transom-speakers", &[room.as_str()]);
            }
            ("weather", "open") => {
                // MET's own page for the place (yr.no), in the browser.
                if let Some(p) = place_of(&w) {
                    let _ = transom_ui::spawn("transom-open", &[&format!("https://www.yr.no/en/forecast/daily-table/{:.2},{:.2}", p.lat, p.lon)]);
                }
            }
            ("note", "bullet") => {
                let mut t = note_text(&w);
                if !t.is_empty() && !t.ends_with('\n') {
                    t.push('\n');
                }
                t.push_str("• ");
                self.note_edited(id, t);
                self.show(id);
            }
            ("sonos", "rooms") => {
                let items: Vec<(String, String)> = self.groups.iter().map(|g| (g.name(), format!("room {}", g.coordinator.room))).collect();
                let wall = self.wall_of(&w);
                let screen = self.walls.get(wall).map(|x| x.screen.clone());
                let (x, y) = (w.x + 20.0, w.y + 60.0);
                let id = id.to_string();
                super::later(move |shell| shell.widget_menu(&id, screen, x, y, items));
            }
            ("sonos", cmd) if cmd != "open" => {
                let Some(addr) = self.group_for(&w).map(|g| g.coordinator.addr.clone()) else { return };
                let cmd = cmd.to_string();
                let id = id.to_string();
                // Shown at once; the speaker's own answer follows.
                if let Some(p) = self.live.entry(id.clone()).or_default().playing.as_mut() {
                    match cmd.as_str() {
                        "play" => p.playing = true,
                        "pause" => p.playing = false,
                        v if v.starts_with("volume:") => p.volume = v[7..].parse().unwrap_or(p.volume),
                        _ => {}
                    }
                }
                self.show(&id);
                std::thread::spawn(move || {
                    let r = sonos::command(&addr, &cmd);
                    from_thread(move |s| {
                        let live = s.live.entry(id.clone()).or_default();
                        if let Err(e) = r {
                            live.sonos_error = format!("Not done: {e}");
                        }
                        // Asked again soon, for the new track or state.
                        live.asked = Some(Instant::now() - Duration::from_secs(4));
                        s.show(&id);
                    });
                });
            }
            _ => {}
        }
    }

    /// A widget's right-click menu.
    fn menu(&mut self, id: &str, screen: &str, x: f32, y: f32) {
        let Some(w) = self.widgets.iter().find(|w| w.id == id) else { return };
        let mut items: Vec<(String, String)> = Vec::new();
        match w.kind.as_str() {
            "clock" => items.push(("Open Clock".into(), "open".into())),
            "sysmon" => items.push(("Open Task Manager".into(), "open".into())),
            "weather" => items.push(("Refresh".into(), "refresh".into())),
            "sonos" => {
                items.push(("Open Speakers".into(), "open".into()));
                items.push(("Look for speakers again".into(), "refresh".into()));
            }
            _ => {}
        }
        items.push(("Settings…".into(), "settings".into()));
        items.push((String::new(), String::new()));
        items.push(("Remove".into(), "remove".into()));
        let id = id.to_string();
        let screen = (!screen.is_empty() && screen != "main").then(|| screen.to_string());
        super::later(move |shell| shell.widget_menu(&id, screen, x, y, items));
    }

    fn command(&mut self, id: &str, cmd: &str) {
        if let Some(rest) = cmd.strip_prefix("room ") {
            if let Some(w) = self.widget(id) {
                w.put("room", rest);
                self.save();
                let live = self.live.entry(id.to_string()).or_default();
                live.playing = None;
                live.asked = None;
                self.show(id);
                self.fetch_if_due(id);
            }
            return;
        }
        match cmd {
            "open" => self.action(id, "open"),
            "refresh" => {
                if self.widgets.iter().any(|w| w.id == id && w.kind == "sonos") {
                    self.found_at = None;
                    self.groups.clear();
                }
                self.live.entry(id.to_string()).or_default().asked = None;
                self.fetch_if_due(id);
            }
            "settings" => self.open_settings(id),
            "remove" => {
                self.widgets.retain(|w| w.id != id);
                self.live.remove(id);
                self.save();
                if self.settings_id == id {
                    self.close_settings();
                }
                self.layout();
            }
            _ => {}
        }
    }

    // ---- Adding ------------------------------------------------------

    fn open_gallery(&mut self, screen: String, x: f32, y: f32) {
        self.gallery_at = (screen.clone(), x, y);
        if self.gallery.is_none() {
            transom_ui::next_role(Role::Layer(super::layer(Layer::Top, Anchor::TOP | Anchor::LEFT, (380, 400), KeyboardMode::Exclusive, "widget-gallery")));
            let Ok(g) = WidgetGallery::new() else { return };
            g.set_items(ModelRc::new(VecModel::from(KINDS.iter().map(|k| GalleryItem { kind: k.0.into(), name: k.1.into(), about: k.2.into() }).collect::<Vec<_>>())));
            g.on_chosen(|k| {
                let k = k.to_string();
                later(move |s| s.add(&k));
            });
            g.on_done(|| {
                later(|s| {
                    if let Some(g) = s.gallery.take() {
                        let _ = g.hide();
                    }
                })
            });
            self.gallery = Some(g);
        }
        let Some(g) = &self.gallery else { return };
        // Kept on the screen (above the taskbar) when opened near its edge.
        let (sw, sh) = self.walls.iter().find(|w| w.screen == screen || (screen.is_empty() && w.screen == "main")).and_then(|w| w.wall.upgrade()).map(|w| w.window().size().to_logical(w.window().scale_factor())).map_or((1280.0, 800.0), |s| (s.width, s.height));
        let x = x.min(sw - 388.0).max(8.0);
        let y = y.min(sh - 48.0 - 428.0).max(8.0);
        let out = (!screen.is_empty() && screen != "main").then(|| screen.clone());
        let opts = LayerOptions { margin: (y as i32, 0, 0, x as i32), output: out, ..super::layer(Layer::Top, Anchor::TOP | Anchor::LEFT, (380, 420), KeyboardMode::Exclusive, "widget-gallery") };
        transom_ui::set_layer_options(g.window(), opts);
        let _ = g.show();
    }

    fn add(&mut self, kind: &str) {
        if let Some(g) = self.gallery.take() {
            let _ = g.hide();
        }
        let n = (1..).find(|n| !self.widgets.iter().any(|w| w.id == n.to_string())).unwrap_or(1);
        let (screen, x, y) = self.gallery_at.clone();
        let screen = if screen.is_empty() { self.walls.first().map(|w| w.screen.clone()).unwrap_or_default() } else { screen };
        let mut w = Widget { id: n.to_string(), kind: kind.into(), screen, x, y, size: 1, transparency: 0, borderless: false, shadow: true, set: BTreeMap::new() };
        match kind {
            "clock" => {
                w.put("face", "classic");
                w.put("date", "yes");
            }
            "weather" => {
                if let Some(p) = weather::default_place() {
                    set_place(&mut w, &p);
                }
            }
            "note" => {
                w.put("colour", "yellow");
                w.put("file", new_note_file());
            }
            _ => {}
        }
        self.widgets.push(w);
        self.save();
        self.layout();
        if kind == "weather" && place_of(self.widgets.last().unwrap()).is_none() {
            self.open_settings(&n.to_string());
        }
    }

    // ---- Settings ----------------------------------------------------

    fn open_settings(&mut self, id: &str) {
        self.settings_id = id.to_string();
        self.places.clear();
        self.zone_list.clear();
        self.typed.clear();
        if self.settings.is_none() {
            transom_ui::next_role(Role::Layer(super::layer(Layer::Top, Anchor::TOP | Anchor::LEFT, (440, 520), KeyboardMode::Exclusive, "widget-settings")));
            let Ok(ws) = WidgetSettings::new() else { return };
            ws.on_pick(|i, c| later(move |s| s.setting(i as usize, Change::Pick(c as usize))));
            ws.on_toggle(|i, on| later(move |s| s.setting(i as usize, Change::Toggle(on))));
            ws.on_slide(|i, v| later(move |s| s.setting(i as usize, Change::Slide(v))));
            ws.on_typed(|i, t| {
                let t = t.to_string();
                later(move |s| s.setting(i as usize, Change::Typed(t)))
            });
            ws.on_done(|| later(|s| s.close_settings()));
            self.settings = Some(ws);
        }
        self.show_settings();
        let Some(w) = self.widgets.iter().find(|w| w.id == id) else { return };
        let (ww, wh) = w.extent();
        let screen = self.walls.get(self.wall_of(w)).map(|x| x.screen.clone()).filter(|s| s != "main");
        let size = self.walls.get(self.wall_of(w)).and_then(|x| x.wall.upgrade()).map(|x| x.window().size().to_logical(x.window().scale_factor()));
        let (sw, sh) = size.map_or((1280.0, 800.0), |s| (s.width, s.height));
        // Beside the widget, kept on the screen.
        let left = if w.x + ww + 450.0 < sw { w.x + ww + 8.0 } else { (w.x - 448.0).max(8.0) };
        let top = w.y.min(sh - 560.0).max(8.0);
        let _ = wh;
        let opts = LayerOptions { margin: (top as i32, 0, 0, left as i32), output: screen, ..super::layer(Layer::Top, Anchor::TOP | Anchor::LEFT, (440, 540), KeyboardMode::Exclusive, "widget-settings") };
        if let Some(ws) = &self.settings {
            transom_ui::set_layer_options(ws.window(), opts);
            let _ = ws.show();
        }
    }

    fn close_settings(&mut self) {
        if let Some(ws) = self.settings.take() {
            let _ = ws.hide();
        }
        self.settings_id.clear();
        self.rows_model = None;
    }

    /// The settings' rows, for the widget being set up. Each kind's own
    /// first, then the look every widget has.
    fn rows(&self) -> Vec<(String, WsRow)> {
        let Some(w) = self.widgets.iter().find(|w| w.id == self.settings_id) else { return Vec::new() };
        let choice = |label: &str, choices: Vec<String>, at: usize| WsRow { label: label.into(), kind: 0, choices: ModelRc::new(VecModel::from(choices.into_iter().map(Into::into).collect::<Vec<slint::SharedString>>())), choice: at as i32, ..Default::default() };
        let switch = |label: &str, on: bool| WsRow { label: label.into(), kind: 1, on, ..Default::default() };
        let mut rows: Vec<(String, WsRow)> = Vec::new();
        match w.kind.as_str() {
            "clock" => {
                let face = FACES.iter().position(|f| f.0 == w.get("face")).unwrap_or(0);
                rows.push(("face".into(), choice("Face", FACES.iter().map(|f| f.1.to_string()).collect(), face)));
                if w.get("face") == "digital" {
                    rows.push(("font".into(), choice("Font", FONTS.iter().map(|f| f.2.to_string()).collect(), w.get("font").parse().unwrap_or(0))));
                }
                rows.push(("seconds".into(), switch("Seconds", w.flag("seconds", false))));
                let now = SystemTime::now();
                let date = ["no", "yes", "full"].iter().position(|v| *v == w.get("date")).unwrap_or(1);
                rows.push(("date".into(), choice("The date", vec!["None".into(), format!("Short ({})", crate::time::date(now)), format!("Full ({})", crate::time::long_date(now))], date)));
                rows.push(("alarm".into(), switch("The next alarm", w.flag("alarm", true))));
                let zones = w.zones();
                for (i, z) in zones.iter().enumerate() {
                    rows.push((format!("zone-remove {i}"), switch(&format!("{} (other city)", city_of(z)), true)));
                }
                if zones.len() < 3 {
                    rows.push(("zone-search".into(), WsRow { label: "Add a city".into(), kind: 3, text: self.typed.clone().into(), ..Default::default() }));
                    if !self.zone_list.is_empty() {
                        let mut c = vec!["Choose…".to_string()];
                        c.extend(self.zone_list.iter().map(|z| z.1.clone()));
                        rows.push(("zone-pick".into(), choice("", c, 0)));
                    }
                }
            }
            "weather" => {
                let here = place_of(w).map(|p| p.label()).unwrap_or_else(|| "Not chosen".into());
                rows.push(("place-search".into(), WsRow { label: format!("Place: {here}").into(), kind: 3, text: self.typed.clone().into(), ..Default::default() }));
                if !self.places.is_empty() {
                    let mut c = vec!["Choose…".to_string()];
                    c.extend(self.places.iter().map(|p| p.label()));
                    rows.push(("place-pick".into(), choice("", c, 0)));
                }
            }
            "sonos" => {
                let names: Vec<String> = self.groups.iter().map(|g| g.coordinator.room.clone()).collect();
                if names.is_empty() {
                    rows.push(("none".into(), WsRow { label: "No speakers found yet".into(), kind: 3, text: "".into(), ..Default::default() }));
                } else {
                    let at = names.iter().position(|n| n == w.get("room")).unwrap_or(0);
                    rows.push(("room".into(), choice("Room", names, at)));
                }
            }
            "note" => {
                let at = NOTE_COLOURS.iter().position(|c| c.0 == w.get("colour")).unwrap_or(0);
                rows.push(("colour".into(), choice("Colour", NOTE_COLOURS.iter().map(|c| { let n = c.0; n[..1].to_uppercase() + &n[1..] }).collect(), at)));
            }
            _ => {}
        }
        rows.push(("size".into(), choice("Size", SIZES.iter().map(|s| s.to_string()).collect(), w.size)));
        rows.push(("transparency".into(), WsRow { label: format!("See-through ({} %)", w.transparency).into(), kind: 2, value: w.transparency as f32, ..Default::default() }));
        rows.push(("borderless".into(), switch("Borderless", w.borderless)));
        rows.push(("shadow".into(), switch("Shadow under text", w.shadow)));
        rows
    }

    /// The rows into the settings window, changing only rows that changed,
    /// so a search box keeps its text and the keyboard while its choices
    /// below it change.
    fn show_settings(&mut self) {
        let rows: Vec<WsRow> = self.rows().into_iter().map(|r| r.1).collect();
        let heading = self.widgets.iter().find(|w| w.id == self.settings_id).and_then(|w| KINDS.iter().find(|k| k.0 == w.kind)).map(|k| k.1).unwrap_or("Widget");
        let Some(ws) = &self.settings else { return };
        ws.set_heading(format!("{heading} settings").into());
        let model = match &self.rows_model {
            Some(m) if self.rows_for == self.settings_id => m.clone(),
            _ => {
                let m = Rc::new(VecModel::<WsRow>::default());
                ws.set_rows(ModelRc::from(m.clone()));
                self.rows_model = Some(m.clone());
                self.rows_for = self.settings_id.clone();
                m
            }
        };
        for (i, r) in rows.iter().enumerate() {
            if i < model.row_count() {
                let old = model.row_data(i).unwrap_or_default();
                // A search box as typed is left alone.
                if old != *r && !(old.kind == 3 && r.kind == 3 && old.label == r.label) {
                    model.set_row_data(i, r.clone());
                }
            } else {
                model.push(r.clone());
            }
        }
        while model.row_count() > rows.len() {
            model.remove(model.row_count() - 1);
        }
    }

    fn setting(&mut self, i: usize, change: Change) {
        let Some(key) = self.rows().get(i).map(|r| r.0.clone()) else { return };
        let id = self.settings_id.clone();
        let Some(wi) = self.widgets.iter().position(|w| w.id == id) else { return };
        let mut fresh = false;
        match (key.as_str(), change) {
            ("face", Change::Pick(c)) => self.widgets[wi].put("face", FACES[c.min(FACES.len() - 1)].0),
            ("font", Change::Pick(c)) => self.widgets[wi].put("font", c.to_string()),
            ("date", Change::Pick(c)) => self.widgets[wi].put("date", ["no", "yes", "full"][c.min(2)]),
            ("seconds" | "alarm", Change::Toggle(on)) => self.widgets[wi].put(&key, if on { "yes" } else { "no" }),
            ("room", Change::Pick(c)) => {
                let Some(room) = self.groups.get(c).map(|g| g.coordinator.room.clone()) else { return };
                self.widgets[wi].put("room", room);
                fresh = true;
            }
            ("colour", Change::Pick(c)) => self.widgets[wi].put("colour", NOTE_COLOURS[c.min(5)].0),
            ("size", Change::Pick(c)) => self.widgets[wi].size = c.min(2),
            ("transparency", Change::Slide(v)) => self.widgets[wi].transparency = v.round().clamp(0.0, 100.0) as u32,
            ("borderless", Change::Toggle(on)) => self.widgets[wi].borderless = on,
            ("shadow", Change::Toggle(on)) => self.widgets[wi].shadow = on,
            ("place-search", Change::Typed(t)) => {
                self.places = weather::search(&t, 40);
                self.typed = t;
                self.show_settings();
                return;
            }
            ("place-pick", Change::Pick(c)) if c > 0 => {
                let Some(p) = self.places.get(c - 1).cloned() else { return };
                set_place(&mut self.widgets[wi], &p);
                self.places.clear();
                self.typed.clear();
                fresh = true;
            }
            ("zone-search", Change::Typed(t)) => {
                let lower = t.trim().to_lowercase();
                self.typed = t;
                self.zone_list = if lower.is_empty() {
                    Vec::new()
                } else {
                    crate::clock::tz::cities().into_iter().filter(|c| c.1.to_lowercase().contains(&lower) || c.0.to_lowercase().contains(&lower)).take(40).map(|c| (c.0, c.1)).collect()
                };
                self.show_settings();
                return;
            }
            ("zone-pick", Change::Pick(c)) if c > 0 => {
                let Some(z) = self.zone_list.get(c - 1).cloned() else { return };
                let mut zones = self.widgets[wi].zones();
                if !zones.contains(&z.0) && zones.len() < 3 {
                    zones.push(z.0);
                }
                self.widgets[wi].put("zones", zones.join(", "));
                self.zone_list.clear();
                self.typed.clear();
            }
            (k, Change::Toggle(false)) if k.starts_with("zone-remove ") => {
                let n: usize = k[12..].parse().unwrap_or(99);
                let mut zones = self.widgets[wi].zones();
                if n < zones.len() {
                    zones.remove(n);
                }
                self.widgets[wi].put("zones", zones.join(", "));
            }
            _ => return,
        }
        if fresh {
            let live = self.live.entry(id.clone()).or_default();
            live.forecast = None;
            live.playing = None;
            live.cover = None;
            live.cover_url.clear();
            live.asked = None;
        }
        self.save();
        self.layout();
        self.show_settings();
        self.fetch_if_due(&id);
    }

    // ---- Sticky notes ------------------------------------------------

    fn note_edited(&mut self, id: &str, text: String) {
        let Some(w) = self.widgets.iter().find(|w| w.id == id).cloned() else { return };
        let path = note_path(&w);
        // Written a moment after the last key, and at once into the model.
        NOTE_TEXT.with(|n| n.borrow_mut().insert(id.to_string(), text.clone()));
        let t = self.note_timers.entry(id.to_string()).or_default();
        t.start(TimerMode::SingleShot, Duration::from_millis(800), move || {
            if let Some(d) = path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let tmp = path.with_extension("txt.new");
            if std::fs::write(&tmp, &text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        });
    }
}

enum Change {
    Pick(usize),
    Toggle(bool),
    Slide(f32),
    Typed(String),
}

thread_local! {
    /// Notes' text as last typed (the file is written a moment later).
    static NOTE_TEXT: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// The wallpaper takes the keyboard when clicked while there is a note.
fn set_keyboard(wall: &Wallpaper, screen: &str, notes: bool) {
    let output = (!screen.is_empty() && screen != "main" && Some(screen.to_string()) != super::main_screen()).then(|| screen.to_string());
    let opts = LayerOptions { exclusive_zone: -1, output, ..super::layer(Layer::Background, Anchor::all(), (0, 0), if notes { KeyboardMode::OnDemand } else { KeyboardMode::None }, "wallpaper") };
    transom_ui::set_layer_options(wall.window(), opts);
}

fn note_path(w: &Widget) -> PathBuf {
    let f = w.get("file");
    let name = if f.is_empty() { format!("Note {}.txt", w.id) } else { f.to_string() };
    crate::fsview::home().join("Documents/Sticky notes").join(name)
}

/// A new note's file name: "Note N.txt", N not yet used.
fn new_note_file() -> String {
    let dir = crate::fsview::home().join("Documents/Sticky notes");
    (1..).map(|n| format!("Note {n}.txt")).find(|f| !dir.join(f).exists()).unwrap_or_else(|| "Note.txt".into())
}

fn note_text(w: &Widget) -> String {
    NOTE_TEXT.with(|n| n.borrow().get(&w.id).cloned()).unwrap_or_else(|| std::fs::read_to_string(note_path(w)).unwrap_or_default())
}

fn place_of(w: &Widget) -> Option<weather::Place> {
    Some(weather::Place {
        name: w.get("place").to_string(),
        region: w.get("region").to_string(),
        country: w.get("country").to_string(),
        lat: w.get("lat").parse().ok()?,
        lon: w.get("lon").parse().ok()?,
        zone: w.get("zone").to_string(),
    })
    .filter(|p| !p.name.is_empty())
}

fn set_place(w: &mut Widget, p: &weather::Place) {
    w.put("place", &p.name);
    w.put("region", &p.region);
    w.put("country", &p.country);
    w.put("lat", format!("{:.2}", p.lat));
    w.put("lon", format!("{:.2}", p.lon));
    w.put("zone", &p.zone);
}

fn weather_data(w: &Widget, live: Option<&Live>, d: &mut WidgetData) {
    let f = crate::time::region().code == "US";
    let place = place_of(w);
    d.place = place.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "Choose a place in its settings".into()).into();
    let credit = "MET Norway (yr.no)";
    match live.and_then(|l| l.forecast.as_ref()) {
        Some(fc) => {
            d.temp = weather::temperature(fc.temp, f).into();
            d.summary = weather::words(&fc.symbol).into();
            d.icon = weather::icon(&fc.symbol).into();
            let today = crate::time::local(SystemTime::now()).6;
            const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            let days: Vec<DayCast> = fc
                .days
                .iter()
                .map(|day| DayCast {
                    day: if day.offset == 0 { "Today".into() } else { DAYS[((today as i64 + day.offset) % 7) as usize].into() },
                    high: weather::temperature(day.high, f).into(),
                    low: weather::temperature(day.low, f).into(),
                    icon: weather::icon(&day.symbol).into(),
                })
                .collect();
            d.days = ModelRc::new(VecModel::from(days));
            let err = live.map(|l| l.weather_error.as_str()).unwrap_or("");
            d.status = if err.is_empty() { format!("Forecast: {credit}") } else { format!("{err} (from {})", crate::time::clock(UNIX_EPOCH + Duration::from_secs(fc.at))) }.into();
            d.label = format!("Weather in {}: {}, {}", d.place, d.temp, d.summary).into();
        }
        None => {
            d.icon = "cloud".into();
            let err = live.map(|l| l.weather_error.clone()).unwrap_or_default();
            d.status = if place.is_none() { String::new() } else if err.is_empty() { format!("Asking {credit}…") } else { err }.into();
            d.label = format!("Weather in {}", d.place).into();
        }
    }
}

/// `group`: the name of the group the widget shows (its room's, or the
/// first found while none is chosen).
fn sonos_data(w: &Widget, live: Option<&Live>, d: &mut WidgetData, group: Option<String>) {
    let found = group.is_some();
    d.found = found;
    d.room = group.unwrap_or_else(|| w.get("room").to_string()).into();
    if let Some(p) = live.and_then(|l| l.playing.as_ref()) {
        d.title = p.title.clone().into();
        d.artist = p.artist.clone().into();
        d.playing = p.playing;
        d.volume = p.volume as i32;
    }
    if let Some(c) = live.and_then(|l| l.cover.clone()) {
        d.cover = c;
        d.has_cover = true;
    }
    d.status = live.map(|l| l.sonos_error.clone()).unwrap_or_default().into();
    if !found && d.status.is_empty() {
        d.status = "Speakers are found on this network (local network discovery).".into();
    }
    d.label = format!("Sonos {}: {} {}", d.room, d.title, d.artist).into();
}

/// A time zone's city as people say it (Europe/London: London).
fn city_of(zone: &str) -> String {
    zone.rsplit('/').next().unwrap_or(zone).replace('_', " ")
}

/// The computer's own UTC offset now (seconds).
fn local_offset(now: SystemTime) -> i64 {
    let t = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    tm.tm_gmtoff
}

/// "Wake up, 7:00 am Thu" for the next alarm that is on, or "".
fn next_alarm_text(now: SystemTime) -> String {
    let file = crate::clock::store::load();
    let next = file.alarms.iter().filter(|a| a.on).filter_map(|a| crate::clock::store::next_ring(a, now).map(|t| (t, a))).min_by_key(|(t, _)| *t);
    let Some((t, a)) = next else { return String::new() };
    let (_, _, _, h, m, _, wd) = crate::time::local(t);
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let soon = t.duration_since(now).map_or(true, |d| d < Duration::from_secs(20 * 3600));
    format!("{}{}{}", if a.name.is_empty() { String::new() } else { format!("{}, ", a.name) }, crate::time::region().clock(h, m), if soon { String::new() } else { format!(" {}", DAYS[wd as usize]) })
}

/// The busiest GPU's use (amdgpu and some others say it in sysfs); None
/// where the driver doesn't (Intel, NVIDIA's own).
fn gpu_busy() -> Option<f32> {
    let rd = std::fs::read_dir("/sys/class/drm").ok()?;
    rd.flatten().filter_map(|e| std::fs::read_to_string(e.path().join("device/gpu_busy_percent")).ok()).filter_map(|t| t.trim().parse::<f32>().ok()).map(|p| p / 100.0).reduce(f32::max)
}

const HISTORY: usize = 60;

fn push(v: &mut Vec<f32>, x: f32) {
    v.push(x.clamp(0.0, 1.0));
    if v.len() > HISTORY {
        v.remove(0);
    }
}

/// A graph's line on a 100 x 30 grid, newest at the right.
fn graph(v: &[f32]) -> String {
    let step = 100.0 / (HISTORY - 1) as f32;
    let x0 = 100.0 - step * v.len().saturating_sub(1) as f32;
    let mut s = String::new();
    for (i, y) in v.iter().enumerate() {
        s += &format!("{} {:.1} {:.1} ", if i == 0 { "M" } else { "L" }, x0 + step * i as f32, 29.0 - y * 28.0);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_file_round_trip() {
        let mut w = Widget { id: "3".into(), kind: "clock".into(), screen: "HDMI-A-1".into(), x: 40.0, y: 60.0, size: 2, transparency: 35, borderless: true, shadow: false, set: BTreeMap::new() };
        w.put("face", "station");
        w.put("zones", "Europe/London, America/New_York");
        let n = Widget { id: "4".into(), kind: "note".into(), screen: "".into(), x: 0.0, y: 0.0, size: 0, transparency: 100, borderless: false, shadow: true, set: [("colour".to_string(), "pink".to_string())].into() };
        let text = render(&[w.clone(), n.clone()]);
        assert_eq!(parse(&text), vec![w.clone(), n]);
        assert_eq!(w.zones(), ["Europe/London", "America/New_York"]);
        // A later kind (a Quill page) is kept as it is.
        let q = parse("[widget.9]\nkind = quill\npage = C:\\\\Users\\\\me\\\\w.qsp\nx = 10\n");
        assert_eq!(q[0].kind, "quill");
        assert_eq!(q[0].get("page"), "C:\\\\Users\\\\me\\\\w.qsp");
        assert_eq!((q[0].size, q[0].transparency, q[0].shadow), (1, 0, true));
    }

    #[test]
    fn sizes_grow_with_what_is_shown() {
        let mut w = Widget { id: "1".into(), kind: "clock".into(), screen: String::new(), x: 0.0, y: 0.0, size: 1, transparency: 0, borderless: false, shadow: true, set: BTreeMap::new() };
        let plain = w.extent();
        w.put("zones", "Asia/Tokyo");
        assert_eq!(w.extent().1, plain.1 + 18.0);
        w.size = 2;
        assert!(w.extent().0 > plain.0);
        assert_eq!(graph(&[0.0, 1.0]).split_whitespace().count(), 6);
    }
}
