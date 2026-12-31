//! Accounts: the built-in system accounts plus the user accounts in
//! /config/accounts.ini, with password hashes in /config/passwords.ini.
//!
//! `/etc/passwd`, `/etc/group` and `/etc/shadow` are links into
//! /run/transom/etc, where these files are generated at every start and after
//! every account change, so standard programs (OpenSSH, ls, id) work as usual.

use std::path::Path;
use transom_ini::{Document, Entry, Error, Section};

pub const DEFAULTS: &str = "/usr/lib/transom/defaults/accounts.ini";
pub const ACCOUNTS: &str = "/config/accounts.ini";
pub const PASSWORDS: &str = "/config/passwords.ini";
pub const ETC: &str = "/run/transom/etc";
/// A system made to be copied (an appliance's disk) has this file and no
/// password for its administrator: whoever first opens a console chooses it
/// (docs/accounts.md, A system made to be copied).
pub const FIRST_START: &str = "/config/first-start";

/// The administrator still to be given a password at a copy's first start.
pub fn first_start(acc: &Accounts, passwords: &[(String, Password)]) -> Option<String> {
    let has = |a: &Account| passwords.iter().any(|(n, p)| *n == a.name && !p.hash.is_empty());
    (Path::new(FIRST_START).exists() && !acc.admins().any(has)).then(|| acc.admins().next().map(|a| a.name.clone())).flatten()
}
/// The account a live session uses while no user account exists.
pub const LIVE: &str = "live";
/// The group every limited account is in.
pub const LIMITED_GROUP: &str = "limited";
/// The shared Guest account (R13, `[guest] enabled`): limited, no password,
/// its folder emptied at every sign-out.
pub const GUEST: &str = "guest";
pub const GUEST_UID: u32 = 59_999;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Built-in: can't sign in.
    System,
    Administrator,
    Standard,
    /// Uses only installed programs, only at the desktop (R13,
    /// docs/accounts.md): never a shell (text console, SSH, Terminal).
    Limited,
    /// The passwordless live-session administrator.
    Live,
}

impl Role {
    pub fn word(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::Administrator => "administrator",
            Role::Standard => "standard",
            Role::Limited => "limited",
            Role::Live => "live administrator",
        }
    }

    /// Its value in accounts.ini (`role = ...`); only user accounts' roles
    /// are stored.
    pub fn key(self) -> &'static str {
        match self {
            Role::Administrator | Role::Live => "administrator",
            Role::Limited => "limited",
            Role::Standard | Role::System => "standard",
        }
    }

    /// A user account a person signs in with (not the live account).
    pub fn is_user(self) -> bool {
        matches!(self, Role::Administrator | Role::Standard | Role::Limited)
    }

    pub fn is_admin(self) -> bool {
        matches!(self, Role::Administrator | Role::Live)
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s.trim().to_ascii_lowercase().as_str() {
            "administrator" | "admin" => Some(Role::Administrator),
            "standard" => Some(Role::Standard),
            "limited" => Some(Role::Limited),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub full_name: String,
    pub role: Role,
    pub home: String,
    pub shell: String,
}

#[derive(Debug, Clone)]
pub struct GroupDef {
    pub name: String,
    pub gid: u32,
    pub members: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Accounts {
    pub system: Vec<Account>,
    pub users: Vec<Account>,
    pub groups: Vec<GroupDef>,
    /// True when no user account exists and the live account stands in.
    pub live: bool,
    /// Settings every user account gets.
    pub user_groups: Vec<String>,
    pub first_uid: u32,
    pub home_root: String,
    pub shell: String,
}

/// What went wrong reading the account files. With `blocked`, sign-in is
/// impossible until the file is fixed (no live account is offered either,
/// so a typo can never open a passwordless administrator).
pub struct Problem {
    pub error: Error,
    pub blocked: bool,
}

impl Accounts {
    pub fn all(&self) -> impl Iterator<Item = &Account> {
        self.system.iter().chain(self.users.iter())
    }

    pub fn find(&self, name: &str) -> Option<&Account> {
        self.all().find(|a| a.name == name)
    }

    pub fn by_uid(&self, uid: u32) -> Option<&Account> {
        self.all().find(|a| a.uid == uid)
    }

    pub fn admins(&self) -> impl Iterator<Item = &Account> {
        self.users.iter().filter(|a| a.role.is_admin())
    }

    /// The next free user ID.
    pub fn next_uid(&self) -> u32 {
        let mut uid = self.first_uid;
        while self.all().any(|a| a.uid == uid) || self.groups.iter().any(|g| g.gid == uid) {
            uid += 1;
        }
        uid
    }

    /// Loads the built-in accounts and, if it exists, /config/accounts.ini.
    pub fn load(defaults: &Path, users: Option<&Path>) -> Result<(Accounts, Option<Problem>), Error> {
        let base = Document::load(defaults)?;
        let mut acc = from_defaults(&base)?;
        let mut problem = None;
        match users.filter(|p| p.exists()) {
            Some(path) => match Document::load(path).and_then(|d| user_accounts(&d, &acc)) {
                Ok(list) => acc.users = list,
                Err(error) => problem = Some(Problem { error, blocked: true }),
            },
            None => {}
        }
        // The Guest account (R13), beside real accounts only (not the live one).
        if !acc.users.is_empty() && problem.is_none() && defaults == Path::new(DEFAULTS) && crate::guest().enabled && !acc.users.iter().any(|u| u.name == GUEST || u.uid == GUEST_UID) {
            acc.users.push(Account { name: GUEST.into(), uid: GUEST_UID, gid: GUEST_UID, full_name: "Guest".into(), role: Role::Limited, home: format!("{}/{GUEST}", acc.home_root), shell: acc.shell.clone() });
        }
        if acc.users.is_empty() && problem.is_none() {
            acc.live = true;
            let uid = acc.first_uid;
            acc.users.push(Account {
                name: LIVE.into(),
                uid,
                gid: uid,
                full_name: "Live session".into(),
                role: Role::Live,
                home: format!("{}/{LIVE}", acc.home_root),
                shell: acc.shell.clone(),
            });
        }
        // Each user has a private group of the same name and number, and is
        // a member of the shared user groups.
        let users = acc.users.clone();
        for u in &users {
            acc.groups.push(GroupDef { name: u.name.clone(), gid: u.gid, members: Vec::new() });
            for g in acc.user_groups.clone() {
                if let Some(def) = acc.groups.iter_mut().find(|d| d.name == g) {
                    def.members.push(u.name.clone());
                }
            }
            // Limited accounts are also in 'limited', which SSH refuses
            // (generate.rs) and the session's restrictions look for.
            if u.role == Role::Limited {
                if let Some(def) = acc.groups.iter_mut().find(|d| d.name == LIMITED_GROUP) {
                    def.members.push(u.name.clone());
                }
            }
        }
        Ok((acc, problem))
    }
}

fn from_defaults(doc: &Document) -> Result<Accounts, Error> {
    let empty = Section::empty();
    let users = doc.section("users").unwrap_or(&empty);
    let mut acc = Accounts {
        system: Vec::new(),
        users: Vec::new(),
        groups: Vec::new(),
        live: false,
        user_groups: users.get("groups").map(Entry::as_list).unwrap_or_default(),
        first_uid: users.get("first_uid").map(Entry::as_int).transpose()?.unwrap_or(1000) as u32,
        home_root: users.value("home").unwrap_or("/users").trim().to_string(),
        shell: users.value("shell").unwrap_or("/usr/bin/bash").trim().to_string(),
    };
    if let Some(g) = doc.section("groups") {
        for e in g.entries() {
            acc.groups.push(GroupDef { name: e.key.to_ascii_lowercase(), gid: id(e)?, members: Vec::new() });
        }
    }
    for (name, sec) in doc.sections_under("accounts") {
        let uid = id(sec.require("uid")?)?;
        let gid_entry = sec.get("gid");
        let gid = match gid_entry {
            Some(e) => id(e)?,
            None => uid,
        };
        // Its own group, named after it: a gid that is another group's
        // would give the account that group's rights (the StepHub account
        // was in the seat group this way until R12).
        let lname = name.to_ascii_lowercase();
        match acc.groups.iter().find(|g| g.gid == gid) {
            Some(g) if g.name != lname => {
                let what = format!("[accounts.{name}]'s group {gid} is the group '{}'; give it a gid of its own", g.name);
                return Err(gid_entry.unwrap_or(sec.require("uid")?).error(what));
            }
            Some(_) => {}
            None => acc.groups.push(GroupDef { name: lname.clone(), gid, members: Vec::new() }),
        }
        // A service account may be put in device groups (the sign-in
        // screen needs the seat and the graphics devices).
        for g in sec.get("groups").map(Entry::as_list).unwrap_or_default() {
            match acc.groups.iter_mut().find(|d| d.name == g) {
                Some(def) => def.members.push(name.to_ascii_lowercase()),
                None => return Err(sec.require("groups")?.error(format!("there is no group called '{g}'"))),
            }
        }
        acc.system.push(Account {
            name: name.to_ascii_lowercase(),
            uid,
            gid,
            full_name: sec.value("full_name").unwrap_or("").trim().to_string(),
            role: Role::System,
            home: sec.value("home").unwrap_or("/").trim().to_string(),
            shell: sec.value("shell").unwrap_or("/usr/bin/false").trim().to_string(),
        });
    }
    Ok(acc)
}

fn id(e: &Entry) -> Result<u32, Error> {
    let n = e.as_int()?;
    u32::try_from(n).map_err(|_| e.error(format!("'{}' must be a number from 0 to 4294967295", e.key)))
}

/// Whether `uid` is a limited account (R13): a local one, or a domain user
/// whose groups map to limited.
pub fn is_limited(uid: u32) -> bool {
    match Accounts::load(Path::new(DEFAULTS), Some(Path::new(ACCOUNTS))).ok().and_then(|(a, _)| a.by_uid(uid).map(|x| x.role)) {
        Some(r) => r == Role::Limited,
        None => domain_user(uid).is_some_and(|d| d.role == Role::Limited),
    }
}

/// A domain user (R13, docs/accounts.md, Domain accounts), as the system
/// sees them through winbind: name, numbers, home, shell, groups and the
/// role `[domain]` gives those groups.
#[derive(Debug, Clone)]
pub struct DomainUser {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
    pub groups: Vec<String>,
    pub role: Role,
}

/// Whether a user number is in the range domain users get.
pub fn is_domain_uid(uid: u32) -> bool {
    (crate::generate::DOMAIN_OTHER_IDS.0..=crate::generate::DOMAIN_IDS.1).contains(&uid)
}

/// Looks a domain user up by number, if the computer is in a domain.
pub fn domain_user(uid: u32) -> Option<DomainUser> {
    if !is_domain_uid(uid) {
        return None;
    }
    let pw = unsafe { libc::getpwuid(uid) };
    domain_user_from(pw)
}

/// Looks a domain user up by name (the name as typed at sign-in: `alice`,
/// or `CORP\alice`), if the computer is in a domain.
pub fn domain_user_named(name: &str) -> Option<DomainUser> {
    let n = std::ffi::CString::new(name).ok()?;
    let pw = unsafe { libc::getpwnam(n.as_ptr()) };
    domain_user_from(pw).filter(|u| is_domain_uid(u.uid))
}

fn domain_user_from(pw: *mut libc::passwd) -> Option<DomainUser> {
    if pw.is_null() {
        return None;
    }
    let s = |p: *const libc::c_char| if p.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned() };
    let (name, uid, gid, home, shell) = unsafe { (s((*pw).pw_name), (*pw).pw_uid, (*pw).pw_gid, s((*pw).pw_dir), s((*pw).pw_shell)) };
    if !is_domain_uid(uid) {
        return None;
    }
    let domain = crate::domain();
    if !domain.joined() {
        return None;
    }
    let groups = group_names(&name, gid);
    let role = domain.role_for(&groups);
    Some(DomainUser { name, uid, gid, home, shell, groups, role })
}

/// The names of a user's groups (primary and supplementary), through the
/// system's lookups (winbind for a domain user).
pub fn group_names(name: &str, gid: u32) -> Vec<String> {
    let Ok(n) = std::ffi::CString::new(name) else { return Vec::new() };
    let mut count: libc::c_int = 64;
    let mut gids = vec![0 as libc::gid_t; count as usize];
    if unsafe { libc::getgrouplist(n.as_ptr(), gid, gids.as_mut_ptr(), &mut count) } < 0 {
        gids = vec![0; count.max(0) as usize];
        if unsafe { libc::getgrouplist(n.as_ptr(), gid, gids.as_mut_ptr(), &mut count) } < 0 {
            return Vec::new();
        }
    }
    gids.truncate(count.max(0) as usize);
    gids.iter()
        .filter_map(|g| {
            let gr = unsafe { libc::getgrgid(*g) };
            (!gr.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr((*gr).gr_name) }.to_string_lossy().into_owned())
        })
        .collect()
}

/// Whether "installed programs only" applies to `uid` now: a limited
/// account, with `[limited] installed_programs_only` on (R13).
pub fn installed_only(uid: u32) -> bool {
    is_limited(uid) && crate::limited().installed_only
}

/// Tells authd's log what a limited account was refused (R13: a log of
/// refusals for IT, `transom log authd`). Best effort; never waits long.
pub fn note_refusal(what: &str) {
    use std::io::Write;
    if let Ok(mut s) = std::os::unix::net::UnixStream::connect(crate::proto::SOCKET) {
        let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(2)));
        let line: String = what.chars().filter(|c| *c != '\n' && *c != '\t').take(300).collect();
        let _ = crate::proto::send(&mut s, &["limited-refused", &line]);
        let _ = s.flush();
    }
}

/// Whether a name can be used for a new account.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn user_accounts(doc: &Document, base: &Accounts) -> Result<Vec<Account>, Error> {
    let mut users: Vec<Account> = Vec::new();
    for sec in doc.sections() {
        let Some(name) = sec.name.get(..9).filter(|p| p.eq_ignore_ascii_case("accounts.")).map(|_| &sec.name[9..]) else {
            return Err(sec.error(format!("unknown section [{}]; accounts are [accounts.NAME]", sec.name)));
        };
        if !valid_name(name) {
            return Err(sec.error(format!("account name '{name}' must start with a lower-case letter and use only a-z, 0-9, '-' and '_' (32 at most)")));
        }
        if name == LIVE || name == GUEST || base.system.iter().any(|a| a.name == name) || base.groups.iter().any(|g| g.name == name) {
            return Err(sec.error(format!("'{name}' is a built-in name and can't be an account")));
        }
        for e in sec.entries() {
            if !["full_name", "role", "uid"].iter().any(|k| k.eq_ignore_ascii_case(&e.key)) {
                return Err(e.error(format!("[{}] has no setting '{}' (known: full_name, role, uid)", sec.name, e.key)));
            }
        }
        let role_entry = sec.require("role")?;
        let role = Role::parse(&role_entry.value).ok_or_else(|| role_entry.error("role must be administrator, standard or limited"))?;
        let uid_entry = sec.require("uid")?;
        let uid = id(uid_entry)?;
        if !(base.first_uid..60000).contains(&uid) {
            return Err(uid_entry.error(format!("uid must be from {} to 59999", base.first_uid)));
        }
        if let Some(other) = users.iter().find(|u| u.uid == uid) {
            return Err(uid_entry.error(format!("uid {uid} is already used by '{}'", other.name)));
        }
        if base.groups.iter().any(|g| g.gid == uid) {
            return Err(uid_entry.error(format!("uid {uid} is already a built-in group's number")));
        }
        users.push(Account {
            name: name.to_string(),
            uid,
            gid: uid,
            full_name: sec.value("full_name").unwrap_or("").trim().replace(':', " "),
            role,
            home: format!("{}/{name}", base.home_root),
            shell: base.shell.clone(),
        });
    }
    Ok(users)
}

/// One stored password: the yescrypt hash and the day it was set.
#[derive(Debug, Clone)]
pub struct Password {
    pub hash: String,
    /// Days since 1970-01-01, as /etc/shadow counts them.
    pub changed: u64,
}

/// Reads /config/passwords.ini. A missing account means "no password set"
/// (that account can't sign in until one is set).
pub fn load_passwords(path: &Path) -> Result<Vec<(String, Password)>, Error> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let doc = Document::load(path)?;
    let mut out = Vec::new();
    for sec in doc.sections() {
        let hash = sec.require("hash")?.value.trim().to_string();
        if !hash.starts_with('$') || hash.contains([':', '\n']) {
            return Err(sec.require("hash")?.error("hash must be a crypt(3) hash such as $y$..."));
        }
        let changed = sec.get("changed").map(Entry::as_int).transpose()?.unwrap_or(0).max(0) as u64;
        out.push((sec.name.to_ascii_lowercase(), Password { hash, changed }));
    }
    Ok(out)
}

/// The contents of passwd, group and shadow.
pub fn generate(acc: &Accounts, passwords: &[(String, Password)]) -> (String, String, String) {
    let mut passwd = String::new();
    let mut shadow = String::new();
    for a in acc.all() {
        passwd.push_str(&format!("{}:x:{}:{}:{}:{}:{}\n", a.name, a.uid, a.gid, a.full_name, a.home, a.shell));
        let (hash, changed) = match a.role {
            // The hardware test image (docs/hardware-testing.md) lets root
            // sign in over SSH with its developer key: "*" has no password
            // either, but isn't "locked", which sshd refuses even for keys.
            Role::System if a.uid == 0 && std::path::Path::new(crate::HWTEST_ROOT_KEYS).exists() => ("*".to_string(), 0),
            Role::System => ("!*".to_string(), 0),
            Role::Live => (String::new(), 0),
            _ => match passwords.iter().find(|(n, _)| *n == a.name) {
                Some((_, p)) => (p.hash.clone(), p.changed),
                None => ("!".to_string(), 0),
            },
        };
        shadow.push_str(&format!("{}:{}:{}::::::\n", a.name, hash, changed));
    }
    let mut group = String::new();
    for g in &acc.groups {
        group.push_str(&format!("{}:x:{}:{}\n", g.name, g.gid, g.members.join(",")));
    }
    (passwd, group, shadow)
}

/// Writes the generated files into /run/transom/etc (shadow readable by root only).
pub fn write_etc(dir: &Path, acc: &Accounts, passwords: &[(String, Password)]) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    let (passwd, group, shadow) = generate(acc, passwords);
    for (name, text, mode) in [("passwd", passwd, 0o644), ("group", group, 0o644), ("shadow", shadow, 0o600)] {
        let tmp = dir.join(format!(".{name}.new"));
        std::fs::write(&tmp, text)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
        std::fs::rename(&tmp, dir.join(name))?;
    }
    Ok(())
}

/// Today as days since 1970 (for the "changed" date).
pub fn today() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULTS_INI: &str = "[users]\ngroups = users, audio\nfirst_uid = 1000\n[groups]\nroot = 0\naudio = 12\nusers = 100\n[accounts.root]\nuid = 0\nhome = /root\nshell = /usr/bin/bash\n";

    fn load(users: Option<&str>) -> (Accounts, Option<Problem>) {
        let dir = std::env::temp_dir().join(format!("transom-acc-{}-{}", std::process::id(), users.map_or(0, str::len)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("d.ini"), DEFAULTS_INI).unwrap();
        let up = users.map(|u| {
            std::fs::write(dir.join("u.ini"), u).unwrap();
            dir.join("u.ini")
        });
        Accounts::load(&dir.join("d.ini"), up.as_deref()).unwrap()
    }

    /// The real defaults: every service account is in a group of its own
    /// (until R12 StepHub's was the seat group's number, the game servers'
    /// the network group's).
    #[test]
    fn service_accounts_have_their_own_groups() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes/transom-init/files/usr/lib/transom/defaults/accounts.ini");
        let (a, p) = Accounts::load(&path, None).unwrap();
        assert!(p.is_none());
        let (passwd, group, _) = generate(&a, &[]);
        assert!(passwd.contains("stephub:x:91:93:") && group.contains("stephub:x:93:"));
        assert!(passwd.contains("gameservers:x:90:94:") && group.contains("gameservers:x:94:"));
        for acc in a.system.iter().filter(|x| x.uid != 0) {
            let g = a.groups.iter().find(|g| g.gid == acc.gid).unwrap();
            assert_eq!(g.name, acc.name, "{} is in the group {}", acc.name, g.name);
        }
        let mut gids: Vec<u32> = a.groups.iter().map(|g| g.gid).collect();
        gids.sort();
        let n = gids.len();
        gids.dedup();
        assert_eq!(gids.len(), n, "two groups share a gid");
    }

    #[test]
    fn shared_gid_refused() {
        let dir = std::env::temp_dir().join(format!("transom-acc-gid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("d.ini"), "[users]\nfirst_uid = 1000\n[groups]\nroot = 0\nseat = 91\n[accounts.root]\nuid = 0\n[accounts.svc]\nuid = 91\n").unwrap();
        let Err(e) = Accounts::load(&dir.join("d.ini"), None) else { panic!("a shared gid was accepted") };
        let e = e.to_string();
        assert!(e.contains("is the group 'seat'"), "{e}");
    }

    #[test]
    fn live_when_no_users() {
        let (a, p) = load(None);
        assert!(p.is_none() && a.live);
        assert_eq!(a.users[0].name, "live");
        let (passwd, group, shadow) = generate(&a, &[]);
        assert!(passwd.contains("live:x:1000:1000:Live session:/users/live:/usr/bin/bash"));
        assert!(group.contains("audio:x:12:live") && group.contains("live:x:1000:"));
        assert!(shadow.contains("root:!*:") && shadow.contains("live::"));
    }

    #[test]
    fn users_and_passwords() {
        let (a, p) = load(Some("[accounts.robin]\nrole = administrator\nuid = 1000\nfull_name = Robin\n[accounts.kid]\nrole = standard\nuid = 1001\n"));
        assert!(p.is_none() && !a.live);
        assert_eq!(a.admins().count(), 1);
        assert_eq!(a.next_uid(), 1002);
        let pw = vec![("robin".to_string(), Password { hash: "$y$abc".into(), changed: 20000 })];
        let (_, _, shadow) = generate(&a, &pw);
        assert!(shadow.contains("robin:$y$abc:20000:") && shadow.contains("kid:!:"));
    }

    #[test]
    fn limited_accounts() {
        let dir = std::env::temp_dir().join(format!("transom-acc-lim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("d.ini"), DEFAULTS_INI.replace("users = 100\n", "users = 100\nlimited = 95\n")).unwrap();
        std::fs::write(dir.join("u.ini"), "[accounts.robin]\nrole = administrator\nuid = 1000\n[accounts.kid]\nrole = Limited\nuid = 1001\n").unwrap();
        let (a, p) = Accounts::load(&dir.join("d.ini"), Some(&dir.join("u.ini"))).unwrap();
        assert!(p.is_none());
        let kid = a.find("kid").unwrap();
        assert_eq!(kid.role, Role::Limited);
        assert!(!kid.role.is_admin() && kid.role.is_user());
        assert_eq!(kid.role.key(), "limited");
        let (_, group, _) = generate(&a, &[]);
        assert!(group.contains("limited:x:95:kid\n"), "{group}");
        assert!(group.contains("users:x:100:robin,kid\n"), "{group}");
    }

    #[test]
    fn broken_file_blocks_and_never_goes_live() {
        let (a, p) = load(Some("[accounts.robin]\nrole = boss\nuid = 1000\n"));
        assert!(p.unwrap().blocked && !a.live && a.users.is_empty());
        let (_, p) = load(Some("[accounts.root]\nrole = standard\nuid = 1000\n"));
        assert!(p.is_some());
        let (_, p) = load(Some("[accounts.a]\nrole = standard\nuid = 1000\n[accounts.b]\nrole = standard\nuid = 1000\n"));
        assert!(p.unwrap().error.message.contains("already used"));
    }
}
