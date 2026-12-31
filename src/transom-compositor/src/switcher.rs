//! Alt+Tab and Windows+Tab (task view).
//!
//! Alt+Tab lists the windows most recent first (the stacking order, then
//! minimised ones) and starts on the one before the current; Tab moves on,
//! Shift+Tab back, letting go of Alt switches. Windows+Tab shows every
//! window in a grid to click. The cards are a Slint component; each
//! window's live picture is drawn into its card by the renderer
//! (render.rs, `thumbnails`).

use slint::platform::WindowEvent;
use slint::{ModelRc, VecModel};
use smithay::utils::{IsAlive, Logical, Rectangle, SERIAL_COUNTER};

use crate::shell::WindowElement;
use crate::state::{AnvilState, Backend};
use crate::ui::{self, Card, Switcher as SwitcherUi};

pub struct Switcher {
    pub ui: ui::Ui<SwitcherUi>,
    pub windows: Vec<WindowElement>,
    /// Where each window's picture goes (screen coordinates).
    pub thumbs: Vec<Rectangle<i32, Logical>>,
    pub selected: usize,
    pub task_view: bool,
}

impl std::fmt::Debug for Switcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Switcher").field("windows", &self.windows.len()).finish()
    }
}

thread_local! {
    static PICKED: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

impl<B: Backend + 'static> AnvilState<B> {
    /// The windows, most recently used first.
    fn recent_windows(&self) -> Vec<WindowElement> {
        let mut v: Vec<WindowElement> = self.space.elements().rev().filter(|w| self.window_order.contains(w) && w.alive()).cloned().collect();
        v.extend(self.minimized.iter().rev().cloned());
        v
    }

    pub fn open_switcher(&mut self, task_view: bool, back: bool) {
        if let Some(s) = &mut self.switcher {
            // Already open: Tab steps on.
            let n = s.windows.len().max(1);
            s.selected = if back { (s.selected + n - 1) % n } else { (s.selected + 1) % n };
            s.ui.component.set_selected(s.selected as i32);
            self.redraw();
            return;
        }
        let windows = self.recent_windows();
        if windows.is_empty() || (!task_view && windows.len() < 2 && windows.iter().all(|w| !w.is_minimized())) {
            return;
        }
        let Some(ui) = ui::Ui::new(SwitcherUi::new).map(ui::Ui::accessible) else { return };
        let (sw, sh) = self.space.outputs().next().and_then(|o| self.space.output_geometry(o)).map_or((1280, 800), |g| (g.size.w, g.size.h));
        ui.set_size(sw as u32, sh as u32);
        let n = windows.len() as i32;
        // Card size and columns: one row for Alt+Tab, a grid for task view.
        let (cw, ch, cols) = if task_view {
            let cols = (n as f64).sqrt().ceil().max(1.0) as i32;
            let cw = ((sw - 80) / cols - 24).clamp(160, 360);
            (cw, cw * 3 / 4 + 30, cols)
        } else {
            let cols = n.min(((sw - 80) / 236).max(1));
            (220, 190, cols)
        };
        let rows = (n + cols - 1) / cols;
        let gap = 16;
        let total_w = cols * cw + (cols - 1) * gap;
        let total_h = rows * ch + (rows - 1) * gap;
        let (x0, y0) = ((sw - total_w) / 2, (sh - total_h) / 2);
        let mut cards = Vec::new();
        let mut thumbs = Vec::new();
        for (i, w) in windows.iter().enumerate() {
            let (c, r) = (i as i32 % cols, i as i32 / cols);
            let (x, y) = (x0 + c * (cw + gap), y0 + r * (ch + gap));
            cards.push(Card { title: w.title().into(), x: x as f32, y: y as f32, w: cw as f32, h: ch as f32 });
            thumbs.push(Rectangle::new((x + 8, y + 30).into(), (cw - 16, ch - 38).into()));
        }
        let c = &ui.component;
        c.set_cards(ModelRc::new(VecModel::from(cards)));
        c.set_task_view(task_view);
        c.set_panel_x((x0 - 16) as f32);
        c.set_panel_y((y0 - 16) as f32);
        c.set_panel_w((total_w + 32) as f32);
        c.set_panel_h((total_h + 32) as f32);
        let selected = if task_view { 0 } else if back { windows.len() - 1 } else { 1.min(windows.len() - 1) };
        c.set_selected(selected as i32);
        c.on_chosen(|i| PICKED.with(|p| p.set(Some(i))));
        c.on_dismissed(|| PICKED.with(|p| p.set(Some(-1))));
        self.switcher = Some(Switcher { ui, windows, thumbs, selected, task_view });
        if let Some(k) = self.seat.get_keyboard() {
            k.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        self.redraw_again_soon();
    }

    /// Closes the switcher, bringing `pick` forward (or the selected one).
    pub fn close_switcher(&mut self, commit: bool) {
        let Some(s) = self.switcher.take() else { return };
        self.redraw();
        if commit {
            if let Some(w) = s.windows.get(s.selected) {
                let w = w.clone();
                self.focus_window(&w);
                return;
            }
        }
        self.focus_top(SERIAL_COUNTER.next_serial());
    }

    pub fn switcher_event(&mut self, ev: WindowEvent) {
        if let Some(s) = &self.switcher {
            s.ui.dispatch(ev);
        }
        if let Some(i) = PICKED.with(|p| p.take()) {
            if i < 0 {
                self.close_switcher(false);
            } else if let Some(s) = &mut self.switcher {
                s.selected = i as usize;
                self.close_switcher(true);
            }
        }
        self.redraw();
    }

    /// Arrow keys in the switcher.
    pub fn switcher_step(&mut self, delta: i32) {
        if let Some(s) = &mut self.switcher {
            let n = s.windows.len() as i32;
            s.selected = ((s.selected as i32 + delta).rem_euclid(n.max(1))) as usize;
            s.ui.component.set_selected(s.selected as i32);
        }
        self.redraw();
    }
}
