//! Media Player (R14; docs/desktop.md, "Media Player"): Transom's player
//! for video and music (`transom-media [file]`), as Windows' Media Player.
//! GStreamer's playbin plays the file (FFmpeg's decoders through
//! gst-libav, the graphics card's video decoder where GStreamer has one);
//! video frames come to the window scaled to its size (appsink, RGBA),
//! subtitles as text drawn over the picture (playbin's text sink), so
//! nothing else draws in the window. Previous and next go through the
//! folder's other media files; music goes on to the next file, a video
//! stops at its end.

use crate::filedialog::{self, Filter};
use crate::MediaWindow;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gstreamer_video::prelude::*;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use transom_config::drives;

pub const VIDEO: &[&str] = &["mp4", "m4v", "mkv", "webm", "avi", "mov", "wmv", "mpg", "mpeg", "ts", "m2ts", "3gp", "flv", "ogv"];
pub const AUDIO: &[&str] = &["mp3", "m4a", "aac", "flac", "ogg", "oga", "opus", "wav", "wma", "aiff", "aif", "mka"];

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Whether Media Player opens this file (by its extension).
pub fn is_media(p: &Path) -> bool {
    let e = ext(p);
    VIDEO.contains(&e.as_str()) || AUDIO.contains(&e.as_str())
}

fn is_audio(p: &Path) -> bool {
    AUDIO.contains(&ext(p).as_str())
}

/// The external subtitle file beside a video: the same name with .srt,
/// .vtt, .ass or .ssa (and "name.en.srt" and the like).
fn subtitle_file(video: &Path) -> Option<PathBuf> {
    let dir = video.parent()?;
    let stem = video.file_stem()?.to_string_lossy().to_lowercase();
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| matches!(ext(p).as_str(), "srt" | "vtt" | "ass" | "ssa"))
        .filter(|p| {
            let s = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            s == stem || s.starts_with(&format!("{stem}."))
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// The folder's media files in name order (as File Explorer sorts them).
fn folder_list(p: &Path) -> Vec<PathBuf> {
    let Some(dir) = p.parent() else { return vec![p.to_path_buf()] };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|q| q.is_file() && is_media(q)).collect()).unwrap_or_default();
    v.sort_by(|a, b| crate::fsview::natural_cmp(&a.file_name().unwrap_or_default().to_string_lossy(), &b.file_name().unwrap_or_default().to_string_lossy()));
    if !v.iter().any(|q| q == p) {
        v.push(p.to_path_buf());
    }
    v
}

/// "1:05", "12:34", "1:02:03".
pub fn time_text(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// A subtitle line as text: markup (<i>, <font ...>, {\an8}) left out.
pub fn plain_subtitle(s: &str) -> String {
    let mut out = String::new();
    let (mut tag, mut brace) = (false, false);
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            '{' => brace = true,
            '}' if brace => brace = false,
            _ if tag || brace => {}
            _ => out.push(c),
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("\\N", "\n").trim().to_string()
}

struct Player {
    playbin: gst::Element,
    size: gst::Element,
}

struct State {
    player: Option<Player>,
    list: Vec<PathBuf>,
    index: usize,
    playing: bool,
    seeking_until: Option<Instant>,
    /// The external subtitle file in use (it is the last text track).
    external_sub: bool,
    last_pointer: Instant,
    /// Held while a video plays: the computer doesn't sleep for being idle.
    awake: Option<Option<std::os::unix::net::UnixStream>>,
    volume: f64,
    muted: bool,
    window_px: (u32, u32),
    /// Playing without sound: the sound device failed.
    silent: bool,
}

type St = Rc<RefCell<State>>;

pub fn run(args: Vec<String>) -> Result<(), String> {
    gst::init().map_err(|e| format!("GStreamer couldn't start: {e}"))?;
    let w = MediaWindow::new().map_err(|e| e.to_string())?;
    let settings = transom_ini::Document::parse(&std::fs::read_to_string(crate::fsview::home().join("Settings").join("media.ini")).unwrap_or_default(), "media.ini").ok();
    let volume = settings.as_ref().and_then(|d| d.value("media", "volume")).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.8).clamp(0.0, 1.0);
    w.set_volume(volume as f32);
    let st: St = Rc::new(RefCell::new(State { player: None, list: Vec::new(), index: 0, playing: false, seeking_until: None, external_sub: false, last_pointer: Instant::now(), awake: None, volume, muted: false, window_px: (960, 600), silent: false }));

    if let Some(arg) = args.iter().find(|a| !a.starts_with('-')) {
        let path = drives::from_windows(arg, &drives::list()).unwrap_or_else(|| PathBuf::from(arg));
        let list = folder_list(&path);
        let index = list.iter().position(|q| *q == path).unwrap_or(0);
        st.borrow_mut().list = list;
        st.borrow_mut().index = index;
        play_index(&w, &st);
    }

    w.on_play_pause({
        let (ww, st) = (w.as_weak(), st.clone());
        move || play_pause(&ww.unwrap(), &st)
    });
    w.on_seek({
        let (ww, st) = (w.as_weak(), st.clone());
        move |secs| seek(&ww.unwrap(), &st, secs as f64)
    });
    w.on_previous({
        let (ww, st) = (w.as_weak(), st.clone());
        move || step(&ww.unwrap(), &st, -1)
    });
    w.on_next({
        let (ww, st) = (w.as_weak(), st.clone());
        move || step(&ww.unwrap(), &st, 1)
    });
    w.on_set_volume({
        let st = st.clone();
        move |v| set_volume(&st, v as f64)
    });
    w.on_toggle_mute({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            let m = !st.borrow().muted;
            st.borrow_mut().muted = m;
            if let Some(p) = &st.borrow().player {
                p.playbin.set_property("mute", m);
            }
            w.set_muted(m);
        }
    });
    w.on_toggle_full_screen({
        let ww = w.as_weak();
        move || {
            let w = ww.unwrap();
            let on = !w.get_showing_full();
            w.set_showing_full(on);
            w.window().set_fullscreen(on);
        }
    });
    w.on_open_file({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let start = st.borrow().list.get(st.borrow().index).and_then(|p| p.parent().map(Path::to_path_buf)).or_else(|| Some(crate::fsview::home().join("Videos")));
            static ALL: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
            let all: &'static [&'static str] = ALL.get_or_init(|| VIDEO.iter().chain(AUDIO).copied().collect());
            let opts = filedialog::Options { saving: false, start, file_name: String::new(), filters: vec![Filter { label: "Video and music", exts: all }, Filter { label: "Video", exts: VIDEO }, Filter { label: "Music", exts: AUDIO }], folder: false };
            let (ww, st) = (ww.clone(), st.clone());
            let _ = filedialog::show(opts, move |chosen| {
                if let (Some(p), Some(w)) = (chosen, ww.upgrade()) {
                    let list = folder_list(&p);
                    let index = list.iter().position(|q| *q == p).unwrap_or(0);
                    st.borrow_mut().list = list;
                    st.borrow_mut().index = index;
                    play_index(&w, &st);
                }
            });
        }
    });
    w.on_choose_subtitle({
        let (ww, st) = (w.as_weak(), st.clone());
        move |i| choose_subtitle(&ww.unwrap(), &st, i)
    });
    w.on_choose_audio({
        let (ww, st) = (w.as_weak(), st.clone());
        move |i| {
            let w = ww.unwrap();
            if let Some(p) = &st.borrow().player {
                p.playbin.set_property("current-audio", i);
            }
            w.set_audio_track(i);
        }
    });
    w.on_pointer_moved({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            st.borrow_mut().last_pointer = Instant::now();
            let w = ww.unwrap();
            if w.get_controls_hidden() {
                w.set_controls_hidden(false);
            }
        }
    });
    w.on_resized({
        let (ww, st) = (w.as_weak(), st.clone());
        move |width, height| {
            let w = ww.unwrap();
            let scale = w.window().scale_factor();
            let px = (((width * scale) as u32).max(16), ((height * scale) as u32).max(16));
            st.borrow_mut().window_px = px;
            if let Some(p) = &st.borrow().player {
                set_size(&p.size, px);
            }
        }
    });
    w.on_key({
        let (ww, st) = (w.as_weak(), st.clone());
        move |text, ctrl, _shift| key(&ww.unwrap(), &st, &text, ctrl)
    });

    // The bus (state, tags, the end, errors), the position, subtitles'
    // ends and hiding the controls, five times a second.
    let tick = slint::Timer::default();
    {
        let (ww, st) = (w.as_weak(), st.clone());
        tick.start(slint::TimerMode::Repeated, Duration::from_millis(200), move || {
            if let Some(w) = ww.upgrade() {
                poll(&w, &st);
            }
        });
    }
    w.run().map_err(|e| e.to_string())?;
    // Stopped before the window goes, so no frame arrives for it.
    if let Some(p) = st.borrow_mut().player.take() {
        let _ = p.playbin.set_state(gst::State::Null);
    }
    save_volume(&st.borrow());
    Ok(())
}

fn save_volume(s: &State) {
    let dir = crate::fsview::home().join("Settings");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("media.ini"), format!("[media]\nvolume = {:.2}\n", s.volume));
}

/// The video's pictures as big as the window at most, the shape kept
/// (GStreamer scales them, so the window only shows them).
fn set_size(capsfilter: &gst::Element, (w, h): (u32, u32)) {
    let caps = gst::Caps::builder("video/x-raw")
        .field("format", "RGBA")
        .field("width", gst::IntRange::new(1, w as i32))
        .field("height", gst::IntRange::new(1, h as i32))
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build();
    capsfilter.set_property("caps", &caps);
}

fn make_player(w: &MediaWindow, st: &St) -> Result<Player, String> {
    let playbin = gst::ElementFactory::make("playbin").build().map_err(|e| format!("GStreamer's player is missing: {e}"))?;
    let bin = gst::parse::bin_from_description("videoconvertscale add-borders=false ! capsfilter name=size ! appsink name=video", true).map_err(|e| e.to_string())?;
    let size = bin.by_name("size").ok_or("no size filter")?;
    set_size(&size, st.borrow().window_px);
    let video = bin.by_name("video").ok_or("no video sink")?.downcast::<gst_app::AppSink>().map_err(|_| "not an appsink")?;
    video.set_property("max-buffers", 2u32);
    video.set_property("drop", true);
    // Set while a frame waits for the window (frames that come meanwhile
    // are dropped, so a slow window never falls behind).
    let pending = Arc::new(AtomicBool::new(false));
    {
        let ww = w.as_weak();
        let pending = pending.clone();
        video.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if pending.swap(true, Ordering::AcqRel) {
                        // The window hasn't shown the last one yet.
                        return Ok(gst::FlowSuccess::Ok);
                    }
                    let Some(px) = frame_pixels(&sample) else {
                        pending.store(false, Ordering::Release);
                        return Ok(gst::FlowSuccess::Ok);
                    };
                    let (ww, pending) = (ww.clone(), pending.clone());
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ww.upgrade() {
                            w.set_frame(Image::from_rgba8(px));
                            w.set_has_video(true);
                        }
                        pending.store(false, Ordering::Release);
                    });
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
    }
    playbin.set_property("video-sink", &bin);
    // Subtitles as text, drawn by the window.
    let text = gst_app::AppSink::builder().caps(&gst::Caps::builder("text/x-raw").field("format", gst::List::new(["utf8", "pango-markup"])).build()).build();
    text.set_property("sync", true);
    {
        let ww = w.as_weak();
        text.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(buf) = sample.buffer() {
                        let secs = buf.duration().map(|d| d.seconds_f64()).unwrap_or(4.0).clamp(0.3, 15.0);
                        if let Ok(map) = buf.map_readable() {
                            let line = plain_subtitle(&String::from_utf8_lossy(map.as_slice()));
                            let ww = ww.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(w) = ww.upgrade() {
                                    w.set_subtitle(line.into());
                                    SUB_UNTIL.with(|u| u.set(Some(Instant::now() + Duration::from_secs_f64(secs))));
                                }
                            });
                        }
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
    }
    playbin.set_property("text-sink", &text);
    Ok(Player { playbin, size })
}

thread_local! {
    static SUB_UNTIL: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// A frame's pixels, rows copied without GStreamer's padding.
fn frame_pixels(sample: &gst::Sample) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let buffer = sample.buffer()?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info).ok()?;
    let (w, h) = (frame.width(), frame.height());
    let stride = frame.plane_stride()[0] as usize;
    let data = frame.plane_data(0).ok()?;
    let mut px = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let row = w as usize * 4;
    let out = px.make_mut_bytes();
    for y in 0..h as usize {
        out[y * row..(y + 1) * row].copy_from_slice(data.get(y * stride..y * stride + row)?);
    }
    Some(px)
}

fn play_index(w: &MediaWindow, st: &St) {
    let Some(path) = st.borrow().list.get(st.borrow().index).cloned() else { return };
    if let Some(p) = st.borrow_mut().player.take() {
        let _ = p.playbin.set_state(gst::State::Null);
    }
    w.set_has_video(false);
    w.set_has_cover(false);
    w.set_subtitle("".into());
    w.set_message("".into());
    w.set_title_text(path.file_stem().unwrap_or_default().to_string_lossy().into_owned().into());
    w.set_artist_text("".into());
    w.set_album_text("".into());
    w.set_subtitle_tracks(ModelRc::default());
    w.set_audio_tracks(ModelRc::default());
    w.set_subtitle_track(-1);
    w.set_audio_track(0);
    w.set_heading(format!("{} - Media Player", path.file_name().unwrap_or_default().to_string_lossy()).into());
    let player = match make_player(w, st) {
        Ok(p) => p,
        Err(e) => {
            w.set_has_media(false);
            w.set_message(e.into());
            return;
        }
    };
    let uri = match gst::glib::filename_to_uri(&path, None) {
        Ok(u) => u,
        Err(e) => {
            w.set_message(format!("{}: {e}", path.display()).into());
            return;
        }
    };
    player.playbin.set_property("uri", uri.as_str());
    let sub = if is_audio(&path) { None } else { subtitle_file(&path) };
    if let Some(s) = &sub {
        if let Ok(u) = gst::glib::filename_to_uri(s, None) {
            player.playbin.set_property("suburi", u.as_str());
        }
    }
    // Subtitles off until chosen, unless a subtitle file sits beside the
    // video (then it was put there to be shown).
    let _ = player.playbin.set_property_from_str("flags", if sub.is_some() { "video+audio+text+soft-volume+deinterlace" } else { "video+audio+soft-volume+deinterlace" });
    let (vol, muted) = (st.borrow().volume, st.borrow().muted);
    player.playbin.set_property("volume", vol.powi(3));
    player.playbin.set_property("mute", muted);
    if player.playbin.set_state(gst::State::Playing).is_err() {
        w.set_message("This file can't be played.".into());
    }
    let n = st.borrow().list.len();
    let i = st.borrow().index;
    w.set_can_previous(i > 0);
    w.set_can_next(i + 1 < n);
    w.set_has_media(true);
    w.set_playing(true);
    let mut s = st.borrow_mut();
    s.silent = false;
    s.external_sub = sub.is_some();
    s.player = Some(player);
    s.playing = true;
    s.awake = None;
}

fn play_pause(w: &MediaWindow, st: &St) {
    let playing = !st.borrow().playing;
    if let Some(p) = &st.borrow().player {
        let _ = p.playbin.set_state(if playing { gst::State::Playing } else { gst::State::Paused });
    }
    st.borrow_mut().playing = playing;
    if !playing {
        st.borrow_mut().awake = None;
    }
    w.set_playing(playing);
}

fn seek(w: &MediaWindow, st: &St, secs: f64) {
    let dur = w.get_duration() as f64;
    let secs = if dur > 0.0 { secs.clamp(0.0, dur) } else { secs.max(0.0) };
    if let Some(p) = &st.borrow().player {
        let _ = p.playbin.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, gst::ClockTime::from_seconds_f64(secs));
    }
    // The slider shows where it was let go until the player gets there.
    st.borrow_mut().seeking_until = Some(Instant::now() + Duration::from_millis(600));
    w.set_position(secs as f32);
    w.set_position_text(time_text(secs).into());
    w.set_subtitle("".into());
}

fn step(w: &MediaWindow, st: &St, d: i32) {
    let (i, n) = (st.borrow().index as i32, st.borrow().list.len() as i32);
    let j = i + d;
    if j < 0 || j >= n {
        return;
    }
    st.borrow_mut().index = j as usize;
    play_index(w, st);
}

fn set_volume(st: &St, v: f64) {
    let v = v.clamp(0.0, 1.0);
    st.borrow_mut().volume = v;
    if let Some(p) = &st.borrow().player {
        // A cubic curve, so the slider's middle sounds half as loud.
        p.playbin.set_property("volume", v.powi(3));
    }
}

fn choose_subtitle(w: &MediaWindow, st: &St, i: i32) {
    if let Some(p) = &st.borrow().player {
        if i < 0 {
            let _ = p.playbin.set_property_from_str("flags", "video+audio+soft-volume+deinterlace");
        } else {
            let _ = p.playbin.set_property_from_str("flags", "video+audio+text+soft-volume+deinterlace");
            p.playbin.set_property("current-text", i);
        }
    }
    w.set_subtitle("".into());
    w.set_subtitle_track(i);
}

/// The tracks' names: their language and title, as the file gives them.
fn track_names(playbin: &gst::Element, n: i32, signal: &str, kind: &str) -> Vec<SharedString> {
    (0..n)
        .map(|i| {
            let tags = playbin.emit_by_name::<Option<gst::TagList>>(signal, &[&i]);
            let lang = tags.as_ref().and_then(|t| t.get::<gst::tags::LanguageName>().map(|v| v.get().to_string()).or_else(|| t.get::<gst::tags::LanguageCode>().map(|v| v.get().to_string())));
            let title = tags.as_ref().and_then(|t| t.get::<gst::tags::Title>().map(|v| v.get().to_string()));
            match (lang, title) {
                (Some(l), Some(t)) => format!("{l} ({t})"),
                (Some(l), None) => l,
                (None, Some(t)) => t,
                (None, None) => format!("{kind} {}", i + 1),
            }
            .into()
        })
        .collect()
}

fn poll(w: &MediaWindow, st: &St) {
    // Controls hide in full screen after 3 s without the pointer moving.
    let idle = st.borrow().last_pointer.elapsed() > Duration::from_secs(3);
    let hide = w.get_showing_full() && idle && st.borrow().playing && w.get_has_video();
    if hide != w.get_controls_hidden() {
        w.set_controls_hidden(hide);
    }
    if SUB_UNTIL.with(|u| u.get()).is_some_and(|t| Instant::now() > t) {
        SUB_UNTIL.with(|u| u.set(None));
        w.set_subtitle("".into());
    }
    let Some(playbin) = st.borrow().player.as_ref().map(|p| p.playbin.clone()) else { return };
    let Some(bus) = playbin.bus() else { return };
    let mut ended = false;
    while let Some(msg) = bus.pop() {
        use gst::MessageView;
        match msg.view() {
            MessageView::Eos(_) => ended = true,
            MessageView::Error(e) => {
                let text = e.error().to_string();
                let source = e.src().map(|s| s.path_string().to_string()).unwrap_or_default();
                eprintln!("media: error from {source}: {text} ({})", e.debug().map(|d| d.to_string()).unwrap_or_default());
                // No sound device (a PC without speakers, a VM): play on
                // without sound, as Windows does, and say so.
                let audio = ["audiosink", "pulsesink", "pipewiresink", "alsasink"].iter().any(|k| source.contains(k) || text.contains(k));
                if audio && !st.borrow().silent {
                    st.borrow_mut().silent = true;
                    let pos = playbin.query_position::<gst::ClockTime>();
                    let _ = playbin.set_state(gst::State::Null);
                    if let Ok(fake) = gst::ElementFactory::make("fakesink").property("sync", true).build() {
                        playbin.set_property("audio-sink", &fake);
                    }
                    let _ = playbin.set_state(if st.borrow().playing { gst::State::Playing } else { gst::State::Paused });
                    if let Some(p) = pos {
                        let _ = playbin.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, p);
                    }
                    w.set_message("No sound device: playing without sound.".into());
                    continue;
                }
                let plain = if text.contains("missing") || text.contains("No decoder") || text.contains("not supported") || text.contains("Could not determine type") {
                    "This file's format can't be played.".to_string()
                } else {
                    format!("This file can't be played: {text}.")
                };
                w.set_message(plain.into());
                w.set_playing(false);
                st.borrow_mut().playing = false;
                let _ = playbin.set_state(gst::State::Null);
                return;
            }
            MessageView::Tag(t) => tags(w, &t.tags()),
            MessageView::AsyncDone(_) | MessageView::StreamStart(_) => {
                let nt: i32 = playbin.property("n-text");
                let na: i32 = playbin.property("n-audio");
                let nv: i32 = playbin.property("n-video");
                let mut subs = track_names(&playbin, nt, "get-text-tags", "Subtitles");
                if st.borrow().external_sub && !subs.is_empty() {
                    let last = subs.len() - 1;
                    subs[last] = "From the subtitle file".into();
                }
                w.set_subtitle_tracks(ModelRc::new(VecModel::from(subs)));
                w.set_audio_tracks(ModelRc::new(VecModel::from(track_names(&playbin, na, "get-audio-tags", "Track"))));
                let flags = format!("{:?}", playbin.property_value("flags"));
                w.set_subtitle_track(if flags.contains("text") || flags.contains("Text") { playbin.property::<i32>("current-text") } else { -1 });
                if nv == 0 {
                    w.set_has_video(false);
                    if !w.get_has_cover() {
                        folder_cover(w, st);
                    }
                }
                // A video keeps the screen awake while it plays.
                if nv > 0 && st.borrow().playing && st.borrow().awake.is_none() {
                    st.borrow_mut().awake = Some(transom_config::power::stay_awake("Media Player playing a video"));
                }
            }
            _ => {}
        }
    }
    if ended {
        let (i, n) = (st.borrow().index, st.borrow().list.len());
        let path = st.borrow().list.get(i).cloned();
        // Music goes on through the folder; a video stops at its end.
        if path.as_deref().is_some_and(is_audio) && i + 1 < n {
            return step(w, st, 1);
        }
        let _ = playbin.set_state(gst::State::Paused);
        let _ = playbin.seek_simple(gst::SeekFlags::FLUSH, gst::ClockTime::ZERO);
        st.borrow_mut().playing = false;
        st.borrow_mut().awake = None;
        w.set_playing(false);
        return;
    }
    if st.borrow().seeking_until.is_some_and(|t| Instant::now() < t) {
        return;
    }
    if let Some(d) = playbin.query_duration::<gst::ClockTime>() {
        w.set_duration(d.seconds_f64() as f32);
        w.set_duration_text(time_text(d.seconds_f64()).into());
    }
    if let Some(p) = playbin.query_position::<gst::ClockTime>() {
        w.set_position(p.seconds_f64() as f32);
        w.set_position_text(time_text(p.seconds_f64()).into());
    }
}

/// A song's names and cover from its tags.
fn tags(w: &MediaWindow, t: &gst::TagList) {
    if let Some(v) = t.get::<gst::tags::Title>() {
        w.set_title_text(v.get().into());
    }
    if let Some(v) = t.get::<gst::tags::Artist>() {
        w.set_artist_text(v.get().into());
    }
    if let Some(v) = t.get::<gst::tags::Album>() {
        w.set_album_text(v.get().into());
    }
    if !w.get_has_cover() {
        let sample = t.get::<gst::tags::Image>().map(|v| v.get().clone()).or_else(|| t.get::<gst::tags::PreviewImage>().map(|v| v.get().clone()));
        if let Some(img) = sample.and_then(|s| s.buffer().and_then(|b| b.map_readable().ok().and_then(|m| image::load_from_memory(m.as_slice()).ok()))) {
            let rgba = img.thumbnail(512, 512).to_rgba8();
            let px = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height());
            w.set_cover(Image::from_rgba8(px));
            w.set_has_cover(true);
        }
    }
}

/// A cover picture in the song's folder (cover.jpg, folder.jpg ...), when
/// its tags have none.
fn folder_cover(w: &MediaWindow, st: &St) {
    let Some(dir) = st.borrow().list.get(st.borrow().index).and_then(|p| p.parent().map(Path::to_path_buf)) else { return };
    for name in ["cover.jpg", "cover.png", "folder.jpg", "folder.png", "front.jpg", "front.png", "AlbumArtSmall.jpg"] {
        let p = std::fs::read_dir(&dir).ok().and_then(|rd| rd.flatten().map(|e| e.path()).find(|q| q.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))));
        if let Some(img) = p.and_then(|p| image::open(p).ok()) {
            let rgba = img.thumbnail(512, 512).to_rgba8();
            w.set_cover(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height())));
            w.set_has_cover(true);
            return;
        }
    }
}

/// Keys, as Windows' Media Player has them, and the common ones.
fn key(w: &MediaWindow, st: &St, text: &str, ctrl: bool) -> bool {
    use slint::platform::Key;
    let k = |key: Key| SharedString::from(text) == SharedString::from(key);
    let pos = w.get_position() as f64;
    if text == " " || (ctrl && (text == "p" || text == "P")) || text == "k" {
        play_pause(w, st);
    } else if k(Key::LeftArrow) {
        seek(w, st, pos - if ctrl { 30.0 } else { 5.0 });
    } else if k(Key::RightArrow) {
        seek(w, st, pos + if ctrl { 30.0 } else { 5.0 });
    } else if k(Key::UpArrow) || k(Key::DownArrow) {
        let v = (w.get_volume() as f64 + if k(Key::UpArrow) { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
        w.set_volume(v as f32);
        set_volume(st, v);
    } else if text == "m" || text == "M" {
        w.invoke_toggle_mute();
    } else if ctrl && (text == "f" || text == "F") {
        step(w, st, 1);
    } else if ctrl && (text == "b" || text == "B") {
        step(w, st, -1);
    } else if ctrl && (text == "o" || text == "O") {
        w.invoke_open_file();
    } else if k(Key::F11) || text == "f" {
        w.invoke_toggle_full_screen();
    } else if k(Key::Escape) && w.get_showing_full() {
        w.invoke_toggle_full_screen();
    } else if k(Key::Home) {
        seek(w, st, 0.0);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_subtitles_as_shown() {
        assert_eq!(time_text(0.0), "0:00");
        assert_eq!(time_text(65.4), "1:05");
        assert_eq!(time_text(3723.0), "1:02:03");
        assert_eq!(plain_subtitle("<i>Hello</i> &amp; {\\an8}bye"), "Hello & bye");
        assert!(is_media(Path::new("a.MKV")) && is_media(Path::new("b.flac")) && !is_media(Path::new("c.txt")));
    }
}
