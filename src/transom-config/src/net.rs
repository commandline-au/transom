//! The [network], [network.IFNAME], [firewall] and [remote] sections.

use crate::only_keys;
use std::net::IpAddr;
use transom_ini::{Document, Entry, Error, Section};

#[derive(Debug, Clone)]
pub struct Network {
    /// Get addresses by DHCP on interfaces without their own section.
    pub dhcp: bool,
    /// DNS servers to use instead of the ones DHCP offers (empty = DHCP's).
    pub dns: Vec<String>,
    pub time_servers: Vec<String>,
    pub interfaces: Vec<Interface>,
    pub dns_entry: Option<(String, usize)>,
}

#[derive(Debug, Clone)]
pub struct Interface {
    pub name: String,
    pub dhcp: bool,
    /// Fixed address with prefix, e.g. 192.168.1.10/24.
    pub address: Option<String>,
    pub gateway: Option<String>,
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proto {
    Tcp,
    Udp,
}

impl Proto {
    pub fn word(self) -> &'static str {
        match self {
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Port {
    pub proto: Proto,
    pub first: u16,
    pub last: u16,
    /// Where the opening comes from, for comments and `transom firewall`.
    pub why: String,
    /// Only from the home network: private and link-local addresses
    /// (10/8, 172.16/12, 192.168/16, 169.254/16, fc00::/7, fe80::/10).
    pub local: bool,
}

impl Port {
    pub fn spec(&self) -> String {
        if self.first == self.last { format!("{}/{}", self.proto.word(), self.first) } else { format!("{}/{}-{}", self.proto.word(), self.first, self.last) }
    }
}

#[derive(Debug, Clone)]
pub struct Firewall {
    pub ping: bool,
    pub allow: Vec<Port>,
}

#[derive(Debug, Clone)]
pub struct Remote {
    pub ssh_port: u16,
    pub ssh_passwords: bool,
    pub ssh_port_entry: Option<(String, usize)>,
}

fn ip(e: &Entry, v: &str) -> Result<IpAddr, Error> {
    v.trim().parse().map_err(|_| e.error(format!("'{}' is not an IP address", v.trim())))
}

fn cidr(e: &Entry) -> Result<String, Error> {
    let v = e.value.trim();
    let Some((addr, prefix)) = v.split_once('/') else {
        return Err(e.error(format!("'{v}' needs a prefix length, like 192.168.1.10/24")));
    };
    let a = ip(e, addr)?;
    let max = if a.is_ipv4() { 32 } else { 128 };
    match prefix.parse::<u8>() {
        Ok(p) if p <= max => Ok(format!("{a}/{p}")),
        _ => Err(e.error(format!("'{prefix}' is not a prefix length (0 to {max})"))),
    }
}

fn host_list(e: &Entry) -> Result<Vec<String>, Error> {
    let list = e.as_list();
    for h in &list {
        let ok = !h.is_empty() && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':');
        if !ok {
            return Err(e.error(format!("'{h}' is not a host name or address")));
        }
    }
    Ok(list)
}

pub fn network(doc: &Document) -> Result<Network, Error> {
    let empty = Section::empty();
    let sec = doc.section("network").unwrap_or(&empty);
    only_keys(sec, &["dhcp", "dns", "time_servers"])?;
    let mut dns = Vec::new();
    let mut dns_entry = None;
    if let Some(e) = sec.get("dns") {
        if !e.value.trim().eq_ignore_ascii_case("auto") {
            for d in e.as_list() {
                dns.push(ip(e, &d)?.to_string());
            }
            dns_entry = Some((e.file.to_string(), e.line));
        }
    }
    let time_servers = match sec.get("time_servers") {
        Some(e) => host_list(e)?,
        None => vec!["pool.ntp.org".to_string()],
    };
    let mut interfaces = Vec::new();
    for (name, s) in doc.sections_under("network") {
        let ok = !name.is_empty() && name.len() <= 15 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
        if !ok {
            return Err(s.error(format!("'{name}' is not a network interface name (as shown by 'ip link')")));
        }
        only_keys(s, &["dhcp", "address", "gateway"])?;
        let address = s.get("address").map(cidr).transpose()?;
        let gateway = match s.get("gateway") {
            Some(e) => Some(ip(e, &e.value)?.to_string()),
            None => None,
        };
        let dhcp = match s.get("dhcp") {
            Some(e) => e.as_bool()?,
            None => address.is_none(),
        };
        if !dhcp && address.is_none() {
            return Err(s.error(format!("[network.{name}] has dhcp = no but no address")));
        }
        interfaces.push(Interface { name: name.to_string(), dhcp, address, gateway, file: s.file.to_string(), line: s.line });
    }
    Ok(Network { dhcp: sec.get("dhcp").map(Entry::as_bool).transpose()?.unwrap_or(true), dns, time_servers, interfaces, dns_entry })
}

/// Parses "tcp/22", "udp/27015-27030".
pub fn parse_port(spec: &str) -> Option<(Proto, u16, u16)> {
    let (proto, ports) = spec.trim().split_once('/')?;
    let proto = match proto.trim().to_ascii_lowercase().as_str() {
        "tcp" => Proto::Tcp,
        "udp" => Proto::Udp,
        _ => return None,
    };
    let (a, b) = ports.split_once('-').unwrap_or((ports, ports));
    let (a, b): (u16, u16) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (a >= 1 && a <= b).then_some((proto, a, b))
}

pub fn firewall(doc: &Document) -> Result<Firewall, Error> {
    let empty = Section::empty();
    let sec = doc.section("firewall").unwrap_or(&empty);
    only_keys(sec, &["ping", "allow"])?;
    let mut allow = Vec::new();
    if let Some(e) = sec.get("allow") {
        for item in e.as_list() {
            let (proto, first, last) = parse_port(&item).ok_or_else(|| e.error(format!("'{item}' should be like tcp/8080 or udp/27015-27030")))?;
            allow.push(Port { proto, first, last, why: format!("[firewall] allow ({}:{})", e.file, e.line), local: false });
        }
    }
    Ok(Firewall { ping: sec.get("ping").map(Entry::as_bool).transpose()?.unwrap_or(false), allow })
}

pub fn remote(doc: &Document) -> Result<Remote, Error> {
    let empty = Section::empty();
    let sec = doc.section("remote").unwrap_or(&empty);
    only_keys(sec, &["ssh_port", "ssh_passwords"])?;
    let (ssh_port, entry) = match sec.get("ssh_port") {
        Some(e) => {
            let n = e.as_int()?;
            let p = u16::try_from(n).ok().filter(|p| *p > 0).ok_or_else(|| e.error("ssh_port must be from 1 to 65535"))?;
            (p, Some((e.file.to_string(), e.line)))
        }
        None => (22, None),
    };
    Ok(Remote { ssh_port, ssh_passwords: sec.get("ssh_passwords").map(Entry::as_bool).transpose()?.unwrap_or(true), ssh_port_entry: entry })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(t: &str) -> Document {
        Document::parse(t, "t.ini").unwrap()
    }

    #[test]
    fn network_settings() {
        let n = network(&doc("[network]\ndns = 1.1.1.1, 2606:4700:4700::1111\n[network.eth0]\naddress = 192.168.1.10/24\ngateway = 192.168.1.1\n")).unwrap();
        assert_eq!(n.dns.len(), 2);
        assert_eq!(n.time_servers, vec!["pool.ntp.org"]);
        let i = &n.interfaces[0];
        assert!(!i.dhcp && i.address.as_deref() == Some("192.168.1.10/24"));
        assert!(network(&doc("[network.eth0]\naddress = 192.168.1.10\n")).is_err());
        assert!(network(&doc("[network]\ndns = example\n")).is_err());
        assert!(network(&doc("[network.eth0]\ndhcp = no\n")).is_err());
    }

    #[test]
    fn firewall_ports() {
        let f = firewall(&doc("[firewall]\nallow = tcp/8080, udp/27015-27030\n")).unwrap();
        assert_eq!(f.allow.iter().map(Port::spec).collect::<Vec<_>>(), vec!["tcp/8080", "udp/27015-27030"]);
        assert!(!f.ping);
        assert!(firewall(&doc("[firewall]\nallow = http\n")).is_err());
        assert!(parse_port("tcp/0").is_none() && parse_port("udp/9-3").is_none());
    }
}
