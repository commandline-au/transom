//! `transom-pick`: Transom's Open and Save as dialog for other programs (a
//! browser's file upload or save, say). It prints the chosen path and exits
//! 0, or exits 1 when cancelled. `folder` chooses a folder (a Flatpak app's
//! "choose another location", Steam's library on D:, say).
//!
//! ```text
//! transom-pick open|save|folder [--name FILE] [--start FOLDER] [--filter "LABEL|ext,ext"]...
//! ```
//!
//! Without a filter every file is shown; "All files" is always offered
//! after the ones given.
//!
//! `transom-pick ask` is the portals' access question (transom-portal's
//! org.freedesktop.impl.portal.Access): it exits 0 when the person grants,
//! 1 when they deny or close it.
//!
//! ```text
//! transom-pick ask --title TEXT [--subtitle TEXT] [--body TEXT] [--grant LABEL] [--deny LABEL] [--enter-grants]
//! ```
//!
//! `--enter-grants`: Enter answers with the grant button (the compositor's
//! accessibility shortcuts ask this way; Esc is always the deny button).

use crate::filedialog::{self, Filter, Options};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

const USAGE: &str = "usage: transom-pick open|save|folder [--name FILE] [--start FOLDER] [--filter \"LABEL|ext,ext\"]...";

pub fn run(args: Vec<String>) -> Result<(), String> {
    if args.first().map(String::as_str) == Some("ask") {
        return ask(&args[1..]);
    }
    let mut it = args.into_iter();
    let (saving, folder) = match it.next().as_deref() {
        Some("open") => (false, false),
        Some("save") => (true, false),
        Some("folder") => (false, true),
        _ => return Err(USAGE.into()),
    };
    let mut opts = Options { saving, start: None, file_name: String::new(), filters: Vec::new(), folder };
    while let Some(a) = it.next() {
        let value = it.next().ok_or(USAGE)?;
        match a.as_str() {
            "--name" => opts.file_name = value,
            "--start" => opts.start = Some(PathBuf::from(value)),
            "--filter" => {
                // The dialog keeps its filters for the life of the program,
                // which ends with it.
                let (label, exts) = value.split_once('|').unwrap_or((value.as_str(), ""));
                let exts: Vec<&'static str> = exts.split(',').map(|e| e.trim().trim_start_matches('.')).filter(|e| !e.is_empty()).map(|e| &*Box::leak(e.to_string().into_boxed_str())).collect();
                if !exts.is_empty() {
                    opts.filters.push(Filter { label: Box::leak(label.to_string().into_boxed_str()), exts: Box::leak(exts.into_boxed_slice()) });
                }
            }
            _ => return Err(USAGE.into()),
        }
    }
    opts.filters.push(Filter { label: "All files (*.*)", exts: &[] });
    let chosen = Rc::new(Cell::new(false));
    filedialog::show(opts, {
        let chosen = chosen.clone();
        move |path| {
            if let Some(p) = path {
                println!("{}", p.display());
                chosen.set(true);
            }
            transom_ui::quit();
        }
    })?;
    slint::run_event_loop().map_err(|e| e.to_string())?;
    if !chosen.get() {
        std::process::exit(1);
    }
    Ok(())
}

/// The access question: exits 0 if granted, 1 otherwise.
fn ask(args: &[String]) -> Result<(), String> {
    use slint::ComponentHandle;
    let get = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
    let title = get("--title");
    if title.is_empty() {
        return Err("usage: transom-pick ask --title TEXT [--subtitle TEXT] [--body TEXT] [--grant LABEL] [--deny LABEL]".into());
    }
    let w = crate::AccessWindow::new().map_err(|e| e.to_string())?;
    w.set_heading(title.into());
    w.set_subtitle(get("--subtitle").into());
    w.set_body(get("--body").into());
    let grant = get("--grant");
    if !grant.is_empty() {
        w.set_grant_label(grant.into());
    }
    let deny = get("--deny");
    if !deny.is_empty() {
        w.set_deny_label(deny.into());
    }
    w.set_enter_grants(args.iter().any(|a| a == "--enter-grants"));
    let granted = Rc::new(Cell::new(false));
    w.on_grant({
        let granted = granted.clone();
        move || {
            granted.set(true);
            transom_ui::quit();
        }
    });
    w.on_deny(transom_ui::quit);
    w.window().on_close_requested(|| {
        transom_ui::quit();
        slint::CloseRequestResponse::HideWindow
    });
    w.show().map_err(|e| e.to_string())?;
    slint::run_event_loop().map_err(|e| e.to_string())?;
    if !granted.get() {
        std::process::exit(1);
    }
    Ok(())
}
