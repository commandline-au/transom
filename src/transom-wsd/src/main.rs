//! transom-wsd: the File sharing role's WS-Discovery responder (docs/roles.md).
//! Windows 10 and 11 no longer find computers through NetBIOS; their Network
//! view asks with WS-Discovery instead (SOAP over UDP multicast, port 3702),
//! then fetches the computer's name and workgroup over HTTP (port 5357).
//!
//! This answers only as a computer (wsdp:Device pub:Computer):
//! - Hello when it starts, when a new network appears, and Bye when it
//!   stops (multicast); the multicast groups are joined on each network as
//!   it appears (DHCP and Wi-Fi often come after the service starts);
//! - ProbeMatches to a Probe for devices or computers, ResolveMatches to a
//!   Resolve for its own address (sent back to the asker);
//! - the metadata (name, workgroup) to a WS-Transfer Get on
//!   http://<address>:5357/<uuid>.
//! It runs as its own account, needs no privileges (both ports are above
//! 1024) and reads only /etc/machine-id and its settings
//! (/run/transom/generated/wsd.ini: name, workgroup). The firewall lets
//! only the home network reach it.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const SETTINGS: &str = "/run/transom/generated/wsd.ini";
const PORT: u16 = 3702;
const HTTP_PORT: u16 = 5357;
const GROUP4: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const GROUP6: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xc);

const NS: &str = r#"xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:wsx="http://schemas.xmlsoap.org/ws/2004/09/mex" xmlns:wsdp="http://schemas.xmlsoap.org/ws/2006/02/devprof" xmlns:pub="http://schemas.microsoft.com/windows/pub/2005/07" xmlns:pnpx="http://schemas.microsoft.com/windows/pnpx/2005/10""#;
const DISCOVERY: &str = "http://schemas.xmlsoap.org/ws/2005/04/discovery";
const MULTICAST_TO: &str = "urn:schemas-xmlsoap-org:ws:2005:04:discovery";
const ANONYMOUS: &str = "http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous";
const TYPES: &str = "wsdp:Device pub:Computer";

static STOP: AtomicBool = AtomicBool::new(false);

struct Me {
    uuid: String,
    name: String,
    workgroup: String,
    /// Starts at the time it started (WS-Discovery's InstanceId), so
    /// listeners know a restarted responder from an old message.
    instance: u64,
    sequence: AtomicU64,
}

impl Me {
    fn header(&self, action: &str, to: &str, relates: Option<&str>, sequenced: bool) -> String {
        let mut h = format!(
            "<wsa:To>{to}</wsa:To><wsa:Action>{action}</wsa:Action><wsa:MessageID>urn:uuid:{}</wsa:MessageID>",
            new_uuid()
        );
        if let Some(r) = relates {
            h.push_str(&format!("<wsa:RelatesTo>{}</wsa:RelatesTo>", escape(r)));
        }
        if sequenced {
            let n = self.sequence.fetch_add(1, Ordering::Relaxed) + 1;
            h.push_str(&format!("<wsd:AppSequence InstanceId=\"{}\" MessageNumber=\"{n}\"/>", self.instance));
        }
        h
    }

    fn envelope(header: &str, body: &str) -> String {
        format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><soap:Envelope {NS}><soap:Header>{header}</soap:Header><soap:Body>{body}</soap:Body></soap:Envelope>")
    }

    fn endpoint(&self) -> String {
        format!("<wsa:EndpointReference><wsa:Address>urn:uuid:{}</wsa:Address></wsa:EndpointReference>", self.uuid)
    }

    fn xaddrs(&self, ip: IpAddr) -> String {
        match ip {
            IpAddr::V4(a) => format!("http://{a}:{HTTP_PORT}/{}", self.uuid),
            IpAddr::V6(a) => format!("http://[{a}]:{HTTP_PORT}/{}", self.uuid),
        }
    }

    fn hello(&self, ip: Option<IpAddr>) -> String {
        let x = ip.map(|i| format!("<wsd:XAddrs>{}</wsd:XAddrs>", self.xaddrs(i))).unwrap_or_default();
        Self::envelope(
            &self.header(&format!("{DISCOVERY}/Hello"), MULTICAST_TO, None, true),
            &format!("<wsd:Hello>{}<wsd:Types>{TYPES}</wsd:Types>{x}<wsd:MetadataVersion>1</wsd:MetadataVersion></wsd:Hello>", self.endpoint()),
        )
    }

    fn bye(&self) -> String {
        Self::envelope(&self.header(&format!("{DISCOVERY}/Bye"), MULTICAST_TO, None, true), &format!("<wsd:Bye>{}</wsd:Bye>", self.endpoint()))
    }

    fn matches(&self, kind: &str, relates: &str, ip: IpAddr) -> String {
        let action = format!("{DISCOVERY}/{kind}Matches");
        Self::envelope(
            &self.header(&action, ANONYMOUS, Some(relates), true),
            &format!(
                "<wsd:{kind}Matches><wsd:{kind}Match>{}<wsd:Types>{TYPES}</wsd:Types><wsd:XAddrs>{}</wsd:XAddrs><wsd:MetadataVersion>1</wsd:MetadataVersion></wsd:{kind}Match></wsd:{kind}Matches>",
                self.endpoint(),
                self.xaddrs(ip)
            ),
        )
    }

    fn metadata(&self, relates: &str) -> String {
        let dp = "http://schemas.xmlsoap.org/ws/2006/02/devprof";
        let name = escape(&self.name);
        Self::envelope(
            &self.header("http://schemas.xmlsoap.org/ws/2004/09/transfer/GetResponse", ANONYMOUS, Some(relates), false),
            &format!(
                "<wsx:Metadata>\
<wsx:MetadataSection Dialect=\"{dp}/ThisDevice\"><wsdp:ThisDevice><wsdp:FriendlyName>WSD Device {name}</wsdp:FriendlyName><wsdp:FirmwareVersion>1.0</wsdp:FirmwareVersion><wsdp:SerialNumber>1</wsdp:SerialNumber></wsdp:ThisDevice></wsx:MetadataSection>\
<wsx:MetadataSection Dialect=\"{dp}/ThisModel\"><wsdp:ThisModel><wsdp:Manufacturer>Transom</wsdp:Manufacturer><wsdp:ModelName>Transom</wsdp:ModelName><pnpx:DeviceCategory>Computers</pnpx:DeviceCategory></wsdp:ThisModel></wsx:MetadataSection>\
<wsx:MetadataSection Dialect=\"{dp}/Relationship\"><wsdp:Relationship Type=\"{dp}/host\"><wsdp:Host>{}<wsdp:Types>pub:Computer</wsdp:Types><wsdp:ServiceId>urn:uuid:{}</wsdp:ServiceId><pub:Computer>{name}/Workgroup:{}</pub:Computer></wsdp:Host></wsdp:Relationship></wsx:MetadataSection>\
</wsx:Metadata>",
                self.endpoint(),
                self.uuid,
                escape(&self.workgroup)
            ),
        )
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The text of the first element whose name ends with `:local` (or is
/// `local`), without its own children's tags.
fn element<'a>(xml: &'a str, local: &str) -> Option<&'a str> {
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find(['>', ' ', '/', '\t', '\n', '\r'])?;
        let tag = &rest[..end];
        if tag == local || tag.rsplit(':').next() == Some(local) && tag.contains(':') {
            let open_end = rest.find('>')?;
            if rest[..open_end].ends_with('/') {
                return Some("");
            }
            let body = &rest[open_end + 1..];
            let close = body.find(&format!("</{tag}>"))?;
            return Some(body[..close].trim());
        }
    }
    None
}

/// A random UUID (version 4).
fn new_uuid() -> String {
    let mut b = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut b);
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format_uuid(&b)
}

fn format_uuid(b: &[u8; 16]) -> String {
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// This computer's lasting UUID: from its machine ID, so Windows recognises
/// it after a restart.
fn machine_uuid() -> String {
    let id = std::fs::read_to_string("/etc/machine-id").unwrap_or_default();
    let hex: Vec<u8> = (0..id.trim().len() / 2).filter_map(|i| u8::from_str_radix(id.trim().get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    let mut b = [0u8; 16];
    if hex.len() == 16 {
        b.copy_from_slice(&hex);
    } else {
        return new_uuid();
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format_uuid(&b)
}

/// The address this computer uses to reach `peer` (for the XAddrs it hands
/// out), found by connecting a UDP socket, which sends nothing.
fn local_address_for(peer: SocketAddr) -> Option<IpAddr> {
    let s = if peer.is_ipv4() { UdpSocket::bind("0.0.0.0:0") } else { UdpSocket::bind("[::]:0") }.ok()?;
    s.connect(peer).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// The networks the multicast groups have been joined on.
#[derive(Default)]
struct Joined {
    v4: Vec<Ipv4Addr>,
    v6: Vec<u32>,
}

impl Joined {
    /// Joins the groups on addresses (IPv4) and interfaces (IPv6) not
    /// joined yet, and forgets the ones gone (so they are joined again if
    /// they come back). True if a new one was joined.
    fn update(&mut self, v4: &UdpSocket, v6: Option<&UdpSocket>) -> bool {
        let (now4, now6) = interfaces();
        self.v4.retain(|a| now4.contains(a));
        self.v6.retain(|i| now6.contains(i));
        let mut new = false;
        for a in now4 {
            if self.v4.contains(&a) {
                continue;
            }
            match v4.join_multicast_v4(&GROUP4, &a) {
                Ok(()) => {
                    eprintln!("transom-wsd: listening for Windows' questions on {a}");
                    self.v4.push(a);
                    new = true;
                }
                // Already a member (an address that went and came back
                // without the kernel dropping the membership).
                Err(e) if e.raw_os_error() == Some(libc::EADDRINUSE) => self.v4.push(a),
                Err(e) => eprintln!("transom-wsd: joining {GROUP4} on {a}: {e}"),
            }
        }
        if let Some(s) = v6 {
            for i in now6 {
                if self.v6.contains(&i) {
                    continue;
                }
                match s.join_multicast_v6(&GROUP6, i) {
                    Ok(()) => {
                        self.v6.push(i);
                        new = true;
                    }
                    Err(e) if e.raw_os_error() == Some(libc::EADDRINUSE) => self.v6.push(i),
                    Err(_) => {}
                }
            }
        }
        new
    }
}

/// This computer's IPv4 addresses and the indexes of its IPv6 interfaces:
/// interfaces that are up, take multicast and aren't loopback.
fn interfaces() -> (Vec<Ipv4Addr>, Vec<u32>) {
    let (mut v4, mut v6) = (Vec::new(), Vec::new());
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return (v4, v6);
        }
        let mut p = list;
        while !p.is_null() {
            let i = &*p;
            let flags = i.ifa_flags;
            let usable = flags & libc::IFF_UP as u32 != 0 && flags & libc::IFF_MULTICAST as u32 != 0 && flags & libc::IFF_LOOPBACK as u32 == 0;
            if usable && !i.ifa_addr.is_null() {
                match (*i.ifa_addr).sa_family as libc::c_int {
                    libc::AF_INET => {
                        let a = &*(i.ifa_addr as *const libc::sockaddr_in);
                        let ip = Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr));
                        if !v4.contains(&ip) {
                            v4.push(ip);
                        }
                    }
                    libc::AF_INET6 => {
                        let index = libc::if_nametoindex(i.ifa_name);
                        if index != 0 && !v6.contains(&index) {
                            v6.push(index);
                        }
                    }
                    _ => {}
                }
            }
            p = i.ifa_next;
        }
        libc::freeifaddrs(list);
    }
    (v4, v6)
}

/// The address to announce in Hello: the one used to reach the multicast
/// group.
fn announce_address() -> Option<IpAddr> {
    local_address_for(SocketAddr::new(IpAddr::V4(GROUP4), PORT))
}

fn bind_udp(ip: IpAddr) -> std::io::Result<UdpSocket> {
    use std::os::fd::FromRawFd;
    let domain = if ip.is_ipv4() { libc::AF_INET } else { libc::AF_INET6 };
    unsafe {
        let fd = libc::socket(domain, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let one: libc::c_int = 1;
        libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, &one as *const _ as *const libc::c_void, 4);
        if domain == libc::AF_INET6 {
            libc::setsockopt(fd, libc::IPPROTO_IPV6, libc::IPV6_V6ONLY, &one as *const _ as *const libc::c_void, 4);
        }
        let sock = UdpSocket::from_raw_fd(fd);
        let addr: socket2_free::Addr = SocketAddr::new(ip, PORT).into();
        if libc::bind(fd, addr.ptr(), addr.len()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(sock)
    }
}

/// Socket addresses for libc::bind without another crate.
mod socket2_free {
    use std::net::SocketAddr;
    pub enum Addr {
        V4(libc::sockaddr_in),
        V6(libc::sockaddr_in6),
    }
    impl From<SocketAddr> for Addr {
        fn from(a: SocketAddr) -> Addr {
            match a {
                SocketAddr::V4(v) => {
                    let mut s: libc::sockaddr_in = unsafe { std::mem::zeroed() };
                    s.sin_family = libc::AF_INET as u16;
                    s.sin_port = v.port().to_be();
                    s.sin_addr.s_addr = u32::from_ne_bytes(v.ip().octets());
                    Addr::V4(s)
                }
                SocketAddr::V6(v) => {
                    let mut s: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
                    s.sin6_family = libc::AF_INET6 as u16;
                    s.sin6_port = v.port().to_be();
                    s.sin6_addr.s6_addr = v.ip().octets();
                    Addr::V6(s)
                }
            }
        }
    }
    impl Addr {
        pub fn ptr(&self) -> *const libc::sockaddr {
            match self {
                Addr::V4(s) => s as *const _ as *const libc::sockaddr,
                Addr::V6(s) => s as *const _ as *const libc::sockaddr,
            }
        }
        pub fn len(&self) -> libc::socklen_t {
            match self {
                Addr::V4(_) => std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
                Addr::V6(_) => std::mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t,
            }
        }
    }
}

/// Answers Probe and Resolve messages arriving on one socket.
fn listen(me: Arc<Me>, sock: UdpSocket) {
    let mut buf = vec![0u8; 65536];
    let mut seen: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    loop {
        let Ok((n, peer)) = sock.recv_from(&mut buf) else { continue };
        let Ok(text) = std::str::from_utf8(&buf[..n]) else { continue };
        let Some(action) = element(text, "Action") else { continue };
        let Some(id) = element(text, "MessageID").map(str::to_string) else { continue };
        // A multicast message arrives once per network it was sent on.
        if seen.contains(&id) {
            continue;
        }
        seen.push_back(id.clone());
        if seen.len() > 64 {
            seen.pop_front();
        }
        let Some(ip) = local_address_for(peer) else { continue };
        let reply = if action == format!("{DISCOVERY}/Probe") {
            // No types asked for means anything; otherwise ours must be asked.
            let wanted = element(text, "Types").unwrap_or("");
            let ours = wanted.is_empty() || wanted.split_whitespace().any(|t| t.ends_with(":Device") || t.ends_with(":Computer"));
            ours.then(|| me.matches("Probe", &id, ip))
        } else if action == format!("{DISCOVERY}/Resolve") {
            let asked = element(text, "Address").unwrap_or("");
            (asked == format!("urn:uuid:{}", me.uuid)).then(|| me.matches("Resolve", &id, ip))
        } else {
            None
        };
        if let Some(r) = reply {
            eprintln!("transom-wsd: {} from {peer}", action.rsplit('/').next().unwrap_or(""));
            let _ = sock.send_to(r.as_bytes(), peer);
        }
    }
}

/// Serves the metadata to WS-Transfer Gets.
fn serve(me: Arc<Me>, listener: TcpListener) {
    for conn in listener.incoming().flatten() {
        let me = me.clone();
        std::thread::spawn(move || {
            let _ = answer_http(&me, conn);
        });
    }
}

fn answer_http(me: &Me, mut conn: TcpStream) -> std::io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    // Headers, then a body of Content-Length (at most 64 KB).
    let (head_end, length) = loop {
        let n = conn.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        data.extend_from_slice(&buf[..n]);
        if data.len() > 65536 {
            return Ok(());
        }
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..i]).to_ascii_lowercase();
            let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            break (i + 4, len.min(65536));
        }
    };
    while data.len() < head_end + length {
        let n = conn.read(&mut buf)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
    }
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let body = String::from_utf8_lossy(&data[head_end..]).to_string();
    let path_ok = head.lines().next().is_some_and(|l| l.starts_with("POST ") && l.split(' ').nth(1).is_some_and(|p| p.trim_start_matches('/') == me.uuid));
    let is_get = element(&body, "Action") == Some("http://schemas.xmlsoap.org/ws/2004/09/transfer/Get");
    let (status, reply) = match (path_ok, is_get, element(&body, "MessageID")) {
        (true, true, Some(id)) => ("200 OK", me.metadata(id)),
        _ => ("400 Bad Request", String::new()),
    };
    if status.starts_with("200") {
        eprintln!("transom-wsd: metadata to {}", conn.peer_addr().map(|a| a.to_string()).unwrap_or_default());
    }
    write!(conn, "HTTP/1.1 {status}\r\nContent-Type: application/soap+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len())?;
    conn.flush()
}

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

fn main() {
    let doc = transom_ini::Document::load(std::path::Path::new(SETTINGS)).ok();
    let get = |k: &str, d: &str| doc.as_ref().and_then(|d| d.value("wsd", k)).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| d.to_string());
    let instance = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(1);
    let me = Arc::new(Me { uuid: machine_uuid(), name: get("name", "TRANSOM"), workgroup: get("workgroup", "WORKGROUP"), instance, sequence: AtomicU64::new(0) });
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
    }
    let v4 = match bind_udp(IpAddr::V4(Ipv4Addr::UNSPECIFIED)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("transom-wsd: udp port {PORT}: {e}");
            std::process::exit(1);
        }
    };
    let _ = v4.set_multicast_loop_v4(false);
    let v6 = bind_udp(IpAddr::V6(Ipv6Addr::UNSPECIFIED)).ok();
    let http = TcpListener::bind((Ipv6Addr::UNSPECIFIED, HTTP_PORT)).or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, HTTP_PORT)));
    let http = match http {
        Ok(l) => l,
        Err(e) => {
            eprintln!("transom-wsd: tcp port {HTTP_PORT}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("transom-wsd: answering as {} (workgroup {}), uuid {}", me.name, me.workgroup, me.uuid);
    let hello = |s: &UdpSocket| {
        let _ = s.send_to(me.hello(announce_address()).as_bytes(), (GROUP4, PORT));
    };
    // The multicast groups are joined on each network address as it
    // appears, and joined again if it comes back: the service often starts
    // before DHCP has given an address (or before Wi-Fi is joined), and a
    // single join then failed for good ("No such device"), leaving the
    // computer out of Windows' Network view (found by role-files).
    let mut joined = Joined::default();
    if !joined.update(&v4, v6.as_ref()) {
        eprintln!("transom-wsd: no network yet; listening for Windows' questions once there is one");
    }
    hello(&v4);
    {
        let (me2, s) = (me.clone(), v4.try_clone().expect("socket"));
        std::thread::spawn(move || listen(me2, s));
    }
    if let Some(s) = v6.as_ref().and_then(|s| s.try_clone().ok()) {
        let me2 = me.clone();
        std::thread::spawn(move || listen(me2, s));
    }
    {
        let me2 = me.clone();
        std::thread::spawn(move || serve(me2, http));
    }
    let mut tick = 0u32;
    while !STOP.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
        tick += 1;
        // New networks: every 5 s, with a Hello on them.
        if tick % 25 == 0 && joined.update(&v4, v6.as_ref()) {
            hello(&v4);
        }
    }
    let _ = v4.send_to(me.bye().as_bytes(), (GROUP4, PORT));
    eprintln!("transom-wsd: said goodbye");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> Me {
        Me { uuid: "11111111-2222-4333-8444-555555555555".into(), name: "TESTBOX".into(), workgroup: "WORKGROUP".into(), instance: 7, sequence: AtomicU64::new(0) }
    }

    #[test]
    fn finds_elements() {
        let x = "<soap:Envelope><soap:Header><wsa:Action>A</wsa:Action><wsa:MessageID> urn:uuid:x </wsa:MessageID></soap:Header><soap:Body><wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe></soap:Body></soap:Envelope>";
        assert_eq!(element(x, "Action"), Some("A"));
        assert_eq!(element(x, "MessageID"), Some("urn:uuid:x"));
        assert_eq!(element(x, "Types"), Some("wsdp:Device"));
        assert_eq!(element("<a:Types/>", "Types"), Some(""));
        assert_eq!(element(x, "Scopes"), None);
    }

    #[test]
    fn messages() {
        let m = me();
        let p = m.matches("Probe", "urn:uuid:abc", "192.168.1.5".parse().unwrap());
        assert!(p.contains("<wsa:RelatesTo>urn:uuid:abc</wsa:RelatesTo>"));
        assert!(p.contains("<wsd:XAddrs>http://192.168.1.5:5357/11111111-2222-4333-8444-555555555555</wsd:XAddrs>"));
        assert!(p.contains("MessageNumber=\"1\""));
        let g = m.metadata("urn:uuid:q");
        assert!(g.contains("<pub:Computer>TESTBOX/Workgroup:WORKGROUP</pub:Computer>"));
        assert!(!g.contains("AppSequence"));
        assert!(m.hello(None).contains("MessageNumber=\"2\""));
        assert_eq!(new_uuid().len(), 36);
    }
}
