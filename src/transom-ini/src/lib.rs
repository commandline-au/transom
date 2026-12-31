//! Transom INI: the one configuration format used across Transom.
//!
//! The rules are in `docs/ini-format.md`. In short: `[section]`, `key = value`,
//! whole-line `;`/`#` comments, indented continuation lines for multi-line
//! values, case-insensitive names, and no repeated keys or sections.

pub mod edit;

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// A problem in an INI file, positioned at a file and line (line 0 = whole file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub file: String,
    pub line: usize,
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}: {}", self.file, self.message)
        } else {
            write!(f, "{}:{}: {}", self.file, self.line, self.message)
        }
    }
}

impl std::error::Error for Error {}

/// One `key = value`, remembering where it came from.
#[derive(Debug, Clone)]
pub struct Entry {
    pub key: String,
    pub value: String,
    pub file: Arc<str>,
    pub line: usize,
}

/// One `[section]` and its entries, in file order.
#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub file: Arc<str>,
    pub line: usize,
    entries: Vec<Entry>,
}

/// A parsed file (or several layered files).
#[derive(Debug, Clone, Default)]
pub struct Document {
    sections: Vec<Section>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

fn leading_ws(s: &str) -> &str {
    &s[..s.len() - s.trim_start_matches([' ', '\t']).len()]
}

/// Collects the lines of one value while it may still be continued.
struct OpenValue {
    section: usize,
    entry: usize,
    first: String,
    rest: Vec<String>,
    blanks: usize,
}

impl OpenValue {
    fn finish(self) -> (usize, usize, String) {
        let mut prefix: Option<&str> = None;
        for line in self.rest.iter().filter(|l| !l.trim().is_empty()) {
            let ws = leading_ws(line);
            prefix = Some(match prefix {
                None => ws,
                Some(p) => {
                    let common = p
                        .char_indices()
                        .zip(ws.chars())
                        .take_while(|((_, a), b)| a == b)
                        .last()
                        .map_or(0, |((i, a), _)| i + a.len_utf8());
                    &p[..common]
                }
            });
        }
        let cut = prefix.map_or(0, str::len);
        let body: Vec<&str> = self
            .rest
            .iter()
            .map(|l| if l.len() >= cut { &l[cut..] } else { "" })
            .collect();
        let value = match (self.first.is_empty(), body.is_empty()) {
            (_, true) => self.first,
            (true, false) => body.join("\n"),
            (false, false) => format!("{}\n{}", self.first, body.join("\n")),
        };
        (self.section, self.entry, value)
    }
}

impl Document {
    /// Parses INI text. `file` names the source in error messages and in each entry.
    pub fn parse(text: &str, file: &str) -> Result<Document, Error> {
        let file: Arc<str> = Arc::from(file);
        let err = |line: usize, message: String| Error { file: file.to_string(), line, message };
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut doc = Document::default();
        let mut current: Option<usize> = None;
        let mut open: Option<OpenValue> = None;

        for (index, raw) in text.split('\n').enumerate() {
            let lineno = index + 1;
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            let trimmed = line.trim();

            if trimmed.is_empty() {
                if let Some(v) = open.as_mut() {
                    v.blanks += 1;
                }
                continue;
            }
            if line.starts_with([' ', '\t']) {
                if let Some(v) = open.as_mut() {
                    for _ in 0..v.blanks {
                        v.rest.push(String::new());
                    }
                    v.blanks = 0;
                    v.rest.push(line.to_string());
                    continue;
                }
                if trimmed.starts_with([';', '#']) {
                    continue;
                }
                return Err(err(lineno, "indented line does not follow a key (continuation lines must come straight after 'key =')".into()));
            }

            if let Some(v) = open.take() {
                let (s, e, value) = v.finish();
                doc.sections[s].entries[e].value = value;
            }

            if trimmed.starts_with([';', '#']) {
                continue;
            }

            if let Some(inner) = trimmed.strip_prefix('[') {
                let Some(name) = inner.strip_suffix(']') else {
                    return Err(err(lineno, format!("section header '{trimmed}' is missing its closing ']'")));
                };
                let name = name.trim();
                if !valid_name(name) {
                    return Err(err(lineno, format!("section name '{name}' may only contain letters, digits, '_', '-' and '.'")));
                }
                if let Some(prev) = doc.section(name) {
                    return Err(err(lineno, format!("section [{name}] already appears on line {}", prev.line)));
                }
                doc.sections.push(Section { name: name.to_string(), file: file.clone(), line: lineno, entries: Vec::new() });
                current = Some(doc.sections.len() - 1);
                continue;
            }

            let Some((key, value)) = line.split_once('=') else {
                return Err(err(lineno, format!("expected 'key = value' or '[section]', found '{trimmed}'")));
            };
            let key = key.trim();
            if !valid_name(key) {
                return Err(err(lineno, format!("key name '{key}' may only contain letters, digits, '_', '-' and '.'")));
            }
            let s = match current {
                Some(s) => s,
                None => {
                    doc.sections.push(Section { name: String::new(), file: file.clone(), line: lineno, entries: Vec::new() });
                    current = Some(doc.sections.len() - 1);
                    doc.sections.len() - 1
                }
            };
            let section = &mut doc.sections[s];
            if let Some(prev) = section.get(key) {
                return Err(err(lineno, format!("key '{key}' already set on line {}", prev.line)));
            }
            section.entries.push(Entry { key: key.to_string(), value: String::new(), file: file.clone(), line: lineno });
            open = Some(OpenValue { section: s, entry: section.entries.len() - 1, first: value.trim().to_string(), rest: Vec::new(), blanks: 0 });
        }
        if let Some(v) = open.take() {
            let (s, e, value) = v.finish();
            doc.sections[s].entries[e].value = value;
        }
        Ok(doc)
    }

    /// Reads and parses a file.
    pub fn load(path: &Path) -> Result<Document, Error> {
        let name = path.display().to_string();
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error { file: name.clone(), line: 0, message: format!("cannot read: {e}") })?;
        Document::parse(&text, &name)
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// Finds a section by name, ignoring case.
    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// Sections named `prefix.<something>`, with the `<something>` part.
    pub fn sections_under<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a Section)> + 'a {
        self.sections.iter().filter_map(move |s| {
            let head = s.name.get(..prefix.len())?;
            let rest = s.name[prefix.len()..].strip_prefix('.')?;
            (head.eq_ignore_ascii_case(prefix) && !rest.is_empty()).then_some((rest, s))
        })
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&Entry> {
        self.section(section)?.get(key)
    }

    pub fn value(&self, section: &str, key: &str) -> Option<&str> {
        self.get(section, key).map(|e| e.value.as_str())
    }

    /// Lays `over` on top of this document: its keys replace ours, new keys and
    /// sections are added. Each entry keeps the file and line it came from.
    pub fn layer(&mut self, over: Document) {
        for sec in over.sections {
            let index = match self.sections.iter().position(|s| s.name.eq_ignore_ascii_case(&sec.name)) {
                Some(i) => i,
                None => {
                    self.sections.push(Section { entries: Vec::new(), ..sec.clone() });
                    self.sections.len() - 1
                }
            };
            for entry in sec.entries {
                let target = &mut self.sections[index].entries;
                match target.iter_mut().find(|e| e.key.eq_ignore_ascii_case(&entry.key)) {
                    Some(existing) => *existing = entry,
                    None => target.push(entry),
                }
            }
        }
    }
}

impl Section {
    /// A section with no entries, so a missing section reads like an empty one.
    pub fn empty() -> Section {
        Section { name: String::new(), file: Arc::from(""), line: 0, entries: Vec::new() }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key.eq_ignore_ascii_case(key))
    }

    pub fn value(&self, key: &str) -> Option<&str> {
        self.get(key).map(|e| e.value.as_str())
    }

    /// The entry, or an error at the section header naming the missing key.
    pub fn require(&self, key: &str) -> Result<&Entry, Error> {
        self.get(key).ok_or_else(|| Error {
            file: self.file.to_string(),
            line: self.line,
            message: format!("[{}] needs a '{key}' setting", self.name),
        })
    }

    /// An error positioned at this section's header.
    pub fn error(&self, message: impl Into<String>) -> Error {
        Error { file: self.file.to_string(), line: self.line, message: message.into() }
    }
}

impl Entry {
    /// An error positioned at this entry.
    pub fn error(&self, message: impl Into<String>) -> Error {
        Error { file: self.file.to_string(), line: self.line, message: message.into() }
    }

    fn bad(&self, what: &str, example: &str) -> Error {
        self.error(format!("'{}' should be {what} (e.g. {example}), not '{}'", self.key, self.value))
    }

    pub fn as_bool(&self) -> Result<bool, Error> {
        match self.value.to_ascii_lowercase().as_str() {
            "yes" | "true" | "on" | "1" => Ok(true),
            "no" | "false" | "off" | "0" => Ok(false),
            _ => Err(self.bad("yes or no", "yes")),
        }
    }

    pub fn as_int(&self) -> Result<i64, Error> {
        self.value.parse().map_err(|_| self.bad("a whole number", "4"))
    }

    /// Bytes from `512`, `64K`, `512M`, `2G`, `1T` (binary multiples, optional `B`).
    pub fn as_size(&self) -> Result<u64, Error> {
        let v = self.value.trim().to_ascii_uppercase();
        let v = v.strip_suffix('B').unwrap_or(&v).trim_end();
        let (digits, mult) = match v.chars().last() {
            Some('K') => (&v[..v.len() - 1], 1u64 << 10),
            Some('M') => (&v[..v.len() - 1], 1 << 20),
            Some('G') => (&v[..v.len() - 1], 1 << 30),
            Some('T') => (&v[..v.len() - 1], 1 << 40),
            _ => (v, 1),
        };
        digits
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_mul(mult))
            .ok_or_else(|| self.bad("a size", "512M"))
    }

    /// A duration from `250ms`, `90s`, `5m`, `2h`, `1d`; a bare number is seconds.
    pub fn as_duration(&self) -> Result<Duration, Error> {
        let v = self.value.trim().to_ascii_lowercase();
        let split = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
        let (digits, unit) = v.split_at(split);
        let n: u64 = digits.parse().map_err(|_| self.bad("a duration", "90s"))?;
        let ms = match unit.trim() {
            "ms" => Some(n),
            "" | "s" => n.checked_mul(1000),
            "m" => n.checked_mul(60_000),
            "h" => n.checked_mul(3_600_000),
            "d" => n.checked_mul(86_400_000),
            _ => None,
        };
        ms.map(Duration::from_millis).ok_or_else(|| self.bad("a duration", "90s"))
    }

    /// Comma-separated items, trimmed, empty items dropped.
    pub fn as_list(&self) -> Vec<String> {
        self.value.split([',', '\n']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Document {
        Document::parse(text, "t.ini").unwrap()
    }

    fn parse_err(text: &str) -> Error {
        Document::parse(text, "t.ini").unwrap_err()
    }

    #[test]
    fn basics_and_case() {
        let d = parse("\u{feff}top = 1\r\n[System]\r\nName = Transom ; not a comment\r\n; comment\r\n  # indented comment\r\n[roles.web]\r\nenabled=yes\r\n");
        assert_eq!(d.value("", "top"), Some("1"));
        assert_eq!(d.value("system", "NAME"), Some("Transom ; not a comment"));
        assert_eq!(d.get("ROLES.WEB", "enabled").unwrap().as_bool(), Ok(true));
        assert_eq!(d.get("system", "name").unwrap().line, 3);
    }

    #[test]
    fn multiline_values() {
        let d = parse("[b]\nscript =\n    make\n\n    # shell comment kept\n      make install\n\n\n[c]\nk = first\n  second\n");
        assert_eq!(d.value("b", "script"), Some("make\n\n# shell comment kept\n  make install"));
        assert_eq!(d.value("c", "k"), Some("first\nsecond"));
    }

    #[test]
    fn errors_name_lines() {
        assert_eq!(parse_err("[a]\nx = 1\nX = 2\n").to_string(), "t.ini:3: key 'X' already set on line 2");
        assert_eq!(parse_err("[a]\n[A]\n").line, 2);
        assert_eq!(parse_err("[a\n").line, 1);
        assert_eq!(parse_err("[a]\njunk\n").line, 2);
        assert_eq!(parse_err("  orphan = 1\n").line, 1);
        assert_eq!(parse_err("[bad name]\n").line, 1);
    }

    #[test]
    fn typed_values() {
        let d = parse("[v]\nsize = 512M\nbig = 2 GB\nplain = 100\nd1 = 90s\nd2 = 250ms\nd3 = 5\nlist = a, b,, c\nn = -3\nbad = 12Q\n");
        let v = d.section("v").unwrap();
        assert_eq!(v.get("size").unwrap().as_size(), Ok(512 << 20));
        assert_eq!(v.get("big").unwrap().as_size(), Ok(2 << 30));
        assert_eq!(v.get("plain").unwrap().as_size(), Ok(100));
        assert_eq!(v.get("d1").unwrap().as_duration(), Ok(Duration::from_secs(90)));
        assert_eq!(v.get("d2").unwrap().as_duration(), Ok(Duration::from_millis(250)));
        assert_eq!(v.get("d3").unwrap().as_duration(), Ok(Duration::from_secs(5)));
        assert_eq!(v.get("list").unwrap().as_list(), vec!["a", "b", "c"]);
        assert_eq!(v.get("n").unwrap().as_int(), Ok(-3));
        assert!(v.get("bad").unwrap().as_size().unwrap_err().to_string().contains("should be a size"));
    }

    #[test]
    fn layering_and_prefix() {
        let mut d = Document::parse("[services.a]\ncmd = x\n[services.b]\ncmd = y\n", "defaults.ini").unwrap();
        d.layer(Document::parse("[Services.A]\ncmd = z\nextra = 1\n[new]\nk = v\n", "/config/system.ini").unwrap());
        let a = d.get("services.a", "cmd").unwrap();
        assert_eq!((a.value.as_str(), &*a.file), ("z", "/config/system.ini"));
        assert_eq!(&*d.get("services.b", "cmd").unwrap().file, "defaults.ini");
        let names: Vec<&str> = d.sections_under("services").map(|(n, _)| n).collect();
        assert_eq!(names, vec!["a", "b"]);
        assert_eq!(d.value("new", "k"), Some("v"));
    }
}
