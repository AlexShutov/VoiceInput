use crate::config::Config;
use anyhow::{Context, Result, anyhow};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current epoch time in milliseconds (UTC).
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Generate a random base64url token (>= 32 bytes entropy, no padding).
pub fn generate_token() -> String {
    let mut buf = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn tokens_missing(cfg: &Config) -> bool {
    [
        &cfg.auth.puck_token,
        &cfg.auth.client_token,
        &cfg.auth.hermes_token,
    ]
    .iter()
    .any(|t| t.is_empty() || *t == "REPLACE_ME")
}

pub fn fill_missing_tokens(cfg: &mut Config) {
    if cfg.auth.puck_token.is_empty() || cfg.auth.puck_token == "REPLACE_ME" {
        cfg.auth.puck_token = generate_token();
    }
    if cfg.auth.client_token.is_empty() || cfg.auth.client_token == "REPLACE_ME" {
        cfg.auth.client_token = generate_token();
    }
    if cfg.auth.hermes_token.is_empty() || cfg.auth.hermes_token == "REPLACE_ME" {
        cfg.auth.hermes_token = generate_token();
    }
}

/// Constant-time byte comparison.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Atomic write: write tmp in same directory, fsync file, rename, fsync dir.
pub fn atomic_write(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("path {} has no parent", path.display()))?;
    fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow!("invalid file name"))?;
    let tmp = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
    {
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)
            .with_context(|| format!("open tmp {}", tmp.display()))?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    if mode != 0 {
        let _ = fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(mode));
    }
    fs::rename(&tmp, path).with_context(|| format!("rename tmp to {}", path.display()))?;
    if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// Compute SHA-256 of a file streaming in 1 MiB chunks.
pub fn sha256_file(path: &Path) -> Result<(String, u64)> {
    let mut f = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((hex::encode(hasher.finalize()), total))
}

pub fn sha256_bytes(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

/// CRC32 (IEEE) for manual helpers/tests.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Free bytes available on the filesystem containing `path` (best effort).
pub fn free_disk_bytes(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c.as_ptr(), &mut stat) };
    if rc == 0 {
        Some(stat.f_bavail as u64 * stat.f_frsize as u64)
    } else {
        None
    }
}

/// HTML escape text for FTS snippets (before inserting <mark> markers).
pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Local date/time parts for user-facing daily folders and transcript log:
/// (YYYY-MM-DD, HHMMSS, "YYYY-MM-DD HH:MM:SS"). Uses the host local timezone.
pub fn local_date_time_parts(ms: u64) -> (String, String, String) {
    let secs = (ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r writes into the valid tm struct and does not retain pointers.
    let ok = unsafe { !libc::localtime_r(&secs, &mut tm).is_null() };
    if !ok {
        let utc = utc_date_string(ms);
        let date = utc[..10].to_string();
        let hms = utc[11..13].to_string() + &utc[14..16] + &utc[17..19];
        let stamp = format!("{} {}", &utc[..10], &utc[11..19]);
        return (date, hms, stamp);
    }
    let year = tm.tm_year + 1900;
    let month = tm.tm_mon + 1;
    let day = tm.tm_mday;
    let hour = tm.tm_hour;
    let minute = tm.tm_min;
    let second = tm.tm_sec;
    let date = format!("{year:04}-{month:02}-{day:02}");
    let hms = format!("{hour:02}{minute:02}{second:02}");
    let stamp = format!("{date} {hour:02}:{minute:02}:{second:02}");
    (date, hms, stamp)
}

/// Format epoch ms as simple ISO-ish UTC date for manifest/logs (no chrono dep).
pub fn utc_date_string(ms: u64) -> String {
    let secs = ms / 1000;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // civil_from_days (Howard Hinnant)
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_entropy_and_charset() {
        let t = generate_token();
        assert!(t.len() >= 43);
        assert!(
            t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_ne!(t, generate_token());
    }

    #[test]
    fn ct_eq_works() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }

    #[test]
    fn atomic_write_roundtrip() {
        let dir = std::env::temp_dir().join(format!("voiceinput-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("file.toml");
        atomic_write(&p, b"hello", 0o600).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"hello");
        atomic_write(&p, b"world", 0o600).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"world");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crc32_known() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn date_epoch() {
        assert_eq!(utc_date_string(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_date_string(1_767_225_600_000), "2026-01-01T00:00:00Z");
    }

    #[test]
    fn local_date_time_parts_format() {
        let (date, hms, stamp) = local_date_time_parts(1_767_225_600_000);
        assert_eq!(date.len(), 10);
        assert_eq!(hms.len(), 6);
        assert_eq!(stamp.len(), 19);
        assert_eq!(
            stamp,
            format!("{date} {}:{}:{}", &hms[..2], &hms[2..4], &hms[4..6])
        );
        assert!(date.chars().all(|c| c.is_ascii_digit() || c == '-'));
        assert!(hms.chars().all(|c| c.is_ascii_digit()));
    }
}
