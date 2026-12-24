//! Minimal log file (no dependencies): one line per event, appended and flushed on every write
//! so nothing is lost when the process dies. Rotates to `<name>.old` above 1 MiB.
//! The panic hook writes the message, location, thread and a backtrace.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_BYTES: u64 = 1 << 20;

static LOG_PATH: OnceLock<Mutex<PathBuf>> = OnceLock::new();

/// Start logging to `path` (rotating an oversized old log first).
pub fn init(path: PathBuf) {
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = fs::rename(&path, path.with_extension("log.old"));
    }
    let _ = LOG_PATH.set(Mutex::new(path));
}

pub fn path() -> Option<PathBuf> {
    LOG_PATH.get().and_then(|m| m.lock().ok().map(|p| p.clone()))
}

pub fn write(level: &str, msg: &str) {
    let Some(m) = LOG_PATH.get() else { return };
    // A poisoned lock (panic while logging) must not stop later logging.
    let path = match m.lock() {
        Ok(p) => p.clone(),
        Err(e) => e.into_inner().clone(),
    };
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    // The log names files that were opened: on Linux and macOS only the owner reads it.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    if let Ok(mut f) = options.open(path) {
        let mut text = format!("{} {level:<5} {}\n", timestamp(), msg.trim_end());
        if text.len() > 64 * 1024 {
            text.truncate(64 * 1024);
            text.push('\n');
        }
        let _ = f.write_all(text.as_bytes());
        let _ = f.flush();
    }
}

pub fn info(msg: &str) {
    write("INFO", msg);
}

pub fn warn(msg: &str) {
    write("WARN", msg);
}

pub fn error(msg: &str) {
    write("ERROR", msg);
}

/// Install a panic hook that logs the panic (message, location, thread, backtrace) and then
/// calls `after` (for example to show a dialog). Without `RUST_BACKTRACE` set, the backtrace is
/// still captured; names appear only if the matching `.pdb` is next to the executable.
pub fn install_panic_hook(after: fn(&str)) {
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("<unnamed>");
        let loc = info.location().map_or_else(|| "unknown location".to_owned(), |l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let payload = info.payload();
        let msg = payload.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "non-string panic payload".to_owned());
        let bt = std::backtrace::Backtrace::force_capture();
        let line = format!("thread '{name}' panicked at {loc}: {msg}\n{bt}");
        write("PANIC", &line);
        after(&format!("{msg}\n({loc})"));
    }));
}

/// "2026-12-10 08:15:02.123Z" (UTC, no time-zone database needed).
pub fn timestamp() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    format_utc(d.as_secs() as i64, d.subsec_millis())
}

fn format_utc(secs: i64, ms: u32) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{ms:03}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_formatting_matches_known_dates() {
        assert_eq!(format_utc(0, 0), "1970-01-01 00:00:00.000Z");
        assert_eq!(format_utc(1_000_000_000, 5), "2001-09-09 01:46:40.005Z");
        assert_eq!(format_utc(1_781_049_600 + 3_661, 0), "2026-06-10 01:01:01.000Z");
        assert_eq!(format_utc(951_782_400, 0), "2000-02-29 00:00:00.000Z");
    }
}
