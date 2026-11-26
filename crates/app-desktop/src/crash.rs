//! Crash reports: a panic writes `crash-<time>.txt` to the logs folder with the version, the
//! system, the panic, a backtrace and the last log lines. At the next start the app offers to
//! send the newest one by e-mail (see `daw388_ui::crash`). Nothing is sent by itself.

use crate::logging;
use std::path::{Path, PathBuf};

/// How many crash reports stay in the logs folder.
const KEEP: usize = 10;
/// Crash reports are `crash-2026-11-26-143012.txt`.
const PREFIX: &str = "crash-";
const SUFFIX: &str = ".txt";

/// Everything a report holds.
pub struct ReportInfo {
    pub version: String,
    pub system: String,
    pub time: String,
    pub thread: String,
    pub message: String,
    pub location: String,
    pub backtrace: String,
    /// `None`: the log was busy when the panic came.
    pub log_lines: Option<Vec<String>>,
}

/// The text of a report. The head (up to the first empty line) is what the e-mail shows.
pub fn format_report(info: &ReportInfo) -> String {
    let mut text = format!(
        "DAW 388 crash report\nVersion: {}\nSystem: {}\nTime: {}\nThread: {}\nPanic: {}\nLocation: {}\n\nBacktrace:\n{}\n\nLast log lines:\n",
        info.version,
        info.system,
        info.time,
        info.thread,
        info.message.replace('\n', " "),
        info.location,
        info.backtrace.trim_end()
    );
    match &info.log_lines {
        Some(lines) if !lines.is_empty() => {
            for line in lines {
                text.push_str(line);
                text.push('\n');
            }
        }
        Some(_) => text.push_str("(none)\n"),
        None => text.push_str("(the log was busy when the problem came)\n"),
    }
    text
}

/// Set the panic hook: write a report to `dir`, then do what the default hook does.
pub fn install(dir: Option<PathBuf>, system: String, home: Option<PathBuf>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dir) = &dir {
            write_report(dir, &system, home.as_deref(), info);
        }
        previous(info);
    }));
}

/// Write the report for this panic; every error is ignored, the hook must not fail itself.
fn write_report(dir: &Path, system: &str, home: Option<&Path>, info: &std::panic::PanicHookInfo) {
    let now = chrono::Local::now();
    let message = info.payload_as_str().unwrap_or("(no message)");
    let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
    let thread = std::thread::current().name().unwrap_or("<unnamed>").to_string();
    let time = now.format("%Y-%m-%d %H:%M:%S").to_string();
    logging::try_raw(&format!("{time} PANIC [{thread}] {}: {}", location, logging::anonymize(message, home)));
    let report = ReportInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        system: system.to_string(),
        time: now.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
        thread,
        message: logging::anonymize(message, home),
        location,
        backtrace: logging::anonymize(&std::backtrace::Backtrace::force_capture().to_string(), home),
        log_lines: logging::try_recent(),
    };
    let _ = std::fs::create_dir_all(dir);
    let stamp = now.format("%Y-%m-%d-%H%M%S").to_string();
    let mut path = dir.join(format!("{PREFIX}{stamp}{SUFFIX}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{PREFIX}{stamp}-{n}{SUFFIX}"));
        n += 1;
    }
    let _ = std::fs::write(&path, format_report(&report));
    prune(dir, KEEP);
}

/// The crash reports in `dir`, oldest first (their names sort by time).
fn reports(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(PREFIX) && n.ends_with(SUFFIX)))
        .collect();
    found.sort();
    found
}

/// Keep only the newest `keep` reports.
fn prune(dir: &Path, keep: usize) {
    let all = reports(dir);
    for old in all.iter().take(all.len().saturating_sub(keep)) {
        let _ = std::fs::remove_file(old);
    }
}

/// The newest crash report in `dir`, as the UI offers it.
pub fn newest(dir: &Path, home: Option<&Path>) -> Option<daw388_ui::CrashReport> {
    let path = reports(dir).pop()?;
    let name = path.file_name()?.to_str()?.to_string();
    let text = std::fs::read_to_string(&path).ok()?;
    let head = text.lines().take_while(|l| !l.is_empty()).map(str::to_string).collect();
    let shown = logging::anonymize(&path.display().to_string(), home);
    Some(daw388_ui::CrashReport { path, name, head, shown })
}

/// The system for the log and the reports: `macOS 15.1 (aarch64)`, `Windows 11 (10.0.22631,
/// x86_64)`, or just the system and the processor when the version cannot be found.
pub fn system_description() -> String {
    let arch = std::env::consts::ARCH;
    #[cfg(target_os = "macos")]
    {
        let version = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        match version {
            Some(v) => format!("macOS {v} ({arch})"),
            None => format!("macOS ({arch})"),
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window flashing up in a windowed app.
        let output = std::process::Command::new("cmd")
            .args(["/C", "ver"])
            .creation_flags(0x0800_0000)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        windows_name(output.as_deref().unwrap_or(""), arch)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        format!("{} ({arch})", std::env::consts::OS)
    }
}

/// `Windows 11 (10.0.22631, x86_64)` from the output of `ver`, in any language: the first
/// number like 10.0.22631; build 22000 and up is Windows 11.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_name(ver: &str, arch: &str) -> String {
    let number = ver.split(|c: char| !(c.is_ascii_digit() || c == '.')).find(|part| {
        let parts: Vec<&str> = part.split('.').collect();
        parts.len() >= 3 && parts.iter().all(|p| !p.is_empty())
    });
    let Some(number) = number else { return format!("Windows ({arch})") };
    let build: u32 = number.split('.').nth(2).and_then(|b| b.parse().ok()).unwrap_or(0);
    let name = if build >= 22000 { "Windows 11" } else { "Windows 10" };
    format!("{name} ({number}, {arch})")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> ReportInfo {
        ReportInfo {
            version: "0.39.0".into(),
            system: "macOS 15.1 (aarch64)".into(),
            time: "2026-11-26 14:30:12 +01:00".into(),
            thread: "<unnamed>".into(),
            message: "index out of bounds".into(),
            location: "crates/engine/src/mixer.rs:412:17".into(),
            backtrace: "   0: daw388::main\n".into(),
            log_lines: Some(vec!["line one".into(), "line two".into()]),
        }
    }

    #[test]
    fn a_report_has_a_head_the_backtrace_and_the_log() {
        let text = format_report(&info());
        let head: Vec<&str> = text.lines().take_while(|l| !l.is_empty()).collect();
        assert_eq!(head[0], "DAW 388 crash report");
        assert_eq!(head[1], "Version: 0.39.0");
        assert_eq!(head[5], "Panic: index out of bounds");
        assert_eq!(head[6], "Location: crates/engine/src/mixer.rs:412:17");
        assert!(text.contains("Backtrace:\n   0: daw388::main\n"));
        assert!(text.ends_with("Last log lines:\nline one\nline two\n"));
        let busy = format_report(&ReportInfo { log_lines: None, ..info() });
        assert!(busy.contains("(the log was busy"));
        let multiline = format_report(&ReportInfo { message: "a\nb".into(), ..info() });
        assert!(multiline.contains("Panic: a b\n"), "the head stays one line per field");
    }

    #[test]
    fn only_the_newest_ten_reports_stay_and_the_newest_is_offered() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        for day in 10..22 {
            let text = format_report(&ReportInfo { message: format!("day {day}"), ..info() });
            std::fs::write(dir.path().join(format!("crash-2026-11-{day}-120000.txt")), text).unwrap_or_else(|e| panic!("{e}"));
        }
        std::fs::write(dir.path().join("daw388.log"), "").unwrap_or_else(|e| panic!("{e}"));
        prune(dir.path(), KEEP);
        let left = reports(dir.path());
        assert_eq!(left.len(), 10);
        assert!(left[0].ends_with("crash-2026-11-12-120000.txt"));
        assert!(dir.path().join("daw388.log").exists(), "the log is not a report");
        let newest = newest(dir.path(), None).unwrap_or_else(|| panic!("a report"));
        assert_eq!(newest.name, "crash-2026-11-21-120000.txt");
        assert!(newest.head.contains(&"Panic: day 21".to_string()));
        assert_eq!(newest.head.len(), 7);
    }

    #[test]
    fn no_reports_no_offer() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        assert!(newest(dir.path(), None).is_none());
        assert!(newest(&dir.path().join("missing"), None).is_none());
    }

    #[test]
    fn the_windows_version_comes_from_ver_in_any_language() {
        let en = "\r\nMicrosoft Windows [Version 10.0.22631.4460]\r\n";
        assert_eq!(windows_name(en, "x86_64"), "Windows 11 (10.0.22631.4460, x86_64)");
        let nl = "\r\nMicrosoft Windows [versie 10.0.19045.5131]\r\n";
        assert_eq!(windows_name(nl, "x86_64"), "Windows 10 (10.0.19045.5131, x86_64)");
        assert_eq!(windows_name("", "aarch64"), "Windows (aarch64)");
    }
}
