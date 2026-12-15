//! A small log file (`%LOCALAPPDATA%\Seekr\seekr.log`) so problems can be diagnosed, plus a panic hook
//! that records crashes. Nothing here is ever sent anywhere.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn path() -> PathBuf {
    crate::config::data_dir().join("seekr.log")
}

/// "2026-12-15 20:31:07" (UTC) from Unix seconds.
fn timestamp(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // civil-from-days (Howard Hinnant)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn write(level: &str, msg: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path()) {
        let _ = writeln!(f, "{} {level:5} {msg}", timestamp(secs));
    }
}

pub fn info(msg: &str) {
    write("INFO", msg);
}

pub fn error(msg: &str) {
    write("ERROR", msg);
}

/// Start a fresh log when the old one got large and record panics from now on.
pub fn init() {
    if std::fs::metadata(path()).is_ok_and(|m| m.len() > 1_000_000) {
        let _ = std::fs::rename(path(), path().with_extension("log.old"));
    }
    info(&format!("Seekr {} started", crate::VERSION));
    std::panic::set_hook(Box::new(|p| {
        let where_ = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let what = p.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        error(&format!("panic at {where_}: {what}"));
    }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn timestamps_are_calendar_correct() {
        assert_eq!(super::timestamp(0), "1970-01-01 00:00:00");
        assert_eq!(super::timestamp(1_000_000_000), "2001-09-09 01:46:40");
        assert_eq!(super::timestamp(1_781_999_999), "2026-06-20 23:59:59");
        assert_eq!(super::timestamp(1_797_000_000), "2026-12-11 14:40:00");
        assert_eq!(super::timestamp(951_782_400), "2000-02-29 00:00:00"); // leap day
    }
}
