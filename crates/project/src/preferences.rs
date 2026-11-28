//! App-wide preferences (not per project): the audio output the user chose. Stored as
//! `settings.json` in the platform's configuration folder; a missing or unreadable file gives the
//! defaults.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preferences {
    /// The chosen output device; `None` follows the system's default device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_device: Option<String>,
    /// The chosen sample rate; `None` uses the device's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    /// The chosen buffer size in frames; `None` uses the device's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer_frames: Option<u32>,
    /// The input device to record from; `None`: no input (nothing is opened, so no microphone
    /// prompt until the user chooses one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_device: Option<String>,
    /// Hear the input through the app while recording (off: the interface's direct monitoring).
    #[serde(default = "yes")]
    pub software_monitoring: bool,
    /// Extra latency compensation in milliseconds on top of what the device reports.
    #[serde(default)]
    pub latency_offset_ms: f32,
    /// The interface channels (from 1) for the AUX and EFF masters; `None`: not sent anywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux_output: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eff_output: Option<u16>,
    /// Projects opened or saved lately, newest first (File, Open Recent).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<std::path::PathBuf>,
    /// The compact console (View, Compact console); `None`: chosen at startup from the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_console: Option<bool>,
    /// Ask GitHub for a newer version at startup, at most once a day.
    #[serde(default = "yes")]
    pub check_updates: bool,
    /// Show the explanations that appear when the mouse rests on a control.
    #[serde(default = "yes")]
    pub tooltips: bool,
    /// When the last check was (seconds since 1970) and the latest version it found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_checked_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    /// A stereo file loaded on an odd track links that track and the next one.
    #[serde(default = "yes")]
    pub link_stereo_imports: bool,
    /// What the MIDI controllers move: the targets 0.37.0 knew (read by 0.37.0 to 0.39.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "tolerant")]
    pub midi: Vec<MidiBinding>,
    /// The targets added in 0.40.0. Older versions ignore this field (and drop it when they
    /// save their settings).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "tolerant")]
    pub midi_console: Vec<MidiBinding>,
    /// The file name of the newest crash report the user was already asked about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crash_seen: Option<String>,
}

/// One of LOW, MID and HIGH of a channel's EQ (index 0, 1 and 2, as `EQ_RANGES` in the UI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqBand {
    Low,
    Mid,
    High,
}

impl EqBand {
    pub const ALL: [EqBand; 3] = [EqBand::Low, EqBand::Mid, EqBand::High];

    pub fn index(self) -> usize {
        match self {
            EqBand::Low => 0,
            EqBand::Mid => 1,
            EqBand::High => 2,
        }
    }
}

/// What a MIDI controller can move. Every index counts from 0 (`track` 0 is track 1, `rtn` 0
/// is RTN 1, `pair` 0 is LINK 1-2, `bus` 0 is ASSIGN 1-2). The first ten existed in 0.37.0 and
/// are saved in `midi` exactly as then; the others go to `midi_console` (see [`Preferences`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MidiControl {
    // 0.37.0
    Fader {
        track: usize,
    },
    Pan {
        track: usize,
    },
    Mute {
        track: usize,
    },
    Solo {
        track: usize,
    },
    Master,
    /// The PITCH knob of VARI.
    Pitch,
    Play,
    Stop,
    Rec,
    Rtz,
    // Per track
    Trim {
        track: usize,
    },
    EqGain {
        track: usize,
        band: EqBand,
    },
    EqFreq {
        track: usize,
        band: EqBand,
    },
    Aux {
        track: usize,
    },
    Eff {
        track: usize,
    },
    MonitorGain {
        track: usize,
    },
    MonitorPan {
        track: usize,
    },
    Pre {
        track: usize,
    },
    /// REC FUNCTION of the strip, and R in TRACKS.
    Arm {
        track: usize,
    },
    MonitorMute {
        track: usize,
    },
    Assign {
        track: usize,
        bus: usize,
    },
    Lr {
        track: usize,
    },
    Direct {
        track: usize,
    },
    Auto {
        track: usize,
    },
    // The master section
    Odd,
    Even,
    AuxMaster,
    EffMaster,
    Phones,
    RtnGain {
        rtn: usize,
    },
    RtnPan {
        rtn: usize,
    },
    PlateDecay,
    PlatePredelay,
    PlateTone,
    EchoTime,
    EchoFeedback,
    EchoTone,
    /// MON: on is PGM, off is CUE.
    MonPgm,
    Mono,
    MeterPost,
    Link {
        pair: usize,
    },
    // The tape deck and the mixdown deck
    Punch,
    MixRec,
    Clean,
    /// VARI (on) or FIX (off).
    Vari,
    Insert,
    Repeat,
    Click,
    Rew,
    FFwd,
    Reset,
    Cue,
    Stc,
    Tap,
}

impl MidiControl {
    /// Whether 0.37.0 knew this control, so it is saved in `midi` (which 0.37.0 to 0.39.0 read).
    pub fn legacy(self) -> bool {
        matches!(
            self,
            MidiControl::Fader { .. }
                | MidiControl::Pan { .. }
                | MidiControl::Mute { .. }
                | MidiControl::Solo { .. }
                | MidiControl::Master
                | MidiControl::Pitch
                | MidiControl::Play
                | MidiControl::Stop
                | MidiControl::Rec
                | MidiControl::Rtz
        )
    }
}

/// How a CC of a knob is read: a position, or a step of an endless encoder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidiMode {
    #[default]
    Absolute,
    /// Two's complement: 1 to 63 up, 65 to 127 down (127 is one step down).
    Relative,
    /// Around 64: above 64 up, below 64 down.
    Relative64,
}

impl MidiMode {
    pub fn is_absolute(&self) -> bool {
        *self == MidiMode::Absolute
    }
}

/// Whether a source is a control change or a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidiKind {
    Cc,
    Note,
}

/// Where a MIDI message comes from: the input's name, the channel (1 to 16), CC or note, and
/// its number.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MidiSource {
    pub port: String,
    pub channel: u8,
    pub kind: MidiKind,
    pub number: u8,
}

/// One control moved by one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiBinding {
    pub control: MidiControl,
    pub source: MidiSource,
    /// Missing in files from before 0.40.0: absolute.
    #[serde(default, skip_serializing_if = "MidiMode::is_absolute")]
    pub mode: MidiMode,
}

/// How many projects File, Open Recent lists.
pub const RECENT: usize = 8;

impl Preferences {
    /// Put `dir` at the top of the recent projects, once, keeping at most [`RECENT`].
    pub fn remember(&mut self, dir: &Path) {
        self.recent.retain(|p| p != dir);
        self.recent.insert(0, dir.to_path_buf());
        self.recent.truncate(RECENT);
    }

    /// All MIDI bindings: those of `midi`, then those of `midi_console`.
    pub fn midi_bindings(&self) -> Vec<MidiBinding> {
        self.midi.iter().chain(&self.midi_console).cloned().collect()
    }

    /// Store `all`: the 0.37.0 targets in `midi`, the others in `midi_console`.
    pub fn set_midi_bindings(&mut self, all: Vec<MidiBinding>) {
        // 0.39.0 reads only `midi` and ignores `mode`, so an encoder goes to `midi_console`.
        let (old, new) = all.into_iter().partition(|b| b.control.legacy() && b.mode == MidiMode::Absolute);
        self.midi = old;
        self.midi_console = new;
    }
}

/// A list of bindings read one by one: an entry that cannot be read (from a newer version, or
/// damaged) is left out and logged, and the rest of the settings stay. A value that is not a
/// list at all gives an empty list; this never fails.
fn tolerant<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<MidiBinding>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let serde_json::Value::Array(values) = value else {
        log::warn!("MIDI bindings ignored: not a list");
        return Ok(Vec::new());
    };
    Ok(values
        .into_iter()
        .filter_map(|value| match serde_json::from_value(value) {
            Ok(binding) => Some(binding),
            Err(e) => {
                log::warn!("MIDI binding skipped: {e}");
                None
            }
        })
        .collect())
}

fn yes() -> bool {
    true
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            output_device: None,
            sample_rate: None,
            buffer_frames: None,
            input_device: None,
            software_monitoring: true,
            latency_offset_ms: 0.0,
            aux_output: None,
            eff_output: None,
            recent: Vec::new(),
            compact_console: None,
            check_updates: true,
            tooltips: true,
            update_checked_at: None,
            latest_version: None,
            link_stereo_imports: true,
            midi: Vec::new(),
            midi_console: Vec::new(),
            crash_seen: None,
        }
    }
}

/// Read the preferences, or the defaults when there are none yet or the file is damaged.
pub fn load(path: &Path) -> Preferences {
    fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Write the preferences, creating the folder when needed.
pub fn save(path: &Path, preferences: &Preferences) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(preferences).map_err(std::io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, json)?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_bindings_round_trip_and_old_files_have_none() {
        let old: Preferences = serde_json::from_str("{}").unwrap_or_else(|e| panic!("{e}"));
        assert!(old.midi.is_empty());
        let source = |number| MidiSource { port: "BCF2000".into(), channel: 1, kind: MidiKind::Cc, number };
        let preferences = Preferences {
            midi: vec![
                MidiBinding { control: MidiControl::Fader { track: 2 }, source: source(83), mode: MidiMode::Absolute },
                MidiBinding {
                    control: MidiControl::Play,
                    source: MidiSource { kind: MidiKind::Note, ..source(36) },
                    mode: MidiMode::Absolute,
                },
            ],
            ..Preferences::default()
        };
        let json = serde_json::to_string(&preferences).unwrap_or_default();
        assert!(json.contains(r#""kind":"fader","track":2"#), "{json}");
        let back: Preferences = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back.midi, preferences.midi);
    }

    #[test]
    fn old_targets_keep_their_json_and_new_ones_have_named_fields() {
        let source = MidiSource { port: "BCF2000".into(), channel: 1, kind: MidiKind::Cc, number: 81 };
        let old = MidiBinding { control: MidiControl::Fader { track: 2 }, source: source.clone(), mode: MidiMode::Absolute };
        let json = serde_json::to_string(&old).unwrap_or_default();
        assert!(json.contains(r#""control":{"kind":"fader","track":2}"#), "{json}");
        assert!(!json.contains("mode"), "absolute is not written: {json}");
        let unit = serde_json::to_string(&MidiControl::Master).unwrap_or_default();
        assert_eq!(unit, r#"{"kind":"master"}"#);
        // What 0.39.0 wrote reads back the same.
        let from_039: MidiBinding =
            serde_json::from_str(r#"{"control":{"kind":"pan","track":0},"source":{"port":"BCF2000","channel":1,"kind":"cc","number":81}}"#)
                .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(from_039.control, MidiControl::Pan { track: 0 });
        assert_eq!(from_039.mode, MidiMode::Absolute);
        let eq = MidiBinding { control: MidiControl::EqGain { track: 1, band: EqBand::High }, source, mode: MidiMode::Relative };
        let json = serde_json::to_string(&eq).unwrap_or_default();
        assert!(json.contains(r#"{"kind":"eq_gain","track":1,"band":"high"}"#), "{json}");
        assert!(json.contains(r#""mode":"relative""#), "{json}");
        let back: MidiBinding = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back, eq);
        assert!(MidiControl::Rtz.legacy() && !MidiControl::Mono.legacy());
    }

    #[test]
    fn new_targets_go_to_their_own_field_and_unknown_ones_are_skipped() {
        let source = |number| MidiSource { port: "BCF2000".into(), channel: 1, kind: MidiKind::Cc, number };
        let all = vec![
            MidiBinding { control: MidiControl::Fader { track: 0 }, source: source(1), mode: MidiMode::Absolute },
            MidiBinding { control: MidiControl::Mono, source: source(2), mode: MidiMode::Absolute },
            MidiBinding { control: MidiControl::EqFreq { track: 3, band: EqBand::Mid }, source: source(3), mode: MidiMode::Relative64 },
        ];
        let mut preferences = Preferences::default();
        preferences.set_midi_bindings(all.clone());
        assert_eq!(preferences.midi.len(), 1, "only the 0.37.0 target in midi");
        assert_eq!(preferences.midi_console.len(), 2);
        assert_eq!(preferences.midi_bindings(), all, "merged in the same order: old first, then new");
        // A 0.37.0 control read as an encoder must not go where 0.39.0 would read it as a position.
        let mut with_encoder = all.clone();
        with_encoder.push(MidiBinding { control: MidiControl::Pan { track: 1 }, source: source(4), mode: MidiMode::Relative });
        preferences.set_midi_bindings(with_encoder.clone());
        assert_eq!(preferences.midi.len(), 1);
        assert!(preferences.midi_console.iter().any(|b| b.control == MidiControl::Pan { track: 1 }));
        let mut merged = preferences.midi_bindings();
        let mut expected = with_encoder;
        merged.sort_by_key(|b| b.source.number);
        expected.sort_by_key(|b| b.source.number);
        assert_eq!(merged, expected, "nothing lost");
        preferences.set_midi_bindings(all.clone());
        let json = serde_json::to_string(&preferences).unwrap_or_default();
        let back: Preferences = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back.midi_bindings(), all);
        // An entry this version does not know keeps the rest of the settings.
        let text = r#"{"output_device":"Scarlett","recent":["/p/a.daw388"],
            "midi":[{"control":{"kind":"fader","track":1},"source":{"port":"X","channel":1,"kind":"cc","number":7}}],
            "midi_console":[{"control":{"kind":"warp_drive"},"source":{"port":"X","channel":1,"kind":"cc","number":8}},
                            {"control":{"kind":"mono"},"source":{"port":"X","channel":1,"kind":"cc","number":9}}]}"#;
        let read: Preferences = serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read.output_device.as_deref(), Some("Scarlett"));
        assert_eq!(read.recent.len(), 1);
        assert_eq!(read.midi.len(), 1);
        assert_eq!(read.midi_console.len(), 1, "warp_drive skipped, mono kept");
    }

    /// The preferences as 0.39.0 declares them (only the fields that matter here), to prove it
    /// reads a file this version writes.
    #[derive(Deserialize)]
    struct Preferences039 {
        #[serde(default)]
        output_device: Option<String>,
        #[serde(default)]
        midi: Vec<Binding039>,
    }
    #[derive(Deserialize)]
    struct Binding039 {
        #[allow(dead_code)]
        control: Control039,
    }
    #[derive(Deserialize)]
    #[serde(tag = "kind", content = "track", rename_all = "snake_case")]
    #[allow(dead_code)]
    enum Control039 {
        Fader(usize),
        Pan(usize),
        Mute(usize),
        Solo(usize),
        Master,
        Pitch,
        Play,
        Stop,
        Rec,
        Rtz,
    }

    #[test]
    fn version_0_39_reads_what_this_version_writes() {
        let source = MidiSource { port: "BCF2000".into(), channel: 1, kind: MidiKind::Cc, number: 1 };
        let mut preferences = Preferences { output_device: Some("Scarlett".into()), ..Preferences::default() };
        preferences.set_midi_bindings(vec![
            MidiBinding { control: MidiControl::Fader { track: 4 }, source: source.clone(), mode: MidiMode::Relative },
            MidiBinding { control: MidiControl::Master, source: source.clone(), mode: MidiMode::Absolute },
            MidiBinding { control: MidiControl::Aux { track: 0 }, source, mode: MidiMode::Absolute },
        ]);
        let json = serde_json::to_string_pretty(&preferences).unwrap_or_default();
        let old: Preferences039 = serde_json::from_str(&json).unwrap_or_else(|e| panic!("0.39.0 fails: {e}\n{json}"));
        assert_eq!(old.output_device.as_deref(), Some("Scarlett"));
        assert_eq!(old.midi.len(), 1, "the relative fader is kept from 0.39.0, which would read it as absolute");
    }

    #[test]
    fn midi_fields_that_are_not_lists_keep_the_other_settings() {
        let text = r#"{"output_device":"Scarlett","recent":["/p/a.daw388"],"midi":null,"midi_console":5}"#;
        let read: Preferences = serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read.output_device.as_deref(), Some("Scarlett"));
        assert_eq!(read.recent.len(), 1);
        assert!(read.midi.is_empty() && read.midi_console.is_empty());
    }

    #[test]
    fn stereo_imports_link_unless_switched_off() {
        let old: Preferences = serde_json::from_str("{}").unwrap_or_else(|e| panic!("{e}"));
        assert!(old.link_stereo_imports);
        assert!(Preferences::default().link_stereo_imports);
    }

    #[test]
    fn round_trip_and_defaults() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let path = dir.path().join("DAW 388").join("settings.json");
        assert_eq!(load(&path), Preferences::default(), "no file yet");
        let preferences = Preferences {
            output_device: Some("Scarlett 2i2".into()),
            sample_rate: Some(48_000),
            buffer_frames: Some(128),
            input_device: Some("Scarlett 2i2".into()),
            software_monitoring: false,
            latency_offset_ms: 1.5,
            aux_output: Some(3),
            eff_output: Some(4),
            recent: vec!["/music/Song.daw388".into()],
            compact_console: Some(true),
            check_updates: false,
            tooltips: false,
            update_checked_at: Some(1_790_000_000),
            latest_version: Some("0.31.0".into()),
            link_stereo_imports: false,
            midi: vec![MidiBinding {
                control: MidiControl::Master,
                source: MidiSource { port: "MK-225C".into(), channel: 1, kind: MidiKind::Cc, number: 7 },
                mode: MidiMode::Absolute,
            }],
            midi_console: Vec::new(),
            crash_seen: Some("crash-2026-11-26-143012.txt".into()),
        };
        save(&path, &preferences).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(load(&path), preferences);
        fs::write(&path, "{ kapot").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(load(&path), Preferences::default(), "a damaged file gives the defaults");
        // A file from before the input settings existed keeps monitoring on.
        fs::write(&path, r#"{"output_device":"X"}"#).unwrap_or_else(|e| panic!("{e}"));
        assert!(load(&path).software_monitoring);
        assert_eq!((load(&path).aux_output, load(&path).eff_output), (None, None), "no AUX or EFF output yet");
        assert_eq!(load(&path).compact_console, None, "the screen chooses the console");
        assert!(load(&path).check_updates, "checking for updates is on unless switched off");
        assert_eq!(load(&path).crash_seen, None, "no crash report asked about yet");
    }

    #[test]
    fn recent_projects_are_newest_first_once_and_at_most_eight() {
        let mut preferences = Preferences::default();
        for n in 0..10 {
            preferences.remember(Path::new(&format!("/p/{n}.daw388")));
        }
        preferences.remember(Path::new("/p/5.daw388"));
        assert_eq!(preferences.recent.len(), RECENT);
        assert_eq!(preferences.recent[0], Path::new("/p/5.daw388"));
        assert_eq!(preferences.recent[1], Path::new("/p/9.daw388"));
        assert_eq!(preferences.recent.iter().filter(|p| p.ends_with("5.daw388")).count(), 1);
    }
}
