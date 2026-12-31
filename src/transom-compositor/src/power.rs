//! Power, for the session: the screen turns off and the computer sleeps when
//! nobody has used it for a while (`[power]` in system.ini), the screen
//! locks before the computer sleeps, and the power service's own requests
//! (closing the lid with `lid = lock`) are followed.
//!
//! The power service is transom-powerd (/run/transom/power.sock). A program
//! that shows a video asks for the screen to stay on (idle-inhibit protocol);
//! a full-screen window does too, so games never blank.

use crate::state::{AnvilState, Backend};
use smithay::reexports::calloop::channel;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::RegistrationToken;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use transom_config::power::Power;
use transom_ini::Document;

const SOCKET: &str = "/run/transom/power.sock";

enum Msg {
    Status(String),
    Sleeping,
    Woke,
    Lock,
}

#[derive(Debug)]
pub struct PowerState {
    settings: Power,
    last_activity: Instant,
    /// The screens are off for idleness (any input turns them on again).
    pub screens_off: bool,
    on_battery: bool,
    /// The watch connection to the power service, for answering `ready`.
    link: Arc<Mutex<Option<UnixStream>>>,
    timer: Option<RegistrationToken>,
}

impl PowerState {
    pub fn new() -> PowerState {
        let settings = transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES)))
            .map(|l| l.config.power)
            .unwrap_or_else(|_| transom_config::power::power(&Document::parse("", "none").unwrap()).unwrap());
        PowerState { settings, last_activity: Instant::now(), screens_off: false, on_battery: false, link: Arc::new(Mutex::new(None)), timer: None }
    }

    /// The power settings again (system.ini changed since sign-in, e.g.
    /// `sleep_after = never`): read when the idle timer fires, so a change
    /// applies without signing in again. A file that doesn't load keeps the
    /// settings in use.
    fn reload(&mut self) {
        if let Ok(l) = transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))) {
            self.settings = l.config.power;
        }
    }

    fn screen_off_after(&self) -> Option<Duration> {
        if self.on_battery { self.settings.screen_off_after_on_battery } else { self.settings.screen_off_after }
    }

    fn sleep_after(&self) -> Option<Duration> {
        if self.on_battery { self.settings.sleep_after_on_battery } else { self.settings.sleep_after }
    }
}

impl Default for PowerState {
    fn default() -> Self {
        PowerState::new()
    }
}

/// Sends one request to the power service.
pub fn request(line: &str) -> Result<String, String> {
    let mut s = UnixStream::connect(SOCKET).map_err(|e| format!("the power service isn't running: {e}"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    writeln!(s, "{line}").map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).map_err(|e| e.to_string())?;
    Ok(reply.trim().to_string())
}

impl<B: Backend + 'static> AnvilState<B> {
    /// Connects to the power service (again, if it restarts) and starts the
    /// idle timer.
    pub fn start_power(&mut self) {
        let (tx, rx) = channel::channel::<Msg>();
        let link = self.power.link.clone();
        std::thread::spawn(move || {
            loop {
                if let Ok(mut s) = UnixStream::connect(SOCKET) {
                    if writeln!(s, "watch-sleep").is_ok() {
                        *link.lock().unwrap() = s.try_clone().ok();
                        for line in BufReader::new(s).lines() {
                            let Ok(line) = line else { break };
                            let m = match line.split(' ').next().unwrap_or("") {
                                "status" => Msg::Status(line.clone()),
                                "sleeping" => Msg::Sleeping,
                                "woke" => Msg::Woke,
                                "lock" => Msg::Lock,
                                _ => continue,
                            };
                            if tx.send(m).is_err() {
                                return;
                            }
                        }
                        *link.lock().unwrap() = None;
                    }
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
        let _ = self.handle.insert_source(rx, |event, _, data| {
            let channel::Event::Msg(m) = event else { return };
            match m {
                Msg::Status(line) => {
                    let battery = line.split(' ').any(|w| w == "ac=no") && !line.split(' ').any(|w| w == "battery=none");
                    if battery != data.power.on_battery {
                        data.power.on_battery = battery;
                        data.arm_idle();
                    }
                }
                Msg::Sleeping => {
                    // Locked before the computer sleeps, so whoever opens it
                    // next needs the password.
                    data.lock_screen();
                    data.redraw();
                    if let Some(s) = data.power.link.lock().unwrap().as_mut() {
                        let _ = writeln!(s, "ready");
                    }
                }
                Msg::Woke => data.activity(),
                Msg::Lock => {
                    data.lock_screen();
                    data.redraw();
                }
            }
        });
        self.arm_idle();
    }

    /// Someone used the computer: the screens come back if they were off.
    pub fn activity(&mut self) {
        self.power.last_activity = Instant::now();
        if self.power.screens_off {
            self.power.screens_off = false;
            self.backend_data.set_screens_on(true);
            self.redraw();
        }
    }

    /// Whether something wants the screen to stay on: a program's idle
    /// inhibitor (videos) or a full-screen window (games).
    fn kept_awake(&mut self) -> bool {
        self.idle_inhibitors.retain(|s| smithay::utils::IsAlive::alive(s));
        !self.idle_inhibitors.is_empty() || self.space.outputs().any(|o| o.user_data().get::<crate::shell::FullscreenSurface>().and_then(|f| f.get()).is_some())
    }

    /// Sets the idle timer for the next thing due: the screen going off,
    /// or sleep. One wake-up per idle period, none while busy.
    pub fn arm_idle(&mut self) {
        if let Some(t) = self.power.timer.take() {
            self.handle.remove(t);
        }
        let idle = self.power.last_activity.elapsed();
        let next = [self.power.screen_off_after().filter(|_| !self.power.screens_off), self.power.sleep_after()]
            .into_iter()
            .flatten()
            .filter(|d| *d > idle)
            .min();
        let Some(due) = next else { return };
        let wait = due - idle + Duration::from_millis(100);
        self.power.timer = self
            .handle
            .insert_source(Timer::from_duration(wait), |_, _, data| {
                data.power.timer = None;
                data.idle_check();
                TimeoutAction::Drop
            })
            .ok();
    }

    fn idle_check(&mut self) {
        self.power.reload();
        if self.kept_awake() {
            self.power.last_activity = Instant::now();
            self.arm_idle();
            return;
        }
        let idle = self.power.last_activity.elapsed();
        if self.power.sleep_after().is_some_and(|d| idle >= d) {
            tracing::info!("idle for {}s: asking the power service to sleep", idle.as_secs());
            // Once awake, idleness counts from then.
            self.power.last_activity = Instant::now();
            std::thread::spawn(|| {
                if let Err(e) = request("idle") {
                    tracing::warn!("can't sleep: {e}");
                }
            });
        } else if !self.power.screens_off && self.power.screen_off_after().is_some_and(|d| idle >= d) {
            tracing::info!("idle for {}s: turning the screens off", idle.as_secs());
            self.power.screens_off = true;
            self.backend_data.set_screens_on(false);
        }
        self.arm_idle();
    }
}
