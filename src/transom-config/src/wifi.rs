//! Saved Wi-Fi networks (docs/network.md): iwd keeps one file per network
//! in `/config/wifi`, readable only by root. Joining an open or
//! WPA-Personal network in range makes its file by itself (iwd asks the
//! desktop for the password); an enterprise network (802.1X), and any
//! network added before it is in range, needs its file written first: the
//! desktop asks transom-authd (`wifi-save`), which writes what this module
//! makes.

/// Where iwd keeps saved networks (its STATE_DIRECTORY).
pub const DIR: &str = "/config/wifi";
/// The system's certificate authorities, for checking an enterprise
/// network's server when a server name is given.
pub const CA_BUNDLE: &str = "/etc/ssl/certs/ca-certificates.crt";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WPA2/WPA3-Personal: one password for everyone.
    Psk,
    /// WPA2-Enterprise with PEAP, MSCHAPv2 inside (the usual eduroam and
    /// Windows-domain choice).
    Peap,
    /// WPA2-Enterprise with TTLS, PAP inside.
    TtlsPap,
    /// WPA2-Enterprise with TTLS, MSCHAPv2 inside.
    TtlsMschapv2,
}

impl Security {
    pub const ALL: [Security; 5] = [Security::Open, Security::Psk, Security::Peap, Security::TtlsPap, Security::TtlsMschapv2];

    pub fn parse(s: &str) -> Option<Security> {
        Some(match s {
            "open" => Security::Open,
            "psk" => Security::Psk,
            "peap" => Security::Peap,
            "ttls-pap" => Security::TtlsPap,
            "ttls-mschapv2" => Security::TtlsMschapv2,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Security::Open => "open",
            Security::Psk => "psk",
            Security::Peap => "peap",
            Security::TtlsPap => "ttls-pap",
            Security::TtlsMschapv2 => "ttls-mschapv2",
        }
    }

    /// In words, for lists.
    pub fn describe(self) -> &'static str {
        match self {
            Security::Open => "Open (no password)",
            Security::Psk => "Password (WPA2/WPA3-Personal)",
            Security::Peap => "Enterprise: PEAP",
            Security::TtlsPap => "Enterprise: TTLS with PAP",
            Security::TtlsMschapv2 => "Enterprise: TTLS with MSCHAPv2",
        }
    }

    pub fn enterprise(self) -> bool {
        matches!(self, Security::Peap | Security::TtlsPap | Security::TtlsMschapv2)
    }

    /// iwd's file extension, which is also its name for the kind of network.
    pub fn extension(self) -> &'static str {
        match self {
            Security::Open => "open",
            Security::Psk => "psk",
            _ => "8021x",
        }
    }
}

/// A network to save.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub security: Security,
    /// The network's password (Psk), or the person's (enterprise).
    pub password: String,
    /// The person's user name (enterprise).
    pub identity: String,
    /// Enterprise: the server's name to check its certificate against
    /// (with the system's certificate authorities); empty: not checked.
    pub domain: String,
    /// It doesn't broadcast its name.
    pub hidden: bool,
    pub autoconnect: bool,
}

/// iwd's file name for a network: the name itself when it has only letters,
/// digits, spaces, '-' and '_', otherwise '=' and the name in hex.
pub fn file_name(name: &str, security: Security) -> String {
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_ ".contains(&b));
    let base = if plain { name.to_string() } else { format!("={}", name.bytes().map(|b| format!("{b:02x}")).collect::<String>()) };
    format!("{base}.{}", security.extension())
}

/// The network name from a file name `file_name` made (None for other files).
pub fn name_of_file(file: &str) -> Option<(String, &'static str)> {
    let (base, ext) = file.rsplit_once('.')?;
    let ext = ["open", "psk", "8021x"].into_iter().find(|e| *e == ext)?;
    let name = match base.strip_prefix('=') {
        Some(hex) if hex.len() % 2 == 0 => {
            let bytes: Option<Vec<u8>> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
            String::from_utf8(bytes?).ok()?
        }
        Some(_) => return None,
        None => base.to_string(),
    };
    Some((name, ext))
}

/// A value as iwd's settings files read it (ell's escapes: a backslash
/// doubled, a leading space as `\s`). Control characters are refused
/// before this.
fn escape(v: &str) -> String {
    let mut s = v.replace('\\', "\\\\");
    if s.starts_with(' ') {
        s.replace_range(0..1, "\\s");
    }
    s
}

fn no_controls(what: &str, v: &str) -> Result<(), String> {
    if v.chars().any(char::is_control) {
        return Err(format!("{what} can't hold line breaks or other control characters"));
    }
    Ok(())
}

impl Profile {
    pub fn check(&self) -> Result<(), String> {
        if self.name.is_empty() || self.name.len() > 32 {
            return Err("a network name is 1 to 32 bytes long".into());
        }
        no_controls("the network name", &self.name)?;
        match self.security {
            Security::Open => {}
            Security::Psk => {
                let n = self.password.chars().count();
                let hex_key = self.password.len() == 64 && self.password.chars().all(|c| c.is_ascii_hexdigit());
                if !hex_key && !(8..=63).contains(&n) {
                    return Err("the password must be 8 to 63 characters".into());
                }
                no_controls("the password", &self.password)?;
            }
            _ => {
                if self.identity.trim().is_empty() || self.identity.len() > 253 {
                    return Err("enter your user name".into());
                }
                if self.password.is_empty() || self.password.len() > 256 {
                    return Err("enter your password".into());
                }
                no_controls("the user name", &self.identity)?;
                no_controls("the password", &self.password)?;
                if !self.domain.chars().all(|c| c.is_ascii_alphanumeric() || ".-*".contains(c)) || self.domain.len() > 253 {
                    return Err("the server name may hold only letters, digits, '.', '-' and '*' (as radius.example.org)".into());
                }
            }
        }
        Ok(())
    }

    /// The file iwd reads: (file name, contents).
    pub fn file(&self) -> Result<(String, String), String> {
        self.check()?;
        let mut s = String::from("# Saved by Transom (docs/network.md).\n");
        match self.security {
            Security::Open => {}
            Security::Psk => {
                if self.password.len() == 64 && self.password.chars().all(|c| c.is_ascii_hexdigit()) {
                    s.push_str(&format!("[Security]\nPreSharedKey={}\n", self.password.to_ascii_lowercase()));
                } else {
                    s.push_str(&format!("[Security]\nPassphrase={}\n", escape(&self.password)));
                }
            }
            sec => {
                let (method, phase2, inner) = match sec {
                    Security::Peap => ("PEAP", "PEAP", "MSCHAPV2"),
                    Security::TtlsPap => ("TTLS", "TTLS", "Tunneled-PAP"),
                    _ => ("TTLS", "TTLS", "Tunneled-MSCHAPv2"),
                };
                let id = escape(self.identity.trim());
                s.push_str(&format!("[Security]\nEAP-Method={method}\nEAP-Identity={id}\n"));
                if !self.domain.is_empty() {
                    s.push_str(&format!("EAP-{phase2}-CACert={CA_BUNDLE}\nEAP-{phase2}-ServerDomainMask={}\n", self.domain.to_ascii_lowercase()));
                }
                s.push_str(&format!("EAP-{phase2}-Phase2-Method={inner}\nEAP-{phase2}-Phase2-Identity={id}\nEAP-{phase2}-Phase2-Password={}\n", escape(&self.password)));
            }
        }
        s.push_str(&format!("[Settings]\nAutoConnect={}\n", self.autoconnect));
        if self.hidden {
            s.push_str("Hidden=true\n");
        }
        Ok((file_name(&self.name, self.security), s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(security: Security) -> Profile {
        Profile { name: "Home Net".into(), security, password: "pass word\\1".into(), identity: "robin".into(), domain: String::new(), hidden: false, autoconnect: true }
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name("Home Net-2_x", Security::Psk), "Home Net-2_x.psk");
        assert_eq!(file_name("Café", Security::Open), "=436166c3a9.open");
        assert_eq!(file_name("a.b", Security::Peap), "=612e62.8021x");
        assert_eq!(name_of_file("=436166c3a9.open"), Some(("Café".to_string(), "open")));
        assert_eq!(name_of_file("Home Net.psk"), Some(("Home Net".to_string(), "psk")));
        assert_eq!(name_of_file("Home Net.psk.new"), None);
        assert_eq!(name_of_file("=4.psk"), None);
    }

    #[test]
    fn files() {
        let (name, text) = p(Security::Psk).file().unwrap();
        assert_eq!(name, "Home Net.psk");
        assert!(text.contains("Passphrase=pass word\\\\1\n") && text.contains("AutoConnect=true\n") && !text.contains("Hidden"));
        let mut e = p(Security::Peap);
        e.domain = "Radius.Example.org".into();
        e.hidden = true;
        let (name, text) = e.file().unwrap();
        assert_eq!(name, "Home Net.8021x");
        for line in ["EAP-Method=PEAP\n", "EAP-Identity=robin\n", "EAP-PEAP-CACert=/etc/ssl/certs/ca-certificates.crt\n", "EAP-PEAP-ServerDomainMask=radius.example.org\n", "EAP-PEAP-Phase2-Method=MSCHAPV2\n", "EAP-PEAP-Phase2-Password=pass word\\\\1\n", "Hidden=true\n"] {
            assert!(text.contains(line), "{line} missing from {text}");
        }
        let (_, text) = p(Security::TtlsPap).file().unwrap();
        assert!(text.contains("EAP-TTLS-Phase2-Method=Tunneled-PAP\n") && !text.contains("CACert"));
        let mut lead = p(Security::Psk);
        lead.password = " leading space".into();
        assert!(lead.file().unwrap().1.contains("Passphrase=\\sleading space\n"));
    }

    #[test]
    fn refused() {
        let mut x = p(Security::Psk);
        x.password = "short".into();
        assert!(x.check().is_err());
        x.password = "line\nbreak1".into();
        assert!(x.check().is_err());
        let mut e = p(Security::Peap);
        e.identity = " ".into();
        assert!(e.check().is_err());
        e.identity = "robin".into();
        e.domain = "bad domain".into();
        assert!(e.check().is_err());
        let mut n = p(Security::Open);
        n.name = "x".repeat(33);
        assert!(n.check().is_err());
        n.name = "ok".into();
        assert!(n.check().is_ok());
    }
}
