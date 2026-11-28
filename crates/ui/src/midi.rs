//! MIDI learn: a controller's faders, knobs and keys move the faders, PAN, MUTE and SOLO of each
//! track, the STEREO MASTER and PLAY, STOP, REC and RTZ. Pickup keeps a fader from jumping, and
//! feedback sends every change back, so motor faders and lamps follow the screen.

use crate::{DawApp, TRACKS, palette};
pub use daw388_project::preferences::{EqBand, MidiBinding as Binding, MidiControl as Control, MidiKind, MidiMode, MidiSource as Source};
use std::collections::{HashMap, HashSet};

/// A CC of 0 this soon after a press is that key's release (a momentary key); later, it is a
/// press of a key that toggles itself (as on a BCF2000) and means off.
const RELEASE_WITHIN: f64 = 0.35;

/// A MIDI message as the platform hands it over: the input it came from and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiMessage {
    pub port: String,
    pub bytes: Vec<u8>,
}

/// A control change or note with its value (0 for a note-off), or `None` for anything else.
pub fn parse(message: &MidiMessage) -> Option<(Source, u8)> {
    let [status, number, value, ..] = message.bytes[..] else { return None };
    let channel = (status & 0x0F) + 1;
    let (kind, value) = match status & 0xF0 {
        0xB0 => (MidiKind::Cc, value),
        0x90 => (MidiKind::Note, value),
        0x80 => (MidiKind::Note, 0),
        _ => return None,
    };
    if number > 127 || value > 127 {
        return None;
    }
    Some((Source { port: message.port.clone(), channel, kind, number }, value))
}

pub use crate::midi_targets::label;

/// Whether a stored binding points at a MIDI source and a control that exist.
fn valid_binding(binding: &Binding) -> bool {
    use Control as C;
    let source = &binding.source;
    if source.number > 127 || !(1..=16).contains(&source.channel) {
        return false;
    }
    match binding.control {
        C::Fader { track }
        | C::Pan { track }
        | C::Mute { track }
        | C::Solo { track }
        | C::Trim { track }
        | C::EqGain { track, .. }
        | C::EqFreq { track, .. }
        | C::Aux { track }
        | C::Eff { track }
        | C::MonitorGain { track }
        | C::MonitorPan { track }
        | C::Pre { track }
        | C::Arm { track }
        | C::MonitorMute { track }
        | C::Lr { track }
        | C::Direct { track }
        | C::Auto { track } => track < TRACKS,
        C::Assign { track, bus } => track < TRACKS && bus < 4,
        C::Link { pair } => pair < 4,
        C::RtnGain { rtn } | C::RtnPan { rtn } => rtn < 2,
        _ => true,
    }
}

/// "BCF2000, ch 1, CC 83" or "MK-225C, ch 10, note 36".
pub fn describe(source: &Source) -> String {
    let kind = match source.kind {
        MidiKind::Cc => "CC",
        MidiKind::Note => "note",
    };
    format!("{}, ch {}, {kind} {}", source.port, source.channel, source.number)
}

/// The steps an endless encoder's CC means (0 in absolute mode).
pub fn relative_steps(mode: MidiMode, value: u8) -> i32 {
    let v = i32::from(value.min(127));
    match mode {
        MidiMode::Absolute => 0,
        MidiMode::Relative => match v {
            1..=63 => v,
            65..=127 => v - 128,
            _ => 0,
        },
        MidiMode::Relative64 => v - 64,
    }
}

/// Pickup for one binding: a controller that stands elsewhere than the screen does nothing until
/// it reaches the screen's value (within two steps, or by passing it).
#[derive(Debug, Clone, Copy, Default)]
pub struct Pickup {
    picked: bool,
    last: Option<u8>,
}

impl Pickup {
    /// Whether `incoming` may move a control that stands at `screen` (both on the CC scale).
    pub fn admit(&mut self, incoming: u8, screen: f32) -> bool {
        let value = f32::from(incoming);
        let crossed = self.last.is_some_and(|last| {
            let last = f32::from(last);
            (last - screen) * (value - screen) <= 0.0
        });
        self.last = Some(incoming);
        if self.picked || (value - screen).abs() <= 2.0 || crossed {
            self.picked = true;
        }
        self.picked
    }

    /// The screen moved on its own: wait for the controller again.
    pub fn drop_it(&mut self) {
        self.picked = false;
        self.last = None;
    }
}

/// How long learning a knob listens before it binds, in seconds.
const LEARN_WAIT: f64 = 0.4;

/// A knob being learnt: its first CC came, the rest of that source's CCs are gathered.
#[derive(Debug, Clone)]
struct Waiting {
    control: Control,
    source: Source,
    since: f64,
    values: Vec<u8>,
}

/// The widest spread (highest minus lowest) of the step values an encoder sends while learning.
const ENCODER_SPAN: u8 = 4;

/// The spread of `values`, 0 when there are none.
fn span(values: &[u8]) -> u8 {
    match (values.iter().min(), values.iter().max()) {
        (Some(low), Some(high)) => high - low,
        _ => 0,
    }
}

/// The knob type from the CC values that came while learning, checked in this order:
/// 1. a value twice in a row, all in 1 to 15 or 113 to 127, and the values on each of those two
///    sides within 4 of each other: two's complement;
/// 2. a value twice in a row, all in 49 to 79 and within 4 of each other: around 64;
/// 3. else a position.
///
/// An encoder sends (nearly) the same step again and again, so its values stay close together.
/// A position knob that is turned walks through neighbouring values, so its spread grows, even
/// when it jitters and sends a value twice. A knob pressed against its end stop (127 127 127)
/// still looks like an encoder: fix that with Knob Type.
pub fn guess_mode(values: &[u8]) -> MidiMode {
    let repeats = values.windows(2).any(|w| w[0] == w[1]);
    if !repeats {
        return MidiMode::Absolute;
    }
    if values.iter().all(|v| (1..=15).contains(v) || (113..=127).contains(v)) {
        let (up, down): (Vec<u8>, Vec<u8>) = values.iter().partition(|v| **v <= 15);
        if span(&up) <= ENCODER_SPAN && span(&down) <= ENCODER_SPAN {
            return MidiMode::Relative;
        }
    } else if values.iter().all(|v| (49..=79).contains(v)) && span(values) <= ENCODER_SPAN {
        return MidiMode::Relative64;
    }
    MidiMode::Absolute
}

/// ", relative" after a binding of an endless encoder (Settings and the status line).
pub fn mode_note(mode: MidiMode) -> &'static str {
    match mode {
        MidiMode::Absolute => "",
        MidiMode::Relative => ", relative",
        MidiMode::Relative64 => ", relative (64)",
    }
}

/// The bindings, what is being learnt, pickup and what feedback sent last.
#[derive(Debug, Default)]
pub struct Midi {
    pub bindings: Vec<Binding>,
    pub learning: Option<Control>,
    waiting: Option<Waiting>,
    pickups: HashMap<Control, Pickup>,
    /// What feedback last sent per control, on the CC scale; missing: not sent yet.
    sent: HashMap<Control, u8>,
    /// When each CC key was last pressed, and the keys found to be momentary (they send 0 when
    /// let go).
    pressed_at: HashMap<Source, f64>,
    momentary: HashSet<Source>,
}

/// What a key's message means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Pressed: toggle MUTE or SOLO, or do the transport key.
    Down,
    /// A toggling key went to off.
    Off,
    /// Let go, or nothing.
    Ignore,
}

impl Midi {
    /// What a message from a key means, `now` seconds into the app's run. A note-on is a press,
    /// a note-off nothing. A CC above 63 is a press; a CC of 0 or so is the release of a
    /// momentary key (it came soon after the press, or the key did that before), or else the
    /// "off" of a key that toggles on the controller itself.
    pub fn press(&mut self, source: &Source, value: u8, now: f64) -> Press {
        if source.kind == MidiKind::Note {
            return if value > 0 { Press::Down } else { Press::Ignore };
        }
        if value > 63 {
            self.pressed_at.insert(source.clone(), now);
            return Press::Down;
        }
        if self.momentary.contains(source) {
            return Press::Ignore;
        }
        if self.pressed_at.get(source).is_some_and(|at| now - at < RELEASE_WITHIN) {
            self.momentary.insert(source.clone());
            return Press::Ignore;
        }
        Press::Off
    }
}

impl Midi {
    /// The bindings from `settings.json`, without the ones that cannot be right (a number or
    /// channel out of range, or a track, bus, pair or return that does not exist).
    pub fn new(bindings: Vec<Binding>) -> Self {
        let bindings = bindings
            .into_iter()
            .filter(|b| {
                let ok = valid_binding(b);
                if !ok {
                    log::warn!("MIDI binding dropped: out of range ({:?})", b);
                }
                ok
            })
            .collect();
        Self { bindings, ..Self::default() }
    }

    /// While learning: a CC or a pressed note becomes the binding of the control being learnt;
    /// the same source bound to something else moves here. Returns the control learnt.
    pub fn learn(&mut self, source: &Source, value: u8) -> Option<Control> {
        let control = self.learning?;
        if source.kind == MidiKind::Note && value == 0 {
            return None;
        }
        self.bind(control, source.clone(), MidiMode::Absolute);
        self.learning = None;
        Some(control)
    }

    /// Whether learning a knob is listening for more CCs.
    pub fn waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// The control being learnt, also while waiting.
    pub fn learning_control(&self) -> Option<Control> {
        self.learning.or(self.waiting.as_ref().map(|w| w.control))
    }

    /// Bind `control` to `source`; the same source bound to something else moves here.
    fn bind(&mut self, control: Control, source: Source, mode: MidiMode) {
        self.bindings.retain(|b| b.source != source && b.control != control);
        self.bindings.push(Binding { control, source, mode });
        self.pickups.remove(&control);
        self.sent.remove(&control);
    }

    pub fn forget(&mut self, control: Control) {
        if self.waiting.as_ref().is_some_and(|w| w.control == control) {
            self.waiting = None;
        }
        if self.learning == Some(control) {
            self.learning = None;
        }
        self.bindings.retain(|b| b.control != control);
        self.pickups.remove(&control);
        self.sent.remove(&control);
    }

    pub fn forget_all(&mut self) {
        self.waiting = None;
        self.learning = None;
        self.bindings.clear();
        self.pickups.clear();
        self.sent.clear();
    }

    pub fn bound(&self, control: Control) -> Option<&Binding> {
        self.bindings.iter().find(|b| b.control == control)
    }

    pub fn binding_of(&self, source: &Source) -> Option<&Binding> {
        self.bindings.iter().find(|b| &b.source == source)
    }

    /// Knob Type: how this control's CC is read. Pickup and feedback start afresh.
    pub fn set_mode(&mut self, control: Control, mode: MidiMode) {
        if let Some(binding) = self.bindings.iter_mut().find(|b| b.control == control) {
            binding.mode = mode;
        }
        self.pickups.remove(&control);
        self.sent.remove(&control);
    }

    /// Send everything again on the next frame (a project opened: motor faders follow).
    pub fn resend(&mut self) {
        self.sent.clear();
    }

    /// The outputs with these names got connected: what was sent to them did not arrive, so
    /// send their controls again. Pickup stays as it is: the controller will stand at the screen.
    pub fn outputs_connected(&mut self, ports: &[String]) {
        let bindings = &self.bindings;
        self.sent.retain(|control, _| !bindings.iter().any(|b| b.control == *control && ports.contains(&b.source.port)));
    }
}

impl DawApp {
    /// What feedback sends for a control, or `None` for a transport key.
    fn feedback_value(&self, control: Control) -> Option<u8> {
        if let Some(knob) = self.knob_of(control) {
            return Some(knob.to_cc(self.knob_value(control)).round().clamp(0.0, 127.0) as u8);
        }
        self.key_state(control).map(|on| if on { 127 } else { 0 })
    }

    /// Take the MIDI that came in, before the views: learn, or move what it is bound to.
    pub(crate) fn poll_midi(&mut self) {
        let messages = self.platform.midi_poll();
        let mut learnt = false;
        for message in messages {
            let Some((source, value)) = parse(&message) else { continue };
            if let Some(waiting) = &mut self.midi.waiting {
                // Only the source being learnt counts; nothing moves meanwhile.
                if waiting.source == source {
                    waiting.values.push(value);
                }
                continue;
            }
            if let Some(control) = self.midi.learning {
                if source.kind == MidiKind::Cc && self.knob_of(control).is_some() {
                    self.midi.learning = None;
                    self.midi.waiting = Some(Waiting { control, source, since: self.now, values: vec![value] });
                    self.status = "Keep turning...".to_string();
                    continue;
                }
                if let Some(control) = self.midi.learn(&source, value) {
                    if source.kind == MidiKind::Cc {
                        // Record the press, so letting go of this key is read as a release.
                        self.midi.press(&source, value, self.now);
                    }
                    self.status = format!("MIDI: {} ← {}", label(control), describe(&source));
                    learnt = true;
                }
                continue;
            }
            if let Some((control, mode)) = self.midi.binding_of(&source).map(|b| (b.control, b.mode)) {
                self.apply_midi(control, mode, &source, value);
            }
        }
        if self.midi.waiting.as_ref().is_some_and(|w| self.now - w.since >= LEARN_WAIT)
            && let Some(waiting) = self.midi.waiting.take()
        {
            let mode = guess_mode(&waiting.values);
            self.status = format!("MIDI: {} ← {}{}", label(waiting.control), describe(&waiting.source), mode_note(mode));
            self.midi.bind(waiting.control, waiting.source, mode);
            learnt = true;
        }
        if learnt {
            self.store_midi();
        }
    }

    fn store_midi(&mut self) {
        self.preferences.set_midi_bindings(self.midi.bindings.clone());
        self.store_preferences();
    }

    fn apply_midi(&mut self, control: Control, mode: MidiMode, source: &Source, value: u8) {
        if let Some(knob) = self.knob_of(control) {
            if !self.knob_enabled(control) {
                return;
            }
            if mode == MidiMode::Absolute {
                let screen = knob.to_cc(self.knob_value(control));
                if !self.midi.pickups.entry(control).or_default().admit(value, screen) {
                    return;
                }
                self.set_knob_value(control, knob.from_cc(value));
                // It came from the controller: do not send it back.
                self.midi.sent.insert(control, value);
            } else {
                let steps = relative_steps(mode, value);
                if steps != 0 {
                    let new = knob.step(self.knob_value(control), steps);
                    self.set_knob_value(control, new);
                }
            }
            return;
        }
        let press = self.midi.press(source, value, self.now);
        if press == Press::Ignore || !self.key_enabled(control) {
            return;
        }
        let off = press == Press::Off;
        match self.key_state(control) {
            // A key that toggles on the controller: its "off" only switches off.
            Some(on) => {
                if !(off && !on) {
                    self.toggle_key(control);
                }
            }
            None => self.transport_key(control),
        }
    }

    /// Once a frame after the views: send every bound control that changed, so motor faders and
    /// lamps follow. A change that did not come from the controller makes pickup wait again.
    pub(crate) fn midi_feedback(&mut self) {
        let connected = self.platform.midi_outputs_connected();
        if !connected.is_empty() {
            self.midi.outputs_connected(&connected);
        }
        let bindings = self.midi.bindings.clone();
        for binding in bindings {
            if !binding.mode.is_absolute() {
                continue;
            }
            let Some(value) = self.feedback_value(binding.control) else { continue };
            if self.midi.sent.get(&binding.control) == Some(&value) {
                continue;
            }
            let first = !self.midi.sent.contains_key(&binding.control);
            self.midi.sent.insert(binding.control, value);
            if !first && let Some(pickup) = self.midi.pickups.get_mut(&binding.control) {
                pickup.drop_it();
            }
            let source = &binding.source;
            let channel = source.channel.saturating_sub(1) & 0x0F;
            let status = match source.kind {
                MidiKind::Cc => 0xB0,
                MidiKind::Note => 0x90,
            } | channel;
            self.platform.midi_send(&source.port, &[status, source.number, value]);
        }
    }

    pub(crate) fn midi_target(&mut self, response: &egui::Response, control: Control) {
        self.midi_targets(response, &[control]);
    }

    /// MIDI Learn on a control: replaces any learning or waiting for another one.
    pub(crate) fn start_midi_learn(&mut self, control: Control) {
        self.midi.waiting = None;
        self.midi.learning = Some(control);
        self.status = format!("{}: move a control on your MIDI controller (Esc cancels)", label(control));
    }

    /// Knob Type in the menu of a bound knob.
    pub(crate) fn set_knob_type(&mut self, control: Control, mode: MidiMode) {
        self.midi.set_mode(control, mode);
        self.store_midi();
    }

    /// The MIDI menu of a knob or key (right-click): per control MIDI Learn, and when bound its
    /// source, Forget MIDI and for a knob Knob Type. Blinks while learning, a dot when bound.
    /// The EQ knob passes two controls: its gain and its frequency.
    pub(crate) fn midi_targets(&mut self, response: &egui::Response, controls: &[Control]) {
        let rows: Vec<MenuRow> =
            controls.iter().map(|&c| (c, self.midi.bound(c).map(|b| (describe(&b.source), b.mode)), self.knob_of(c).is_some())).collect();
        let mut learn = None;
        let mut forget = None;
        let mut kind = None;
        response.context_menu(|ui| {
            for (control, bound, knob) in &rows {
                ui.label(egui::RichText::new(label(*control)).strong());
                let text = if rows.len() > 1 { format!("MIDI Learn {}", learn_word(*control)) } else { "MIDI Learn".into() };
                if ui.button(text).clicked() {
                    learn = Some(*control);
                    ui.close();
                }
                if let Some((source, mode)) = bound {
                    ui.label(egui::RichText::new(format!("{source}{}", mode_note(*mode))).small());
                    if *knob {
                        ui.menu_button("Knob Type", |ui| {
                            for (m, name) in [
                                (MidiMode::Absolute, "Absolute"),
                                (MidiMode::Relative, "Relative"),
                                (MidiMode::Relative64, "Relative (64)"),
                            ] {
                                if ui.radio(*mode == m, name).clicked() {
                                    kind = Some((*control, m));
                                    ui.close();
                                }
                            }
                        });
                    }
                    if ui.button("Forget MIDI").clicked() {
                        forget = Some(*control);
                        ui.close();
                    }
                }
            }
        });
        let painter = response.ctx.layer_painter(response.layer_id);
        if rows.iter().any(|(c, ..)| self.midi.learning_control() == Some(*c)) {
            if (self.now * 3.0).fract() < 0.6 {
                painter.rect_stroke(response.rect.expand(2.0), 3.0, egui::Stroke::new(1.5, palette::LED), egui::StrokeKind::Outside);
            }
            response.ctx.request_repaint();
        }
        if rows.iter().any(|(_, bound, _)| bound.is_some()) {
            painter.circle_filled(response.rect.right_top() + egui::vec2(1.0, -1.0), 2.0, palette::LED_GREEN);
        }
        if let Some(control) = learn {
            self.start_midi_learn(control);
        }
        if let Some(control) = forget {
            self.midi.forget(control);
            self.store_midi();
            self.status = format!("{}: MIDI forgotten", label(control));
        }
        if let Some((control, mode)) = kind {
            self.set_knob_type(control, mode);
        }
    }

    /// Esc while learning.
    pub(crate) fn cancel_midi_learn(&mut self) -> bool {
        // Both are taken, so neither call is skipped.
        let learning = self.midi.learning.take().is_some();
        let waiting = self.midi.waiting.take().is_some();
        let was = learning || waiting;
        if was {
            self.status = "MIDI Learn cancelled".into();
        }
        was
    }

    /// Settings, MIDI: the inputs found and the bindings.
    pub(crate) fn midi_settings(&mut self, ui: &mut egui::Ui) {
        use crate::skin::paper::{self, note, plain_button, section_title};
        section_title(ui, "MIDI");
        let inputs = self.platform.midi_inputs();
        if inputs.is_empty() {
            note(ui, "No MIDI inputs found.");
        } else {
            note(ui, &format!("Inputs: {}", inputs.join(", ")));
        }
        note(ui, "Right-click (Ctrl-click) any knob or key on the console and choose MIDI Learn.");
        let mut forget = None;
        let mut all = false;
        for binding in &self.midi.bindings {
            ui.horizontal(|ui| {
                let text = format!("{} ← {}{}", label(binding.control), describe(&binding.source), mode_note(binding.mode));
                ui.label(egui::RichText::new(text).size(11.5).color(paper::INK));
                if plain_button(ui, "Forget").clicked() {
                    forget = Some(binding.control);
                }
            });
        }
        if !self.midi.bindings.is_empty() && plain_button(ui, "Forget all").clicked() {
            all = true;
        }
        if let Some(control) = forget {
            self.midi.forget(control);
            self.store_midi();
        }
        if all {
            self.midi.forget_all();
            self.store_midi();
        }
    }
}

/// One control in a MIDI menu: the control, its source text and knob type when bound, and whether it is a knob.
type MenuRow = (Control, Option<(String, MidiMode)>, bool);

/// The word after "MIDI Learn" when one knob has more than one control.
fn learn_word(control: Control) -> &'static str {
    match control {
        Control::EqGain { .. } => "Gain",
        Control::EqFreq { .. } => "Frequency",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(bytes: &[u8]) -> MidiMessage {
        MidiMessage { port: "BCF2000".into(), bytes: bytes.to_vec() }
    }

    fn cc(number: u8) -> Source {
        Source { port: "BCF2000".into(), channel: 1, kind: MidiKind::Cc, number }
    }

    #[test]
    fn parses_control_changes_and_notes() {
        assert_eq!(parse(&message(&[0xB0, 7, 100])), Some((cc(7), 100)));
        let note = Source { channel: 10, kind: MidiKind::Note, number: 36, ..cc(0) };
        assert_eq!(parse(&message(&[0x99, 36, 127])), Some((note.clone(), 127)));
        assert_eq!(parse(&message(&[0x89, 36, 64])), Some((note.clone(), 0)), "note-off");
        assert_eq!(parse(&message(&[0x99, 36, 0])), Some((note, 0)), "note-on at 0 is a note-off");
        assert_eq!(parse(&message(&[0xF8])), None, "clock");
        assert_eq!(parse(&message(&[0xE0, 0, 64])), None, "pitch bend");
        assert_eq!(parse(&message(&[0xB0, 7])), None, "too short");
    }

    #[test]
    fn labels_and_descriptions() {
        assert_eq!(label(Control::Fader { track: 2 }), "Fader 3");
        assert_eq!(label(Control::Master), "STEREO MASTER");
        assert_eq!(describe(&cc(83)), "BCF2000, ch 1, CC 83");
        let note = Source { port: "MK-225C".into(), channel: 10, kind: MidiKind::Note, number: 36 };
        assert_eq!(describe(&note), "MK-225C, ch 10, note 36");
    }

    #[test]
    fn relative_values_are_steps() {
        assert_eq!((relative_steps(MidiMode::Relative, 1), relative_steps(MidiMode::Relative, 3)), (1, 3));
        assert_eq!((relative_steps(MidiMode::Relative, 127), relative_steps(MidiMode::Relative, 125)), (-1, -3));
        assert_eq!((relative_steps(MidiMode::Relative, 0), relative_steps(MidiMode::Relative, 64)), (0, 0));
        assert_eq!((relative_steps(MidiMode::Relative64, 65), relative_steps(MidiMode::Relative64, 63)), (1, -1));
        assert_eq!(relative_steps(MidiMode::Relative64, 64), 0);
        assert_eq!(relative_steps(MidiMode::Absolute, 10), 0);
    }

    #[test]
    fn pickup_waits_for_the_controller() {
        let mut pickup = Pickup::default();
        assert!(!pickup.admit(10, 100.0), "far away");
        assert!(!pickup.admit(40, 100.0));
        assert!(pickup.admit(110, 100.0), "passing the screen value picks it up");
        assert!(pickup.admit(20, 100.0), "then it follows");
        pickup.drop_it();
        assert!(!pickup.admit(20, 100.0));
        assert!(pickup.admit(99, 100.0), "within two steps");
    }

    #[test]
    fn keys_that_toggle_themselves_and_momentary_keys() {
        let mut midi = Midi::default();
        let (toggling, momentary) = (cc(16), cc(17));
        // A BCF2000 key: 127 on one press, 0 on the next.
        assert_eq!(midi.press(&toggling, 127, 1.0), Press::Down);
        assert_eq!(midi.press(&toggling, 0, 3.0), Press::Off, "a second press, later: off");
        // A momentary key: 127 when pressed, 0 when let go, soon after.
        assert_eq!(midi.press(&momentary, 127, 1.0), Press::Down);
        assert_eq!(midi.press(&momentary, 0, 1.1), Press::Ignore, "let go");
        assert_eq!(midi.press(&momentary, 127, 5.0), Press::Down);
        assert_eq!(midi.press(&momentary, 0, 6.0), Press::Ignore, "held longer: still a release, it is known now");
        let note = Source { kind: MidiKind::Note, ..cc(36) };
        assert_eq!((midi.press(&note, 100, 0.0), midi.press(&note, 0, 9.0)), (Press::Down, Press::Ignore));
    }

    #[test]
    fn bindings_out_of_range_are_dropped_and_labels_do_not_overflow() {
        let bind = |control, source: Source| Binding { control, source, mode: MidiMode::Absolute };
        let good = bind(Control::Fader { track: 0 }, cc(1));
        let midi = Midi::new(vec![
            good.clone(),
            bind(Control::Fader { track: TRACKS }, cc(2)),
            bind(Control::Assign { track: 0, bus: 4 }, cc(3)),
            bind(Control::Link { pair: 4 }, cc(4)),
            bind(Control::RtnGain { rtn: 2 }, cc(5)),
            bind(Control::Mute { track: 0 }, Source { number: 128, ..cc(6) }),
            bind(Control::Solo { track: 0 }, Source { channel: 17, ..cc(7) }),
            bind(Control::Solo { track: 1 }, Source { channel: 0, ..cc(8) }),
            bind(Control::Rtz, cc(9)),
        ]);
        let kept: Vec<_> = midi.bindings.iter().map(|b| b.source.number).collect();
        assert_eq!(kept, vec![1, 9]);
        let _ = label(Control::Assign { track: usize::MAX, bus: usize::MAX });
        let _ = label(Control::Link { pair: usize::MAX });
        let _ = label(Control::RtnPan { rtn: usize::MAX });
    }

    #[test]
    fn forgetting_also_stops_learning() {
        let mut midi = Midi { learning: Some(Control::Play), ..Midi::default() };
        midi.forget(Control::Stop);
        assert_eq!(midi.learning, Some(Control::Play), "another control");
        midi.forget(Control::Play);
        assert!(midi.learning.is_none());
        midi.learning = Some(Control::Play);
        midi.forget_all();
        assert!(midi.learning.is_none());
    }

    #[test]
    fn learning_binds_moves_and_forgets() {
        let mut midi = Midi::default();
        assert_eq!(midi.learn(&cc(7), 50), None, "not learning");
        midi.learning = Some(Control::Fader { track: 0 });
        assert_eq!(midi.learn(&cc(7), 50), Some(Control::Fader { track: 0 }));
        assert_eq!(midi.binding_of(&cc(7)).map(|b| b.control), Some(Control::Fader { track: 0 }));
        assert!(midi.learning.is_none());
        midi.learning = Some(Control::Fader { track: 1 });
        midi.learn(&cc(7), 50);
        assert_eq!(midi.binding_of(&cc(7)).map(|b| b.control), Some(Control::Fader { track: 1 }), "one source, one control");
        assert!(midi.bound(Control::Fader { track: 0 }).is_none());
        midi.learning = Some(Control::Play);
        let note = Source { kind: MidiKind::Note, number: 36, ..cc(0) };
        assert_eq!(midi.learn(&note, 0), None, "a note-off does not learn");
        assert_eq!(midi.learn(&note, 100), Some(Control::Play));
        midi.forget(Control::Play);
        assert!(midi.bound(Control::Play).is_none());
        assert_eq!(midi.bindings.len(), 1);
    }

    #[test]
    fn the_knob_type_is_guessed_from_repeats() {
        use MidiMode::*;
        for (values, mode) in [
            (&[1, 1, 2, 1][..], Relative),
            (&[127, 127, 126], Relative),
            (&[1, 1, 1, 2], Relative),
            (&[1, 1, 3, 5, 5], Relative),
            (&[1, 1, 127, 127], Relative),
            (&[127, 127, 127], Relative),
            (&[1, 1, 5, 5, 9], Absolute),
            (&[1, 1, 127, 120, 120], Absolute),
            (&[65, 65, 66], Relative64),
            (&[63, 63], Relative64),
            (&[63, 63, 62], Relative64),
            (&[65, 67, 68, 68], Relative64),
            (&[65, 67, 70, 70], Absolute),
            // Captured from a BCF2000 knob (absolute, with jitter and repeats).
            (
                &[
                    0x6D, 0x6E, 0x6F, 0x70, 0x71, 0x72, 0x74, 0x75, 0x7E, 0x7F, 0x7F, 0x7F, 0x7E, 0x7D, 0x7F, 0x7F, 0x7D, 0x7F, 0x7F, 0x7F,
                    0x7F, 0x7E, 0x7D, 0x7B, 0x7C, 0x7B, 0x7A, 0x79, 0x79, 0x78, 0x79, 0x78,
                ],
                Absolute,
            ),
            (&[0x56, 0x56, 0x57, 0x56, 0x56, 0x56, 0x57, 0x59, 0x59, 0x58, 0x58, 0x58, 0x5B, 0x5D, 0x5E], Absolute),
            (&[0, 3, 7, 12], Absolute),
            (&[60, 62, 64], Absolute),
            (&[1], Absolute),
            (&[], Absolute),
        ] {
            assert_eq!(guess_mode(values), mode, "{values:?}");
        }
    }
}
