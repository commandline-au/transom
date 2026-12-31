//! The compositor's full-screen views: the sign-in screen (when started
//! with --greeter by transom-login) and the lock screen (Windows+L). While
//! one shows, the compositor keeps all input from programs, no window can
//! draw over it, and direct scan-out is off (see udev.rs).

use std::io::{BufReader, Write};
use std::os::fd::FromRawFd;
use std::time::SystemTime;

use slint::platform::WindowEvent;
use slint::{ModelRc, VecModel};
use smithay::reexports::calloop::{channel, generic::Generic, Interest, Mode, PostAction};
use smithay::utils::SERIAL_COUNTER;
use transom_config::{accounts, proto};

use crate::state::{AnvilState, Backend};
use crate::ui::{self, Person, SignInScreen};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ScreenKind {
    Greeter,
    Lock,
}

pub struct Screen {
    pub kind: ScreenKind,
    pub ui: ui::Ui<SignInScreen>,
    names: Vec<String>,
    /// To transom-login (greeter only).
    to_login: Option<std::fs::File>,
}

impl std::fmt::Debug for Screen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Screen").field("kind", &self.kind).finish()
    }
}

thread_local! {
    /// How many times a sign-in or lock screen has been shown.
    static CLOCK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The accounts the screen offers: everyone on the sign-in screen (and
/// "Other user" in a domain, R13), the signed-in person on the lock screen.
///
/// Over the network (a remote desktop) the sign-in screen names nobody: a
/// name is typed, so whoever can reach the port doesn't learn who uses the
/// computer.
fn people_of(kind: ScreenKind, remote: bool) -> (Vec<String>, Vec<Person>, bool) {
    if remote && kind == ScreenKind::Greeter {
        return (vec![String::new()], vec![Person { name: "".into(), full_name: "Sign in".into(), initial: "".into(), no_password: false }], true);
    }
    let (mut names, mut people) = (Vec::new(), Vec::new());
    let mut needs_password = true;
    let me = std::env::var("USER").unwrap_or_default();
    if let Ok((acc, _)) = accounts::Accounts::load(std::path::Path::new(accounts::DEFAULTS), Some(std::path::Path::new(accounts::ACCOUNTS))) {
        for a in acc.users.iter().filter(|a| kind == ScreenKind::Greeter || a.name == me) {
            names.push(a.name.clone());
            people.push(Person { name: a.name.clone().into(), full_name: a.full_name.clone().into(), initial: initial(if a.full_name.is_empty() { &a.name } else { &a.full_name }).into(), no_password: a.name == accounts::GUEST && a.uid == accounts::GUEST_UID });
        }
        if kind == ScreenKind::Lock && acc.live {
            needs_password = false;
        }
        if kind == ScreenKind::Greeter && transom_config::domain().joined() {
            names.push(String::new());
            people.push(Person { name: "".into(), full_name: "Other user".into(), initial: "?".into(), no_password: false });
        }
    }
    if people.is_empty() {
        // The live account (lock screen only).
        names.push(me.clone());
        people.push(Person { name: me.clone().into(), full_name: "".into(), initial: initial(&me).into(), no_password: false });
    }
    (names, people, needs_password)
}

/// When the account and settings files last changed (the sign-in screen
/// offers the accounts again when they do: an account added, a domain
/// joined from a console).
fn accounts_changed_at() -> Vec<Option<SystemTime>> {
    [accounts::ACCOUNTS, transom_config::OVERRIDES, transom_config::MANAGED].iter().map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).collect()
}

fn initial(s: &str) -> String {
    s.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
}

/// The time and date for the screen: "3:42" and "Saturday 24 October".
fn clock() -> (String, String) {
    let t = SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as libc::time_t).unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let h = if tm.tm_hour % 12 == 0 { 12 } else { tm.tm_hour % 12 };
    (format!("{h}:{:02}", tm.tm_min), format!("{} {} {}", DAYS[tm.tm_wday as usize % 7], tm.tm_mday, MONTHS[tm.tm_mon as usize % 12]))
}

impl<B: Backend + 'static> AnvilState<B> {
    /// Shows the sign-in or lock screen over everything.
    pub fn show_screen(&mut self, kind: ScreenKind) {
        if self.screen.as_ref().is_some_and(|s| s.kind == kind) {
            return;
        }
        let Some(ui) = ui::Ui::new(SignInScreen::new).map(ui::Ui::accessible) else { return };
        let (names, people, needs_password) = people_of(kind, self.remote);
        let c = &ui.component;
        c.set_remote(self.remote);
        // A remote desktop's name to sign in with, if the connection gave one.
        if self.remote {
            c.set_other_name(std::env::var("TRANSOM_SIGNIN_NAME").unwrap_or_default().into());
            c.set_message(std::env::var("TRANSOM_SIGNIN_WHY").unwrap_or_default().into());
        }
        c.set_mode(if kind == ScreenKind::Greeter { "signin".into() } else { "lock".into() });
        c.set_people(ModelRc::new(VecModel::from(people)));
        c.set_needs_password(needs_password);
        let (t, d) = clock();
        c.set_time(t.into());
        c.set_date(d.into());
        c.on_submit(|| {
            SUBMIT.with(|s| s.set(true));
        });
        c.on_recover(|| {
            RECOVER.with(|s| s.set(true));
        });
        c.on_alarm_answer(|a| {
            ALARM_ANSWER.with(|s| *s.borrow_mut() = Some(a.to_string()));
        });
        if kind == ScreenKind::Lock {
            let (text, snooze) = ALARM.with(|a| a.borrow().clone());
            c.set_alarm(text.into());
            c.set_alarm_snooze(snooze);
        }
        c.on_power(|what| {
            let arg = if what == "restart" { "reboot" } else { "poweroff" };
            // At the computer itself this needs no password (design 3.3).
            let _ = std::process::Command::new("transom").arg(arg).stdin(std::process::Stdio::null()).spawn();
        });
        let mut to_login = None;
        if kind == ScreenKind::Greeter {
            // fd 3 goes to transom-login, fd 4 brings its answers.
            to_login = Some(unsafe { std::fs::File::from_raw_fd(3) });
            let from = unsafe { std::fs::File::from_raw_fd(4) };
            let mut pending = String::new();
            let _ = self.handle.insert_source(Generic::new(from, Interest::READ, Mode::Level), move |_, f, data| {
                use std::io::Read;
                let mut buf = [0u8; 1024];
                let n = match unsafe { f.get_mut() }.read(&mut buf) {
                    Ok(0) | Err(_) => return Ok(PostAction::Remove),
                    Ok(n) => n,
                };
                pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                while let Some(i) = pending.find('\n') {
                    let line: String = pending.drain(..=i).collect();
                    let f: Vec<String> = line.trim_end_matches('\n').split('\t').map(proto::decode).collect();
                    if f.first().map(String::as_str) == Some("recovered") {
                        data.recovery_answer(f.get(1).cloned().unwrap_or_default());
                    } else {
                        data.login_answer(f.first().map(String::as_str) == Some("ok"), f.get(1).cloned().unwrap_or_default());
                    }
                }
                Ok(PostAction::Continue)
            });
        }
        if let Some(o) = self.space.outputs().next() {
            if let Some(g) = self.space.output_geometry(o) {
                ui.set_size(g.size.w as u32, g.size.h as u32);
            }
        }
        ui.component.invoke_take_keys();
        self.screen = Some(Screen { kind, ui, names, to_login });
        // No program keeps the keyboard while the screen is up.
        if let Some(k) = self.seat.get_keyboard() {
            k.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        let shown = CLOCK.with(|c| { c.set(c.get() + 1); c.get() });
        self.screen_clock(shown);
        if kind == ScreenKind::Greeter {
            self.screen_people(shown, accounts_changed_at());
        }
        self.redraw_again_soon();
    }

    /// The sign-in screen's accounts kept up to date (every few seconds,
    /// while it shows).
    fn screen_people(&mut self, shown: u64, seen: Vec<Option<SystemTime>>) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let _ = self.handle.insert_source(Timer::from_duration(std::time::Duration::from_secs(3)), move |_, _, data| {
            if CLOCK.with(|c| c.get()) != shown {
                return TimeoutAction::Drop;
            }
            let now = accounts_changed_at();
            if now != seen {
                if let Some(s) = &mut data.screen {
                    let (names, people, _) = people_of(s.kind, data.remote);
                    s.names = names;
                    s.ui.component.set_people(ModelRc::new(VecModel::from(people)));
                    s.ui.component.set_chosen(0);
                }
                data.redraw();
            }
            data.screen_people(shown, now);
            TimeoutAction::Drop
        });
    }

    /// Keeps the time on the screen right, once a minute while it shows
    /// (`shown`: which showing of the screen; an earlier showing's timer
    /// stops, so locking again doesn't add another clock).
    fn screen_clock(&mut self, shown: u64) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let secs = SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let wait = std::time::Duration::from_secs(60 - secs % 60);
        let _ = self.handle.insert_source(Timer::from_duration(wait), move |_, _, data| {
            if CLOCK.with(|c| c.get()) != shown {
                return TimeoutAction::Drop;
            }
            let Some(s) = &data.screen else { return TimeoutAction::Drop };
            let (t, d) = clock();
            s.ui.component.set_time(t.into());
            s.ui.component.set_date(d.into());
            data.redraw();
            data.screen_clock(shown);
            TimeoutAction::Drop
        });
    }

    pub fn hide_screen(&mut self) {
        if self.screen.take().is_some() {
            self.focus_top(SERIAL_COUNTER.next_serial());
            self.redraw();
            // A prompt that came while locked shows now.
            self.next_prompt();
        }
    }

    /// Passes input to the screen (or the secure prompt).
    pub fn screen_event(&mut self, ev: WindowEvent) {
        if self.screen.is_none() {
            if self.prompt.is_some() {
                self.prompt_event(ev);
            } else if self.capture.picker.is_some() {
                self.picker_event(ev);
            } else if self.capture.snip.is_some() {
                self.snip_event(ev);
            } else {
                self.switcher_event(ev);
            }
            self.redraw();
            return;
        }
        if let Some(s) = &self.screen {
            s.ui.dispatch(ev);
        }
        if SUBMIT.with(|s| s.replace(false)) {
            self.screen_submit();
        }
        if RECOVER.with(|s| s.replace(false)) {
            self.screen_recover();
        }
        if let Some(a) = ALARM_ANSWER.with(|s| s.borrow_mut().take()) {
            self.alarm_answer(&a);
            self.screen_alarm(String::new(), false);
        }
        self.redraw();
    }

    /// An alarm ringing, from the shell (R16): kept for a lock screen
    /// shown later, and shown on one up now; empty: it stopped.
    pub fn screen_alarm(&mut self, text: String, snooze: bool) {
        ALARM.with(|a| *a.borrow_mut() = (text.clone(), snooze));
        if let Some(s) = &self.screen {
            if s.kind == ScreenKind::Lock {
                s.ui.component.set_alarm(text.into());
                s.ui.component.set_alarm_snooze(snooze);
                s.ui.touch();
                self.redraw();
            }
        }
    }

    fn screen_submit(&mut self) {
        let Some(s) = &mut self.screen else { return };
        let c = &s.ui.component;
        let mut name = s.names.get(c.get_chosen().max(0) as usize).cloned().unwrap_or_default();
        if name.is_empty() && s.kind == ScreenKind::Greeter {
            name = c.get_other_name().trim().to_string();
        }
        let pw = c.get_password().to_string();
        c.set_busy(true);
        c.set_message("".into());
        match s.kind {
            ScreenKind::Greeter => {
                if let Some(f) = &mut s.to_login {
                    let _ = proto::send(&mut *f, &["signin", &name, &pw]);
                    let _ = f.flush();
                }
            }
            ScreenKind::Lock => {
                // Checked by authd off the main loop (a wrong password is slow on purpose).
                let (tx, rx) = channel::channel::<Result<(), String>>();
                std::thread::spawn(move || {
                    let _ = tx.send(check_password(&pw));
                });
                let _ = self.handle.insert_source(rx, |ev, _, data| {
                    if let channel::Event::Msg(r) = ev {
                        match r {
                            Ok(()) => data.hide_screen(),
                            Err(e) => data.login_answer(false, e),
                        }
                    }
                });
            }
        }
    }

    /// Forgot password (R15): the recovery key and new password go to
    /// transom-login, which asks authd.
    fn screen_recover(&mut self) {
        let Some(s) = &mut self.screen else { return };
        if s.kind != ScreenKind::Greeter {
            return;
        }
        let c = &s.ui.component;
        let (name, key, new) = (c.get_other_name().trim().to_string(), c.get_rec_key().to_string(), c.get_rec_new().to_string());
        if new != c.get_rec_new2().as_str() {
            return;
        }
        c.set_busy(true);
        c.set_message("".into());
        if let Some(f) = &mut s.to_login {
            let _ = proto::send(&mut *f, &["recover", &name, &key, &new]);
            let _ = f.flush();
        }
    }

    /// transom-login's answer to a recovery: the password was changed (back
    /// to signing in, with the message), or why not.
    fn recovery_answer(&mut self, message: String) {
        if let Some(s) = &self.screen {
            let c = &s.ui.component;
            c.set_busy(false);
            c.set_rec_key("".into());
            c.set_rec_new("".into());
            c.set_rec_new2("".into());
            let done = message.starts_with("ok:");
            if done {
                c.set_recovering(false);
            }
            c.set_message(message.trim_start_matches("ok:").trim_start_matches("error:").trim().into());
        }
        self.redraw();
    }

    /// transom-login's (or authd's) answer.
    fn login_answer(&mut self, ok: bool, message: String) {
        if ok {
            // The sign-in screen's work is done: the session starts once it closes.
            if self.screen.as_ref().is_some_and(|s| s.kind == ScreenKind::Greeter) {
                self.running.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            return;
        }
        if let Some(s) = &self.screen {
            let c = &s.ui.component;
            c.set_busy(false);
            c.set_password("".into());
            c.set_message(message.into());
        }
        self.redraw();
    }
}

thread_local! {
    static SUBMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static RECOVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The alarm ringing now (text, offers snooze), and the lock screen's
    /// answer to it.
    static ALARM: std::cell::RefCell<(String, bool)> = const { std::cell::RefCell::new((String::new(), false)) };
    static ALARM_ANSWER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Asks transom-authd whether the password is the signed-in user's.
fn check_password(pw: &str) -> Result<(), String> {
    let conn = std::os::unix::net::UnixStream::connect(proto::SOCKET).map_err(|_| "The sign-in service isn't running.".to_string())?;
    proto::send(&conn, &["check", pw]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let reply = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("no answer")?;
    if reply.first().map(String::as_str) == Some("ok") {
        Ok(())
    } else {
        Err(reply.get(1).cloned().unwrap_or_else(|| "The password is incorrect. Try again.".into()))
    }
}
