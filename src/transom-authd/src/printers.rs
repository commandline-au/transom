//! Printers for everyone (docs/hardware.md, Printing; Settings' Printers
//! page): authd runs CUPS's own administration tools as root, which is the
//! only account CUPS lets change printers (SystemGroup root). Printing and
//! cancelling one's own jobs need none of this.
//!
//! Printers are added driverless (`-m everywhere`: CUPS asks the printer
//! what it can do and writes its PPD), and kept in /config/cups.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use transom_config::printers;

/// lpadmin asks the printer itself (IPP) while adding it; a printer that
/// doesn't answer is given up on after this.
const ADD_TIMEOUT: Duration = Duration::from_secs(90);
const TIMEOUT: Duration = Duration::from_secs(30);

/// A printer's name from a request: Transom's safe set.
pub fn name_arg(s: &str) -> Result<String, String> {
    if !printers::valid_name(s) {
        return Err(format!("'{s}' isn't a printer name (letters, digits, '_', '-' and '.', up to 64)"));
    }
    Ok(s.to_string())
}

/// A job as cancel takes it: PRINTER-NUMBER or NUMBER.
pub fn job_arg(s: &str) -> Result<String, String> {
    let (printer, id) = match s.rsplit_once('-') {
        Some((p, id)) => (Some(p), id),
        None => (None, s),
    };
    if id.is_empty() || id.len() > 10 || !id.chars().all(|c| c.is_ascii_digit()) || printer.is_some_and(|p| !printers::valid_name(p)) {
        return Err(format!("'{s}' isn't a print job (PRINTER-NUMBER, as lpstat -o lists them)"));
    }
    Ok(s.to_string())
}

/// Free text for a printer's description or location: one line, no
/// control characters, at most 127 characters (CUPS's limit).
pub fn text_arg(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(127).collect::<String>().trim().to_string()
}

/// Runs a CUPS tool, giving up after `limit`; its messages are the error.
fn tool(prog: &str, args: &[&str], limit: Duration) -> Result<String, String> {
    let mut child = Command::new(prog).args(args).env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{prog}: {e}"))?;
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("the printer didn't answer within {} seconds (is it switched on, and on this network?)", limit.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut text = String::new();
    if let Some(mut o) = child.stdout.take() {
        let _ = o.read_to_string(&mut text);
    }
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut text);
    }
    let text = text.lines().map(|l| l.trim_start_matches(&format!("{}: ", prog.rsplit('/').next().unwrap_or(prog))).to_string()).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n");
    if status.success() { Ok(text) } else { Err(if text.is_empty() { format!("{prog} ended with {status}") } else { text }) }
}

pub fn describe_add(name: &str, uri: &str, default: bool) -> String {
    format!("add the printer {name} ({uri}) for everyone{}", if default { ", as the default printer" } else { "" })
}

pub fn add(name: &str, uri: &str, default: bool, info: &str, location: &str) -> Result<String, String> {
    let mut args = vec!["-p", name, "-E", "-v", uri, "-m", "everywhere", "-o", "printer-is-shared=false"];
    if !info.is_empty() {
        args.extend(["-D", info]);
    }
    if !location.is_empty() {
        args.extend(["-L", location]);
    }
    tool("/usr/bin/lpadmin", &args, ADD_TIMEOUT).map_err(|e| format!("{name} wasn't added: {e}"))?;
    if default {
        tool("/usr/bin/lpadmin", &["-d", name], TIMEOUT).map_err(|e| format!("{name} was added, but isn't the default: {e}"))?;
    }
    Ok(format!("Added the printer {name}{}.", if default { ", the default printer" } else { "" }))
}

pub fn remove(name: &str) -> Result<String, String> {
    if name == printers::PRINT_TO_PDF {
        return Err("Print to PDF is part of Transom and can't be removed".into());
    }
    tool("/usr/bin/lpadmin", &["-x", name], TIMEOUT)?;
    Ok(format!("Removed the printer {name}."))
}

pub fn set_default(name: &str) -> Result<String, String> {
    tool("/usr/bin/lpadmin", &["-d", name], TIMEOUT)?;
    Ok(format!("{name} is the default printer."))
}

/// Paused: jobs are still taken, and wait (as Windows' "Pause printing").
pub fn pause(name: &str, pause: bool) -> Result<String, String> {
    if pause {
        tool("/usr/bin/cupsdisable", &["-r", "Paused by an administrator", name], TIMEOUT)?;
        Ok(format!("{name} is paused: jobs wait until it is resumed."))
    } else {
        tool("/usr/bin/cupsenable", &[name], TIMEOUT)?;
        tool("/usr/bin/cupsaccept", &[name], TIMEOUT)?;
        Ok(format!("{name} prints again."))
    }
}

/// Anyone's job (one's own needs no administrator: cancel JOB).
pub fn cancel(job: &str) -> Result<String, String> {
    tool("/usr/bin/cancel", &[job], TIMEOUT)?;
    Ok(format!("Cancelled the print job {job}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        assert!(job_arg("Test_Printer-12").is_ok());
        assert!(job_arg("12").is_ok());
        for bad in ["", "-1", "x-", "a b-1", "Test-12x", "1-2-3x"] {
            assert!(job_arg(bad).is_err(), "{bad}");
        }
        assert!(name_arg("Office").is_ok());
        assert!(name_arg("-x").is_err());
        assert_eq!(text_arg(" Shelf\nby the door "), "Shelfby the door");
    }
}
