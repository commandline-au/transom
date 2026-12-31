//! Clock (R16): alarms, timers, a stopwatch and the world clock, as
//! Windows' Alarms & Clock.
//!
//! `transom-clock` opens Alarms; `transom-clock alarms | timers | stopwatch
//! | world` opens that page (the desktop's clock widget does). Alarms,
//! timers and cities are kept in `~/Settings/clock.ini` (store.rs); the
//! desktop shell rings alarms and timers from that file whether or not this
//! window is open, so the app only shows and changes it. The file is
//! watched, so what the shell writes back (a once-alarm turned off, a timer
//! that rang) shows at once.
//!
//! The window ticks ten times a second only while the stopwatch runs on
//! its page or a timer runs on the Timers page; otherwise once a second.

pub mod sounds;
pub mod store;
pub mod tz;

use crate::{AlarmRow, CityRow, ClockWindow, LapRow, TimerRow, ZoneChoice};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::process::Child;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::{Alarm, ClockFile, Timer};

const PAGES: [&str; 4] = ["alarms", "timers", "stopwatch", "world"];

#[derive(Default)]
struct Stopwatch {
    /// When it was last started, while it runs.
    since: Option<Instant>,
    /// Time counted before that.
    before: Duration,
    /// The total at each lap, oldest first.
    laps: Vec<Duration>,
}

impl Stopwatch {
    fn elapsed(&self) -> Duration {
        self.before + self.since.map(|s| s.elapsed()).unwrap_or_default()
    }
}

struct App {
    file: ClockFile,
    /// The file's text as last read, so a change can be told from a touch.
    text: String,
    page: usize,
    /// The alarm being edited (None: a new one).
    alarm_id: Option<String>,
    days: [bool; 7],
    /// The snooze lengths offered in the dialog (an odd one from the file
    /// included).
    snoozes: Vec<u32>,
    timer_id: Option<String>,
    sw: Stopwatch,
    preview: Option<Child>,
    /// Parsed zones, read once each.
    zones: HashMap<String, Option<tz::Zone>>,
    /// zone1970.tab, read when the city list is first opened.
    all_cities: Option<Vec<(String, String, String)>>,
    /// The tick's interval now, in milliseconds.
    tick_ms: u64,
    alarms: Rc<VecModel<AlarmRow>>,
    timers: Rc<VecModel<TimerRow>>,
    laps: Rc<VecModel<LapRow>>,
    cities: Rc<VecModel<CityRow>>,
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop_preview();
    }
}

impl App {
    fn reload(&mut self) -> bool {
        let text = std::fs::read_to_string(store::path()).unwrap_or_default();
        if text == self.text && !self.text.is_empty() {
            return false;
        }
        self.file = store::parse(&text);
        self.text = text;
        true
    }

    fn stop_preview(&mut self) {
        if let Some(mut c) = self.preview.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    fn zone(&mut self, name: &str) -> Option<&tz::Zone> {
        self.zones.entry(name.to_string()).or_insert_with(|| tz::Zone::load(name)).as_ref()
    }

    /// How often the window needs redrawing on the page shown.
    fn wanted_tick(&self) -> u64 {
        let now = SystemTime::now();
        let fast = match self.page {
            1 => self.file.timers.iter().any(|t| t.running() && t.remaining(now) > 0.0),
            2 => self.sw.since.is_some(),
            _ => false,
        };
        if fast { 100 } else { 1000 }
    }
}

/// Updates a list's model row by row, so the rows on screen (and the
/// keyboard focus in them) stay when nothing in them changed.
fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    for (i, r) in rows.iter().enumerate() {
        if i < model.row_count() {
            if model.row_data(i).as_ref() != Some(r) {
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

fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// 7:00 and "am" apart (or 07:00 and nothing), as the region writes them.
fn split_clock(h: u32, m: u32) -> (String, String) {
    let s = crate::time::region().clock(h, m);
    match s.split_once(' ') {
        Some((t, ap)) => (t.to_string(), ap.to_string()),
        None => (s, String::new()),
    }
}

/// 00:04:59 (seconds rounded up, so it shows 0:00:01 until it rings).
fn hms(secs: f64) -> String {
    let s = secs.ceil() as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// "1 h 30 min", "45 s": a timer's length in words.
fn length_words(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if m > 0 {
        parts.push(format!("{m} min"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s} s"));
    }
    parts.join(" ")
}

/// 01:23.45, or 1:02:03.45 past an hour: the stopwatch with hundredths.
fn stopwatch_text(d: Duration) -> String {
    let cs = d.as_millis() / 10;
    let (h, m, s, c) = (cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100);
    if h > 0 { format!("{h}:{m:02}:{s:02}.{c:02}") } else { format!("{m:02}:{s:02}.{c:02}") }
}

/// The local offset from UTC (seconds east) at `t`.
fn local_offset(t: i64) -> i64 {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let secs = t as libc::time_t;
    unsafe { libc::localtime_r(&secs, &mut tm) };
    tm.tm_gmtoff as i64
}

/// "Tomorrow, +10 h", "Today, -5 h 30 min", "Today, same time": a city's
/// time beside the local one.
fn difference(now: i64, local_off: i64, city_off: i64) -> String {
    let day = (now + city_off).div_euclid(86400) - (now + local_off).div_euclid(86400);
    let word = match day {
        0 => "Today",
        1 => "Tomorrow",
        -1 => "Yesterday",
        _ => "",
    };
    let d = city_off - local_off;
    let hours = if d == 0 {
        "same time".to_string()
    } else {
        let a = d.abs();
        let (h, m) = (a / 3600, a / 60 % 60);
        let sign = if d > 0 { "+" } else { "-" };
        match (h, m) {
            (0, m) => format!("{sign}{m} min"),
            (h, 0) => format!("{sign}{h} h"),
            (h, m) => format!("{sign}{h} h {m} min"),
        }
    };
    format!("{word}, {hours}")
}

/// The session's own zone (`TZ`, or where /etc/localtime points).
fn local_zone() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':').to_string();
        if !tz.is_empty() {
            return Some(tz);
        }
    }
    std::fs::read_link("/etc/localtime").ok().and_then(|p| p.to_string_lossy().split("zoneinfo/").nth(1).map(str::to_string))
}

/// "UTC+11", "UTC-3:30", "UTC".
fn utc_label(off: i64) -> String {
    if off == 0 {
        return "UTC".into();
    }
    let a = off.abs();
    let sign = if off > 0 { '+' } else { '-' };
    if a % 3600 == 0 { format!("UTC{sign}{}", a / 3600) } else { format!("UTC{sign}{}:{:02}", a / 3600, a / 60 % 60) }
}

fn show_alarms(w: &ClockWindow, app: &mut App) {
    let now = SystemTime::now();
    let mut alarms: Vec<&Alarm> = app.file.alarms.iter().collect();
    alarms.sort_by_key(|a| (a.hour, a.minute, a.id.parse::<u64>().unwrap_or(u64::MAX)));
    let rows = alarms
        .iter()
        .map(|a| {
            let (time, ampm) = split_clock(a.hour, a.minute);
            let rings = store::next_ring(a, now).map(|t| format!("Rings in {}", store::until_text(t.duration_since(now).unwrap_or_default().as_secs()))).unwrap_or_default();
            let name = if a.name.is_empty() { "Alarm".to_string() } else { a.name.clone() };
            AlarmRow { id: a.id.as_str().into(), time: time.into(), ampm: ampm.into(), name: name.into(), days: store::days_label(&a.days).into(), on: a.on, rings: rings.into() }
        })
        .collect();
    sync(&app.alarms, rows);
    let next = match app.file.next_alarm(now) {
        Some((a, t)) => {
            let name = if a.name.is_empty() { "Alarm" } else { a.name.as_str() };
            format!("Next: {name}, in {}", store::until_text(t.duration_since(now).unwrap_or_default().as_secs()))
        }
        None if app.file.alarms.is_empty() => String::new(),
        None => "No alarm is on.".to_string(),
    };
    w.set_next_alarm(next.into());
    w.set_wake_on_battery(app.file.wake_on_battery);
}

fn show_timers(app: &mut App) {
    let now = SystemTime::now();
    let rows = app
        .file
        .timers
        .iter()
        .map(|t| {
            let left = t.remaining(now);
            let name = if t.name.is_empty() { "Timer".to_string() } else { t.name.clone() };
            TimerRow {
                id: t.id.as_str().into(),
                name: name.into(),
                left: hms(left).into(),
                length: length_words(t.seconds).into(),
                // At nought it is ringing (the shell stops it); Start
                // begins it again.
                running: t.running() && left > 0.0,
                paused: t.paused(),
                progress: if t.seconds == 0 { 0.0 } else { (1.0 - left / t.seconds as f64).clamp(0.0, 1.0) as f32 },
            }
        })
        .collect();
    sync(&app.timers, rows);
}

fn show_stopwatch(w: &ClockWindow, app: &mut App) {
    let e = app.sw.elapsed();
    w.set_sw_time(stopwatch_text(e).into());
    w.set_sw_running(app.sw.since.is_some());
    w.set_sw_started(app.sw.since.is_some() || !e.is_zero());
    // Newest first, as Windows lists them.
    let rows = app
        .sw
        .laps
        .iter()
        .enumerate()
        .rev()
        .map(|(i, total)| {
            let prev = if i == 0 { Duration::ZERO } else { app.sw.laps[i - 1] };
            LapRow { number: (i + 1).to_string().into(), lap: stopwatch_text(*total - prev).into(), total: stopwatch_text(*total).into() }
        })
        .collect();
    sync(&app.laps, rows);
}

fn show_world(w: &ClockWindow, app: &mut App) {
    let now = SystemTime::now();
    let now_s = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let local_off = local_offset(now_s);
    let (y, mo, d, h, mi, _, wd) = crate::time::local(now);
    w.set_local_time(crate::time::region().clock(h, mi).into());
    w.set_local_date(format!("{} {}", crate::time::WEEKDAYS[wd as usize], crate::time::region().date(y, mo, d)).into());
    let zone = local_zone().map(|z| format!("{}, {}", tz::city_of(&z), utc_label(local_off))).unwrap_or_else(|| utc_label(local_off));
    w.set_local_zone(zone.into());
    let zones = app.file.cities.clone();
    let rows = zones
        .iter()
        .map(|z| {
            let city = tz::city_of(z);
            match app.zone(z).map(|zone| zone.offset_at(now) as i64) {
                Some(off) => {
                    let t = now_s + off;
                    let (h, m) = ((t.rem_euclid(86400) / 3600) as u32, (t.rem_euclid(3600) / 60) as u32);
                    CityRow { zone: z.as_str().into(), city: city.into(), time: crate::time::region().clock(h, m).into(), diff: difference(now_s, local_off, off).into() }
                }
                None => CityRow { zone: z.as_str().into(), city: city.into(), time: "?".into(), diff: format!("{z}: no such time zone on this computer").into() },
            }
        })
        .collect();
    sync(&app.cities, rows);
}

fn show_page(w: &ClockWindow, app: &mut App) {
    w.set_page(app.page as i32);
    match app.page {
        0 => show_alarms(w, app),
        1 => show_timers(app),
        2 => show_stopwatch(w, app),
        _ => show_world(w, app),
    }
}

/// The cities offered in "Add a city": those matching the search, less
/// those already shown.
fn choices(app: &mut App, search: &str) -> Vec<ZoneChoice> {
    let all = app.all_cities.get_or_insert_with(tz::cities);
    let q = search.trim().to_lowercase();
    all.iter()
        .filter(|(zone, city, cc)| !app.file.cities.contains(zone) && (q.is_empty() || city.to_lowercase().contains(&q) || zone.to_lowercase().contains(&q) || cc.eq_ignore_ascii_case(&q)))
        .map(|(zone, city, cc)| ZoneChoice { zone: zone.as_str().into(), label: if cc.is_empty() { city.as_str().into() } else { format!("{city} ({cc})").into() } })
        .collect()
}

type Shared = Rc<RefCell<App>>;

/// Starts (or restarts) the tick at the interval the page needs.
fn schedule(w: &slint::Weak<ClockWindow>, app: &Shared, timer: &Rc<slint::Timer>) {
    let ms = app.borrow().wanted_tick();
    if timer.running() && app.borrow().tick_ms == ms {
        return;
    }
    app.borrow_mut().tick_ms = ms;
    let (ww, a, t) = (w.clone(), app.clone(), Rc::downgrade(timer));
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(ms), move || {
        let Some(w) = ww.upgrade() else { return };
        let mut app = a.borrow_mut();
        show_page(&w, &mut app);
        // A timer reaching nought slows the tick down again (from outside
        // this callback: a timer isn't restarted from its own).
        if app.wanted_tick() != app.tick_ms {
            drop(app);
            let (ww, a, t) = (ww.clone(), a.clone(), t.clone());
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(t) = t.upgrade() {
                    schedule(&ww, &a, &t);
                }
            });
        }
    });
}

/// Calls `changed` when `~/Settings/clock.ini` is written (the folder is
/// watched: the file is replaced by rename).
fn watch(changed: impl Fn() + 'static) {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use transom_ui::reexports::calloop::{generic::Generic, Interest, Mode, PostAction};
    let p = store::path();
    let Some(dir) = p.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else { return };
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return;
    }
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    if unsafe { libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_DELETE) } < 0 {
        return;
    }
    let _ = transom_ui::loop_handle().insert_source(Generic::new(owned, Interest::READ, Mode::Level), move |_, f, _| {
        let mut buf = [0u8; 4096];
        let mut ours = false;
        loop {
            let n = unsafe { libc::read(f.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
            // Events: wd, mask, cookie, name length, then the name.
            let mut at = 0usize;
            while at + 16 <= n as usize {
                let len = u32::from_ne_bytes(buf[at + 12..at + 16].try_into().unwrap()) as usize;
                let name = &buf[at + 16..(at + 16 + len).min(n as usize)];
                let name = name.split(|b| *b == 0).next().unwrap_or(&[]);
                ours |= name == b"clock.ini";
                at += 16 + len;
            }
        }
        if ours {
            changed();
        }
        Ok(PostAction::Continue)
    });
}

/// For a VM test (`TRANSOM_CLOCK_ECHO=1`): the page and what the file
/// holds, each time either changes.
fn echo(app: &App) {
    if std::env::var_os("TRANSOM_CLOCK_ECHO").is_none() {
        return;
    }
    let alarms: Vec<String> = app.file.alarms.iter().map(|a| format!("{}={}{}", a.id, a.time_text(), if a.on { "" } else { "(off)" })).collect();
    let timers: Vec<String> = app.file.timers.iter().map(|t| format!("{}={}{}", t.id, t.seconds, if t.running() { "(running)" } else if t.paused() { "(paused)" } else { "" })).collect();
    println!("clock: page={} alarms=[{}] timers=[{}] cities=[{}] laps={}", PAGES[app.page], alarms.join(" "), timers.join(" "), app.file.cities.join(" "), app.sw.laps.len());
}

/// Reads the file again after a change and shows it.
fn refresh(w: &ClockWindow, app: &mut App) {
    if app.reload() {
        show_page(w, app);
        echo(app);
    }
}

fn fail(w: &ClockWindow, r: Result<(), String>) {
    if let Err(e) = r {
        w.set_message(format!("That couldn't be saved: {e}").into());
    }
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    let page = match args.first() {
        Some(a) => PAGES.iter().position(|p| a.eq_ignore_ascii_case(p)).ok_or_else(|| format!("no page called '{a}' (alarms, timers, stopwatch or world)"))?,
        None => 0,
    };
    let w = ClockWindow::new().map_err(|e| e.to_string())?;
    let app = Rc::new(RefCell::new(App {
        file: ClockFile::default(),
        text: String::new(),
        page,
        alarm_id: None,
        days: [false; 7],
        snoozes: store::SNOOZES.to_vec(),
        timer_id: None,
        sw: Stopwatch::default(),
        preview: None,
        zones: HashMap::new(),
        all_cities: None,
        tick_ms: 0,
        alarms: Rc::new(VecModel::default()),
        timers: Rc::new(VecModel::default()),
        laps: Rc::new(VecModel::default()),
        cities: Rc::new(VecModel::default()),
    }));
    {
        let mut a = app.borrow_mut();
        refresh(&w, &mut a);
        w.set_alarms(ModelRc::from(a.alarms.clone()));
        w.set_timers(ModelRc::from(a.timers.clone()));
        w.set_laps(ModelRc::from(a.laps.clone()));
        w.set_cities(ModelRc::from(a.cities.clone()));
        let region = crate::time::region();
        w.set_twelve_hour(region.ampm.is_some());
        let (am, pm) = region.ampm.unwrap_or(("am", "pm"));
        w.set_ampm_names(ModelRc::new(VecModel::from(vec![SharedString::from(am), SharedString::from(pm)])));
        w.set_sound_names(ModelRc::new(VecModel::from(sounds::NAMES.iter().map(|n| SharedString::from(n.1)).collect::<Vec<_>>())));
        show_page(&w, &mut a);
    }
    let tick = Rc::new(slint::Timer::default());
    let ww = w.as_weak();
    schedule(&ww, &app, &tick);

    watch({
        let (ww, app, tick) = (ww.clone(), app.clone(), tick.clone());
        move || {
            let Some(w) = ww.upgrade() else { return };
            refresh(&w, &mut app.borrow_mut());
            schedule(&ww, &app, &tick);
        }
    });

    w.on_choose_page({
        let (ww, app, tick) = (ww.clone(), app.clone(), tick.clone());
        move |p| {
            let w = ww.unwrap();
            app.borrow_mut().page = p.clamp(0, 3) as usize;
            show_page(&w, &mut app.borrow_mut());
            echo(&app.borrow());
            schedule(&ww, &app, &tick);
        }
    });

    // Alarms.
    let open_alarm = {
        let (ww, app) = (ww.clone(), app.clone());
        move |id: Option<String>| {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            refresh(&w, &mut a);
            let alarm = id.as_deref().and_then(|id| a.file.alarm(id).cloned()).unwrap_or_else(|| Alarm::new(""));
            let id = id.filter(|id| a.file.alarm(id).is_some());
            a.alarm_id = id;
            a.days = alarm.days;
            let mut snoozes = store::SNOOZES.to_vec();
            if !snoozes.contains(&alarm.snooze) {
                snoozes.push(alarm.snooze);
                snoozes.sort();
            }
            w.set_snooze_names(ModelRc::new(VecModel::from(snoozes.iter().map(|m| SharedString::from(if *m == 0 { "None".to_string() } else { format!("{m} minutes") })).collect::<Vec<_>>())));
            w.set_ed_snooze(snoozes.iter().position(|m| *m == alarm.snooze).unwrap_or(0) as i32);
            a.snoozes = snoozes;
            if w.get_twelve_hour() {
                w.set_ed_hour(if alarm.hour % 12 == 0 { 12 } else { (alarm.hour % 12) as i32 });
                w.set_ed_pm(if alarm.hour >= 12 { 1 } else { 0 });
            } else {
                w.set_ed_hour(alarm.hour as i32);
            }
            w.set_ed_minute(alarm.minute as i32);
            w.set_ed_name(alarm.name.as_str().into());
            w.set_ed_days(ModelRc::new(VecModel::from(alarm.days.to_vec())));
            w.set_ed_sound(store::SOUNDS.iter().position(|s| *s == alarm.sound).unwrap_or(0) as i32);
            w.set_alarm_new(a.alarm_id.is_none());
            w.set_alarm_open(true);
        }
    };
    w.on_add_alarm({
        let open = open_alarm.clone();
        move || open(None)
    });
    w.on_edit_alarm(move |id| open_alarm(Some(id.to_string())));
    w.on_toggle_day({
        let (ww, app) = (ww.clone(), app.clone());
        move |i| {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            if let Some(d) = a.days.get_mut(i as usize) {
                *d = !*d;
            }
            w.set_ed_days(ModelRc::new(VecModel::from(a.days.to_vec())));
        }
    });
    w.on_preview_sound({
        let (ww, app) = (ww.clone(), app.clone());
        move || {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            a.stop_preview();
            let name = store::SOUNDS.get(w.get_ed_sound() as usize).copied().unwrap_or("chimes");
            a.preview = sounds::play(name, 1);
            if a.preview.is_none() {
                w.set_message("The sound couldn't be played (pw-play didn't start).".into());
            }
        }
    });
    w.on_save_alarm({
        let (ww, app) = (ww.clone(), app.clone());
        move || {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            a.stop_preview();
            refresh(&w, &mut a);
            let hour = if w.get_twelve_hour() { (w.get_ed_hour().clamp(1, 12) as u32 % 12) + if w.get_ed_pm() == 1 { 12 } else { 0 } } else { w.get_ed_hour().clamp(0, 23) as u32 };
            let id = a.alarm_id.clone().unwrap_or_else(|| a.file.new_alarm_id());
            let name = w.get_ed_name().trim().to_string();
            let alarm = Alarm {
                id,
                name: if name.is_empty() { "Alarm".into() } else { name },
                hour,
                minute: w.get_ed_minute().clamp(0, 59) as u32,
                days: a.days,
                sound: store::SOUNDS.get(w.get_ed_sound() as usize).copied().unwrap_or("chimes").to_string(),
                snooze: a.snoozes.get(w.get_ed_snooze() as usize).copied().unwrap_or(0),
                // Saving an alarm turns it on, as on Windows.
                on: true,
            };
            fail(&w, store::save_alarm(&alarm));
            w.set_alarm_open(false);
            refresh(&w, &mut a);
        }
    });
    w.on_delete_alarm({
        let (ww, app) = (ww.clone(), app.clone());
        move || {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            if let Some(id) = a.alarm_id.clone() {
                fail(&w, store::remove_alarm(&id));
            }
            refresh(&w, &mut a);
        }
    });
    w.on_toggle_alarm({
        let (ww, app) = (ww.clone(), app.clone());
        move |id, on| {
            let w = ww.unwrap();
            fail(&w, store::set_alarm_on(&id, on));
            refresh(&w, &mut app.borrow_mut());
        }
    });

    w.on_set_wake({
        let (ww, app) = (ww.clone(), app.clone());
        move |on| {
            let w = ww.unwrap();
            fail(&w, store::set_wake_on_battery(on));
            refresh(&w, &mut app.borrow_mut());
        }
    });

    // Timers.
    let open_timer = {
        let (ww, app) = (ww.clone(), app.clone());
        move |id: Option<String>| {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            refresh(&w, &mut a);
            let n = a.file.timers.len() + 1;
            let t = id.as_deref().and_then(|id| a.file.timer(id).cloned()).unwrap_or_else(|| Timer::new("", &format!("Timer {n}"), 300));
            let id = id.filter(|id| a.file.timer(id).is_some());
            a.timer_id = id;
            w.set_tm_name(t.name.as_str().into());
            w.set_tm_hours((t.seconds / 3600).min(99) as i32);
            w.set_tm_minutes((t.seconds / 60 % 60) as i32);
            w.set_tm_seconds((t.seconds % 60) as i32);
            w.set_timer_new(a.timer_id.is_none());
            w.set_timer_open(true);
        }
    };
    w.on_add_timer({
        let open = open_timer.clone();
        move || open(None)
    });
    w.on_edit_timer(move |id| open_timer(Some(id.to_string())));
    w.on_save_timer({
        let (ww, app, tick) = (ww.clone(), app.clone(), tick.clone());
        move || {
            let w = ww.unwrap();
            let secs = w.get_tm_hours().max(0) as u64 * 3600 + w.get_tm_minutes().max(0) as u64 * 60 + w.get_tm_seconds().max(0) as u64;
            if secs == 0 {
                return;
            }
            {
                let mut a = app.borrow_mut();
                refresh(&w, &mut a);
                let name = w.get_tm_name().trim().to_string();
                let t = match a.timer_id.as_deref().and_then(|id| a.file.timer(id)) {
                    // Only renamed: it carries on; a new length starts it afresh.
                    Some(old) if old.seconds == secs => Timer { name, ..old.clone() },
                    Some(old) => Timer::new(&old.id, &name, secs),
                    None => Timer::new(&a.file.new_timer_id(), &name, secs),
                };
                let t = if t.name.is_empty() { Timer { name: "Timer".into(), ..t } } else { t };
                fail(&w, store::save_timer(&t));
                w.set_timer_open(false);
                refresh(&w, &mut a);
            }
            schedule(&ww, &app, &tick);
        }
    });
    w.on_delete_timer({
        let (ww, app) = (ww.clone(), app.clone());
        move || {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            if let Some(id) = a.timer_id.clone() {
                fail(&w, store::remove_timer(&id));
            }
            refresh(&w, &mut a);
        }
    });
    w.on_timer_start({
        let (ww, app, tick) = (ww.clone(), app.clone(), tick.clone());
        move |id| {
            let w = ww.unwrap();
            {
                let mut a = app.borrow_mut();
                refresh(&w, &mut a);
                if let Some(t) = a.file.timer(&id) {
                    // Paused: what was left; otherwise (stopped, or rung
                    // and not yet cleared) its full length.
                    let left = if t.paused() { t.left.unwrap_or(t.seconds) } else { t.seconds };
                    let ends = (unix_now() + left as f64).round() as u64;
                    fail(&w, store::set_timer_state(&id, Some(ends), None));
                }
                refresh(&w, &mut a);
            }
            schedule(&ww, &app, &tick);
        }
    });
    w.on_timer_pause({
        let (ww, app, tick) = (ww.clone(), app.clone(), tick.clone());
        move |id| {
            let w = ww.unwrap();
            {
                let mut a = app.borrow_mut();
                refresh(&w, &mut a);
                if let Some(t) = a.file.timer(&id) {
                    let left = t.remaining(SystemTime::now()).round() as u64;
                    fail(&w, if left == 0 { store::set_timer_state(&id, None, None) } else { store::set_timer_state(&id, None, Some(left)) });
                }
                refresh(&w, &mut a);
            }
            schedule(&ww, &app, &tick);
        }
    });
    w.on_timer_reset({
        let (ww, app, tick) = (ww.clone(), app.clone(), tick.clone());
        move |id| {
            let w = ww.unwrap();
            fail(&w, store::set_timer_state(&id, None, None));
            refresh(&w, &mut app.borrow_mut());
            schedule(&ww, &app, &tick);
        }
    });

    // Stopwatch.
    w.on_sw_start_pause({
        let (ww, app, tick) = (ww.clone(), app.clone(), tick.clone());
        move || {
            let w = ww.unwrap();
            {
                let mut a = app.borrow_mut();
                match a.sw.since.take() {
                    Some(s) => a.sw.before += s.elapsed(),
                    None => a.sw.since = Some(Instant::now()),
                }
                show_stopwatch(&w, &mut a);
            }
            schedule(&ww, &app, &tick);
        }
    });
    w.on_sw_lap({
        let (ww, app) = (ww.clone(), app.clone());
        move || {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            let e = a.sw.elapsed();
            a.sw.laps.push(e);
            show_stopwatch(&w, &mut a);
            echo(&a);
        }
    });
    w.on_sw_reset({
        let (ww, app, tick) = (ww.clone(), app.clone(), tick.clone());
        move || {
            let w = ww.unwrap();
            {
                let mut a = app.borrow_mut();
                a.sw = Stopwatch::default();
                show_stopwatch(&w, &mut a);
            }
            schedule(&ww, &app, &tick);
        }
    });

    // World clock.
    w.on_open_cities({
        let (ww, app) = (ww.clone(), app.clone());
        move || {
            let w = ww.unwrap();
            let c = choices(&mut app.borrow_mut(), "");
            w.set_search("".into());
            w.set_choices(ModelRc::new(VecModel::from(c)));
            w.set_city_open(true);
        }
    });
    w.on_search_changed({
        let (ww, app) = (ww.clone(), app.clone());
        move |s| {
            let w = ww.unwrap();
            let c = choices(&mut app.borrow_mut(), &s);
            w.set_choices(ModelRc::new(VecModel::from(c)));
        }
    });
    w.on_add_city({
        let (ww, app) = (ww.clone(), app.clone());
        move |zone| {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            refresh(&w, &mut a);
            let mut cities = a.file.cities.clone();
            if !cities.iter().any(|c| c == zone.as_str()) {
                cities.push(zone.to_string());
                fail(&w, store::set_cities(&cities));
            }
            refresh(&w, &mut a);
        }
    });
    w.on_remove_city({
        let (ww, app) = (ww.clone(), app.clone());
        move |zone| {
            let w = ww.unwrap();
            let mut a = app.borrow_mut();
            refresh(&w, &mut a);
            let cities: Vec<String> = a.file.cities.iter().filter(|c| c.as_str() != zone.as_str()).cloned().collect();
            fail(&w, store::set_cities(&cities));
            refresh(&w, &mut a);
        }
    });

    w.on_dialog_closed({
        let app = app.clone();
        move || app.borrow_mut().stop_preview()
    });

    w.run().map_err(|e| e.to_string())?;
    tick.stop();
    app.borrow_mut().stop_preview();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(hms(299.2), "00:05:00");
        assert_eq!(hms(0.0), "00:00:00");
        assert_eq!(hms(3661.0), "01:01:01");
        assert_eq!(length_words(300), "5 min");
        assert_eq!(length_words(5400), "1 h 30 min");
        assert_eq!(length_words(45), "45 s");
        assert_eq!(stopwatch_text(Duration::from_millis(83_456)), "01:23.45");
        assert_eq!(stopwatch_text(Duration::from_millis(3_723_450)), "1:02:03.45");
        assert_eq!(utc_label(11 * 3600), "UTC+11");
        assert_eq!(utc_label(-(3 * 3600 + 1800)), "UTC-3:30");
    }

    #[test]
    fn city_differences() {
        // Noon UTC; here UTC+11 (11 pm), London +0, New York -5, Auckland +13.
        let noon = 1_797_336_000 - 1_797_336_000 % 86400 + 12 * 3600;
        assert_eq!(difference(noon, 11 * 3600, 0), "Today, -11 h");
        assert_eq!(difference(noon, 11 * 3600, 13 * 3600), "Tomorrow, +2 h");
        assert_eq!(difference(noon, 0, -5 * 3600), "Today, -5 h");
        assert_eq!(difference(noon - 11 * 3600, 0, -5 * 3600), "Yesterday, -5 h");
        assert_eq!(difference(noon, 3600, 3600), "Today, same time");
        assert_eq!(difference(noon, 5 * 3600 + 1800, 0), "Today, -5 h 30 min");
    }
}
