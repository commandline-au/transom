//! The secure prompt's compositor side (authd's side: transom-authd/src/
//! secure.rs). At the start of a desktop session the compositor registers
//! with authd; when a program in the session asks for a system change,
//! authd asks here. The prompt dims the screen, takes all input (as the
//! sign-in and lock screens do, see screens.rs) and is drawn over every
//! window, so no program can cover it, fake it or read what is typed.

use std::io::Read;
use std::os::unix::net::UnixStream;

use slint::platform::WindowEvent;
use smithay::reexports::calloop::{generic::Generic, Interest, Mode, PostAction};
use smithay::utils::SERIAL_COUNTER;
use transom_config::proto;

use crate::state::{AnvilState, Backend};
use crate::ui::{self, PromptScreen};

#[derive(Debug)]
pub struct Ask {
    n: String,
    kind: String,
    what: String,
    user: String,
    program: String,
    /// The prompt's heading, when authd gives one ("Confirm it's you" for
    /// the vault); otherwise "Do you want to allow this change?".
    question: Option<String>,
}

pub struct Prompt {
    pub ui: ui::Ui<PromptScreen>,
    n: String,
}

impl std::fmt::Debug for Prompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prompt").field("n", &self.n).finish()
    }
}

thread_local! {
    static ACTION: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

impl<B: Backend + 'static> AnvilState<B> {
    /// Registers with authd as this session's secure prompt.
    pub fn register_prompt(&mut self) {
        let Ok(conn) = UnixStream::connect(proto::SOCKET) else {
            tracing::warn!("authd isn't running: system changes from the desktop will ask in a terminal");
            return;
        };
        if proto::send(&conn, &["prompt-register"]).is_err() {
            return;
        }
        let Ok(writer) = conn.try_clone() else { return };
        self.prompt_conn = Some(writer);
        let mut pending = String::new();
        let _ = self.handle.insert_source(Generic::new(conn, Interest::READ, Mode::Level), move |_, c, data| {
            let mut buf = [0u8; 4096];
            let n = match unsafe { c.get_mut() }.read(&mut buf) {
                Ok(0) | Err(_) => {
                    tracing::warn!("authd closed the secure prompt's connection");
                    data.prompt_conn = None;
                    return Ok(PostAction::Remove);
                }
                Ok(n) => n,
            };
            pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = pending.find('\n') {
                let line: String = pending.drain(..=i).collect();
                let f: Vec<String> = line.trim_end_matches('\n').split('\t').map(proto::decode).collect();
                data.prompt_message(f);
            }
            Ok(PostAction::Continue)
        });
    }

    fn prompt_message(&mut self, f: Vec<String>) {
        tracing::info!(message = f.first().map(String::as_str).unwrap_or(""), fields = f.len(), "from authd");
        match f.first().map(String::as_str) {
            Some("ok") => tracing::info!("registered as the secure prompt"),
            Some("error") => tracing::warn!("authd refused the secure prompt: {}", f.get(1).map_or("", String::as_str)),
            Some("ask") if f.len() >= 6 => {
                self.prompt_queue.push(Ask { n: f[1].clone(), kind: f[2].clone(), what: f[3].clone(), user: f[4].clone(), program: f[5].clone(), question: f.get(6).filter(|q| !q.is_empty()).cloned() });
                self.next_prompt();
            }
            Some("refused") if f.len() >= 3 => {
                if let Some(p) = self.prompt.as_ref().filter(|p| p.n == f[1]) {
                    let c = &p.ui.component;
                    c.set_busy(false);
                    c.set_password("".into());
                    c.set_message(f[2].clone().into());
                    self.redraw();
                }
            }
            Some("done") if f.len() >= 2 => {
                self.prompt_queue.retain(|a| a.n != f[1]);
                if self.prompt.as_ref().is_some_and(|p| p.n == f[1]) {
                    self.prompt = None;
                    self.focus_top(SERIAL_COUNTER.next_serial());
                    self.redraw();
                }
                self.next_prompt();
            }
            _ => {}
        }
    }

    /// Shows the next waiting prompt (after the lock screen, if it is up).
    pub fn next_prompt(&mut self) {
        if self.prompt.is_some() || self.screen.is_some() || self.prompt_queue.is_empty() {
            return;
        }
        let a = self.prompt_queue.remove(0);
        tracing::info!(request = a.n, kind = a.kind, "showing the secure prompt");
        let Some(u) = ui::Ui::new(PromptScreen::new).map(ui::Ui::accessible) else {
            tracing::warn!("the secure prompt couldn't be made");
            return;
        };
        let c = &u.component;
        c.set_kind(a.kind.into());
        c.set_what(a.what.into());
        c.set_question(a.question.unwrap_or_else(|| "Do you want to allow this change?".into()).into());
        c.set_user(a.user.into());
        c.set_program(a.program.into());
        c.set_dark(ui::settings::dark());
        c.on_approve(|| ACTION.with(|x| x.set(1)));
        c.on_refuse(|| ACTION.with(|x| x.set(2)));
        if let Some(g) = self.space.outputs().next().and_then(|o| self.space.output_geometry(o)) {
            u.set_size(g.size.w as u32, g.size.h as u32);
        }
        c.invoke_take_keys();
        self.prompt = Some(Prompt { ui: u, n: a.n });
        if let Some(k) = self.seat.get_keyboard() {
            k.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        self.redraw_again_soon();
    }

    pub fn prompt_event(&mut self, ev: WindowEvent) {
        if let Some(p) = &self.prompt {
            p.ui.dispatch(ev);
        }
        let action = ACTION.with(|x| x.replace(0));
        if action == 0 {
            return;
        }
        let (Some(p), Some(conn)) = (&self.prompt, &self.prompt_conn) else { return };
        let c = &p.ui.component;
        if action == 1 {
            c.set_busy(true);
            c.set_message("".into());
            // Your own password ("self"): the name is the one asked for (the
            // name box isn't shown; sending it empty refused every
            // password, found on the Dell M4700's first installed desktop).
            let name = if c.get_kind() == "self" { c.get_user() } else { c.get_admin_name() };
            let _ = proto::send(conn, &["answer", &p.n, "approve", &name, &c.get_password()]);
        } else {
            let _ = proto::send(conn, &["answer", &p.n, "cancel"]);
        }
    }
}
