//! What MIDI learn can bind: every knob and two-state key of the console and the tape deck.
//! A knob has a range and a scale; a key has a state that the mouse and MIDI toggle the same
//! way (`toggle_key`).

use crate::midi::{Control, EqBand};
use crate::{
    BandEntry, DawApp, ECHO_FEEDBACK, ECHO_TIME_MS, EQ_GAIN_DB, EQ_RANGES, EqEntry, MAX_DB, MIN_DB, MONITOR_MAX_DB, PITCH_PERCENT,
    PLATE_DECAY_S, PLATE_PREDELAY_MS, TONE, TRACKS, fader_db, fader_position, fraction_freq, freq_fraction, trim_range,
};
use daw388_engine::Command;
use daw388_project::{ChannelSource, EchoSyncEntry, MonSwitch, Routing};

/// How a knob's travel maps to its value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Scale {
    /// Even steps (dB knobs, the effect knobs).
    Linear,
    /// Frequencies: as the EQ ring.
    Log,
    /// The fader curve (`min` and `max` unused).
    Fader,
    /// PAN and PITCH: CC 64 is exactly the middle.
    Centred,
}

/// A knob or fader as MIDI sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Knob {
    pub min: f32,
    pub max: f32,
    pub scale: Scale,
}

impl Knob {
    pub const FADER: Knob = Knob { min: 0.0, max: 0.0, scale: Scale::Fader };

    pub fn linear(range: std::ops::RangeInclusive<f32>) -> Knob {
        Knob { min: *range.start(), max: *range.end(), scale: Scale::Linear }
    }

    /// The value on the 0 to 127 scale of a CC (not rounded).
    pub fn to_cc(self, value: f32) -> f32 {
        let fraction = match self.scale {
            Scale::Linear => (value - self.min) / (self.max - self.min),
            Scale::Log => freq_fraction(value.clamp(self.min, self.max), &(self.min..=self.max)),
            Scale::Fader => fader_position(value),
            Scale::Centred => {
                let middle = (self.min + self.max) / 2.0;
                return ((value.clamp(self.min, self.max) - middle) / (self.max - middle) * 63.5 + 63.5).clamp(0.0, 127.0);
            }
        };
        (fraction * 127.0).clamp(0.0, 127.0)
    }

    /// The value a CC sets: the inverse of [`Knob::to_cc`], with 64 exactly the middle of a
    /// centred knob.
    #[allow(clippy::wrong_self_convention)] // a CC to a value, like `to_cc`: both take the knob
    pub fn from_cc(self, cc: u8) -> f32 {
        let fraction = f32::from(cc.min(127)) / 127.0;
        match self.scale {
            Scale::Linear => self.min + fraction * (self.max - self.min),
            Scale::Log => fraction_freq(fraction, &(self.min..=self.max)),
            Scale::Fader => fader_db(fraction),
            Scale::Centred => {
                let middle = (self.min + self.max) / 2.0;
                match cc {
                    64 => middle,
                    0 => self.min,
                    127.. => self.max,
                    _ => (middle + (f32::from(cc) - 63.5) / 63.5 * (self.max - middle)).clamp(self.min, self.max),
                }
            }
        }
    }

    /// `steps` steps of an endless encoder from `value`: one step is one step on the CC scale.
    /// Rounded, not truncated: 63.9999 truncated plus one would stay where it was.
    pub fn step(self, value: f32, steps: i32) -> f32 {
        let cc = (self.to_cc(value).round() as i32 + steps).clamp(0, 127) as u8;
        self.from_cc(cc)
    }
}

fn band_name(band: EqBand) -> &'static str {
    crate::EQ_NAMES[band.index()]
}

/// What a control is called in the menus and in Settings.
pub fn label(control: Control) -> String {
    use Control as C;
    // One more, without overflow for a number from a damaged settings file.
    let n = |i: usize| i.saturating_add(1);
    match control {
        C::Fader { track } => format!("Fader {}", n(track)),
        C::Pan { track } => format!("PAN {}", n(track)),
        C::Mute { track } => format!("MUTE {}", n(track)),
        C::Solo { track } => format!("SOLO {}", n(track)),
        C::Master => "STEREO MASTER".into(),
        C::Pitch => "PITCH".into(),
        C::Play => "PLAY".into(),
        C::Stop => "STOP".into(),
        C::Rec => "REC".into(),
        C::Rtz => "RTZ".into(),
        C::Trim { track } => format!("TRIM {}", n(track)),
        C::EqGain { track, band } => format!("EQ {} GAIN {}", band_name(band), n(track)),
        C::EqFreq { track, band } => format!("EQ {} FREQ {}", band_name(band), n(track)),
        C::Aux { track } => format!("AUX {}", n(track)),
        C::Eff { track } => format!("EFF {}", n(track)),
        C::MonitorGain { track } => format!("MONITOR GAIN {}", n(track)),
        C::MonitorPan { track } => format!("MONITOR PAN {}", n(track)),
        C::Pre { track } => format!("PRE {}", n(track)),
        C::Arm { track } => format!("REC {}", n(track)),
        C::MonitorMute { track } => format!("MONITOR M {}", n(track)),
        C::Assign { track, bus } => format!("ASSIGN {}-{} {}", n(bus.saturating_mul(2)), n(n(bus.saturating_mul(2))), n(track)),
        C::Lr { track } => format!("L-R {}", n(track)),
        C::Direct { track } => format!("DIRECT {}", n(track)),
        C::Auto { track } => format!("AUTO {}", n(track)),
        C::Odd => "PGM MASTER ODD".into(),
        C::Even => "PGM MASTER EVEN".into(),
        C::AuxMaster => "AUX MASTER".into(),
        C::EffMaster => "EFF MASTER".into(),
        C::Phones => "MONITOR/PHONES".into(),
        C::RtnGain { rtn } => format!("RTN {} GAIN", n(rtn)),
        C::RtnPan { rtn } => format!("RTN {} PAN", n(rtn)),
        C::PlateDecay => "PLATE DECAY".into(),
        C::PlatePredelay => "PLATE PRE-DELAY".into(),
        C::PlateTone => "PLATE TONE".into(),
        C::EchoTime => "ECHO TIME".into(),
        C::EchoFeedback => "ECHO FEEDBACK".into(),
        C::EchoTone => "ECHO TONE".into(),
        C::MonPgm => "MON PGM".into(),
        C::Mono => "MONO".into(),
        C::MeterPost => "METER POST".into(),
        C::Link { pair } => format!("LINK {}-{}", n(pair.saturating_mul(2)), n(n(pair.saturating_mul(2)))),
        C::Punch => "PUNCH".into(),
        C::MixRec => "MIX REC".into(),
        C::Clean => "CLEAN".into(),
        C::Vari => "VARI".into(),
        C::Insert => "INSERT".into(),
        C::Repeat => "REPEAT".into(),
        C::Click => "CLICK".into(),
        C::Rew => "REW".into(),
        C::FFwd => "F FWD".into(),
        C::Reset => "RESET".into(),
        C::Cue => "CUE".into(),
        C::Stc => "STC".into(),
        C::Tap => "TAP".into(),
    }
}

fn band(eq: &EqEntry, band: EqBand) -> &BandEntry {
    match band {
        EqBand::Low => &eq.low,
        EqBand::Mid => &eq.mid,
        EqBand::High => &eq.high,
    }
}

fn band_mut(eq: &mut EqEntry, band: EqBand) -> &mut BandEntry {
    match band {
        EqBand::Low => &mut eq.low,
        EqBand::Mid => &mut eq.mid,
        EqBand::High => &mut eq.high,
    }
}

/// Where a knob's change must go.
enum Dest {
    Channel(usize),
    Monitor(usize),
    Mixer,
    Master,
    Pitch,
}

impl DawApp {
    /// The knob a control is, or `None` for a key or a track out of range.
    pub(crate) fn knob_of(&self, control: Control) -> Option<Knob> {
        use Control as C;
        let centred = |min: f32, max: f32| Knob { min, max, scale: Scale::Centred };
        let track_ok = |t: usize| t < TRACKS;
        Some(match control {
            C::Fader { track }
            | C::Pan { track }
            | C::Trim { track }
            | C::EqGain { track, .. }
            | C::EqFreq { track, .. }
            | C::Aux { track }
            | C::Eff { track }
            | C::MonitorGain { track }
            | C::MonitorPan { track }
                if !track_ok(track) =>
            {
                return None;
            }
            C::RtnGain { rtn } | C::RtnPan { rtn } if rtn > 1 => return None,
            C::Fader { .. } | C::Master | C::Odd | C::Even => Knob::FADER,
            C::Pan { .. } | C::MonitorPan { .. } | C::RtnPan { .. } => centred(-1.0, 1.0),
            C::Pitch => centred(-PITCH_PERCENT, PITCH_PERCENT),
            C::Trim { track } => Knob::linear(trim_range(self.tracks[track].channel.source)),
            C::EqGain { .. } => Knob::linear(-EQ_GAIN_DB..=EQ_GAIN_DB),
            C::EqFreq { band, .. } => {
                let range = &EQ_RANGES[band.index()];
                Knob { min: *range.start(), max: *range.end(), scale: Scale::Log }
            }
            C::Aux { .. } | C::Eff { .. } | C::AuxMaster | C::EffMaster | C::Phones | C::RtnGain { .. } => Knob::linear(MIN_DB..=MAX_DB),
            C::MonitorGain { .. } => Knob::linear(MIN_DB..=MONITOR_MAX_DB),
            C::PlateDecay => Knob::linear(PLATE_DECAY_S),
            C::PlatePredelay => Knob::linear(PLATE_PREDELAY_MS),
            C::PlateTone | C::EchoTone => Knob::linear(TONE),
            C::EchoTime => Knob::linear(ECHO_TIME_MS),
            C::EchoFeedback => Knob::linear(ECHO_FEEDBACK),
            _ => return None,
        })
    }

    /// A knob's value now (0 for anything else). The control must be one `knob_of` accepts.
    pub(crate) fn knob_value(&self, control: Control) -> f32 {
        use Control as C;
        let fx = &self.mixer.effects;
        match control {
            C::Fader { track } => self.tracks[track].fader_db,
            C::Pan { track } => self.tracks[track].pan,
            C::Master => self.master_db,
            C::Pitch => self.pitch_percent,
            C::Trim { track } => self.tracks[track].channel.trim_db,
            C::EqGain { track, band: b } => band(&self.tracks[track].channel.eq, b).gain_db,
            C::EqFreq { track, band: b } => band(&self.tracks[track].channel.eq, b).freq_hz,
            C::Aux { track } => self.tracks[track].channel.aux_db,
            C::Eff { track } => self.tracks[track].channel.eff_db,
            C::MonitorGain { track } => self.tracks[track].monitor.gain_db,
            C::MonitorPan { track } => self.tracks[track].monitor.pan,
            C::Odd => self.mixer.odd_db,
            C::Even => self.mixer.even_db,
            C::AuxMaster => self.mixer.aux_master_db,
            C::EffMaster => self.mixer.eff_master_db,
            C::Phones => self.mixer.phones_db,
            C::RtnGain { rtn } => fx.rtn[rtn].gain_db,
            C::RtnPan { rtn } => fx.rtn[rtn].pan,
            C::PlateDecay => fx.plate.decay_s,
            C::PlatePredelay => fx.plate.predelay_ms,
            C::PlateTone => fx.plate.tone,
            C::EchoTime => fx.echo.time_ms,
            C::EchoFeedback => fx.echo.feedback,
            C::EchoTone => fx.echo.tone,
            _ => 0.0,
        }
    }

    /// Set a knob as the mouse does (only for a control `knob_of` accepts): the field, the engine, and the project is changed.
    pub(crate) fn set_knob_value(&mut self, control: Control, value: f32) {
        use Control as C;
        let dest = match control {
            C::Fader { track } => {
                self.tracks[track].fader_db = value;
                Dest::Channel(track)
            }
            C::Pan { track } => {
                self.tracks[track].pan = value;
                Dest::Channel(track)
            }
            C::Master => {
                self.master_db = value;
                Dest::Master
            }
            C::Pitch => {
                self.pitch_percent = value;
                Dest::Pitch
            }
            C::Trim { track } => {
                self.tracks[track].channel.trim_db = value;
                Dest::Channel(track)
            }
            C::EqGain { track, band: b } => {
                band_mut(&mut self.tracks[track].channel.eq, b).gain_db = value;
                Dest::Channel(track)
            }
            C::EqFreq { track, band: b } => {
                band_mut(&mut self.tracks[track].channel.eq, b).freq_hz = value;
                Dest::Channel(track)
            }
            C::Aux { track } => {
                self.tracks[track].channel.aux_db = value;
                Dest::Channel(track)
            }
            C::Eff { track } => {
                self.tracks[track].channel.eff_db = value;
                Dest::Channel(track)
            }
            C::MonitorGain { track } => {
                self.tracks[track].monitor.gain_db = value;
                Dest::Monitor(track)
            }
            C::MonitorPan { track } => {
                self.tracks[track].monitor.pan = value;
                Dest::Monitor(track)
            }
            C::Odd => {
                self.mixer.odd_db = value;
                Dest::Mixer
            }
            C::Even => {
                self.mixer.even_db = value;
                Dest::Mixer
            }
            C::AuxMaster => {
                self.mixer.aux_master_db = value;
                Dest::Mixer
            }
            C::EffMaster => {
                self.mixer.eff_master_db = value;
                Dest::Mixer
            }
            C::Phones => {
                self.mixer.phones_db = value;
                Dest::Mixer
            }
            C::RtnGain { rtn } => {
                self.mixer.effects.rtn[rtn].gain_db = value;
                Dest::Mixer
            }
            C::RtnPan { rtn } => {
                self.mixer.effects.rtn[rtn].pan = value;
                Dest::Mixer
            }
            C::PlateDecay => {
                self.mixer.effects.plate.decay_s = value;
                Dest::Mixer
            }
            C::PlatePredelay => {
                self.mixer.effects.plate.predelay_ms = value;
                Dest::Mixer
            }
            C::PlateTone => {
                self.mixer.effects.plate.tone = value;
                Dest::Mixer
            }
            C::EchoTime => {
                self.mixer.effects.echo.time_ms = value;
                Dest::Mixer
            }
            C::EchoFeedback => {
                self.mixer.effects.echo.feedback = value;
                Dest::Mixer
            }
            C::EchoTone => {
                self.mixer.effects.echo.tone = value;
                Dest::Mixer
            }
            _ => return,
        };
        match dest {
            Dest::Channel(t) => self.send_channel(t),
            Dest::Monitor(t) => self.send_monitor(t),
            Dest::Mixer => self.send_mixer(),
            Dest::Master => self.engine_send(Command::SetMaster(crate::db_to_gain(value))),
            Dest::Pitch => self.send_pitch(),
        }
        self.mark_dirty();
    }

    /// Whether the engine is recording now (the speed is fixed meanwhile).
    pub(crate) fn engine_recording(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.rec_mode() != daw388_engine::RecMode::Off)
    }

    /// Whether the knob may move now, as on screen.
    pub(crate) fn knob_enabled(&self, control: Control) -> bool {
        use Control as C;
        let classic = self.mixer.mode == Routing::Classic;
        match control {
            // As the knob: only in VARI, and the speed is fixed while recording.
            C::Pitch => self.vari && !self.engine_recording(),
            // The MONITOR section and the PGM masters belong to the 388 routing.
            C::MonitorGain { .. } | C::MonitorPan { .. } | C::Odd | C::Even => classic,
            // A synced echo takes its time from the tempo.
            C::EchoTime => self.mixer.effects.echo.sync == EchoSyncEntry::Off,
            _ => true,
        }
    }

    /// A two-state key's state, or `None` for a one-shot key or a knob.
    pub(crate) fn key_state(&self, control: Control) -> Option<bool> {
        use Control as C;
        let t = |track: usize| self.tracks.get(track);
        Some(match control {
            C::Mute { track } => t(track)?.mute,
            C::Solo { track } => t(track)?.solo,
            C::Pre { track } => t(track)?.channel.aux_pre,
            C::Arm { track } => t(track)?.armed,
            C::MonitorMute { track } => t(track)?.monitor.mute,
            C::Assign { track, bus } => *t(track)?.channel.assign.get(bus)?,
            C::Lr { track } => t(track)?.channel.lr,
            C::Direct { track } => t(track)?.channel.direct,
            C::Auto { track } => t(track)?.channel.auto,
            C::MonPgm => self.mixer.mon == MonSwitch::Pgm,
            C::Mono => self.mixer.mono,
            C::MeterPost => self.meter_post,
            C::Link { pair } => *self.mixer.links.get(pair)?,
            C::Punch => self.auto_punch,
            C::MixRec => self.mix_rec,
            C::Clean => self.deck.keep_clean,
            C::Vari => self.vari,
            C::Insert => self.insert,
            C::Repeat => self.repeat,
            C::Click => self.metronome.click,
            _ => return None,
        })
    }

    /// Whether a key may be used now, as on screen. Hidden by the compact console still works
    /// (it keeps working unseen); what belongs to the other routing does not.
    pub(crate) fn key_enabled(&self, control: Control) -> bool {
        use Control as C;
        let classic = self.mixer.mode == Routing::Classic;
        match control {
            C::Assign { .. } | C::Lr { .. } | C::Direct { .. } | C::Auto { .. } | C::MonitorMute { .. } | C::MonPgm => classic,
            C::MeterPost => !classic,
            C::Vari => !self.engine_recording(),
            C::Clean => !self.mix_taking(),
            _ => true,
        }
    }

    /// Toggle a two-state key: a click and MIDI both come here.
    pub(crate) fn toggle_key(&mut self, control: Control) {
        use Control as C;
        match control {
            C::Mute { track } if track < TRACKS => {
                self.tracks[track].mute = !self.tracks[track].mute;
                self.send_channel(track);
                self.mark_dirty();
            }
            C::Solo { track } if track < TRACKS => {
                let on = !self.tracks[track].solo;
                self.tracks[track].solo = on;
                self.link_touched = Some(track);
                // Solo is not stored in the project: it does not make it dirty.
                self.engine_send(Command::SetSolo(track, on));
            }
            C::Arm { track } if track < TRACKS => self.toggle_arm(track),
            C::Pre { track } | C::Assign { track, .. } | C::Lr { track } | C::Direct { track } | C::Auto { track } if track < TRACKS => {
                let channel = &mut self.tracks[track].channel;
                match control {
                    C::Pre { .. } => channel.aux_pre = !channel.aux_pre,
                    C::Assign { bus, .. } if bus < 4 => channel.assign[bus] = !channel.assign[bus],
                    C::Lr { .. } => channel.lr = !channel.lr,
                    C::Direct { .. } => channel.direct = !channel.direct,
                    C::Auto { .. } => {
                        channel.auto = !channel.auto;
                        if channel.auto && channel.source == ChannelSource::Rmx {
                            channel.source = ChannelSource::Line;
                        }
                    }
                    _ => return,
                }
                self.send_channel(track);
                self.mark_dirty();
            }
            C::MonitorMute { track } if track < TRACKS => {
                self.tracks[track].monitor.mute = !self.tracks[track].monitor.mute;
                self.send_monitor(track);
                self.mark_dirty();
            }
            C::MonPgm => {
                self.mixer.mon = if self.mixer.mon == MonSwitch::Pgm { MonSwitch::Cue } else { MonSwitch::Pgm };
                self.send_mixer();
                self.mark_dirty();
            }
            C::Mono => {
                self.mixer.mono = !self.mixer.mono;
                self.send_mixer();
                self.mark_dirty();
            }
            C::MeterPost => {
                self.meter_post = !self.meter_post;
                self.mark_dirty();
            }
            C::Link { pair } if pair < 4 => self.set_link(pair, !self.mixer.links[pair]),
            C::Punch => self.set_auto_punch(!self.auto_punch),
            C::MixRec => self.set_mix_rec(!self.mix_rec),
            C::Clean => self.set_keep_clean(!self.deck.keep_clean),
            C::Vari => {
                self.vari = !self.vari;
                self.send_pitch();
            }
            C::Insert => self.set_insert(!self.insert),
            C::Repeat => self.set_repeat(!self.repeat),
            C::Click => {
                let mut metronome = self.metronome;
                metronome.click = !metronome.click;
                self.set_metronome(metronome);
            }
            _ => {}
        }
    }

    /// A one-shot transport key.
    pub(crate) fn transport_key(&mut self, control: Control) {
        use Control as C;
        match control {
            C::Play => self.play(),
            C::Stop => self.stop(),
            C::Rec => self.record(),
            C::Rtz => self.rtz(),
            C::Rew => self.rewind(),
            C::FFwd => self.fast_forward(),
            C::Reset => self.reset_zero(),
            C::Cue => self.mark_cue(),
            C::Stc => self.search_to_cue(),
            C::Tap => {
                if let Some(bpm) = self.tap() {
                    let mut metronome = self.metronome;
                    metronome.bpm = bpm;
                    self.set_metronome(metronome);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scale_maps_the_ends_and_comes_back() {
        let linear = Knob { min: -10.0, max: 20.0, scale: Scale::Linear };
        assert_eq!((linear.from_cc(0), linear.from_cc(127)), (-10.0, 20.0));
        let log = Knob { min: 500.0, max: 5000.0, scale: Scale::Log };
        assert!((log.from_cc(0) - 500.0).abs() < 0.01 && (log.from_cc(127) - 5000.0).abs() < 0.1);
        let mid = log.from_cc(64);
        assert!(mid > 1500.0 && mid < 1700.0, "logarithmic: about 1590 Hz in the middle, {mid}");
        let centred = Knob { min: -1.0, max: 1.0, scale: Scale::Centred };
        assert_eq!((centred.from_cc(0), centred.from_cc(64), centred.from_cc(127)), (-1.0, 0.0, 1.0));
        assert_eq!(Knob::FADER.from_cc(127), crate::fader_db(1.0));
        for knob in [linear, log, centred, Knob::FADER] {
            for cc in [0u8, 1, 30, 63, 64, 65, 100, 126, 127] {
                let back = knob.to_cc(knob.from_cc(cc)).round() as i32;
                assert!((back - i32::from(cc)).abs() <= 1, "{knob:?} {cc} -> {back}");
            }
        }
    }

    #[test]
    fn a_step_always_moves() {
        for knob in [
            Knob { min: -10.0, max: 20.0, scale: Scale::Linear },
            Knob { min: 2500.0, max: 15000.0, scale: Scale::Log },
            Knob { min: -1.0, max: 1.0, scale: Scale::Centred },
            Knob::FADER,
        ] {
            for start in [0u8, 1, 40, 64, 100, 126] {
                let value = knob.from_cc(start);
                assert!(knob.step(value, 1) > value, "{knob:?} up from {start}");
            }
            for start in [1u8, 40, 64, 100, 127] {
                let value = knob.from_cc(start);
                assert!(knob.step(value, -1) < value, "{knob:?} down from {start}");
            }
            assert_eq!(knob.step(knob.from_cc(127), 3), knob.from_cc(127), "stays at the top");
            assert_eq!(knob.step(knob.from_cc(0), -3), knob.from_cc(0), "stays at the bottom");
        }
        let pan = Knob { min: -1.0, max: 1.0, scale: Scale::Centred };
        assert!(pan.step(0.0, 1) > 0.0 && pan.step(0.0, -1) < 0.0, "out of the exact middle both ways");
    }

    #[test]
    fn labels() {
        assert_eq!(label(Control::Fader { track: 2 }), "Fader 3");
        assert_eq!(label(Control::EqGain { track: 2, band: EqBand::High }), "EQ HIGH GAIN 3");
        assert_eq!(label(Control::EqFreq { track: 0, band: EqBand::Low }), "EQ LOW FREQ 1");
        assert_eq!(label(Control::Assign { track: 0, bus: 1 }), "ASSIGN 3-4 1");
        assert_eq!(label(Control::RtnGain { rtn: 1 }), "RTN 2 GAIN");
        assert_eq!(label(Control::Link { pair: 3 }), "LINK 7-8");
        assert_eq!(label(Control::FFwd), "F FWD");
    }
}
