//! Printers (docs/hardware.md, Printing): what CUPS's own tools report,
//! read for Settings' Printers page, and the checks transom-authd makes
//! before it changes printers (`transom admin printer ...`).
//!
//! Everything here reads the tools' plain-text output (lpstat, lpoptions,
//! lpq) as an unprivileged user; changing printers is authd's, as root.

use std::collections::BTreeMap;
use std::process::Command;

/// Transom's virtual printer (Print to PDF), always there.
pub const PRINT_TO_PDF: &str = "Print_to_PDF";

/// CUPS's test page (a banner file its filters turn into a page).
pub const TEST_PAGE: &str = "/usr/share/cups/data/testprint";

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Idle,
    Printing,
    /// Paused (CUPS: stopped, "disabled"); jobs wait.
    Paused,
    /// Found on the network, not added: CUPS knows no state for it.
    Found,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Printer {
    /// The queue's name (CUPS's), as programs' print dialogues show it.
    pub name: String,
    /// Added (kept in /config/cups), or only found on the network.
    pub added: bool,
    /// Where CUPS sends jobs: ipp://, ipps:// or dnssd:// (found by mDNS).
    pub uri: String,
    pub state: State,
    /// CUPS's state reasons (media-empty-error ...), as reported.
    pub reasons: Vec<String>,
    pub location: String,
    /// The printer's own description (make and model, or what it calls itself).
    pub info: String,
    pub default: bool,
}

impl Printer {
    /// The state in words, as the Printers page shows it: "Ready",
    /// "Printing", "Paused", or what is wrong ("Out of paper").
    pub fn status(&self) -> String {
        let base = match self.state {
            State::Idle => "Ready",
            State::Printing => "Printing",
            State::Paused => "Paused",
            State::Found if self.usb() => "Connected by USB",
            State::Found => "Found on the network",
        };
        match problems(&self.reasons) {
            Some(p) if self.state == State::Paused => format!("Paused · {p}"),
            Some(p) => p,
            None => base.to_string(),
        }
    }

    /// Connected by USB: ipp-usb announces each such printer on this
    /// computer with "(USB)" after its name.
    pub fn usb(&self) -> bool {
        self.service_name().is_some_and(|n| n.ends_with("(USB)"))
    }

    /// The name a found printer announces (dnssd://NAME._ipp._tcp.local/).
    fn service_name(&self) -> Option<String> {
        let service = self.uri.strip_prefix("dnssd://")?.split(['/', '?']).next()?;
        Some(percent_decode(service.split("._").next().unwrap_or(service)))
    }

    /// The address shown: the network name of a found printer
    /// (dnssd://Canon%20TS9500%20series._ipp._tcp.local/ shows as
    /// "Canon TS9500 series (found by name)"), otherwise the address itself.
    pub fn address(&self) -> String {
        if self.uri.starts_with("transom-pdf:") {
            return "Saves a PDF file (asks where)".into();
        }
        match self.service_name() {
            Some(name) if self.usb() => name,
            Some(name) => format!("{name} (on the network, by name)"),
            None => self.uri.clone(),
        }
    }
}

/// CUPS's state reasons in words, the worst first; None when nothing is
/// wrong (reasons CUPS uses for itself, such as waiting for a job to end,
/// aren't problems).
pub fn problems(reasons: &[String]) -> Option<String> {
    let mut found: Vec<&str> = Vec::new();
    for r in reasons {
        let base = r.trim_end_matches("-error").trim_end_matches("-warning").trim_end_matches("-report");
        let words = match base {
            "media-empty" | "media-tray-empty" | "input-tray-missing" => "Out of paper",
            "media-needed" => "Load paper",
            "media-jam" | "jam" => "Paper jam",
            "toner-empty" | "marker-supply-empty" | "marker-ink-almost-empty" => "Out of ink or toner",
            "toner-low" | "marker-supply-low" => "Ink or toner low",
            "door-open" | "cover-open" | "interlock-open" => "A cover is open",
            "offline" | "shutdown" | "connecting-to-device" | "timed-out" => "Can't reach the printer",
            "cups-missing-filter" => "Can't print this kind of document",
            "output-area-full" | "output-tray-full" => "The output tray is full",
            "other" => "The printer reports a problem",
            _ => continue,
        };
        if !found.contains(&words) {
            found.push(words);
        }
    }
    (!found.is_empty()).then(|| found.join(", "))
}

/// A queue name Transom accepts: letters, digits, '_', '-' and '.', up to
/// 64, starting with a letter or digit. (CUPS takes more; these are safe
/// on a command line, in a file name and in Windows programs' lists.)
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// A queue name made from anything (a printer's own name, a host name):
/// "Canon TS9500 series" -> "Canon_TS9500_series".
pub fn name_from(text: &str) -> String {
    let mut s: String = text.trim().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '.') { c } else { '_' }).collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches(|c: char| !c.is_ascii_alphanumeric()).chars().take(64).collect::<String>();
    if s.is_empty() { "Printer".into() } else { s }
}

/// The address a person typed, as the device address CUPS is given:
/// ipp://, ipps:// and dnssd:// addresses as they are; a host name or an IP
/// address (with a port, or an IPv6 address in brackets) becomes
/// ipp://HOST/ipp/print, where driverless printers listen.
pub fn device_uri(typed: &str) -> Result<String, String> {
    let t = typed.trim();
    let bad = || format!("'{t}' isn't a printer's address: give ipp://..., ipps://... or a host name or IP address");
    if t.is_empty() || t.len() > 512 || t.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\'' | '"' | '`' | '\\')) {
        return Err(bad());
    }
    if let Some((scheme, rest)) = t.split_once("://") {
        let scheme = scheme.to_ascii_lowercase();
        if !matches!(scheme.as_str(), "ipp" | "ipps" | "dnssd") || rest.is_empty() || rest.starts_with('/') {
            return Err(bad());
        }
        return Ok(format!("{scheme}://{rest}"));
    }
    // HOST, HOST:PORT, [v6] or [v6]:PORT.
    let (host, port) = if let Some(v6) = t.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or_else(bad)?;
        if h.is_empty() || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '.' || c == '%') {
            return Err(bad());
        }
        // A link-local address's interface (fe80::1%eth0) is %25 in an address.
        (format!("[{}]", h.replacen("%25", "%", 1).replacen('%', "%25", 1)), after.strip_prefix(':'))
    } else {
        let (h, p) = match t.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (t, None),
        };
        if h.is_empty() || h.starts_with(['-', '.']) || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
            return Err(bad());
        }
        (h.to_string(), p)
    };
    match port {
        Some(p) if p.parse::<u16>().is_ok_and(|n| n > 0) => Ok(format!("ipp://{host}:{p}/ipp/print")),
        Some(_) => Err(bad()),
        None => Ok(format!("ipp://{host}/ipp/print")),
    }
}

/// A queue name for an address typed with no name: its host
/// (ipp://192.168.1.20/ipp/print -> "Printer_192.168.1.20").
pub fn name_for_uri(uri: &str) -> String {
    let rest = uri.split_once("://").map_or(uri, |(_, r)| r);
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    name_from(&format!("Printer {host}"))
}

/// One print job, as lpq lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub printer: String,
    /// CUPS's job number (cancel takes PRINTER-ID or ID).
    pub id: u32,
    pub owner: String,
    pub title: String,
    pub size: String,
    /// "active" (printing now) or its place: "1st", "2nd" ...
    pub rank: String,
}

/// `lpstat -l -e`: NAME TYPE PRINTER-URI DEVICE-URI per line.
pub fn parse_destinations(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            match f.as_slice() {
                [name, kind, _uri, device, ..] => Some((name.to_string(), kind.to_string(), device.to_string())),
                [name, kind, _uri] => Some((name.to_string(), kind.to_string(), String::new())),
                _ => None,
            }
        })
        .collect()
}

/// `lpstat -l -p`: each queue's state, reasons, description and location.
pub fn parse_queues(text: &str) -> BTreeMap<String, (State, Vec<String>, String, String)> {
    let mut out = BTreeMap::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("printer ") {
            let name = rest.split_whitespace().next().unwrap_or("").to_string();
            let after = rest[name.len()..].trim_start();
            let state = if after.starts_with("disabled") || after.starts_with("is holding new jobs") {
                State::Paused
            } else if after.starts_with("now printing") {
                State::Printing
            } else {
                State::Idle
            };
            out.insert(name.clone(), (state, Vec::new(), String::new(), String::new()));
            cur = Some(name);
            continue;
        }
        let Some(name) = &cur else { continue };
        let Some(entry) = out.get_mut(name) else { continue };
        let l = line.trim();
        if let Some(a) = l.strip_prefix("Alerts:") {
            entry.1 = a.split_whitespace().filter(|r| *r != "none").map(String::from).collect();
        } else if let Some(d) = l.strip_prefix("Description:") {
            entry.2 = d.trim().to_string();
        } else if let Some(d) = l.strip_prefix("Location:") {
            entry.3 = d.trim().to_string();
        }
    }
    out
}

/// `lpstat -d`: the default printer, if there is one.
pub fn parse_default(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("system default destination:").map(|n| n.trim().to_string())).filter(|n| !n.is_empty())
}

/// `lpoptions -p NAME`: its options (name=value, values quoted with ' when
/// they hold spaces).
pub fn parse_options(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut chars = text.trim().chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c.is_whitespace() {
                break;
            }
            key.push(c);
            chars.next();
        }
        if key.is_empty() {
            break;
        }
        let mut value = String::new();
        if chars.peek() == Some(&'=') {
            chars.next();
            let mut quote: Option<char> = None;
            while let Some(&c) = chars.peek() {
                match (quote, c) {
                    (None, '\'' | '"') => quote = Some(c),
                    (Some(q), c) if c == q => quote = None,
                    (None, c) if c.is_whitespace() => break,
                    (_, '\\') => {
                        chars.next();
                        if let Some(&n) = chars.peek() {
                            value.push(n);
                        }
                    }
                    _ => value.push(c),
                }
                chars.next();
            }
        }
        out.insert(key, value);
    }
    out
}

/// `lpq -P NAME`: the jobs waiting (the file name may have spaces).
pub fn parse_jobs(printer: &str, text: &str) -> Vec<Job> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 6 || f[f.len() - 1] != "bytes" {
                return None;
            }
            let id = f[2].parse::<u32>().ok()?;
            Some(Job { printer: printer.to_string(), id, owner: f[1].to_string(), title: f[3..f.len() - 2].join(" "), size: format!("{} bytes", f[f.len() - 2]), rank: f[0].to_string() })
        })
        .collect()
}

fn tool(prog: &str, args: &[&str]) -> String {
    Command::new(prog).args(args).env("LC_ALL", "C").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Every printer CUPS knows: added ones and ones found on the network,
/// the default first, then by name. Takes a few seconds the first time
/// (finding printers on the network).
pub fn list() -> Vec<Printer> {
    let default = parse_default(&tool("/usr/bin/lpstat", &["-d"]));
    let queues = parse_queues(&tool("/usr/bin/lpstat", &["-l", "-p"]));
    let mut v: Vec<Printer> = Vec::new();
    for (name, kind, device) in parse_destinations(&tool("/usr/bin/lpstat", &["-l", "-e"])) {
        // A name with an instance (NAME/copy) is the same printer.
        if name.contains('/') || v.iter().any(|p| p.name == name) {
            continue;
        }
        let added = kind == "permanent";
        let q = queues.get(&name);
        let (mut info, mut location) = (q.map(|q| q.2.clone()).unwrap_or_default(), q.map(|q| q.3.clone()).unwrap_or_default());
        // A queue added without a description has its name, or the
        // driverless PPD's ("Printer - IPP Everywhere"): the printer's
        // own make and model says more.
        if !added || info.is_empty() || info == name || info.ends_with("IPP Everywhere") {
            let o = parse_options(&tool("/usr/bin/lpoptions", &["-p", &name]));
            if let Some(m) = o.get("printer-make-and-model").or_else(|| o.get("printer-info")).filter(|m| !m.is_empty()) {
                info = m.clone();
            }
            if location.is_empty() {
                location = o.get("printer-location").cloned().unwrap_or_default();
            }
        }
        if info == name || info.ends_with("IPP Everywhere") {
            info.clear();
        }
        // A found printer printed to has a queue for a while (CUPS's
        // temporary one), with a state.
        let state = match q {
            Some(q) => q.0.clone(),
            None if added => State::Idle,
            None => State::Found,
        };
        v.push(Printer { default: default.as_deref() == Some(name.as_str()), name, added, uri: device, state, reasons: q.map(|q| q.1.clone()).unwrap_or_default(), location, info });
    }
    v.sort_by(|a, b| b.default.cmp(&a.default).then(b.added.cmp(&a.added)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    v
}

/// The jobs waiting on a printer.
pub fn jobs(printer: &str) -> Vec<Job> {
    parse_jobs(printer, &tool("/usr/bin/lpq", &["-P", printer]))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_typed() {
        assert_eq!(device_uri("192.168.1.20").unwrap(), "ipp://192.168.1.20/ipp/print");
        assert_eq!(device_uri(" printer.local ").unwrap(), "ipp://printer.local/ipp/print");
        assert_eq!(device_uri("127.0.0.1:8631").unwrap(), "ipp://127.0.0.1:8631/ipp/print");
        assert_eq!(device_uri("[fe80::1%eth0]").unwrap(), "ipp://[fe80::1%25eth0]/ipp/print");
        assert_eq!(device_uri("IPPS://office.example/ipp/print").unwrap(), "ipps://office.example/ipp/print");
        assert_eq!(device_uri("dnssd://Canon%20TS9500%20series._ipp._tcp.local/?uuid=1").unwrap(), "dnssd://Canon%20TS9500%20series._ipp._tcp.local/?uuid=1");
        for bad in ["", "file:///etc/passwd", "usb://Canon/x", "http://x/", "a b", "x;rm -rf", "-x", "ipp://", "host:99999", "ipp:///x", "it's"] {
            assert!(device_uri(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names() {
        assert!(valid_name("Canon_TS9500_series"));
        assert!(!valid_name("Office printer"));
        assert!(!valid_name("_x") && !valid_name("") && !valid_name("a/b") && !valid_name(&"x".repeat(65)));
        assert_eq!(name_from("Canon TS9500 series"), "Canon_TS9500_series");
        assert_eq!(name_from("  (x) "), "x");
        assert_eq!(name_from("!!"), "Printer");
        assert_eq!(name_for_uri("ipp://192.168.1.20/ipp/print"), "Printer_192.168.1.20");
        assert_eq!(name_for_uri("ipp://127.0.0.1:8631/ipp/print"), "Printer_127.0.0.1");
        assert!(valid_name(&name_for_uri("ipp://[fe80::1]:631/ipp/print")));
    }

    #[test]
    fn lpstat_read() {
        // As CUPS 2.4.20 writes them (from a Transom VM, 2026-12-01).
        let e = "Test_Printer network none dnssd://Test%20Printer._ipps._tcp.local/?uuid=4795745f\nKept permanent ipp://localhost/printers/Kept ipp://127.0.0.1:8631/ipp/print\n";
        let d = parse_destinations(e);
        assert_eq!(d[0], ("Test_Printer".into(), "network".into(), "dnssd://Test%20Printer._ipps._tcp.local/?uuid=4795745f".into()));
        assert_eq!(d[1].1, "permanent");
        let p = "printer ByAddr is idle.  enabled since Tue 01 Dec 2026 04:11:05\n\tForm mounted:\n\tDescription: ByAddr\n\tAlerts: none\n\tLocation: Upstairs\nprinter Kept disabled since Tue 01 Dec 2026 04:11:07 -\n\tPaused\n\tDescription: Kept\n\tAlerts: paused media-empty-error\n\tLocation: \nprinter Test_Printer now printing Test_Printer-1.  enabled since Tue\n\tAlerts: cups-waiting-for-job-completed\n";
        let q = parse_queues(p);
        assert_eq!(q["ByAddr"].0, State::Idle);
        assert_eq!(q["ByAddr"].3, "Upstairs");
        assert_eq!(q["Kept"].0, State::Paused);
        assert_eq!(q["Kept"].1, vec!["paused".to_string(), "media-empty-error".to_string()]);
        assert_eq!(q["Test_Printer"].0, State::Printing);
        assert_eq!(parse_default("system default destination: Kept\n").as_deref(), Some("Kept"));
        assert_eq!(parse_default("no system default destination\n"), None);
    }

    #[test]
    fn statuses() {
        let p = |state: State, reasons: &[&str]| Printer { name: "P".into(), added: true, uri: String::new(), state, reasons: reasons.iter().map(|r| r.to_string()).collect(), location: String::new(), info: String::new(), default: false };
        assert_eq!(p(State::Idle, &[]).status(), "Ready");
        assert_eq!(p(State::Printing, &["cups-waiting-for-job-completed"]).status(), "Printing");
        assert_eq!(p(State::Idle, &["media-empty-error"]).status(), "Out of paper");
        assert_eq!(p(State::Paused, &["paused"]).status(), "Paused");
        assert_eq!(p(State::Paused, &["paused", "media-jam-error", "toner-low-report"]).status(), "Paused · Paper jam, Ink or toner low");
        assert_eq!(p(State::Found, &[]).status(), "Found on the network");
        let mut f = p(State::Found, &[]);
        f.uri = "dnssd://Canon%20TS9500%20series._ipp._tcp.local/?uuid=x".into();
        assert_eq!(f.address(), "Canon TS9500 series (on the network, by name)");
        // ipp-usb's: the same, on this computer.
        f.uri = "dnssd://Kyocera%20ECOSYS%20M2040dn%20(USB)._ipp._tcp.local/?uuid=x".into();
        assert_eq!((f.status().as_str(), f.address().as_str()), ("Connected by USB", "Kyocera ECOSYS M2040dn (USB)"));
        f.uri = "dnssd://Kyocera%20ECOSYS%20M2040dn%20%28USB%29._ipp._tcp.local/".into();
        assert!(f.usb());
    }

    #[test]
    fn options_and_jobs() {
        let o = parse_options("device-uri=dnssd://Test%20Printer._ipps._tcp.local/?uuid=47 printer-info='Test Printer' printer-location='Shelf by the door' printer-make-and-model='Example Printer' printer-type=16777220");
        assert_eq!(o["printer-location"], "Shelf by the door");
        assert_eq!(o["printer-make-and-model"], "Example Printer");
        assert_eq!(o["printer-type"], "16777220");
        let q = "Test_Printer is ready and printing\nRank    Owner   Job     File(s)                         Total Size\nactive  live    1       Test page                       1024 bytes\n1st     kid     2       os-release                      2048 bytes\n";
        let j = parse_jobs("Test_Printer", q);
        assert_eq!(j.len(), 2);
        assert_eq!((j[0].id, j[0].owner.as_str(), j[0].title.as_str(), j[0].rank.as_str()), (1, "live", "Test page", "active"));
        assert_eq!(j[1].size, "2048 bytes");
        assert!(parse_jobs("X", "X is ready\nno entries\n").is_empty());
    }
}
