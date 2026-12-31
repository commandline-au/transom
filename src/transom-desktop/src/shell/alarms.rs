//! Ringing the Clock app's alarms and timers (R16, docs/desktop.md
//! "Clock"): the shell runs for the whole session, so alarms ring and
//! timers end whether or not the Clock app is open. What to ring is in
//! ~/Settings/clock.ini (the Clock app writes it; `crate::clock::store`).
//!
//! A ringing alarm plays its sound (built in, `crate::clock::sounds`) again
//! and again for up to five minutes, and shows a box over the windows with
//! Snooze and Dismiss; on the lock screen the compositor shows the same.
//! A once-only alarm is switched off after it rings; a timer that ends is
//! stopped. The next alarm is told to the power service (`wake-at`), so the
//! computer's clock wakes it from sleep for it: on mains power, and on
//! battery only if the Clock app's setting allows.
//!
//! Alarms due together ring one after the other. One missed by more than
//! ten minutes (the computer was off or couldn't wake, or nobody was signed
//! in) rings no more: a notification says it was missed. For that, the time
//! of the next alarm is kept in ~/.local/state/transom/next-alarm.

use crate::clock::store::{self, Alarm};
use crate::AlarmBox;
use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use transom_ui::{Anchor, KeyboardMode, Layer, LayerOptions, Role};

/// How long a ringing alarm goes on unanswered.
const RING_FOR: Duration = Duration::from_secs(300);
/// Late by more than this: missed, not rung.
const MISSED_AFTER: Duration = Duration::from_secs(600);

/// The missed ones' notification stays half a day, or until it's closed: it
/// usually comes while the screen is locked, after sleep (milliseconds).
const STAYS: i32 = 12 * 3600 * 1000;

/// What is ringing now.
struct Ringing {
    /// "alarm.<id>" or "timer.<id>".
    key: String,
    text: String,
    sound: String,
    snooze: u32,
    since: SystemTime,
    player: Option<std::process::Child>,
}

struct St {
    /// Up to when alarms were looked at.
    last: SystemTime,
    check: Timer,
    ringing: Option<Ringing>,
    /// Alarms due and waiting their turn: (when it was for, its id).
    due: VecDeque<(SystemTime, String)>,
    /// Notifications of missed alarms so far (a number for each).
    missed: u32,
    /// Snoozed: (when it rings again, what rang).
    snoozed: Vec<(SystemTime, String, String, String, u32)>,
    boxed: Option<AlarmBox>,
    /// The wake time last told to the power service.
    told: Option<(u64, bool)>,
    /// The time last written to `state_file`.
    kept: Option<u64>,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut St) -> R) -> Option<R> {
    ST.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn later(f: impl FnOnce(&mut St) + 'static) {
    Timer::single_shot(Duration::ZERO, move || {
        with(f);
    });
}

/// Starts looking: every 10 seconds, and when clock.ini changes.
pub fn start() {
    ST.with(|s| {
        let kept = std::fs::read_to_string(state_file()).ok().and_then(|t| t.trim().parse().ok());
        *s.borrow_mut() = Some(St {
            last: since(kept, SystemTime::now()),
            check: Timer::default(),
            ringing: None,
            due: VecDeque::new(),
            missed: 0,
            snoozed: Vec::new(),
            boxed: None,
            told: None,
            kept,
        });
    });
    with(|s| {
        s.check.start(TimerMode::Repeated, Duration::from_secs(10), || {
            with(|s| s.look());
        });
        s.look();
    });
    watch();
}

/// The Clock app saved a change (an alarm set, a timer started).
fn watch() {
    std::thread::spawn(|| {
        let dir = crate::fsview::home().join("Settings");
        let _ = std::fs::create_dir_all(&dir);
        let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else { return };
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 || unsafe { libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO) } < 0 {
            return;
        }
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return;
            }
            if String::from_utf8_lossy(&buf[..n as usize]).contains("clock.ini") {
                let _ = slint::invoke_from_event_loop(|| later(|s| s.look()));
            }
        }
    });
}

/// The lock screen's answer (through the compositor).
pub fn answer(a: &str) {
    let a = a.to_string();
    later(move |s| s.answered(&a));
}

/// Where the time of the next alarm is kept, for the next sign-in.
fn state_file() -> std::path::PathBuf {
    crate::fsview::home().join(".local/state/transom/next-alarm")
}

/// From when to look at sign-in: just before the alarm that was next when
/// somebody was last signed in, if its time has passed.
fn since(kept: Option<u64>, now: SystemTime) -> SystemTime {
    kept.map_or(now, |k| now.min(UNIX_EPOCH + Duration::from_secs(k.saturating_sub(1))))
}

/// The alarms due after `last` and up to `now`, the earliest first: when
/// each was for, and whether it is too late to ring. One that rings every
/// day may have passed more than once (a long sleep): a time that can still
/// ring counts before those missed.
fn due(alarms: &[Alarm], last: SystemTime, now: SystemTime) -> Vec<(SystemTime, &Alarm, bool)> {
    let recent = last.max(now.checked_sub(MISSED_AFTER).unwrap_or(last));
    let passed = |a: &Alarm, from| store::next_ring(a, from).filter(|t| *t <= now);
    let mut all: Vec<_> = alarms.iter().filter_map(|a| passed(a, recent).map(|t| (t, a, false)).or_else(|| passed(a, last).map(|t| (t, a, true)))).collect();
    all.sort_by_key(|d| d.0);
    all
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn label(a: &Alarm) -> String {
    if a.name.is_empty() { "Alarm".into() } else { a.name.clone() }
}

/// What the notification says of the alarms missed (name, time): one for
/// all, as a second would cover the first.
fn missed_text(missed: &[(String, String)]) -> Option<(String, String)> {
    const WHY: &str = "The computer was off or asleep, or you were signed out.";
    match missed {
        [] => None,
        [(name, at)] => Some((format!("Missed alarm: {name}"), format!("It was for {at}. {WHY}"))),
        many => Some((format!("{} missed alarms", many.len()), format!("{}. {WHY}", many.iter().map(|(name, at)| format!("{name} at {at}")).collect::<Vec<_>>().join(", ")))),
    }
}

impl St {
    /// What is due since the last look rings (one at a time; the rest
    /// wait their turn), and the next alarm is told to the power service.
    fn look(&mut self) {
        let now = SystemTime::now();
        let file = store::load();
        let mut missed_now = Vec::new();
        for (t, a, missed) in due(&file.alarms, self.last, now) {
            if !missed {
                self.due.push_back((t, a.id.clone()));
                continue;
            }
            if a.once() {
                let _ = store::set_alarm_off(&a.id);
            }
            eprintln!("transom-shell: alarm.{} missed: {}", a.id, label(a));
            missed_now.push((label(a), crate::time::clock(t)));
        }
        if let Some((summary, body)) = missed_text(&missed_now) {
            // The shell's own numbers sit high, away from programs'.
            let id = 0x6c6f_0000 | (self.missed & 0xffff);
            super::notification(super::notify::Incoming { id, app: "Clock".into(), summary, body, actions: Vec::new(), timeout: STAYS });
            self.missed += 1;
        }
        self.last = now;
        // A ringing alarm stops by itself after a while.
        if self.ringing.as_ref().is_some_and(|r| now.duration_since(r.since).unwrap_or_default() > RING_FOR) {
            self.stop();
        }
        if self.ringing.is_none() {
            // Snoozes first, then alarms, then timers.
            if let Some(i) = self.snoozed.iter().position(|s| s.0 <= now) {
                let (_, key, text, sound, snooze) = self.snoozed.remove(i);
                self.ring(key, text, sound, snooze);
            }
        }
        while self.ringing.is_none() {
            let Some((_, id)) = self.due.pop_front() else { break };
            // Switched off or deleted while it waited: not wanted any more.
            let Some(a) = file.alarm(&id).filter(|a| a.on) else { continue };
            if a.once() {
                let _ = store::set_alarm_off(&a.id);
            }
            self.ring(format!("alarm.{}", a.id), label(a), a.sound.clone(), a.snooze);
        }
        if self.ringing.is_none() {
            for t in &file.timers {
                let Some(ends) = t.ends else { continue };
                if ends > secs(now) {
                    continue;
                }
                let _ = store::timer_rang(&t.id);
                let label = if t.name.is_empty() { "Timer".to_string() } else { t.name.clone() };
                self.ring(format!("timer.{}", t.id), format!("{label} is done"), "beeps".into(), 0);
                break;
            }
        }
        // Still ringing: the sound again when it ended.
        if let Some(r) = self.ringing.as_mut() {
            if r.player.as_mut().is_none_or(|p| p.try_wait().ok().flatten().is_some()) {
                r.player = crate::clock::sounds::play(&r.sound, 3);
            }
        }
        // The next alarm wakes the computer from sleep.
        let next = file.alarms.iter().filter(|a| a.on).filter_map(|a| store::next_ring(a, now)).chain(self.snoozed.iter().map(|s| s.0)).chain(file.timers.iter().filter_map(|t| t.ends).map(|e| UNIX_EPOCH + Duration::from_secs(e))).min();
        let want = next.map(|t| (secs(t), file.wake_on_battery));
        // One still waiting its turn counts as not rung yet.
        let keep = self.due.front().map(|d| secs(d.0)).or(want.map(|w| w.0));
        if keep != self.kept {
            let f = state_file();
            let _ = f.parent().map(std::fs::create_dir_all);
            let done = match keep {
                Some(t) => std::fs::write(&f, format!("{t}\n")),
                None => std::fs::remove_file(&f),
            };
            if let Err(e) = done {
                eprintln!("transom-shell: {}: {e}", f.display());
            }
            self.kept = keep;
        }
        if want != self.told {
            let line = match want {
                Some((t, b)) => format!("wake-at {t} {}", if b { "yes" } else { "no" }),
                None => "wake-at 0 no".to_string(),
            };
            if super::system::power_request(&line).is_ok() {
                self.told = want;
            }
        }
    }

    fn ring(&mut self, key: String, text: String, sound: String, snooze: u32) {
        let now = SystemTime::now();
        let detail = crate::time::clock(now);
        eprintln!("transom-shell: {key} rings: {text}");
        let player = crate::clock::sounds::play(&sound, 3);
        self.ringing = Some(Ringing { key, text: text.clone(), sound, snooze, since: now, player });
        super::toplevels::alarm(&text, snooze > 0);
        if self.boxed.is_none() {
            transom_ui::next_role(Role::Layer(LayerOptions { margin: (24, 0, 0, 0), ..super::layer(Layer::Overlay, Anchor::TOP, (520, 96), KeyboardMode::OnDemand, "alarm") }));
            if let Ok(b) = AlarmBox::new() {
                b.on_answer(|a| {
                    let a = a.to_string();
                    later(move |s| s.answered(&a));
                });
                self.boxed = Some(b);
            }
        }
        if let Some(b) = &self.boxed {
            b.set_text(text.into());
            b.set_detail(detail.into());
            b.set_snooze(snooze > 0);
            let _ = b.show();
        }
    }

    fn answered(&mut self, a: &str) {
        let Some(r) = self.ringing.as_ref() else { return };
        if a == "snooze" && r.snooze > 0 {
            let at = SystemTime::now() + Duration::from_secs(r.snooze as u64 * 60);
            self.snoozed.push((at, r.key.clone(), r.text.clone(), r.sound.clone(), r.snooze));
        }
        self.stop();
        self.look();
    }

    fn stop(&mut self) {
        if let Some(mut r) = self.ringing.take() {
            if let Some(p) = r.player.as_mut() {
                let _ = p.kill();
                let _ = p.wait();
            }
        }
        if let Some(b) = &self.boxed {
            let _ = b.hide();
        }
        super::toplevels::alarm("", false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alarm(id: &str, days: [bool; 7]) -> Alarm {
        Alarm { hour: 7, minute: 0, days, on: true, ..Alarm::new(id) }
    }

    fn ids<'a>(d: &[(SystemTime, &'a Alarm, bool)]) -> Vec<(&'a str, bool)> {
        d.iter().map(|(_, a, missed)| (a.id.as_str(), *missed)).collect()
    }

    #[test]
    fn none_is_lost() {
        let s = Duration::from_secs;
        let all = [alarm("1", [true; 7]), alarm("2", [false; 7]), Alarm { minute: 5, ..alarm("3", [true; 7]) }, Alarm { on: false, ..alarm("4", [true; 7]) }];
        let t = store::next_ring(&all[0], SystemTime::now()).unwrap();
        assert!(due(&all, t - s(20), t - s(10)).is_empty());
        // Two for the same minute: both.
        assert_eq!(ids(&due(&all, t - s(5), t + s(5))), [("1", false), ("2", false)]);
        // Looked at once only.
        assert!(due(&all, t + s(5), t + s(15)).is_empty());
        // Slept past two, the third still rings.
        assert_eq!(ids(&due(&all, t - s(5), t + s(700))), [("1", true), ("2", true), ("3", false)]);
        // Days asleep, awake as it is due again: it rings.
        let mut day = t;
        for _ in 0..3 {
            day = store::next_ring(&all[0], day).unwrap();
        }
        assert_eq!(ids(&due(&all[..1], t - s(5), day + s(5))), [("1", false)]);
    }

    #[test]
    fn missed_ones_are_all_named() {
        let m = |n: &str, t: &str| (n.to_string(), t.to_string());
        assert!(missed_text(&[]).is_none());
        assert_eq!(missed_text(&[m("Wake up", "07:00")]).unwrap().0, "Missed alarm: Wake up");
        let (title, body) = missed_text(&[m("Wake up", "07:00"), m("Bus", "07:40")]).unwrap();
        assert_eq!(title, "2 missed alarms");
        assert!(body.starts_with("Wake up at 07:00, Bus at 07:40. "), "{body}");
    }

    #[test]
    fn looks_back_at_sign_in() {
        let now = UNIX_EPOCH + Duration::from_secs(10_000);
        assert_eq!(since(None, now), now);
        assert_eq!(since(Some(20_000), now), now);
        assert_eq!(since(Some(9_000), now), UNIX_EPOCH + Duration::from_secs(8_999));
    }
}
