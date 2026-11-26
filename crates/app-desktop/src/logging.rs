//! The log: every `log::` line goes to stderr, to `logs/daw388.log` in the settings folder and to
//! a buffer with the last lines for a crash report. The home folder is written as `~` everywhere,
//! so the file can be sent along without the user's name in it.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, TryLockError};

/// The log file in the logs folder, and the one before it.
pub const LOG_FILE: &str = "daw388.log";
pub const OLD_LOG_FILE: &str = "daw388.old.log";
/// Above this size the log moves to `daw388.old.log` and starts again.
const LOG_LIMIT: u64 = 1024 * 1024;
/// How many of the last lines a crash report gets.
pub const RECENT_LINES: usize = 200;

/// The logs folder in the settings folder (next to `settings.json`).
pub fn logs_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("DAW 388").join("logs"))
}

/// Replace every form of the home folder with `~`: as it is, with `/` or `\`, with `\\?\` in
/// front (Windows) and in any case. Only whole folder names: `/Users/ton` stays in `/Users/tony`.
pub fn anonymize(text: &str, home: Option<&Path>) -> String {
    let Some(home) = home.and_then(Path::to_str).map(|h| h.trim_end_matches(['/', '\\'])) else {
        return text.to_string();
    };
    if home.len() < 2 {
        return text.to_string();
    }
    let mut forms = vec![
        home.to_string(),
        home.replace('\\', "/"),
        home.replace('/', "\\"),
        format!("\\\\?\\{}", home.replace('/', "\\")),
        format!("//?/{}", home.replace('\\', "/")),
    ];
    forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    forms.dedup();
    let mut text = text.to_string();
    for form in &forms {
        text = replace_folder(&text, form);
    }
    text
}

/// Replace `folder` (any ASCII case) by `~` where it is followed by a separator or nothing that
/// could continue a name.
fn replace_folder(text: &str, folder: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let needle = folder.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(found) = lower[from..].find(&needle) {
        let start = from + found;
        let end = start + needle.len();
        let continues = text[end..].chars().next().is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
        out.push_str(&text[from..start]);
        out.push_str(if continues { &text[start..end] } else { "~" });
        from = end;
    }
    out.push_str(&text[from..]);
    out
}

/// Where the lines go, apart from stderr.
pub struct Sink {
    /// The log file and its path, when it could be opened.
    file: Option<(File, PathBuf)>,
    written: u64,
    limit: u64,
    recent: VecDeque<String>,
    /// The line written last without its time, and how often it came again since.
    last: Option<String>,
    repeats: u32,
}

impl Sink {
    /// Open the log in `dir`: an existing log becomes `daw388.old.log` first. When that or the
    /// opening fails (no rights, or another DAW 388 has the file open) there is no file.
    pub fn open(dir: Option<&Path>, limit: u64) -> Self {
        let file = dir.and_then(|dir| {
            std::fs::create_dir_all(dir).ok()?;
            let path = dir.join(LOG_FILE);
            Some((start_file(&path)?, path))
        });
        Self { file, written: 0, limit, recent: VecDeque::new(), last: None, repeats: 0 }
    }

    /// Whether the lines also go to a file.
    pub fn has_file(&self) -> bool {
        self.file.is_some()
    }

    /// Take one line: `key` is the line without its time, so the same message right after
    /// another is written once, followed by how often it came again.
    pub fn line(&mut self, time: &str, key: &str) {
        if self.last.as_deref() == Some(key) {
            self.repeats += 1;
            return;
        }
        if self.repeats > 0 {
            let note = format!("{time} (previous line repeated {} more times)", self.repeats);
            self.push(note);
        }
        self.repeats = 0;
        self.last = Some(key.to_string());
        self.push(format!("{time} {key}"));
    }

    /// Write a line straight away, without folding repeats (the panic line).
    pub fn raw(&mut self, line: &str) {
        self.push(line.to_string());
    }

    /// The last lines, oldest first.
    pub fn recent(&self) -> Vec<String> {
        self.recent.iter().cloned().collect()
    }

    fn push(&mut self, line: String) {
        if let Some((file, path)) = &mut self.file {
            if writeln!(file, "{line}").is_ok() {
                self.written += line.len() as u64 + 1;
            }
            if self.written > self.limit {
                let path = path.clone();
                self.file = start_file(&path).map(|file| (file, path));
                self.written = 0;
            }
        }
        if self.recent.len() == RECENT_LINES {
            self.recent.pop_front();
        }
        self.recent.push_back(line);
    }
}

/// Move an existing log aside to `daw388.old.log` and create a new one.
fn start_file(path: &Path) -> Option<File> {
    if path.exists() {
        let old = path.with_file_name(OLD_LOG_FILE);
        std::fs::rename(path, &old).ok()?;
    }
    File::create(path).ok()
}

/// The logger: the filter of env_logger (`RUST_LOG`, else `info,symphonia=warn`), the lines to
/// stderr and the sink.
struct Logger {
    filter: env_logger::Logger,
    home: Option<PathBuf>,
    sink: Mutex<Sink>,
}

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        self.filter.enabled(metadata)
    }

    fn log(&self, record: &log::Record) {
        if !self.filter.matches(record) {
            return;
        }
        let thread = std::thread::current();
        let key = format!(
            "{:<5} [{}] {}: {}",
            record.level(),
            thread.name().unwrap_or("<unnamed>"),
            record.target(),
            anonymize(&record.args().to_string(), self.home.as_deref())
        );
        let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        eprintln!("{time} {key}");
        self.sink.lock().unwrap_or_else(|e| e.into_inner()).line(&time, &key);
    }

    fn flush(&self) {}
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

/// Start logging to stderr and, when there is a logs folder, to `daw388.log` in it. Gives the
/// logs folder when the log file could be opened.
pub fn init(dir: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let filter = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,symphonia=warn")).build();
    let level = filter.filter();
    let sink = Sink::open(dir.as_deref(), LOG_LIMIT);
    let has_file = sink.has_file();
    let logger = LOGGER.get_or_init(|| Logger { filter, home, sink: Mutex::new(sink) });
    if log::set_logger(logger).is_ok() {
        log::set_max_level(level);
    }
    dir.filter(|_| has_file)
}

/// The last log lines for a crash report; `None` when the log is busy (the panic came while a
/// line was being written), so the panic hook never waits.
pub fn try_recent() -> Option<Vec<String>> {
    let logger = LOGGER.get()?;
    match logger.sink.try_lock() {
        Ok(sink) => Some(sink.recent()),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner().recent()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Add a line to the log file from the panic hook, if the log is free.
pub fn try_raw(line: &str) {
    let Some(logger) = LOGGER.get() else { return };
    let sink = match logger.sink.try_lock() {
        Ok(sink) => Some(sink),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    };
    if let Some(mut sink) = sink {
        sink.raw(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymize_finds_every_form_of_the_home_folder() {
        let mac = Some(Path::new("/Users/ton"));
        assert_eq!(anonymize("/Users/ton/Music/a.daw388", mac), "~/Music/a.daw388");
        assert_eq!(anonymize("at /users/TON/x", mac), "at ~/x");
        assert_eq!(anonymize("/Users/tony/x", mac), "/Users/tony/x", "another user stays");
        assert_eq!(anonymize("/Users/ton", mac), "~");
        let win = Some(Path::new(r"C:\Users\Ton"));
        assert_eq!(anonymize(r"C:\Users\Ton\Documents\x.wav", win), r"~\Documents\x.wav");
        assert_eq!(anonymize("C:/Users/Ton/x", win), "~/x");
        assert_eq!(anonymize(r"\\?\C:\Users\Ton\OneDrive\x", win), r"~\OneDrive\x");
        assert_eq!(anonymize(r"c:\users\ton\x", win), r"~\x");
        assert_eq!(anonymize("/Users/ton/x", None), "/Users/ton/x");
    }

    #[test]
    fn the_sink_keeps_the_last_lines_and_folds_repeats() {
        let mut sink = Sink::open(None, LOG_LIMIT);
        assert!(!sink.has_file());
        for i in 0..250 {
            sink.line("t", &format!("line {i}"));
        }
        let recent = sink.recent();
        assert_eq!(recent.len(), RECENT_LINES);
        assert_eq!(recent[0], "t line 50");
        for _ in 0..5 {
            sink.line("t", "stream error");
        }
        sink.line("t", "next");
        let recent = sink.recent();
        let n = recent.len();
        assert_eq!(recent[n - 3], "t stream error");
        assert_eq!(recent[n - 2], "t (previous line repeated 4 more times)");
        assert_eq!(recent[n - 1], "t next");
    }

    #[test]
    fn the_log_moves_aside_at_the_start_and_above_the_limit() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(dir.path().join(LOG_FILE), "last session\n").unwrap_or_else(|e| panic!("{e}"));
        let mut sink = Sink::open(Some(dir.path()), 100);
        assert!(sink.has_file());
        let old = std::fs::read_to_string(dir.path().join(OLD_LOG_FILE)).unwrap_or_default();
        assert_eq!(old, "last session\n");
        for i in 0..10 {
            sink.line("t", &format!("a long enough line number {i}"));
        }
        let now = std::fs::read_to_string(dir.path().join(LOG_FILE)).unwrap_or_default();
        assert!(now.len() < 100, "started again above the limit: {now:?}");
        let old = std::fs::read_to_string(dir.path().join(OLD_LOG_FILE)).unwrap_or_default();
        assert!(old.contains("a long enough line number"), "the full log moved aside");
    }

    #[test]
    fn without_a_usable_folder_the_sink_still_keeps_lines() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let blocked = dir.path().join("file");
        std::fs::write(&blocked, "").unwrap_or_else(|e| panic!("{e}"));
        let mut sink = Sink::open(Some(&blocked), LOG_LIMIT);
        assert!(!sink.has_file());
        sink.line("t", "still here");
        assert_eq!(sink.recent(), vec!["t still here".to_string()]);
    }
}
