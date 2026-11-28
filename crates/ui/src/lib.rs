//! The egui interface of DAW 388. Platform-specific parts (audio devices, file dialogs) come in
//! through the [`Platform`] trait, so the same UI can later run in the browser.

mod bounce;
mod console;
mod content;
mod crash;
mod deck;
mod drawer;
mod edit;
mod export;
mod help;
mod history;
mod link;
mod midi;
mod midi_targets;
mod recording;
mod skin;
mod sources;
mod timeline;
mod update;

use daw388_engine::{
    ChannelParams, Command, EQ_DEFAULTS, EchoParams, EchoSync, EngineHandle, EqBand, Listen, Meter, MixerParams, MonitorMode,
    MonitorParams, Motion, PITCH_RANGE, PlateParams, RecMode, RtnParams, Source, Speed, TRACKS, TapeKind, TapeParams, TrackAudio,
    TransportStyle,
};
use daw388_project::export::{BitDepth, ExportFormat};
use daw388_project::peaks::Peaks;
use daw388_project::preferences::{self, Preferences};
use daw388_project::regions::{Clipboard, Region, SourceId, Unresolved, track_end};
use daw388_project::session::{self, PROJECT_FILE};
use daw388_project::{
    Backup, BandEntry, ChannelEntry, ChannelSource, EchoSyncEntry, EditorSettings, EqEntry, KindEntry, ListenSwitch, MeterSwitch,
    MetronomeSettings, MixerEntry, MonSwitch, MonitorEntry, MonoClip, ProjectSettings, RegionToSave, RepeatMode, Routing, SpeedEntry,
    TapeMode, TapeSettings, TrackToSave, TransportSettings,
};
use egui::{Align, Color32, CornerRadius, Frame, Key, KeyboardShortcut, Layout, Margin, Modifiers, RichText, Sense, Stroke, Ui, vec2};
use export::{ExportJob, ExportTrack, Progress, StemKind};
use history::History;
use recording::{StoredTake, TakeDone, WriterEvent};
use skin::keys::{self, KeyCap, KeyColour, Symbol};
pub(crate) use skin::palette;
use sources::Sources;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

pub use crash::CrashReport;
pub use daw388_project::AUDIO_EXTENSIONS;
pub use midi::MidiMessage;

/// On the Mac a Ctrl-click is a right-click (for the MIDI menu); egui only knows the secondary
/// button. Turns a primary press with Ctrl (and without Cmd) into a secondary one, and its release
/// too. `held` remembers a press that was turned, for its release.
pub fn ctrl_click_as_right_click(raw: &mut egui::RawInput, held: &mut bool) {
    for event in &mut raw.events {
        if let egui::Event::PointerButton { button, pressed, modifiers, .. } = event
            && *button == egui::PointerButton::Primary
        {
            if *pressed && modifiers.ctrl && !modifiers.mac_cmd {
                *button = egui::PointerButton::Secondary;
                *held = true;
            } else if !*pressed && *held {
                *button = egui::PointerButton::Secondary;
                *held = false;
            }
        }
    }
}
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// An audio output device and what it offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    /// Standard sample rates the device can run at.
    pub sample_rates: Vec<u32>,
    /// Smallest and largest buffer size in frames, when the device says.
    pub buffer_range: Option<(u32, u32)>,
    /// Most channels the device offers.
    pub channels: u16,
}

/// Which output to open and how.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutputRequest {
    /// `None`: the system's default device.
    pub device: Option<String>,
    /// `None`: the device's own rate.
    pub sample_rate: Option<u32>,
    /// `None`: the device's default buffer.
    pub buffer_frames: Option<u32>,
    /// The input device to record from, opened at the output's rate; `None`: no input.
    pub input_device: Option<String>,
}

/// The input that was opened with the output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputInfo {
    pub device: String,
    pub channels: u16,
}

/// The output that was actually opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputInfo {
    pub device: String,
    pub sample_rate: u32,
    /// `None` when the device chose the buffer size itself.
    pub buffer_frames: Option<u32>,
    /// Interface channels of the output (AUX and EFF can use 3 and up).
    pub channels: u16,
    pub input: Option<InputInfo>,
    /// Why the requested input could not be opened.
    pub input_error: Option<String>,
}

/// A take saved in the project, back from the background job.
struct ComposeResult {
    track: usize,
    /// The project it was made in; a take for another project is not placed.
    project_generation: u64,
    /// Where it starts on the tape, in seconds (latency-corrected).
    start: f64,
    outcome: Result<StoredTake, String>,
}

/// A track rendered for the engine.
struct RenderDone {
    track: usize,
    generation: u64,
    rate: u32,
    audio: Arc<TrackAudio>,
}

/// A file chosen for a track, placed at `start` (seconds) once its source has loaded.
struct PendingImport {
    source: SourceId,
    track: usize,
    start: f64,
    /// Files dropped together share a group: one undo step.
    group: Option<u64>,
    /// LOAD on a linked pair: stereo over both tracks, mono on both.
    pair: bool,
}

/// Buffer sizes offered in the settings, when the device allows them.
const BUFFER_SIZES: [u32; 7] = [32, 64, 128, 256, 512, 1024, 2048];
/// Seconds between checks whether the chosen device is back.
const DEVICE_CHECK_EVERY: f64 = 2.0;
/// Sample rate of the silent clock when no rate was chosen.
const SILENT_RATE: u32 = 48_000;

/// Fetches a web address and gives its text, or why it could not.
pub type Fetch = Box<dyn FnOnce(&str) -> Result<String, String> + Send>;
/// Downloads, checks and installs the given version in place of this app, on a background
/// thread, counting its progress from 0 to 1000; gives the path of the installed app.
pub type Install = Box<dyn FnOnce(&str, &std::sync::atomic::AtomicU32) -> Result<PathBuf, String> + Send>;

/// What the UI needs from the platform it runs on.
pub trait Platform {
    /// The available audio output devices.
    fn output_devices(&mut self) -> Vec<DeviceInfo>;
    /// The available audio input devices.
    fn input_devices(&mut self) -> Vec<DeviceInfo>;
    /// Name of the default output device, if there is one.
    fn default_output_device(&mut self) -> Option<String>;
    /// Open an output and return the engine that now feeds it. A named device that is missing is
    /// an error; the UI chooses the fallback.
    fn open_output(&mut self, request: &OutputRequest) -> Result<(EngineHandle, OutputInfo), String>;
    /// Run an engine in real time without any sound output, so the transport keeps working.
    fn open_silent(&mut self, sample_rate: u32) -> EngineHandle;
    /// The open output's device went away since it was opened.
    fn output_lost(&mut self) -> bool;
    /// Where app-wide preferences are kept, if anywhere.
    fn preferences_path(&self) -> Option<PathBuf>;
    /// Ask the user for one or more audio files.
    fn pick_audio_files(&mut self, multiple: bool) -> Vec<PathBuf>;
    /// Ask the user for a project to open (its folder or its `project.json`).
    fn pick_project_to_open(&mut self) -> Option<PathBuf>;
    /// Ask the user where to save a project. Returns the project folder to create or reuse.
    fn pick_project_location(&mut self, suggested_name: &str) -> Option<PathBuf>;
    /// Ask the user for a folder (where exports go).
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf>;
    /// Show a folder in the Finder or Explorer, or open a document in its app.
    fn reveal(&mut self, dir: &Path);
    /// The PDF manual that comes with the app, when it is there (not in a development build).
    fn manual(&self) -> Option<PathBuf>;
    /// Open a web page in the default browser.
    fn open_url(&mut self, url: &str);
    /// Something that fetches a web address and gives its text, to run on a background thread;
    /// `None` where the platform cannot (the update check then does nothing).
    fn fetcher(&self) -> Option<Fetch>;
    /// Something that installs a new version in place of this app (macOS, signed builds in an
    /// app bundle); `None` where the user downloads it from the release page.
    fn installer(&self) -> Option<Install> {
        None
    }
    /// Start this app (the new version) once this one has quit; `None` forgets it again.
    fn relaunch_on_exit(&mut self, _app: Option<PathBuf>) {}
    /// The newest crash report in the logs folder, asked about before or not.
    fn pending_crash(&mut self) -> Option<CrashReport> {
        None
    }
    /// The folder with the log and the crash reports.
    fn logs_dir(&self) -> Option<PathBuf> {
        None
    }
    /// Move files to the Trash (Recycle Bin on Windows), so they can still be brought back.
    fn trash(&mut self, paths: &[PathBuf]) -> Result<(), String>;
    /// Run slow work (decoding and resampling audio) away from the UI thread.
    fn spawn(&mut self, job: Box<dyn FnOnce() + Send>);
    /// Run work that lasts as long as an engine (the recording writer) on its own thread.
    fn spawn_service(&mut self, job: Box<dyn FnOnce() + Send>);
    /// A folder for temporary files (takes while they are being recorded).
    fn temp_dir(&self) -> PathBuf;
    /// Where the mouse is in the window, in points from the top left of its content. Only asked
    /// while files are dragged over the window, which then gets no mouse events; `None` where the
    /// platform cannot tell (dropped files then go to the track clicked last).
    fn pointer_in_window(&mut self) -> Option<[f32; 2]> {
        None
    }
    /// MIDI that came in since the last call, from every input.
    fn midi_poll(&mut self) -> Vec<midi::MidiMessage> {
        Vec::new()
    }
    /// The MIDI inputs there are now, for Settings.
    fn midi_inputs(&self) -> Vec<String> {
        Vec::new()
    }
    /// Send bytes to the MIDI output with this name, if there is one.
    fn midi_send(&mut self, _port: &str, _bytes: &[u8]) {}
    /// The names of MIDI outputs that got connected (or connected again) since the last call.
    /// Whatever was sent to them before did not arrive, so feedback is sent again.
    fn midi_outputs_connected(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// A source decoded (or resampled) in the background.
struct LoadResult {
    source: SourceId,
    generation: u64,
    outcome: Result<Loaded, String>,
    /// The rate of `Loaded::at_rate`.
    rate: u32,
}

/// A source as loaded in the background.
struct Loaded {
    clip: Arc<MonoClip>,
    /// The samples at the engine's rate.
    at_rate: Arc<Vec<f32>>,
    /// The overview for drawing; a resample keeps the one it has.
    peaks: Option<Arc<Peaks>>,
    /// A stereo file's channels, written as two mono files.
    split: Option<[PathBuf; 2]>,
}

/// The drawer: what is saved with the project, and what is not.
#[derive(Default)]
struct EditorState {
    settings: EditorSettings,
    /// The time at the left edge of the lanes, in seconds.
    scroll: f64,
    /// Selected regions as (track, index).
    selection: Vec<(usize, usize)>,
    /// A stretch over all tracks, from and to in seconds.
    range: Option<(f64, f64)>,
    clipboard: Option<Clipboard>,
    /// What the mouse is doing.
    drag: Option<drawer::Drag>,
    /// The track whose name is being edited, the text so far, and whether to ask for focus.
    renaming: Option<(usize, String, bool)>,
    /// The track dropped files go to when the mouse position is unknown: the one clicked last.
    target: usize,
    /// While files are dragged over the drawer: the track and time they would land on.
    drop_at: Option<(usize, f64)>,
    /// The zoom drawn last, for − and + while the whole song is shown.
    shown_zoom: f64,
    /// The group of the last drop and its note about files that found no track.
    drop_note: Option<(u64, String)>,
}

fn style_of(mode: RepeatMode) -> TransportStyle {
    match mode {
        RepeatMode::Tape => TransportStyle::Tape,
        RepeatMode::Cycle => TransportStyle::Cycle,
    }
}

/// Seconds between a change and the automatic save that follows it.
const AUTOSAVE_AFTER: f64 = 30.0;

/// Something that would throw away unsaved changes, waiting for the user's answer.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    New,
    Close,
    Open(Option<PathBuf>),
    Quit,
}

/// The pre-roll choices for AUTO PUNCH in seconds, and the most a project may ask for.
const PRE_ROLLS: [f64; 4] = [0.0, 1.0, 2.0, 4.0];
const PRE_ROLL_MAX: f64 = 10.0;

/// The pitch control's range in percent (plus or minus).
const PITCH_PERCENT: f32 = (PITCH_RANGE * 100.0) as f32;

const MIN_DB: f32 = -60.0;
const MAX_DB: f32 = 6.0;
/// MONITOR GAIN goes up to +10 dB.
const MONITOR_MAX_DB: f32 = 10.0;

/// A project package or folder, or its `project.json`.
fn is_project_path(path: &Path) -> bool {
    path.is_dir() || path.file_name().is_some_and(|n| n == PROJECT_FILE)
}

fn db_to_gain(db: f32) -> f32 {
    if db <= MIN_DB { 0.0 } else { 10f32.powf(db / 20.0) }
}

fn gain_to_db(gain: f32) -> f32 {
    if gain <= 0.0 { MIN_DB } else { (20.0 * gain.log10()).max(MIN_DB) }
}

/// Counter text, minutes and seconds with tenths; a minus sign before the zero point, as on the
/// 388.
pub fn format_counter(seconds: f64) -> String {
    let tenths = (seconds.abs() * 10.0).floor() as u64;
    let sign = if seconds < 0.0 && tenths > 0 { "-" } else { "" };
    format!("{sign}{:02}:{:02}.{}", tenths / 600, (tenths / 10) % 60, tenths % 10)
}

#[derive(Default)]
struct TrackState {
    /// What plays on this track, sorted and without overlap.
    regions: Vec<Region>,
    /// A file whose length is not known yet; nothing new can come on the track meanwhile.
    unresolved: Option<Unresolved>,
    /// The track's name: the strip, the exported stems and the names of new takes.
    name: String,
    /// Identifies the latest render, so a late one is ignored.
    render_generation: u64,
    /// What the engine got last: its rate and length.
    #[cfg_attr(not(test), allow(dead_code))] // Read by the tests.
    rendered: Option<(u32, usize)>,
    fader_db: f32,
    pan: f32,
    mute: bool,
    /// The track's VU needle in the meter bridge.
    vu: skin::vu::Needle,
    /// REC FUNCTION: the track is ready to record.
    armed: bool,
    /// The input channel of its mixer channel (MIC and LINE), counted from 1.
    input: Option<u16>,
    /// Source, TRIM, ASSIGN, L-R and DIRECT; fader, pan and mute are the fields above.
    channel: ChannelEntry,
    monitor: MonitorEntry,
    /// Displayed TRK/PGM meter level in dB: what the track's MONITOR hears.
    trk_meter_db: f32,
    /// SOLO: only what you hear, and not saved with the project.
    solo: bool,
    /// OL stays lit until this time (`DawApp::now`).
    ol_until: f64,
    /// The PEAK lamp of the track's VU meter stays lit until this time.
    peak_until: f64,
}

pub struct DawApp {
    platform: Box<dyn Platform>,
    engine: Option<EngineHandle>,
    devices: Vec<DeviceInfo>,
    /// The output that is open; `None` while the silent clock runs.
    output: Option<OutputInfo>,
    /// The audio output the user chose (kept between sessions).
    preferences: Preferences,
    /// When to look again whether the chosen device is available.
    next_device_check: f64,
    tracks: [TrackState; TRACKS],
    master_db: f32,
    /// PGM MASTERS, MON and MONO.
    mixer: MixerEntry,
    /// Track meters after the fader (POST) instead of the track's own level (PRE, as on the 388).
    meter_post: bool,
    /// The two big VU needles: stereo L and R, or AUX and EFF (the METER switch).
    big_vu: [skin::vu::Needle; 2],
    /// The big meters' OL lamps stay lit until this time.
    big_ol_until: [f64; 2],
    /// Until when the OL of the STEREO MASTER is lit: the mix went over 0 dBFS.
    master_ol_until: f64,
    /// The reels in the tape deck.
    reels: skin::reels::Reels,
    /// Where each channel strip's centre was in the last frame (0: not drawn yet), so the meter
    /// bridge can put each TRK meter above its strip.
    strip_centres: [f32; TRACKS],
    /// Where each strip's number under the fader was in the last frame: LINK joins them.
    strip_numbers: [egui::Rect; TRACKS],
    /// Where each strip wrote its name on the tape, for the pieces between the strips.
    tape_rows: [egui::Rect; TRACKS],
    /// The height of the track names under the faders in the last frame: the master faders' names stand on it.
    name_line: f32,
    /// The height of the console's sections last frame: the separators between them stop there,
    /// so the console ends just under the tape strip instead of at the bottom of the window.
    console_height: f32,
    /// Frames to wait after a change of zoom before judging the fit again.
    zoom_wait: u8,
    /// The tooltip setting last put into egui's style.
    tooltips_shown: Option<bool>,
    /// What each track's linked settings were after the last `sync_links`; `None` after a reset
    /// or a LINK switch, so the next frame is taken as it is.
    link_seen: Option<[link::Linked; TRACKS]>,
    /// The track whose SOLO or REC FUNCTION was pressed this frame: the side a linked pair follows.
    link_touched: Option<usize>,
    /// What the console, header and drawer needed in the last frame, in points: the zoom fits it in the window.
    needed: egui::Vec2,
    /// The routing the window was last fitted to, and the frames to wait before fitting it
    /// (the console's size is measured a frame later).
    fitted_for: Option<Routing>,
    fit_in: u8,
    /// The zoom to keep when the window is fitted after a switch (0: take it from the height).
    fit_zoom: f32,
    /// The compact console: no EQ, sends and effects, so it fits a low screen at a readable size.
    compact: bool,
    /// Whether to choose the compact console from the screen once the console is measured.
    compact_pending: bool,
    /// A check for updates under way, whether it was asked for (Help), and a newer version found.
    update_rx: Option<Receiver<Result<String, String>>>,
    update_manual: bool,
    update_available: Option<String>,
    /// An install running on its own thread: its answer and its progress (0 to 1000).
    install_rx: Option<Receiver<Result<PathBuf, String>>>,
    install_progress: Arc<std::sync::atomic::AtomicU32>,
    /// The version being installed, and once it is in place the question to restart.
    installing: Option<String>,
    installed: Option<(String, PathBuf)>,
    /// A crash report to offer, from the last time the app ran.
    crash_offer: Option<CrashReport>,
    /// Quitting to start the new version: a cancelled quit forgets the restart.
    restarting: bool,
    /// Where the blanking plate in the EFFECT RTN column starts (Simple), for the mixer view to draw.
    return_plate: Option<egui::Rect>,
    status: String,
    /// The project folder, once saved or opened.
    project_dir: Option<PathBuf>,
    dirty: bool,
    /// "Opgeslagen 17:06" and the like.
    saved_label: Option<String>,
    /// When the next automatic save is due (in egui time), while there are unsaved changes.
    autosave_at: Option<f64>,
    now: f64,
    pending: Option<Pending>,
    /// The user agreed to quit; let the next close request through.
    may_close: bool,
    title: String,
    /// Every audio file the regions play.
    sources: Sources,
    /// Background loads report back here.
    loads_tx: Sender<LoadResult>,
    loads_rx: Receiver<LoadResult>,
    renders_tx: Sender<RenderDone>,
    renders_rx: Receiver<RenderDone>,
    pending_imports: Vec<PendingImport>,
    /// Changes with every new or opened project, so a late take of another project is not placed.
    project_generation: u64,
    next_generation: u64,
    ctx: egui::Context,
    /// Transport memory and settings, kept here so they survive a device change and are saved.
    zero_seconds: f64,
    cue_seconds: Option<f64>,
    repeat: bool,
    repeat_mode: RepeatMode,
    pitch_percent: f32,
    vari: bool,
    show_settings: bool,
    /// The tape on playback, saved with the project.
    tape: TapeSettings,
    show_tape: bool,
    /// The About sheet or the guide, when one is open.
    help: Option<help::Help>,
    export: ExportChoices,
    show_export: bool,
    /// The Bounce Setup window, while it is open.
    bounce: Option<bounce::BounceDraft>,
    running_export: Option<RunningExport>,
    /// Where exports go, when chosen for this project; else next to it.
    export_dir: Option<PathBuf>,
    /// The folder of the last export, for Show in Finder.
    last_export_dir: Option<PathBuf>,
    /// The peak of the last export, as the Export window shows it, and whether it was over.
    last_export_peak: Option<(String, bool)>,
    /// The question before the 388 routing is reset for the simple mode.
    confirm_simple: bool,
    input_devices: Vec<DeviceInfo>,
    insert: bool,
    auto_punch: bool,
    /// Seconds before the zero point that AUTO PUNCH starts from (0: none).
    pre_roll_seconds: f64,
    /// Finished takes from the writer, and the jobs that lay them over their tracks.
    written_tx: Sender<WriterEvent>,
    written_rx: Receiver<WriterEvent>,
    /// The mixdown deck: its machine and clean copy (saved), MIX REC (not saved), the mixes,
    /// the audio of mixes played so far (at the rate it was loaded for), the mix that plays (its
    /// file), whether that mix was just sent, a print in progress, the deck's window (compact
    /// console) and a mix whose name is being edited.
    deck: session::DeckSettings,
    mix_rec: bool,
    mixes: Vec<session::MixEntry>,
    mix_audio: HashMap<String, (u32, [Arc<TrackAudio>; 2])>,
    playing_mix: Option<String>,
    mix_started: bool,
    printing: Option<deck::Printing>,
    show_deck: bool,
    mix_rename: Option<(usize, String)>,
    /// The deck's reels, as an angle.
    deck_angle: f32,
    /// MIDI learn: the bindings, learning, pickup and feedback.
    midi: midi::Midi,
    composed_tx: Sender<ComposeResult>,
    composed_rx: Receiver<ComposeResult>,
    /// Takes waiting for their track's previous take to be laid down.
    queued_takes: [VecDeque<TakeDone>; TRACKS],
    composing: [bool; TRACKS],
    history: History,
    editor: EditorState,
    metronome: MetronomeSettings,
    /// Times of the last TAP presses, for tap tempo.
    taps: Vec<f64>,
}

/// Time signatures offered: beats per bar and the note value of a beat.
const TIME_SIGNATURES: [(u8, u8); 9] = [(2, 4), (3, 4), (4, 4), (5, 4), (6, 4), (7, 4), (3, 8), (6, 8), (7, 8)];

fn meter_of(metronome: &MetronomeSettings) -> Meter {
    Meter { bpm: metronome.bpm, beats: metronome.beats, unit: metronome.unit }
}

/// `text` cut to `max` characters with an ellipsis, so a long track name keeps a window narrow.
fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max { text.to_string() } else { format!("{}…", text.chars().take(max - 1).collect::<String>()) }
}

/// Channel `index` takes input `index + 1` until the user chooses otherwise.
fn default_input(index: usize) -> Option<u16> {
    u16::try_from(index + 1).ok()
}

/// TRIM range per source: more gain on MIC, as on the 388's microphone preamp.
fn trim_range(source: ChannelSource) -> std::ops::RangeInclusive<f32> {
    match source {
        ChannelSource::Mic => 0.0..=40.0,
        ChannelSource::Line | ChannelSource::Rmx => -10.0..=20.0,
    }
}

/// The sweep ranges of LOW, MID and HIGH, as on the 388.
const EQ_RANGES: [std::ops::RangeInclusive<f32>; 3] = [50.0..=1000.0, 500.0..=5000.0, 2500.0..=15000.0];
const EQ_NAMES: [&str; 3] = ["LOW", "MID", "HIGH"];
/// The gain of an EQ band: plus or minus this many dB.
const EQ_GAIN_DB: f32 = 15.0;
/// The knobs of the plate and the echo.
const PLATE_DECAY_S: std::ops::RangeInclusive<f32> = 0.5..=6.0;
const PLATE_PREDELAY_MS: std::ops::RangeInclusive<f32> = 0.0..=100.0;
const ECHO_TIME_MS: std::ops::RangeInclusive<f32> = 40.0..=800.0;
const ECHO_FEEDBACK: std::ops::RangeInclusive<f32> = 0.0..=0.9;
const TONE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
/// The height the field under the transport needs to hold the mixdown deck.
const DECK_PANEL_MIN: f32 = 200.0;

/// How long OL stays lit after a peak, in seconds.
const OL_HOLD: f64 = 0.5;

/// The PEAK lamp of a VU meter: on the 388 at +8 dBV, 18 dB above 0 VU, which is about full
/// scale with 0 VU at -18 dBFS.
const VU_PEAK: f32 = 0.944;

/// Where `freq` sits on a frequency knob's travel: logarithmic, 0 to 1.
fn freq_fraction(freq: f32, range: &std::ops::RangeInclusive<f32>) -> f32 {
    (freq / range.start()).ln() / (range.end() / range.start()).ln()
}

fn fraction_freq(fraction: f32, range: &std::ops::RangeInclusive<f32>) -> f32 {
    range.start() * (range.end() / range.start()).powf(fraction.clamp(0.0, 1.0))
}

/// OL: a peak after the EQ above -3 dBFS.
fn overload(peak: f32) -> bool {
    peak > 0.708
}

/// Over full scale: the output and an integer export clip there.
fn clips(peak: f32) -> bool {
    peak > 1.0
}

/// How long the OL of the STEREO MASTER stays lit after a clip, in seconds: long enough to see
/// a single one.
const MASTER_OL_HOLD: f64 = 2.0;

/// The line under the export's folder: its peak in dBFS, and what to do when it is over.
/// Returns the text and whether it is over.
fn export_peak_note(peak: f32, file: &str, float: bool) -> (String, bool) {
    let db = gain_to_db(peak);
    if !clips(peak) {
        return (format!("Last export: peak {db:+.1} dBFS, no clipping."), false);
    }
    let what = if float { "kept above full scale in the 32-bit float file, but most players clip it" } else { "clipped in the file" };
    (format!("Last export: peak {db:+.1} dBFS in {file}, {what}. Turn the STEREO MASTER down {db:.1} dB and export again."), true)
}

fn bands(eq: &EqEntry) -> [&BandEntry; 3] {
    [&eq.low, &eq.mid, &eq.high]
}

fn channel_params(track: &TrackState) -> ChannelParams {
    ChannelParams {
        source: match track.channel.source {
            ChannelSource::Mic => Source::Mic,
            ChannelSource::Line => Source::Line,
            ChannelSource::Rmx => Source::Remix,
        },
        // The engine counts input channels from 0.
        input: track.input.and_then(|c| c.checked_sub(1)),
        trim: db_to_gain(track.channel.trim_db),
        aux: db_to_gain(track.channel.aux_db),
        aux_pre: track.channel.aux_pre,
        eff: db_to_gain(track.channel.eff_db),
        eq: bands(&track.channel.eq).map(|b| EqBand { freq: b.freq_hz, gain_db: b.gain_db }),
        fader: db_to_gain(track.fader_db),
        pan: track.pan,
        mute: track.mute,
        assign: track.channel.assign,
        lr: track.channel.lr,
        direct: track.channel.direct,
        auto: track.channel.auto,
    }
}

/// The mix of a new project: the simple mode.
fn new_mixer() -> MixerEntry {
    let mut mixer = MixerEntry { mode: Routing::Simple, ..MixerEntry::default() };
    // Open returns: turn a send up and you hear the effect.
    for rtn in &mut mixer.effects.rtn {
        rtn.gain_db = 0.0;
    }
    mixer
}

/// What the Export window asks; kept while the app runs.
#[derive(Debug, Clone, PartialEq)]
struct ExportChoices {
    stereo: bool,
    /// The bounce with the tape's character (when the project plays through the 388 tape).
    stereo_tape: bool,
    stems: bool,
    stem_tracks: [bool; TRACKS],
    stem_kind: StemKind,
    /// From the zero point to the CUE point instead of the whole song.
    to_cue: bool,
    from_zero: bool,
    format: ExportFormat,
    depth: BitDepth,
    /// The sample rate; `None` follows the project's audio.
    rate: Option<u32>,
    /// The start of the file names; empty is the project's name.
    name: String,
    /// The mixdown deck's machine for the stereo bounce.
    through: daw388_engine::Machine,
}

impl ExportChoices {
    /// The start of the file names: the chosen name, else the project's.
    fn base(&self, project: &str) -> String {
        let name = self.name.trim();
        if name.is_empty() { project.to_string() } else { name.to_string() }
    }
}

impl Default for ExportChoices {
    fn default() -> Self {
        Self {
            stereo: true,
            stereo_tape: true,
            stems: false,
            stem_tracks: [true; TRACKS],
            stem_kind: StemKind::Mixed,
            to_cue: false,
            from_zero: true,
            format: ExportFormat::Wav,
            depth: BitDepth::Int24,
            rate: None,
            name: String::new(),
            through: daw388_engine::Machine::Direct,
        }
    }
}

/// An export on its way: its progress and where its result arrives.
struct RunningExport {
    progress: Arc<Progress>,
    result: Receiver<Result<export::Exported, String>>,
}

/// The tape of a new project: the 388 at 7½ IPS on 456.
fn new_tape() -> TapeSettings {
    TapeSettings { mode: TapeMode::Machine, ..TapeSettings::default() }
}

fn tape_params(tape: &TapeSettings) -> TapeParams {
    TapeParams {
        on: tape.mode == TapeMode::Machine,
        speed: match tape.speed {
            SpeedEntry::Ips3_75 => Speed::Ips3_75,
            SpeedEntry::Ips7_5 => Speed::Ips7_5,
            SpeedEntry::Ips15 => Speed::Ips15,
        },
        kind: match tape.kind {
            KindEntry::T456 => TapeKind::T456,
            KindEntry::T250 => TapeKind::T250,
            KindEntry::T911 => TapeKind::T911,
        },
        saturation: tape.saturation,
        wow_flutter: tape.wow_flutter,
        noise: tape.noise,
        crosstalk: tape.crosstalk,
        dbx: tape.dbx,
    }
}

/// The tape's state in a few characters, for the TAPE key.
fn tape_label(tape: &TapeSettings) -> String {
    if tape.mode == TapeMode::Clean {
        return "TAPE: CLEAN".into();
    }
    let speed = match tape.speed {
        SpeedEntry::Ips3_75 => "3¾",
        SpeedEntry::Ips7_5 => "7½",
        SpeedEntry::Ips15 => "15",
    };
    let kind = match tape.kind {
        KindEntry::T456 => "456",
        KindEntry::T250 => "250",
        KindEntry::T911 => "911",
    };
    format!("TAPE: {speed} IPS {kind}")
}

fn monitor_params(monitor: &MonitorEntry) -> MonitorParams {
    MonitorParams { gain: db_to_gain(monitor.gain_db), pan: monitor.pan, mute: monitor.mute }
}

/// An AUX or EFF output preference (from 1) as the engine's channel (from 0): only channel 3 and
/// up, and only when the open output has it.
fn send_output(preference: Option<u16>, output_channels: u16) -> Option<usize> {
    preference.filter(|c| (3..=output_channels).contains(c)).map(|c| usize::from(c) - 1)
}

fn mixer_params(mixer: &MixerEntry, preferences: &Preferences, output_channels: u16) -> MixerParams {
    let mon = match mixer.mon {
        MonSwitch::Pgm => MonitorMode::Pgm,
        MonSwitch::Cue => MonitorMode::Cue,
    };
    let effects = &mixer.effects;
    let listen = match mixer.listen {
        ListenSwitch::Stereo => Listen::Stereo,
        ListenSwitch::Aux => Listen::Aux,
        ListenSwitch::Eff => Listen::Eff,
    };
    MixerParams {
        odd: db_to_gain(mixer.odd_db),
        even: db_to_gain(mixer.even_db),
        mon,
        mono: mixer.mono,
        aux_master: db_to_gain(mixer.aux_master_db),
        eff_master: db_to_gain(mixer.eff_master_db),
        listen,
        phones: db_to_gain(mixer.phones_db),
        aux_out: send_output(preferences.aux_output, output_channels),
        eff_out: send_output(preferences.eff_output, output_channels),
        plate: PlateParams { decay_s: effects.plate.decay_s, predelay_ms: effects.plate.predelay_ms, tone: effects.plate.tone },
        echo: EchoParams {
            time_ms: effects.echo.time_ms,
            sync: match effects.echo.sync {
                EchoSyncEntry::Off => EchoSync::Off,
                EchoSyncEntry::Quarter => EchoSync::Quarter,
                EchoSyncEntry::Eighth => EchoSync::Eighth,
                EchoSyncEntry::DottedEighth => EchoSync::DottedEighth,
            },
            feedback: effects.echo.feedback,
            tone: effects.echo.tone,
        },
        rtn: effects.rtn.map(|r| RtnParams { gain: db_to_gain(r.gain_db), pan: r.pan }),
        // The simple mode has no buses: the returns stay on the stereo bus.
        rtn_to_pgm: effects.to_pgm.filter(|_| mixer.mode == Routing::Classic),
    }
}

impl DawApp {
    pub fn new(ctx: &egui::Context, mut platform: Box<dyn Platform>) -> Self {
        apply_style(ctx);
        let devices = platform.output_devices();
        let preferences = platform.preferences_path().map(|path| preferences::load(&path)).unwrap_or_default();
        let (loads_tx, loads_rx) = channel();
        let (renders_tx, renders_rx) = channel();
        let (written_tx, written_rx) = channel();
        let (composed_tx, composed_rx) = channel();
        let input_devices = platform.input_devices();
        let compact = preferences.compact_console;
        let mut app = Self {
            platform,
            engine: None,
            devices,
            output: None,
            preferences,
            next_device_check: DEVICE_CHECK_EVERY,
            tracks: Default::default(),
            master_db: 0.0,
            mixer: new_mixer(),
            meter_post: false,
            big_vu: Default::default(),
            big_ol_until: [0.0; 2],
            master_ol_until: 0.0,
            reels: Default::default(),
            strip_centres: [0.0; TRACKS],
            strip_numbers: [egui::Rect::NOTHING; TRACKS],
            tape_rows: [egui::Rect::NOTHING; TRACKS],
            name_line: 0.0,
            console_height: 0.0,
            zoom_wait: 0,
            tooltips_shown: None,
            link_seen: None,
            link_touched: None,
            needed: egui::Vec2::ZERO,
            fitted_for: None,
            fit_in: 0,
            fit_zoom: 0.0,
            compact: compact == Some(true),
            compact_pending: compact.is_none(),
            update_rx: None,
            update_manual: false,
            update_available: None,
            install_rx: None,
            install_progress: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            installing: None,
            installed: None,
            crash_offer: None,
            restarting: false,
            return_plate: None,
            status: String::new(),
            project_dir: None,
            dirty: false,
            saved_label: None,
            autosave_at: None,
            now: 0.0,
            pending: None,
            may_close: false,
            title: String::new(),
            sources: Sources::default(),
            loads_tx,
            loads_rx,
            renders_tx,
            renders_rx,
            pending_imports: Vec::new(),
            project_generation: 0,
            next_generation: 1,
            ctx: ctx.clone(),
            zero_seconds: 0.0,
            cue_seconds: None,
            repeat: false,
            repeat_mode: RepeatMode::Tape,
            pitch_percent: 0.0,
            vari: false,
            show_settings: false,
            tape: new_tape(),
            show_tape: false,
            help: None,
            export: ExportChoices::default(),
            show_export: false,
            bounce: None,
            running_export: None,
            export_dir: None,
            last_export_dir: None,
            last_export_peak: None,
            confirm_simple: false,
            input_devices,
            insert: false,
            auto_punch: false,
            pre_roll_seconds: 0.0,
            written_tx,
            written_rx,
            deck: session::DeckSettings::default(),
            mix_rec: false,
            mixes: Vec::new(),
            mix_audio: HashMap::new(),
            playing_mix: None,
            mix_started: false,
            printing: None,
            show_deck: false,
            mix_rename: None,
            deck_angle: 0.0,
            midi: midi::Midi::default(),
            composed_tx,
            composed_rx,
            queued_takes: Default::default(),
            composing: [false; TRACKS],
            history: History::default(),
            editor: EditorState::default(),
            metronome: MetronomeSettings::default(),
            taps: Vec::new(),
        };
        app.midi = midi::Midi::new(app.preferences.midi_bindings());
        for (index, track) in app.tracks.iter_mut().enumerate() {
            track.trk_meter_db = MIN_DB;
            track.input = default_input(index);
            track.channel = ChannelEntry::simple(ChannelSource::Line);
        }
        app.open_output();
        app.startup_update_check();
        app.startup_crash_check();
        app
    }

    /// Open the chosen output, else the default device, else the silent clock, and bring the new
    /// engine up to date with the tracks, the mix and the transport.
    fn open_output(&mut self) {
        let position = self.engine.as_ref().map_or(0.0, EngineHandle::position_seconds);
        // Carry on playing after a device change or a new rate or buffer.
        let was_playing = self.engine.as_ref().is_some_and(EngineHandle::is_playing);
        // Drop the old engine first: some systems allow only one open stream per device.
        self.engine = None;
        let request = OutputRequest {
            device: self.preferences.output_device.clone(),
            sample_rate: self.preferences.sample_rate,
            buffer_frames: self.preferences.buffer_frames,
            input_device: self.preferences.input_device.clone(),
        };
        let (engine, output, status) = match self.platform.open_output(&request) {
            Ok((engine, info)) => {
                let mut status = format!("{}, {}", info.device, describe_output(&info));
                if let Some(error) = &info.input_error {
                    status = format!("{status}. Input: {error}");
                }
                (engine, Some(info), status)
            }
            Err(first) => {
                let fallback = OutputRequest { device: None, ..request.clone() };
                match request.device.is_some().then(|| self.platform.open_output(&fallback)) {
                    Some(Ok((engine, info))) => {
                        let chosen = request.device.as_deref().unwrap_or_default();
                        let status = format!("{chosen} is not connected: playing through {} ({})", info.device, describe_output(&info));
                        (engine, Some(info), status)
                    }
                    other => {
                        let reason = match other {
                            Some(Err(second)) => second,
                            _ => first,
                        };
                        let engine = self.platform.open_silent(request.sample_rate.unwrap_or(SILENT_RATE));
                        (engine, None, format!("No audio output ({reason}): the transport runs on without sound"))
                    }
                }
            }
        };
        self.status = status;
        self.output = output;
        let mut engine = engine;
        engine.locate_seconds(position);
        // The recorded audio leaves the engine through a writer of its own.
        if let Some(recorder) = engine.take_recorder() {
            let (dir, rate, tx, ctx) = (self.platform.temp_dir(), engine.sample_rate(), self.written_tx.clone(), self.ctx.clone());
            self.platform.spawn_service(Box::new(move || recording::run_writer(recorder, dir, rate, tx, ctx)));
        }
        self.engine = Some(engine);
        self.playing_mix = None;
        self.send_deck();
        if let Some(moved) = self.fit_inputs() {
            self.status = format!("{}; {moved}", self.status);
        }
        self.send_mix();
        self.send_transport();
        if was_playing {
            self.play();
        }
        // The audio has to be resampled for the new rate.
        self.resample_all();
        self.next_device_check = self.now + DEVICE_CHECK_EVERY;
    }

    /// The output is not the one the user chose (it fell back, or nothing could be opened).
    fn on_fallback(&self) -> bool {
        match (&self.output, &self.preferences.output_device) {
            (None, _) => true,
            (Some(output), Some(chosen)) => &output.device != chosen,
            (Some(_), None) => false,
        }
    }

    /// Reopen the output when its device went away, and go back to the chosen device when it
    /// returns.
    fn watch_output(&mut self) {
        if self.platform.output_lost() {
            let gone = self.output.as_ref().map(|o| o.device.clone()).unwrap_or_default();
            log::warn!("audio device {gone} went away");
            self.devices = self.platform.output_devices();
            self.open_output();
            self.status = format!("{gone} went away. {}", self.status);
            return;
        }
        if !self.on_fallback() || self.now < self.next_device_check {
            return;
        }
        self.next_device_check = self.now + DEVICE_CHECK_EVERY;
        self.devices = self.platform.output_devices();
        let back = match &self.preferences.output_device {
            Some(chosen) => self.devices.iter().any(|d| &d.name == chosen),
            None => self.platform.default_output_device().is_some(),
        };
        if back {
            self.open_output();
        }
    }

    /// Write the preferences to disk.
    fn store_preferences(&mut self) {
        if let Some(path) = self.platform.preferences_path()
            && let Err(e) = preferences::save(&path, &self.preferences)
        {
            log::warn!("cannot save the preferences: {e}");
        }
    }

    /// Put the open project at the top of File, Open Recent.
    fn remember_project(&mut self) {
        if let Some(dir) = self.project_dir.clone() {
            self.preferences.remember(&dir);
            self.store_preferences();
        }
    }

    /// Change the audio output settings, remember them and reopen the output.
    fn set_output(&mut self, preferences: Preferences) {
        if preferences == self.preferences {
            return;
        }
        let reopen = preferences.output_device != self.preferences.output_device
            || preferences.sample_rate != self.preferences.sample_rate
            || preferences.buffer_frames != self.preferences.buffer_frames
            || preferences.input_device != self.preferences.input_device;
        self.preferences = preferences;
        self.store_preferences();
        if reopen {
            self.open_output();
        } else {
            // Monitoring, latency offset and the AUX and EFF outputs only need telling the engine.
            self.send_transport();
            self.send_mixer();
        }
    }

    /// What the chosen device offers, if it is in the list.
    fn chosen_device_info(&self) -> Option<&DeviceInfo> {
        let name = self.output.as_ref().map(|o| o.device.as_str());
        self.devices.iter().find(|d| Some(d.name.as_str()) == name)
    }

    fn engine_rate(&self) -> u32 {
        self.engine.as_ref().map_or(48_000, EngineHandle::sample_rate)
    }

    /// The sample rate of the project's audio: the rate most of its sources were recorded or
    /// imported at, else the device's.
    pub(crate) fn project_rate(&self) -> u32 {
        let mut counts: Vec<(u32, usize)> = Vec::new();
        for region in self.tracks.iter().flat_map(|t| &t.regions) {
            let Some(rate) = self.sources.get(region.source).and_then(|s| s.clip.as_ref()).map(|c| c.sample_rate) else { continue };
            match counts.iter_mut().find(|(r, _)| *r == rate) {
                Some((_, n)) => *n += 1,
                None => counts.push((rate, 1)),
            }
        }
        counts.into_iter().max_by_key(|&(rate, n)| (n, rate)).map_or_else(|| self.engine_rate(), |(rate, _)| rate)
    }

    /// Load up to eight files onto the tracks, starting at track 1.
    fn load_all(&mut self) {
        let paths = self.platform.pick_audio_files(true);
        self.load_paths(paths);
    }

    /// Handle command-line arguments: a project folder or `project.json` opens that project,
    /// audio files go onto the tracks.
    pub fn open_arguments(&mut self, paths: Vec<PathBuf>) {
        match paths.as_slice() {
            [] => {}
            [one] if is_project_path(one) => self.open_project(one),
            _ => self.load_paths(paths),
        }
    }

    /// The system asks to quit (logging out, restarting): ask first about unsaved changes.
    pub fn request_quit(&mut self) {
        self.request(Pending::Quit);
    }

    /// After `request_quit`: `Some(true)` once the app may quit, `Some(false)` when the user
    /// cancelled, `None` while the question is open.
    pub fn quit_answer(&self) -> Option<bool> {
        if self.may_close {
            Some(true)
        } else if self.pending == Some(Pending::Quit) {
            None
        } else {
            Some(false)
        }
    }

    /// Files the system asks to open while the app runs (a double-click in the Finder): a project
    /// replaces the current one, asking first about unsaved changes; audio files go onto tracks.
    pub fn open_documents(&mut self, paths: Vec<PathBuf>) {
        match paths.as_slice() {
            [] => {}
            [one] if is_project_path(one) => self.request(Pending::Open(Some(one.clone()))),
            _ => self.load_paths(paths),
        }
    }

    fn mark_dirty(&mut self) {
        if !self.dirty {
            self.dirty = true;
            self.autosave_at = Some(self.now + AUTOSAVE_AFTER);
        }
    }

    fn project_name(&self) -> String {
        self.project_dir.as_deref().map_or_else(|| "Untitled".into(), session::project_name)
    }

    /// Put every track and the mix back to an empty project.
    fn reset(&mut self) {
        for index in 0..TRACKS {
            let vu = self.tracks[index].vu;
            // A fresh generation drops any render still running for the old project.
            let generation = self.next_generation;
            self.next_generation += 1;
            self.tracks[index] = TrackState {
                vu,
                trk_meter_db: MIN_DB,
                render_generation: generation,
                input: default_input(index),
                channel: ChannelEntry::simple(ChannelSource::Line),
                ..TrackState::default()
            };
            if let Some(engine) = &mut self.engine {
                engine.send(Command::SetTrack(index, None));
            }
        }
        self.master_db = 0.0;
        self.mixer = new_mixer();
        self.link_seen = None;
        self.link_touched = None;
        self.meter_post = false;
        self.zero_seconds = 0.0;
        self.cue_seconds = None;
        self.repeat = false;
        self.repeat_mode = RepeatMode::Tape;
        self.pitch_percent = 0.0;
        self.vari = false;
        self.insert = false;
        self.auto_punch = false;
        self.pre_roll_seconds = 0.0;
        self.metronome = MetronomeSettings::default();
        self.tape = new_tape();
        self.export.name.clear();
        self.export_dir = None;
        self.last_export_dir = None;
        self.stop_mix();
        self.mix_rec = false;
        self.deck = session::DeckSettings::default();
        self.mixes.clear();
        self.mix_audio.clear();
        self.midi.resend();
        self.mix_rename = None;
        self.send_deck();
        self.export.rate = None;
        // A new project quietly takes the inputs the interface has.
        self.fit_inputs();
        self.history.clear();
        self.editor = EditorState::default();
        // Loads still running belong to sources that no longer exist, and are dropped.
        self.sources.clear();
        self.pending_imports.clear();
        self.project_generation += 1;
        if let Some(engine) = &mut self.engine {
            engine.stop();
            engine.send(Command::Locate(0.0));
        }
        self.send_mix();
        self.send_transport();
        self.project_dir = None;
        self.dirty = false;
        self.autosave_at = None;
        self.saved_label = None;
    }

    fn new_project(&mut self) {
        self.reset();
        self.status = "New project".into();
    }

    fn open_project(&mut self, path: &Path) {
        let opened = match session::open(path) {
            Ok(opened) => opened,
            Err(e) => {
                self.status = format!("Cannot open: {e}");
                return;
            }
        };
        self.reset();
        for entry in &opened.file.tracks {
            let index = usize::from(entry.number.saturating_sub(1));
            if index >= TRACKS {
                continue;
            }
            let track = &mut self.tracks[index];
            track.fader_db = entry.fader_db.clamp(MIN_DB, MAX_DB);
            track.pan = entry.pan.clamp(-1.0, 1.0);
            track.mute = entry.mute;
            track.input = entry.input;
            let mut channel = entry.channel;
            let range = trim_range(channel.source);
            channel.trim_db = channel.trim_db.clamp(*range.start(), *range.end());
            track.channel = channel;
            track.monitor = MonitorEntry {
                gain_db: entry.monitor.gain_db.clamp(MIN_DB, MONITOR_MAX_DB),
                pan: entry.monitor.pan.clamp(-1.0, 1.0),
                mute: entry.monitor.mute,
            };
            self.tracks[index].name.clone_from(&entry.name);
            for region in &entry.regions {
                let source = self.source_for(&opened.region_path(region));
                match region.length {
                    Some(length) => self.tracks[index].regions.push(Region {
                        source,
                        start: region.start,
                        offset: region.offset,
                        length,
                        name: region.name.clone(),
                    }),
                    None => self.tracks[index].unresolved = Some(Unresolved { source, name: region.name.clone() }),
                }
            }
            self.resolve_loaded(index);
            self.request_render(index);
        }
        self.master_db = opened.file.master_db.clamp(MIN_DB, MAX_DB);
        self.meter_post = opened.file.meter_post;
        let mut mixer = opened.file.mixer;
        mixer.odd_db = mixer.odd_db.clamp(MIN_DB, MAX_DB);
        mixer.even_db = mixer.even_db.clamp(MIN_DB, MAX_DB);
        self.mixer = mixer;
        let transport = opened.file.transport;
        self.zero_seconds = transport.zero_seconds.max(0.0);
        self.cue_seconds = transport.cue_seconds.map(|c| c.max(0.0));
        self.repeat_mode = transport.repeat_mode;
        self.pitch_percent = transport.pitch_percent.clamp(-PITCH_PERCENT, PITCH_PERCENT);
        self.vari = transport.vari;
        self.insert = transport.insert;
        self.auto_punch = transport.auto_punch;
        self.pre_roll_seconds = transport.pre_roll_seconds.clamp(0.0, PRE_ROLL_MAX);
        let mut metronome = opened.file.metronome;
        metronome.bpm = metronome.bpm.clamp(20.0, 400.0);
        if !TIME_SIGNATURES.contains(&(metronome.beats, metronome.unit)) {
            (metronome.beats, metronome.unit) = (4, 4);
        }
        self.metronome = metronome;
        let mut tape = opened.file.tape;
        for amount in [&mut tape.saturation, &mut tape.wow_flutter, &mut tape.noise, &mut tape.crosstalk] {
            *amount = amount.clamp(0.0, 2.0);
        }
        self.tape = tape;
        let mut editor = opened.file.editor;
        editor.height = editor.height.clamp(160.0, 2000.0);
        editor.zoom = editor.zoom.map(|z| z.clamp(timeline::ZOOM_MIN, timeline::ZOOM_MAX));
        self.editor.settings = editor;
        self.export_dir = opened.file.export_dir.clone();
        self.deck = opened.file.deck;
        self.midi.resend();
        self.mixes = opened.file.mixes.clone();
        self.send_deck();
        let moved = self.fit_inputs();
        self.send_mix();
        self.send_transport();
        self.project_dir = Some(opened.dir);
        self.remember_project();
        self.dirty = false;
        self.autosave_at = None;
        self.status = format!("{} opened", self.project_name());
        for warning in &opened.warnings {
            log::warn!("{warning}");
        }
        if let Some(first) = opened.warnings.first() {
            self.status = format!("{}; {first}", self.status);
        }
        if let Some(moved) = moved {
            self.status = format!("{}; {moved}", self.status);
        }
    }

    /// Channels on an input the interface does not have go to one it has, spread over them as
    /// channel 1, 2, 3 ... takes input 1, 2, 1 ... on a two-input interface. Says which moved.
    fn fit_inputs(&mut self) -> Option<String> {
        let available = self.output.as_ref().and_then(|o| o.input.as_ref()).map_or(0, |i| i.channels);
        if available == 0 {
            return None;
        }
        let mut moved = Vec::new();
        for (index, track) in self.tracks.iter_mut().enumerate() {
            if track.input.is_some_and(|c| c > available) {
                track.input = u16::try_from(index % usize::from(available) + 1).ok();
                moved.push((index + 1).to_string());
            }
        }
        (!moved.is_empty()).then(|| format!("channel {} moved to an input this interface has ({available})", moved.join(", ")))
    }

    /// The pitch control as a speed ratio (1.0 in FIX).
    fn pitch_ratio(&self) -> f64 {
        if self.vari { 1.0 + f64::from(self.pitch_percent) / 100.0 } else { 1.0 }
    }

    /// Bring the engine's transport memory and settings in line with the app's.
    fn send_transport(&mut self) {
        let (zero, cue, repeat, style, pitch) =
            (self.zero_seconds, self.cue_seconds, self.repeat, style_of(self.repeat_mode), self.pitch_ratio());
        let (insert, auto_punch, monitoring) = (self.insert, self.auto_punch, self.preferences.software_monitoring);
        let pre_roll = self.pre_roll_seconds;
        let offset = f64::from(self.preferences.latency_offset_ms) / 1000.0;
        let metronome = self.metronome;
        let tape = tape_params(&self.tape);
        let armed: Vec<bool> = self.tracks.iter().map(|t| t.armed).collect();
        if let Some(engine) = &mut self.engine {
            engine.set_zero_seconds(zero);
            engine.set_cue_seconds(cue);
            engine.send(Command::SetRepeat(repeat));
            engine.send(Command::SetStyle(style));
            engine.send(Command::SetPitch(pitch));
            engine.send(Command::SetInsert(insert));
            engine.send(Command::SetAutoPunch(auto_punch));
            engine.set_pre_roll_seconds(pre_roll);
            engine.send(Command::SetMonitoring(monitoring));
            engine.send(Command::SetLatencyOffset(offset));
            engine.send(Command::SetClick(metronome.click));
            engine.send(Command::SetClickAlways(metronome.always));
            engine.send(Command::SetMeter(meter_of(&metronome)));
            engine.send(Command::SetClickVolume(db_to_gain(metronome.volume_db)));
            engine.send(Command::SetCountIn(metronome.count_in));
            engine.send(Command::SetTape(tape));
            for (index, armed) in armed.into_iter().enumerate() {
                engine.send(Command::SetArmed(index, armed));
            }
        }
    }

    /// Pick up the zero and CUE points the engine holds (RESET and CUE are set there, at the
    /// exact tape position).
    fn sync_transport(&mut self) {
        let Some(engine) = &self.engine else { return };
        let (zero, cue) = (engine.zero_seconds(), engine.cue_seconds());
        let changed = (zero - self.zero_seconds).abs() > 1e-6
            || cue.is_some() != self.cue_seconds.is_some()
            || cue.zip(self.cue_seconds).is_some_and(|(a, b)| (a - b).abs() > 1e-6);
        self.zero_seconds = zero;
        self.cue_seconds = cue;
        if changed {
            self.mark_dirty();
        }
    }

    /// Save to the project folder, asking for one first when there is none. Returns `true` when saved.
    fn save(&mut self, backup: Backup) -> bool {
        let Some(dir) = self.project_dir.clone() else { return self.save_as() };
        let tracks: Vec<TrackToSave> = self
            .tracks
            .iter()
            .map(|t| TrackToSave {
                name: t.name.clone(),
                regions: t
                    .regions
                    .iter()
                    .map(|r| RegionToSave {
                        source: self.sources.path(r.source).map(Path::to_path_buf).unwrap_or_default(),
                        start: r.start,
                        offset: r.offset,
                        length: Some(r.length),
                        name: r.name.clone(),
                    })
                    .chain(t.unresolved.iter().map(|u| RegionToSave {
                        source: self.sources.path(u.source).map(Path::to_path_buf).unwrap_or_default(),
                        start: 0.0,
                        offset: 0.0,
                        length: None,
                        name: u.name.clone(),
                    }))
                    .collect(),
                fader_db: t.fader_db,
                pan: t.pan,
                mute: t.mute,
                input: t.input,
                channel: t.channel,
                monitor: t.monitor,
            })
            .collect();
        let transport = TransportSettings {
            zero_seconds: self.zero_seconds,
            cue_seconds: self.cue_seconds,
            repeat_mode: self.repeat_mode,
            pitch_percent: self.pitch_percent,
            vari: self.vari,
            insert: self.insert,
            auto_punch: self.auto_punch,
            pre_roll_seconds: self.pre_roll_seconds,
        };
        let settings = ProjectSettings {
            master_db: self.master_db,
            meter_post: self.meter_post,
            transport,
            metronome: self.metronome,
            mixer: self.mixer,
            tape: self.tape,
            editor: self.editor.settings,
            export_dir: self.export_dir.clone(),
            deck: self.deck,
            mixes: self.mixes.clone(),
        };
        match session::save(&dir, &settings, &tracks, backup) {
            Ok(saved) => {
                self.sources.rename(&saved.sources);
                self.dirty = false;
                self.autosave_at = None;
                let what = if backup == Backup::Always { "Saved" } else { "Autosaved" };
                self.saved_label = Some(format!("{what} {}", session::clock_time()));
                true
            }
            Err(e) => {
                self.status = format!("Cannot save: {e}");
                // Try again later rather than every frame.
                self.autosave_at = Some(self.now + AUTOSAVE_AFTER);
                false
            }
        }
    }

    fn save_as(&mut self) -> bool {
        let Some(dir) = self.platform.pick_project_location(&self.project_name()) else { return false };
        self.project_dir = Some(dir);
        let saved = self.save(Backup::Always);
        if saved {
            self.remember_project();
            self.status =
                format!("Project saved in {}", self.project_dir.as_deref().map(Path::display).map(|d| d.to_string()).unwrap_or_default());
        }
        saved
    }

    /// Do something that replaces the project, asking first when there are unsaved changes.
    fn request(&mut self, action: Pending) {
        if self.dirty { self.pending = Some(action) } else { self.perform(action) }
    }

    fn perform(&mut self, action: Pending) {
        let cleared = self.clear_unused_audio();
        match action {
            Pending::New => self.new_project(),
            Pending::Close => {
                let name = self.project_name();
                self.reset();
                self.status = format!("{name} closed");
            }
            Pending::Open(path) => {
                if let Some(path) = path.or_else(|| self.platform.pick_project_to_open()) {
                    self.open_project(&path);
                }
            }
            Pending::Quit => self.may_close = true,
        }
        if let Some(note) = cleared {
            self.status = if self.status.is_empty() { note } else { format!("{}; {note}", self.status) };
        }
    }

    /// When leaving a project: the recordings its saved version does not use (undone, recorded
    /// over, or from a session that was not saved) go to the Trash, so the project does not
    /// keep growing. Returns what was moved, for the status line.
    fn clear_unused_audio(&mut self) -> Option<String> {
        let dir = self.project_dir.clone()?;
        let unused = session::unused_audio(&dir);
        if unused.is_empty() {
            return None;
        }
        let bytes: u64 = unused.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
        if let Err(e) = self.platform.trash(&unused) {
            log::warn!("cannot move unused audio to the trash: {e}");
            return None;
        }
        let bin = if cfg!(target_os = "windows") { "Recycle Bin" } else { "Trash" };
        let files = if unused.len() == 1 { "file" } else { "files" };
        Some(format!("{} unused audio {files} ({:.1} MB) moved to the {bin}", unused.len(), bytes as f64 / 1e6))
    }

    /// Whether the mix is already as the simple mode sets it, so switching loses nothing.
    fn routing_is_simple(&self) -> bool {
        let channels = self.tracks.iter().all(|t| {
            let c = &t.channel;
            c.auto && c.direct && c.lr && c.assign == [false; 4] && c.source != ChannelSource::Rmx && t.monitor == MonitorEntry::default()
        });
        channels
            && self.mixer.odd_db == 0.0
            && self.mixer.even_db == 0.0
            && self.mixer.mon == MonSwitch::Cue
            && self.mixer.effects.to_pgm.is_none()
    }

    /// The Eenvoudig | 388 switch. To the simple mode asks first when that resets routing.
    fn set_routing(&mut self, mode: Routing) {
        if mode == self.mixer.mode {
            return;
        }
        match mode {
            Routing::Classic => {
                self.mixer.mode = Routing::Classic;
                self.mark_dirty();
            }
            Routing::Simple if self.routing_is_simple() => self.apply_simple(),
            Routing::Simple => self.confirm_simple = true,
        }
    }

    /// Every channel to the simple setting; fader, pan, mute, EQ, TRIM, the sends and input stay.
    fn apply_simple(&mut self) {
        self.confirm_simple = false;
        for track in &mut self.tracks {
            let channel = ChannelEntry::simple(track.channel.source);
            let old = track.channel;
            track.channel =
                ChannelEntry { trim_db: old.trim_db, eq: old.eq, aux_db: old.aux_db, aux_pre: old.aux_pre, eff_db: old.eff_db, ..channel };
            track.monitor = MonitorEntry::default();
        }
        // Only the 388 routing goes back; MONO, the sends' masters and PHONES stay.
        self.mixer = MixerEntry { mode: Routing::Simple, odd_db: 0.0, even_db: 0.0, mon: MonSwitch::Cue, ..self.mixer };
        self.mixer.effects.to_pgm = None;
        self.send_mix();
        self.mark_dirty();
    }

    fn confirm_simple_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_simple {
            return;
        }
        let mut answer = None;
        let response = skin::paper::paper_modal(ctx, "confirm-simple", "Switch to Simple?", 400.0, |ui| {
            ui.label("The buses, ASSIGN and the MONITOR settings go back to the simple setup. Fader, PAN, EQ, TRIM and the input stay as they are.");
            ui.add_space(14.0);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), Layout::right_to_left(Align::Center), |ui| {
                if skin::paper::primary_button(ui, "Continue").clicked() {
                    answer = Some(true);
                }
                if skin::paper::plain_button(ui, "Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer == Some(true) {
            self.apply_simple();
        } else if answer == Some(false) || response.should_close() {
            self.confirm_simple = false;
        }
    }

    fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending.clone() else { return };
        let mut answer = None;
        let mut cancel = false;
        let title = format!("Save changes to {}?", self.project_name());
        let response = skin::paper::paper_modal(ctx, "unsaved-changes", &title, 400.0, |ui| {
            ui.label("If you don't save, the changes since the last save are lost.");
            ui.add_space(14.0);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), Layout::right_to_left(Align::Center), |ui| {
                if skin::paper::primary_button(ui, "Save").clicked() {
                    answer = Some(true);
                }
                if skin::paper::plain_button(ui, "Don't save").clicked() {
                    answer = Some(false);
                }
                if skin::paper::plain_button(ui, "Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if cancel || (response.should_close() && answer.is_none()) {
            self.pending = None;
        }
        if let Some(save) = answer {
            self.pending = None;
            if !save || self.save(Backup::Always) {
                self.perform(action);
            }
        }
    }

    fn handle_file_shortcuts(&mut self, ui: &Ui) {
        // Full screen: Ctrl+Cmd+F as everywhere on macOS, F11 as on Windows. The app's own
        // macOS menu is off, so this is the way back out.
        if ui.input_mut(|i| i.consume_shortcut(&FULLSCREEN) || i.consume_key(Modifiers::NONE, Key::F11)) {
            toggle_fullscreen(ui.ctx());
        }
        let shortcut = |key| KeyboardShortcut::new(Modifiers::COMMAND, key);
        let save_as = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
        let (save_as, save, open, new) = ui.input_mut(|i| {
            (
                i.consume_shortcut(&save_as),
                i.consume_shortcut(&shortcut(Key::S)),
                i.consume_shortcut(&shortcut(Key::O)),
                i.consume_shortcut(&shortcut(Key::N)),
            )
        });
        let (close, quit, settings) = ui.input_mut(|i| {
            (i.consume_shortcut(&shortcut(Key::W)), i.consume_shortcut(&shortcut(Key::Q)), i.consume_shortcut(&shortcut(Key::Comma)))
        });
        if settings {
            self.show_settings = true;
        }
        if close {
            self.request(Pending::Close);
        }
        if quit {
            self.request(Pending::Quit);
        }
        if save_as {
            self.save_as();
        } else if save {
            self.save(Backup::Always);
        }
        if open {
            self.request(Pending::Open(None));
        }
        if new {
            self.request(Pending::New);
        }
        // Shift first: consume_shortcut ignores an extra Shift, so Cmd+Z would also take Cmd+Shift+Z.
        let redo = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        if ui.input_mut(|i| i.consume_shortcut(&redo)) {
            self.redo();
        } else if ui.input_mut(|i| i.consume_shortcut(&shortcut(Key::Z))) {
            self.undo();
        }
    }

    fn edit_menu(&mut self, ui: &mut Ui) {
        let undo = ui.ctx().format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z));
        let redo = ui.ctx().format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z));
        ui.menu_button("Edit", |ui| {
            mac_text(ui);
            let undo_name = self.history.undo_name().map(str::to_string);
            let label = undo_name.as_ref().map_or_else(|| "Undo".to_string(), |n| format!("Undo {n}"));
            if ui.add_enabled(undo_name.is_some(), egui::Button::new(label).shortcut_text(undo)).clicked() {
                self.undo();
            }
            let redo_name = self.history.redo_name().map(str::to_string);
            let label = redo_name.as_ref().map_or_else(|| "Redo".to_string(), |n| format!("Redo {n}"));
            if ui.add_enabled(redo_name.is_some(), egui::Button::new(label).shortcut_text(redo)).clicked() {
                self.redo();
            }
            ui.separator();
            let tip = "Mix tracks live onto one track or a pair: sets the 388 routing in one go";
            if ui.button("Bounce Setup...").on_hover_text(tip).clicked() {
                self.open_bounce();
            }
        });
    }

    fn view_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("View", |ui| {
            mac_text(ui);
            if ui.button("Mixdown Deck...").on_hover_text("The second machine that records the STEREO MASTER").clicked() {
                self.show_deck = true;
                ui.close();
            }
            ui.separator();
            let mut compact = self.compact;
            let tip = "Leaves out EQ, AUX, the effects and the meter keys, so the console fits a low screen at a readable size. \
                       They keep working.";
            if ui.checkbox(&mut compact, "Compact console").on_hover_text(tip).clicked() {
                self.set_compact(compact);
                self.preferences.compact_console = Some(compact);
                self.store_preferences();
            }
        });
    }

    /// Switch the compact console on or off; the window is fitted to it again.
    fn set_compact(&mut self, on: bool) {
        self.compact = on;
        self.compact_pending = false;
        self.fitted_for = None;
    }

    /// At startup, without a choice of the user: the compact console when the full one would
    /// be smaller than [`COMPACT_BELOW`] on this screen.
    fn choose_compact(&mut self, ctx: &egui::Context) {
        if !self.compact_pending || self.editor.settings.open || self.needed.y <= 0.0 {
            return;
        }
        self.compact_pending = false;
        let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) else { return };
        // At zoom 1, minus the menu and title bars (as in `fit_window`).
        let screen = monitor * ctx.zoom_factor() - egui::vec2(0.0, 90.0);
        if (screen.x / self.needed.x).min(screen.y / self.needed.y) < COMPACT_BELOW {
            self.set_compact(true);
            self.status = "Compact console: this screen is low. View, Compact console shows EQ and the effects again".to_string();
        }
    }

    fn file_menu(&mut self, ui: &mut Ui) {
        let command = |ui: &Ui, key| ui.ctx().format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, key));
        ui.menu_button("File", |ui| {
            mac_text(ui);
            if ui.add(egui::Button::new("New").shortcut_text(command(ui, Key::N))).clicked() {
                self.request(Pending::New);
            }
            if ui.add(egui::Button::new("Open...").shortcut_text(command(ui, Key::O))).clicked() {
                self.request(Pending::Open(None));
            }
            // The projects opened or saved lately; ones that are gone are left out.
            let recent: Vec<PathBuf> = self.preferences.recent.iter().filter(|p| p.exists()).cloned().collect();
            ui.add_enabled_ui(!recent.is_empty(), |ui| {
                ui.menu_button("Open Recent", |ui| {
                    mac_text(ui);
                    for dir in &recent {
                        let shown = ui.button(session::project_name(dir)).on_hover_text(dir.display().to_string());
                        if shown.clicked() {
                            self.request(Pending::Open(Some(dir.clone())));
                        }
                    }
                    ui.separator();
                    if ui.button("Clear Menu").clicked() {
                        self.preferences.recent.clear();
                        self.store_preferences();
                    }
                });
            });
            ui.separator();
            if ui.add(egui::Button::new("Save").shortcut_text(command(ui, Key::S))).clicked() {
                self.save(Backup::Always);
            }
            let save_as = ui.ctx().format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S));
            if ui.add(egui::Button::new("Save as...").shortcut_text(save_as)).clicked() {
                self.save_as();
            }
            ui.separator();
            if ui.button("Load 8 audio files...").clicked() {
                self.load_all();
            }
            if ui.add(egui::Button::new("Settings...").shortcut_text(command(ui, Key::Comma))).clicked() {
                self.show_settings = true;
            }
            if ui.button("Tape settings...").clicked() {
                self.show_tape = true;
            }
            if ui.button("Export...").clicked() {
                self.show_export = true;
            }
            ui.separator();
            if ui.add(egui::Button::new("Full screen").shortcut_text(ui.ctx().format_shortcut(&FULLSCREEN))).clicked() {
                toggle_fullscreen(ui.ctx());
            }
            ui.separator();
            if ui.add(egui::Button::new("Close project").shortcut_text(command(ui, Key::W))).clicked() {
                self.request(Pending::Close);
            }
            if ui.add(egui::Button::new("Quit DAW 388").shortcut_text(command(ui, Key::Q))).clicked() {
                self.request(Pending::Quit);
            }
        });
    }

    fn engine_send(&mut self, command: Command) {
        if let Some(engine) = &mut self.engine {
            engine.send(command);
        }
    }

    fn send_channel(&mut self, index: usize) {
        let params = channel_params(&self.tracks[index]);
        self.engine_send(Command::SetChannel(index, params));
    }

    fn send_monitor(&mut self, index: usize) {
        let params = monitor_params(&self.tracks[index].monitor);
        self.engine_send(Command::SetMonitor(index, params));
    }

    fn send_mixer(&mut self) {
        let output_channels = self.output.as_ref().map_or(0, |o| o.channels);
        let params = mixer_params(&self.mixer, &self.preferences, output_channels);
        self.engine_send(Command::SetMixer(params));
    }

    /// Bring the engine's whole mixer in line with the app's.
    fn send_mix(&mut self) {
        for index in 0..TRACKS {
            self.send_channel(index);
            self.send_monitor(index);
            let solo = self.tracks[index].solo;
            self.engine_send(Command::SetSolo(index, solo));
        }
        self.send_mixer();
        self.engine_send(Command::SetMaster(db_to_gain(self.master_db)));
    }

    /// Whether an armed track gets anything to record: DIRECT from a channel with an input, or
    /// a channel assigned to its bus. Only for a warning, so it does not look at PAN or at
    /// whether a RMX channel's track has audio.
    fn feeds(&self, index: usize) -> bool {
        let track = &self.tracks[index];
        if track.channel.direct {
            (track.channel.source != ChannelSource::Rmx || track.channel.auto) && track.input.is_some()
        } else {
            self.tracks.iter().any(|t| t.channel.assign[index / 2])
        }
    }

    fn play(&mut self) {
        self.engine_send(Command::Play);
    }

    /// On the 388 every transport key except PLAY and RTZ switches REPEAT off; in cycle mode it
    /// stays on, as in Logic.
    fn transport_key_pressed(&mut self) {
        if self.repeat && self.repeat_mode == RepeatMode::Tape {
            self.set_repeat(false);
        }
    }

    fn stop(&mut self) {
        self.transport_key_pressed();
        self.engine_send(Command::Stop);
    }

    fn rewind(&mut self) {
        self.transport_key_pressed();
        self.engine_send(Command::Rewind);
    }

    fn fast_forward(&mut self) {
        self.transport_key_pressed();
        self.engine_send(Command::FastForward);
    }

    fn rtz(&mut self) {
        self.engine_send(Command::ReturnToZero);
    }

    fn search_to_cue(&mut self) {
        self.transport_key_pressed();
        self.engine_send(Command::SearchToCue);
    }

    fn reset_zero(&mut self) {
        self.engine_send(Command::ResetZero);
    }

    fn mark_cue(&mut self) {
        self.engine_send(Command::MarkCue);
    }

    fn set_repeat(&mut self, on: bool) {
        self.repeat = on;
        self.engine_send(Command::SetRepeat(on));
        if on && self.cue_seconds.is_none_or(|cue| cue <= self.zero_seconds) {
            self.status = "REPEAT runs from the zero point to the CUE point: set a CUE point after the zero point first".into();
        }
    }

    fn set_repeat_mode(&mut self, mode: RepeatMode) {
        if mode != self.repeat_mode {
            self.repeat_mode = mode;
            self.engine_send(Command::SetStyle(style_of(mode)));
            self.mark_dirty();
        }
    }

    fn send_pitch(&mut self) {
        let pitch = self.pitch_ratio();
        self.engine_send(Command::SetPitch(pitch));
        self.mark_dirty();
    }

    /// REC FUNCTION for a track: ready to record, or safe.
    fn toggle_arm(&mut self, index: usize) {
        let armed = !self.tracks[index].armed;
        if armed && self.refuse_unresolved(index) {
            return;
        }
        self.tracks[index].armed = armed;
        self.link_touched = Some(index);
        self.engine_send(Command::SetArmed(index, armed));
        if armed && !self.feeds(index) && self.mixer.mode == Routing::Simple {
            self.status = format!("Track {} receives nothing: choose an input", index + 1);
        } else if armed && !self.feeds(index) {
            self.status = format!(
                "Track {} receives nothing: switch on DIRECT with an input (MIC or LINE), or ASSIGN a channel to bus {}",
                index + 1,
                index + 1
            );
        } else if armed && self.unheard(index) {
            let n = index + 1;
            self.status = format!(
                "Track {n} records, but you won't hear it: channel {n} is not on L-R, and the MONITOR section only \
                 reaches STEREO when no channel is on L-R"
            );
        }
    }

    /// In 388 mode: the channel is off L-R while others are on it, so neither the channel nor the
    /// MONITOR section reaches STEREO.
    fn unheard(&self, index: usize) -> bool {
        self.mixer.mode == Routing::Classic && !self.tracks[index].channel.lr && self.tracks.iter().any(|t| t.channel.lr)
    }

    /// REC: check what recording needs, then start it.
    fn record(&mut self) {
        if self.project_dir.is_none() {
            self.status = "Save the project first: the take goes into the project folder".into();
            if !self.save_as() {
                return;
            }
        }
        let silent: Vec<String> = (0..TRACKS).filter(|&i| self.tracks[i].armed && !self.feeds(i)).map(|i| (i + 1).to_string()).collect();
        if !silent.is_empty() {
            self.status = format!("Note: track {} receives nothing and records silence", silent.join(", "));
        }
        if self.vari && self.pitch_percent.abs() > 0.001 && silent.is_empty() {
            // As on tape: what is recorded fast plays back slower and lower, and the other way round.
            let (way, sound) = if self.pitch_percent > 0.0 { ("+", "slower and lower") } else { ("", "faster and higher") };
            self.status = format!("Recording at {way}{:.1}%: plays back {sound} at normal speed", self.pitch_percent);
        }
        self.engine_send(Command::Record);
    }

    fn set_insert(&mut self, insert: bool) {
        self.insert = insert;
        self.engine_send(Command::SetInsert(insert));
        self.mark_dirty();
    }

    fn set_auto_punch(&mut self, auto: bool) {
        self.auto_punch = auto;
        self.engine_send(Command::SetAutoPunch(auto));
        self.mark_dirty();
        if auto && self.cue_seconds.is_none_or(|cue| cue <= self.zero_seconds) {
            self.status = "AUTO PUNCH records from the zero point to the CUE point: set a CUE point after the zero point first".into();
        }
    }

    /// Pick up takes the writer finished and queue them for their tracks.
    fn poll_takes(&mut self) {
        while let Ok(event) = self.written_rx.try_recv() {
            let take = match event {
                WriterEvent::Take(take) => take,
                WriterEvent::Mix(mix) => {
                    self.mix_done(mix);
                    continue;
                }
            };
            if take.frames == 0 {
                let _ = std::fs::remove_file(&take.path);
                continue;
            }
            let track = take.track;
            if track < TRACKS {
                self.queued_takes[track].push_back(take);
                self.start_compose(track);
            }
        }
        if self.engine.as_ref().is_some_and(EngineHandle::take_overflow) {
            self.status = "Note: the recording stuttered, some audio was lost".into();
        }
    }

    /// Change the metronome and tell the engine.
    fn set_metronome(&mut self, metronome: MetronomeSettings) {
        if metronome == self.metronome {
            return;
        }
        self.metronome = metronome;
        self.engine_send(Command::SetClick(metronome.click));
        self.engine_send(Command::SetClickAlways(metronome.always));
        self.engine_send(Command::SetMeter(meter_of(&metronome)));
        self.engine_send(Command::SetClickVolume(db_to_gain(metronome.volume_db)));
        self.engine_send(Command::SetCountIn(metronome.count_in));
        self.mark_dirty();
    }

    /// TAP: the tempo of the last presses, once there are at least two close enough together.
    fn tap(&mut self) -> Option<f64> {
        let now = self.now;
        // A pause of more than two seconds starts a new count.
        if self.taps.last().is_some_and(|last| now - last > 2.0) {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > 5 {
            self.taps.remove(0);
        }
        let (first, last) = (self.taps.first()?, self.taps.last()?);
        let intervals = self.taps.len() - 1;
        if intervals == 0 {
            return None;
        }
        let beat = (last - first) / intervals as f64;
        // A tap is a beat of the time signature; the tempo counts quarter notes.
        let quarter = beat * f64::from(self.metronome.unit) / 4.0;
        Some((60.0 / quarter).clamp(20.0, 400.0))
    }

    fn metronome_settings(&mut self, ui: &mut Ui) {
        skin::paper::section_title(ui, "Metronome");
        ui.add_space(4.0);
        let mut metronome = self.metronome;
        egui::Grid::new("metronome-settings").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Volume");
            ui.add(egui::Slider::new(&mut metronome.volume_db, -40.0..=6.0).suffix(" dB").fixed_decimals(1));
            ui.end_row();
            ui.label("Count-in");
            let text = |bars: u8| match bars {
                0 => "Off".to_string(),
                1 => "1 bar".to_string(),
                n => format!("{n} bars"),
            };
            egui::ComboBox::from_id_salt("count-in").selected_text(text(metronome.count_in)).width(120.0).show_ui(ui, |ui| {
                for bars in [0, 1, 2] {
                    ui.selectable_value(&mut metronome.count_in, bars, text(bars));
                }
            });
            ui.end_row();
            ui.label("Click");
            skin::paper::check(ui, &mut metronome.always, "Also during normal playback (otherwise only when recording)");
            ui.end_row();
        });
        ui.label(
            RichText::new(
                "Bar 1 starts at the beginning of the tape, so RESET does not shift the rhythm. The click is only heard \
                 and never ends up in a recording. The count-in happens on REC from stop; the tape waits, then starts on the beat. \
                 Tempo, time signature and these settings are saved with the project.",
            )
            .size(11.0)
            .color(skin::paper::INK_SOFT),
        );
        self.set_metronome(metronome);
    }

    fn punch_settings(&mut self, ui: &mut Ui) {
        skin::paper::section_title(ui, "AUTO PUNCH");
        ui.add_space(4.0);
        let mut pre_roll = self.pre_roll_seconds;
        let text = |seconds: f64| if seconds == 0.0 { "Off".to_string() } else { format!("{seconds:.0} s") };
        egui::Grid::new("punch-settings").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Pre-roll");
            egui::ComboBox::from_id_salt("pre-roll").selected_text(text(pre_roll)).width(120.0).show_ui(ui, |ui| {
                for seconds in PRE_ROLLS {
                    ui.selectable_value(&mut pre_roll, seconds, text(seconds));
                }
            });
            ui.end_row();
        });
        skin::paper::note(
            ui,
            "With PUNCH on, REC from stop starts this long before the zero point, so you can play along before the \
             punch-in; with REPEAT every pass does. If the tape stands earlier, it starts there. Saved with the project.",
        );
        if pre_roll != self.pre_roll_seconds {
            self.pre_roll_seconds = pre_roll;
            if let Some(engine) = &mut self.engine {
                engine.set_pre_roll_seconds(pre_roll);
            }
            self.mark_dirty();
        }
    }

    fn update_meters(&mut self, dt: f32) {
        let Some(engine) = &mut self.engine else { return };
        engine.collect_garbage();
        // VU-like fall of about 20 dB per second for the TRK bars of the MONITOR section.
        let fall = 20.0 * dt;
        let now = self.now;
        let classic = self.mixer.mode == Routing::Classic;
        for (index, track) in self.tracks.iter_mut().enumerate() {
            let peaks = engine.take_track_peaks(index);
            // The PRE peak lies after the EQ: where the 388's OL looks.
            if overload(peaks.pre) {
                track.ol_until = now + OL_HOLD;
            }
            let energy = engine.take_track_energy(index);
            let (trk_peak, trk_energy) = (engine.take_trk_peak(index), engine.take_trk_energy(index));
            // On the 388 the meter of track N is its TRK/PGM meter: what its MONITOR hears (the
            // bus going to the track, or the tape). The simple mode has no MONITOR section: there
            // it shows the channel, before or after the fader.
            let (level, peak) = if classic {
                (trk_energy, trk_peak)
            } else if self.meter_post {
                (energy.post, peaks.post)
            } else {
                (energy.pre, peaks.pre)
            };
            track.vu.step(dt, skin::vu::target(level));
            if peak > VU_PEAK {
                track.peak_until = now + OL_HOLD;
            }
            let trk = gain_to_db(trk_peak);
            track.trk_meter_db = trk.max(track.trk_meter_db - fall);
        }
        // Both sources are read every frame, so the one not shown does not pile up.
        let (master, sends) = (engine.take_master_energy(), engine.take_send_energy());
        let (master_peaks, send_peaks) = (engine.take_master_peaks(), engine.take_send_peaks());
        // The OL of the STEREO MASTER watches the mix whatever the METER switch shows.
        if master_peaks.iter().any(|&p| clips(p)) {
            self.master_ol_until = now + MASTER_OL_HOLD;
        }
        let (energy, peaks) = if self.mixer.meter == MeterSwitch::AuxEff { (sends, send_peaks) } else { (master, master_peaks) };
        for side in 0..2 {
            if peaks[side] > VU_PEAK {
                self.big_ol_until[side] = now + OL_HOLD;
            }
            self.big_vu[side].step(dt, skin::vu::target(energy[side]));
        }
        let position = engine.position_seconds();
        let length = self.tracks.iter().map(|t| track_end(&t.regions)).fold(0.0, f64::max);
        self.reels.advance(position, length, dt);
    }

    fn handle_keys(&mut self, ui: &Ui) {
        if ui.memory(|m| m.focused().is_some()) {
            return;
        }
        let keys = ui.input(|i| {
            [Key::Space, Key::Home, Key::C, Key::Comma, Key::Period, Key::R, Key::K].map(|k| i.key_pressed(k) && i.modifiers.is_none())
        });
        let [space, home, c, comma, period, r, k] = keys;
        if k {
            self.toggle_key(midi::Control::Click);
        }
        if r {
            self.record();
        }
        if space {
            if self.engine.as_ref().is_some_and(|e| e.motion() != Motion::Stopped) { self.stop() } else { self.play() }
        }
        if home {
            self.rtz();
        }
        if c {
            self.set_repeat(!self.repeat);
        }
        if comma {
            self.rewind();
        }
        if period {
            self.fast_forward();
        }
    }

    /// The header: File and Edit on the left, the project in the middle, status, saved and full
    /// screen on the right. The output device lives in Settings; Simple / 388 on the console.
    fn header(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.horizontal(|ui| {
            // Menus as plain text that lights up under the mouse, no button frames.
            ui.scope(|ui| {
                let widgets = &mut ui.visuals_mut().widgets;
                for state in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
                    state.weak_bg_fill = Color32::TRANSPARENT;
                    state.bg_stroke = Stroke::NONE;
                }
                widgets.inactive.fg_stroke = Stroke::new(1.0, palette::TEXT);
                widgets.hovered.fg_stroke = Stroke::new(1.0, palette::CREAM);
                mac_text(ui);
                self.file_menu(ui);
                self.edit_menu(ui);
                self.view_menu(ui);
                self.help_menu(ui);
            });
            let name = format!("{}{}", self.project_name(), if self.dirty { " (modified)" } else { "" });
            ui.painter().text(full.center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(12.0), palette::TEXT_DIM);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if fullscreen_icon(ui).clicked() {
                    toggle_fullscreen(ui.ctx());
                }
                if let Some(saved) = &self.saved_label
                    && !self.dirty
                {
                    ui.add_space(6.0);
                    ui.label(RichText::new(saved).color(palette::GREEN).size(11.0));
                }
                // The status keeps clear of the project name in the middle.
                let room = (ui.available_width() - full.width() / 2.0 - 120.0).max(0.0);
                let colour = if self.engine.is_some() { palette::TEXT_DIM } else { palette::LED };
                ui.add_sized(vec2(room, 16.0), egui::Label::new(RichText::new(&self.status).color(colour).size(11.0)).truncate());
            });
        });
    }

    /// The LED counter: min:sec, the CUE point, the pitch and the bar and beat, `width` wide
    /// including its frame.
    fn led_counter(&self, ui: &mut Ui, width: f32) {
        let (counter, motion) = self.engine.as_ref().map_or((0.0, Motion::Stopped), |e| (e.counter_seconds(), e.motion()));
        let cue_counter = self.cue_seconds.map(|cue| cue - self.zero_seconds);
        let (tape, count_in) = self.engine.as_ref().map_or((0.0, 0.0), |e| (e.position_seconds(), e.count_in_seconds()));
        let (bar, beat) = meter_of(&self.metronome).bar_and_beat(tape - count_in);
        Frame::new()
            .fill(Color32::from_rgb(0x12, 0x08, 0x07))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(14, 6))
            .stroke(Stroke::new(2.0, palette::EDGE))
            .show(ui, |ui| {
                // The frame adds its margins (14 each side) and its stroke (2 each side).
                ui.set_width(width - 32.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(format_counter(counter)).monospace().size(34.0).color(palette::LED));
                    let cue = cue_counter.map_or("CUE  --:--.-".to_string(), |c| format!("CUE  {}", format_counter(c)));
                    let pitch = if self.vari { format!("   PITCH {:+.1}%", self.pitch_percent) } else { String::new() };
                    ui.label(RichText::new(format!("{cue}{pitch}")).monospace().size(11.0).color(Color32::from_rgb(0xc8, 0x55, 0x3c)));
                    let bars = if motion == Motion::CountingIn {
                        format!("COUNT-IN  {}.{}", bar, beat)
                    } else {
                        format!("BAR  {bar}.{beat}   {}/{}", self.metronome.beats, self.metronome.unit)
                    };
                    ui.label(RichText::new(bars).monospace().size(11.0).color(Color32::from_rgb(0xc8, 0x55, 0x3c)));
                });
            });
    }

    /// REW, F FWD, STOP, PLAY and REC.
    fn transport_keys(&mut self, ui: &mut Ui) {
        let motion = self.engine.as_ref().map_or(Motion::Stopped, EngineHandle::motion);
        let rec_mode = self.engine.as_ref().map_or(RecMode::Off, EngineHandle::rec_mode);
        let blink = (self.now * 2.0).fract() < 0.5;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let big =
                |label, symbol, lit| KeyCap::new(label, keys::LARGE).colour(KeyColour::Grey).symbol(symbol).lamp(lit, palette::LED_GREEN);
            let rew = big("REW", Symbol::Rewind, motion == Motion::Rewinding).show(ui).on_hover_text("Rewind (,)");
            self.midi_target(&rew, midi::Control::Rew);
            if rew.clicked() {
                self.rewind();
            }
            let ffwd = big("F FWD", Symbol::Forward, motion == Motion::Forwarding).show(ui).on_hover_text("Fast forward (.)");
            self.midi_target(&ffwd, midi::Control::FFwd);
            if ffwd.clicked() {
                self.fast_forward();
            }
            let stop = KeyCap::new("STOP", keys::LARGE).colour(KeyColour::Grey).symbol(Symbol::Stop);
            let stop = stop.show(ui).on_hover_text("Stop (space)");
            self.midi_target(&stop, midi::Control::Stop);
            if stop.clicked() {
                self.stop();
            }
            let play =
                big("PLAY", Symbol::Play, motion == Motion::Playing).show(ui).on_hover_text("Play; while recording: punch-out (space)");
            self.midi_target(&play, midi::Control::Play);
            if play.clicked() {
                self.play();
            }
            // REC: blinks when record-ready, lit while recording.
            let lit = rec_mode == RecMode::Recording || (rec_mode == RecMode::Ready && blink);
            let rec = KeyCap::new("REC", keys::LARGE).colour(KeyColour::Grey).symbol(Symbol::Record).lamp(lit, palette::LED);
            let rec = rec.show(ui).on_hover_text("Record on the tracks with REC FUNCTION (R); while playing: punch-in");
            self.midi_target(&rec, midi::Control::Rec);
            if rec.clicked() {
                self.record();
            }
        });
    }

    /// The tape deck's keys on five columns, the columns of the large transport keys: the
    /// function keys above them, pitch, tape and export under them, tempo and metre at the bottom.
    fn transport(&mut self, ui: &mut Ui) {
        use console::{place, tag};
        let motion = self.engine.as_ref().map_or(Motion::Stopped, EngineHandle::motion);
        let (tape, count_in) = self.engine.as_ref().map_or((0.0, 0.0), |e| (e.position_seconds(), e.count_in_seconds()));
        let meter = meter_of(&self.metronome);
        // The tape's bar grid; during the count-in it runs ahead of the waiting tape.
        let grid = tape - count_in;
        let on_beat = (grid / meter.beat_seconds()).fract() < 0.15
            && (motion == Motion::CountingIn || (motion == Motion::Playing && self.metronome.click));
        // A small key with its label above it.
        const SMALL_H: f32 = 33.0;
        let key_box = vec2(48.0, SMALL_H);
        column(ui, 262.0, |ui| {
            // As wide as the tape deck above and the panel below.
            self.led_counter(ui, 262.0);
            ui.add_space(10.0);
            let (block, _) = ui.allocate_exact_size(vec2(262.0, 214.0), Sense::hover());
            let top = block.top();
            // The five columns of the large keys (44 wide, 6 apart).
            let col = |i: usize| block.center().x + (i as f32 - 2.0) * 50.0;

            // Row 1: the memory keys and RTZ.
            let repeat_tip = match self.repeat_mode {
                RepeatMode::Tape => "Repeat from the zero point to the CUE point; the tape rewinds each time (C)",
                RepeatMode::Cycle => "Repeat from the zero point to the CUE point; jumps straight back (C)",
            };
            let reset = place(ui, col(0), top, key_box, |ui| KeyCap::new("RESET", keys::SMALL).show(ui))
                .on_hover_text("Set the counter to 00:00: the zero point is here");
            self.midi_target(&reset, midi::Control::Reset);
            if reset.clicked() {
                self.reset_zero();
            }
            let cue = place(ui, col(1), top, key_box, |ui| KeyCap::new("CUE", keys::SMALL).show(ui))
                .on_hover_text("Remember this spot as the CUE point");
            self.midi_target(&cue, midi::Control::Cue);
            if cue.clicked() {
                self.mark_cue();
            }
            let stc = place(ui, col(2), top, key_box, |ui| KeyCap::new("STC", keys::SMALL).show(ui))
                .on_hover_text("To the CUE point (Search To Cue)");
            self.midi_target(&stc, midi::Control::Stc);
            if stc.clicked() {
                self.search_to_cue();
            }
            let repeat = self.repeat;
            let repeat_key =
                place(ui, col(3), top, key_box, |ui| KeyCap::new("REPEAT", keys::SMALL).lamp(repeat, palette::LED_GREEN).show(ui))
                    .on_hover_text(repeat_tip);
            self.midi_target(&repeat_key, midi::Control::Repeat);
            if repeat_key.clicked() {
                self.toggle_key(midi::Control::Repeat);
            }
            let rtz = place(ui, col(4), top, key_box, |ui| KeyCap::new("RTZ", keys::SMALL).show(ui))
                .on_hover_text("Back to the zero point (Home)");
            self.midi_target(&rtz, midi::Control::Rtz);
            if rtz.clicked() {
                self.rtz();
            }

            // Row 2: recording and the click.
            let row = top + 38.0;
            let insert = self.insert;
            let insert_key =
                place(ui, col(0), row, key_box, |ui| KeyCap::new("INSERT", keys::SMALL).lamp(insert, palette::LED_GREEN).show(ui))
                    .on_hover_text("Armed tracks play the tape until the punch-in, then switch to the input");
            self.midi_target(&insert_key, midi::Control::Insert);
            if insert_key.clicked() {
                self.toggle_key(midi::Control::Insert);
            }
            let punch = self.auto_punch;
            let punch_key =
                place(ui, col(1), row, key_box, |ui| KeyCap::new("PUNCH", keys::SMALL).lamp(punch, palette::LED_GREEN).show(ui))
                    .on_hover_text(
                        "AUTO PUNCH: after REC, record only from the zero point to the CUE point (with REPEAT, again and again)",
                    );
            self.midi_target(&punch_key, midi::Control::Punch);
            if punch_key.clicked() {
                self.toggle_key(midi::Control::Punch);
            }
            let mut metronome = self.metronome;
            // Flashes on the beat while the tape runs or counts in; steady while stopped.
            let lit = if matches!(motion, Motion::Playing | Motion::CountingIn) { on_beat } else { metronome.click };
            let click_key = place(ui, col(2), row, key_box, |ui| KeyCap::new("CLICK", keys::SMALL).lamp(lit, palette::LED_ORANGE).show(ui))
                .on_hover_text("Metronome on or off (K); the LED ticks along");
            self.midi_target(&click_key, midi::Control::Click);
            if click_key.clicked() {
                self.toggle_key(midi::Control::Click);
                metronome.click = self.metronome.click;
            }
            let tap_key =
                place(ui, col(3), row, key_box, |ui| KeyCap::new("TAP", keys::SMALL).show(ui)).on_hover_text("Tap a few times in tempo");
            self.midi_target(&tap_key, midi::Control::Tap);
            if tap_key.clicked()
                && let Some(bpm) = self.tap()
            {
                metronome.bpm = bpm;
            }

            // Row 3: the large transport keys.
            let keys_row = egui::Rect::from_min_size(egui::pos2(col(0) - 22.0, top + 80.0), vec2(244.0, 47.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(keys_row), |ui| self.transport_keys(ui));

            // Row 4: pitch, tape and export.
            let row = top + 136.0;
            tag(ui, egui::pos2(col(0), row + 5.0), egui::Align2::CENTER_CENTER, "PITCH");
            // The speed is fixed while recording: the knob and VARI/FIX wait for the take to end.
            let recording = self.engine_recording();
            let vari = self.vari;
            let knob = place(ui, col(0), row + 13.0, vec2(30.0, 30.0), |ui| {
                knob(ui, &mut self.pitch_percent, -PITCH_PERCENT..=PITCH_PERCENT, 0.0, palette::CREAM, 30.0, vari && !recording)
            })
            .on_hover_text("PITCH: speed and pitch, plus or minus 15% (double-click: 0%)");
            if knob.changed() || knob.double_clicked() {
                self.send_pitch();
            }
            self.midi_target(&knob, midi::Control::Pitch);
            for (i, (is_vari, label, tip)) in
                [(true, "VARI", "The PITCH knob works"), (false, "FIX", "Normal speed, the PITCH knob is fixed")].into_iter().enumerate()
            {
                let on = vari == is_vari;
                let key = place(ui, col(1 + i), row, key_box, |ui| {
                    ui.add_enabled_ui(!recording, |ui| KeyCap::new(label, keys::SMALL).lamp(on, palette::LED_GREEN).show(ui)).inner
                })
                .on_hover_text(tip);
                // VARI and FIX are one target: MIDI on is VARI, off is FIX.
                self.midi_target(&key, midi::Control::Vari);
                if key.clicked() && !on {
                    self.toggle_key(midi::Control::Vari);
                }
            }
            let machine = self.tape.mode == TapeMode::Machine;
            let tip = format!("{}: the character of the tape on playback (speed, type, saturation, wow, noise)", tape_label(&self.tape));
            if place(ui, col(3), row, key_box, |ui| KeyCap::new("TAPE", keys::SMALL).lamp(machine, palette::LED_GREEN).show(ui))
                .on_hover_text(tip)
                .clicked()
            {
                self.show_tape = true;
            }
            let running = self.running_export.is_some();
            if place(ui, col(4), row, key_box, |ui| KeyCap::new("EXPORT", keys::SMALL).lamp(running, palette::LED_GREEN).show(ui))
                .on_hover_text("Stereo bounce (WAV, AIFF or MP3) and separate tracks (WAV or AIFF)")
                .clicked()
            {
                self.show_export = true;
            }

            // Row 5: tempo and metre.
            let row = top + 186.0;
            tag(ui, egui::pos2(col(0) - 22.0, row + 10.0), egui::Align2::LEFT_CENTER, "TEMPO");
            place(ui, (col(1) + col(2)) / 2.0 - 12.0, row, vec2(84.0, 20.0), |ui| {
                keys::led_style(ui);
                ui.add(egui::DragValue::new(&mut metronome.bpm).range(20.0..=400.0).speed(0.2).fixed_decimals(1).suffix(" BPM"))
                    .on_hover_text("Tempo in quarter notes per minute (drag, or click and type)");
            });
            tag(ui, egui::pos2(col(3) - 14.0, row + 10.0), egui::Align2::RIGHT_CENTER, "METER");
            place(ui, col(3) + 18.0, row, vec2(56.0, 20.0), |ui| {
                keys::led_style(ui);
                let signature = format!("{}/{}", metronome.beats, metronome.unit);
                egui::ComboBox::from_id_salt("time-signature").selected_text(signature).width(48.0).show_ui(ui, |ui| {
                    for (beats, unit) in TIME_SIGNATURES {
                        let chosen = (metronome.beats, metronome.unit) == (beats, unit);
                        if ui.selectable_label(chosen, format!("{beats}/{unit}")).clicked() {
                            (metronome.beats, metronome.unit) = (beats, unit);
                        }
                    }
                });
            });
            self.set_metronome(metronome);
        });
    }

    /// The output device chooser. Returns the new choice (`Some(None)`: the default device).
    fn device_combo(&self, ui: &mut Ui, id: &str) -> Option<Option<String>> {
        let selected = match (&self.output, &self.preferences.output_device) {
            (Some(output), None) => format!("Default ({})", output.device),
            (Some(output), Some(_)) => output.device.clone(),
            (None, _) => "None (silent clock)".into(),
        };
        let mut choice = None;
        egui::ComboBox::from_id_salt(id).selected_text(selected).width(260.0).show_ui(ui, |ui| {
            if ui.selectable_label(self.preferences.output_device.is_none(), "System default device").clicked() {
                choice = Some(None);
            }
            for device in &self.devices {
                let chosen = self.preferences.output_device.as_deref() == Some(device.name.as_str());
                if ui.selectable_label(chosen, &device.name).clicked() {
                    choice = Some(Some(device.name.clone()));
                }
            }
        });
        choice
    }

    fn audio_settings(&mut self, ui: &mut Ui) {
        skin::paper::section_title(ui, "Audio");
        ui.add_space(4.0);
        let mut wanted = self.preferences.clone();
        egui::Grid::new("audio-settings").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Output");
            if let Some(choice) = self.device_combo(ui, "settings-output-device") {
                wanted.output_device = choice;
            }
            ui.end_row();

            let info = self.chosen_device_info().cloned().unwrap_or_default();
            ui.label("Sample rate");
            let rate_text = |rate: Option<u32>| rate.map_or("From the device".to_string(), |r| format!("{:.1} kHz", f64::from(r) / 1000.0));
            egui::ComboBox::from_id_salt("sample-rate").selected_text(rate_text(wanted.sample_rate)).width(260.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut wanted.sample_rate, None, rate_text(None));
                for rate in &info.sample_rates {
                    ui.selectable_value(&mut wanted.sample_rate, Some(*rate), rate_text(Some(*rate)));
                }
            });
            ui.end_row();

            ui.label("Buffer");
            let buffer_text = |frames: Option<u32>| frames.map_or("Device default".to_string(), |n| format!("{n} samples"));
            egui::ComboBox::from_id_salt("buffer-size").selected_text(buffer_text(wanted.buffer_frames)).width(260.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut wanted.buffer_frames, None, buffer_text(None));
                for frames in BUFFER_SIZES.iter().copied().filter(|n| info.buffer_range.is_none_or(|(min, max)| (min..=max).contains(n))) {
                    ui.selectable_value(&mut wanted.buffer_frames, Some(frames), buffer_text(Some(frames)));
                }
            });
            ui.end_row();

            ui.label("Input");
            let input_text = |name: &Option<String>| name.clone().unwrap_or_else(|| "None (no recording)".into());
            egui::ComboBox::from_id_salt("input-device").selected_text(input_text(&wanted.input_device)).width(260.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut wanted.input_device, None, input_text(&None));
                for device in &self.input_devices {
                    let label = format!("{} ({} inputs)", device.name, device.channels);
                    ui.selectable_value(&mut wanted.input_device, Some(device.name.clone()), label);
                }
            });
            ui.end_row();

            ui.label("Monitoring");
            skin::paper::check(ui, &mut wanted.software_monitoring, "Through DAW 388 (off: direct monitoring on the interface)");
            ui.end_row();

            // AUX and EFF to free outputs of the interface; 1 and 2 carry the main output.
            let output_channels = self.output.as_ref().map_or(0, |o| o.channels);
            let output_text = |c: Option<u16>| match c {
                None => "None".to_string(),
                Some(c) if c > output_channels => format!("Output {c} (not on this device)"),
                Some(c) => format!("Output {c}"),
            };
            for (label, id, choice) in
                [("AUX output", "aux-output", &mut wanted.aux_output), ("EFF output", "eff-output", &mut wanted.eff_output)]
            {
                ui.label(label);
                egui::ComboBox::from_id_salt(id).selected_text(output_text(*choice)).width(260.0).show_ui(ui, |ui| {
                    ui.selectable_value(choice, None, output_text(None));
                    for c in 3..=output_channels {
                        ui.selectable_value(choice, Some(c), output_text(Some(c)));
                    }
                });
                ui.end_row();
            }

            ui.label("Latency");
            ui.horizontal(|ui| {
                let automatic =
                    self.engine.as_ref().map_or(0.0, |e| e.compensation_seconds() * 1000.0) - f64::from(wanted.latency_offset_ms);
                ui.label(format!("automatic {automatic:.1} ms, plus"));
                ui.add(egui::DragValue::new(&mut wanted.latency_offset_ms).range(-100.0..=100.0).speed(0.1).suffix(" ms"));
            });
            ui.end_row();
        });
        let channels = self.output.as_ref().and_then(|o| o.input.as_ref()).map_or(0, |i| i.channels);
        if channels > 0 {
            ui.add_space(4.0);
            ui.label(RichText::new("Input per channel (MIC and LINE)").size(12.0));
            let mut changed = Vec::new();
            egui::Grid::new("track-inputs").num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
                for (index, track) in self.tracks.iter().enumerate() {
                    let mut input = track.input;
                    let text = |c: Option<u16>| c.map_or("none".to_string(), |c| format!("in {c}"));
                    ui.label(format!("Channel {}", index + 1));
                    egui::ComboBox::from_id_salt(("track-input", index)).selected_text(text(input)).width(70.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut input, None, text(None));
                        for c in 1..=channels {
                            ui.selectable_value(&mut input, Some(c), text(Some(c)));
                        }
                    });
                    if input != track.input {
                        changed.push((index, input));
                    }
                    if index % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
            for (index, input) in changed {
                self.tracks[index].input = input;
                self.send_channel(index);
                self.mark_dirty();
            }
        }
        let now = match &self.output {
            Some(output) => {
                let input = match (&output.input, &output.input_error) {
                    (Some(input), _) => format!("; input {} ({} channels)", input.device, input.channels),
                    (None, Some(error)) => format!("; input: {error}"),
                    (None, None) => String::new(),
                };
                format!("Now: {}, {}{input}", output.device, describe_output(output))
            }
            None => "Now: no audio output, the transport runs on without sound".into(),
        };
        ui.label(RichText::new(now).size(11.0).color(skin::paper::INK_SOFT));
        ui.label(
            RichText::new(
                "A smaller buffer gives less latency but asks more of the computer. If the device goes away, \
                 DAW 388 switches to the default device and back as soon as it returns. These settings apply \
                 to the app, not per project.",
            )
            .size(11.0)
            .color(skin::paper::INK_SOFT),
        );
        self.set_output(wanted);
    }

    /// The export as the app stands now, or why it cannot start.
    fn export_job(&self) -> Result<ExportJob, String> {
        let Some(dir) = &self.project_dir else {
            return Err("Save the project first: the export goes into the project's export folder".into());
        };
        let choices = &self.export;
        let tracks: [ExportTrack; TRACKS] =
            std::array::from_fn(|i| ExportTrack { name: self.tracks[i].name.clone(), regions: self.tracks[i].regions.clone() });
        let sources = tracks
            .iter()
            .flat_map(|t| &t.regions)
            .filter_map(|r| self.sources.get(r.source).and_then(|s| s.clip.clone()).map(|clip| (r.source, clip)))
            .collect();
        let longest = tracks.iter().map(|t| track_end(&t.regions)).fold(0.0, f64::max);
        if longest <= 0.0 {
            return Err("There is nothing on the tape to export yet".into());
        }
        let range = if choices.to_cue {
            let end = self.cue_seconds.filter(|cue| *cue > self.zero_seconds).unwrap_or(longest);
            (self.zero_seconds, end)
        } else {
            (0.0, longest)
        };
        let stems: Vec<(usize, StemKind)> = if choices.stems {
            (0..TRACKS).filter(|i| choices.stem_tracks[*i] && !tracks[*i].regions.is_empty()).map(|i| (i, choices.stem_kind)).collect()
        } else {
            Vec::new()
        };
        if !choices.stereo && stems.is_empty() {
            return Err("Choose a stereo bounce or separate tracks".into());
        }
        Ok(ExportJob {
            rate: choices.rate.unwrap_or_else(|| self.project_rate()),
            tracks,
            sources,
            channels: std::array::from_fn(|i| channel_params(&self.tracks[i])),
            monitors: std::array::from_fn(|i| monitor_params(&self.tracks[i].monitor)),
            // An export records nothing: the returns go to the stereo bus, also with TO PGM on.
            mixer: MixerParams { rtn_to_pgm: None, ..mixer_params(&self.mixer, &self.preferences, 2) },
            master: db_to_gain(self.master_db),
            tape: tape_params(&self.tape),
            meter: meter_of(&self.metronome),
            range,
            stereo: choices.stereo.then_some(choices.stereo_tape),
            stems,
            from_zero: choices.from_zero,
            dir: self.export_folder(dir),
            project: choices.base(&self.project_name()),
            format: choices.format,
            depth: choices.depth,
            through: choices.through,
        })
    }

    fn start_export(&mut self) {
        let job = match self.export_job() {
            Ok(job) => job,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let progress = Arc::new(Progress::default());
        let (tx, rx) = channel();
        let shared = Arc::clone(&progress);
        self.running_export = Some(RunningExport { progress, result: rx });
        self.status = "Exporting...".into();
        self.platform.spawn(Box::new(move || {
            let _ = tx.send(export::run(&job, &shared));
        }));
    }

    /// Pick up a finished export.
    /// Where exports of the project in `dir` go: the chosen folder while it is there, else next
    /// to the project.
    fn export_folder(&self, dir: &Path) -> PathBuf {
        self.export_dir.clone().filter(|d| d.is_dir()).unwrap_or_else(|| session::default_export_dir(dir))
    }

    fn poll_export(&mut self) {
        let Some(running) = &self.running_export else { return };
        let Ok(result) = running.result.try_recv() else { return };
        self.running_export = None;
        self.status = match result {
            Ok(exported) => {
                let files = &exported.files;
                self.last_export_dir = files.first().and_then(|f| f.parent()).map(Path::to_path_buf);
                let dir = self.last_export_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
                let float = self.export.depth == BitDepth::Float32;
                self.last_export_peak = Some(export_peak_note(exported.peak, &exported.loudest, float));
                let over = if clips(exported.peak) { ", over 0 dBFS: see the Export window" } else { "" };
                format!("{} file(s) exported to {dir}{over}", files.len())
            }
            Err(e) => e,
        };
    }

    fn export_window(&mut self, ctx: &egui::Context) {
        use skin::paper::{self, check, note, plain_button, primary_button, radio, section_title, toggle_cards};
        let mut open = self.show_export;
        let mut choices = self.export.clone();
        let mut start = false;
        let names: [String; TRACKS] =
            std::array::from_fn(|i| if self.tracks[i].name.is_empty() { "empty".to_string() } else { self.tracks[i].name.clone() });
        let has: [bool; TRACKS] = std::array::from_fn(|i| !self.tracks[i].regions.is_empty());
        let running = self.running_export.as_ref().map(|r| Arc::clone(&r.progress));
        let machine = self.tape.mode == TapeMode::Machine;
        let project = self.project_name();
        let project_rate = self.project_rate();
        let place = self.project_dir.as_ref().map_or("Save the project first".to_string(), |d| self.export_folder(d).display().to_string());
        let (mut choose, mut reveal) = (false, false);
        let last_export = self.last_export_dir.clone();
        paper::paper_window(ctx, "export-window", "Export", "", &mut open, 460.0, |ui| {
            ui.add_enabled_ui(running.is_none(), |ui| {
                section_title(ui, "What");
                toggle_cards(ui, &mut [("Stereo bounce", &mut choices.stereo), ("Separate tracks", &mut choices.stems)]);
                if choices.stems && choices.format == ExportFormat::Mp3 {
                    choices.format = ExportFormat::Wav;
                }
                ui.add_enabled_ui(choices.stereo && machine, |ui| {
                    check(ui, &mut choices.stereo_tape, "Stereo bounce with tape character");
                });
                ui.add_enabled_ui(choices.stereo, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Through:").size(11.5).color(paper::INK_SOFT));
                        for machine in daw388_engine::Machine::ALL {
                            if radio(ui, choices.through == machine, machine.label()).on_hover_text(deck::machine_tip(machine)).clicked() {
                                choices.through = machine;
                            }
                        }
                    });
                });
                ui.add_enabled_ui(choices.stems, |ui| {
                    section_title(ui, "Tracks");
                    egui::Grid::new("export-stems").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                        for (index, name) in names.iter().enumerate() {
                            ui.add_enabled_ui(has[index], |ui| {
                                let label = format!("{:02}  {}", index + 1, shorten(name, 24));
                                check(ui, &mut choices.stem_tracks[index], &label).on_hover_text(name);
                            });
                            if index % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                    section_title(ui, "Processing");
                    for (kind, label, tip) in [
                        (
                            StemKind::Mixed,
                            "With mixer (EQ, pan, fader) and tape character",
                            "Stereo, as in the mix, with its own reverb and echo",
                        ),
                        (StemKind::TapeOnly, "Tape character only, mixer dry", "Mono, the track as it comes off the tape"),
                        (StemKind::Dry, "Completely dry", "Mono, the recording itself"),
                    ] {
                        if radio(ui, choices.stem_kind == kind, label).on_hover_text(tip).clicked() {
                            choices.stem_kind = kind;
                        }
                    }
                });
                section_title(ui, "Range");
                check(ui, &mut choices.to_cue, "Only from the zero point to the CUE point");
                ui.add_enabled_ui(choices.to_cue, |ui| {
                    check(ui, &mut choices.from_zero, "All files start at 0:00");
                });
                ui.add_space(8.0);
                ui.columns(3, |columns| {
                    let rate_text = |rate: u32| format!("{}.{} kHz", rate / 1000, (rate % 1000) / 100);
                    columns[0].label(RichText::new("Format").size(11.5).color(paper::INK_SOFT));
                    egui::ComboBox::from_id_salt("export-format")
                        .selected_text(match choices.format {
                            ExportFormat::Wav => "WAV",
                            ExportFormat::Aiff => "AIFF",
                            ExportFormat::Mp3 => "MP3 320",
                        })
                        .width(columns[0].available_width())
                        .show_ui(&mut columns[0], |ui| {
                            ui.selectable_value(&mut choices.format, ExportFormat::Wav, "WAV");
                            ui.selectable_value(&mut choices.format, ExportFormat::Aiff, "AIFF");
                            // MP3 is for sharing a mix, not for separate tracks.
                            if !choices.stems {
                                ui.selectable_value(&mut choices.format, ExportFormat::Mp3, "MP3 320")
                                    .on_hover_text("MP3 at 320 kbps, to share a mix; at most 48 kHz");
                            }
                        });
                    columns[1].label(RichText::new("Bit depth").size(11.5).color(paper::INK_SOFT));
                    let depth_text = |depth: BitDepth| match depth {
                        BitDepth::Int16 => "16-bit",
                        BitDepth::Int24 => "24-bit",
                        BitDepth::Float32 => "32-bit float",
                    };
                    // MP3 has no bit depth.
                    let mp3 = choices.format == ExportFormat::Mp3;
                    columns[1].add_enabled_ui(!mp3, |ui| {
                        egui::ComboBox::from_id_salt("export-depth")
                            .selected_text(if mp3 { "-" } else { depth_text(choices.depth) })
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for depth in [BitDepth::Int16, BitDepth::Int24, BitDepth::Float32] {
                                    ui.selectable_value(&mut choices.depth, depth, depth_text(depth));
                                }
                            });
                    });
                    columns[2].label(RichText::new("Sample rate").size(11.5).color(paper::INK_SOFT));
                    let rate_choice = |rate: Option<u32>| rate.map_or_else(|| format!("{} (project)", rate_text(project_rate)), rate_text);
                    egui::ComboBox::from_id_salt("export-rate")
                        .selected_text(rate_choice(choices.rate))
                        .width(columns[2].available_width())
                        .show_ui(&mut columns[2], |ui| {
                            ui.selectable_value(&mut choices.rate, None, rate_choice(None));
                            for rate in [44_100, 48_000, 96_000] {
                                ui.selectable_value(&mut choices.rate, Some(rate), rate_choice(Some(rate)));
                            }
                        });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Name:").size(11.5).color(paper::INK_SOFT));
                    ui.add(egui::TextEdit::singleline(&mut choices.name).hint_text(&project).desired_width(240.0))
                        .on_hover_text("The start of the file names; empty uses the project's name");
                });
                ui.add_space(4.0);
                let base = choices.base(&project);
                let example = if choices.stems {
                    daw388_project::export::export_name(&base, Some(0), Some(&names[0]))
                } else {
                    daw388_project::export::export_name(&base, None, None)
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new("File name:").size(11.5).color(paper::INK_SOFT));
                    ui.label(RichText::new(format!("{example}.{}", choices.format.extension())).monospace().size(12.0));
                });
                note(ui, &format!("Folder: {place}"));
                if let Some((text, over)) = &self.last_export_peak {
                    let colour = if *over { paper::RUST } else { paper::INK_SOFT };
                    ui.label(RichText::new(text).size(11.5).color(colour));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(self.project_dir.is_some(), |ui| {
                        choose = plain_button(ui, "Choose folder...").clicked();
                    });
                    if let Some(dir) = &last_export {
                        let label = if cfg!(target_os = "windows") { "Show in Explorer" } else { "Show in Finder" };
                        reveal = plain_button(ui, label).on_hover_text(dir.display().to_string()).clicked();
                    }
                });
            });
            ui.add_space(10.0);
            if let Some(progress) = &running {
                let done = progress.done.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
                ui.add(egui::ProgressBar::new(done).show_percentage().fill(paper::RUST));
                ctx.request_repaint();
            }
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), Layout::right_to_left(Align::Center), |ui| {
                if running.is_none() {
                    if primary_button(ui, "Export").clicked() {
                        start = true;
                    }
                    if plain_button(ui, "Close").clicked() {
                        self.show_export = false;
                    }
                } else if let Some(progress) = &running
                    && plain_button(ui, "Cancel").clicked()
                {
                    progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            });
        });
        // The Close button above clears `show_export` directly; the cross clears `open`.
        let open = open && self.show_export;
        self.show_export = open;
        self.export = choices;
        if choose && let Some(dir) = self.platform.pick_folder("Export to") {
            self.export_dir = Some(dir);
            self.mark_dirty();
        }
        if reveal && let Some(dir) = self.last_export_dir.clone() {
            self.platform.reveal(&dir);
        }
        if start {
            self.start_export();
        }
    }

    /// Clean or 388, tape speed and kind, and four amounts from 0 to 200%.
    fn tape_window(&mut self, ctx: &egui::Context) {
        use skin::paper::{self, check, choice_cards, note, section_title, slider_row, switch_pair};
        let mut open = self.show_tape;
        let mut tape = self.tape;
        paper::paper_window(ctx, "tape-window", "Tape settings", "per project", &mut open, 380.0, |ui| {
            section_title(ui, "Machine");
            let mut machine = 0;
            choice_cards(ui, &[(0, "388", Some("2 heads · 1/4 inch · 8 tracks"))], &mut machine);
            section_title(ui, "Character");
            switch_pair(ui, [(TapeMode::Clean, "Clean"), (TapeMode::Machine, "388")], &mut tape.mode, 200.0);
            note(ui, "The character of the tape on playback. Recordings through the input stay clean.");
            ui.add_enabled_ui(tape.mode == TapeMode::Machine, |ui| {
                section_title(ui, "Tape speed");
                choice_cards(
                    ui,
                    &[(SpeedEntry::Ips3_75, "3¾ IPS", None), (SpeedEntry::Ips7_5, "7½ IPS", None), (SpeedEntry::Ips15, "15 IPS", None)],
                    &mut tape.speed,
                );
                note(ui, "7½ IPS is the original speed of the 388.");
                section_title(ui, "Tape type");
                choice_cards(
                    ui,
                    &[
                        (KindEntry::T456, "456 style", Some("plenty of headroom")),
                        (KindEntry::T250, "250 style", Some("warm, less headroom")),
                        (KindEntry::T911, "911 style", Some("a little brighter")),
                    ],
                    &mut tape.kind,
                );
                section_title(ui, "Amounts");
                for (label, amount) in [
                    ("Saturation", &mut tape.saturation),
                    ("Wow & flutter", &mut tape.wow_flutter),
                    ("Noise (hiss)", &mut tape.noise),
                    ("Crosstalk", &mut tape.crosstalk),
                ] {
                    let shown = format!("{:.0}%", *amount * 100.0);
                    slider_row(ui, label, amount, 0.0..=2.0, 1.0, shown, "100% is the machine as it is (double-click: 100%)");
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    let tip = "Noise reduction: the noise drops away in silences and breathes with the music";
                    check(ui, &mut tape.dbx[0], "dbx tracks 1-4").on_hover_text(tip);
                    check(ui, &mut tape.dbx[1], "dbx tracks 5-8").on_hover_text(tip);
                });
            });
        });
        self.show_tape = open;
        if tape != self.tape {
            self.tape = tape;
            let params = tape_params(&tape);
            self.engine_send(Command::SetTape(params));
            self.mark_dirty();
        }
    }

    fn import_settings(&mut self, ui: &mut Ui) {
        skin::paper::section_title(ui, "Import");
        ui.add_space(4.0);
        let mut link = self.preferences.link_stereo_imports;
        skin::paper::check(ui, &mut link, "Link stereo imports")
            .on_hover_text("A stereo file loaded on track 1, 3, 5 or 7 links that track and the next one (LINK)");
        if link != self.preferences.link_stereo_imports {
            self.preferences.link_stereo_imports = link;
            self.store_preferences();
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        skin::paper::tall_paper_window(ctx, "settings-window", "Settings", &mut open, 480.0, |ui| {
            self.audio_settings(ui);
            ui.add_space(8.0);
            self.import_settings(ui);
            ui.add_space(8.0);
            self.midi_settings(ui);
            ui.add_space(8.0);
            self.metronome_settings(ui);
            ui.add_space(8.0);
            self.update_settings(ui);
            ui.add_space(8.0);
            self.tooltip_settings(ui);
            ui.add_space(8.0);
            self.punch_settings(ui);
            ui.add_space(8.0);
            skin::paper::section_title(ui, "REPEAT, RTZ and STC");
            let mut mode = self.repeat_mode;
            if skin::paper::radio(ui, mode == RepeatMode::Tape, "388: the tape rewinds to the zero point in real time").clicked() {
                mode = RepeatMode::Tape;
            }
            if skin::paper::radio(ui, mode == RepeatMode::Cycle, "Cycle: jumps straight back, as in Logic").clicked() {
                mode = RepeatMode::Cycle;
            }
            self.set_repeat_mode(mode);
            skin::paper::note(
                ui,
                "REPEAT repeats from the zero point (RESET) to the CUE point. In 388 mode every transport key except PLAY \
                 and RTZ switches REPEAT off; in cycle mode REPEAT stays on. This setting is saved with the project.",
            );
        });
        if open && !self.show_settings {
            // Just opened: show the devices as they are now.
            self.devices = self.platform.output_devices();
            self.input_devices = self.platform.input_devices();
        }
        self.show_settings = open;
    }
}

/// Sample rate, buffer size and the latency that buffer gives.
fn describe_output(output: &OutputInfo) -> String {
    let rate = format!("{:.1} kHz", f64::from(output.sample_rate) / 1000.0);
    match output.buffer_frames {
        Some(frames) => format!("{rate}, buffer {frames} ({:.1} ms)", f64::from(frames) * 1000.0 / f64::from(output.sample_rate.max(1))),
        None => format!("{rate}, default buffer"),
    }
}

/// The shortcut for full screen.
const FULLSCREEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::MAC_CMD), Key::F);

/// A small icon with four corners for full screen, as in the title bar of many apps.
fn fullscreen_icon(ui: &mut Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(18.0, 16.0), Sense::click());
    let on = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
    let colour = if response.hovered() { palette::CREAM } else { palette::TEXT_DIM };
    let stroke = Stroke::new(1.5, colour);
    let r = rect.shrink(3.0);
    // The corners point out to go full screen and in to come back.
    let arm = 4.0;
    for (corner, dx, dy) in
        [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.left_bottom(), 1.0, -1.0), (r.right_bottom(), -1.0, -1.0)]
    {
        let tip = if on { corner + vec2(dx, dy) * arm } else { corner };
        let painter = ui.painter();
        painter.line_segment([tip, tip + vec2(dx * arm * if on { -1.0 } else { 1.0 }, 0.0)], stroke);
        painter.line_segment([tip, tip + vec2(0.0, dy * arm * if on { -1.0 } else { 1.0 })], stroke);
    }
    let shortcut = ui.ctx().format_shortcut(&FULLSCREEN);
    let tip = if on { format!("Exit full screen ({shortcut})") } else { format!("Full screen ({shortcut})") };
    response.on_hover_text(tip)
}

/// Into full screen, or back out of it.
fn toggle_fullscreen(ctx: &egui::Context) {
    let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
}

/// A vertical line between console sections, `height` tall (all the room there is when it is
/// not known yet).
fn column_separator(ui: &mut Ui, height: f32) {
    let height = if height > 0.0 { height } else { ui.available_height() };
    ui.allocate_ui(vec2(ui.spacing().item_spacing.x * 2.0 + 1.0, height), |ui| {
        ui.set_height(height);
        ui.separator();
    });
}

fn column(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Center), |ui| {
        ui.set_width(width);
        add(ui);
    });
}

/// A rotary knob: drag up or down to turn it (Shift for fine), double-click for `default`.
/// `enabled` false draws it dimmed (the pitch control in FIX).
fn knob(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    colour: Color32,
    size: f32,
    enabled: bool,
) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
    let (min, max) = (*range.start(), *range.end());
    if enabled && response.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        let delta = -response.drag_delta().y / 150.0 * (max - min) * fine;
        *value = (*value + delta).clamp(min, max);
        response.mark_changed();
    }
    if enabled && response.double_clicked() {
        *value = default;
    }
    let painter = ui.painter();
    let centre = rect.center();
    let radius = size / 2.0 - 2.0;
    knob_scale(painter, centre, radius + 3.0, min < 0.0 && (min + max).abs() < 1e-3);
    let cap = if enabled { colour } else { Color32::from_rgb(0x8a, 0x86, 0x7c) };
    // As on the 388: a grey ribbed skirt with a coloured cap on top.
    painter.circle_filled(centre, radius + 1.0, Color32::from_rgb(0x1b, 0x1b, 0x1c));
    painter.circle_filled(centre, radius, KNOB_SKIRT);
    for i in 0..24 {
        let a = i as f32 * std::f32::consts::TAU / 24.0;
        let d = vec2(a.sin(), -a.cos());
        painter.line_segment([centre + d * (radius * 0.8), centre + d * radius], Stroke::new(1.0, KNOB_SKIRT_SHADE));
    }
    painter.circle_filled(centre, radius * 0.72, shade(cap, 0.7));
    painter.circle_filled(centre - vec2(0.0, 0.5), radius * 0.68, cap);
    // From -135 to +135 degrees, 0 at the top.
    let fraction = (*value - min) / (max - min);
    let angle = (-135.0 + 270.0 * fraction).to_radians();
    let direction = vec2(angle.sin(), -angle.cos());
    let ink = if colour == palette::CREAM { Color32::from_rgb(0x2a, 0x26, 0x22) } else { palette::CREAM };
    painter.line_segment([centre + direction * (radius * 0.1), centre + direction * (radius * 0.68)], Stroke::new(2.0, ink));
    response
}

/// The grey skirt of a knob.
const KNOB_SKIRT: Color32 = Color32::from_rgb(0x6e, 0x6a, 0x62);
const KNOB_SKIRT_SHADE: Color32 = Color32::from_rgb(0x55, 0x51, 0x4a);

/// A colour darkened (factor below 1) or lightened (above 1).
fn shade(colour: Color32, factor: f32) -> Color32 {
    let f = |c: u8| (c as f32 * factor).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(colour.r()), f(colour.g()), f(colour.b()))
}

/// The printed scale around a knob: eleven ticks from -135 to +135 degrees, with longer ones at
/// the ends and, for a knob with a centre (pan, EQ), in the middle.
fn knob_scale(painter: &egui::Painter, centre: egui::Pos2, radius: f32, centred: bool) {
    for i in 0..=10 {
        let angle = (-135.0 + 27.0 * i as f32).to_radians();
        let d = vec2(angle.sin(), -angle.cos());
        let long = i == 0 || i == 10 || (centred && i == 5);
        let length = if long { 4.5 } else { 2.5 };
        let colour = if long { palette::TEXT } else { palette::TEXT_DIM };
        painter.line_segment([centre + d * radius, centre + d * (radius + length)], Stroke::new(1.0, colour));
    }
}

/// Which part of a concentric knob a drag started on.
#[derive(Clone, Copy, PartialEq)]
enum EqPart {
    Gain,
    Freq,
}

/// A concentric EQ knob as on the 388: the inner knob is gain (±15 dB), the outer ring the
/// frequency. A drag works on the part it started on, which is outlined while hovered or
/// dragged; double-click sets that part back (gain to 0 dB, frequency to its default).
fn eq_knob(ui: &mut Ui, band: &mut BandEntry, range: &std::ops::RangeInclusive<f32>, default_freq: f32, size: f32) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
    let centre = rect.center();
    let outer = size / 2.0 - 1.0;
    let inner = outer * 0.62;
    let part_at = |pos: egui::Pos2| if pos.distance(centre) <= inner { EqPart::Gain } else { EqPart::Freq };
    let id = response.id;
    if response.drag_started()
        && let Some(pos) = response.interact_pointer_pos()
    {
        ui.data_mut(|d| d.insert_temp(id, part_at(pos)));
    }
    if response.dragged() {
        let part = ui.data(|d| d.get_temp::<EqPart>(id)).unwrap_or(EqPart::Gain);
        let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        let delta = -response.drag_delta().y / 150.0 * fine;
        match part {
            EqPart::Gain => band.gain_db = (band.gain_db + delta * 2.0 * EQ_GAIN_DB).clamp(-EQ_GAIN_DB, EQ_GAIN_DB),
            EqPart::Freq => band.freq_hz = fraction_freq(freq_fraction(band.freq_hz, range) + delta, range),
        }
        response.mark_changed();
    }
    if response.double_clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        match part_at(pos) {
            EqPart::Gain => band.gain_db = 0.0,
            EqPart::Freq => band.freq_hz = default_freq,
        }
        response.mark_changed();
    }
    let active = if response.dragged() { ui.data(|d| d.get_temp::<EqPart>(id)) } else { response.hover_pos().map(part_at) };
    let painter = ui.painter();
    let pointer = |fraction: f32| {
        let angle = (-135.0 + 270.0 * fraction).to_radians();
        vec2(angle.sin(), -angle.cos())
    };
    knob_scale(painter, centre, outer + 2.0, true);
    // The ring: grey, with a light tick for the frequency.
    painter.circle_filled(centre, outer + 1.0, Color32::from_rgb(0x1b, 0x1b, 0x1c));
    painter.circle_filled(centre, outer, Color32::from_rgb(0x6e, 0x6a, 0x62));
    let f = pointer(freq_fraction(band.freq_hz, range));
    painter.line_segment([centre + f * (inner + 1.0), centre + f * outer], Stroke::new(2.0, palette::CREAM));
    // The gain knob: orange, with a dark pointer.
    painter.circle_filled(centre, inner + 1.0, Color32::from_rgb(0x1b, 0x1b, 0x1c));
    painter.circle_filled(centre, inner, palette::ORANGE);
    let g = pointer((band.gain_db + EQ_GAIN_DB) / (2.0 * EQ_GAIN_DB));
    painter.line_segment([centre + g * (inner * 0.25), centre + g * (inner * 0.9)], Stroke::new(2.0, Color32::from_rgb(0x2a, 0x26, 0x22)));
    if let Some(part) = active {
        painter.circle_stroke(centre, if part == EqPart::Gain { inner } else { outer }, Stroke::new(1.5, palette::CREAM));
    }
    response
}

fn format_freq(hz: f32) -> String {
    if hz >= 1000.0 { format!("{:.1} kHz", hz / 1000.0) } else { format!("{hz:.0} Hz") }
}

/// A small horizontal peak meter on the same scale and colours as [`meter`].
fn level_bar(ui: &mut Ui, db: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(36.0, 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 1.0, Color32::BLACK);
    let level = if db > MIN_DB { scale_position(&METER_TAPER, db) } else { 0.0 };
    let colour = if db > 0.0 {
        palette::LED
    } else if db > -6.0 {
        palette::ORANGE
    } else {
        palette::GREEN
    };
    painter.rect_filled(egui::Rect::from_min_size(rect.min, vec2(rect.width() * level, rect.height())), 1.0, colour);
}

/// Below this size the full console is too small to read: the compact console is chosen at startup.
const COMPACT_BELOW: f32 = 0.85;
/// Fader travel in points; long enough for fine work around 0 dB.
const FADER_HEIGHT: f32 = 260.0;
/// Room above and below the travel for the cap.
const FADER_MARGIN: f32 = 10.0;

/// The fader taper: (position from 0 at the bottom to 1 at the top, dB). Modelled on Logic Pro's
/// faders: +6 dB at the top, 0 dB at about three quarters, most of the travel between -10 and
/// +6 dB and the quiet end squeezed; the bottom position is off.
const TAPER: [(f32, f32); 11] = [
    (0.0, MIN_DB),
    (0.08, -40.0),
    (0.12, -30.0),
    (0.21, -20.0),
    (0.29, -15.0),
    (0.40, -10.0),
    (0.48, -6.0),
    (0.61, -3.0),
    (0.74, 0.0),
    (0.87, 3.0),
    (1.0, MAX_DB),
];

/// Scale marks printed next to the faders.
const FADER_MARKS: [(f32, &str); 11] = [
    (6.0, "6"),
    (3.0, "3"),
    (0.0, "0"),
    (-3.0, "-3"),
    (-6.0, "-6"),
    (-10.0, "-10"),
    (-15.0, "-15"),
    (-20.0, "-20"),
    (-30.0, "-30"),
    (-40.0, "-40"),
    (MIN_DB, "∞"),
];

/// The meter scale, as in Logic: (position from 0 at the bottom to 1 at the top, dBFS). Even
/// steps from 0 to -24 dB, compressed below that.
const METER_TAPER: [(f32, f32); 3] = [(0.0, MIN_DB), (0.47, -24.0), (1.0, 0.0)];

/// Position (0 to 1) of a value on a piecewise linear scale.
fn scale_position(taper: &[(f32, f32)], value: f32) -> f32 {
    let (first, last) = (taper[0], taper[taper.len() - 1]);
    let value = value.clamp(first.1, last.1);
    for pair in taper.windows(2) {
        let ((p0, d0), (p1, d1)) = (pair[0], pair[1]);
        if value <= d1 {
            return p0 + (value - d0) / (d1 - d0) * (p1 - p0);
        }
    }
    last.0
}

/// Position (0 to 1) of a level in dB on the fader.
fn fader_position(db: f32) -> f32 {
    scale_position(&TAPER, db)
}

/// Level in dB at a fader position (0 to 1).
fn fader_db(position: f32) -> f32 {
    let position = position.clamp(0.0, 1.0);
    for pair in TAPER.windows(2) {
        let ((p0, d0), (p1, d1)) = (pair[0], pair[1]);
        if position <= p1 {
            return d0 + (position - p0) / (p1 - p0) * (d1 - d0);
        }
    }
    MAX_DB
}

/// A fader level as text, "-∞" when closed.
fn format_db(db: f32) -> String {
    if db <= MIN_DB { "-∞ dB".into() } else { format!("{db:+.1} dB") }
}

/// A vertical fader in dB with a console taper and a printed scale. Shift while dragging moves it
/// five times finer; double-click resets it to 0 dB.
fn fader(ui: &mut Ui, db: &mut f32, cap: Color32) -> egui::Response {
    let height = FADER_HEIGHT + 2.0 * FADER_MARGIN;
    // As wide left of the slot (for the scale) as right of it, so a centred fader has its slot in the middle.
    let (rect, mut response) = ui.allocate_exact_size(vec2(74.0, height), Sense::click_and_drag());
    let travel = FADER_HEIGHT;
    let slot_x = rect.center().x;
    let to_y = |value: f32| rect.bottom() - FADER_MARGIN - fader_position(value) * travel;
    if response.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        let position = fader_position(*db) - response.drag_delta().y / travel * fine;
        *db = fader_db(position);
        response.mark_changed();
    }
    if response.double_clicked() {
        *db = 0.0;
    }
    let painter = ui.painter();
    let font = egui::FontId::proportional(9.0);
    // The nominal zone around 0 dB, hatched on both sides of the slot as on the 388.
    let zero = to_y(0.0);
    for (left, right) in [(slot_x - 14.0, slot_x - 5.0), (slot_x + 5.0, slot_x + 14.0)] {
        let zone = egui::Rect::from_min_max(egui::pos2(left, zero - 5.0), egui::pos2(right, zero + 5.0));
        let hatch = painter.with_clip_rect(zone);
        hatch.rect_filled(zone, 0.0, palette::PANEL_DARK);
        let mut x = zone.left() - zone.height();
        while x < zone.right() {
            hatch.line_segment(
                [egui::pos2(x, zone.bottom()), egui::pos2(x + zone.height(), zone.top())],
                Stroke::new(1.0, palette::TEXT_DIM),
            );
            x += 2.5;
        }
    }
    // Ticks on both sides of the slot: long at the printed values, short in between.
    let tick = |y: f32, length: f32, colour: Color32| {
        painter.line_segment([egui::pos2(slot_x - 5.0 - length, y), egui::pos2(slot_x - 5.0, y)], Stroke::new(1.0, colour));
        painter.line_segment([egui::pos2(slot_x + 5.0, y), egui::pos2(slot_x + 5.0 + length, y)], Stroke::new(1.0, colour));
    };
    for pair in FADER_MARKS.windows(2) {
        let between = (fader_position(pair[0].0) + fader_position(pair[1].0)) / 2.0;
        tick(rect.bottom() - FADER_MARGIN - between * travel, 4.0, palette::TEXT_DIM);
    }
    for (value, label) in FADER_MARKS {
        let y = to_y(value);
        let colour = if value == 0.0 { palette::CREAM } else { palette::TEXT_DIM };
        if value != 0.0 {
            tick(y, 9.0, colour);
        }
        painter.text(egui::pos2(slot_x - 17.0, y), egui::Align2::RIGHT_CENTER, label, font.clone(), colour);
    }
    let slot = egui::Rect::from_center_size(egui::pos2(slot_x, rect.center().y), vec2(4.0, travel + 6.0));
    painter.rect_filled(slot, 2.0, Color32::BLACK);
    // The cap: two ribbed halves with a groove in the middle, as on the 388.
    let knob = egui::Rect::from_center_size(egui::pos2(slot_x, to_y(*db)), vec2(30.0, 20.0));
    painter.rect_filled(knob.translate(vec2(0.0, 1.5)), 3.0, Color32::from_rgba_premultiplied(0, 0, 0, 120));
    painter.rect_filled(knob, 3.0, shade(cap, 0.72));
    let half = |top: f32, bottom: f32| egui::Rect::from_min_max(egui::pos2(knob.left() + 1.0, top), egui::pos2(knob.right() - 1.0, bottom));
    let upper = half(knob.top() + 1.0, knob.center().y - 1.0);
    let lower = half(knob.center().y + 1.0, knob.bottom() - 1.0);
    for part in [upper, lower] {
        painter.rect_filled(part, 2.0, cap);
        let mut y = part.top() + 2.0;
        while y < part.bottom() - 1.0 {
            painter.line_segment([egui::pos2(part.left() + 2.0, y), egui::pos2(part.right() - 2.0, y)], Stroke::new(0.7, shade(cap, 0.85)));
            y += 2.0;
        }
    }
    painter.line_segment(
        [egui::pos2(knob.left() + 1.0, knob.center().y), egui::pos2(knob.right() - 1.0, knob.center().y)],
        Stroke::new(1.5, Color32::from_rgb(0x2a, 0x26, 0x22)),
    );
    response.on_hover_text("Drag: level, shift: fine, double-click: 0 dB")
}

impl DawApp {
    /// Tooltips on or off (Settings): off, egui waits for ever before it shows one.
    fn apply_tooltips(&mut self, ctx: &egui::Context) {
        let show = self.preferences.tooltips;
        if self.tooltips_shown != Some(show) {
            self.tooltips_shown = Some(show);
            ctx.all_styles_mut(|style| style.interaction.tooltip_delay = if show { 0.5 } else { f32::INFINITY });
        }
    }
}

/// Menu text at the size macOS uses (13 pt) on screen, whatever the console's zoom is.
pub(crate) fn mac_text(ui: &mut Ui) {
    let size = 13.0 / ui.ctx().zoom_factor();
    let styles = &mut ui.style_mut().text_styles;
    styles.insert(egui::TextStyle::Body, egui::FontId::proportional(size));
    styles.insert(egui::TextStyle::Button, egui::FontId::proportional(size));
}

fn apply_style(ctx: &egui::Context) {
    skin::fonts::install(ctx);
    // The zoom follows the window (`skin::zoom`); Cmd and +/- belong to the drawer.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = palette::PANEL;
    visuals.window_fill = palette::PANEL;
    visuals.extreme_bg_color = palette::PANEL_DARK;
    visuals.override_text_color = Some(palette::TEXT);
    // Combo boxes and fields (input, BPM, metre, device): a dark field with a beige edge.
    visuals.widgets.inactive.weak_bg_fill = palette::PANEL_DARK;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, palette::KEY_BEIGE_SHADE);
    visuals.widgets.hovered.weak_bg_fill = palette::PANEL_DARK;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, palette::KEY_BEIGE);
    visuals.widgets.active.weak_bg_fill = palette::PANEL_DARK;
    visuals.selection.bg_fill = palette::KEY_BEIGE_SHADE;
    ctx.set_visuals(visuals);
    // One size for the text of egui's own widgets (combo boxes, fields, menus): that of the
    // console's labels, so "in 1", the tempo and the metre look like the rest.
    ctx.all_styles_mut(|style| {
        use egui::{FontId, TextStyle};
        style.text_styles.insert(TextStyle::Body, FontId::proportional(11.0));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(11.0));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(9.0));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(11.0));
    });
}

impl DawApp {
    /// Draw one frame. Called by the platform's `eframe::App::ui`.
    pub fn ui(&mut self, ui: &mut Ui) {
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        self.now = ui.input(|i| i.time);
        // The window's size at zoom 1, whatever the zoom is now.
        let ctx = ui.ctx().clone();
        let window = ui.input(|i| i.viewport_rect().size()) * ctx.zoom_factor();
        // After a change of zoom the layout takes a frame or two to settle at the new size (some
        // parts size from last frame): judge what it needs only then, or the zoom swings about.
        if self.zoom_wait > 0 {
            self.zoom_wait -= 1;
            ctx.request_repaint();
        } else if self.needed.y > 0.0 {
            let zoom = skin::zoom::next_zoom(ctx.zoom_factor(), window, self.needed);
            if (zoom - ctx.zoom_factor()).abs() > 1e-3 {
                ctx.set_zoom_factor(zoom);
                self.zoom_wait = 2;
            }
        }
        self.apply_tooltips(&ctx);
        self.choose_compact(&ctx);
        self.fit_window(&ctx, window);
        self.watch_output();
        self.poll_loads();
        self.poll_takes();
        self.poll_composed();
        self.poll_renders();
        self.poll_export();
        self.follow_mix();
        self.poll_midi();
        if self.midi.waiting() {
            // The wait must end even when no more MIDI comes.
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if self.midi.learning_control().is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.cancel_midi_learn();
        }
        self.poll_update();
        self.poll_install();
        self.sync_transport();
        self.update_meters(dt);
        self.handle_file_shortcuts(ui);
        let mut switched = false;
        if self.pending.is_none() {
            self.handle_keys(ui);
            self.handle_drawer_keys(ui);
            // Tab switches between the MIXER and SPOREN views, unless a text field has the keyboard.
            if !ctx.text_edit_focused() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
                self.toggle_view();
                switched = true;
            }
        }
        self.autosave();
        self.handle_close(ui);
        self.update_title(ui);

        let header = egui::Panel::top("header")
            .frame(Frame::new().fill(palette::PANEL_DARK).inner_margin(Margin::symmetric(14, 5)))
            .show(ui, |ui| self.header(ui));
        // Two views, switched with the armrest under them: the MIXER (the whole console) and
        // SPOREN (the tracks, under the meter bridge and the transport).
        egui::Panel::bottom("armrest")
            .resizable(false)
            .exact_size(drawer::ARMREST)
            .frame(Frame::new().fill(palette::LEATHER))
            .show(ui, |ui| self.armrest(ui));
        let chrome = header.response.rect.height() + drawer::ARMREST;
        if self.editor.settings.open {
            // No strips in this view: the TRK meters stand side by side.
            self.strip_centres = [0.0; TRACKS];
            let deck =
                egui::Panel::top("deck").frame(Frame::new().fill(palette::PANEL).inner_margin(Margin::symmetric(12, 10))).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        self.meter_bridge(ui);
                        ui.add_space(16.0);
                        ui.vertical(|ui| {
                            self.led_counter(ui, 232.0);
                            ui.add_space(6.0);
                            self.transport_keys(ui);
                        });
                    })
                    .response
                    .rect
                    .size()
                });
            egui::CentralPanel::default().frame(Frame::new().fill(palette::LANE)).show(ui, |ui| self.tracks_view(ui));
            let bar = deck.inner;
            self.needed = egui::vec2(bar.x + 24.0, bar.y + 20.0 + chrome + drawer::LANES_MIN);
        } else {
            self.mixer_view(ui, chrome);
        }

        self.settings_window(&ctx);
        self.tape_window(&ctx);
        self.help_window(&ctx);
        self.export_window(&ctx);
        self.bounce_window(&ctx);
        self.deck_window(&ctx);
        self.unsaved_dialog(&ctx);
        self.confirm_simple_dialog(&ctx);
        self.installed_dialog(&ctx);
        self.crash_dialog(&ctx);
        // egui moves the focus to the next widget on Tab; after a switch nothing should keep it,
        // or the space bar and the other keys would stop working.
        if switched {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        self.sync_links();
        self.midi_feedback();
        if self.may_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }

    /// Make the window as wide as the console at startup and after a switch between Eenvoudig and
    /// 388, so no empty strip is left at the side; after that the window is the user's to size.
    fn fit_window(&mut self, ctx: &egui::Context, window: egui::Vec2) {
        if self.editor.settings.open {
            return;
        }
        if self.fitted_for != Some(self.mixer.mode) {
            // After a switch the controls keep their size and the window follows the console;
            // at startup the window's height sets the zoom.
            self.fit_zoom = if self.fitted_for.is_some() { ctx.zoom_factor() } else { 0.0 };
            self.fitted_for = Some(self.mixer.mode);
            self.fit_in = 3;
        }
        if self.fit_in == 0 {
            return;
        }
        self.fit_in -= 1;
        let (full, maximized, monitor) = ctx.input(|i| {
            let viewport = i.viewport();
            (viewport.fullscreen.unwrap_or(false), viewport.maximized.unwrap_or(false), viewport.monitor_size)
        });
        if self.fit_in == 0 && self.needed.x > 0.0 && !full && !maximized {
            // Sizes here are at zoom 1 (as `window`); the viewport takes egui points at the
            // current zoom, and so does the monitor size.
            let current = ctx.zoom_factor();
            let zoom = if self.fit_zoom > 0.0 { self.fit_zoom } else { skin::zoom::zoom_for(egui::vec2(f32::MAX, window.y), self.needed) };
            let mut size = self.needed * zoom;
            // Never past the screen (minus the menu and title bars): then the zoom gives way.
            if let Some(screen) = monitor.map(|m| m * current - egui::vec2(0.0, 90.0)) {
                size *= (screen.x / size.x).min(screen.y / size.y).min(1.0);
            }
            if (size - window).length() > 2.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize((size / current).ceil()));
            }
        }
    }

    /// The MIXER view: the whole console, scaled to fit the window.
    fn mixer_view(&mut self, ui: &mut Ui, chrome: f32) {
        let mut console = egui::Vec2::ZERO;
        egui::CentralPanel::default().frame(Frame::new().fill(palette::BACKGROUND).inner_margin(Margin::same(16))).show(ui, |ui| {
            // Centred both ways, so space the console does not need stays even all round. Its size
            // is what it needed last frame, without the 16 points of this panel and the chrome.
            let room = ui.available_rect_before_wrap();
            let outer = self.needed - egui::vec2(32.0, 32.0 + chrome);
            let pad = ((room.size() - outer) / 2.0).max(egui::Vec2::ZERO);
            // As much room as the panel has: the offset must not squeeze the console, or what it
            // needs would be measured smaller and the zoom would chase it.
            let place = egui::Rect::from_min_size(room.min + pad, room.size());
            ui.scope_builder(egui::UiBuilder::new().max_rect(place).layout(Layout::top_down(Align::Min)), |ui| {
                Frame::new().fill(palette::WOOD).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(18, 18)).show(
                    ui,
                    |ui| {
                        Frame::new()
                            .fill(palette::PANEL)
                            .corner_radius(CornerRadius::same(3))
                            .inner_margin(Margin::same(14))
                            .stroke(Stroke::new(2.0, palette::EDGE))
                            .show(ui, |ui| {
                                // A console stands still under the mouse wheel (the deck's list scrolls on
                                // its own); a window too small for it still has its scroll bars.
                                console = egui::ScrollArea::both()
                                    .scroll_source(egui::scroll_area::ScrollSource { mouse_wheel: false, ..Default::default() })
                                    .show(ui, |ui| {
                                        let top = ui.cursor().min.y;
                                        let bridge = self.meter_bridge(ui);
                                        ui.add_space(12.0);
                                        // The bottom of what the sections hold: the separators reach down to the
                                        // bottom of the panel and would make the console look as tall as the window.
                                        let mut bottom = top;
                                        let row = ui.horizontal_top(|ui| {
                                            // As far in as the meter bridge's margin, so TRK 1 can stand above strip 1.
                                            ui.add_space(12.0);
                                            for index in 0..TRACKS {
                                                let left = ui.cursor().min.x;
                                                bottom = bottom.max(ui.scope(|ui| self.channel_strip(ui, index)).response.rect.bottom());
                                                self.strip_centres[index] = (left + ui.cursor().min.x - ui.spacing().item_spacing.x) / 2.0;
                                                column_separator(ui, self.console_height);
                                            }
                                            self.paint_tape_gaps(ui);
                                            self.paint_links(ui);
                                            // The master section in two columns, as on the 388.
                                            // Compact and SIMPLE, the column would hold nothing: it goes.
                                            if !(self.compact && self.mixer.mode == Routing::Simple) {
                                                bottom = bottom.max(ui.scope(|ui| self.return_monitor_column(ui)).response.rect.bottom());
                                                column_separator(ui, self.console_height);
                                            }
                                            bottom = bottom.max(ui.scope(|ui| self.master_column(ui)).response.rect.bottom());
                                            column_separator(ui, self.console_height);
                                            ui.add_space(16.0);
                                            let deck = ui.vertical(|ui| {
                                                self.tape_deck(ui);
                                                ui.add_space(12.0);
                                                self.transport(ui);
                                            });
                                            // The empty space under the transport closed with a blanking plate.
                                            // Both plates end on one line, just under the names of the strips.
                                            let end = bottom - 6.0;
                                            let below = deck.response.rect;
                                            if end - below.bottom() > 40.0 {
                                                let field = egui::Rect::from_min_max(
                                                    egui::pos2(below.left(), below.bottom() + 12.0),
                                                    egui::pos2(below.right(), end),
                                                );
                                                // The mixdown deck where there is room for it; View has it too.
                                                if field.height() >= DECK_PANEL_MIN {
                                                    self.deck_panel(ui, field);
                                                } else {
                                                    keys::blank_plate(ui.painter(), field);
                                                }
                                            }
                                            if let Some(start) = self.return_plate.take() {
                                                let field = egui::Rect::from_min_max(
                                                    start.min + vec2(6.0, 6.0),
                                                    egui::pos2(start.max.x - 6.0, end),
                                                );
                                                keys::blank_plate(ui.painter(), field);
                                            }
                                            bottom = bottom.max(deck.response.rect.bottom());
                                        });
                                        // The width of the strips and sections, not of the bridge: the bridge
                                        // takes its width from this, so it must not feed back into it.
                                        // At least as wide as the bridge needs, so its name plate stays in view
                                        // when the row is narrow (compact SIMPLE).
                                        self.console_height = bottom - row.response.rect.top();
                                        egui::vec2(row.response.rect.width().max(bridge), bottom - top)
                                    })
                                    .inner;
                            });
                    },
                );
            });
        });
        // The console plus its frames (16, 18 and 14 points a side and the panel's edge), the
        // header and the armrest.
        self.needed = egui::vec2(console.x + 100.0, console.y + 100.0 + chrome);
    }

    /// Save automatically some time after a change, once the project has a folder.
    fn autosave(&mut self) {
        if self.dirty && self.project_dir.is_some() && self.autosave_at.is_some_and(|at| self.now >= at) {
            self.save(Backup::WhenDue);
        }
    }

    /// Ask before closing the window with unsaved changes.
    fn handle_close(&mut self, ui: &Ui) {
        if ui.input(|i| i.viewport().close_requested()) && self.dirty && !self.may_close {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Quit);
        }
    }

    fn update_title(&mut self, ui: &Ui) {
        let title = format!("{}{} - DAW 388", self.project_name(), if self.dirty { " *" } else { "" });
        if title != self.title {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounce::{BounceDraft, BounceOptions, Target};

    /// A platform without audio hardware whose dialogs give fixed answers. Its devices can be
    /// plugged in, pulled out and made to fail.
    struct FakePlatform {
        save_location: Option<PathBuf>,
        /// Keeps the audio side alive so commands are accepted; tests can render the latest.
        engines: std::rc::Rc<std::cell::RefCell<Vec<daw388_engine::Engine>>>,
        /// Devices that can be opened; the first is the default.
        devices: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
        lost: std::rc::Rc<std::cell::Cell<bool>>,
        opened: std::rc::Rc<std::cell::RefCell<Vec<OutputRequest>>>,
        /// What GitHub answers to the update check; `None`: the platform cannot check.
        release: std::rc::Rc<std::cell::RefCell<Option<Result<String, String>>>>,
        /// MIDI for the app to take, and what it sent back.
        midi_in: MidiIn,
        midi_out: MidiOut,
        /// Outputs that got connected, for the next frame to ask for.
        midi_connected: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
        /// The crash report the platform finds, and what the app opened or showed.
        crash: Option<CrashReport>,
        opened_urls: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
        revealed: std::rc::Rc<std::cell::RefCell<Vec<PathBuf>>>,
    }

    impl FakePlatform {
        fn new(save_location: Option<PathBuf>) -> Self {
            Self {
                save_location,
                engines: std::rc::Rc::default(),
                devices: std::rc::Rc::new(std::cell::RefCell::new(vec!["Built-in".into()])),
                lost: std::rc::Rc::default(),
                opened: std::rc::Rc::default(),
                release: std::rc::Rc::default(),
                midi_in: std::rc::Rc::default(),
                midi_out: std::rc::Rc::default(),
                midi_connected: std::rc::Rc::default(),
                crash: None,
                opened_urls: std::rc::Rc::default(),
                revealed: std::rc::Rc::default(),
            }
        }
    }

    impl Platform for FakePlatform {
        fn output_devices(&mut self) -> Vec<DeviceInfo> {
            self.devices
                .borrow()
                .iter()
                .map(|name| DeviceInfo {
                    name: name.clone(),
                    sample_rates: vec![44_100, 48_000],
                    buffer_range: Some((32, 4096)),
                    channels: 2,
                })
                .collect()
        }
        fn default_output_device(&mut self) -> Option<String> {
            self.devices.borrow().first().cloned()
        }
        fn open_output(&mut self, request: &OutputRequest) -> Result<(EngineHandle, OutputInfo), String> {
            self.opened.borrow_mut().push(request.clone());
            self.lost.set(false);
            let devices = self.devices.borrow();
            let name = match &request.device {
                Some(name) if devices.contains(name) => name.clone(),
                Some(name) => return Err(format!("{name} not found")),
                None => devices.first().cloned().ok_or("no output device found")?,
            };
            let rate = request.sample_rate.unwrap_or(48_000);
            let (handle, engine) = daw388_engine::create(rate);
            self.engines.borrow_mut().push(engine);
            Ok((
                handle,
                OutputInfo {
                    device: name,
                    sample_rate: rate,
                    buffer_frames: request.buffer_frames,
                    channels: 4,
                    input: None,
                    input_error: None,
                },
            ))
        }
        fn open_silent(&mut self, sample_rate: u32) -> EngineHandle {
            let (handle, engine) = daw388_engine::create(sample_rate);
            self.engines.borrow_mut().push(engine);
            handle
        }
        fn output_lost(&mut self) -> bool {
            self.lost.get()
        }
        fn preferences_path(&self) -> Option<PathBuf> {
            None
        }
        fn pick_audio_files(&mut self, _: bool) -> Vec<PathBuf> {
            Vec::new()
        }
        fn pick_project_to_open(&mut self) -> Option<PathBuf> {
            None
        }
        fn pick_project_location(&mut self, _: &str) -> Option<PathBuf> {
            self.save_location.clone()
        }
        fn pick_folder(&mut self, _: &str) -> Option<PathBuf> {
            None
        }
        fn reveal(&mut self, path: &Path) {
            self.revealed.borrow_mut().push(path.to_path_buf());
        }
        fn pending_crash(&mut self) -> Option<CrashReport> {
            self.crash.clone()
        }
        fn logs_dir(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/logs"))
        }
        fn manual(&self) -> Option<PathBuf> {
            None
        }
        fn open_url(&mut self, url: &str) {
            self.opened_urls.borrow_mut().push(url.to_string());
        }
        fn fetcher(&self) -> Option<Fetch> {
            let answer = self.release.borrow().clone()?;
            Some(Box::new(move |_| answer))
        }
        fn midi_poll(&mut self) -> Vec<midi::MidiMessage> {
            std::mem::take(&mut *self.midi_in.borrow_mut())
        }
        fn midi_inputs(&self) -> Vec<String> {
            vec!["BCF2000".into()]
        }
        fn midi_send(&mut self, port: &str, bytes: &[u8]) {
            self.midi_out.borrow_mut().push((port.to_string(), bytes.to_vec()));
        }
        fn midi_outputs_connected(&mut self) -> Vec<String> {
            std::mem::take(&mut *self.midi_connected.borrow_mut())
        }
        fn trash(&mut self, paths: &[PathBuf]) -> Result<(), String> {
            // The tests' projects are temporary: gone is as good as the Trash.
            paths.iter().try_for_each(std::fs::remove_file).map_err(|e| e.to_string())
        }
        fn spawn(&mut self, job: Box<dyn FnOnce() + Send>) {
            // Run at once, so the tests only need to poll.
            job();
        }
        fn spawn_service(&mut self, _job: Box<dyn FnOnce() + Send>) {
            // The writer would run for as long as the engine: the tests drive takes directly.
        }
        fn temp_dir(&self) -> PathBuf {
            std::env::temp_dir().join("daw388-test-takes")
        }
        fn input_devices(&mut self) -> Vec<DeviceInfo> {
            Vec::new()
        }
    }

    type MidiIn = std::rc::Rc<std::cell::RefCell<Vec<midi::MidiMessage>>>;
    type MidiOut = std::rc::Rc<std::cell::RefCell<Vec<(String, Vec<u8>)>>>;

    /// An app with a fake MIDI controller "BCF2000": what to send it and what it got back.
    type Engines = std::rc::Rc<std::cell::RefCell<Vec<daw388_engine::Engine>>>;

    fn midi_app() -> (DawApp, MidiIn, MidiOut, Engines) {
        let ctx = egui::Context::default();
        let platform = FakePlatform::new(None);
        let (input, output, engines) = (platform.midi_in.clone(), platform.midi_out.clone(), platform.engines.clone());
        (DawApp::new(&ctx, Box::new(platform)), input, output, engines)
    }

    fn cc_message(number: u8, value: u8) -> midi::MidiMessage {
        midi::MidiMessage { port: "BCF2000".into(), bytes: vec![0xB0, number, value] }
    }

    /// Bind `control` to CC `number` by learning it.
    fn learn_cc(app: &mut DawApp, input: &MidiIn, control: midi::Control, number: u8, value: u8) {
        app.midi.learning = Some(control);
        input.borrow_mut().push(cc_message(number, value));
        app.poll_midi();
        app.now += 1.0;
        app.poll_midi();
    }

    fn cc_source(number: u8) -> midi::Source {
        midi::Source { port: "BCF2000".into(), channel: 1, kind: midi::MidiKind::Cc, number }
    }

    #[test]
    fn learning_a_knob_waits_and_guesses_an_encoder() {
        let (mut app, input, _, _) = midi_app();
        let control = midi::Control::Trim { track: 1 };
        app.tracks[1].channel.trim_db = 0.0;
        app.midi.learning = Some(control);
        app.now = 10.0;
        for _ in 0..3 {
            input.borrow_mut().push(cc_message(40, 1));
        }
        input.borrow_mut().push(midi::MidiMessage { port: "BCF2000".into(), bytes: vec![0xB0, 41, 99] });
        app.poll_midi();
        assert!(app.midi.waiting(), "still listening");
        assert_eq!(app.tracks[1].channel.trim_db, 0.0, "nothing moves while learning");
        assert!(app.midi.bound(control).is_none());
        app.now = 10.5;
        app.poll_midi();
        assert!(!app.midi.waiting());
        let binding = app.midi.bound(control).unwrap_or_else(|| panic!("bound"));
        assert_eq!((binding.source.number, binding.mode), (40, midi::MidiMode::Relative));
        assert!(app.midi.binding_of(&cc_source(41)).is_none(), "the other CC was ignored");
        assert!(app.preferences.midi_console.iter().any(|b| b.control == control), "stored");
        // Esc while waiting cancels.
        app.midi.learning = Some(midi::Control::Aux { track: 0 });
        input.borrow_mut().push(cc_message(42, 5));
        app.poll_midi();
        assert!(app.cancel_midi_learn());
        app.now = 11.5;
        app.poll_midi();
        assert!(app.midi.bound(midi::Control::Aux { track: 0 }).is_none());
    }

    #[test]
    fn forgetting_during_the_wait_binds_nothing() {
        let (mut app, input, _, _) = midi_app();
        let control = midi::Control::Trim { track: 1 };
        app.midi.learning = Some(control);
        app.now = 10.0;
        input.borrow_mut().push(cc_message(40, 1));
        app.poll_midi();
        assert!(app.midi.waiting());
        app.midi.forget(control);
        assert!(!app.midi.waiting());
        app.now = 11.0;
        app.poll_midi();
        assert!(app.midi.bound(control).is_none());
        assert!(app.midi.bindings.is_empty());
    }

    #[test]
    fn learning_another_control_replaces_the_wait() {
        let (mut app, input, _, _) = midi_app();
        let first = midi::Control::Trim { track: 1 };
        let second = midi::Control::Aux { track: 0 };
        app.midi.learning = Some(first);
        app.now = 10.0;
        input.borrow_mut().push(cc_message(40, 1));
        app.poll_midi();
        assert!(app.midi.waiting());
        app.start_midi_learn(second);
        assert!(!app.midi.waiting());
        input.borrow_mut().push(cc_message(41, 20));
        app.poll_midi();
        app.now = 11.0;
        app.poll_midi();
        assert!(app.midi.bound(first).is_none());
        assert_eq!(app.midi.bound(second).map(|b| b.source.number), Some(41));
    }

    #[test]
    fn knob_type_is_stored() {
        let (mut app, input, _, _) = midi_app();
        let control = midi::Control::Phones;
        learn_cc(&mut app, &input, control, 50, 20);
        app.set_knob_type(control, midi::MidiMode::Relative64);
        assert_eq!(app.preferences.midi_console.iter().find(|b| b.control == control).map(|b| b.mode), Some(midi::MidiMode::Relative64));
    }

    #[test]
    fn every_knob_reads_and_writes_its_field() {
        let (mut app, ..) = midi_app();
        let knobs = [
            midi::Control::Trim { track: 0 },
            midi::Control::EqGain { track: 1, band: midi::EqBand::High },
            midi::Control::EqFreq { track: 1, band: midi::EqBand::Low },
            midi::Control::Aux { track: 2 },
            midi::Control::Eff { track: 3 },
            midi::Control::MonitorGain { track: 4 },
            midi::Control::MonitorPan { track: 5 },
            midi::Control::Odd,
            midi::Control::Even,
            midi::Control::AuxMaster,
            midi::Control::EffMaster,
            midi::Control::Phones,
            midi::Control::RtnGain { rtn: 1 },
            midi::Control::RtnPan { rtn: 0 },
            midi::Control::PlateDecay,
            midi::Control::PlatePredelay,
            midi::Control::PlateTone,
            midi::Control::EchoTime,
            midi::Control::EchoFeedback,
            midi::Control::EchoTone,
        ];
        for control in knobs {
            let knob = app.knob_of(control).unwrap_or_else(|| panic!("{control:?} is a knob"));
            let top = knob.from_cc(127);
            app.set_knob_value(control, top);
            assert_eq!(app.knob_value(control), top, "{control:?}");
            app.set_knob_value(control, knob.from_cc(0));
            assert_eq!(app.knob_value(control), knob.from_cc(0), "{control:?}");
        }
        assert!(app.knob_of(midi::Control::Mono).is_none(), "a key");
        assert!(app.knob_of(midi::Control::RtnGain { rtn: 2 }).is_none(), "no third return");
        assert!(app.knob_of(midi::Control::Aux { track: TRACKS }).is_none(), "no ninth track");
        // The real fields, so a mix-up between two neighbours fails.
        app.set_knob_value(midi::Control::EqGain { track: 1, band: midi::EqBand::High }, 7.0);
        assert_eq!(app.tracks[1].channel.eq.high.gain_db, 7.0);
        assert_ne!(app.tracks[1].channel.eq.low.gain_db, 7.0);
        app.set_knob_value(midi::Control::EqFreq { track: 2, band: midi::EqBand::Mid }, 1234.0);
        assert_eq!(app.tracks[2].channel.eq.mid.freq_hz, 1234.0);
        app.set_knob_value(midi::Control::RtnPan { rtn: 1 }, 0.5);
        assert_eq!(app.mixer.effects.rtn[1].pan, 0.5);
        app.set_knob_value(midi::Control::RtnGain { rtn: 0 }, -12.0);
        assert_eq!(app.mixer.effects.rtn[0].gain_db, -12.0);
        app.set_knob_value(midi::Control::Aux { track: 3 }, -9.0);
        assert_eq!((app.tracks[3].channel.aux_db, app.tracks[3].channel.eff_db), (-9.0, app.tracks[3].channel.eff_db));
        app.set_knob_value(midi::Control::Eff { track: 3 }, -4.0);
        assert_eq!((app.tracks[3].channel.aux_db, app.tracks[3].channel.eff_db), (-9.0, -4.0));
        app.set_knob_value(midi::Control::PlateDecay, 3.0);
        assert_eq!(app.mixer.effects.plate.decay_s, 3.0);
        app.set_knob_value(midi::Control::EchoFeedback, 0.4);
        assert_eq!(app.mixer.effects.echo.feedback, 0.4);
        // TRIM follows the source: MIC goes to +40 dB.
        app.tracks[0].channel.source = ChannelSource::Mic;
        assert_eq!(app.knob_of(midi::Control::Trim { track: 0 }).map(|k| k.max), Some(40.0));
        assert!(app.dirty);
    }

    #[test]
    fn an_endless_encoder_steps_without_pickup_and_gets_no_feedback() {
        let (mut app, input, output, _) = midi_app();
        let control = midi::Control::Aux { track: 0 };
        learn_cc(&mut app, &input, control, 30, 0);
        app.midi.set_mode(control, midi::MidiMode::Relative);
        app.tracks[0].channel.aux_db = -20.0;
        output.borrow_mut().clear();
        input.borrow_mut().push(cc_message(30, 1));
        app.poll_midi();
        let up = app.tracks[0].channel.aux_db;
        assert!(up > -20.0, "one step up, no pickup wait: {up}");
        input.borrow_mut().push(cc_message(30, 127));
        input.borrow_mut().push(cc_message(30, 127));
        app.poll_midi();
        assert!(app.tracks[0].channel.aux_db < up, "two steps down");
        app.midi_feedback();
        assert!(output.borrow().is_empty(), "nothing sent back to a relative knob");
    }

    #[test]
    fn an_absolute_knob_has_pickup_and_feedback() {
        let (mut app, input, output, _) = midi_app();
        let control = midi::Control::EqGain { track: 2, band: midi::EqBand::Mid };
        learn_cc(&mut app, &input, control, 31, 0);
        input.borrow_mut().push(cc_message(31, 10));
        app.poll_midi();
        assert_eq!(app.tracks[2].channel.eq.mid.gain_db, 0.0, "far from the screen: pickup waits");
        input.borrow_mut().push(cc_message(31, 64));
        input.borrow_mut().push(cc_message(31, 127));
        app.poll_midi();
        assert_eq!(app.tracks[2].channel.eq.mid.gain_db, 15.0);
        output.borrow_mut().clear();
        app.tracks[2].channel.eq.mid.gain_db = 0.0;
        app.midi_feedback();
        assert_eq!(output.borrow().last().map(|(_, b)| b.clone()), Some(vec![0xB0, 31, 64]), "the screen's 0 dB sent back");
    }

    #[test]
    fn a_ctrl_click_is_a_right_click() {
        let press = |pressed, ctrl, mac_cmd| egui::Event::PointerButton {
            pos: egui::pos2(10.0, 10.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers { ctrl, mac_cmd, command: mac_cmd, ..Modifiers::NONE },
        };
        let buttons = |raw: &egui::RawInput| -> Vec<egui::PointerButton> {
            raw.events.iter().filter_map(|e| if let egui::Event::PointerButton { button, .. } = e { Some(*button) } else { None }).collect()
        };
        let mut held = false;
        let mut raw = egui::RawInput { events: vec![press(true, true, false), press(false, false, false)], ..Default::default() };
        ctrl_click_as_right_click(&mut raw, &mut held);
        assert_eq!(buttons(&raw), [egui::PointerButton::Secondary; 2], "press and release");
        assert!(!held);
        let mut raw = egui::RawInput { events: vec![press(true, false, false), press(true, true, true)], ..Default::default() };
        ctrl_click_as_right_click(&mut raw, &mut held);
        assert_eq!(buttons(&raw), [egui::PointerButton::Primary; 2], "a plain click, and Cmd stays Cmd");
    }

    #[test]
    fn a_cc_moves_a_bound_fader_after_pickup() {
        let (mut app, input, _, _) = midi_app();
        learn_cc(&mut app, &input, midi::Control::Fader { track: 2 }, 83, 0);
        assert!(app.midi.bound(midi::Control::Fader { track: 2 }).is_some());
        assert_eq!(app.preferences.midi.len(), 1, "kept in the settings");
        assert_eq!(app.tracks[2].fader_db, 0.0, "learning moves nothing");
        input.borrow_mut().push(cc_message(83, 10));
        app.poll_midi();
        assert_eq!(app.tracks[2].fader_db, 0.0, "far from 0 dB: pickup waits");
        let zero = midi_targets::Knob::FADER.to_cc(0.0).round() as u8;
        input.borrow_mut().extend([cc_message(83, zero), cc_message(83, 127)]);
        app.poll_midi();
        assert_eq!(app.tracks[2].fader_db, MAX_DB, "picked up, then it follows");
        assert!(app.dirty);
    }

    #[test]
    fn a_press_toggles_mute_and_a_release_does_not() {
        let (mut app, input, _, _) = midi_app();
        learn_cc(&mut app, &input, midi::Control::Mute { track: 0 }, 16, 127);
        assert!(!app.tracks[0].mute, "learning presses nothing");
        input.borrow_mut().extend([cc_message(16, 0), cc_message(16, 127), cc_message(16, 0)]);
        app.poll_midi();
        assert!(app.tracks[0].mute);
        // A note: on toggles, off does not.
        app.midi.learning = Some(midi::Control::Solo { track: 1 });
        input.borrow_mut().push(midi::MidiMessage { port: "BCF2000".into(), bytes: vec![0x90, 40, 100] });
        app.poll_midi();
        input.borrow_mut().extend([
            midi::MidiMessage { port: "BCF2000".into(), bytes: vec![0x90, 40, 90] },
            midi::MidiMessage { port: "BCF2000".into(), bytes: vec![0x80, 40, 0] },
        ]);
        app.poll_midi();
        assert!(app.tracks[1].solo);
    }

    #[test]
    fn a_key_that_toggles_itself_switches_mute_off_with_one_press() {
        let (mut app, input, _, _) = midi_app();
        learn_cc(&mut app, &input, midi::Control::Mute { track: 3 }, 20, 127);
        app.now = 10.0;
        input.borrow_mut().push(cc_message(20, 127));
        app.poll_midi();
        assert!(app.tracks[3].mute);
        app.now = 12.0;
        input.borrow_mut().push(cc_message(20, 0));
        app.poll_midi();
        assert!(!app.tracks[3].mute, "the next press of a BCF2000 key sends 0: off");
    }

    #[test]
    fn the_mod_wheel_turns_pitch_in_vari_only() {
        let (mut app, input, _, _) = midi_app();
        learn_cc(&mut app, &input, midi::Control::Pitch, 1, 64);
        input.borrow_mut().extend([cc_message(1, 64), cc_message(1, 127)]);
        app.poll_midi();
        assert_eq!(app.pitch_percent, 0.0, "FIX: the knob is fixed");
        app.vari = true;
        input.borrow_mut().extend([cc_message(1, 64), cc_message(1, 127)]);
        app.poll_midi();
        assert_eq!(app.pitch_percent, PITCH_PERCENT);
    }

    #[test]
    fn a_key_plays_the_transport() {
        let (mut app, input, _, engines) = midi_app();
        app.load_paths(Vec::new());
        learn_cc(&mut app, &input, midi::Control::Play, 20, 127);
        input.borrow_mut().push(cc_message(20, 127));
        app.poll_midi();
        render_latest(&engines);
        assert_eq!(app.engine.as_ref().map(EngineHandle::motion), Some(Motion::Playing));
    }

    #[test]
    fn letting_go_of_a_key_just_learnt_does_nothing() {
        let (mut app, input, _, engines) = midi_app();
        app.load_paths(Vec::new());
        app.midi.learning = Some(midi::Control::Play);
        input.borrow_mut().push(cc_message(20, 127));
        app.poll_midi();
        app.now += 0.1;
        input.borrow_mut().push(cc_message(20, 0));
        app.poll_midi();
        render_latest(&engines);
        assert_ne!(app.engine.as_ref().map(EngineHandle::motion), Some(Motion::Playing), "the release is not a press");
        app.now += 1.0;
        input.borrow_mut().push(cc_message(20, 127));
        app.poll_midi();
        render_latest(&engines);
        assert_eq!(app.engine.as_ref().map(EngineHandle::motion), Some(Motion::Playing));
    }

    #[test]
    fn a_cc_on_a_linked_pair_moves_both() {
        let (mut app, input, _, _) = midi_app();
        app.set_link(0, true);
        app.sync_links();
        let zero = midi_targets::Knob::FADER.to_cc(0.0).round() as u8;
        learn_cc(&mut app, &input, midi::Control::Fader { track: 0 }, 1, zero);
        input.borrow_mut().extend([cc_message(1, zero), cc_message(1, zero - 30)]);
        app.poll_midi();
        app.sync_links();
        assert_eq!(app.tracks[1].fader_db, app.tracks[0].fader_db);
        assert!(app.tracks[0].fader_db < 0.0);
    }

    #[test]
    fn feedback_follows_the_screen_but_does_not_echo() {
        let (mut app, input, output, _) = midi_app();
        learn_cc(&mut app, &input, midi::Control::Fader { track: 0 }, 7, 0);
        learn_cc(&mut app, &input, midi::Control::Mute { track: 0 }, 8, 127);
        app.midi_feedback();
        let first: Vec<_> = output.borrow_mut().drain(..).collect();
        let zero = midi_targets::Knob::FADER.to_cc(0.0).round() as u8;
        assert!(first.contains(&("BCF2000".into(), vec![0xB0, 7, zero])), "{first:?}");
        assert!(first.contains(&("BCF2000".into(), vec![0xB0, 8, 0])), "MUTE off is 0");
        app.midi_feedback();
        assert!(output.borrow().is_empty(), "nothing changed, nothing sent");
        // The mouse moves the fader: one CC.
        app.tracks[0].fader_db = -10.0;
        app.tracks[0].mute = true;
        app.midi_feedback();
        app.midi_feedback();
        let moved: Vec<_> = output.borrow_mut().drain(..).collect();
        assert_eq!(moved.len(), 2, "{moved:?}");
        assert!(moved.contains(&("BCF2000".into(), vec![0xB0, 8, 127])), "MUTE on is 127");
        // The controller moves it (after pickup): not sent back.
        let at = midi_targets::Knob::FADER.to_cc(-10.0).round() as u8;
        input.borrow_mut().extend([cc_message(7, at), cc_message(7, at + 5)]);
        app.poll_midi();
        app.midi_feedback();
        assert!(output.borrow().is_empty(), "{:?}", output.borrow());
        // A new project: everything goes out once more, so motor faders follow.
        app.new_project();
        app.midi_feedback();
        assert_eq!(output.borrow().len(), 2);
    }

    #[test]
    fn feedback_is_sent_again_when_an_output_gets_connected() {
        let ctx = egui::Context::default();
        let platform = FakePlatform::new(None);
        let (input, output, connected) = (platform.midi_in.clone(), platform.midi_out.clone(), platform.midi_connected.clone());
        let mut app = DawApp::new(&ctx, Box::new(platform));
        learn_cc(&mut app, &input, midi::Control::Pan { track: 0 }, 1, 0);
        learn_cc(&mut app, &input, midi::Control::Pan { track: 1 }, 2, 0);
        app.midi_feedback();
        assert_eq!(output.borrow().len(), 2);
        output.borrow_mut().clear();
        // An output of another name: nothing to send again.
        connected.borrow_mut().push("Other".into());
        app.midi_feedback();
        assert!(output.borrow().is_empty(), "{:?}", output.borrow());
        // The BCF's output came (back): both pans go out again, once.
        connected.borrow_mut().push("BCF2000".into());
        app.midi_feedback();
        assert_eq!(output.borrow().len(), 2, "{:?}", output.borrow());
        output.borrow_mut().clear();
        app.midi_feedback();
        assert!(output.borrow().is_empty());
    }

    #[test]
    fn an_encoder_that_starts_at_the_fed_back_value_moves_the_pan_at_once() {
        let (mut app, input, output, _) = midi_app();
        learn_cc(&mut app, &input, midi::Control::Pan { track: 0 }, 1, 0);
        app.tracks[0].pan = 0.5;
        app.midi_feedback();
        let fed = output.borrow().last().map(|(_, b)| b[2]).unwrap_or_else(|| panic!("fed back"));
        assert!(fed > 64, "the screen is right of centre: {fed}");
        // The BCF's encoder now stands at `fed` and goes one detent at a time.
        input.borrow_mut().push(cc_message(1, fed + 1));
        app.poll_midi();
        let moved = app.tracks[0].pan;
        assert!((moved - 0.5).abs() > 1e-4 && (moved - 0.5).abs() < 0.1, "moved by one step: {moved}");
        for step in 2..=6 {
            input.borrow_mut().push(cc_message(1, fed + step));
        }
        app.poll_midi();
        assert!(app.tracks[0].pan > moved, "keeps following");
    }

    #[test]
    fn every_key_toggles_as_with_the_mouse() {
        let (mut app, ..) = midi_app();
        app.set_routing(Routing::Classic);
        let keys = [
            midi::Control::Pre { track: 0 },
            midi::Control::MonitorMute { track: 1 },
            midi::Control::Assign { track: 2, bus: 3 },
            midi::Control::Lr { track: 3 },
            midi::Control::Direct { track: 4 },
            midi::Control::Auto { track: 5 },
            midi::Control::MonPgm,
            midi::Control::Mono,
            midi::Control::Link { pair: 1 },
            midi::Control::Punch,
            midi::Control::Vari,
            midi::Control::Insert,
            midi::Control::Repeat,
            midi::Control::Click,
            midi::Control::Mute { track: 6 },
            midi::Control::Solo { track: 7 },
        ];
        for control in keys {
            let before = app.key_state(control).unwrap_or_else(|| panic!("{control:?} has a state"));
            app.toggle_key(control);
            assert_eq!(app.key_state(control), Some(!before), "{control:?}");
        }
        assert_eq!(app.key_state(midi::Control::Play), None, "a one-shot key");
        // AUTO switches RMX to LINE, as with the mouse.
        app.tracks[0].channel.source = ChannelSource::Rmx;
        app.tracks[0].channel.auto = false;
        app.toggle_key(midi::Control::Auto { track: 0 });
        assert_eq!(app.tracks[0].channel.source, ChannelSource::Line);
    }

    #[test]
    fn solo_does_not_make_the_project_dirty() {
        let (mut app, ..) = midi_app();
        app.dirty = false;
        app.toggle_key(midi::Control::Solo { track: 3 });
        assert!(app.tracks[3].solo);
        assert!(!app.dirty);
    }

    #[test]
    fn keys_of_the_other_routing_do_nothing() {
        let (mut app, input, _, _) = midi_app();
        app.set_routing(Routing::Simple);
        let control = midi::Control::Assign { track: 0, bus: 0 };
        app.midi.learning = Some(control);
        input.borrow_mut().push(cc_message(60, 127));
        app.poll_midi();
        input.borrow_mut().push(cc_message(60, 127));
        app.poll_midi();
        assert!(!app.tracks[0].channel.assign[0], "ASSIGN is not there in the simple routing");
        assert!(app.key_enabled(midi::Control::MeterPost));
        assert!(!app.key_enabled(midi::Control::MonPgm));
        assert!(!app.knob_enabled(midi::Control::Odd));
        // In the compact console the sends keep working.
        app.compact = true;
        assert!(app.knob_enabled(midi::Control::Aux { track: 0 }));
        // In the 388 routing the PRE and POST meter keys are not there.
        app.set_routing(Routing::Classic);
        assert!(!app.key_enabled(midi::Control::MeterPost));
        assert!(app.knob_enabled(midi::Control::Odd));
    }

    #[test]
    fn a_synced_echo_has_no_time_knob() {
        let (mut app, ..) = midi_app();
        app.mixer.effects.echo.sync = EchoSyncEntry::Off;
        assert!(app.knob_enabled(midi::Control::EchoTime));
        app.mixer.effects.echo.sync = EchoSyncEntry::Quarter;
        assert!(!app.knob_enabled(midi::Control::EchoTime));
    }

    #[test]
    fn a_key_sends_its_lamp_back() {
        let (mut app, input, output, _) = midi_app();
        let control = midi::Control::Mono;
        app.midi.learning = Some(control);
        input.borrow_mut().push(cc_message(61, 127));
        app.poll_midi();
        app.midi_feedback();
        output.borrow_mut().clear();
        app.toggle_key(control);
        app.midi_feedback();
        assert_eq!(output.borrow().last().map(|(_, b)| b.clone()), Some(vec![0xB0, 61, 127]));
    }

    #[test]
    fn midi_follows_link_vari_and_trim_rules() {
        let (mut app, ..) = midi_app();
        // LINK: an EQ knob on track 1 moves track 2 once the links are synced.
        app.set_link(0, true);
        // The first sync after set_link only takes its snapshot.
        app.sync_links();
        app.set_knob_value(midi::Control::EqGain { track: 0, band: midi::EqBand::Low }, 6.0);
        app.sync_links();
        assert_eq!(app.tracks[1].channel.eq.low.gain_db, 6.0);
        // TRIM on RMX: -10 to +20 dB.
        app.tracks[2].channel.source = ChannelSource::Rmx;
        let trim = app.knob_of(midi::Control::Trim { track: 2 }).unwrap_or_else(|| panic!("a knob"));
        assert_eq!((trim.min, trim.max), (-10.0, 20.0));
    }

    #[test]
    fn vari_waits_for_the_end_of_a_take_and_a_missing_file_refuses_rec_function() {
        let (mut app, _, _, engines) = midi_app();
        assert!(app.key_enabled(midi::Control::Vari));
        app.toggle_key(midi::Control::Arm { track: 0 });
        assert!(app.tracks[0].armed);
        app.engine_send(Command::Record);
        render_latest(&engines);
        assert!(!app.key_enabled(midi::Control::Vari), "the speed is fixed while recording");
        app.vari = true;
        assert!(!app.knob_enabled(midi::Control::Pitch));
        app.engine_send(Command::Stop);
        render_latest(&engines);
        assert!(app.key_enabled(midi::Control::Vari), "free again after the take");
        // A track whose audio is missing refuses REC FUNCTION, from MIDI too.
        let source = app.sources.add(std::path::PathBuf::from("weg.wav"), sources::SourceState::Missing);
        app.tracks[1].unresolved = Some(Unresolved { source, name: "weg".into() });
        app.toggle_key(midi::Control::Arm { track: 1 });
        assert!(!app.tracks[1].armed);
    }

    /// Let the engine that feeds the current output process one block.
    fn render_latest(engines: &std::cell::RefCell<Vec<daw388_engine::Engine>>) {
        if let Some(engine) = engines.borrow_mut().last_mut() {
            let mut out = vec![0.0; 2 * 64];
            engine.render(&mut out, 2);
        }
    }

    #[test]
    fn a_new_project_plays_through_the_388_tape() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        assert_eq!(app.tape.mode, TapeMode::Machine);
        app.tape = TapeSettings { speed: SpeedEntry::Ips15, kind: KindEntry::T911, noise: 0.5, dbx: [true, false], ..app.tape };
        let params = tape_params(&app.tape);
        assert!(params.on && params.speed == Speed::Ips15 && params.kind == TapeKind::T911 && params.noise == 0.5);
        assert_eq!(params.dbx, [true, false]);
        assert_eq!(tape_label(&app.tape), "TAPE: 15 IPS 911");
        app.new_project();
        assert_eq!(app.tape, new_tape());
        assert!(!tape_params(&TapeSettings::default()).on, "older projects: Clean");
    }

    #[test]
    fn the_armrest_switches_between_mixer_and_tracks() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        assert!(!app.editor.settings.open, "a new project shows the mixer");
        app.toggle_view();
        assert!(app.editor.settings.open && app.dirty, "the view is kept with the project");
        app.toggle_view();
        assert!(!app.editor.settings.open);
    }

    #[test]
    fn the_needles_rest_without_sound() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.mixer.meter = MeterSwitch::AuxEff;
        app.update_meters(0.5);
        assert_eq!(app.big_vu[0].position(), 0.0, "no AUX without sound");
        assert!(app.tracks.iter().all(|t| t.vu.position() == 0.0));
    }

    #[test]
    fn a_new_project_opens_the_effect_returns() {
        let ctx = egui::Context::default();
        let app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        assert!(app.mixer.effects.rtn.iter().all(|r| r.gain_db == 0.0));
        let mut mixer = app.mixer;
        mixer.effects.echo.sync = EchoSyncEntry::DottedEighth;
        mixer.effects.rtn[1].gain_db = MIN_DB;
        let params = mixer_params(&mixer, &Preferences::default(), 2);
        assert_eq!((params.echo.sync, params.rtn[0].gain, params.rtn[1].gain), (EchoSync::DottedEighth, 1.0, 0.0));
    }

    #[test]
    fn aux_and_eff_outputs_skip_the_main_pair_and_missing_channels() {
        assert_eq!(send_output(Some(3), 8), Some(2));
        assert_eq!(send_output(Some(8), 8), Some(7));
        assert_eq!(send_output(Some(9), 8), None, "not on this device");
        assert_eq!(send_output(Some(2), 8), None, "1 and 2 are the main output");
        assert_eq!(send_output(None, 8), None);
        let mixer = MixerEntry { listen: ListenSwitch::Eff, phones_db: MIN_DB, ..MixerEntry::default() };
        let preferences = Preferences { aux_output: Some(4), ..Preferences::default() };
        let params = mixer_params(&mixer, &preferences, 2);
        assert_eq!((params.aux_out, params.listen, params.phones), (None, Listen::Eff, 0.0));
        assert_eq!(mixer_params(&mixer, &preferences, 4).aux_out, Some(3));
    }

    #[test]
    fn a_new_channel_has_its_sends_closed() {
        let track = TrackState { channel: ChannelEntry::simple(ChannelSource::Line), ..TrackState::default() };
        let params = channel_params(&track);
        assert_eq!((params.aux, params.eff), (0.0, 0.0));
    }

    #[test]
    fn a_new_project_is_simple() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        assert_eq!(app.mixer.mode, Routing::Simple);
        assert!(app.tracks.iter().all(|t| t.channel == ChannelEntry::simple(ChannelSource::Line)));
        app.new_project();
        assert_eq!(app.mixer.mode, Routing::Simple);
        assert!(app.tracks.iter().all(|t| t.channel.auto));
    }

    #[test]
    fn switching_to_simple_resets_the_388_routing_after_asking() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.set_routing(Routing::Classic);
        assert_eq!(app.mixer.mode, Routing::Classic);
        assert!(app.tracks[0].channel.auto, "to 388 changes nothing in the routing");
        app.set_routing(Routing::Simple);
        assert!(!app.confirm_simple, "nothing to reset: no question");
        assert_eq!(app.mixer.mode, Routing::Simple);

        app.set_routing(Routing::Classic);
        let track = &mut app.tracks[2];
        track.channel = ChannelEntry { source: ChannelSource::Mic, assign: [true, false, false, false], ..ChannelEntry::default() };
        track.channel.eq.mid.gain_db = 6.0;
        track.channel.trim_db = 12.0;
        track.fader_db = -4.0;
        track.channel.aux_db = -10.0;
        app.tracks[5].channel.source = ChannelSource::Rmx;
        app.tracks[5].channel.auto = false;
        app.mixer.phones_db = -6.0;
        app.mixer.odd_db = -3.0;
        app.set_routing(Routing::Simple);
        assert!(app.confirm_simple, "the 388 routing would be lost: ask first");
        assert_eq!(app.mixer.mode, Routing::Classic);
        app.apply_simple();
        assert_eq!(app.mixer.mode, Routing::Simple);
        let channel = app.tracks[2].channel;
        assert!(channel.auto && channel.direct && channel.lr && channel.assign == [false; 4]);
        assert_eq!(channel.source, ChannelSource::Mic, "MIC stays MIC");
        assert_eq!((channel.eq.mid.gain_db, channel.trim_db, app.tracks[2].fader_db), (6.0, 12.0, -4.0), "the sound stays");
        assert_eq!(app.tracks[5].channel.source, ChannelSource::Line, "RMX becomes LINE");
        assert_eq!((app.mixer.odd_db, app.mixer.phones_db), (0.0, -6.0), "the buses go back, PHONES stays");
        assert_eq!(app.tracks[2].channel.aux_db, -10.0, "the sends stay");
    }

    #[test]
    fn simple_rec_warns_without_an_input() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.tracks[1].input = None;
        app.toggle_arm(1);
        assert!(app.status.contains("choose an input"), "{}", app.status);
    }

    #[test]
    fn eq_frequencies_turn_logarithmically() {
        let range = 50.0..=1000.0;
        assert!(freq_fraction(50.0, &range).abs() < 1e-6);
        assert!((freq_fraction(1000.0, &range) - 1.0).abs() < 1e-6);
        for f in [50.0, 100.0, 333.0, 1000.0] {
            assert!((fraction_freq(freq_fraction(f, &range), &range) - f).abs() < 0.01, "{f}");
        }
        assert!((fraction_freq(0.5, &range) - (50.0f32 * 1000.0).sqrt()).abs() < 0.01, "the middle is the geometric mean");
    }

    #[test]
    fn the_channel_eq_reaches_the_engine() {
        let mut track = TrackState::default();
        track.channel.eq.mid = BandEntry { freq_hz: 2500.0, gain_db: -4.5 };
        let params = channel_params(&track);
        assert_eq!(params.eq[1], EqBand { freq: 2500.0, gain_db: -4.5 });
        assert_eq!(params.eq[0], EQ_DEFAULTS[0]);
    }

    #[test]
    fn ol_lights_above_minus_3_dbfs() {
        assert!(!clips(1.0) && clips(1.001), "full scale itself is not a clip");
        let (quiet, over) = (export_peak_note(0.5, "Demo_mix.wav", false), export_peak_note(1.5, "Demo_mix.wav", false));
        assert!(!quiet.1 && quiet.0.contains("-6.0 dBFS"), "{}", quiet.0);
        assert!(over.1 && over.0.contains("+3.5 dBFS in Demo_mix.wav") && over.0.contains("down 3.5 dB"), "{}", over.0);
        assert!(export_peak_note(1.5, "a.wav", true).0.contains("float"));
        assert!(!overload(0.70));
        assert!(overload(0.71));
    }

    #[test]
    fn a_missing_chosen_device_falls_back_and_comes_back() {
        let ctx = egui::Context::default();
        let platform = FakePlatform::new(None);
        let (devices, lost) = (std::rc::Rc::clone(&platform.devices), std::rc::Rc::clone(&platform.lost));
        let engines = std::rc::Rc::clone(&platform.engines);
        devices.borrow_mut().push("Scarlett".into());
        let mut app = DawApp::new(&ctx, Box::new(platform));
        app.set_output(Preferences {
            output_device: Some("Scarlett".into()),
            sample_rate: Some(44_100),
            buffer_frames: Some(128),
            ..Preferences::default()
        });
        assert_eq!(app.output.as_ref().map(|o| o.device.as_str()), Some("Scarlett"));
        assert_eq!(app.engine_rate(), 44_100);

        // Pulled out while playing: straight to the default device, at the same place.
        app.play();
        render_latest(&engines);
        assert!(app.engine.as_ref().is_some_and(EngineHandle::is_playing));
        devices.borrow_mut().retain(|d| d != "Scarlett");
        lost.set(true);
        app.watch_output();
        render_latest(&engines);
        assert!(app.engine.as_ref().is_some_and(EngineHandle::is_playing), "it keeps playing on the new device");
        assert_eq!(app.output.as_ref().map(|o| o.device.as_str()), Some("Built-in"));
        assert!(app.status.contains("went away") && app.status.contains("playing through Built-in"), "{}", app.status);
        assert!(app.on_fallback());

        // Plugged back in: the next check returns to it.
        devices.borrow_mut().push("Scarlett".into());
        app.now += DEVICE_CHECK_EVERY + 0.1;
        app.watch_output();
        assert_eq!(app.output.as_ref().map(|o| o.device.as_str()), Some("Scarlett"));
        assert!(!app.on_fallback());
    }

    #[test]
    fn without_any_device_the_silent_clock_runs_until_one_appears() {
        let ctx = egui::Context::default();
        let platform = FakePlatform::new(None);
        let devices = std::rc::Rc::clone(&platform.devices);
        devices.borrow_mut().clear();
        let mut app = DawApp::new(&ctx, Box::new(platform));
        assert!(app.output.is_none());
        assert!(app.engine.is_some(), "the transport still has an engine");
        assert!(app.status.contains("without sound"), "{}", app.status);
        devices.borrow_mut().push("Built-in".into());
        app.now += DEVICE_CHECK_EVERY + 0.1;
        app.watch_output();
        assert_eq!(app.output.as_ref().map(|o| o.device.as_str()), Some("Built-in"));
    }

    fn write_wav(path: &Path) {
        let spec = hound::WavSpec { channels: 1, sample_rate: 44_100, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut writer = hound::WavWriter::create(path, spec).unwrap_or_else(|e| panic!("{e}"));
        for n in 0..441 {
            writer.write_sample((n * 10) as i16).unwrap_or_else(|e| panic!("{e}"));
        }
        writer.finalize().unwrap_or_else(|e| panic!("{e}"));
    }

    /// A mono 48 kHz WAV of `seconds` long with a constant level.
    fn write_wav_of(path: &Path, seconds: f64, value: f32) {
        let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut writer = hound::WavWriter::create(path, spec).unwrap_or_else(|e| panic!("{e}"));
        for _ in 0..(seconds * 48_000.0).round() as usize {
            writer.write_sample(value).unwrap_or_else(|e| panic!("{e}"));
        }
        writer.finalize().unwrap_or_else(|e| panic!("{e}"));
    }

    /// Let every background result that is waiting arrive (spawn runs at once in the tests).
    fn settle(app: &mut DawApp) {
        for _ in 0..4 {
            app.poll_loads();
            app.poll_takes();
            app.poll_composed();
            app.poll_renders();
        }
    }

    /// (start, offset, length) of a track's regions in milliseconds.
    fn regions_ms(app: &DawApp, track: usize) -> Vec<(i64, i64, i64)> {
        let ms = |s: f64| (s * 1000.0).round() as i64;
        app.tracks[track].regions.iter().map(|r| (ms(r.start), ms(r.offset), ms(r.length))).collect()
    }

    #[test]
    fn export_writes_the_mix_and_the_stems_into_the_project() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let kick = files.path().join("01_Kick.wav");
        write_wav(&kick);
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Demo");
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(dir.clone()))));
        app.start_export();
        assert!(app.status.contains("Save the project first"), "{}", app.status);
        app.load_paths(vec![kick]);
        app.poll_loads();
        assert!(app.save(Backup::Always));
        app.export = ExportChoices { stems: true, stem_kind: StemKind::Dry, ..ExportChoices::default() };
        app.start_export();
        app.poll_export();
        assert!(app.status.contains("2 file(s)"), "{}", app.status);
        assert!(dir.join("export").join("Demo_mix.wav").exists());
        assert!(dir.join("export").join("Demo_01_01_Kick.wav").exists());

        app.export.name = " Final take ".into();
        app.start_export();
        app.poll_export();
        assert!(dir.join("export").join("Final take_mix.wav").exists(), "a name of its own");
        assert!(dir.join("export").join("Final take_01_01_Kick.wav").exists());
        assert_eq!(app.project_rate(), 44_100, "the rate of the project's audio, not the device's 48 kHz");
        let job = app.export_job().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(job.rate, 44_100);
        app.export.rate = Some(96_000);
        assert_eq!(app.export_job().map(|j| j.rate).unwrap_or_default(), 96_000, "a chosen rate wins");
        let bounces = root.path().join("Bounces");
        std::fs::create_dir_all(&bounces).unwrap_or_else(|e| panic!("{e}"));
        app.export_dir = Some(bounces.clone());
        app.start_export();
        app.poll_export();
        assert!(bounces.join("Final take_mix.wav").exists(), "a chosen folder");
        assert_eq!(app.last_export_dir.as_ref(), Some(&bounces), "for Show in Finder");
        assert_eq!(app.export_folder(&root.path().join("Song.daw388")), bounces);
        app.export_dir = Some(root.path().join("gone"));
        assert_eq!(
            app.export_folder(&root.path().join("Song.daw388")),
            root.path().join("Song export"),
            "a missing folder: next to the package"
        );
        app.new_project();
        assert!(app.export.name.is_empty(), "a new project starts from its own name");
        assert!(app.export_dir.is_none() && app.last_export_dir.is_none());
        assert_eq!(app.export.rate, None);
    }

    #[test]
    fn saving_and_opening_put_the_project_at_the_top_of_open_recent() {
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let first = root.path().join("First.daw388");
        let second = root.path().join("Second.daw388");
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(first.clone()))));
        assert!(app.save_as());
        app.project_dir = Some(second.clone());
        assert!(app.save(Backup::Always));
        app.remember_project();
        assert_eq!(app.preferences.recent, vec![second.clone(), first.clone()]);
        app.open_project(&first);
        assert_eq!(app.preferences.recent, vec![first, second], "opening moves it to the top");
        assert_eq!(app.project_name(), "First", "the name without .daw388");
    }

    #[test]
    fn save_and_reopen_a_project() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let kick = files.path().join("01_Kick.wav");
        let bass = files.path().join("03_Bas.wav");
        write_wav(&kick);
        write_wav(&bass);
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Demo");

        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(dir.clone()))));
        app.load_paths(vec![kick, bass]);
        settle(&mut app);
        assert!(app.dirty);
        app.tracks[1].fader_db = -6.0;
        app.tracks[1].pan = -0.5;
        app.tracks[1].mute = true;
        app.tracks[1].channel.assign[1] = true;
        app.tracks[1].monitor.gain_db = -4.0;
        app.mixer.mon = MonSwitch::Pgm;
        app.mixer.mode = Routing::Classic;
        app.tracks[1].solo = true;
        app.master_db = -2.0;
        app.meter_post = true;
        assert!(app.save(Backup::Always), "{}", app.status);
        assert!(!app.dirty);
        assert!(app.saved_label.as_deref().is_some_and(|l| l.starts_with("Saved")));
        assert_eq!(app.project_name(), "Demo");
        let source = app.tracks[0].regions[0].source;
        assert!(app.sources.path(source).is_some_and(|s| s.starts_with(&dir)), "audio now lives in the project");

        app.new_project();
        assert!(app.tracks.iter().all(|t| t.regions.is_empty()));
        app.open_arguments(vec![dir.clone()]);
        settle(&mut app);
        assert_eq!(app.project_name(), "Demo");
        assert!(!app.dirty);
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 10)], "441 samples at 44.1 kHz");
        assert_eq!((app.tracks[0].name.as_str(), app.tracks[1].name.as_str()), ("01_Kick", "03_Bas"));
        assert!(app.tracks[0].rendered.is_some(), "and the engine plays it");
        assert_eq!(app.tracks[1].fader_db, -6.0);
        assert_eq!(app.tracks[1].pan, -0.5);
        assert!(app.tracks[1].mute);
        assert!(app.tracks[1].channel.assign[1]);
        assert_eq!(app.tracks[1].monitor.gain_db, -4.0);
        assert_eq!(app.mixer.mon, MonSwitch::Pgm);
        assert_eq!(app.mixer.mode, Routing::Classic, "a new project is simple, so this came from the file");
        assert!(!app.tracks[1].solo, "SOLO is for listening only and is not saved");
        assert_eq!(app.master_db, -2.0);
        assert!(app.meter_post);
        assert!(app.tracks[2].regions.is_empty());
    }

    #[test]
    fn a_missing_file_is_shown_and_kept() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let kick = files.path().join("kick.wav");
        write_wav(&kick);
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Demo");
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(dir.clone()))));
        app.load_paths(vec![kick]);
        settle(&mut app);
        assert!(app.save(Backup::Always));
        std::fs::remove_file(dir.join("audio/kick.wav")).unwrap_or_else(|e| panic!("{e}"));

        app.open_project(&dir);
        settle(&mut app);
        assert_eq!(app.track_missing(0).len(), 1);
        assert!(app.status.contains("missing on track 1"), "{}", app.status);
        // Saving again keeps the reference, so putting the file back repairs the project.
        app.mark_dirty();
        assert!(app.save(Backup::Always));
        let opened = session::open(&dir).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(opened.file.tracks[0].regions[0].file, "audio/kick.wav");
    }

    #[test]
    fn transport_settings_are_saved_and_restored() {
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Demo");
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(dir.clone()))));
        app.zero_seconds = 2.0;
        app.cue_seconds = Some(12.5);
        app.repeat_mode = RepeatMode::Cycle;
        app.pitch_percent = 3.0;
        app.vari = true;
        app.mark_dirty();
        assert!(app.save(Backup::Always));
        app.new_project();
        assert_eq!((app.zero_seconds, app.cue_seconds, app.repeat_mode, app.vari), (0.0, None, RepeatMode::Tape, false));
        app.open_project(&dir);
        assert_eq!(app.zero_seconds, 2.0);
        assert_eq!(app.cue_seconds, Some(12.5));
        assert_eq!(app.repeat_mode, RepeatMode::Cycle);
        assert_eq!(app.pitch_percent, 3.0);
        assert!(app.vari);
        assert!((app.pitch_ratio() - 1.03).abs() < 1e-9);
        app.vari = false;
        assert_eq!(app.pitch_ratio(), 1.0, "FIX plays at normal speed");
    }

    #[test]
    fn transport_keys_switch_repeat_off_in_388_mode_only() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.set_repeat(true);
        app.play();
        app.rtz();
        assert!(app.repeat, "PLAY and RTZ leave REPEAT on");
        app.fast_forward();
        assert!(!app.repeat, "any other transport key switches it off, as on the 388");
        app.set_repeat_mode(RepeatMode::Cycle);
        app.set_repeat(true);
        app.stop();
        app.rewind();
        assert!(app.repeat, "in cycle mode REPEAT stays on");
    }

    #[test]
    fn a_late_load_for_a_cleared_track_is_ignored() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let kick = files.path().join("kick.wav");
        write_wav(&kick);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        // The fake platform loads at once; the result waits until polled.
        app.load_paths(vec![kick]);
        assert!(app.is_loading());
        app.clear_track(0);
        settle(&mut app);
        assert!(app.tracks[0].regions.is_empty() && app.tracks[0].unresolved.is_none(), "the old load must not come back after Clear");
        assert!(!app.is_loading());
    }

    fn write_take(path: &Path, value: f32, frames: usize) {
        let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut writer = hound::WavWriter::create(path, spec).unwrap_or_else(|e| panic!("{e}"));
        for _ in 0..frames {
            writer.write_sample(value).unwrap_or_else(|e| panic!("{e}"));
        }
        writer.finalize().unwrap_or_else(|e| panic!("{e}"));
    }

    /// A project in `dir` with `01_Kick.wav` (1 s at 0.25) on track 1, saved.
    fn project_with_kick(files: &Path, dir: &Path) -> DawApp {
        let kick = files.join("01_Kick.wav");
        write_wav_of(&kick, 1.0, 0.25);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(dir.to_path_buf()))));
        app.load_paths(vec![kick]);
        settle(&mut app);
        assert!(app.save(Backup::Always));
        app
    }

    fn send_take(app: &DawApp, files: &Path, track: usize, start: f64, frames: usize, rate: u32) -> PathBuf {
        let take = files.join(format!("take-{track}-{start}.wav"));
        write_take(&take, 0.5, frames);
        let _ = app.written_tx.send(WriterEvent::Take(TakeDone { track, start, path: take.clone(), frames, rate, speed: 1.0 }));
        take
    }

    /// A mix from the writer: a stereo float file (and its clean copy) of `frames` frames.
    fn send_mix(app: &DawApp, files: &Path, name: &str, frames: usize, clean: bool) -> (PathBuf, Option<PathBuf>) {
        let write = |path: &Path| {
            let spec = hound::WavSpec { channels: 2, sample_rate: 48_000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
            let mut writer = hound::WavWriter::create(path, spec).unwrap_or_else(|e| panic!("{e}"));
            for i in 0..frames {
                let v = (i as f32 * 0.01).sin() * 0.3;
                writer.write_sample(v).unwrap_or_else(|e| panic!("{e}"));
                writer.write_sample(-v).unwrap_or_else(|e| panic!("{e}"));
            }
            writer.finalize().unwrap_or_else(|e| panic!("{e}"));
        };
        let path = files.join(format!("{name}.wav"));
        write(&path);
        let clean = clean.then(|| files.join(format!("{name}-clean.wav")));
        if let Some(clean) = &clean {
            write(clean);
        }
        let done = recording::MixDone { path: path.clone(), clean: clean.clone(), frames, rate: 48_000 };
        let _ = app.written_tx.send(WriterEvent::Mix(done));
        (path, clean)
    }

    #[test]
    fn mix_rec_needs_a_saved_project() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.set_mix_rec(true);
        assert!(!app.mix_rec);
        assert!(app.status.contains("Save the project first"), "{}", app.status);
    }

    #[test]
    fn a_finished_mix_lands_in_the_project_and_its_removal_is_undone() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Demo");
        let mut app = project_with_kick(files.path(), &dir);
        app.set_mix_rec(true);
        assert!(app.mix_rec);
        app.set_deck_machine(daw388_engine::Machine::Cassette);
        let (temp, clean) = send_mix(&app, files.path(), "mix-1", 48_000, true);
        settle(&mut app);
        assert_eq!(app.mixes.len(), 1);
        let mix = app.mixes[0].clone();
        assert_eq!((mix.name.as_str(), mix.file.as_str()), ("Mix 1", "mixes/Mix 1.wav"));
        assert_eq!(mix.clean.as_deref(), Some("mixes/Mix 1 clean.wav"));
        assert_eq!(mix.machine, session::MachineEntry::Cassette);
        assert!((mix.seconds - 1.0).abs() < 1e-9);
        assert!(dir.join(&mix.file).exists() && !temp.exists() && clean.is_some_and(|c| !c.exists()));
        assert!(app.status.contains("Mix 1 recorded (0:01, CASSETTE)"), "{}", app.status);

        send_mix(&app, files.path(), "mix-2", 24_000, false);
        settle(&mut app);
        assert_eq!(app.mixes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Mix 2", "Mix 1"], "the newest first");
        app.remove_mix(1);
        assert_eq!(app.mixes.len(), 1);
        app.undo();
        assert_eq!(app.mixes.len(), 2, "undo brings it back");
        app.redo();
        assert_eq!(app.mixes.len(), 1);

        // Saved and opened again, with the deck's settings.
        assert!(app.save(Backup::Always));
        let ctx = egui::Context::default();
        let mut again = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        again.open_project(&dir);
        assert_eq!(again.mixes, app.mixes);
        assert_eq!(again.deck.machine, session::MachineEntry::Cassette);
        assert!(!again.mix_rec, "MIX REC is never saved");
        // Mix 1 is off the list: its files are unused.
        let unused = session::unused_audio(&dir);
        assert!(unused.contains(&dir.join("mixes/Mix 1.wav")) && unused.contains(&dir.join("mixes/Mix 1 clean.wav")), "{unused:?}");
    }

    #[test]
    fn a_too_short_mix_is_dropped() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let mut app = project_with_kick(files.path(), &root.path().join("Demo"));
        let (temp, _) = send_mix(&app, files.path(), "mix-1", 4_800, false);
        settle(&mut app);
        assert!(app.mixes.is_empty() && !temp.exists());
        assert!(app.status.contains("too short"), "{}", app.status);
    }

    #[test]
    fn a_take_becomes_a_region_and_can_be_undone() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Demo");
        let mut app = project_with_kick(files.path(), &dir);

        let take = send_take(&app, files.path(), 0, 4_800.0, 4_800, 48_000);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 100), (100, 0, 100), (200, 200, 800)]);
        let source = app.sources.path(app.tracks[0].regions[1].source).map(Path::to_path_buf).unwrap_or_default();
        assert!(source.starts_with(dir.join("audio")), "{}", source.display());
        assert_eq!(source.file_name().and_then(|n| n.to_str()), Some("01_Kick_take1.wav"));
        assert!(source.exists() && !take.exists());
        assert_eq!(app.history.undo_name(), Some("Take on track 1"));
        assert!(app.dirty);
        assert_eq!(app.tracks[0].rendered, Some((48_000, 48_000)), "the engine plays the new track");

        app.undo();
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 1000)]);
        assert!(source.exists(), "undo keeps the take's file in audio/");
        app.redo();
        assert_eq!(app.tracks[0].regions.len(), 3);
    }

    #[test]
    fn takes_on_one_track_are_laid_down_in_order() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(root.path().join("Demo")))));
        assert!(app.save(Backup::Always));
        send_take(&app, files.path(), 2, 4_800.0, 9_600, 48_000);
        send_take(&app, files.path(), 2, 9_600.0, 9_600, 48_000);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 2), vec![(100, 0, 100), (200, 0, 200)], "the second take is laid over the first");
        assert_eq!(app.history.len(), 2);
        assert_eq!(app.tracks[2].name, "03_Track3_take1");
    }

    #[test]
    fn a_take_before_the_start_loses_that_part() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let mut app = project_with_kick(files.path(), &root.path().join("Demo"));
        send_take(&app, files.path(), 1, -480.0, 4_800, 48_000);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 1), vec![(0, 10, 90)]);
    }

    #[test]
    fn a_take_after_wis_is_its_own_step() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let mut app = project_with_kick(files.path(), &root.path().join("Demo"));
        send_take(&app, files.path(), 0, 4_800.0, 4_800, 48_000);
        app.poll_takes();
        app.clear_track(0);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 0), vec![(100, 0, 100)]);
        assert_eq!(app.history.undo_name(), Some("Take on track 1"));
        app.undo();
        assert_eq!(app.history.undo_name(), Some("Clear"));
    }

    #[test]
    fn a_take_from_another_project_is_not_placed() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let mut app = project_with_kick(files.path(), &root.path().join("Demo"));
        send_take(&app, files.path(), 1, 0.0, 4_800, 48_000);
        app.poll_takes();
        app.new_project();
        settle(&mut app);
        assert!(app.tracks.iter().all(|t| t.regions.is_empty()));
        assert!(app.status.contains("another project"), "{}", app.status);
    }

    #[test]
    fn a_take_at_another_rate_lands_in_the_right_place() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let mut app = project_with_kick(files.path(), &root.path().join("Demo"));
        app.set_output(Preferences { sample_rate: Some(44_100), ..Preferences::default() });
        assert_eq!(app.engine_rate(), 44_100);
        send_take(&app, files.path(), 1, 48_000.0, 4_800, 48_000);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 1), vec![(1000, 0, 100)]);
        assert_eq!(app.tracks[1].rendered, Some((44_100, 48_510)), "rendered at the engine's rate");
    }

    #[test]
    fn loading_files_is_one_step_and_resolves_to_regions() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (kick, bass) = (files.path().join("01_Kick.wav"), files.path().join("02_Bas.wav"));
        write_wav_of(&kick, 1.0, 0.25);
        write_wav_of(&bass, 0.5, 0.25);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.load_paths(vec![bass, kick]);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 1000)]);
        assert_eq!(regions_ms(&app, 1), vec![(0, 0, 500)]);
        assert!(app.tracks[0].unresolved.is_none());
        assert_eq!(app.history.undo_name(), Some("Load"));
        app.undo();
        assert!(app.tracks[0].regions.is_empty() && app.tracks[1].regions.is_empty());
        assert_eq!(app.history.undo_name(), None);
    }

    #[test]
    fn an_import_lands_at_the_playhead() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let platform = FakePlatform::new(Some(root.path().join("Demo")));
        let engines = std::rc::Rc::clone(&platform.engines);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(platform));
        let kick = files.path().join("01_Kick.wav");
        write_wav_of(&kick, 1.0, 0.25);
        app.load_paths(vec![kick]);
        settle(&mut app);
        app.engine_send(Command::Locate(24_000.0));
        render_latest(&engines);
        let snare = files.path().join("Snare.wav");
        write_wav_of(&snare, 0.25, 0.5);
        app.import_path(0, &snare);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 500), (500, 0, 250), (750, 750, 250)]);
        assert_eq!(app.history.undo_name(), Some("Import"));
        app.undo();
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 1000)]);
        app.redo();
        assert_eq!(app.tracks[0].regions.len(), 3);
    }

    #[test]
    fn an_unresolved_track_refuses_rec_and_import() {
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Oud");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let v2 = r#"{"format":"daw388-project","version":2,"app_version":"0.16.0","tracks":[{"number":1,"file":"audio/weg.wav"}]}"#;
        std::fs::write(dir.join(PROJECT_FILE), v2).unwrap_or_else(|e| panic!("{e}"));
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.open_project(&dir);
        settle(&mut app);
        assert!(app.tracks[0].unresolved.is_some());
        app.toggle_arm(0);
        assert!(!app.tracks[0].armed);
        assert!(app.status.contains("clear the track"), "{}", app.status);
        app.clear_track(0);
        app.toggle_arm(0);
        assert!(app.tracks[0].armed);
    }

    #[test]
    fn the_undo_stack_holds_its_steps() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let kick = files.path().join("kick.wav");
        write_wav_of(&kick, 0.1, 0.25);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        for _ in 0..history::STEPS / 2 + 1 {
            app.load_paths(vec![kick.clone()]);
            settle(&mut app);
            app.clear_track(0);
        }
        assert_eq!(app.history.len(), history::STEPS);
        for _ in 0..history::STEPS {
            app.undo();
        }
        app.undo();
        assert_eq!(app.status, "Nothing to undo");
    }

    #[test]
    fn a_device_change_renders_again_at_the_new_rate() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let kick = files.path().join("kick.wav");
        write_wav_of(&kick, 1.0, 0.25);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.load_paths(vec![kick]);
        settle(&mut app);
        assert_eq!(app.tracks[0].rendered, Some((48_000, 48_000)));
        app.set_output(Preferences { sample_rate: Some(44_100), ..Preferences::default() });
        settle(&mut app);
        assert_eq!(app.tracks[0].rendered, Some((44_100, 44_100)));
    }

    #[test]
    fn a_loaded_source_has_peaks_and_keeps_them_on_a_resample() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let kick = files.path().join("kick.wav");
        write_wav_of(&kick, 1.0, 0.25);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.load_paths(vec![kick]);
        settle(&mut app);
        let id = app.tracks[0].regions[0].source;
        let peaks = app.sources.get(id).and_then(|s| s.peaks.clone()).unwrap_or_else(|| panic!("no peaks"));
        assert_eq!(peaks.blocks.len(), 48_000usize.div_ceil(256));
        app.set_output(Preferences { sample_rate: Some(44_100), ..Preferences::default() });
        settle(&mut app);
        assert!(app.sources.get(id).and_then(|s| s.peaks.as_ref()).is_some_and(|p| Arc::ptr_eq(p, &peaks)));
    }

    #[test]
    fn the_length_of_a_missing_source_is_what_its_regions_reach() {
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Weg");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let json = r#"{"format":"daw388-project","version":3,"app_version":"0.17.0","tracks":[{"number":1,"regions":[
            {"file":"audio/weg.wav","start":0.0,"offset":0.5,"length":1.0,"name":"a"},
            {"file":"audio/weg.wav","start":2.0,"offset":1.5,"length":1.0,"name":"b"}]}]}"#;
        std::fs::write(dir.join(PROJECT_FILE), json).unwrap_or_else(|e| panic!("{e}"));
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.open_project(&dir);
        settle(&mut app);
        let id = app.tracks[0].regions[0].source;
        assert_eq!(app.source_length(id), 2.5);
    }

    /// An app with a 1 s file on each of the first `tracks` tracks.
    fn app_with_tracks(files: &Path, tracks: usize) -> (DawApp, std::rc::Rc<std::cell::RefCell<Vec<daw388_engine::Engine>>>) {
        let platform = FakePlatform::new(None);
        let engines = std::rc::Rc::clone(&platform.engines);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(platform));
        let paths: Vec<PathBuf> = (0..tracks)
            .map(|t| {
                let path = files.join(format!("{:02}_track.wav", t + 1));
                write_wav_of(&path, 1.0, 0.25);
                path
            })
            .collect();
        app.load_paths(paths);
        settle(&mut app);
        (app, engines)
    }

    /// Put the tape at `seconds` (48 kHz).
    fn locate(app: &mut DawApp, engines: &std::cell::RefCell<Vec<daw388_engine::Engine>>, seconds: f64) {
        app.engine_send(Command::Locate(seconds * 48_000.0));
        render_latest(engines);
    }

    #[test]
    fn split_selected_or_everything_at_the_playhead() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, engines) = app_with_tracks(files.path(), 2);
        locate(&mut app, &engines, 0.5);
        app.split();
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 500), (500, 500, 500)]);
        assert_eq!(regions_ms(&app, 1).len(), 2);
        assert_eq!(app.history.undo_name(), Some("Split"));
        app.undo();
        app.select_region(0, 0, false);
        app.split();
        assert_eq!(regions_ms(&app, 0).len(), 2);
        assert_eq!(regions_ms(&app, 1).len(), 1, "only the selected region");
    }

    #[test]
    fn cut_and_paste_regions() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, engines) = app_with_tracks(files.path(), 1);
        app.select_region(0, 0, false);
        app.cut();
        assert!(app.tracks[0].regions.is_empty());
        assert_eq!(app.history.undo_name(), Some("Cut"));
        locate(&mut app, &engines, 2.0);
        app.paste();
        assert_eq!(regions_ms(&app, 0), vec![(2000, 0, 1000)]);
        assert_eq!(app.history.undo_name(), Some("Paste"));
        assert_eq!(app.editor.selection, vec![(0, 0)], "the pasted region is selected");
    }

    #[test]
    fn a_splice_and_an_insert() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, engines) = app_with_tracks(files.path(), 2);
        app.select_range(0.25, 0.5);
        app.cut();
        for track in 0..2 {
            assert_eq!(regions_ms(&app, track), vec![(0, 0, 250), (250, 500, 500)]);
        }
        assert_eq!(app.history.undo_name(), Some("Splice"));
        assert!(app.editor.range.is_none());
        locate(&mut app, &engines, 0.25);
        app.paste();
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 250), (250, 250, 250), (500, 500, 500)]);
        assert_eq!(app.history.undo_name(), Some("Insert"));
    }

    #[test]
    fn delete_a_range_leaves_a_gap() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 1);
        app.select_range(0.5, 0.25);
        app.delete();
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 250), (500, 500, 500)]);
        assert_eq!(app.history.undo_name(), Some("Erase"));
    }

    #[test]
    fn moving_onto_a_waiting_track_is_refused() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 1);
        app.tracks[1].unresolved =
            Some(Unresolved { source: app.sources.add(files.path().join("weg.wav"), sources::SourceState::Missing), name: "weg".into() });
        app.select_region(0, 0, false);
        app.move_selection(1, 0.0);
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 1000)]);
        assert!(app.status.contains("clear the track"), "{}", app.status);
    }

    #[test]
    fn moving_keeps_the_selection() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 1);
        app.select_region(0, 0, false);
        app.move_selection(2, 0.5);
        assert!(app.tracks[0].regions.is_empty());
        assert_eq!(regions_ms(&app, 2), vec![(500, 0, 1000)]);
        assert_eq!(app.editor.selection, vec![(2, 0)]);
        assert_eq!(app.history.undo_name(), Some("Move"));
        app.move_selection(0, -5.0);
        assert_eq!(regions_ms(&app, 2), vec![(0, 0, 1000)], "not before 0:00");
    }

    #[test]
    fn a_track_without_a_name_takes_the_name_of_what_lands_on_it() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 1);
        app.tracks[0].name = "bass".into();
        app.select_region(0, 0, false);
        app.move_selection(3, 0.0);
        assert_eq!(app.tracks[3].name, "bass", "the name comes along");
        app.undo();
        assert!(app.tracks[3].name.is_empty(), "and goes back with undo");
        app.tracks[5].name = "keep".into();
        app.select_region(0, 0, false);
        app.move_selection(5, 0.0);
        assert_eq!(app.tracks[5].name, "keep", "a named track keeps its name");
    }

    #[test]
    fn alt_drag_copies_the_selection() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 1);
        app.select_region(0, 0, false);
        app.copy_selection(1, 2.0);
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 1000)], "the original stays");
        assert_eq!(regions_ms(&app, 1), vec![(2000, 0, 1000)]);
        assert_eq!(app.tracks[1].name, "01_track");
        assert_eq!(app.editor.selection, vec![(1, 0)], "the copy is selected");
        assert_eq!(app.history.undo_name(), Some("Copy"));
    }

    #[test]
    fn a_stereo_file_goes_on_two_tracks() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let stereo = files.path().join("Stereo split test.wav");
        let spec = hound::WavSpec { channels: 2, sample_rate: 48_000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut writer = hound::WavWriter::create(&stereo, spec).unwrap_or_else(|e| panic!("{e}"));
        for _ in 0..4_800 {
            writer.write_sample(0.5f32).unwrap_or_else(|e| panic!("{e}"));
            writer.write_sample(-0.25f32).unwrap_or_else(|e| panic!("{e}"));
        }
        writer.finalize().unwrap_or_else(|e| panic!("{e}"));
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.import_path(2, &stereo);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 2), vec![(0, 0, 100)]);
        assert_eq!(regions_ms(&app, 3), vec![(0, 0, 100)]);
        assert_eq!((app.tracks[2].name.as_str(), app.tracks[3].name.as_str()), ("Stereo split test L", "Stereo split test R"));
        assert_eq!((app.tracks[2].pan, app.tracks[3].pan), (-1.0, 1.0));
        let level = |track: usize| {
            let source = app.tracks[track].regions[0].source;
            app.sources.get(source).and_then(|s| s.clip.as_ref()).map_or(0.0, |c| c.samples[10])
        };
        assert!((level(2) - 0.5).abs() < 1e-3 && (level(3) + 0.25).abs() < 1e-3, "left and right apart");
        app.undo();
        assert!(app.tracks[2].regions.is_empty() && app.tracks[3].regions.is_empty(), "one undo step");

        app.import_path(7, &stereo);
        settle(&mut app);
        assert_eq!(app.tracks[7].regions.len(), 1, "no track 9: mono on track 8");
        assert!(app.status.contains("mixed to mono"), "{}", app.status);
    }

    #[test]
    fn trimming_stops_at_the_source() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 1);
        app.trim(0, 0, timeline::Edge::End, 5.0);
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 1000)]);
        app.trim(0, 0, timeline::Edge::Start, 0.25);
        assert_eq!(regions_ms(&app, 0), vec![(250, 250, 750)]);
        assert_eq!(app.history.undo_name(), Some("Trim"));
        assert_eq!(app.editor.selection, vec![(0, 0)]);
        app.trim(0, 0, timeline::Edge::Start, 0.0);
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 1000)], "pulled back");
    }

    #[test]
    fn renaming_is_a_step() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 1);
        app.rename(0, " Kick ".into());
        assert_eq!(app.tracks[0].name, "Kick");
        assert_eq!(app.history.undo_name(), Some("Rename"));
        app.undo();
        assert_eq!(app.tracks[0].name, "01_track");
    }

    #[test]
    fn dropped_files_are_one_step() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        let mut paths: Vec<PathBuf> = (0..3)
            .map(|n| {
                let path = files.path().join(format!("{n}.wav"));
                write_wav_of(&path, 0.5, 0.25);
                path
            })
            .collect();
        let text = files.path().join("notities.txt");
        std::fs::write(&text, "no audio").unwrap_or_else(|e| panic!("{e}"));
        paths.push(text);
        app.drop_files(6, 1.0, paths);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 6), vec![(1000, 0, 500)]);
        assert_eq!(regions_ms(&app, 7), vec![(1000, 0, 500)]);
        assert!(app.status.contains("2 file(s) not placed"), "{}", app.status);
        assert_eq!(app.history.len(), 1);
        app.undo();
        assert!(app.tracks[6].regions.is_empty() && app.tracks[7].regions.is_empty());
    }

    #[test]
    fn undo_clears_the_selection() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.clear_track(1);
        app.select_region(0, 0, false);
        app.undo();
        assert!(app.editor.selection.is_empty());
    }

    #[test]
    fn inputs_the_interface_lacks_are_spread_over_the_ones_it_has() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        assert_eq!(app.tracks[7].input, Some(8), "no input device: nothing to fit");
        if let Some(output) = &mut app.output {
            output.input = Some(InputInfo { device: "Duo".into(), channels: 2 });
        }
        app.tracks[1].input = None;
        let moved = app.fit_inputs();
        let inputs: Vec<Option<u16>> = app.tracks.iter().map(|t| t.input).collect();
        assert_eq!(inputs, vec![Some(1), None, Some(1), Some(2), Some(1), Some(2), Some(1), Some(2)]);
        assert!(moved.is_some_and(|m| m.contains("3, 4, 5, 6, 7, 8")));
        assert!(app.fit_inputs().is_none(), "nothing left to move");
        app.new_project();
        assert_eq!(app.tracks[2].input, Some(1), "a new project fits too");
    }

    #[test]
    fn rec_explains_what_is_missing() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.record();
        assert!(app.status.contains("Save the project first"), "{}", app.status);
        app.set_routing(Routing::Classic);
        app.tracks[3].channel = ChannelEntry::default();
        app.toggle_arm(3);
        assert!(app.tracks[3].armed);
        assert!(app.status.contains("receives nothing"), "RMX without ASSIGN: {}", app.status);
        app.tracks[4].channel = ChannelEntry { source: ChannelSource::Line, direct: true, lr: true, ..ChannelEntry::default() };
        app.status.clear();
        app.toggle_arm(4);
        assert!(app.status.is_empty(), "LINE with DIRECT, an input and L-R: {}", app.status);
        app.tracks[5].channel.lr = false;
        app.toggle_arm(5);
        assert!(app.status.contains("you won't hear it"), "off L-R while others are on it: {}", app.status);
    }

    #[test]
    fn tap_tempo_follows_the_presses() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.now = 10.0;
        assert_eq!(app.tap(), None, "one press is not a tempo yet");
        app.now = 10.5;
        assert_eq!(app.tap(), Some(120.0));
        app.now = 11.0;
        app.tap();
        app.now = 11.6;
        let bpm = app.tap().unwrap_or_default();
        assert!((bpm - 112.5).abs() < 0.01, "the average of the presses: {bpm}");
        app.now = 20.0;
        assert_eq!(app.tap(), None, "after a pause the count starts again");
        app.metronome.unit = 8;
        app.now = 20.25;
        assert_eq!(app.tap(), Some(120.0), "in 6/8 a tap is an eighth note");
    }

    #[test]
    fn the_metronome_is_saved_with_the_project() {
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = root.path().join("Demo");
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(dir.clone()))));
        let metronome = MetronomeSettings { click: true, always: false, bpm: 87.0, beats: 3, unit: 4, volume_db: -10.0, count_in: 1 };
        app.set_metronome(metronome);
        assert!(app.dirty);
        assert!(app.save(Backup::Always));
        app.new_project();
        assert_eq!(app.metronome, MetronomeSettings::default());
        app.open_project(&dir);
        assert_eq!(app.metronome, metronome);
    }

    #[test]
    fn a_newer_release_is_announced_and_a_check_can_be_asked_for() {
        let ctx = egui::Context::default();
        let platform = FakePlatform::new(None);
        let release = platform.release.clone();
        *release.borrow_mut() = Some(Ok(r#"{"tag_name": "v99.0.0"}"#.into()));
        let mut app = DawApp::new(&ctx, Box::new(platform));
        app.poll_update();
        assert_eq!(app.update_available.as_deref(), Some("99.0.0"), "checked at startup");
        assert!(app.status.contains("99.0.0 is available"), "{}", app.status);
        assert_eq!(app.preferences.latest_version.as_deref(), Some("99.0.0"));
        assert!(app.preferences.update_checked_at.is_some());

        *release.borrow_mut() = Some(Ok(format!(r#"{{"tag_name": "v{}"}}"#, env!("CARGO_PKG_VERSION"))));
        app.check_for_updates(true);
        app.poll_update();
        assert!(app.update_available.is_none());
        assert!(app.status.contains("is the latest version"), "{}", app.status);

        *release.borrow_mut() = Some(Err("offline".into()));
        app.check_for_updates(true);
        app.poll_update();
        assert!(app.status.contains("Cannot check for updates: offline"), "{}", app.status);

        // Switched off: no check at startup.
        let platform = FakePlatform::new(None);
        *platform.release.borrow_mut() = Some(Ok(r#"{"tag_name": "v99.0.0"}"#.into()));
        let mut app = DawApp::new(&ctx, Box::new(platform));
        app.preferences.check_updates = false;
        app.update_available = None;
        app.update_rx = None;
        app.startup_update_check();
        assert!(app.update_rx.is_none() && app.update_available.is_none());
    }

    #[test]
    fn unsaved_changes_ask_before_new() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.request(Pending::New);
        assert!(app.pending.is_none(), "nothing to lose, so no question");
        app.mark_dirty();
        app.request(Pending::New);
        assert_eq!(app.pending, Some(Pending::New));
    }

    #[test]
    fn the_zoom_settles_at_every_window_size() {
        // Run frames as eframe does (the window in points shrinks as the zoom grows) and check
        // that the zoom stops moving: at some heights it used to flip every frame (0.32.0), and
        // with the console centred it swung for some twenty frames before it waited after a change.
        for (compact, drawer) in [(false, false), (true, false), (false, true)] {
            for height in (560..1300).step_by(37).chain([644, 779, 806]) {
                let (ctx, size) = (egui::Context::default(), egui::vec2(1500.0, height as f32));
                let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
                (app.compact, app.compact_pending, app.editor.settings.open) = (compact, false, drawer);
                let mut zooms = Vec::new();
                for _ in 0..30 {
                    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size / ctx.zoom_factor());
                    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui));
                    out.textures_delta.clear();
                    zooms.push(ctx.zoom_factor());
                }
                assert!(zooms[8..].windows(2).all(|p| p[0] == p[1]), "compact {compact}, drawer {drawer}, height {height}: {zooms:?}");
            }
        }
    }

    #[test]
    fn quitting_from_the_system_asks_about_unsaved_work() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.request_quit();
        assert_eq!(app.quit_answer(), Some(true), "nothing unsaved: quit straight away");
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.mark_dirty();
        app.request_quit();
        assert_eq!(app.quit_answer(), None, "the question is open");
        app.pending = None;
        assert_eq!(app.quit_answer(), Some(false), "cancelled");
    }

    #[test]
    fn a_project_from_the_finder_asks_before_replacing_unsaved_work() {
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let project = root.path().join("Demo.daw388");
        std::fs::create_dir(&project).unwrap_or_else(|e| panic!("{e}"));
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.mark_dirty();
        app.open_documents(vec![project.clone()]);
        assert_eq!(app.pending, Some(Pending::Open(Some(project))));
    }

    #[test]
    fn closing_the_project_empties_it_and_quitting_asks_first() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let kick = files.path().join("kick.wav");
        write_wav(&kick);
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(Some(root.path().join("Demo")))));
        app.load_paths(vec![kick]);
        app.poll_loads();
        app.request(Pending::Quit);
        assert_eq!(app.pending, Some(Pending::Quit), "unsaved work: ask before quitting");
        assert!(!app.may_close);
        app.pending = None;
        assert!(app.save(Backup::Always));
        // A take that was undone: the saved project does not use it.
        let undone = root.path().join("Demo").join("audio").join("01_kick_take1.wav");
        write_wav(&undone);
        app.request(Pending::Close);
        assert!(app.tracks[0].regions.is_empty());
        assert_eq!(app.project_name(), "Untitled");
        assert!(app.status.contains("Demo closed"), "{}", app.status);
        assert!(app.status.contains("1 unused audio file"), "{}", app.status);
        assert!(!undone.exists(), "to the trash");
        assert!(root.path().join("Demo").join("audio").join("kick.wav").exists(), "what the project uses stays");
        app.request(Pending::Quit);
        assert!(app.may_close, "nothing unsaved: quit straight away");
    }

    #[test]
    fn counter_shows_minutes_seconds_and_tenths() {
        assert_eq!(format_counter(0.0), "00:00.0");
        assert_eq!(format_counter(61.25), "01:01.2");
        assert_eq!(format_counter(-3.0), "-00:03.0");
        assert_eq!(format_counter(-0.04), "00:00.0");
    }

    #[test]
    fn fader_taper_gives_most_travel_around_zero() {
        assert_eq!(fader_position(MIN_DB), 0.0);
        assert_eq!(fader_position(MAX_DB), 1.0);
        assert!((fader_position(0.0) - 0.74).abs() < 1e-6);
        for db in [-55.0, -35.0, -12.5, -1.0, 0.0, 3.3, 5.5] {
            assert!((fader_db(fader_position(db)) - db).abs() < 1e-4, "{db}");
        }
        // Between -10 and +5 dB there is far more travel per dB than at the quiet end.
        let near_zero = (fader_position(5.0) - fader_position(-10.0)) / 15.0;
        let quiet = (fader_position(-40.0) - fader_position(MIN_DB)) / 20.0;
        assert!(near_zero > 3.0 * quiet);
        // About as fine as Logic around 0 dB: at least 10 points of travel per dB.
        let around_zero = (fader_position(3.0) - fader_position(-3.0)) / 6.0;
        assert!(around_zero * FADER_HEIGHT >= 10.0, "{}", around_zero * FADER_HEIGHT);
        // The meter scale runs from -60 at the bottom to 0 dBFS at the top.
        assert_eq!(scale_position(&METER_TAPER, MIN_DB), 0.0);
        assert_eq!(scale_position(&METER_TAPER, 0.0), 1.0);
        assert_eq!(scale_position(&METER_TAPER, 3.0), 1.0);
        assert_eq!(format_db(MIN_DB), "-∞ dB");
        assert_eq!(format_db(-3.0), "-3.0 dB");
    }

    #[test]
    fn db_and_gain_round_trip() {
        assert_eq!(db_to_gain(MIN_DB), 0.0);
        assert!((db_to_gain(0.0) - 1.0).abs() < 1e-6);
        assert!((gain_to_db(db_to_gain(-12.0)) + 12.0).abs() < 1e-4);
    }

    #[test]
    fn a_linked_pair_follows_either_side() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.set_link(0, true);
        app.sync_links();
        app.tracks[0].fader_db = -6.0;
        app.tracks[0].channel.trim_db = 10.0;
        app.sync_links();
        assert_eq!(app.tracks[1].fader_db, -6.0);
        assert_eq!(app.tracks[1].channel.trim_db, 10.0);
        app.tracks[1].pan = 0.4;
        app.tracks[1].mute = true;
        app.sync_links();
        assert_eq!(app.tracks[0].pan, -0.4, "the right side moved: the left mirrors it");
        assert!(app.tracks[0].mute);
        assert!(app.mixer.links[0]);
    }

    #[test]
    fn linking_with_a_centred_pan_spreads_the_pair() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.tracks[0].pan = 0.0;
        app.tracks[1].fader_db = -10.0;
        app.set_link(0, true);
        assert_eq!((app.tracks[0].pan, app.tracks[1].pan), (-1.0, 1.0));
        assert_eq!(app.tracks[1].fader_db, app.tracks[0].fader_db, "the right takes the left's settings");
        app.sync_links();
        app.set_link(0, false);
        app.sync_links();
        app.tracks[0].fader_db = -20.0;
        app.sync_links();
        assert_ne!(app.tracks[1].fader_db, -20.0, "unlinked: loose again");
    }

    #[test]
    fn solo_and_rec_follow_the_pair() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.set_link(0, true);
        app.sync_links();
        app.tracks[0].solo = true;
        app.toggle_arm(0);
        app.sync_links();
        assert!(app.tracks[1].solo);
        assert!(app.tracks[1].armed);
        app.tracks[1].solo = false;
        app.link_touched = Some(1);
        app.sync_links();
        assert!(!app.tracks[0].solo, "the right side's key counts too");
    }

    fn sources(tracks: &[usize]) -> [bool; TRACKS] {
        std::array::from_fn(|t| tracks.contains(&t))
    }

    #[test]
    fn bounce_to_a_pair_sets_the_recipe() {
        // PROJECT.md, "Pingpong naar stereo": 3 to 5 onto 7 and 8.
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.bounce_setup(sources(&[2, 3, 4]), Target::Pair(3), BounceOptions::default());
        assert_eq!(app.mixer.mode, Routing::Classic);
        for (t, track) in app.tracks.iter().enumerate().take(5).skip(2) {
            let c = &track.channel;
            assert_eq!(c.source, ChannelSource::Rmx, "track {}", t + 1);
            assert_eq!(c.assign, [false, false, false, true]);
            assert!(!c.lr && !c.direct);
            assert!(track.monitor.mute, "silenced in MONITOR");
        }
        for (t, pan) in [(6, -1.0), (7, 1.0)] {
            let track = &app.tracks[t];
            assert!(track.armed, "track {} armed", t + 1);
            assert!(!track.channel.lr && !track.channel.direct && track.channel.assign == [false; 4]);
            assert!(!track.monitor.mute);
            assert_eq!(track.monitor.pan, pan);
        }
        assert!(app.mixer.links[3], "the target pair is linked");
        assert!(app.tracks.iter().all(|t| !t.channel.lr), "no channel on L-R: MONITOR reaches STEREO");
        assert_eq!(app.status, "Bounce ready: press REC and PLAY");
    }

    #[test]
    fn bounce_to_one_track_pans_to_its_side() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.bounce_setup(sources(&[0, 1, 2]), Target::Track(3), BounceOptions::default());
        for track in &app.tracks[..3] {
            assert_eq!(track.pan, 1.0, "track 4 is an even bus: right");
            assert_eq!(track.channel.assign, [false, true, false, false]);
        }
        assert!(app.tracks[3].armed);
        assert_eq!(app.tracks[3].monitor.pan, 0.0, "a mono target in the middle");
        assert!(!app.tracks[2].armed, "track 3 is a source, not a target");

        app.bounce_setup(sources(&[0, 1]), Target::Track(2), BounceOptions::default());
        assert_eq!(app.tracks[0].pan, -1.0, "track 3 is an odd bus: left");
    }

    #[test]
    fn bounce_keeps_the_pan_of_a_pair_and_leaves_the_rest() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.set_routing(Routing::Classic);
        app.tracks[0].pan = 0.3;
        app.tracks[5].fader_db = -7.0;
        let before = ChannelEntry { lr: false, ..app.tracks[5].channel };
        let options = BounceOptions { silence_sources: false, link_target: false, include_effects: false };
        app.bounce_setup(sources(&[0]), Target::Pair(3), options);
        assert_eq!(app.tracks[0].pan, 0.3, "PAN places the source between 7 and 8");
        assert!(!app.tracks[0].monitor.mute, "not silenced without the option");
        assert!(!app.mixer.links[3], "not linked without the option");
        assert_eq!(app.mixer.effects.to_pgm, None, "the returns stay on the stereo bus without the option");
        assert_eq!(app.tracks[5].channel, before, "track 6 is neither source nor target: only off L-R");
        assert_eq!(app.tracks[5].fader_db, -7.0);
    }

    #[test]
    fn bounce_takes_the_effects_onto_the_target() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.bounce_setup(sources(&[0, 1]), Target::Pair(3), BounceOptions::default());
        assert_eq!(app.mixer.effects.to_pgm, Some(3));
        assert_eq!(mixer_params(&app.mixer, &app.preferences, 2).rtn_to_pgm, Some(3));
        app.mixer.effects.rtn[1].pan = 0.4;
        app.bounce_setup(sources(&[0, 1]), Target::Track(3), BounceOptions::default());
        assert_eq!(app.mixer.effects.to_pgm, Some(1), "track 4 is on ASSIGN 3-4");
        assert!(app.mixer.effects.rtn.iter().all(|r| r.pan == 1.0), "both returns to the even side");
        assert!(!app.bounce_notes(Target::Track(3), true).iter().any(|n| n.contains("EFFECT RTN")), "a new project's returns are open");
        for rtn in &mut app.mixer.effects.rtn {
            rtn.gain_db = MIN_DB;
        }
        assert!(app.bounce_notes(Target::Track(3), true).iter().any(|n| n.contains("EFFECT RTN 1 and 2 are closed")));
        assert!(!app.bounce_notes(Target::Track(3), false).iter().any(|n| n.contains("EFFECT RTN")), "not without the option");
        app.mixer.effects.rtn[0].gain_db = 0.0;
        assert!(!app.bounce_notes(Target::Track(3), true).iter().any(|n| n.contains("EFFECT RTN")));
        app.set_routing(Routing::Simple);
        app.apply_simple();
        assert_eq!(app.mixer.effects.to_pgm, None, "SIMPLE has no buses");
    }

    #[test]
    fn a_track_is_never_source_and_target() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.bounce_setup(sources(&[0, 6, 7]), Target::Pair(3), BounceOptions::default());
        assert_eq!(app.tracks[6].channel.assign, [false; 4], "7 is the target, not a source");
        assert!(app.tracks[6].armed);
        assert_eq!(app.tracks[0].channel.assign, [false, false, false, true]);
    }

    #[test]
    fn armed_sources_are_made_safe() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.toggle_arm(0);
        assert!(app.tracks[0].armed);
        app.bounce_setup(sources(&[0]), Target::Track(1), BounceOptions::default());
        assert!(!app.tracks[0].armed, "a source would record over itself");
    }

    #[test]
    fn a_mono_target_on_a_linked_pair_unlinks_it() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.set_link(3, true);
        app.sync_links();
        app.bounce_setup(sources(&[0, 1]), Target::Track(6), BounceOptions::default());
        app.sync_links();
        assert!(!app.mixer.links[3]);
        assert!(app.tracks[6].armed);
        assert!(!app.tracks[7].armed, "only the target records");
    }

    #[test]
    fn a_linked_source_pair_stays_together_onto_one_track() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.set_link(0, true);
        app.sync_links();
        app.bounce_setup(sources(&[0, 1]), Target::Track(3), BounceOptions::default());
        app.sync_links();
        assert_eq!((app.tracks[0].pan, app.tracks[1].pan), (1.0, 1.0), "both to bus 4, not mirrored back");
        assert!(app.mixer.links[0]);
    }

    #[test]
    fn the_routing_sent_is_that_of_the_manual_bounce() {
        // The engine's test `a_bounce_from_tape_needs_no_input_and_lines_up_with_its_source`
        // records track 1 onto track 3 with: RMX, ASSIGN 3-4, PAN hard left, no L-R, no DIRECT.
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.bounce_setup(sources(&[0]), Target::Track(2), BounceOptions::default());
        let params = channel_params(&app.tracks[0]);
        assert_eq!(params.source, Source::Remix);
        assert_eq!(params.assign, [false, true, false, false]);
        assert_eq!(params.pan, -1.0);
        assert!(!params.lr && !params.direct);
        assert!(app.tracks[2].armed);
    }

    #[test]
    fn bounce_notes_warn_about_audio_and_closed_masters() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 1);
        // Track 1 has audio; in SIMPLE every channel is on L-R.
        let notes = app.bounce_notes(Target::Pair(0), false);
        assert!(notes.iter().any(|n| n == "Track 1 has audio; recording replaces it where you record."), "{notes:?}");
        assert!(notes.iter().any(|n| n.starts_with("Apply switches the console to 388")), "{notes:?}");

        app.set_routing(Routing::Classic);
        for t in &mut app.tracks {
            t.channel.lr = false;
        }
        app.mixer.even_db = MIN_DB;
        let notes = app.bounce_notes(Target::Pair(0), false);
        assert!(notes.iter().any(|n| n.contains("PGM MASTER EVEN is closed: track 2 records silence")), "{notes:?}");
        assert!(!notes.iter().any(|n| n.contains("switches")), "{notes:?}");
    }

    #[test]
    fn bounce_setup_opens_empty_and_closes_on_apply() {
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.open_bounce();
        assert_eq!(app.bounce, Some(BounceDraft::default()));
        app.apply_bounce();
        assert!(app.bounce.is_some(), "nothing chosen: Apply does nothing");
        if let Some(draft) = &mut app.bounce {
            draft.sources[0] = true;
            draft.target = Some(Target::Track(1));
        }
        app.apply_bounce();
        assert!(app.bounce.is_none());
        assert!(app.tracks[1].armed);
    }

    #[test]
    fn a_track_an_edit_empties_loses_its_name() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        assert_eq!(app.tracks[0].name, "01_track");
        app.select_region(0, 0, false);
        app.delete();
        assert!(app.tracks[0].regions.is_empty());
        assert_eq!(app.tracks[0].name, "", "the name came with the audio, as with CLEAR");
        assert_eq!(app.tracks[1].name, "02_track", "track 2 keeps its audio and name");
        app.undo();
        assert_eq!(app.tracks[0].name, "01_track", "undo brings it back");
    }

    #[test]
    fn a_new_project_is_unlinked() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.set_link(0, true);
        app.sync_links();
        app.reset();
        assert!(!app.mixer.links[0]);
        assert!(app.link_seen.is_none());
    }

    #[test]
    fn a_linked_region_brings_its_counterpart() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.set_link(0, true);
        app.select_region(1, 0, false);
        let mut picked = app.editor.selection.clone();
        picked.sort_unstable();
        assert_eq!(picked, vec![(0, 0), (1, 0)]);
        app.move_selection(0, 0.5);
        assert_eq!(regions_ms(&app, 0), vec![(500, 0, 1000)]);
        assert_eq!(regions_ms(&app, 1), vec![(500, 0, 1000)]);
        app.undo();
        assert_eq!(regions_ms(&app, 0), vec![(0, 0, 1000)], "one undo step for both");
        assert_eq!(regions_ms(&app, 1), vec![(0, 0, 1000)]);
        app.select_region(0, 0, false);
        app.select_region(0, 0, true);
        assert!(app.editor.selection.is_empty(), "taking one out takes out both");
    }

    #[test]
    fn a_linked_pair_moves_only_onto_a_linked_pair() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.set_link(0, true);
        app.select_region(0, 0, false);
        app.move_selection(1, 0.0);
        assert_eq!(regions_ms(&app, 0).len(), 1, "one track down would split the pair: stays");
        app.move_selection(2, 0.0);
        assert_eq!(regions_ms(&app, 0).len(), 1, "3-4 is not linked: stays");
        app.set_link(1, true);
        app.select_region(0, 0, false);
        app.move_selection(2, 0.0);
        assert!(app.tracks[0].regions.is_empty() && app.tracks[1].regions.is_empty());
        assert_eq!(regions_ms(&app, 2).len(), 1);
        assert_eq!(regions_ms(&app, 3).len(), 1);
    }

    #[test]
    fn trim_and_clear_take_both_sides() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, _engines) = app_with_tracks(files.path(), 2);
        app.set_link(0, true);
        app.trim(0, 0, timeline::Edge::End, 0.5);
        assert_eq!(regions_ms(&app, 1), vec![(0, 0, 500)]);
        app.clear_track(1);
        assert!(app.tracks[0].regions.is_empty() && app.tracks[1].regions.is_empty());
        app.undo();
        assert_eq!(regions_ms(&app, 0).len(), 1, "one undo step");
        assert_eq!(regions_ms(&app, 1).len(), 1);
    }

    /// A short stereo WAV: left 0.5, right -0.25.
    fn write_stereo(path: &Path) {
        let spec = hound::WavSpec { channels: 2, sample_rate: 48_000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut writer = hound::WavWriter::create(path, spec).unwrap_or_else(|e| panic!("{e}"));
        for _ in 0..4_800 {
            writer.write_sample(0.5f32).unwrap_or_else(|e| panic!("{e}"));
            writer.write_sample(-0.25f32).unwrap_or_else(|e| panic!("{e}"));
        }
        writer.finalize().unwrap_or_else(|e| panic!("{e}"));
    }

    #[test]
    fn a_stereo_import_on_an_odd_track_links_the_pair() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let stereo = files.path().join("Pair.wav");
        write_stereo(&stereo);
        let ctx = egui::Context::default();
        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.import_path(2, &stereo);
        settle(&mut app);
        assert!(app.mixer.links[1], "tracks 3 and 4 linked");
        assert_eq!((app.tracks[2].pan, app.tracks[3].pan), (-1.0, 1.0));
        app.import_path(5, &stereo);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 6).len(), 1, "on 6 and 7");
        assert!(!app.mixer.links[2] && !app.mixer.links[3], "not a pair: stays loose");

        let mut app = DawApp::new(&ctx, Box::new(FakePlatform::new(None)));
        app.preferences.link_stereo_imports = false;
        app.import_path(0, &stereo);
        settle(&mut app);
        assert_eq!(regions_ms(&app, 1).len(), 1);
        assert!(!app.mixer.links[0], "switched off in Settings");
    }

    #[test]
    fn load_on_a_linked_pair_fills_both_tracks() {
        let files = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (mut app, engines) = app_with_tracks(files.path(), 2);
        app.set_link(0, true);
        let stereo = files.path().join("Over.wav");
        write_stereo(&stereo);
        app.import_path(1, &stereo);
        settle(&mut app);
        let source_level = |app: &DawApp, track: usize| {
            let source = app.tracks[track].regions[0].source;
            app.sources.get(source).and_then(|s| s.clip.as_ref()).map_or(0.0, |c| c.samples[10])
        };
        assert!((source_level(&app, 0) - 0.5).abs() < 1e-3, "left on track 1, although it was loaded on 2");
        assert!((source_level(&app, 1) + 0.25).abs() < 1e-3, "right on track 2, although 2 was not free");

        let mono = files.path().join("Mono.wav");
        write_wav_of(&mono, 0.5, 0.25);
        locate(&mut app, &engines, 2.0);
        app.import_path(0, &mono);
        settle(&mut app);
        assert_eq!(app.tracks[0].regions.last().map(|r| r.start), Some(2.0));
        assert_eq!(app.tracks[1].regions.last().map(|r| r.start), Some(2.0), "a mono file on both");
        app.undo();
        assert!(app.tracks[1].regions.iter().all(|r| r.start < 2.0), "one undo step");
    }

    fn crash_report() -> CrashReport {
        CrashReport {
            path: PathBuf::from("/logs/crash-2026-11-26-143012.txt"),
            name: "crash-2026-11-26-143012.txt".into(),
            head: vec!["DAW 388 crash report".into(), "Version: 0.40.0".into()],
            shown: "~/logs/crash-2026-11-26-143012.txt".into(),
        }
    }

    #[test]
    fn a_new_crash_report_is_offered_once() {
        let ctx = egui::Context::default();
        let mut platform = FakePlatform::new(None);
        platform.crash = Some(crash_report());
        let urls = std::rc::Rc::clone(&platform.opened_urls);
        let revealed = std::rc::Rc::clone(&platform.revealed);
        let mut app = DawApp::new(&ctx, Box::new(platform));
        assert_eq!(app.crash_offer.as_ref().map(|r| r.name.as_str()), Some("crash-2026-11-26-143012.txt"));
        app.answer_crash(crash::CrashAnswer::Mail);
        assert!(app.crash_offer.is_none());
        assert_eq!(app.preferences.crash_seen.as_deref(), Some("crash-2026-11-26-143012.txt"));
        assert!(urls.borrow()[0].starts_with("mailto:app-support@webdesignplus.nl?subject=DAW%20388%200.40.0"));
        assert_eq!(revealed.borrow().as_slice(), [PathBuf::from("/logs")], "the folder, to attach the report");
        // The next start: the same report is not offered again.
        let mut platform = FakePlatform::new(None);
        platform.crash = Some(crash_report());
        let mut again = DawApp::new(&ctx, Box::new(platform));
        again.preferences.crash_seen = app.preferences.crash_seen.clone();
        again.crash_offer = None;
        again.startup_crash_check();
        assert!(again.crash_offer.is_none());
    }

    #[test]
    fn show_report_opens_the_report_and_not_now_only_remembers() {
        let ctx = egui::Context::default();
        let mut platform = FakePlatform::new(None);
        platform.crash = Some(crash_report());
        let urls = std::rc::Rc::clone(&platform.opened_urls);
        let revealed = std::rc::Rc::clone(&platform.revealed);
        let mut app = DawApp::new(&ctx, Box::new(platform));
        app.answer_crash(crash::CrashAnswer::Show);
        assert_eq!(revealed.borrow().as_slice(), [PathBuf::from("/logs/crash-2026-11-26-143012.txt")]);
        app.crash_offer = Some(crash_report());
        app.answer_crash(crash::CrashAnswer::Later);
        assert_eq!(revealed.borrow().len(), 1);
        assert!(urls.borrow().is_empty(), "nothing is sent without asking");
        assert_eq!(app.preferences.crash_seen.as_deref(), Some("crash-2026-11-26-143012.txt"));
    }

    #[test]
    fn no_crash_report_no_question_and_the_log_folder_is_shown() {
        let ctx = egui::Context::default();
        let platform = FakePlatform::new(None);
        let revealed = std::rc::Rc::clone(&platform.revealed);
        let mut app = DawApp::new(&ctx, Box::new(platform));
        assert!(app.crash_offer.is_none());
        app.show_log_folder();
        assert_eq!(revealed.borrow().as_slice(), [PathBuf::from("/logs")]);
    }
}
