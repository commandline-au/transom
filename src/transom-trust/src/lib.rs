//! transom-trust: the first-run check of Windows programs (docs/security.md):
//! who signed a program (Authenticode, checked on this computer against the
//! code-signing roots Transom ships), and whether its SHA-256 is on the
//! known-bad list downloaded to this computer. Nothing about the program or
//! the person is sent anywhere.

pub mod authenticode;
pub mod der;
pub mod lists;
pub mod msi;
pub mod pe;
#[cfg(any(test, feature = "sign"))]
pub mod sign;
pub mod store;
pub mod time;
pub mod x509;

pub use authenticode::{Signature, Signed};
use std::path::Path;

/// Everything the first-run check found about one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub sha256: [u8; 32],
    /// On the known-bad list.
    pub known_bad: bool,
    /// Listed, but an administrator allowed it.
    pub allowed: bool,
    pub signature: Signature,
}

impl Check {
    pub fn sha256_hex(&self) -> String {
        x509::hex(&self.sha256)
    }

    /// One line for people: "signed by X", "unsigned", "its signature
    /// doesn't check out: ...", "on the known-bad list".
    pub fn describe(&self) -> String {
        if self.known_bad && !self.allowed {
            return "on the list of known harmful programs".into();
        }
        match &self.signature {
            Signature::Valid(s) => match s.timestamp {
                Some(t) => format!("signed by {} (certificate from {}; signed {})", s.publisher, s.issuer, time::show(t)),
                None => format!("signed by {} (certificate from {})", s.publisher, s.issuer),
            },
            Signature::Unsigned => "unsigned: it doesn't say who made it".into(),
            Signature::Invalid(why) => format!("its signature doesn't check out: {why}"),
        }
    }
}

/// Checks a program: its hash against the known-bad list in `lists`
/// (with `allowed` overrides) and its signature against `store`.
pub fn check_program(path: &Path, store: &store::Store, lists: &Path, allowed: &Path) -> Result<Check, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sha256 = pe::sha256(&mut f).map_err(|e| format!("{}: {e}", path.display()))?;
    let known_bad = lists::listed(&lists::hashes_path(lists), &sha256);
    let allowed = known_bad && lists::allowed(allowed, &sha256);
    let signature = authenticode::check_file(path, store, time::now());
    Ok(Check { sha256, known_bad, allowed, signature })
}

/// How a program is run after the check (docs/security.md, "Trial mode").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// With its usual permissions.
    Normal,
    /// Only its own folder.
    Trial,
    /// Not run: on the known-bad list.
    Refused,
}

/// The policy's settings (`[security]` in system.ini).
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// `signed_programs = listed`: only listed publishers run normally.
    pub listed_only: bool,
    /// Publishers' names (the certificate's common name or organisation,
    /// any case); fingerprints go to the store as pinned certificates.
    pub publishers: Vec<String>,
}

impl Policy {
    /// Whether a valid signature's publisher is on the list.
    pub fn lists(&self, s: &Signed) -> bool {
        matches!(s.anchor, store::Anchor::Pinned(_))
            || self.publishers.iter().any(|p| p.eq_ignore_ascii_case(&s.publisher) || s.organisation.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(p)))
    }

    pub fn mode(&self, c: &Check) -> Mode {
        if c.known_bad && !c.allowed {
            return Mode::Refused;
        }
        match &c.signature {
            Signature::Valid(s) if !self.listed_only || self.lists(s) => Mode::Normal,
            _ => Mode::Trial,
        }
    }
}

#[cfg(test)]
mod tests;
