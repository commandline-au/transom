//! Settings (roadmap step 11): every setting of system.ini, as described in
//! transom_config::settings, page by page. Changes are gathered and applied
//! together through `transom admin config change` (one approval on the
//! secure prompt); transom-authd checks the result exactly as Transom will
//! read it, so a value Transom wouldn't take is refused with the reason.

use crate::{AccountRow, SetRow, SettingsWindow};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use transom_config::settings::{self, Kind, Page, Setting};

struct St {
    w: slint::Weak<SettingsWindow>,
    config: Option<transom_config::Config>,
    all: Vec<Setting>,
    page: usize,
    /// On a page of one section at a time: which (its section name).
    section: Option<String>,
    /// (section, key) -> the new value (None: back to built-in).
    pending: BTreeMap<(String, String), Option<String>>,
    /// The built-in settings alone: what a reset setting goes back to, shown
    /// as soon as Reset is pressed (it showed empty until applied, which for
    /// Where updates come from reads as "never looks"; the M4700, 2026-12-31).
    defaults: Option<transom_config::Config>,
}

thread_local! {
    static S: RefCell<Option<St>> = const { RefCell::new(None) };
}

fn with(f: impl FnOnce(&mut St)) {
    S.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(t) = s.as_mut() {
                f(t);
            }
        }
    });
}

fn load() -> Option<transom_config::Config> {
    transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).ok().map(|l| l.config)
}

impl St {
    fn current_page(&self) -> Option<Page> {
        Page::ALL.get(self.page).copied()
    }

    /// The sections of a page that shows one at a time, in order.
    fn sections(&self) -> Vec<String> {
        let Some(page) = self.current_page().filter(|p| p.chooses_section()) else { return Vec::new() };
        let mut v: Vec<String> = Vec::new();
        for s in self.all.iter().filter(|s| s.page == page) {
            if !v.contains(&s.section) {
                v.push(s.section.clone());
            }
        }
        v
    }

    fn page_settings(&self) -> Vec<&Setting> {
        let Some(page) = self.current_page() else { return Vec::new() };
        let sections = self.sections();
        let chosen = self.section.clone().filter(|s| sections.contains(s)).or_else(|| sections.first().cloned());
        self.all.iter().filter(|s| s.page == page && (!page.chooses_section() || Some(&s.section) == chosen.as_ref())).collect()
    }

    /// A new named section (an interface, game server or service): its
    /// rows, empty, to fill in; nothing is written until Apply.
    fn add_section(&mut self, name: &str) {
        let Some(page) = self.current_page() else { return };
        if let Err(e) = settings::check_new_name(page, name) {
            if let Some(w) = self.w.upgrade() {
                w.set_message(e.into());
            }
            return;
        }
        let rows = settings::section_rows(page, name);
        let Some(sec) = rows.first().map(|r| r.section.clone()) else { return };
        if !self.all.iter().any(|s| s.section.eq_ignore_ascii_case(&sec)) {
            // At the top of its page, where it is seen.
            let at = self.all.iter().position(|s| s.page == page).unwrap_or(self.all.len());
            self.all.splice(at..at, rows);
        }
        self.section = Some(sec);
        if let Some(w) = self.w.upgrade() {
            w.set_new_section("".into());
        }
        self.show();
    }

    fn show(&self) {
        let Some(w) = self.w.upgrade() else { return };
        let Some(c) = &self.config else { return };
        let page = self.current_page();
        let sections = self.sections();
        let names: Vec<SharedString> = sections.iter().map(|s| SharedString::from(s.split_once('.').map_or(s.as_str(), |(_, n)| n))).collect();
        let chosen = self.section.as_ref().and_then(|s| sections.iter().position(|x| x == s)).unwrap_or(0);
        w.set_sections(ModelRc::new(VecModel::from(names)));
        w.set_section(chosen as i32);
        let (add, hint) = page.and_then(|p| p.adds()).unwrap_or(("", ""));
        w.set_add_label(add.into());
        w.set_add_hint(hint.into());
        // Managed mode (R13): the organisation's settings are theirs.
        let managed = transom_config::managed_settings();
        let rows: Vec<SetRow> = self
            .page_settings()
            .into_iter()
            .map(|s| {
                let (current, custom) = settings::value(c, s);
                let locked = managed.iter().any(|(sec, key)| sec.eq_ignore_ascii_case(&s.section) && key.eq_ignore_ascii_case(&s.key));
                let pending = self.pending.get(&(s.section.clone(), s.key.clone()));
                let value = match pending {
                    Some(Some(v)) => v.clone(),
                    Some(None) => self.defaults.as_ref().map(|d| settings::value(d, s).0).unwrap_or_default(),
                    None => current,
                };
                let (kind, choices, choice) = match s.kind {
                    Kind::Bool => (0, Vec::new(), 0),
                    Kind::Text => (1, Vec::new(), 0),
                    Kind::Number { .. } => (3, Vec::new(), 0),
                    Kind::Choice(list) => (2, list.iter().map(|(_, l)| SharedString::from(*l)).collect(), list.iter().position(|(v, _)| *v == value).unwrap_or(0) as i32),
                };
                SetRow {
                    label: s.label.clone().into(),
                    help: if locked { format!("Set by your organisation (managed mode): it can't be changed here. {}", s.help).into() } else { s.help.clone().into() },
                    kind,
                    value: value.into(),
                    choices: ModelRc::new(VecModel::from(choices)),
                    choice,
                    pending: pending.is_some(),
                    custom,
                }
            })
            .collect();
        w.set_rows(ModelRc::new(VecModel::from(rows)));
        w.set_pending_count(self.pending.len() as i32);
        if !self.pending.is_empty() {
            w.set_summary(format!("{} not applied yet", if self.pending.len() == 1 { "1 change".into() } else { format!("{} changes", self.pending.len()) }).into());
        }
    }

    /// A value typed or chosen; the same as before means no change.
    fn edit(&mut self, i: usize, value: String) {
        let Some(s) = self.page_settings().get(i).map(|s| (*s).clone()) else { return };
        let Some(c) = &self.config else { return };
        let (current, _) = settings::value(c, &s);
        let key = (s.section.clone(), s.key.clone());
        if value.trim() == current {
            self.pending.remove(&key);
        } else {
            self.pending.insert(key, Some(value.trim().to_string()));
        }
        // A text box keeps its own text while typing: only the count changes.
        if let Some(w) = self.w.upgrade() {
            w.set_pending_count(self.pending.len() as i32);
            w.set_summary(if self.pending.is_empty() { "".into() } else { format!("{} not applied yet", self.pending.len()).into() });
        }
    }

    fn pick(&mut self, i: usize, choice: usize) {
        let Some(s) = self.page_settings().get(i).map(|s| (*s).clone()) else { return };
        if let Kind::Choice(list) = s.kind {
            if let Some((v, _)) = list.get(choice) {
                self.edit(i, v.to_string());
                self.show();
            }
        }
    }

    fn reset(&mut self, i: usize) {
        let Some(s) = self.page_settings().get(i).map(|s| (*s).clone()) else { return };
        self.pending.insert((s.section.clone(), s.key.clone()), None);
        self.show();
    }

    fn apply(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let mut args: Vec<String> = vec!["admin".into(), "config".into(), "change".into()];
        for ((sec, key), v) in &self.pending {
            match v {
                Some(v) => args.extend(["set".into(), sec.clone(), key.clone(), v.clone()]),
                None => args.extend(["unset".into(), sec.clone(), key.clone()]),
            }
        }
        if let Some(w) = self.w.upgrade() {
            w.set_summary("Applying…".into());
        }
        std::thread::spawn(move || {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            let result = crate::software::run_quiet("transom", &a);
            let _ = slint::invoke_from_event_loop(move || {
                with(|t| {
                    match &result {
                        Ok(text) => {
                            t.pending.clear();
                            t.config = load();
                            if let Some(c) = &t.config {
                                t.all = settings::all(c);
                            }
                            if let Some(w) = t.w.upgrade() {
                                w.set_summary(text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("Saved.").trim().to_string().into());
                                // The Updates page's line says where updates come from.
                                crate::updates_page::refresh(&w);
                            }
                        }
                        Err(e) if e.contains("cancelled") => {
                            if let Some(w) = t.w.upgrade() {
                                w.set_summary("Not applied (cancelled).".into());
                            }
                        }
                        Err(e) => {
                            if let Some(w) = t.w.upgrade() {
                                w.set_message(format!("Not applied: {e}").into());
                            }
                        }
                    }
                    t.show();
                })
            });
        });
    }
}

/// The accounts people sign in with (not the live one), from accounts.ini.
/// The Personalise page: the person's desktop.ini as it is now.
fn personal(w: &SettingsWindow) {
    let d = transom_ui::desktop();
    w.set_dark(d.theme == transom_ui::Theme::Dark);
    w.set_schemes(ModelRc::new(VecModel::from(transom_ui::SCHEMES.iter().filter_map(|s| transom_ui::scheme_colours(s.0).map(|c| c.0)).collect::<Vec<_>>())));
    let names: Vec<SharedString> = transom_ui::SCHEMES.iter().map(|s| {
        let mut n = s.0.to_string();
        n[..1].make_ascii_uppercase();
        SharedString::from(n)
    }).collect();
    w.set_scheme_names(ModelRc::new(VecModel::from(names)));
    w.set_scheme(transom_ui::SCHEMES.iter().position(|s| s.0 == d.scheme).map_or(-1, |i| i as i32));
    w.set_taskbar_left(d.taskbar_left);
    w.set_taskbar_clear(d.taskbar_clear);
    let path = std::path::PathBuf::from(&d.wallpaper);
    let shown = transom_config::drives::to_windows(&path, &transom_config::drives::list());
    let slideshow = !d.wallpaper.is_empty() && path.is_dir();
    w.set_wallpaper_text(if d.wallpaper.is_empty() { "Transom's own background, in the colours above.".into() } else if slideshow { format!("A slideshow of the pictures in {shown}").into() } else { format!("The picture {shown}").into() });
    w.set_slideshow(slideshow);
    w.set_mail_web(d.mail_web.clone().into());
    w.set_tips_on(transom_config::tips::on());
    w.set_slide_minutes(match d.wallpaper_minutes { 0..=9 => 0, 10..=22 => 1, 23..=45 => 2, 46..=600 => 3, _ => 4 });
    w.set_has_touchpad(std::fs::read_dir("/run/udev/data").ok().is_some_and(|rd| rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("c13:")).any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.lines().any(|l| l == "E:ID_INPUT_TOUCHPAD=1")))));
    w.set_tp_tap(d.touchpad_tap);
    w.set_tp_two(d.touchpad_two_finger_tap);
    w.set_tp_reverse(d.touchpad_reverse_scroll);
    w.set_tp_off(d.touchpad_off_with_mouse);
    w.set_pointer_speed(d.pointer_speed as f32);
}

/// The accounts page's role numbers: 0 administrator, 1 standard, 2 limited.
const ROLES: [&str; 3] = ["administrator", "standard", "limited"];

fn accounts() -> Vec<(String, String, i32, bool)> {
    use transom_config::accounts::{self, Accounts};
    let me = unsafe { libc::getuid() };
    Accounts::load(Path::new(accounts::DEFAULTS), Some(Path::new(accounts::ACCOUNTS)))
        .map(|(a, _)| a.users.into_iter().filter(|u| u.role.is_user()).map(|u| (u.name, u.full_name, ROLES.iter().position(|r| *r == u.role.key()).unwrap_or(1) as i32, u.uid == me)).collect())
        .unwrap_or_default()
}

fn show_accounts(w: &SettingsWindow) {
    let rows: Vec<AccountRow> = accounts().into_iter().map(|(name, full, role, me)| AccountRow { name: name.into(), full_name: full.into(), role, me }).collect();
    w.set_accounts(ModelRc::new(VecModel::from(rows)));
}

/// An account change through authd (asked on the secure prompt), then the
/// list again and what happened.
fn account_change(w: &SettingsWindow, fields: Vec<String>) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let f: Vec<&str> = fields.iter().map(String::as_str).collect();
        let r = crate::installer::request(&f);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            match r {
                Ok(text) => w.set_message(text.into()),
                Err(e) if e.contains("cancelled") || e.contains("refused") => {}
                Err(e) => w.set_message(format!("Not changed: {e}").into()),
            }
            show_accounts(&w);
        });
    });
}

/// A password (R16, docs/accounts.md): your own through authd's `password`
/// message, as `transom password` does (the current one checked, the
/// sign-in keyring wrapped again so the browser's saved passwords stay);
/// someone else's as an administrator's change on the secure prompt, as
/// `transom admin account password NAME` (their saved passwords can't be
/// read afterwards).
fn password_change(w: &SettingsWindow, name: String, me: bool, current: String, new: String) {
    w.set_pw_busy(true);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let r = if me { crate::fsview::authd_ask(&["password", &current, &new]).map(|_| "Your password is changed. Use it from now on, at sign-in and on the secure prompt.".to_string()) } else { crate::installer::request(&["account-password", &name, &new]) };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_pw_busy(false);
            match r {
                Ok(text) => {
                    w.set_message(text.into());
                    w.set_pw_for(-1);
                    w.set_pw_current("".into());
                    w.set_pw_new("".into());
                    w.set_pw_new2("".into());
                }
                Err(e) if e.contains("cancelled") || e == "refused" => {}
                Err(e) => w.set_message(format!("Not changed: {e}").into()),
            }
        });
    });
}

/// The Accessibility page's values (R14), from the person's settings.
fn access_page(w: &SettingsWindow) {
    let a = transom_config::access::load();
    let pos = |v: u32, opts: &[u32]| opts.iter().position(|o| *o == v).unwrap_or(0) as i32;
    w.set_ax_text_size(pos(a.text_size, &[100, 125, 150, 175, 200, 225]));
    w.set_ax_pointer_size(transom_config::access::POINTER_SIZES.iter().position(|s| s.0 == a.pointer_size).unwrap_or(0) as i32);
    w.set_ax_high_contrast(a.high_contrast);
    w.set_ax_magnifier_step(pos(a.magnifier_step, &[25, 50, 100, 200]));
    w.set_ax_screen_reader(a.screen_reader);
    w.set_ax_reader_running(crate::screen_reader::running());
    w.set_ax_sticky(a.sticky_keys);
    w.set_ax_sticky_shortcut(a.sticky_shortcut);
    w.set_ax_bounce(pos(a.bounce_ms, &[0, 300, 500, 1000]));
    w.set_ax_slow(pos(a.slow_ms, &[0, 300, 500, 1000]));
    w.set_ax_mouse_keys(a.mouse_keys);
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    let w = SettingsWindow::new().map_err(|e| e.to_string())?;
    let config = load().ok_or("the settings can't be read (transom config show says why)")?;
    let all = settings::all(&config);
    // `transom-settings PAGE`: open at a page (its number).
    // (`transom-settings personalise`, `display`, `mouse`, `printers` and `wifi` open those pages.)
    let page = match args.first().map(String::as_str) {
        Some("personalise") => Page::ALL.len() + 1,
        Some("display") => Page::ALL.len() + 2,
        Some("security") => Page::ALL.iter().position(|p| *p == Page::Security).unwrap_or(0),
        Some("updates") => Page::ALL.iter().position(|p| *p == Page::Updates).unwrap_or(0),
        Some("mouse" | "touchpad") => Page::ALL.len() + 3,
        Some("printers") => Page::ALL.len() + 4,
        Some("wifi") => Page::ALL.len() + 5,
        Some("accessibility") => Page::ALL.len() + 6,
        Some("vpn") => Page::ALL.len() + 7,
        a => a.and_then(|p| p.parse::<usize>().ok()).filter(|p| *p <= Page::ALL.len() + 7).unwrap_or(0),
    };
    let mut titles: Vec<SharedString> = Page::ALL.iter().map(|p| SharedString::from(p.title())).collect();
    titles.push("Accounts".into());
    titles.push("Personalise".into());
    titles.push("Display".into());
    titles.push("Mouse and touchpad".into());
    titles.push("Printers".into());
    titles.push("Wi-Fi".into());
    titles.push("Accessibility".into());
    titles.push("VPN".into());
    w.set_pages(ModelRc::new(VecModel::from(titles)));
    w.set_access_page(Page::ALL.len() as i32 + 6);
    crate::vpn_page::init(&w, Page::ALL.len() as i32 + 7);
    access_page(&w);
    w.on_set_access({
        let weak = w.as_weak();
        move |k, v| {
            if let Err(e) = transom_config::access::set(&k, &v) {
                if let Some(w) = weak.upgrade() {
                    w.set_message(e.into());
                }
            }
            if let Some(w) = weak.upgrade() {
                access_page(&w);
            }
        }
    });
    w.on_reader_now({
        let weak = w.as_weak();
        move |on| {
            let _ = std::process::Command::new("transom-screen-reader").arg(if on { "on" } else { "off" }).status();
            if let Some(w) = weak.upgrade() {
                access_page(&w);
            }
        }
    });
    w.set_accounts_page(Page::ALL.len() as i32);
    w.set_personal_page(Page::ALL.len() as i32 + 1);
    w.set_display_page(Page::ALL.len() as i32 + 2);
    night_light_init(&w);
    w.set_mouse_page(Page::ALL.len() as i32 + 3);
    let printers_page = Page::ALL.len() as i32 + 4;
    crate::printers_page::init(&w, printers_page);
    let wifi_page = Page::ALL.len() as i32 + 5;
    crate::wifi_page::init(&w, wifi_page);
    let security_page = Page::ALL.iter().position(|p| *p == Page::Security).unwrap_or(0) as i32;
    crate::security_page::init(&w, security_page);
    let system_page = Page::ALL.iter().position(|p| *p == Page::System).unwrap_or(0) as i32;
    crate::recovery_page::init(&w, system_page);
    let updates_page = Page::ALL.iter().position(|p| *p == Page::Updates).unwrap_or(0) as i32;
    crate::updates_page::init(&w, updates_page);
    display::init(&w);
    personal(&w);
    let weak = w.as_weak();
    transom_ui::on_desktop_changed(move |_| {
        if let Some(w) = weak.upgrade() {
            personal(&w);
        }
    });
    let weak = w.as_weak();
    w.on_set_desktop(move |k, v| {
        // A scheme is written as quick settings writes it: its name and its
        // accent.
        let v = if k == "scheme" { v.to_lowercase().into() } else { v };
        if k == "scheme" {
            if let Some(s) = transom_ui::SCHEMES.iter().find(|s| s.0 == v.as_str()) {
                let _ = transom_ui::set_desktop("accent", s.1);
            }
        }
        if let Err(e) = transom_ui::set_desktop(&k, &v) {
            if let Some(w) = weak.upgrade() {
                w.set_message(e.into());
            }
        }
        if let Some(w) = weak.upgrade() {
            personal(&w);
        }
    });
    w.on_set_tips(|on| transom_config::tips::set_on(on));
    w.on_choose_picture(|folder| {
        let opts = crate::filedialog::Options {
            saving: false,
            start: Some(crate::fsview::home().join("Pictures")),
            file_name: String::new(),
            filters: vec![crate::filedialog::Filter { label: "Pictures", exts: &["png", "jpg", "jpeg"] }],
            // A slideshow takes a folder (it asked for a picture in it, so a
            // folder couldn't be chosen, found on the Dell M4700).
            folder,
        };
        let _ = crate::filedialog::show(opts, move |chosen| {
            let Some(p) = chosen else { return };
            let _ = transom_ui::set_desktop("wallpaper", &p.to_string_lossy());
        });
    });
    show_accounts(&w);
    w.set_page(page as i32);
    S.with(|s| *s.borrow_mut() = Some(St { w: w.as_weak(), config: Some(config), all, page, section: None, pending: BTreeMap::new(), defaults: transom_config::Config::load(Path::new(transom_config::DEFAULTS), None).ok().map(|l| l.config) }));
    w.on_choose_section(|i| {
        with(|t| {
            t.section = t.sections().get(i as usize).cloned();
            t.show();
        })
    });
    let weak = w.as_weak();
    w.on_add_section(move || {
        let Some(w) = weak.upgrade() else { return };
        let name = w.get_new_section().trim().to_string();
        with(|t| t.add_section(&name));
    });
    let weak = w.as_weak();
    w.on_choose_page(move |p| {
        if let Some(w) = weak.upgrade() {
            crate::printers_page::shown(&w, p == printers_page);
            crate::wifi_page::shown(&w, p == wifi_page);
            crate::security_page::shown(&w, p == security_page);
            crate::recovery_page::shown(&w, p == system_page);
            crate::updates_page::shown(&w, p == updates_page);
        }
        with(|t| {
            t.page = p as usize;
            t.section = None;
            if let Some(w) = t.w.upgrade() {
                w.set_page(p);
            }
            t.show();
        })
    });
    w.on_edit(|i, v| with(|t| t.edit(i as usize, v.to_string())));
    w.on_pick(|i, c| with(|t| t.pick(i as usize, c as usize)));
    w.on_reset(|i| with(|t| t.reset(i as usize)));
    w.on_apply(|| with(|t| t.apply()));
    w.on_undo(|| {
        with(|t| {
            t.pending.clear();
            if let Some(w) = t.w.upgrade() {
                w.set_summary("".into());
            }
            t.show();
        })
    });
    w.on_dismiss(|| with(|t| if let Some(w) = t.w.upgrade() { w.set_message("".into()) }));
    let weak = w.as_weak();
    w.on_add_account(move || {
        let Some(w) = weak.upgrade() else { return };
        let name = w.get_new_name().trim().to_string();
        let problem = if !transom_config::accounts::valid_name(&name) {
            Some("The account name must start with a lower-case letter, then letters, digits, '-' or '_'.".to_string())
        } else if let Err(e) = transom_config::password::check_new(&w.get_new_password()) {
            Some(format!("The password: {e}."))
        } else if w.get_new_password() != w.get_new_password2() {
            Some("The two passwords are different.".into())
        } else {
            None
        };
        if let Some(p) = problem {
            w.set_message(p.into());
            return;
        }
        let role = ROLES.get(w.get_new_role() as usize).copied().unwrap_or("standard");
        let fields = vec!["account-add".into(), name, role.into(), w.get_new_full_name().trim().to_string(), w.get_new_password().to_string()];
        w.set_new_name("".into());
        w.set_new_full_name("".into());
        w.set_new_password("".into());
        w.set_new_password2("".into());
        w.set_new_role(1);
        account_change(&w, fields);
    });
    let weak = w.as_weak();
    w.on_set_role(move |i, role| {
        let Some(w) = weak.upgrade() else { return };
        let Some((name, _, now, _)) = accounts().into_iter().nth(i as usize) else { return };
        if now == role {
            return;
        }
        let Some(r) = ROLES.get(role as usize) else { return };
        account_change(&w, vec!["account-role".into(), name, r.to_string()]);
    });
    let weak = w.as_weak();
    w.on_pw_save(move || {
        let Some(w) = weak.upgrade() else { return };
        let Some((name, _, _, me)) = accounts().into_iter().nth(w.get_pw_for().max(0) as usize) else { return };
        let (current, new) = (w.get_pw_current().to_string(), w.get_pw_new().to_string());
        if let Err(e) = transom_config::password::check_new(&new) {
            w.set_message(format!("The new password: {e}.").into());
            return;
        }
        password_change(&w, name, me, current, new);
    });
    w.set_domain_me(transom_config::accounts::domain_user(unsafe { libc::getuid() }).is_some());
    let weak = w.as_weak();
    w.on_remove_account(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let Some((name, ..)) = accounts().into_iter().nth(i as usize) else { return };
        account_change(&w, vec!["account-remove".into(), name]);
    });
    with(|t| t.show());
    if page as i32 == printers_page {
        crate::printers_page::shown(&w, true);
    }
    if page as i32 == wifi_page {
        crate::wifi_page::shown(&w, true);
    }
    if page as i32 == security_page {
        crate::security_page::shown(&w, true);
    }
    if page as i32 == system_page {
        crate::recovery_page::shown(&w, true);
    }
    if page as i32 == updates_page {
        crate::updates_page::shown(&w, true);
    }
    w.run().map_err(|e| e.to_string())
}

/// The Display page: the screens drawn to scale, dragged into place as they
/// stand on the desk (the maintainer, 2026-11-24: a second monitor on the left
/// was extended to the right), each one's scale, and the main one. Written
/// to `~/Settings/displays.ini` (docs/hardware.md, Screens); the compositor
/// applies positions and scales at once.
mod display {
    use crate::{ScreenBox, SettingsWindow};
    use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
    use std::cell::RefCell;

    /// The scales offered, as displays.ini writes them ("auto" first).
    pub const SCALES: [&str; 10] = ["auto", "100%", "125%", "150%", "175%", "200%", "225%", "250%", "275%", "300%"];
    /// The drawing area, in its own pixels (the page's box is 240 high).
    const AREA: (f64, f64) = (600.0, 220.0);
    const PAD: f64 = 10.0;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Scr {
        pub name: String,
        /// The mode's pixels.
        pub px: (i32, i32),
        pub refresh: String,
        /// 0 for auto (then `auto_scale` is what is used).
        pub scale: f64,
        pub auto_scale: f64,
        pub x: i32,
        pub y: i32,
        pub main: bool,
        /// Its modes (width, height, refresh rate), the preferred one first.
        pub modes: Vec<(i32, i32, String)>,
        /// The mode its settings name (None: the preferred one).
        pub mode: Option<(i32, i32, String)>,
    }

    impl Scr {
        fn used_scale(&self) -> f64 {
            if self.scale > 0.0 { self.scale } else { self.auto_scale }
        }
        /// Its size on the desktop (scaled pixels), as positions count it.
        pub fn size(&self) -> (i32, i32) {
            let s = self.used_scale();
            ((self.px.0 as f64 / s).round() as i32, (self.px.1 as f64 / s).round() as i32)
        }
    }

    struct Page {
        screens: Vec<Scr>,
        loaded: Vec<Scr>,
        selected: usize,
        /// A new mode applied: the layout before it, until it is kept, and
        /// the seconds left before it is put back.
        trial: Option<(Vec<Scr>, i32)>,
        /// Drawing: scaled pixels to the area's, and the top-left shown.
        f: f64,
        origin: (i32, i32),
    }

    thread_local! {
        static P: RefCell<Option<Page>> = const { RefCell::new(None) };
    }

    /// The screens in use, from what the compositor publishes.
    pub fn read() -> Vec<Scr> {
        let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return Vec::new() };
        let Ok(doc) = transom_ini::Document::load(&std::path::Path::new(&dir).join("transom-displays.ini")) else { return Vec::new() };
        let settings = displays_doc();
        let mut v = Vec::new();
        for s in doc.sections() {
            let mode = s.value("mode").unwrap_or("");
            let (size, refresh) = mode.split_once('@').unwrap_or((mode, ""));
            let Some((w, h)) = size.split_once('x').and_then(|(w, h)| Some((w.trim().parse::<i32>().ok()?, h.trim().parse::<i32>().ok()?))) else { continue };
            let in_use = s.value("scale").and_then(|v| v.trim_end_matches('%').trim().parse::<f64>().ok()).map_or(1.0, |p| p / 100.0);
            let (x, y) = s.value("position").and_then(|p| p.split_once(',')).and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?))).unwrap_or((0, 0));
            // Its own setting: a number, or auto (the scale in use is then
            // the one chosen for it).
            let set = settings.as_ref().and_then(|d| d.value(&s.name, "scale")).map(|v| v.trim().to_string()).unwrap_or_default();
            let scale = set.trim_end_matches('%').trim().parse::<f64>().map_or(0.0, |p| if set.ends_with('%') { p / 100.0 } else { p });
            let modes: Vec<(i32, i32, String)> = s.value("modes").unwrap_or("").split(',').filter_map(parse_mode).collect();
            let mode = settings.as_ref().and_then(|d| d.value(&s.name, "mode")).and_then(parse_mode);
            v.push(Scr { name: s.name.clone(), px: (w, h), refresh: refresh.trim().to_string(), scale, auto_scale: in_use, x, y, main: s.value("main") == Some("yes"), modes, mode });
        }
        v
    }

    /// `1920x1080@60` (with or without ` (preferred)` after it).
    fn parse_mode(t: &str) -> Option<(i32, i32, String)> {
        let t = t.trim().trim_end_matches("(preferred)").trim();
        let (size, hz) = t.split_once('@').unwrap_or((t, "0"));
        let (w, h) = size.split_once('x')?;
        Some((w.trim().parse().ok()?, h.trim().parse().ok()?, hz.trim().to_string()))
    }

    fn mode_label(m: &(i32, i32, String), first: bool) -> String {
        format!("{} × {}, {} Hz{}", m.0, m.1, m.2, if first { " (recommended)" } else { "" })
    }

    fn displays_path() -> std::path::PathBuf {
        crate::fsview::home().join("Settings").join("displays.ini")
    }

    fn displays_doc() -> Option<transom_ini::Document> {
        transom_ini::Document::load(&displays_path()).ok()
    }

    /// Screen `i` moved to `to` (scaled pixels): placed against the nearest
    /// edge of another screen (touching it, overlapping none), then the
    /// whole layout moved so its top-left is 0,0.
    pub fn snap(screens: &mut [Scr], i: usize, to: (i32, i32)) {
        let (w, h) = screens[i].size();
        let mut best: Option<(i64, (i32, i32))> = None;
        for (j, o) in screens.iter().enumerate() {
            if j == i {
                continue;
            }
            let (ow, oh) = o.size();
            // Beside it (left or right), its top within reach of the other's;
            // above or below, its left within reach. Edges that nearly line up
            // (within a tenth of the screen, at least 40 pixels) are lined up.
            let reach = (h.min(w) / 10).max(40);
            let near = |v: i32, at: i32| if (v - at).abs() < reach { at } else { v };
            let y = near(near(to.1.clamp(o.y - h + 1, o.y + oh - 1), o.y), o.y + oh - h);
            let x = near(near(to.0.clamp(o.x - w + 1, o.x + ow - 1), o.x), o.x + ow - w);
            for c in [(o.x - w, y), (o.x + ow, y), (x, o.y - h), (x, o.y + oh)] {
                let overlaps = screens.iter().enumerate().any(|(k, s)| {
                    let (sw, sh) = s.size();
                    k != i && c.0 < s.x + sw && s.x < c.0 + w && c.1 < s.y + sh && s.y < c.1 + h
                });
                if overlaps {
                    continue;
                }
                let d = (c.0 - to.0) as i64 * (c.0 - to.0) as i64 + (c.1 - to.1) as i64 * (c.1 - to.1) as i64;
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, c));
                }
            }
        }
        if let Some((_, (x, y))) = best {
            screens[i].x = x;
            screens[i].y = y;
        }
        normalise(screens);
    }

    fn normalise(screens: &mut [Scr]) {
        let (mx, my) = (screens.iter().map(|s| s.x).min().unwrap_or(0), screens.iter().map(|s| s.y).min().unwrap_or(0));
        for s in screens.iter_mut() {
            s.x -= mx;
            s.y -= my;
        }
    }

    /// After a scale changed (sizes with it): every screen placed again
    /// against the main one's, on the side it was, in order of distance.
    fn tidy(screens: &mut [Scr], before: &[Scr]) {
        let Some(m) = screens.iter().position(|s| s.main).or((!screens.is_empty()).then_some(0)) else { return };
        let mut order: Vec<usize> = (0..screens.len()).filter(|&i| i != m).collect();
        let centre = |s: &Scr| {
            let (w, h) = s.size();
            (s.x + w / 2, s.y + h / 2)
        };
        let mc = centre(&before[m]);
        order.sort_by_key(|&i| {
            let c = centre(&before[i]);
            (c.0 - mc.0).abs() + (c.1 - mc.1).abs()
        });
        for i in order {
            // Where it was, measured from the main screen's top-left.
            let to = (screens[m].x + before[i].x - before[m].x, screens[m].y + before[i].y - before[m].y);
            snap(screens, i, to);
        }
        normalise(screens);
    }

    fn fill(w: &SettingsWindow) {
        P.with(|p| {
            let mut p = p.borrow_mut();
            let Some(p) = p.as_mut() else { return };
            let (minx, miny) = (p.screens.iter().map(|s| s.x).min().unwrap_or(0), p.screens.iter().map(|s| s.y).min().unwrap_or(0));
            let maxx = p.screens.iter().map(|s| s.x + s.size().0).max().unwrap_or(1);
            let maxy = p.screens.iter().map(|s| s.y + s.size().1).max().unwrap_or(1);
            // Room around the layout to drag a screen to any side.
            let (bw, bh) = ((maxx - minx).max(1) as f64 * 1.6, (maxy - miny).max(1) as f64 * 1.6);
            p.f = ((AREA.0 - 2.0 * PAD) / bw).min((AREA.1 - 2.0 * PAD) / bh);
            let shown = ((maxx - minx) as f64 * p.f, (maxy - miny) as f64 * p.f);
            let off = ((AREA.0 - shown.0) / 2.0, (AREA.1 - shown.1) / 2.0);
            p.origin = (minx - (off.0 / p.f) as i32, miny - (off.1 / p.f) as i32);
            let boxes: Vec<ScreenBox> = p
                .screens
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let (sw, sh) = s.size();
                    ScreenBox {
                        label: format!("{}", i + 1).into(),
                        detail: format!("{}{}", s.name, if s.main { " (main)" } else { "" }).into(),
                        x: ((s.x - p.origin.0) as f64 * p.f) as f32,
                        y: ((s.y - p.origin.1) as f64 * p.f) as f32,
                        w: (sw as f64 * p.f).max(24.0) as f32,
                        h: (sh as f64 * p.f).max(16.0) as f32,
                        main: s.main,
                    }
                })
                .collect();
            w.set_screens(ModelRc::new(VecModel::from(boxes)));
            w.set_scales(ModelRc::new(VecModel::from(SCALES.iter().map(|s| SharedString::from(*s)).collect::<Vec<_>>())));
            let sel = p.selected.min(p.screens.len().saturating_sub(1));
            w.set_screen_selected(sel as i32);
            w.set_keep_seconds(p.trial.as_ref().map_or(0, |t| t.1));
            if let Some(s) = p.screens.get(sel) {
                let labels: Vec<SharedString> = s.modes.iter().enumerate().map(|(i, m)| mode_label(m, i == 0).into()).collect();
                let idx = s.mode.as_ref().and_then(|m| s.modes.iter().position(|o| o == m)).unwrap_or(0);
                w.set_modes(ModelRc::new(VecModel::from(labels)));
                w.set_screen_mode(idx as i32);
                let idx = if s.scale <= 0.0 { 0 } else { SCALES.iter().position(|v| v.trim_end_matches('%').parse::<f64>().ok() == Some((s.scale * 100.0).round())).unwrap_or(0) };
                w.set_screen_scale(idx as i32);
                w.set_screen_is_main(s.main);
                w.set_display_note(
                    format!(
                        "{} {}: {}×{}{}{}.",
                        sel + 1,
                        s.name,
                        s.px.0,
                        s.px.1,
                        if s.refresh.is_empty() { String::new() } else { format!(" at {} Hz", s.refresh) },
                        if s.scale <= 0.0 { format!(", scale {}% (chosen for it)", (s.auto_scale * 100.0).round()) } else { String::new() }
                    )
                    .into(),
                );
            } else {
                w.set_display_note("No screens were found (the desktop publishes them when it starts).".into());
            }
            w.set_display_changed(p.screens != p.loaded);
        });
    }

    pub fn init(w: &SettingsWindow) {
        let screens = read();
        P.with(|p| *p.borrow_mut() = Some(Page { loaded: screens.clone(), screens, selected: 0, trial: None, f: 1.0, origin: (0, 0) }));
        fill(w);
        let weak = w.as_weak();
        w.on_select_screen(move |i| {
            P.with(|p| if let Some(p) = p.borrow_mut().as_mut() { p.selected = i as usize });
            if let Some(w) = weak.upgrade() {
                fill(&w);
            }
        });
        let weak = w.as_weak();
        w.on_screen_dropped(move |i, x, y| {
            P.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut() {
                    let to = ((x as f64 / p.f) as i32 + p.origin.0, (y as f64 / p.f) as i32 + p.origin.1);
                    if (i as usize) < p.screens.len() && p.screens.len() > 1 {
                        snap(&mut p.screens, i as usize, to);
                    }
                }
            });
            if let Some(w) = weak.upgrade() {
                fill(&w);
            }
        });
        let weak = w.as_weak();
        w.on_set_screen_scale(move |c| {
            P.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut() {
                    let before = p.screens.clone();
                    if let Some(s) = p.screens.get_mut(p.selected) {
                        s.scale = SCALES.get(c as usize).and_then(|v| v.trim_end_matches('%').parse::<f64>().ok()).map_or(0.0, |v| v / 100.0);
                    }
                    tidy(&mut p.screens, &before);
                }
            });
            if let Some(w) = weak.upgrade() {
                fill(&w);
            }
        });
        let weak = w.as_weak();
        w.on_set_screen_mode(move |c| {
            P.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut() {
                    let before = p.screens.clone();
                    if let Some(s) = p.screens.get_mut(p.selected) {
                        if let Some(m) = s.modes.get(c as usize).cloned() {
                            s.px = (m.0, m.1);
                            s.refresh = m.2.clone();
                            s.mode = (c != 0).then_some(m);
                        }
                    }
                    tidy(&mut p.screens, &before);
                }
            });
            if let Some(w) = weak.upgrade() {
                fill(&w);
            }
        });
        let weak = w.as_weak();
        w.on_keep_display(move || {
            P.with(|p| if let Some(p) = p.borrow_mut().as_mut() { p.trial = None });
            TRIAL_TIMER.with(|t| t.stop());
            if let Some(w) = weak.upgrade() {
                fill(&w);
            }
        });
        let weak = w.as_weak();
        w.on_revert_display(move || {
            if let Some(w) = weak.upgrade() {
                put_back(&w);
            }
        });
        let weak = w.as_weak();
        w.on_make_main(move || {
            P.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut() {
                    let sel = p.selected;
                    for (i, s) in p.screens.iter_mut().enumerate() {
                        s.main = i == sel;
                    }
                }
            });
            if let Some(w) = weak.upgrade() {
                fill(&w);
            }
        });
        let weak = w.as_weak();
        w.on_display_undo(move || {
            P.with(|p| if let Some(p) = p.borrow_mut().as_mut() { p.screens = p.loaded.clone() });
            if let Some(w) = weak.upgrade() {
                fill(&w);
            }
        });
        let weak = w.as_weak();
        w.on_display_apply(move || {
            let result = P.with(|p| {
                let mut p = p.borrow_mut();
                let Some(p) = p.as_mut() else { return Ok(false) };
                save(&p.screens)?;
                // A new mode can leave a screen blank: it is put back unless
                // kept within 15 seconds, as on Windows.
                let new_mode = p.screens.iter().any(|s| p.loaded.iter().any(|l| l.name == s.name && l.mode != s.mode));
                if new_mode {
                    p.trial = Some((p.loaded.clone(), 15));
                }
                p.loaded = p.screens.clone();
                Ok::<bool, String>(new_mode)
            });
            if let Some(w) = weak.upgrade() {
                match result {
                    Err(e) => w.set_message(format!("The display settings couldn't be saved: {e}").into()),
                    Ok(true) => {
                        let weak = w.as_weak();
                        TRIAL_TIMER.with(|t| {
                            t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(1), move || {
                                let Some(w) = weak.upgrade() else { return };
                                let left = P.with(|p| p.borrow_mut().as_mut().and_then(|p| p.trial.as_mut().map(|t| { t.1 -= 1; t.1 })));
                                match left {
                                    Some(n) if n <= 0 => put_back(&w),
                                    Some(_) => fill(&w),
                                    None => TRIAL_TIMER.with(|t| t.stop()),
                                }
                            })
                        });
                    }
                    Ok(false) => {}
                }
                fill(&w);
            }
        });
    }

    thread_local! {
        static TRIAL_TIMER: slint::Timer = slint::Timer::default();
    }

    /// The layout from before a new mode, back (not kept in time, or Go back).
    fn put_back(w: &SettingsWindow) {
        TRIAL_TIMER.with(|t| t.stop());
        let result = P.with(|p| {
            let mut p = p.borrow_mut();
            let Some(p) = p.as_mut() else { return Ok(()) };
            let Some((before, _)) = p.trial.take() else { return Ok(()) };
            save(&before)?;
            p.screens = before.clone();
            p.loaded = before;
            Ok::<(), String>(())
        });
        if let Err(e) = result {
            w.set_message(format!("The display settings couldn't be put back: {e}").into());
        }
        fill(w);
    }

    /// Writes the layout to displays.ini, keeping what else is there.
    pub fn save(screens: &[Scr]) -> Result<(), String> {
        let path = displays_path();
        let mut text = std::fs::read_to_string(&path).unwrap_or_else(|_| "; Your screens (docs/hardware.md, Screens), written by Settings' Display page.\n".into());
        let set = |t: &str, sec: &str, k: &str, v: &str| transom_ini::edit::set(t, sec, k, v).map_err(|e| e.to_string());
        if let Some(m) = screens.iter().find(|s| s.main) {
            text = set(&text, "displays", "main", &m.name)?;
        }
        for s in screens {
            text = set(&text, &s.name, "position", &format!("{},{}", s.x, s.y))?;
            let scale = if s.scale <= 0.0 { "auto".to_string() } else { format!("{}%", (s.scale * 100.0).round()) };
            text = set(&text, &s.name, "scale", &scale)?;
            if !s.modes.is_empty() {
                let mode = s.mode.as_ref().map_or("preferred".to_string(), |m| format!("{}x{}@{}", m.0, m.1, m.2));
                text = set(&text, &s.name, "mode", &mode)?;
            }
        }
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("ini.new");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn scr(name: &str, x: i32, w: i32, main: bool) -> Scr {
            Scr { name: name.into(), px: (w, 1080), refresh: "60".into(), scale: 1.0, auto_scale: 1.0, x, y: 0, main, modes: Vec::new(), mode: None }
        }

        #[test]
        fn a_screen_dragged_left_goes_to_the_left() {
            // The laptop (main) at 0, the monitor extended to its right; the
            // monitor really stands on the left (the maintainer, 2026-11-24).
            let mut s = vec![scr("eDP-1", 0, 1920, true), scr("HDMI-A-1", 1920, 1920, false)];
            snap(&mut s, 1, (-1500, 100));
            // The monitor at 0, the laptop to its right; tops lined up.
            assert_eq!((s[1].x, s[1].y, s[0].x, s[0].y), (0, 0, 1920, 0));
        }

        #[test]
        fn a_screen_dropped_on_another_is_put_beside_it() {
            let mut s = vec![scr("A", 0, 1920, true), scr("B", 1920, 1280, false)];
            snap(&mut s, 1, (300, 0));
            let (b, a) = (&s[1], &s[0]);
            assert!(b.x + 1280 <= a.x || a.x + 1920 <= b.x || b.y + 1080 <= a.y || a.y + 1080 <= b.y, "{s:?}");
        }

        #[test]
        fn a_new_scale_keeps_the_side() {
            let mut s = vec![scr("A", 0, 1920, true), scr("B", 1920, 1920, false)];
            let before = s.clone();
            s[0].scale = 1.25;
            tidy(&mut s, &before);
            // A is 1536 wide now: B still touches its right edge.
            assert_eq!((s[0].x, s[1].x), (0, 1536));
        }
    }
}

/// Night light on the Display page (R15): yours alone, changed at once (the
/// compositor follows desktop.ini).
fn night_light_init(w: &SettingsWindow) {
    let d = transom_ui::desktop();
    w.set_night_mode(match d.night_light.as_str() {
        "on" => 1,
        "sunset" => 2,
        "hours" => 3,
        _ => 0,
    });
    w.set_night_strength(d.night_light_strength.min(100) as f32);
    w.set_night_from(d.night_light_from.into());
    w.set_night_to(d.night_light_to.into());
    let weak = w.as_weak();
    w.on_night_changed(move || {
        let Some(w) = weak.upgrade() else { return };
        let mode = ["off", "on", "sunset", "hours"][w.get_night_mode().clamp(0, 3) as usize];
        let _ = transom_ui::set_desktop("night_light", mode);
        let _ = transom_ui::set_desktop("night_light_strength", &(w.get_night_strength().round() as u32).to_string());
        // Hours as h:mm, written only when they read as times.
        let ok = |t: &str| t.split_once(':').is_some_and(|(h, m)| h.trim().parse::<u32>().is_ok_and(|h| h < 24) && m.trim().len() == 2 && m.trim().parse::<u32>().is_ok_and(|m| m < 60));
        let (from, to) = (w.get_night_from().to_string(), w.get_night_to().to_string());
        if ok(&from) {
            let _ = transom_ui::set_desktop("night_light_from", from.trim());
        }
        if ok(&to) {
            let _ = transom_ui::set_desktop("night_light_to", to.trim());
        }
    });
}
