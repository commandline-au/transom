//! Speakers (R16, roadmap step 17): Sonos speakers on the home network,
//! controlled from this computer as Sonos' own apps do on the local network
//! (src/sonos.rs): the rooms and their groups, what plays and where in it,
//! shuffle and repeat, the group's volume and each room's own, rooms put
//! into and taken out of a group, the queue (played from any track,
//! tracks taken out, cleared, kept as a Sonos playlist), Sonos Favourites,
//! Sonos playlists and the music library (browsed and searched), each
//! played now, next, at the queue's end or in place of the queue.
//!
//! `transom-speakers [ROOM]` opens with that room's group chosen (the Sonos
//! widget opens it so).
//!
//! Nothing is asked of a speaker on the window's thread: each question runs
//! on a thread of its own and its answer comes back to the window. While
//! the window is open it asks the chosen group what plays every 2 s (the
//! position counts on between), every group's line every 6 s and the
//! groups themselves every 15 s.

use crate::sonos::{self, Entry, Group, How, Playing, Position};
use crate::{EntryRow, RoomRow, SpeakerRow, SpeakersWindow};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Each tab's own top: the queue, Sonos Favourites, Sonos playlists, the
/// music library.
const TOPS: [&str; 4] = ["Q:0", "FV:2", "SQ:", "A:"];
/// Lines asked of a list at most (a long queue shows its first ones).
const MOST: u32 = 500;
/// After the volume (or a room's) is moved by hand, answers from the
/// speakers don't move it back for this long.
const HANDS_OFF: Duration = Duration::from_secs(4);

/// What the chosen group plays, as last heard.
#[derive(Debug, Clone, Default)]
struct Now {
    playing: Playing,
    pos: Position,
    shuffle: bool,
    repeat: u8,
    muted: bool,
    /// Each of its rooms: (uuid, volume, muted).
    rooms: Vec<(String, u32, bool)>,
}

struct App {
    w: Weak<SpeakersWindow>,
    groups: Vec<Group>,
    /// A speaker that answered: the groups are asked of it.
    any: Option<String>,
    /// The chosen group's coordinator; the room asked for at the start.
    chosen: Option<String>,
    want_room: Option<String>,
    /// Each group's line: coordinator uuid -> (line, playing).
    lines: HashMap<String, (String, bool)>,
    now: Now,
    heard: Instant,
    touched: Option<Instant>,
    cover_url: String,
    /// Tries at the cover so far (a slow one is tried again, up to 3).
    cover_tries: u32,
    tab: usize,
    /// Each tab's opened containers: (id, title).
    path: [Vec<(String, String)>; 4],
    entries: Vec<Entry>,
    /// What the list shows (tab, id, search): a late answer for another
    /// list is dropped.
    asked: String,
    search: String,
    /// The queue's track when the queue was last read.
    queue_track: u32,
    seconds: u64,
    busy_state: bool,
    busy_lines: bool,
    busy_groups: bool,
    rooms_model: Rc<VecModel<RoomRow>>,
    speakers_model: Rc<VecModel<SpeakerRow>>,
    entries_model: Rc<VecModel<EntryRow>>,
    volume_to: Option<u32>,
    room_to: HashMap<String, u32>,
    debounce: Timer,
    search_timer: Timer,
    status: String,
    /// When the status was said: it goes after a while.
    said: Instant,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.borrow_mut().as_mut().map(f))
}

/// A question for the speakers on a thread of its own; `then` gets the
/// answer on the window's thread (if the window is still open).
fn work<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
    std::thread::spawn(move || {
        let r = job();
        let _ = slint::invoke_from_event_loop(move || {
            with(|a| then(a, r));
        });
    });
}

/// "0:03:12" -> "3:12" (hours only when there are some).
fn clock_text(s: u32) -> String {
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A group's line in the rooms list.
fn line_of(p: &Playing) -> String {
    match (p.title.is_empty(), p.artist.is_empty()) {
        (true, true) => "Nothing playing".into(),
        (true, false) => p.artist.clone(),
        (false, true) => p.title.clone(),
        (false, false) => format!("{} · {}", p.title, p.artist),
    }
}

impl App {
    fn group(&self) -> Option<&Group> {
        let c = self.chosen.as_ref()?;
        self.groups.iter().find(|g| &g.coordinator.uuid == c)
    }

    fn lead(&self) -> Option<(String, String)> {
        self.group().map(|g| (g.coordinator.addr.clone(), g.coordinator.uuid.clone()))
    }

    fn say(&mut self, text: String) {
        self.status = text;
        self.said = Instant::now();
        if let Some(w) = self.w.upgrade() {
            w.set_status(self.status.clone().into());
        }
    }

    fn hands_off(&self) -> bool {
        self.touched.is_some_and(|t| t.elapsed() < HANDS_OFF)
    }

    // ---- Finding the speakers and their groups -------------------------

    fn discover(&mut self) {
        if self.busy_groups {
            return;
        }
        self.busy_groups = true;
        if self.groups.is_empty() {
            self.say("Looking for speakers…".into());
        }
        work(
            || {
                for (_, addr) in sonos::discover() {
                    if let Ok(g) = sonos::groups(&addr) {
                        return Ok((addr, g));
                    }
                }
                Err("No Sonos speakers answered on this network.".to_string())
            },
            |a, r| a.got_groups(r),
        );
    }

    fn ask_groups(&mut self) {
        let Some(addr) = self.any.clone() else { return self.discover() };
        if self.busy_groups {
            return;
        }
        self.busy_groups = true;
        work(move || sonos::groups(&addr).map(|g| (addr, g)), |a, r| a.got_groups(r));
    }

    fn got_groups(&mut self, r: Result<(String, Vec<Group>), String>) {
        self.busy_groups = false;
        let (addr, groups) = match r {
            Ok(x) if !x.1.is_empty() => x,
            Ok(_) => return self.say("No Sonos speakers answered on this network.".into()),
            Err(e) => {
                // The speaker asked before has gone: look again.
                if self.any.take().is_some() {
                    return self.discover();
                }
                return self.say(e);
            }
        };
        if self.status == "Looking for speakers…" || self.status.starts_with("No Sonos speakers") {
            self.say(String::new());
        }
        self.any = Some(addr);
        // The chosen room's group again (it may have joined another, or
        // another room may lead it now).
        let room = self.group().map(|g| g.coordinator.room.clone()).or_else(|| self.want_room.take());
        let before = self.chosen.clone();
        self.groups = groups;
        let found = room.as_ref().and_then(|r| self.groups.iter().find(|g| g.speakers.iter().any(|s| s.room.eq_ignore_ascii_case(r)))).or(self.groups.first());
        self.chosen = found.map(|g| g.coordinator.uuid.clone());
        self.show_rooms();
        if self.chosen != before {
            self.chosen_changed();
        } else {
            self.show_speakers();
        }
        if self.lines.is_empty() {
            self.ask_lines();
        }
    }

    fn choose(&mut self, i: usize) {
        let Some(g) = self.groups.get(i) else { return };
        if self.chosen.as_ref() == Some(&g.coordinator.uuid) {
            return;
        }
        self.chosen = Some(g.coordinator.uuid.clone());
        self.show_rooms();
        self.chosen_changed();
    }

    fn chosen_changed(&mut self) {
        self.now = Now::default();
        self.cover_url.clear();
        self.queue_track = 0;
        if let Some(w) = self.w.upgrade() {
            w.set_has_cover(false);
            w.set_chosen(-1);
        }
        self.show_now();
        self.show_speakers();
        self.ask_state();
        self.load_list();
    }

    fn show_rooms(&mut self) {
        let rows: Vec<RoomRow> = self
            .groups
            .iter()
            .map(|g| {
                let (line, playing) = self.lines.get(&g.coordinator.uuid).cloned().unwrap_or_default();
                RoomRow { name: g.name().into(), line: line.into(), playing }
            })
            .collect();
        if self.rooms_model.iter().collect::<Vec<_>>() != rows {
            self.rooms_model.set_vec(rows);
        }
        let at = self.chosen.as_ref().and_then(|c| self.groups.iter().position(|g| &g.coordinator.uuid == c)).map_or(-1, |i| i as i32);
        if let Some(w) = self.w.upgrade() {
            w.set_room(at);
        }
    }

    /// Every room of the household, ticked when in the chosen group.
    fn show_speakers(&mut self) {
        if self.hands_off() {
            return;
        }
        let Some(g) = self.group() else { return };
        let mut rows: Vec<SpeakerRow> = Vec::new();
        for s in self.groups.iter().flat_map(|g| g.speakers.iter()) {
            let here = g.speakers.iter().any(|m| m.uuid == s.uuid);
            let (volume, muted) = self.now.rooms.iter().find(|r| r.0 == s.uuid).map_or((0, false), |r| (r.1, r.2));
            rows.push(SpeakerRow { room: s.room.clone().into(), volume: volume as i32, muted, here, lead: s.uuid == g.coordinator.uuid });
        }
        rows.sort_by(|a, b| a.room.cmp(&b.room));
        if self.speakers_model.iter().collect::<Vec<_>>() != rows {
            self.speakers_model.set_vec(rows);
        }
    }

    // ---- What plays ---------------------------------------------------

    fn ask_state(&mut self) {
        let Some(g) = self.group().cloned() else { return };
        if self.busy_state {
            return;
        }
        self.busy_state = true;
        let uuid = g.coordinator.uuid.clone();
        work(
            move || {
                let addr = &g.coordinator.addr;
                let playing = sonos::playing(addr)?;
                let pos = sonos::position(addr).unwrap_or_default();
                let (shuffle, repeat) = sonos::play_mode(addr).unwrap_or_default();
                let muted = sonos::group_mute(addr).unwrap_or(false);
                let rooms = g.speakers.iter().map(|s| { let (v, m) = sonos::room_volume(&s.addr).unwrap_or((0, false)); (s.uuid.clone(), v, m) }).collect();
                Ok::<_, String>(Now { playing, pos, shuffle, repeat, muted, rooms })
            },
            move |a, r| a.got_state(&uuid, r),
        );
    }

    fn got_state(&mut self, uuid: &str, r: Result<Now, String>) {
        self.busy_state = false;
        if self.chosen.as_deref() != Some(uuid) {
            return;
        }
        match r {
            Ok(now) => {
                let track = now.pos.track;
                self.lines.insert(uuid.to_string(), (line_of(&now.playing), now.playing.playing));
                self.now = now;
                self.heard = Instant::now();
                self.show_rooms();
                self.show_now();
                self.show_speakers();
                if self.tab == 0 && track != self.queue_track {
                    self.load_list();
                }
            }
            Err(e) => {
                let room = self.group().map(|g| g.coordinator.room.clone()).unwrap_or_default();
                self.say(format!("{room} didn't answer: {e}"));
                // It may have left the household, or another room leads it now.
                self.ask_groups();
            }
        }
    }

    fn show_now(&mut self) {
        let Some(w) = self.w.upgrade() else { return };
        let p = &self.now.playing;
        w.set_track_title(p.title.clone().into());
        w.set_artist(p.artist.clone().into());
        w.set_album(p.album.clone().into());
        w.set_playing(p.playing);
        w.set_shuffle(self.now.shuffle);
        w.set_repeat(self.now.repeat as i32);
        w.set_modes(self.now.pos.on_queue);
        w.set_muted(self.now.muted);
        if !self.hands_off() {
            w.set_volume(p.volume as f32);
        }
        self.show_position(&w);
        if p.art != self.cover_url {
            if !self.cover_url.is_empty() || p.art.is_empty() {
                self.cover_tries = 0;
            }
            self.cover_url = p.art.clone();
            self.cover_tries += 1;
            w.set_has_cover(false);
            if !p.art.is_empty() {
                let url = p.art.clone();
                work(
                    move || sonos::cover_sized(&url, 272).map(|img| (url, img)),
                    |a, r| {
                        let Some((url, img)) = r else {
                            // Asked again at the next answer, a few times.
                            if a.cover_tries < 3 {
                                a.cover_url.clear();
                            }
                            return;
                        };
                        if url != a.cover_url {
                            return;
                        }
                        a.cover_tries = 0;
                        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(img.as_raw(), img.width(), img.height());
                        if let Some(w) = a.w.upgrade() {
                            w.set_cover(slint::Image::from_rgba8(buf));
                            w.set_has_cover(true);
                        }
                    },
                );
            }
        }
        if self.tab == 0 {
            self.mark_current();
        }
    }

    /// Where in the track, counted on from the last answer while it plays.
    fn show_position(&self, w: &SpeakersWindow) {
        let pos = self.now.pos;
        let gone = if self.now.playing.playing { self.heard.elapsed().as_secs() as u32 } else { 0 };
        let at = if pos.length > 0 { (pos.at + gone).min(pos.length) } else { pos.at + gone };
        w.set_length(pos.length as i32);
        w.set_at(at as i32);
        w.set_at_text(if pos.length > 0 || at > 0 { clock_text(at) } else { String::new() }.into());
        w.set_length_text(if pos.length > 0 { clock_text(pos.length) } else { String::new() }.into());
    }

    fn ask_lines(&mut self) {
        if self.busy_lines || self.groups.is_empty() {
            return;
        }
        self.busy_lines = true;
        let leads: Vec<(String, String)> = self.groups.iter().map(|g| (g.coordinator.uuid.clone(), g.coordinator.addr.clone())).collect();
        work(
            move || leads.into_iter().filter_map(|(uuid, addr)| sonos::playing(&addr).ok().map(|p| (uuid, (line_of(&p), p.playing)))).collect::<Vec<_>>(),
            |a, lines| {
                a.busy_lines = false;
                for (uuid, l) in lines {
                    a.lines.insert(uuid, l);
                }
                a.show_rooms();
            },
        );
    }

    fn tick(&mut self) {
        self.seconds += 1;
        if !self.status.is_empty() && !self.groups.is_empty() && self.said.elapsed() > Duration::from_secs(10) {
            self.say(String::new());
        }
        if let Some(w) = self.w.upgrade() {
            self.show_position(&w);
        }
        if self.groups.is_empty() {
            if self.seconds % 10 == 0 {
                self.discover();
            }
            return;
        }
        if self.seconds % 2 == 0 {
            self.ask_state();
        }
        if self.seconds % 6 == 0 {
            self.ask_lines();
        }
        if self.seconds % 15 == 0 {
            self.ask_groups();
        }
        if self.tab == 0 && self.seconds % 20 == 0 {
            self.load_list();
        }
    }

    // ---- Doing things --------------------------------------------------

    /// Something done to the chosen group; its state asked again after.
    fn tell(&mut self, job: impl FnOnce(&str, &str) -> Result<(), String> + Send + 'static, done: Option<String>, reload: bool) {
        let Some((addr, uuid)) = self.lead() else { return };
        work(
            move || job(&addr, &uuid),
            move |a, r| {
                match r {
                    Ok(()) => {
                        if let Some(d) = done {
                            a.say(d);
                        }
                    }
                    Err(e) => a.say(format!("That didn't work: {e}")),
                }
                a.busy_state = false;
                a.ask_state();
                if reload && a.tab == 0 {
                    a.load_list();
                }
            },
        );
    }

    fn control(&mut self, what: &str) {
        let (shuffle, repeat) = (self.now.shuffle, self.now.repeat);
        match what {
            "play" | "pause" => {
                self.now.playing.playing = what == "play";
                self.heard = Instant::now();
                self.show_now();
                let what = what.to_string();
                self.tell(move |addr, _| sonos::command(addr, &what), None, false);
            }
            "next" | "previous" => {
                let what = what.to_string();
                self.tell(move |addr, _| sonos::command(addr, &what), None, false);
            }
            "shuffle" => {
                self.now.shuffle = !shuffle;
                self.show_now();
                self.tell(move |addr, _| sonos::set_play_mode(addr, !shuffle, repeat), None, true);
            }
            "repeat" => {
                let next = (repeat + 1) % 3;
                self.now.repeat = next;
                self.show_now();
                self.tell(move |addr, _| sonos::set_play_mode(addr, shuffle, next), None, false);
            }
            _ => {}
        }
    }

    fn seek(&mut self, to: u32) {
        self.now.pos.at = to;
        self.heard = Instant::now();
        if let Some(w) = self.w.upgrade() {
            self.show_position(&w);
        }
        self.tell(move |addr, _| sonos::seek(addr, to), None, false);
    }

    /// The volume moved: sent once it rests for a moment.
    fn volume_moved(&mut self, v: f32) {
        self.touched = Some(Instant::now());
        self.volume_to = Some(v.round().clamp(0.0, 100.0) as u32);
        self.debounce_send();
    }

    fn room_volume(&mut self, i: usize, v: f32) {
        self.touched = Some(Instant::now());
        let Some(row) = self.speakers_model.row_data(i) else { return };
        let Some(s) = self.groups.iter().flat_map(|g| g.speakers.iter()).find(|s| s.room == row.room.as_str()) else { return };
        self.room_to.insert(s.addr.clone(), v.round().clamp(0.0, 100.0) as u32);
        self.debounce_send();
    }

    fn debounce_send(&mut self) {
        self.debounce.start(TimerMode::SingleShot, Duration::from_millis(250), || {
            with(|a| {
                let group = a.volume_to.take();
                let rooms: Vec<(String, u32)> = a.room_to.drain().collect();
                let Some((addr, _)) = a.lead() else { return };
                work(
                    move || {
                        let mut err = None;
                        if let Some(v) = group {
                            err = sonos::command(&addr, &format!("volume:{v}")).err();
                        }
                        for (room, v) in rooms {
                            if let Err(e) = sonos::set_room_volume(&room, v) {
                                err = Some(e);
                            }
                        }
                        err
                    },
                    |a, err| {
                        if let Some(e) = err {
                            a.say(format!("The volume didn't change: {e}"));
                        }
                    },
                );
            });
        });
    }

    fn mute(&mut self, on: bool) {
        self.now.muted = on;
        self.show_now();
        self.tell(move |addr, _| sonos::set_group_mute(addr, on), None, false);
    }

    fn room_mute(&mut self, i: usize, on: bool) {
        let Some(row) = self.speakers_model.row_data(i) else { return };
        let Some(addr) = self.groups.iter().flat_map(|g| g.speakers.iter()).find(|s| s.room == row.room.as_str()).map(|s| s.addr.clone()) else { return };
        self.touched = None;
        self.tell(move |_, _| sonos::set_mute(&addr, on), None, false);
    }

    /// A room put into the chosen group, or taken out (it then plays on
    /// its own).
    fn room_here(&mut self, i: usize, on: bool) {
        let Some(row) = self.speakers_model.row_data(i) else { return };
        let Some(s) = self.groups.iter().flat_map(|g| g.speakers.iter()).find(|s| s.room == row.room.as_str()).cloned() else { return };
        let room = s.room.clone();
        let Some((_, lead)) = self.lead() else { return };
        work(
            move || {
                let r = if on { sonos::join(&s.addr, &lead) } else { sonos::leave(&s.addr) };
                // The household takes a moment to tell its new groups.
                std::thread::sleep(Duration::from_millis(800));
                r
            },
            move |a, r| {
                if let Err(e) = r {
                    a.say(format!("{room} {}: {e}", if on { "didn't join" } else { "didn't leave" }));
                }
                a.touched = None;
                a.ask_groups();
            },
        );
    }

    // ---- The lists -----------------------------------------------------

    fn choose_tab(&mut self, t: usize) {
        self.tab = t.min(3);
        if let Some(w) = self.w.upgrade() {
            w.set_tab(self.tab as i32);
            w.set_chosen(-1);
        }
        self.load_list();
    }

    fn load_list(&mut self) {
        let Some((addr, _)) = self.lead() else { return };
        let tab = self.tab;
        let searching = tab == 3 && !self.search.trim().is_empty();
        let id = self.path[tab].last().map_or(TOPS[tab].to_string(), |p| p.0.clone());
        let asked = format!("{tab}|{id}|{}", if searching { self.search.trim() } else { "" });
        let same = asked == self.asked;
        self.asked = asked.clone();
        if let Some(w) = self.w.upgrade() {
            let where_ = if searching { format!("Searching for “{}”", self.search.trim()) } else { self.path[tab].iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(" › ") };
            w.set_where(where_.into());
            w.set_can_up(!searching && !self.path[tab].is_empty());
            if !same {
                w.set_chosen(-1);
            }
        }
        let words = self.search.trim().to_string();
        let top = self.path[tab].is_empty();
        work(
            move || -> Result<Vec<Entry>, String> {
                if searching {
                    let mut out = Vec::new();
                    for (kind, what) in [("ALBUMARTIST", "Artist"), ("ALBUM", "Album"), ("TRACKS", "Track")] {
                        let (mut e, _) = sonos::browse(&addr, &sonos::search_id(kind, &words), 0, 40)?;
                        for x in &mut e {
                            x.detail = if x.detail.is_empty() { what.to_string() } else { format!("{what} · {}", x.detail) };
                        }
                        out.extend(e);
                    }
                    return Ok(out);
                }
                let mut out = Vec::new();
                loop {
                    let (e, total) = sonos::browse(&addr, &id, out.len() as u32, 100)?;
                    let got = e.len();
                    out.extend(e);
                    if got == 0 || out.len() as u32 >= total.min(MOST) {
                        break;
                    }
                }
                // The library's top: its headings, and the shared folders.
                if tab == 3 && top {
                    for e in &mut out {
                        e.uri.clear();
                    }
                    out.push(Entry { id: "S:".into(), title: "Folders".into(), class: "object.container".into(), ..Default::default() });
                }
                Ok(out)
            },
            move |a, r| {
                if a.asked != asked {
                    return;
                }
                match r {
                    Ok(e) => a.entries = e,
                    Err(err) => {
                        a.entries.clear();
                        a.say(format!("The list didn't come: {err}"));
                    }
                }
                if tab == 0 {
                    a.queue_track = a.now.pos.track;
                }
                a.show_list(searching);
            },
        );
    }

    fn show_list(&mut self, searching: bool) {
        let tab = self.tab;
        let rows: Vec<EntryRow> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let kind = if tab == 1 && e.uri.is_empty() {
                    "shortcut"
                } else if e.is_stream() {
                    "stream"
                } else if e.is_container() {
                    "folder"
                } else {
                    "track"
                };
                let detail = if kind == "shortcut" { "Opens only in Sonos' app".to_string() } else { e.detail.clone() };
                EntryRow {
                    number: if tab == 0 { (i + 1).to_string().into() } else { SharedString::new() },
                    title: e.title.clone().into(),
                    detail: detail.into(),
                    kind: kind.into(),
                    playable: !e.uri.is_empty(),
                    // A favourite stands for something: it is played, not opened.
                    opens: e.is_container() && tab != 1 && tab != 0,
                    current: tab == 0 && self.now.pos.on_queue && self.now.pos.track as usize == i + 1,
                }
            })
            .collect();
        self.entries_model.set_vec(rows);
        if let Some(w) = self.w.upgrade() {
            let empty = match tab {
                0 => "The queue is empty. Play an album, a playlist or tracks from the other tabs, or add them to the queue.",
                1 => "No Sonos Favourites yet. In Sonos' app, add a station, a playlist or an album to your favourites: it shows here.",
                2 => "No Sonos playlists yet. Keep a queue as one (Save as a playlist), or make one in Sonos' app.",
                _ if searching => "Nothing in the music library matches.",
                _ => "The music library is empty. In Sonos' app (Settings, Music library), add a shared folder of music.",
            };
            w.set_empty(empty.into());
        }
    }

    /// The queue's line for what plays now.
    fn mark_current(&mut self) {
        for i in 0..self.entries_model.row_count() {
            let Some(mut r) = self.entries_model.row_data(i) else { continue };
            let current = self.now.pos.on_queue && self.now.pos.track as usize == i + 1;
            if r.current != current {
                r.current = current;
                self.entries_model.set_row_data(i, r);
            }
        }
    }

    fn open(&mut self, i: usize) {
        let Some(e) = self.entries.get(i).cloned() else { return };
        let searching = self.tab == 3 && !self.search.trim().is_empty();
        if self.tab == 0 {
            return self.act(i, "play");
        }
        if e.is_container() && self.tab != 1 {
            if searching {
                // A search's find opened: from the library's top.
                self.search.clear();
                if let Some(w) = self.w.upgrade() {
                    w.set_search(SharedString::new());
                }
                self.path[3].clear();
            }
            self.path[self.tab].push((e.id.clone(), e.title.clone()));
            return self.load_list();
        }
        if !e.uri.is_empty() {
            self.act(i, "now");
        }
    }

    fn act(&mut self, i: usize, what: &str) {
        let Some(e) = self.entries.get(i).cloned() else { return };
        let n = i as u32 + 1;
        match what {
            "open" => self.open(i),
            "play" => self.tell(move |addr, uuid| sonos::play_from_queue(addr, uuid, n), None, true),
            "remove" => {
                if let Some(w) = self.w.upgrade() {
                    w.set_chosen(-1);
                }
                self.tell(move |addr, _| sonos::queue_remove(addr, n), None, true);
            }
            "now" | "next" | "end" | "replace" => {
                let how = match what {
                    "now" => How::Now,
                    "next" => How::Next,
                    "end" => How::End,
                    _ => How::Replace,
                };
                let done = match how {
                    How::Next => Some(format!("{} plays next.", e.title)),
                    How::End => Some(format!("{} is at the end of the queue.", e.title)),
                    _ => None,
                };
                self.tell(move |addr, uuid| sonos::play(addr, uuid, &e, how), done, true);
            }
            _ => {}
        }
    }

    fn up(&mut self) {
        self.path[self.tab].pop();
        self.load_list();
    }

    fn search_changed(&mut self, text: String) {
        self.search = text;
        self.search_timer.start(TimerMode::SingleShot, Duration::from_millis(400), || {
            with(|a| a.load_list());
        });
    }
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    let room = args.iter().filter(|a| *a != "--room").cloned().collect::<Vec<_>>().join(" ");
    let w = SpeakersWindow::new().map_err(|e| e.to_string())?;
    let app = App {
        w: w.as_weak(),
        groups: Vec::new(),
        any: None,
        chosen: None,
        want_room: (!room.trim().is_empty()).then(|| room.trim().to_string()),
        lines: HashMap::new(),
        now: Now::default(),
        heard: Instant::now(),
        touched: None,
        cover_url: String::new(),
        cover_tries: 0,
        tab: 0,
        path: Default::default(),
        entries: Vec::new(),
        asked: String::new(),
        search: String::new(),
        queue_track: 0,
        seconds: 0,
        busy_state: false,
        busy_lines: false,
        busy_groups: false,
        rooms_model: Rc::new(VecModel::default()),
        speakers_model: Rc::new(VecModel::default()),
        entries_model: Rc::new(VecModel::default()),
        volume_to: None,
        room_to: HashMap::new(),
        debounce: Timer::default(),
        search_timer: Timer::default(),
        status: String::new(),
        said: Instant::now(),
    };
    w.set_rooms(ModelRc::from(app.rooms_model.clone()));
    w.set_speakers(ModelRc::from(app.speakers_model.clone()));
    w.set_entries(ModelRc::from(app.entries_model.clone()));
    APP.with(|a| *a.borrow_mut() = Some(app));

    w.on_choose_room(|i| {
        with(|a| a.choose(i.max(0) as usize));
    });
    w.on_look_again(|| {
        with(|a| {
            a.any = None;
            a.discover();
        });
    });
    w.on_control(|what| {
        with(|a| a.control(what.as_str()));
    });
    w.on_seek(|s| {
        with(|a| a.seek(s.max(0) as u32));
    });
    w.on_volume_moved(|v| {
        with(|a| a.volume_moved(v));
    });
    w.on_mute(|on| {
        with(|a| a.mute(on));
    });
    w.on_room_volume(|i, v| {
        with(|a| a.room_volume(i.max(0) as usize, v));
    });
    w.on_room_mute(|i, on| {
        with(|a| a.room_mute(i.max(0) as usize, on));
    });
    w.on_room_here(|i, on| {
        with(|a| a.room_here(i.max(0) as usize, on));
    });
    w.on_choose_tab(|t| {
        with(|a| a.choose_tab(t.max(0) as usize));
    });
    w.on_open(|i| {
        with(|a| a.open(i.max(0) as usize));
    });
    w.on_act(|i, what| {
        with(|a| a.act(i.max(0) as usize, what.as_str()));
    });
    w.on_up(|| {
        with(|a| a.up());
    });
    w.on_search_changed(|t| {
        with(|a| a.search_changed(t.to_string()));
    });
    w.on_clear_queue(|| {
        with(|a| a.tell(|addr, _| sonos::queue_clear(addr), Some("The queue is empty.".into()), true));
    });
    w.on_save_queue(|name| {
        let name = name.to_string();
        with(|a| {
            let done = format!("The queue is kept as the playlist {name}.");
            a.tell(move |addr, _| sonos::save_queue(addr, &name), Some(done), false);
        });
    });

    with(|a| a.discover());
    let tick = Timer::default();
    tick.start(TimerMode::Repeated, Duration::from_secs(1), || {
        with(|a| a.tick());
    });
    let r = w.run().map_err(|e| e.to_string());
    APP.with(|a| *a.borrow_mut() = None);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_lines() {
        assert_eq!(clock_text(192), "3:12");
        assert_eq!(clock_text(3725), "1:02:05");
        let p = Playing { title: "Test Track 1".into(), artist: "Stand-in Band".into(), ..Default::default() };
        assert_eq!(line_of(&p), "Test Track 1 · Stand-in Band");
        assert_eq!(line_of(&Playing::default()), "Nothing playing");
    }
}
