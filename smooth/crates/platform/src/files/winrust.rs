//! Asks WinRust's `rs.exe --serve` NTFS/ReFS MFT search service over `\\.\pipe\rs-search-<D>`,
//! mirroring WinRust's own pipe trust verification (`SYSTEM` or `Administrators` owner SID).
use super::{of_use, words, Hit};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows::Win32::Security::{IsWellKnownSid, WinBuiltinAdministratorsSid, WinLocalSystemSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID};

const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
const ERROR_PIPE_BUSY: i32 = 231;
const PIPE_RETRIES: usize = 8;
const PIPE_RETRY_DELAY: Duration = Duration::from_millis(5);

/// `None` when no trusted `rs.exe --serve` pipe is running, so Smooth falls back to Everything / Windows Search.
pub fn search(query: &str, max: usize) -> Option<Vec<Hit>> {
    let q = format_query(query);
    if q.is_empty() || max == 0 {
        return None;
    }
    let mut answered = false;
    let mut raw = String::new();
    for drive in crate::stats::fixed() {
        if let Some(reply) = ask_drive(drive, &q) {
            answered = true;
            if !reply.is_empty() {
                raw.push_str(&reply);
                if !raw.ends_with('\n') {
                    raw.push('\n');
                }
            }
        }
    }
    answered.then(|| parse_reply(&raw, &q, max))
}

fn format_query(query: &str) -> String {
    if query.contains(['\\', '/', '?', '*']) {
        return String::new();
    }
    words(query).collect::<Vec<_>>().join(" ")
}

fn ask_drive(drive: char, q: &str) -> Option<String> {
    let name = format!(r"\\.\pipe\rs-search-{}", drive.to_ascii_uppercase());
    let mut attempt = 0;
    let mut pipe = loop {
        match OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(&name) {
            Ok(p) => break p,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempt < PIPE_RETRIES => {
                attempt += 1;
                thread::sleep(PIPE_RETRY_DELAY);
            }
            Err(_) => return None,
        }
    };
    if !trusted(&pipe) {
        return None;
    }
    if pipe.write_all(q.as_bytes()).is_err() {
        return None;
    }
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() >= 512 * 1024 {
                    break;
                }
            }
            Err(e) if matches!(e.raw_os_error(), Some(109 | 233)) => break,
            Err(_) => break,
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Only accept pipes owned by `SYSTEM` or `Administrators` so an untrusted user process cannot spoof results.
fn trusted(pipe: &File) -> bool {
    unsafe {
        let mut owner = PSID::default();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let status = GetSecurityInfo(HANDLE(pipe.as_raw_handle()), SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut owner), None, None, None, Some(&mut sd));
        if status.0 != 0 {
            return false;
        }
        let ok = IsWellKnownSid(owner, WinLocalSystemSid).as_bool() || IsWellKnownSid(owner, WinBuiltinAdministratorsSid).as_bool();
        if !sd.0.is_null() {
            let _ = LocalFree(Some(HLOCAL(sd.0)));
        }
        ok
    }
}

fn parse_reply(reply: &str, query: &str, max: usize) -> Vec<Hit> {
    parse_reply_with(reply, query, max, |p| Path::new(p).is_dir())
}

fn parse_reply_with(reply: &str, query: &str, max: usize, mut is_dir: impl FnMut(&str) -> bool) -> Vec<Hit> {
    let q = query.to_ascii_lowercase();
    let mut paths: Vec<&str> = reply
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('\u{1}') && Path::new(l).is_absolute() && of_use(l))
        .collect();
    paths.sort_by_key(|p| {
        let name = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        let rank = if name == q {
            0u8
        } else if name.starts_with(&q) {
            1
        } else {
            2
        };
        (rank, name.len(), p.len())
    });
    let mut hits = Vec::with_capacity(max.min(paths.len()));
    for path in paths {
        if hits.iter().any(|h: &Hit| h.path.eq_ignore_ascii_case(path)) {
            continue;
        }
        if let Some(name) = Path::new(path).file_name().and_then(|n| n.to_str()) {
            hits.push(Hit { name: name.into(), path: path.into(), folder: is_dir(path) });
            if hits.len() >= max {
                break;
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_action_rows_and_ranks_exact_matches_first() {
        let reply = "\u{1}calc\t2\nC:\\Users\\me\\AppData\\Local\\report.txt\nD:\\Docs\\my_report_2026.pdf\nC:\\Work\\report\nC:\\Work\\report\n";
        let hits = parse_reply_with(reply, "report", 4, |p| p.ends_with("report"));
        assert_eq!(
            hits,
            vec![
                Hit { name: "report".into(), path: r"C:\Work\report".into(), folder: true },
                Hit { name: "my_report_2026.pdf".into(), path: r"D:\Docs\my_report_2026.pdf".into(), folder: false },
            ]
        );
    }

    #[test]
    fn rejects_path_separators_and_wildcards() {
        assert_eq!(format_query("  foo   bar "), "foo bar");
        for q in [r"a\b", "a/b", "a*b", "a?b"] {
            assert!(format_query(q).is_empty(), "{q}");
        }
    }
}
