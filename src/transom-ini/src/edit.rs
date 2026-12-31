//! Changing one setting in INI text while keeping everything else (comments,
//! blank lines, order) exactly as it was. Used when Transom writes a setting
//! for you, such as `transom admin config set`.

use crate::{Document, valid_name};

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Blank,
    Comment,
    Header(String),
    Entry(String),
    /// A continuation line (or a blank line inside a multi-line value).
    Cont,
}

fn classify(lines: &[&str]) -> Vec<Kind> {
    let mut kinds = Vec::with_capacity(lines.len());
    let mut open = false;
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let t = line.trim();
        let indented = line.starts_with([' ', '\t']);
        let kind = if t.is_empty() {
            // Blank lines belong to an open value only if more of it follows.
            let more = open && lines[i + 1..].iter().find(|l| !l.trim().is_empty()).is_some_and(|l| l.starts_with([' ', '\t']));
            if more { Kind::Cont } else { Kind::Blank }
        } else if indented && open {
            Kind::Cont
        } else if t.starts_with([';', '#']) {
            Kind::Comment
        } else if let Some(name) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            Kind::Header(name.trim().to_ascii_lowercase())
        } else if let Some((k, _)) = line.split_once('=') {
            Kind::Entry(k.trim().to_ascii_lowercase())
        } else {
            Kind::Comment
        };
        open = match kind {
            Kind::Entry(_) | Kind::Cont => true,
            Kind::Blank => open,
            _ => false,
        };
        kinds.push(kind);
    }
    kinds
}

fn check(text: &str, section: &str, key: Option<&str>) -> Result<(), String> {
    Document::parse(text, "file").map_err(|e| format!("the file can't be edited until this is fixed: {e}"))?;
    if !valid_name(section) {
        return Err(format!("'{section}' is not a valid section name"));
    }
    if let Some(k) = key {
        if !valid_name(k) {
            return Err(format!("'{k}' is not a valid setting name"));
        }
    }
    Ok(())
}

/// The range of lines belonging to `[section]` (header included), if present.
fn section_range(kinds: &[Kind], section: &str) -> Option<(usize, usize)> {
    let want = section.to_ascii_lowercase();
    let start = kinds.iter().position(|k| *k == Kind::Header(want.clone()))?;
    let end = kinds[start + 1..].iter().position(|k| matches!(k, Kind::Header(_))).map_or(kinds.len(), |p| start + 1 + p);
    Some((start, end))
}

/// The lines of one entry: the key line and its continuation lines.
fn entry_range(kinds: &[Kind], from: usize, to: usize, key: &str) -> Option<(usize, usize)> {
    let want = key.to_ascii_lowercase();
    let start = (from..to).find(|&i| kinds[i] == Kind::Entry(want.clone()))?;
    let mut end = start + 1;
    while end < to && kinds[end] == Kind::Cont {
        end += 1;
    }
    Some((start, end))
}

fn join(lines: Vec<String>, ends_with_newline: bool) -> String {
    let mut s = lines.join("\n");
    if ends_with_newline || !s.is_empty() {
        s.push('\n');
    }
    s
}

fn split(text: &str) -> (Vec<&str>, bool) {
    let nl = text.ends_with('\n');
    let body = text.strip_suffix('\n').unwrap_or(text);
    (if body.is_empty() { Vec::new() } else { body.split('\n').collect() }, nl)
}

/// Sets `key = value` in `[section]`. An existing setting is replaced where it
/// stands; a new one goes after the section's last setting; a new section goes
/// at the end of the file. The value must be a single line.
pub fn set(text: &str, section: &str, key: &str, value: &str) -> Result<String, String> {
    check(text, section, Some(key))?;
    if value.contains(['\n', '\r']) {
        return Err("the value must be a single line".into());
    }
    let (lines, nl) = split(text);
    let kinds = classify(&lines);
    let new_line = format!("{key} = {}", value.trim());
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    match section_range(&kinds, section) {
        Some((s, e)) => match entry_range(&kinds, s + 1, e, key) {
            Some((a, b)) => {
                out.splice(a..b, [new_line]);
            }
            None => {
                // After the last setting (or the header), before trailing blanks and comments.
                let last = (s + 1..e).rev().find(|&i| matches!(kinds[i], Kind::Entry(_) | Kind::Cont)).unwrap_or(s);
                out.insert(last + 1, new_line);
            }
        },
        None => {
            if out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            out.push(format!("[{section}]"));
            out.push(new_line);
        }
    }
    Ok(join(out, nl))
}

/// Removes `key` from `[section]`. A section left with no settings is removed
/// too. Returns the text unchanged if the setting isn't there.
pub fn unset(text: &str, section: &str, key: &str) -> Result<String, String> {
    check(text, section, Some(key))?;
    let (lines, nl) = split(text);
    let kinds = classify(&lines);
    let Some((s, e)) = section_range(&kinds, section) else { return Ok(text.to_string()) };
    let Some((a, b)) = entry_range(&kinds, s + 1, e, key) else { return Ok(text.to_string()) };
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    out.drain(a..b);
    let remaining = kinds[s + 1..e].iter().enumerate().any(|(i, k)| matches!(k, Kind::Entry(_)) && !(a..b).contains(&(s + 1 + i)));
    if remaining {
        return Ok(join(out, nl));
    }
    // Drop the now-empty section with its header.
    let text = join(out, nl);
    remove_section(&text, section)
}

/// Removes a whole section: its header and settings, with the comment block
/// directly above its header (no blank line between). A comment block directly
/// above the next header belongs to that section and stays.
pub fn remove_section(text: &str, section: &str) -> Result<String, String> {
    check(text, section, None)?;
    let (lines, nl) = split(text);
    let kinds = classify(&lines);
    let Some((mut s, mut e)) = section_range(&kinds, section) else { return Ok(text.to_string()) };
    let header = s;
    while s > 0 && kinds[s - 1] == Kind::Comment {
        s -= 1;
    }
    if e < kinds.len() {
        while e > header + 1 && kinds[e - 1] == Kind::Comment {
            e -= 1;
        }
    }
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    out.drain(s..e);
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    Ok(join(out, nl))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "; top comment\n\n[system]\nhostname = a ; kept\nlog_size = 1M\n\n; note\n[services.x]\nexec =\n    /bin/a\n\n    /bin/b\ntype = oneshot\n";

    #[test]
    fn replace_keeps_layout() {
        let out = set(T, "System", "HOSTNAME", "box").unwrap();
        assert_eq!(out, T.replace("hostname = a ; kept", "HOSTNAME = box"));
        let out = set(T, "services.x", "exec", "/bin/c").unwrap();
        assert!(out.contains("exec = /bin/c\ntype = oneshot\n") && !out.contains("/bin/b"));
    }

    #[test]
    fn add_to_section_and_new_section() {
        let out = set(T, "system", "log_keep", "2").unwrap();
        assert!(out.contains("log_size = 1M\nlog_keep = 2\n\n; note\n"));
        let out = set(T, "drives", "data", "none").unwrap();
        assert!(out.ends_with("type = oneshot\n\n[drives]\ndata = none\n"));
        assert_eq!(set("", "system", "hostname", "x").unwrap(), "[system]\nhostname = x\n");
        Document::parse(&out, "t").unwrap();
    }

    #[test]
    fn unset_and_remove() {
        let out = unset(T, "system", "log_size").unwrap();
        assert!(out.contains("hostname = a ; kept\n\n; note"));
        let out = unset(&unset(T, "system", "log_size").unwrap(), "system", "hostname").unwrap();
        assert!(!out.contains("[system]") && out.starts_with("; top comment\n"));
        let out = remove_section(T, "services.x").unwrap();
        assert!(!out.contains("exec") && out.ends_with("log_size = 1M\n"));
        assert_eq!(unset(T, "nope", "x").unwrap(), T);
    }

    #[test]
    fn refuses_bad_input() {
        assert!(set("[a\n", "a", "b", "c").is_err());
        assert!(set(T, "system", "bad key", "c").is_err());
        assert!(set(T, "system", "k", "two\nlines").is_err());
    }
}
