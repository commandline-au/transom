//! The screen-sharing picker (docs/screen-sharing.md, "A trusted picker").
//!
//! Drawn by the compositor over a dimmed screen, like the secure prompt:
//! no app can draw over it, read it or click it, and only the person's
//! choice makes a grant. Screens come first (each card shows the screen's
//! windows, live), then the windows on screen, most recently used first
//! (each card the window, live, drawn as Alt+Tab draws them). Minimised
//! windows aren't offered: they aren't drawn, so they would share nothing.
//!
//! One picker shows at a time; requests wait their turn. The lock screen
//! or the secure prompt cancels it.

use slint::platform::WindowEvent;
use slint::{ModelRc, VecModel};
use smithay::desktop::space::SpaceElement;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{IsAlive, Logical, Rectangle, SERIAL_COUNTER};

use super::geometry::{self, Rect};
use super::{PendingPick, Target, KIND_SCREEN, KIND_WINDOW, PURPOSE_SCREENCAST};
use crate::shell::WindowElement;
use crate::state::{AnvilState, Backend};
use crate::ui::{self, ShareCard, SharePicker};

pub struct Picker {
    pub ui: ui::Ui<SharePicker>,
    pub pending: PendingPick,
    /// One per card: what it shares and its name.
    pub targets: Vec<(Target, String)>,
    /// The live pictures: each window and where it is drawn (screen
    /// coordinates), as the switcher's.
    pub thumbs: Vec<(WindowElement, Rectangle<i32, Logical>)>,
}

impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picker").field("cards", &self.targets.len()).finish()
    }
}

thread_local! {
    static CHOSEN: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

/// The heading: "<app> wants to share your screen".
pub fn heading(app: &str) -> String {
    let who = if app.trim().is_empty() { "An app" } else { app.trim() };
    format!("{who} wants to share your screen")
}

/// The line under the heading: what may be chosen (an app may ask for
/// screens only, as Chromium does for a whole-screen share), and the sign.
pub fn detail(kinds: u32) -> String {
    let what = match (kinds & KIND_SCREEN != 0, kinds & KIND_WINDOW != 0) {
        (true, false) => "Choose a screen.",
        (false, true) => "Choose a window.",
        _ => "Choose a screen or a window.",
    };
    format!("{what} While it is shared, a border shows round it and the taskbar has a Stop button.")
}

/// A screen's name on the picker and the taskbar's sign: "Screen 2 (DELL
/// U2415)", by the model its EDID gives, or by its connector ("Screen 1
/// (eDP-1)") when it gives none. (It was smithay's description, "Dell Inc.
/// - DELL U2415 - DP-1", too long for a card or the sign, and "Unknown -
/// Virtual-1 - Virtual-1" in a VM.)
pub fn screen_label(n: usize, model: &str, connector: &str) -> String {
    let m = model.trim();
    let what = if m.is_empty() || m.eq_ignore_ascii_case("unknown") || m == connector { connector } else { m };
    format!("Screen {n} ({what})")
}

fn rect_of(r: Rect) -> Rectangle<i32, Logical> {
    Rectangle::new((r.x, r.y).into(), (r.w, r.h).into())
}

impl<B: Backend + 'static> AnvilState<B> {
    /// Shows the next waiting question, if nothing else is in the way.
    pub fn next_pick(&mut self) {
        if self.capture.picker.is_some() || self.capture.snip.is_some() || self.capture.freeze.is_some() || self.capture.countdown.is_some() || self.prompt.is_some() || self.screen.is_some() {
            return;
        }
        while !self.capture.picks.is_empty() {
            let p = self.capture.picks.remove(0);
            if !p.resource.is_alive() {
                continue;
            }
            if p.purpose != PURPOSE_SCREENCAST {
                self.start_portal_snip(p.resource, p.client, p.app, p.purpose, p.kinds);
                return;
            }
            self.open_picker(p);
            return;
        }
    }

    fn open_picker(&mut self, p: PendingPick) {
        if self.remote {
            p.resource.cancelled();
            return;
        }
        let Some(out) = self.space.outputs().next().cloned() else {
            p.resource.cancelled();
            return;
        };
        let Some(og) = self.space.output_geometry(&out) else {
            p.resource.cancelled();
            return;
        };
        let Some(u) = ui::Ui::new(SharePicker::new).map(ui::Ui::accessible) else {
            p.resource.cancelled();
            return;
        };
        let kinds = if p.kinds & (KIND_SCREEN | KIND_WINDOW) == 0 { KIND_SCREEN | KIND_WINDOW } else { p.kinds };
        let mut targets: Vec<(Target, String)> = Vec::new();
        if kinds & KIND_SCREEN != 0 {
            for (i, o) in self.space.outputs().enumerate() {
                let name = screen_label(i + 1, &o.physical_properties().model, &o.name());
                targets.push((Target::Output(o.clone()), name));
            }
        }
        let n_screens = targets.len();
        if kinds & KIND_WINDOW != 0 {
            let wins: Vec<WindowElement> = self.space.elements().rev().filter(|w| self.window_order.contains(w) && w.alive() && !w.is_minimized()).cloned().take(16).collect();
            for w in wins {
                let t = w.title();
                let name = if t.is_empty() { w.app_id() } else { t };
                targets.push((Target::Window(w), name));
            }
        }
        if targets.is_empty() {
            p.resource.cancelled();
            return;
        }
        let layout = geometry::picker_layout(og.size.w, og.size.h, n_screens, targets.len() - n_screens);
        // Card rectangles are on the first screen; the switcher's
        // thumbnails are in desktop coordinates.
        let to_desktop = |r: Rect| Rect::new(r.x + og.loc.x, r.y + og.loc.y, r.w, r.h);
        let mut cards = Vec::new();
        let mut thumbs = Vec::new();
        for (i, (t, name)) in targets.iter().enumerate() {
            let c = layout.cards[i];
            cards.push(ShareCard { title: name.clone().into(), x: c.x as f32, y: c.y as f32, w: c.w as f32, h: c.h as f32 });
            let pic = to_desktop(Rect::new(c.x + 6, c.y + 6, c.w - 12, c.h - geometry::CARD_TITLE - 8));
            match t {
                Target::Output(o) => {
                    let Some(sg) = self.space.output_geometry(o) else { continue };
                    let screen = Rect::new(sg.loc.x, sg.loc.y, sg.size.w, sg.size.h);
                    // Bottom to top, so the top window is drawn last.
                    for w in self.space.elements().filter(|w| self.window_order.contains(w) && !w.is_minimized()) {
                        let Some(loc) = self.space.element_location(w) else { continue };
                        let g = w.geometry();
                        if let Some(r) = geometry::place_in_card(pic, screen, Rect::new(loc.x + g.loc.x, loc.y + g.loc.y, g.size.w, g.size.h)) {
                            thumbs.push((w.clone(), rect_of(r)));
                        }
                    }
                }
                Target::Window(w) => thumbs.push((w.clone(), rect_of(pic))),
                Target::Picture(_) => {}
            }
        }
        // The switcher draws the first thumbnail on top: reverse, so a
        // screen card's top window ends up over the others.
        thumbs.reverse();
        u.set_size(og.size.w as u32, og.size.h as u32);
        let c = &u.component;
        c.set_heading(heading(&p.app).into());
        c.set_detail(detail(kinds).into());
        c.set_cards(ModelRc::new(VecModel::from(cards)));
        c.set_panel_x(layout.panel.x as f32);
        c.set_panel_y(layout.panel.y as f32);
        c.set_panel_w(layout.panel.w as f32);
        c.set_panel_h(layout.panel.h as f32);
        c.set_screens_label_y(layout.screens_label.map_or(-1.0, |y| y as f32));
        c.set_windows_label_y(layout.windows_label.map_or(-1.0, |y| y as f32));
        c.set_dark(ui::settings::dark());
        c.on_share(|i| CHOSEN.with(|x| x.set(Some(i))));
        c.on_cancel(|| CHOSEN.with(|x| x.set(Some(-1))));
        c.invoke_take_keys();
        tracing::info!(app = p.app, cards = targets.len(), "showing the sharing picker");
        self.capture.picker = Some(Picker { ui: u, pending: p, targets, thumbs });
        if let Some(k) = self.seat.get_keyboard() {
            k.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        self.arm_capture_view();
        self.redraw_again_soon();
    }

    pub fn picker_event(&mut self, ev: WindowEvent) {
        if let Some(p) = &self.capture.picker {
            p.ui.dispatch(ev);
        }
        let Some(i) = CHOSEN.with(|x| x.take()) else { return };
        let Some(p) = self.capture.picker.take() else { return };
        self.focus_top(SERIAL_COUNTER.next_serial());
        self.redraw();
        let pick = &p.pending.resource;
        match p.targets.get(i.max(0) as usize).filter(|_| i >= 0) {
            Some((t, name)) => {
                let (kind, r) = match t {
                    Target::Output(o) => (KIND_SCREEN, self.space.output_geometry(o)),
                    Target::Window(w) => (KIND_WINDOW, self.space.element_location(w).map(|l| Rectangle::new(l, w.geometry().size))),
                    Target::Picture(_) => (0, None),
                };
                let r = r.unwrap_or_default();
                let token = self.capture.grant(p.pending.client.clone(), PURPOSE_SCREENCAST, t.clone(), &p.pending.app, name);
                tracing::info!(app = p.pending.app, what = name, "the person chose what to share");
                pick.source(token, kind, name.clone(), r.loc.x, r.loc.y, r.size.w, r.size.h);
                pick.done();
            }
            None => pick.cancelled(),
        }
        drop(p);
        self.next_pick();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn headings() {
        assert_eq!(super::heading("Jalousie"), "Jalousie wants to share your screen");
        assert_eq!(super::heading("  "), "An app wants to share your screen");
        assert!(super::detail(super::KIND_SCREEN).starts_with("Choose a screen. "));
        assert!(super::detail(super::KIND_WINDOW).starts_with("Choose a window. "));
        assert!(super::detail(super::KIND_SCREEN | super::KIND_WINDOW).starts_with("Choose a screen or a window. "));
    }

    #[test]
    fn screen_labels() {
        assert_eq!(super::screen_label(2, "DELL U2415", "DP-1"), "Screen 2 (DELL U2415)");
        assert_eq!(super::screen_label(1, "", "eDP-1"), "Screen 1 (eDP-1)");
        assert_eq!(super::screen_label(1, "Unknown", "eDP-1"), "Screen 1 (eDP-1)");
        // A VM's screens have their connector as the model.
        assert_eq!(super::screen_label(2, "Virtual-1", "Virtual-1"), "Screen 2 (Virtual-1)");
    }
}
