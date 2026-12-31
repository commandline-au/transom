//! Configuration files for programs with their own formats (design rule 4):
//! written from system.ini into /run/transom/generated at every start. They
//! can be read, but are never edited; each says where its values came from.

use crate::Config;
use crate::net::{Port, Proto};

pub const DIR: &str = "/run/transom/generated";

fn header(what: &str) -> String {
    format!(
        "# {what}\n# Written by Transom from system.ini at start-up (transom generate). Changes\n# here are lost: change /config/system.ini instead (transom admin config set).\n"
    )
}

/// The ports the firewall opens: [firewall] allow, plus SSH when it is on,
/// plus mDNS (5353, the answers that find printers and scanners) when local
/// network discovery is on, plus the roles' ports (file sharing's only from
/// the home network).
pub fn open_ports(c: &Config) -> Vec<Port> {
    let mut ports = c.firewall.allow.clone();
    if let Some(item) = c.starts("sshd") {
        let p = c.remote.ssh_port;
        ports.push(Port { proto: Proto::Tcp, first: p, last: p, why: format!("SSH is on: [startup] sshd ({}:{})", item.file, item.line), local: false });
    }
    if let Some(item) = c.starts("web") {
        let why = format!("The Web role is on: [startup] web ({}:{})", item.file, item.line);
        match &c.web.domain {
            Some(_) => {
                ports.push(Port { proto: Proto::Tcp, first: 80, last: 80, why: why.clone(), local: false });
                ports.push(Port { proto: Proto::Tcp, first: 443, last: 443, why, local: false });
            }
            None => ports.push(Port { proto: Proto::Tcp, first: c.web.port, last: c.web.port, why, local: false }),
        }
    }
    if let Some(item) = c.starts("discovery") {
        ports.push(Port { proto: Proto::Udp, first: 5353, last: 5353, why: format!("Local network discovery is on: [startup] discovery ({}:{})", item.file, item.line), local: false });
    }
    if let Some(item) = c.starts("files") {
        let why = |what: &str| format!("File sharing is on{what}: [startup] files ({}:{})", item.file, item.line);
        ports.push(Port { proto: Proto::Tcp, first: 445, last: 445, why: why(""), local: true });
        // WS-Discovery: how Windows' Network view finds this computer.
        ports.push(Port { proto: Proto::Udp, first: 3702, last: 3702, why: why(", seen in Windows' Network view"), local: true });
        ports.push(Port { proto: Proto::Tcp, first: 5357, last: 5357, why: why(", seen in Windows' Network view"), local: true });
    }
    if let Some(item) = c.starts("media") {
        let why = |what: &str| format!("The media server is on{what}: [startup] media ({}:{})", item.file, item.line);
        ports.push(Port { proto: Proto::Tcp, first: 8096, last: 8096, why: why(""), local: true });
        // Jellyfin's apps find the server on the network here.
        ports.push(Port { proto: Proto::Udp, first: 7359, last: 7359, why: why(", found by Jellyfin apps"), local: true });
    }
    if let Some(item) = c.starts("remote-desktop") {
        ports.push(Port { proto: Proto::Tcp, first: 3389, last: 3389, why: format!("The remote desktop is on: [startup] remote-desktop ({}:{})", item.file, item.line), local: true });
    }
    for gs in &c.gameservers {
        if c.starts(&format!("gs-{}", gs.name)).is_some() {
            ports.extend(gs.ports.iter().cloned());
        }
    }
    if let Some(item) = c.starts("stephub") {
        let why = |what: &str| format!("StepHub is on{what}: [startup] stephub ({}:{})", item.file, item.line);
        let s = &c.stephub;
        ports.push(Port { proto: Proto::Tcp, first: s.port, last: s.port, why: why(""), local: true });
        if s.https {
            ports.push(Port { proto: Proto::Tcp, first: s.https_port, last: s.https_port, why: why(", with HTTPS"), local: true });
        }
    }
    if let Some(item) = c.starts("freelancer") {
        let why = |what: &str| format!("The Freelancer server is on{what}: [startup] freelancer ({}:{})", item.file, item.line);
        let p = c.freelancer.port;
        ports.push(Port { proto: Proto::Udp, first: p, last: p, why: why(""), local: true });
        // The game finds servers on the local network by broadcast here.
        ports.push(Port { proto: Proto::Udp, first: 2300, last: 2300, why: why(", found by games on this network"), local: true });
    }
    ports
}

/// Answers let in by the port they come from (not the port they go to),
/// from the home network only: WS-Discovery's, which network scanners
/// (sane-airscan) send back to the port their question went out from, so
/// the firewall's record of the question (sent to a multicast address)
/// doesn't match them.
pub fn answer_ports(c: &Config) -> Vec<Port> {
    let mut ports = Vec::new();
    if let Some(item) = c.starts("discovery") {
        ports.push(Port { proto: Proto::Udp, first: 3702, last: 3702, why: format!("WS-Discovery answers from scanners: [startup] discovery ({}:{})", item.file, item.line), local: true });
    }
    ports
}

/// The home network, for openings that are only for it: private and
/// link-local addresses.
pub const LOCAL4: &str = "10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16";
pub const LOCAL6: &str = "fc00::/7, fe80::/10";

/// A rule's comment for nftables, quoted: at most 128 bytes, which nft
/// insists on (a longer one makes it refuse the whole file, leaving the
/// firewall unloaded), shortened with "..." if need be.
fn nft_comment(text: &str) -> String {
    let t = text.replace('"', "'");
    if t.len() <= 128 {
        return format!("\"{t}\"");
    }
    let mut end = 125;
    while !t.is_char_boundary(end) {
        end -= 1;
    }
    format!("\"{}...\"", &t[..end])
}

/// nftables rules: incoming blocked unless listed, outgoing open.
pub fn firewall(c: &Config) -> String {
    let mut s = header("Firewall rules (nftables)");
    s.push_str("flush ruleset\n\ntable inet transom {\n\tchain input {\n\t\ttype filter hook input priority filter; policy drop;\n");
    s.push_str("\t\tct state established,related accept\n\t\tct state invalid drop\n\t\tiif lo accept\n");
    s.push_str("\t\t# Needed for IPv6 to work at all, and for errors to reach their programs.\n");
    s.push_str("\t\ticmpv6 type { nd-neighbor-solicit, nd-neighbor-advert, nd-router-advert, nd-router-solicit, packet-too-big, destination-unreachable, time-exceeded, parameter-problem } accept\n");
    s.push_str("\t\ticmp type { destination-unreachable, time-exceeded, parameter-problem } accept\n");
    s.push_str("\t\t# DHCPv6 replies to dhcpcd.\n\t\tip6 saddr fe80::/10 udp sport 547 udp dport 546 accept\n");
    if c.firewall.ping {
        s.push_str("\t\t# [firewall] ping = yes\n\t\ticmp type echo-request accept\n\t\ticmpv6 type echo-request accept\n");
    }
    for p in open_ports(c) {
        let ports = if p.first == p.last { p.first.to_string() } else { format!("{}-{}", p.first, p.last) };
        if p.local {
            let why = nft_comment(&format!("{} (home network only)", p.why));
            s.push_str(&format!("\t\tip saddr {{ {LOCAL4} }} {} dport {ports} accept comment {why}\n", p.proto.word()));
            s.push_str(&format!("\t\tip6 saddr {{ {LOCAL6} }} {} dport {ports} accept comment {why}\n", p.proto.word()));
        } else {
            s.push_str(&format!("\t\t{} dport {ports} accept comment {}\n", p.proto.word(), nft_comment(&p.why)));
        }
    }
    for p in answer_ports(c) {
        let why = nft_comment(&format!("{} (home network only)", p.why));
        s.push_str(&format!("\t\tip saddr {{ {LOCAL4} }} {} sport {} accept comment {why}\n", p.proto.word(), p.first));
        s.push_str(&format!("\t\tip6 saddr {{ {LOCAL6} }} {} sport {} accept comment {why}\n", p.proto.word(), p.first));
    }
    s.push_str("\t\tcounter comment \"blocked\"\n\t}\n");
    s.push_str("\tchain forward {\n\t\ttype filter hook forward priority filter; policy drop;\n\t}\n");
    s.push_str("\tchain output {\n\t\ttype filter hook output priority filter; policy accept;\n\t}\n}\n");
    s
}

pub fn dhcpcd(c: &Config) -> String {
    let mut s = header("dhcpcd settings");
    s.push_str("# Global settings.\nhostname\nclientid\npersistent\noption rapid_commit\noption domain_name_servers, domain_name, domain_search, host_name\noption classless_static_routes\noption interface_mtu\nrequire dhcp_server_identifier\nslaac private\nnoipv4ll\n# Use the address the DHCP server gives at once, without first checking for\n# another machine using it (saves about 5 seconds at every start).\nnoarp\n");
    s.push_str("# Not managed: loopback, and virtual interfaces of containers and VMs.\ndenyinterfaces lo veth* docker* virbr* br-*\n");
    if !c.network.dhcp {
        let allowed: Vec<&str> = c.network.interfaces.iter().map(|i| i.name.as_str()).collect();
        let list = if allowed.is_empty() { "none".to_string() } else { allowed.join(" ") };
        s.push_str(&format!("# [network] dhcp = no: only interfaces with their own section.\nallowinterfaces {list}\n"));
    }
    if let Some((f, l)) = &c.network.dns_entry {
        s.push_str(&format!("# [network] dns ({f}:{l})\nnooption domain_name_servers\nstatic domain_name_servers={}\n", c.network.dns.join(" ")));
    }
    for i in &c.network.interfaces {
        s.push_str(&format!("\n# [network.{}] ({}:{})\ninterface {}\n", i.name, i.file, i.line, i.name));
        if let Some(a) = &i.address {
            s.push_str(&format!("static ip_address={a}\n"));
            if !i.dhcp {
                s.push_str("nodhcp\nnodhcp6\n");
            }
        }
        if let Some(g) = &i.gateway {
            s.push_str(&format!("static routers={g}\n"));
        }
    }
    s
}

pub fn chrony(c: &Config) -> String {
    let mut s = header("chrony settings (network time)");
    s.push_str("# [network] time_servers\n");
    for t in &c.network.time_servers {
        let kind = if t.contains("pool") { "pool" } else { "server" };
        s.push_str(&format!("{kind} {t} iburst\n"));
    }
    s.push_str("driftfile /var/lib/chrony/drift\n# Step the clock at start-up if it is more than a second out.\nmakestep 1.0 3\n# Keep the hardware clock in step.\nrtcsync\n# Only local programs may ask chrony anything.\ncmdport 0\nbindcmdaddress /run/chrony/chronyd.sock\n");
    s
}

pub fn sshd(c: &Config) -> String {
    let mut s = header("sshd settings (SSH server)");
    let port_src = c.remote.ssh_port_entry.as_ref().map_or("built in".to_string(), |(f, l)| format!("{f}:{l}"));
    s.push_str(&format!("# [remote] ssh_port ({port_src})\nPort {}\n", c.remote.ssh_port));
    s.push_str("HostKey /config/ssh/ssh_host_ed25519_key\nHostKey /config/ssh/ssh_host_ecdsa_key\nHostKey /config/ssh/ssh_host_rsa_key\n");
    s.push_str("# root can't sign in; administrators use 'transom admin'.\nPermitRootLogin no\n");
    s.push_str(&format!("# [remote] ssh_passwords\nPasswordAuthentication {}\n", if c.remote.ssh_passwords { "yes" } else { "no" }));
    s.push_str("PermitEmptyPasswords no\nKbdInteractiveAuthentication no\nAuthorizedKeysFile .ssh/authorized_keys\n");
    s.push_str("# Limited accounts use only the desktop (docs/accounts.md).\nDenyGroups limited\n");
    if c.domain.joined() {
        // In a domain (R13): local accounts only (all are in 'users'; root
        // for the hardware test image). Domain users have no password sshd
        // can check, and a limited one must not get a shell through a key
        // of their own.
        s.push_str("# In a domain: SSH is for local accounts only (docs/accounts.md, Domain accounts).\nAllowGroups users root\n");
    }
    s.push_str("PidFile none\nPrintMotd no\nAcceptEnv LANG LC_*\nSubsystem sftp /usr/lib/ssh/sftp-server\n");
    if std::path::Path::new(crate::HWTEST_ROOT_KEYS).exists() {
        // The hardware test image only: the developer's key signs in as root.
        s = s.replace("PermitRootLogin no\n", "PermitRootLogin prohibit-password\n");
        s.push_str(&format!("# The hardware test image (docs/hardware-testing.md): root with the developer's key only.\nMatch User root\n    AuthorizedKeysFile {}\n", crate::HWTEST_ROOT_KEYS));
    }
    s
}

/// iwd's main.conf. iwd keeps the Wi-Fi interfaces the kernel made instead of
/// replacing them, which would race with udev giving them stable names.
pub fn iwd() -> String {
    let mut s = header("iwd settings (Wi-Fi)");
    s.push_str("[General]\n# Addresses come from dhcpcd, as for wired networks.\nEnableNetworkConfiguration=false\n\n[DriverQuirks]\nDefaultInterface=*\n");
    s
}

pub fn hosts(c: &Config) -> String {
    let h = &c.system.hostname;
    format!("{}127.0.0.1\tlocalhost\n::1\t\tlocalhost\n127.0.1.1\t{h}\n", header("Host names"))
}

/// Every generated file: (name, contents).
pub fn all(c: &Config) -> Vec<(&'static str, String)> {
    vec![
        ("firewall.nft", firewall(c)),
        ("dhcpcd.conf", dhcpcd(c)),
        ("chrony.conf", chrony(c)),
        ("sshd_config", sshd(c)),
        ("iwd/main.conf", iwd()),
        ("hosts", hosts(c)),
        ("hostname", format!("{}\n", c.system.hostname)),
        ("Caddyfile", caddyfile(c, WEB_DATA)),
        ("quill-pages.ini", quill_pages(c)),
        ("smb.conf", smb_conf(c)),
        ("krb5.conf", krb5_conf(c)),
        ("wsd.ini", wsd(c)),
        ("freelancer-server.ini", freelancer(c)),
        ("stephub.ini", stephub(c)),
    ]
}

/// StepHub's settings file (its --settings format), from `[roles.stephub]`:
/// where it listens, its data folder, HTTPS with a certificate of its own.
pub fn stephub(c: &Config) -> String {
    let s = &c.stephub;
    let d = crate::STEPHUB_DIR;
    let mut out = header("StepHub's settings (docs/roles.md), from [roles.stephub]").replace("# ", "; ");
    let urls = if s.https { format!("http://0.0.0.0:{};https://0.0.0.0:{}", s.port, s.https_port) } else { format!("http://0.0.0.0:{}", s.port) };
    out.push_str(&format!("urls = {urls}
data = {d}/data
"));
    if s.https {
        out.push_str("https_cert = self-signed
");
    }
    out
}

/// The Freelancer server's settings (its own server.ini format), from
/// `[roles.freelancer]`: the installed game data, the database in its
/// state folder, never a directory server.
pub fn freelancer(c: &Config) -> String {
    let f = &c.freelancer;
    let d = crate::FREELANCER_DIR;
    let mut s = header("The Freelancer server's settings (docs/roles.md), from [roles.freelancer]").replace("# ", "; ");
    s.push_str(&format!(
        "[Server]\nname = {}\ndescription = {}\nfreelancer_path = {d}/game\ndatabase = {d}/state/server.db\nport = {}\nmax_players = {}\npvp = {}\ndirectory = false\n",
        f.name, f.description, f.port, f.max_players, f.pvp
    ));
    s
}

/// Where the File sharing role keeps the sharing passwords (NT hashes, as
/// Samba must): with the accounts, readable by root only.
pub const SHARING_PASSWORDS: &str = "/config/samba/smbpasswd";

/// The computer's name as Windows shows it on the network (NetBIOS: at most
/// 15 characters, in capitals).
pub fn network_name(c: &Config) -> String {
    c.system.hostname.split('.').next().unwrap_or("TRANSOM").chars().take(15).collect::<String>().to_ascii_uppercase()
}

/// Samba's settings for the File sharing role, from `[roles.files]`: SMB 2
/// and 3 only, from the home network only; each person who has set a
/// sharing password gets their own folder (without AppData, Settings and
/// hidden files) as a share only they can open; the Public folder is read
/// by anyone, as a guest.
pub fn smb_conf(c: &Config) -> String {
    let f = &c.files;
    let d = &c.domain;
    let mut s = header("Samba settings: the File sharing role (docs/roles.md), from [roles.files], and domain membership, from [domain]");
    s.push_str("[global]\n");
    let workgroup = d.workgroup.clone().filter(|_| d.joined()).unwrap_or_else(|| f.workgroup.clone());
    s.push_str(&format!("\tnetbios name = {}\n\tworkgroup = {workgroup}\n\tserver string = Transom\n", network_name(c)));
    match (d.joined(), d.realm()) {
        (true, Some(realm)) => {
            // A member of an Active Directory domain (R13, docs/accounts.md):
            // winbind signs domain users in and gives them numbers derived
            // from their IDs in the domain (the same on every computer).
            s.push_str(&format!("\t# A member of the domain {} ([domain]).\n\tserver role = member server\n\tsecurity = ads\n\trealm = {realm}\n", d.name.as_deref().unwrap_or("")));
            // No system keytab: /etc is read-only, and winbind needs only the
            // secrets it keeps (the computer account's keys).
            s.push_str("\tkerberos method = secrets only\n");
            s.push_str(&format!("\tprivate dir = {dir}/private\n\tstate directory = {dir}/state\n\tcache directory = {dir}/cache\n", dir = crate::DOMAIN_DIR));
            s.push_str(&format!("\tidmap config * : backend = tdb\n\tidmap config * : range = {}-{}\n", DOMAIN_OTHER_IDS.0, DOMAIN_OTHER_IDS.1));
            s.push_str(&format!("\tidmap config {workgroup} : backend = rid\n\tidmap config {workgroup} : range = {}-{}\n", DOMAIN_IDS.0, DOMAIN_IDS.1));
            s.push_str("\twinbind use default domain = yes\n\twinbind enum users = no\n\twinbind enum groups = no\n\twinbind refresh tickets = yes\n");
            s.push_str(&format!("\twinbind offline logon = {}\n", if d.offline { "yes" } else { "no" }));
            s.push_str("\twinbind nss info = template\n\ttemplate homedir = /users/%U\n\ttemplate shell = /usr/bin/bash\n");
        }
        _ => s.push_str("\tserver role = standalone server\n"),
    }
    s.push_str("\t# Windows finds it by WS-Discovery (transom-wsd), not NetBIOS.\n\tdisable netbios = yes\n\tsmb ports = 445\n");
    s.push_str("\tserver min protocol = SMB2_10\n\t# Only the home network (the firewall says the same).\n");
    s.push_str(&format!("\thosts allow = 127.0.0.1 ::1 {} {}\n\thosts deny = ALL\n", LOCAL4.replace(',', ""), LOCAL6.replace(',', "")));
    s.push_str(&format!("\t# Sharing passwords, set with 'transom sharing on'.\n\tpassdb backend = smbpasswd:{SHARING_PASSWORDS}\n"));
    s.push_str("\tmap to guest = Bad User\n\tguest account = nobody\n\tusershare max shares = 0\n");
    s.push_str("\tload printers = no\n\tprinting = bsd\n\tprintcap name = /dev/null\n\tdisable spoolss = yes\n");
    s.push_str("\tlogging = stderr\n\tlog level = 1 auth_audit:2\n\n");
    s.push_str("[homes]\n\tcomment = Your own folder\n\tbrowseable = no\n\tread only = no\n\tvalid users = %S\n");
    s.push_str("\tcreate mask = 0644\n\tdirectory mask = 0755\n\tveto files = /.*/AppData/Settings/\n\thide dot files = yes\n");
    if f.public {
        s.push_str("\n[Public]\n\tcomment = Shared with everyone on this network (read only)\n\tpath = /users/Public\n\tguest ok = yes\n\tread only = yes\n\tveto files = /.*/\n");
    }
    s
}

/// Domain users' numbers (uid and gid): the domain's own RIDs from the
/// first, so every computer gives a person the same number; others (other
/// trusted domains, well-known groups) from the second. Clear of local
/// accounts' (1000-59999).
pub const DOMAIN_IDS: (u32, u32) = (100_000, 1_999_999);
pub const DOMAIN_OTHER_IDS: (u32, u32) = (70_000, 99_999);

/// Kerberos' settings (/etc/krb5.conf): the domain's realm, its domain
/// controllers found in DNS, tickets in /tmp/krb5cc_UID (where winbind
/// leaves a domain user's at sign-in, and cifs.upcall finds them for
/// network shares).
pub fn krb5_conf(c: &Config) -> String {
    let mut s = header("Kerberos settings (domain membership), from [domain]");
    s.push_str("[libdefaults]\n\tdns_lookup_realm = false\n\tdns_lookup_kdc = true\n\trdns = false\n\tdefault_ccache_name = FILE:/tmp/krb5cc_%{uid}\n");
    if let (true, Some(realm), Some(name)) = (c.domain.joined(), c.domain.realm(), c.domain.name.as_deref()) {
        s.push_str(&format!("\tdefault_realm = {realm}\n\n[domain_realm]\n\t.{name} = {realm}\n\t{name} = {realm}\n"));
    }
    s
}

/// transom-wsd's settings: the name and workgroup Windows' Network view shows.
pub fn wsd(c: &Config) -> String {
    let mut s = header("transom-wsd settings: File sharing's WS-Discovery (docs/roles.md)").replace("# ", "; ");
    s.push_str(&format!("[wsd]\nname = {}\nworkgroup = {}\n", network_name(c), c.files.workgroup));
    s
}

/// Where the Web role keeps its certificates and state: on the data disk
/// (`transom generate` points it to memory without one).
pub const WEB_DATA: &str = "/data/roles/web";

/// The Web role's Caddy configuration, from `[roles.web]`: the folder's
/// files, over HTTPS for a domain (Caddy gets and renews the certificate)
/// or plain HTTP on the port. Caddy's admin interface and saved state stay
/// off: the settings are the INI's.
pub fn caddyfile(c: &Config, data: &str) -> String {
    let w = &c.web;
    let mut s = String::from("# The Web role (docs/roles.md), written by transom generate from [roles.web].\n# Change /config/system.ini, not this file.\n{\n\tadmin off\n\tpersist_config off\n");
    s.push_str(&format!("\tstorage file_system {data}\n"));
    if w.domain.is_none() {
        s.push_str("\tauto_https off\n");
    }
    s.push_str("}\n\n");
    match &w.domain {
        Some(d) => s.push_str(&format!("{d} {{\n")),
        None => s.push_str(&format!("http://:{} {{\n", w.port)),
    }
    s.push_str(&format!("\troot * {}\n", w.folder));
    // Never served as files: a page's source and the files it includes, and
    // the sites' data (App_Data, as ASP.NET), whether pages are on or not.
    // (Caddy runs respond before reverse_proxy, so with pages on, .qsp is
    // left to the proxy, which never sends a page's source.)
    if w.pages {
        s.push_str("\t@private path *.inc /App_Data /App_Data/*\n");
    } else {
        s.push_str("\t@private path *.qsp *.inc /App_Data /App_Data/*\n");
    }
    if w.pages {
        // A folder's default.qsp before its index.html; .qsp pages to
        // quill-pages (Quill Server Pages), which listens here only.
        s.push_str("\t@folderpage {\n\t\tpath */\n\t\tfile {path}default.qsp\n\t}\n\trewrite @folderpage {path}default.qsp\n");
        s.push_str("\t@pages {\n\t\tpath *.qsp\n\t\tnot path /App_Data/*\n\t}\n");
        s.push_str(&format!("\treverse_proxy @pages {QUILL_PAGES}\n"));
    }
    s.push_str("\trespond @private 404\n\tfile_server\n\tencode gzip\n}\n");
    s
}

/// Where quill-pages listens (only Caddy reaches it).
pub const QUILL_PAGES: &str = "127.0.0.1:8281";

/// Quill Server Pages' settings (quill-pages --config), from `[roles.web]`.
/// Errors show their detail on the home network and a plain page once the
/// site has a domain (the internet).
pub fn quill_pages(c: &Config) -> String {
    let w = &c.web;
    let mut s = header("Quill Server Pages' settings (docs/qsp.md), from [roles.web]").replace("# ", "; ");
    s.push_str(&format!(
        "enabled = {}\nsite = {}\nlisten = {QUILL_PAGES}\nsession_minutes = {}\npage_seconds = {}\nerrors = {}\n",
        if w.pages { "yes" } else { "no" },
        w.folder,
        w.session_minutes,
        w.page_seconds,
        if w.domain.is_some() { "plain" } else { "detailed" }
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use transom_ini::Document;

    const BASE: &str = "[system]\nhostname = box\n[startup]\nsshd = no\n[services.sshd]\nexec = /usr/bin/sshd\n";

    fn cfg(extra: &str) -> Config {
        Config::from_doc(Document::parse(&format!("{BASE}{extra}"), "t.ini").unwrap()).unwrap()
    }

    #[test]
    fn web_pages() {
        // Page sources, includes and App_Data are never files to serve, pages on or off.
        let off = caddyfile(&cfg("[roles.web]\nfolder = /srv/site\n"), WEB_DATA);
        assert!(off.contains("@private path *.qsp *.inc /App_Data /App_Data/*") && off.contains("respond @private 404") && !off.contains("reverse_proxy"));
        assert!(quill_pages(&cfg("")).contains("enabled = no"));
        let on = cfg("[roles.web]\nfolder = /srv/site\npages = yes\npage_seconds = 10\n");
        let c = caddyfile(&on, WEB_DATA);
        assert!(c.contains("rewrite @folderpage {path}default.qsp") && c.contains(&format!("reverse_proxy @pages {QUILL_PAGES}")));
        // respond runs before reverse_proxy in Caddy: .qsp mustn't be private then
        assert!(c.contains("@private path *.inc /App_Data /App_Data/*\n"));
        // the proxy comes before the 404 for private files in the text, but Caddy orders by directive
        let q = quill_pages(&on);
        assert!(q.contains("enabled = yes") && q.contains("site = /srv/site") && q.contains("page_seconds = 10") && q.contains("errors = detailed"));
        assert!(quill_pages(&cfg("[roles.web]\npages = yes\ndomain = example.com\n")).contains("errors = plain"));
        assert!(Config::from_doc(Document::parse(&format!("{BASE}[roles.web]\npage_seconds = 0\n"), "t.ini").unwrap()).is_err());
    }

    #[test]
    fn firewall_rules() {
        let f = firewall(&cfg(""));
        assert!(f.contains("policy drop") && !f.contains("dport 22") && !f.contains("echo-request"));
        let mut d = Document::parse(BASE, "d.ini").unwrap();
        d.layer(Document::parse("[startup]\nsshd = yes\n[firewall]\nping = yes\nallow = udp/27015-27030\n[remote]\nssh_port = 2200\n", "/config/system.ini").unwrap());
        let c = Config::from_doc(d).unwrap();
        let f = firewall(&c);
        assert!(f.contains("tcp dport 2200 accept comment \"SSH is on: [startup] sshd (/config/system.ini:2)\""));
        assert!(f.contains("udp dport 27015-27030 accept") && f.contains("icmp type echo-request accept"));
        assert!(!f.contains("5353"));
        let doc = Document::parse(&BASE.replace("sshd = no\n", "sshd = no\ndiscovery = yes\n").replace("[services.sshd]", "[services.discovery]\nexec = /usr/bin/avahi-daemon\n[services.sshd]"), "t.ini").unwrap();
        let f = firewall(&Config::from_doc(doc).unwrap());
        assert!(f.contains("udp dport 5353 accept comment \"Local network discovery is on"));
        assert!(f.contains(&format!("ip saddr {{ {LOCAL4} }} udp sport 3702 accept comment \"WS-Discovery answers from scanners")));
        // nft refuses a file with a comment over 128 bytes (the eleventh
        // update's first try left the firewall unloaded).
        for line in f.lines().filter(|l| l.contains("comment \"")) {
            let c = line.split("comment \"").nth(1).unwrap().trim_end_matches('"');
            assert!(c.len() <= 128, "{} bytes: {c}", c.len());
        }
        assert_eq!(nft_comment(&"é".repeat(100)).len(), 2 + 124 + 3);
    }

    #[test]
    fn dhcpcd_static() {
        let d = dhcpcd(&cfg("[network]\ndns = 9.9.9.9\n[network.eth0]\naddress = 10.0.0.5/8\ngateway = 10.0.0.1\n"));
        assert!(d.contains("static domain_name_servers=9.9.9.9"));
        assert!(d.contains("interface eth0\nstatic ip_address=10.0.0.5/8\nnodhcp\nnodhcp6\nstatic routers=10.0.0.1"));
    }
}
