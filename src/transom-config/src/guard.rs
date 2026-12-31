//! transom-guard (docs/security.md): the ransomware tripwire and File
//! history. Its socket takes one request per connection, a line of
//! tab-separated words, and answers with lines ending in a lone `.`
//! (`watch` keeps the connection and sends events as they happen).

/// The guard's socket (open to every account; it checks who asks).
pub const SOCKET: &str = "/run/transom/guard.sock";
/// The guard's state: the tripwire's events and allowed programs.
pub const STATE: &str = "/config/security/guard.ini";
/// The backup drive's key, when it is encrypted (root's only).
pub const BACKUP_KEY: &str = "/config/security/backup.key";
/// Where the backup drive is mounted while it is used (root's only).
pub const MOUNT: &str = "/run/transom/guard/backup";
/// The folder on the backup drive that holds File history.
pub const HISTORY: &str = "Transom File History";
/// The filesystem label the backup drive gets when it is formatted.
pub const LABEL: &str = "TRANSOM-BACKUP";
