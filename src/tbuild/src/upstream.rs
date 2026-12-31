//! Tracking Arch Linux: compare each recipe's followed Arch release with the
//! build snapshot and with Arch today, list the Arch security tracker's
//! advisories for it, and show the Arch PKGBUILD we follow.

use crate::recipe::{self, Recipe};
use crate::util::{output, Paths, R};
use std::cmp::Ordering;
use std::process::Command;

/// "epoch:pkgver-pkgrel" for an Arch package in the build container's snapshot.
fn snapshot_version(arch: &str) -> Option<String> {
    let text = output(Command::new("pacman").args(["-Si", arch])).ok()?;
    text.lines().find_map(|l| l.strip_prefix("Version").map(|v| v.trim_start_matches([' ', ':']).trim().to_string()))
}

/// The same for Arch's live repositories, from archlinux.org.
fn live_version(arch: &str) -> Option<String> {
    let url = format!("https://archlinux.org/packages/search/json/?name={arch}");
    let text = output(Command::new("curl").args(["-fsS", "--max-time", "30", &url])).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let p = json["results"].as_array()?.iter().find(|p| p["pkgname"] == arch)?;
    let epoch = p["epoch"].as_u64().unwrap_or(0);
    let v = format!("{}-{}", p["pkgver"].as_str()?, p["pkgrel"].as_str()?);
    Some(if epoch > 0 { format!("{epoch}:{v}") } else { v })
}

pub fn report(paths: &Paths, names: &[String]) -> R<()> {
    let names = if names.is_empty() { recipe::all_names(paths)? } else { names.to_vec() };
    let tracker = match tracker() {
        Ok(t) => Some(t),
        Err(e) => {
            println!("security: the Arch security tracker ({TRACKER}) can't be reached ({e}): no advisories in this report");
            None
        }
    };
    println!("{:<20} {:<28} {:<28} {:<28} status", "recipe", "follows Arch", "snapshot", "Arch today");
    for name in names {
        let r = recipe::load(paths, &name)?;
        let Some((arch, follows)) = &r.arch else {
            println!("{name:<20} {:<28} {:<28} {:<28} not tracked", "-", "-", "-");
            continue;
        };
        let snap = snapshot_version(arch).unwrap_or_else(|| "?".into());
        let live = live_version(arch).unwrap_or_else(|| "?".into());
        let status = if *follows != snap {
            "differs from snapshot: headers in the build container won't match"
        } else if live != "?" && live != snap {
            "Arch has moved on: update snapshot, then the recipe"
        } else {
            "current"
        };
        println!("{name:<20} {follows:<28} {snap:<28} {live:<28} {status}");
        for g in tracker.iter().flat_map(|t| advisories(t, arch, follows)) {
            println!("    security: {}", describe(&g));
        }
    }
    Ok(())
}

/// The Arch security tracker's list of every advisory group (AVG), as JSON.
const TRACKER: &str = "https://security.archlinux.org/issues/all.json";

/// One advisory group of the tracker: issues (CVEs) in some packages, and the
/// Arch release that fixed them (if any yet).
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub packages: Vec<String>,
    pub status: String,
    pub severity: String,
    pub affected: String,
    pub fixed: Option<String>,
    pub issues: Vec<String>,
}

fn tracker() -> R<Vec<Group>> {
    let text = output(Command::new("curl").args(["-fsS", "--max-time", "30", TRACKER])).map_err(|e| e.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string())?;
    parse_tracker(&text)
}

pub fn parse_tracker(text: &str) -> R<Vec<Group>> {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    let list = json.as_array().ok_or("not a list of advisory groups")?;
    let strings = |v: &serde_json::Value| v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    Ok(list
        .iter()
        .map(|g| Group {
            name: text(&g["name"]),
            packages: strings(&g["packages"]),
            status: text(&g["status"]),
            severity: text(&g["severity"]),
            affected: text(&g["affected"]),
            fixed: g["fixed"].as_str().filter(|f| !f.is_empty()).map(String::from),
            issues: strings(&g["issues"]),
        })
        .collect())
}

/// The groups that concern a recipe following `follows` of Arch's `arch`:
/// fixed in a later Arch release, or with no fix yet. Groups the tracker
/// marks "Not affected" don't.
pub fn advisories<'a>(groups: &'a [Group], arch: &str, follows: &str) -> Vec<&'a Group> {
    groups
        .iter()
        .filter(|g| g.packages.iter().any(|p| p == arch) && g.status != "Not affected")
        .filter(|g| match &g.fixed {
            Some(f) => vercmp(f, follows) == Ordering::Greater,
            None => g.status != "Fixed",
        })
        .collect()
}

/// "AVG-2898 (High, Vulnerable): CVE-1, CVE-2, CVE-3 and 1 more; fixed in 2.15.5-1".
pub fn describe(g: &Group) -> String {
    let mut s = g.name.clone();
    let mut tags = vec![g.severity.clone()];
    if g.status != "Fixed" {
        tags.push(g.status.clone());
    }
    tags.retain(|t| !t.is_empty());
    if !tags.is_empty() {
        s.push_str(&format!(" ({})", tags.join(", ")));
    }
    if !g.issues.is_empty() {
        s.push_str(": ");
        s.push_str(&g.issues.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
        if g.issues.len() > 3 {
            s.push_str(&format!(" and {} more", g.issues.len() - 3));
        }
    }
    match &g.fixed {
        Some(f) => s.push_str(&format!("; fixed in {f}")),
        None => s.push_str(&format!("; no fix in Arch yet (affected {})", g.affected)),
    }
    s
}

/// Compares Arch package versions ("epoch:pkgver-pkgrel") as pacman's vercmp
/// does: epochs first, then versions, then releases if both have one.
pub fn vercmp(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let (ea, va, ra) = parse_evr(a);
    let (eb, vb, rb) = parse_evr(b);
    rpmvercmp(ea, eb).then_with(|| rpmvercmp(va, vb)).then_with(|| match (ra, rb) {
        (Some(x), Some(y)) => rpmvercmp(x, y),
        _ => Ordering::Equal,
    })
}

/// (epoch, version, release), as libalpm splits them.
fn parse_evr(s: &str) -> (&str, &str, Option<&str>) {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let (epoch, rest) = if s[digits..].starts_with(':') { (if digits == 0 { "0" } else { &s[..digits] }, &s[digits + 1..]) } else { ("0", s) };
    match rest.rfind('-') {
        Some(i) => (epoch, &rest[..i], Some(&rest[i + 1..])),
        None => (epoch, rest, None),
    }
}

/// rpm's version comparison, as pacman has it: runs of digits compare as
/// numbers, runs of letters as text, a number beats letters, and what is
/// left over decides (letters left over are older: 1.0rc1 < 1.0).
fn rpmvercmp(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (si, sj) = (i, j);
        while i < a.len() && !a[i].is_ascii_alphanumeric() {
            i += 1;
        }
        while j < b.len() && !b[j].is_ascii_alphanumeric() {
            j += 1;
        }
        if i >= a.len() || j >= b.len() {
            break;
        }
        // Different separator lengths decide it.
        if i - si != j - sj {
            return (i - si).cmp(&(j - sj));
        }
        let numeric = a[i].is_ascii_digit();
        let run = |s: &[u8], mut k: usize| {
            while k < s.len() && if numeric { s[k].is_ascii_digit() } else { s[k].is_ascii_alphabetic() } {
                k += 1;
            }
            k
        };
        let (ei, ej) = (run(a, i), run(b, j));
        if ej == j {
            // Different kinds of segment: a number is newer than letters.
            return if numeric { Ordering::Greater } else { Ordering::Less };
        }
        let (mut x, mut y) = (&a[i..ei], &b[j..ej]);
        if numeric {
            while x.first() == Some(&b'0') {
                x = &x[1..];
            }
            while y.first() == Some(&b'0') {
                y = &y[1..];
            }
            if x.len() != y.len() {
                return x.len().cmp(&y.len());
            }
        }
        match x.cmp(y) {
            Ordering::Equal => {}
            o => return o,
        }
        i = ei;
        j = ej;
    }
    if i >= a.len() && j >= b.len() {
        return Ordering::Equal;
    }
    // Whatever is left: an empty side is older unless the other has letters
    // (1.0 > 1.0a? no: 1.0a < 1.0), and letters are older than anything.
    let (ra, rb) = (&a[i.min(a.len())..], &b[j.min(b.len())..]);
    if (ra.is_empty() && !rb.first().is_some_and(u8::is_ascii_alphabetic)) || ra.first().is_some_and(u8::is_ascii_alphabetic) {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

/// Prints the Arch PKGBUILD for the release a recipe follows.
pub fn pkgbuild(r: &Recipe) -> R<String> {
    let Some((arch, follows)) = &r.arch else { return Err(format!("{} does not track an Arch package", r.name)) };
    let tag = follows.replace(':', "-");
    let url = format!("https://gitlab.archlinux.org/archlinux/packaging/packages/{arch}/-/raw/{tag}/PKGBUILD");
    output(Command::new("curl").args(["-fsSL", "--max-time", "30", &url]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_like_pacman() {
        use Ordering::*;
        // Pairs from pacman's own vercmp tests.
        for (a, b, want) in [
            ("1.5.0", "1.5.0", Equal),
            ("1.5.1", "1.5.0", Greater),
            ("1.5.0-1", "1.5.0-2", Less),
            ("1.5.0-1", "1.5.1-1", Less),
            ("1.5.0-2", "1.5.1-1", Less),
            ("1.5-1", "1.5", Equal),
            ("1.5.b", "1.5", Greater),
            ("1.5", "1.5.b", Less),
            ("1.5.0", "1.5", Greater),
            ("1.5", "1.5.1", Less),
            ("1.1", "1.1a", Greater),
            ("1.0", "1.0rc1", Greater),
            ("1.0rc1", "1.0", Less),
            ("1.0a", "1.0alpha", Less),
            ("1.0b", "1.0alpha", Greater),
            ("1.0", "1.0.a", Less),
            ("1.0.a", "1.0", Greater),
            ("1.001", "1.1", Equal),
            ("1:1.0", "2.0", Greater),
            ("1.0", "1:1.0", Less),
            ("0:1.0", "1.0", Equal),
            ("1:1.0-1", "1:1.0-2", Less),
            ("1.0-1.1", "1.0-1", Greater),
            ("1.0_a", "1.0.a", Equal),
            ("1.0..a", "1.0.a", Greater),
            ("2:2.16-1", "2:2.06-5", Greater),
            ("7.3.7.arch1-1", "5.15.8.arch1-1", Greater),
            ("1.1.1.o-1", "4.1.1-1", Less),
            ("9.0.1225-1", "9.0.1224-1", Greater),
        ] {
            assert_eq!(vercmp(a, b), want, "vercmp({a}, {b})");
        }
    }

    #[test]
    fn advisories_that_concern_a_recipe() {
        let json = r#"[
            {"name": "AVG-3", "packages": ["libfoo"], "status": "Vulnerable", "severity": "High", "type": "x", "affected": "1.0-1", "fixed": null, "ticket": null, "issues": ["CVE-1", "CVE-2", "CVE-3", "CVE-4", "CVE-5"], "advisories": []},
            {"name": "AVG-2", "packages": ["libfoo", "libfoo-glib"], "status": "Fixed", "severity": "Medium", "type": "x", "affected": "1.1-1", "fixed": "1:1.2-1", "ticket": null, "issues": ["CVE-6"], "advisories": []},
            {"name": "AVG-1", "packages": ["libfoo"], "status": "Fixed", "severity": "Low", "type": "x", "affected": "0.9-1", "fixed": "1.0-1", "ticket": null, "issues": ["CVE-7"], "advisories": []},
            {"name": "AVG-0", "packages": ["libfoo"], "status": "Not affected", "severity": "Low", "type": "x", "affected": "1.0-1", "fixed": null, "ticket": null, "issues": ["CVE-8"], "advisories": []},
            {"name": "AVG-9", "packages": ["other"], "status": "Vulnerable", "severity": "Critical", "type": "x", "affected": "1.0-1", "fixed": null, "ticket": null, "issues": ["CVE-9"], "advisories": []}
        ]"#;
        let groups = parse_tracker(json).unwrap();
        assert_eq!(groups.len(), 5);
        let found: Vec<String> = advisories(&groups, "libfoo", "1:1.1-3").iter().map(|g| describe(g)).collect();
        assert_eq!(found, ["AVG-3 (High, Vulnerable): CVE-1, CVE-2, CVE-3 and 2 more; no fix in Arch yet (affected 1.0-1)", "AVG-2 (Medium): CVE-6; fixed in 1:1.2-1"]);
        assert_eq!(advisories(&groups, "libfoo", "1:1.2-1").len(), 1);
        assert!(advisories(&groups, "libbar", "1.0-1").is_empty());
        assert!(parse_tracker("<html>").is_err());
    }
}
