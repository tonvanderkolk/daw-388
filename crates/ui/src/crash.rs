//! After a crash: at the next start the app offers the newest crash report once, to send by
//! e-mail (the user's own mail program, nothing goes out by itself), to read, or to leave.

use super::*;

/// Where crash reports go.
pub(crate) const SUPPORT_EMAIL: &str = "app-support@webdesignplus.nl";
/// A longer `mailto:` address is cut off by some mail programs (Outlook on Windows).
const MAIL_URL_LIMIT: usize = 1800;

/// A crash report in the logs folder, as the platform finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashReport {
    /// The report file.
    pub path: PathBuf,
    /// Its file name, remembered once the user has been asked.
    pub name: String,
    /// The head of the report: version, system, time, thread, panic and location.
    pub head: Vec<String>,
    /// The path to show, with the home folder as `~`.
    pub shown: String,
}

/// Percent-encode everything but letters, digits and `-._~`, so spaces, line breaks, commas,
/// `&` and `#` survive every mail program and Windows' `explorer`.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The `mailto:` address that opens a message with the head of the report, kept under the
/// limit by shortening the longest line.
pub(crate) fn mail_url(report: &CrashReport) -> String {
    let version = report.head.iter().find_map(|l| l.strip_prefix("Version: ")).unwrap_or(env!("CARGO_PKG_VERSION"));
    let subject = format!("DAW 388 {version} crash report");
    let mut lines: Vec<String> = report.head.clone();
    loop {
        let body = format!("{}\r\n\r\nPlease attach the full report: {}\r\n", lines.join("\r\n"), report.shown);
        let url = format!("mailto:{SUPPORT_EMAIL}?subject={}&body={}", encode(&subject), encode(&body));
        let Some(longest) = (0..lines.len()).max_by_key(|&i| lines[i].len()) else { return url };
        if url.len() <= MAIL_URL_LIMIT || lines[longest].chars().count() <= 40 {
            return url;
        }
        let keep = lines[longest].chars().count().saturating_sub(40).max(37);
        lines[longest] = lines[longest].chars().take(keep).collect::<String>() + "...";
    }
}

impl DawApp {
    /// Look for a crash report the user has not been asked about.
    pub(crate) fn startup_crash_check(&mut self) {
        let Some(report) = self.platform.pending_crash() else { return };
        if self.preferences.crash_seen.as_deref() != Some(report.name.as_str()) {
            log::info!("offering crash report {}", report.name);
            self.crash_offer = Some(report);
        }
    }

    /// The question after a crash; waits while another question is open.
    pub(crate) fn crash_dialog(&mut self, ctx: &egui::Context) {
        if self.pending.is_some() || self.confirm_simple || self.installed.is_some() {
            return;
        }
        if self.crash_offer.is_none() {
            return;
        }
        let mut answer = None;
        let response = skin::paper::paper_modal(ctx, "crash-report", "DAW 388 ran into a problem last time", 440.0, |ui| {
            ui.label(
                "A report was saved. Sending it helps fix the problem. It contains the version, your system and the last messages, no audio or project contents.",
            );
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(SUPPORT_EMAIL).strong()).selectable(true));
            ui.add_space(14.0);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), Layout::right_to_left(Align::Center), |ui| {
                if skin::paper::primary_button(ui, "Send by E-mail").clicked() {
                    answer = Some(CrashAnswer::Mail);
                }
                if skin::paper::plain_button(ui, "Show Report").clicked() {
                    answer = Some(CrashAnswer::Show);
                }
                if skin::paper::plain_button(ui, "Not Now").clicked() {
                    answer = Some(CrashAnswer::Later);
                }
            });
        });
        if answer.is_some() || response.should_close() {
            self.answer_crash(answer.unwrap_or(CrashAnswer::Later));
        }
    }

    /// Act on the answer and never ask about this report again.
    pub(crate) fn answer_crash(&mut self, answer: CrashAnswer) {
        let Some(report) = self.crash_offer.take() else { return };
        match answer {
            CrashAnswer::Mail => {
                self.platform.open_url(&mail_url(&report));
                if let Some(dir) = report.path.parent() {
                    self.platform.reveal(dir);
                }
                self.status = format!("Attach {} to the e-mail", report.name);
            }
            CrashAnswer::Show => self.platform.reveal(&report.path),
            CrashAnswer::Later => {}
        }
        self.preferences.crash_seen = Some(report.name);
        self.store_preferences();
    }

    /// Help, Show Log Folder.
    pub(crate) fn show_log_folder(&mut self) {
        match self.platform.logs_dir() {
            Some(dir) => self.platform.reveal(&dir),
            None => self.status = "There is no log folder".to_string(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CrashAnswer {
    Mail,
    Show,
    Later,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(panic: &str) -> CrashReport {
        CrashReport {
            path: PathBuf::from("/x/crash-2026-11-26-143012.txt"),
            name: "crash-2026-11-26-143012.txt".into(),
            head: vec![
                "DAW 388 crash report".into(),
                "Version: 0.40.0".into(),
                "System: Windows 11 (10.0.22631, x86_64)".into(),
                "Time: 2026-11-26 14:30:12 +01:00".into(),
                "Thread: <unnamed>".into(),
                format!("Panic: {panic}"),
                "Location: crates/engine/src/mixer.rs:412:17".into(),
            ],
            shown: r"~\AppData\Roaming\DAW 388\logs\crash-2026-11-26-143012.txt".into(),
        }
    }

    #[test]
    fn the_mail_address_is_encoded_for_every_mail_program() {
        let url = mail_url(&report("a & b # c, d é"));
        assert!(url.starts_with("mailto:app-support@webdesignplus.nl?subject=DAW%20388%200.40.0%20crash%20report&body="));
        assert!(url.contains("Panic%3A%20a%20%26%20b%20%23%20c%2C%20d%20%C3%A9%0D%0A"));
        assert!(url.contains("Please%20attach%20the%20full%20report%3A%20~%5CAppData"));
        assert!(!url.contains(' ') && !url.contains('+') && !url.contains(','));
        assert_eq!(url.matches('&').count(), 1, "only the separator between subject and body");
    }

    #[test]
    fn a_long_panic_is_shortened_to_stay_under_the_limit() {
        let url = mail_url(&report(&"x".repeat(3000)));
        assert!(url.len() <= MAIL_URL_LIMIT, "{} characters", url.len());
        assert!(url.contains("...%0D%0ALocation"), "the panic line is cut, the rest stays");
    }
}
