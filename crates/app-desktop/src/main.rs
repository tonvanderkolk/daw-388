//! Desktop entry point of DAW 388: cpal audio output (CoreAudio on macOS, WASAPI on Windows),
//! native file dialogs, the preferences file and the eframe window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod app_delegate;
mod audio;
mod crash;
#[cfg(target_os = "macos")]
mod install;
mod logging;
mod midi;

use audio::{Output, SilentClock};
use cpal::traits::HostTrait;
use daw388_engine::EngineHandle;
use daw388_ui::{DawApp, DeviceInfo, Fetch, MidiMessage, OutputInfo, OutputRequest, Platform};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The new version to start once this one has quit (after an install).
type Relaunch = Arc<Mutex<Option<PathBuf>>>;

/// The PDF manual that comes with the app.
const MANUAL: &str = "DAW 388 Manual.pdf";

struct Desktop {
    host: cpal::Host,
    /// Kept alive while the output plays; dropping it closes the stream.
    output: Option<Output>,
    midi: midi::MidiHub,
    relaunch: Relaunch,
}

impl Desktop {
    fn new(ctx: &eframe::egui::Context, relaunch: Relaunch) -> Self {
        Self { host: cpal::default_host(), output: None, midi: midi::MidiHub::new(ctx.clone()), relaunch }
    }
}

/// Move files to the Trash (Recycle Bin on Windows).
fn move_to_trash(paths: &[PathBuf]) -> Result<(), String> {
    // On macOS through its own file manager: the Finder way asks the user to let DAW 388
    // control the Finder.
    #[cfg(target_os = "macos")]
    let context = {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut context = trash::TrashContext::default();
        context.set_delete_method(DeleteMethod::NsFileManager);
        context
    };
    #[cfg(not(target_os = "macos"))]
    let context = trash::TrashContext::default();
    context.delete_all(paths).map_err(|e| e.to_string())
}

impl Platform for Desktop {
    fn midi_poll(&mut self) -> Vec<MidiMessage> {
        self.midi.poll()
    }

    fn midi_inputs(&self) -> Vec<String> {
        self.midi.inputs()
    }

    fn midi_send(&mut self, port: &str, bytes: &[u8]) {
        self.midi.send(port, bytes);
    }

    fn midi_outputs_connected(&mut self) -> Vec<String> {
        self.midi.take_connected()
    }

    fn output_devices(&mut self) -> Vec<DeviceInfo> {
        self.host.output_devices().map(|ds| ds.filter_map(|d| audio::describe(&d, true)).collect()).unwrap_or_default()
    }

    fn input_devices(&mut self) -> Vec<DeviceInfo> {
        self.host.input_devices().map(|ds| ds.filter_map(|d| audio::describe(&d, false)).collect()).unwrap_or_default()
    }

    fn default_output_device(&mut self) -> Option<String> {
        self.host.default_output_device().as_ref().and_then(audio::device_name)
    }

    fn open_output(&mut self, request: &OutputRequest) -> Result<(EngineHandle, OutputInfo), String> {
        // Close the old stream first: some systems allow only one open stream per device.
        self.output = None;
        let (handle, info, output) = audio::open(&self.host, request)?;
        self.output = Some(output);
        Ok((handle, info))
    }

    fn open_silent(&mut self, sample_rate: u32) -> EngineHandle {
        self.output = None;
        let (handle, clock) = SilentClock::start(sample_rate);
        self.output = Some(Output::Silent { _clock: clock });
        handle
    }

    fn output_lost(&mut self) -> bool {
        self.output.as_ref().is_some_and(Output::lost)
    }

    fn preferences_path(&self) -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("DAW 388").join("settings.json"))
    }

    fn pick_audio_files(&mut self, multiple: bool) -> Vec<PathBuf> {
        let dialog = rfd::FileDialog::new().add_filter("Audio (WAV, AIFF)", &daw388_ui::AUDIO_EXTENSIONS).set_title("Load audio");
        if multiple { dialog.pick_files().unwrap_or_default() } else { dialog.pick_file().into_iter().collect() }
    }

    fn pick_project_to_open(&mut self) -> Option<PathBuf> {
        // A `.daw388` package once the app is installed (macOS then shows it as one document);
        // until then, or for projects from before 0.24.0, the project.json inside.
        rfd::FileDialog::new()
            .add_filter("DAW 388 project", &[daw388_project::session::PROJECT_EXTENSION, "json"])
            .set_title("Open project")
            .pick_file()
    }

    fn pick_project_location(&mut self, suggested_name: &str) -> Option<PathBuf> {
        // The chosen name becomes the project package, `Name.daw388`; a typed extension is replaced.
        let path = rfd::FileDialog::new().set_title("Save project as").set_file_name(suggested_name).save_file()?;
        Some(daw388_project::session::package_path(&path))
    }

    fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }

    fn reveal(&mut self, dir: &Path) {
        let opener = if cfg!(target_os = "windows") { "explorer" } else { "open" };
        if let Err(e) = std::process::Command::new(opener).arg(dir).spawn() {
            log::warn!("cannot show {}: {e}", dir.display());
        }
    }

    fn open_url(&mut self, url: &str) {
        // `explorer` hands a URL to the default browser on Windows, as `open` does on macOS.
        let opener = if cfg!(target_os = "windows") { "explorer" } else { "open" };
        if let Err(e) = std::process::Command::new(opener).arg(url).spawn() {
            log::warn!("cannot open {url}: {e}");
        }
    }

    fn trash(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        move_to_trash(paths)
    }

    #[cfg(target_os = "macos")]
    fn installer(&self) -> Option<daw388_ui::Install> {
        install::can_install().then(|| {
            Box::new(|version: &str, progress: &std::sync::atomic::AtomicU32| {
                install::install(version, progress, |old| move_to_trash(&[old.to_path_buf()]))
            }) as daw388_ui::Install
        })
    }

    fn pending_crash(&mut self) -> Option<daw388_ui::CrashReport> {
        crash::newest(&logging::logs_dir()?, dirs::home_dir().as_deref())
    }

    fn logs_dir(&self) -> Option<PathBuf> {
        logging::logs_dir()
    }

    fn relaunch_on_exit(&mut self, app: Option<PathBuf>) {
        if let Ok(mut slot) = self.relaunch.lock() {
            *slot = app;
        }
    }

    fn fetcher(&self) -> Option<Fetch> {
        Some(Box::new(|url| {
            let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(10))).build().into();
            agent
                .get(url)
                .header("User-Agent", concat!("DAW388/", env!("CARGO_PKG_VERSION")))
                .header("Accept", "application/vnd.github+json")
                .call()
                .map_err(|e| e.to_string())?
                .body_mut()
                .read_to_string()
                .map_err(|e| e.to_string())
        }))
    }

    fn manual(&self) -> Option<PathBuf> {
        // In the app's Resources on macOS, next to the program on Windows (see build.yml).
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        let path = if cfg!(target_os = "macos") { dir.join("../Resources").join(MANUAL) } else { dir.join(MANUAL) };
        path.is_file().then_some(path)
    }

    fn spawn(&mut self, job: Box<dyn FnOnce() + Send>) {
        if let Err(e) = std::thread::Builder::new().name("daw388-load".into()).spawn(job) {
            log::error!("cannot start a loader thread: {e}");
        }
    }

    fn spawn_service(&mut self, job: Box<dyn FnOnce() + Send>) {
        if let Err(e) = std::thread::Builder::new().name("daw388-recorder".into()).spawn(job) {
            log::error!("cannot start the recording writer: {e}");
        }
    }

    #[cfg(target_os = "macos")]
    fn pointer_in_window(&mut self) -> Option<[f32; 2]> {
        app_delegate::pointer_in_window()
    }

    fn temp_dir(&self) -> PathBuf {
        std::env::temp_dir().join("daw388-takes")
    }
}

struct DesktopApp {
    app: DawApp,
    /// macOS asked to quit (logging out, restarting) and waits for the answer.
    #[cfg(target_os = "macos")]
    awaiting_terminate: bool,
    /// A Ctrl-click that became a right-click, until its release.
    #[cfg(target_os = "macos")]
    ctrl_click: bool,
}

impl eframe::App for DesktopApp {
    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, _ctx: &eframe::egui::Context, raw_input: &mut eframe::egui::RawInput) {
        daw388_ui::ctrl_click_as_right_click(raw_input, &mut self.ctrl_click);
    }

    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        {
            self.app.open_documents(app_delegate::take_opened());
            if app_delegate::take_terminate_request() {
                self.app.request_quit();
                self.awaiting_terminate = true;
            }
        }
        self.app.ui(ui);
        #[cfg(target_os = "macos")]
        if self.awaiting_terminate
            && let Some(quit) = self.app.quit_answer()
        {
            self.awaiting_terminate = false;
            app_delegate::reply_to_terminate(quit);
        }
    }
}

fn main() -> eframe::Result {
    // The log goes to a file as well, and a panic leaves a report for the next start.
    let home = dirs::home_dir();
    let logs = logging::init(logging::logs_dir(), home.clone());
    let system = crash::system_description();
    log::info!("DAW 388 {} on {system}", env!("CARGO_PKG_VERSION"));
    crash::install(logging::logs_dir(), system, home);
    if logs.is_none() {
        log::warn!("no log file: another DAW 388 may be running, or the settings folder is not writable");
    }
    test_panic();
    let options = eframe::NativeOptions {
        // winit's default macOS menu quits with Cmd+Q through `terminate:`, which ends the app
        // without a close request and so skips the "save changes?" question. Without that menu,
        // Cmd+Q reaches the UI, which asks first.
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
        })),
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("DAW 388")
            .with_inner_size([1680.0, 950.0])
            .with_min_inner_size([720.0, 480.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    // A project folder or project.json on the command line opens it; audio files go onto tracks 1 to 8.
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    // The Finder does not use the command line: a double-clicked project arrives as an open
    // event. Logging out or restarting asks the app delegate whether the app may quit.
    #[cfg(target_os = "macos")]
    app_delegate::install();
    let relaunch: Relaunch = Arc::default();
    let for_app = Arc::clone(&relaunch);
    let result = eframe::run_native(
        "DAW 388",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "macos")]
            app_delegate::set_context(&cc.egui_ctx);
            let mut app = DawApp::new(&cc.egui_ctx, Box::new(Desktop::new(&cc.egui_ctx, for_app)));
            app.open_arguments(files);
            Ok(Box::new(DesktopApp {
                app,
                #[cfg(target_os = "macos")]
                awaiting_terminate: false,
                #[cfg(target_os = "macos")]
                ctrl_click: false,
            }))
        }),
    );
    // After an install: start the new version now that this one is gone.
    #[cfg(target_os = "macos")]
    if let Some(app) = relaunch.lock().ok().and_then(|mut slot| slot.take()) {
        install::launch(&app);
    }
    result
}

/// Development builds only: `DAW388_TEST_PANIC=main` or `=thread` panics on purpose, to try the
/// crash report.
fn test_panic() {
    if !cfg!(debug_assertions) {
        return;
    }
    match std::env::var("DAW388_TEST_PANIC").as_deref() {
        Ok("main") => panic!("test panic in the main thread (DAW388_TEST_PANIC)"),
        Ok("thread") => {
            let _ = std::thread::Builder::new()
                .name("daw388-test".into())
                .spawn(|| panic!("test panic in a thread (DAW388_TEST_PANIC)"))
                .map(std::thread::JoinHandle::join);
        }
        _ => {}
    }
}
