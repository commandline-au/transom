//! Claiming an appliance at its first start (docs/accounts.md, Systems made
//! to be copied). With `[setup] by = web`, the console shows the product's
//! page and a setup code; the page hands the code back with the password
//! chosen for the administrator, through the appliance's management service
//! (the account `manage`), so nobody else on the network can claim a new
//! appliance first.
//!
//! The code is made when authd starts and kept only in its memory: a restart
//! makes a new one, and it is never written to a file or a log. Wrong codes
//! count towards one limit, five a minute, as wrong passwords do.

use crate::{load_accounts, log, proto};
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::sync::OnceLock;

/// No I, O, 0 or 1: nothing to mistake when copying it from a screen. 32
/// letters, so a byte's low five bits pick one evenly; eight of them are 40
/// bits, against five tries a minute.
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const LIMIT: &str = "setup-code";

fn code() -> Result<&'static str, String> {
    static CODE: OnceLock<String> = OnceLock::new();
    if let Some(c) = CODE.get() {
        return Ok(c);
    }
    let mut b = [0u8; 8];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| format!("/dev/urandom: {e}"))?;
    let c: String = b.iter().map(|x| LETTERS[(x & 31) as usize] as char).collect();
    Ok(CODE.get_or_init(|| format!("{}-{}", &c[..4], &c[4..])))
}

/// The letters typed, whatever case and separators.
fn normalise(c: &str) -> String {
    c.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

fn matches(typed: &str) -> bool {
    let want = code().map(normalise).unwrap_or_default();
    let got = normalise(typed);
    // The same time whichever letter differs.
    !want.is_empty() && got.len() == want.len() && got.bytes().zip(want.bytes()).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
}

/// Whether this system waits to be claimed from the product's page.
fn waiting() -> Result<bool, String> {
    Ok(transom_config::setup().web && crate::recovery::first_start_name()?.is_some())
}

/// `setup-code`, from transom-login: the code to show, "" when none is
/// waiting (claimed already, or claimed at the console).
pub fn console(uid: u32) -> Result<String, String> {
    if uid != 0 {
        return Err("only the console may show the setup code".into());
    }
    if waiting()? { code().map(str::to_string) } else { Ok(String::new()) }
}

/// Text from the caller, for the log: one line, not too long.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(100).collect()
}

/// `manage OPERATION APP PERSON VALUES...`, from the management service
/// alone: APP is the product whose page asked (the service knows it by its
/// account), PERSON who asked there, in the product's words. The list of
/// what may be asked is here: anything not on it is refused.
pub fn manage(conn: &UnixStream, uid: u32, msg: &[String]) -> Result<(), String> {
    let reply = |r: Result<String, String>| match r {
        Ok(m) => proto::send(conn, &["ok", &m]),
        Err(e) => proto::send(conn, &["error", &e]),
    }
    .map_err(|e| e.to_string());
    let service = load_accounts().ok().and_then(|a| a.find("manage").map(|m| m.uid));
    if service != Some(uid) || msg.len() < 4 {
        log(&format!("manage request refused: asked by uid {uid}, not the management service"));
        return reply(Err("only the management service may ask this".into()));
    }
    let (op, app, person, values) = (msg[1].as_str(), clean(&msg[2]), clean(&msg[3]), &msg[4..]);
    let who = format!("{person} on {app}'s page");
    match (op, values.len()) {
        ("setup-status", 0) => reply(waiting().map(|w| if w { "new" } else { "done" }.to_string())),
        ("setup-check", 1) => reply(check(&values[0], &who).map(|()| String::new())),
        ("setup-finish", 2) => {
            let r = check(&values[0], &who).and_then(|()| crate::recovery::choose_first(&values[1], &format!("by {who}, with the setup code")));
            reply(r)
        }
        _ => {
            log(&format!("manage request refused: '{}' with {} values, from {who}: not on the list", clean(op), values.len()));
            reply(Err(format!("'{}' isn't something the management service may ask", clean(op))))
        }
    }
}

/// The setup code, as the page gave it: right, and still waiting.
fn check(typed: &str, who: &str) -> Result<(), String> {
    let _attempt = crate::Attempt::begin(LIMIT);
    if !waiting()? {
        return Err("This appliance has been set up already.".into());
    }
    if crate::too_many(LIMIT) {
        log(&format!("setup code from {who}: refused: too many wrong codes in the last minute"));
        return Err("Too many wrong setup codes. Wait a minute and try again.".into());
    }
    if !matches(typed) {
        log(&format!("setup code from {who}: refused: wrong code"));
        crate::failed(LIMIT);
        return Err("That setup code isn't right. It is on the appliance's console.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_typed_loosely_and_checked_whole() {
        let c = code().unwrap().to_string();
        assert_eq!(c.len(), 9);
        assert!(c.chars().all(|x| x == '-' || LETTERS.contains(&(x as u8))));
        assert!(matches(&c));
        assert!(matches(&c.to_lowercase().replace('-', " ")));
        assert!(!matches(&c[..8]));
        assert!(!matches(""));
        let mut wrong = normalise(&c);
        let last = wrong.pop().unwrap();
        wrong.push(if last == 'A' { 'B' } else { 'A' });
        assert!(!matches(&wrong));
    }
}
