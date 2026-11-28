//! The console's channel strips and master section, laid out after the 388.

use super::*;
use crate::skin::fonts::bold;
use egui::{Align2, FontId, Pos2, Rect, UiBuilder, Vec2, pos2};

/// Heights of the bands of a strip, in points, label included.
pub(crate) const BAND_TRACK: f32 = 58.0;
pub(crate) const BAND_INPUT: f32 = 78.0;
pub(crate) const BAND_EQ: f32 = 132.0;
pub(crate) const BAND_AUX: f32 = 84.0;
pub(crate) const BAND_ASSIGN: f32 = 104.0;
pub(crate) const BAND_PAN: f32 = 58.0;
pub(crate) const BAND_KEYS: f32 = 38.0;
/// The gap between the last band and the faders.
pub(crate) const FADER_GAP: f32 = 6.0;
/// Bands of the EFFECT RTN column.
pub(crate) const BAND_RTN: f32 = 82.0;
pub(crate) const BAND_PLATE: f32 = 66.0;
pub(crate) const BAND_ECHO: f32 = 96.0;
pub(crate) const BAND_MONITOR: f32 = 302.0;
/// Bands of the MASTER column.
pub(crate) const BAND_ROUTING: f32 = 48.0;
pub(crate) const BAND_MASTER: f32 = 66.0;
pub(crate) const BAND_SWITCHES: f32 = 116.0;
/// Where MONO stands in the switches band, with room above the line under it.
const MONO_TOP: f32 = 70.0;
/// The compact MASTER column on the lines of the strips (SIMPLE): ROUTING beside the LOAD band,
/// the switches without L-R and AUX-EFF beside INPUT, LISTEN beside PAN and the keys.
pub(crate) const BAND_ROUTING_COMPACT: f32 = BAND_TRACK;
pub(crate) const BAND_SWITCHES_COMPACT: f32 = BAND_INPUT;
pub(crate) const BAND_LISTEN_COMPACT: f32 = BAND_PAN + BAND_KEYS;
pub(crate) const BAND_LISTEN: f32 = 100.0;
/// BOUNCE on its own under LISTEN (the compact console has it beside SIMPLE | 388).
pub(crate) const BAND_BOUNCE: f32 = 52.0;
/// The height of a key with its label above it.
const KEY_SMALL_H: f32 = 33.0;
const KEY_NARROW_H: f32 = 27.0;
// MONO keeps room above the line under the switches band.
const _: () = assert!(BAND_SWITCHES - (MONO_TOP + KEY_SMALL_H) >= 12.0);

/// Where the faders start below the top of the strips: the bands above them, ASSIGN only in the
/// 388 routing, EQ and AUX only in the full console.
pub(crate) fn fader_top(classic: bool, compact: bool) -> f32 {
    let assign = if classic { BAND_ASSIGN } else { 0.0 };
    let full = if compact { 0.0 } else { BAND_EQ + BAND_AUX };
    BAND_TRACK + BAND_INPUT + full + assign + BAND_PAN + BAND_KEYS
}

/// The bands of the EFFECT RTN column, which must fit above the faders: the compact console
/// leaves out the effects, so only MONITOR is left (388).
pub(crate) fn return_bands(classic: bool, compact: bool) -> f32 {
    let effects = if compact { 0.0 } else { BAND_RTN + BAND_PLATE + BAND_ECHO };
    effects + if classic { BAND_MONITOR } else { 0.0 }
}

/// The bands of the MASTER column above its fader: the compact console has no AUX and EFF
/// masters and no meter keys.
pub(crate) fn master_bands(compact: bool) -> f32 {
    if compact {
        BAND_ROUTING_COMPACT + BAND_SWITCHES_COMPACT + BAND_LISTEN_COMPACT
    } else {
        BAND_ROUTING + BAND_MASTER + BAND_SWITCHES + BAND_LISTEN + BAND_BOUNCE
    }
}

/// Lay out `add` in a box of `size` whose top centre is at (`x`, `top`): the grid of the console.
pub(crate) fn place<R>(ui: &mut Ui, x: f32, top: f32, size: Vec2, add: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = Rect::from_min_size(pos2(x - size.x / 2.0, top), size);
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Center)), add).inner
}

/// The name of a master fader, centred in its column on the line of the track names (`y`).
fn name_tag(ui: &Ui, y: f32, text: &str) {
    let x = ui.max_rect().center().x;
    ui.painter().text(pos2(x, y), Align2::CENTER_CENTER, text, FontId::proportional(9.0), palette::TEXT_DIM);
}

/// BOUNCE, which opens Bounce Setup; whether it was clicked.
fn bounce_key(ui: &mut Ui, x: f32, top: f32) -> bool {
    place(ui, x, top, vec2(40.0, KEY_SMALL_H), |ui| KeyCap::new("BOUNCE", keys::SMALL).show(ui))
        .on_hover_text("BOUNCE: mix tracks live onto one track or a pair (Edit, Bounce Setup...)")
        .clicked()
}

/// A small label at `pos`, painted so it moves nothing; returns where it went.
pub(crate) fn tag(ui: &Ui, pos: Pos2, align: Align2, text: &str) -> Rect {
    ui.painter().text(pos, align, text, FontId::proportional(8.0), palette::TEXT_DIM)
}

/// One band of the console: its label small at the top left, the content centred in exactly
/// `height` points (clipped if it would run over), and a thin line under it, as on the 388.
pub(crate) fn section<R>(ui: &mut Ui, label: &str, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let top = if label.is_empty() { 4.0 } else { 14.0 };
    let inner = Rect::from_min_max(rect.min + vec2(0.0, top), rect.max - vec2(0.0, 3.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Center)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    // The columns lay out their bands without gaps; inside a band the widgets get some air.
    child.spacing_mut().item_spacing.y = 4.0;
    if !label.is_empty() {
        let font = egui::FontId::proportional(9.0);
        ui.painter().text(rect.left_top() + vec2(3.0, 2.0), egui::Align2::LEFT_TOP, label, font, palette::TEXT_DIM);
    }
    let result = add(&mut child);
    let line = palette::TEXT_DIM.gamma_multiply(0.35);
    ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, line));
    result
}

impl DawApp {
    /// Where the tape strip starts, for its tilt: the left edge of strip 1 last frame.
    fn tape_origin(&self) -> f32 {
        self.tape_rows[0].left()
    }

    /// The tape between the strips, over the separators, so it reads as one strip.
    pub(crate) fn paint_tape_gaps(&self, ui: &Ui) {
        let origin = self.tape_origin();
        for pair in self.tape_rows.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.is_positive() && b.is_positive() {
                skin::tape::paint(ui.painter(), a.right() - 0.5, b.left() + 0.5, a, origin, false, false);
            }
        }
    }

    pub(crate) fn channel_strip(&mut self, ui: &mut Ui, index: usize) {
        let mut load = false;
        let mut clear = false;
        let mut changed = false;
        // The keys clicked: `toggle_key` does what a click and MIDI both do.
        let mut toggles: Vec<crate::midi::Control> = Vec::new();
        let mut link_key: Option<bool> = None;
        let linked = self.mixer.links[link::pair_of(index)];
        let recording = self.engine.as_ref().is_some_and(|e| e.is_recording(index));
        let blink = (self.now * 2.0).fract() < 0.5;
        let now = self.now;
        let input_channels = self.output.as_ref().and_then(|o| o.input.as_ref()).map_or(0, |i| i.channels);
        // The simple mode shows one strip per track: input, EQ, PAN, REC and fader.
        let simple = self.mixer.mode == Routing::Simple;
        let compact = self.compact;
        // Asked before `track` borrows the tracks.
        let (loading, missing) = (self.track_loading(index), self.track_missing(index));
        // Renaming under the fader shares the state with SPOREN: one name at a time.
        let mut renaming = self.editor.renaming.take();
        let mut renamed: Option<String> = None;
        // The controls MIDI can be bound to, given their menu once `track` is free again.
        let mut targets: Vec<(egui::Response, Vec<crate::midi::Control>)> = Vec::new();
        let origin = self.tape_origin();
        let track = &mut self.tracks[index];
        let has_content = !track.regions.is_empty() || track.unresolved.is_some();
        column(ui, 112.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // Every control of a strip stands on a fixed spot: the knobs on the strip's centre
            // line, labels beside them without moving anything, as on the 388.
            // What the 388 does not have: loading, wiping and the interface input.
            section(ui, "", BAND_TRACK, |ui| {
                let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                let load_key = place(ui, cx - 32.0, top, vec2(30.0, KEY_NARROW_H), |ui| KeyCap::new("LOAD", keys::NARROW).show(ui));
                if load_key.on_hover_text("Put a WAV, AIFF, FLAC or MP3 file on this track, from the play position").clicked() {
                    load = true;
                }
                let wipe = place(ui, cx, top, vec2(30.0, KEY_NARROW_H), |ui| {
                    ui.add_enabled_ui(has_content, |ui| KeyCap::new("CLEAR", keys::NARROW).show(ui)).inner
                });
                if wipe.on_hover_text("Remove everything from this track (Cmd+Z brings it back)").clicked() {
                    clear = true;
                }
                // LINK is not on the 388 either: both strips of a pair have the same key.
                let link_button = place(ui, cx + 32.0, top, vec2(30.0, KEY_NARROW_H), |ui| {
                    KeyCap::new("LINK", keys::NARROW).lamp(linked, palette::LED_GREEN).show(ui)
                });
                let first = index - index % 2 + 1;
                let link_button = link_button.on_hover_text(format!("LINK: tracks {first} and {} as a stereo pair", first + 1));
                if link_button.clicked() {
                    link_key = Some(!linked);
                }
                targets.push((link_button, vec![crate::midi::Control::Link { pair: link::pair_of(index) }]));
                if track.channel.source != ChannelSource::Rmx || track.channel.auto {
                    let text = |c: Option<u16>| c.map_or("no input".to_string(), |c| format!("in {c}"));
                    let mut input = track.input;
                    place(ui, cx, top + 31.0, vec2(84.0, 20.0), |ui| {
                        keys::led_style(ui);
                        egui::ComboBox::from_id_salt(("strip-input", index)).selected_text(text(input)).width(76.0).show_ui(ui, |ui| {
                            ui.selectable_value(&mut input, None, text(None));
                            for c in 1..=input_channels {
                                ui.selectable_value(&mut input, Some(c), text(Some(c)));
                            }
                        });
                    });
                    if input != track.input {
                        track.input = input;
                        changed = true;
                    }
                }
            });
            // INPUT: MIC, LINE or RMX (the tape), the OL lamp and TRIM, as at the top of a 388
            // channel. The simple mode plays the tape by itself, so it has no RMX.
            section(ui, "INPUT", BAND_INPUT, |ui| {
                let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                let sources: &[ChannelSource] = if simple {
                    &[ChannelSource::Mic, ChannelSource::Line]
                } else {
                    &[ChannelSource::Mic, ChannelSource::Line, ChannelSource::Rmx]
                };
                let labels: &[&str] = if simple { &["MIC", "LINE"] } else { &["MIC", "LINE", "RMX"] };
                let width = if simple { 52.0 } else { 78.0 };
                let mut chosen = sources.iter().position(|s| *s == track.channel.source).unwrap_or(1);
                let switch = place(ui, cx, top, vec2(width, 23.0), |ui| keys::slide_switch(ui, labels, &mut chosen, width)).on_hover_text(
                    "INPUT: MIC through the preamp (saturates softly above about -6 dBFS), LINE clean, RMX the playback of this track",
                );
                if switch.changed() {
                    track.channel.source = sources[chosen];
                    let range = trim_range(track.channel.source);
                    track.channel.trim_db = track.channel.trim_db.clamp(*range.start(), *range.end());
                    changed = true;
                }
                let y = top + 44.0;
                let lit = now < track.ol_until;
                ui.painter().circle_filled(pos2(cx - 38.0, y), 3.0, if lit { palette::LED } else { palette::PANEL_DARK });
                tag(ui, pos2(cx - 34.0, y), Align2::LEFT_CENTER, "OL");
                tag(ui, pos2(cx + 20.0, y), Align2::LEFT_CENTER, "TRIM");
                let range = trim_range(track.channel.source);
                let trim = place(ui, cx, y - 15.0, vec2(30.0, 30.0), |ui| {
                    knob(ui, &mut track.channel.trim_db, range, 0.0, palette::RED, 30.0, true)
                })
                .on_hover_text(if track.channel.auto {
                    format!("TRIM {:+.1} dB: for the input only (double-click: 0 dB)", track.channel.trim_db)
                } else {
                    format!("TRIM {:+.1} dB (double-click: 0 dB)", track.channel.trim_db)
                });
                changed |= trim.changed() || trim.double_clicked();
                targets.push((trim, vec![crate::midi::Control::Trim { track: index }]));
            });
            // The compact console leaves out EQ and the sends: they keep working, unseen.
            if !compact {
                // EQ: HIGH, MID and LOW top to bottom on the centre line, as on the 388.
                section(ui, "EQ", BAND_EQ, |ui| {
                    let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                    for (row, band) in [2, 1, 0].into_iter().enumerate() {
                        let y = top + 19.0 + 38.0 * row as f32;
                        let entry = match band {
                            0 => &mut track.channel.eq.low,
                            1 => &mut track.channel.eq.mid,
                            _ => &mut track.channel.eq.high,
                        };
                        tag(ui, pos2(cx - 22.0, y), Align2::RIGHT_CENTER, EQ_NAMES[band]);
                        let response = place(ui, cx, y - 17.0, vec2(34.0, 34.0), |ui| {
                            eq_knob(ui, entry, &EQ_RANGES[band], EQ_DEFAULTS[band].freq, 34.0)
                        });
                        let tip = format!(
                            "{} {} {:+.1} dB. Centre: gain, ring: frequency. Double-click resets.",
                            EQ_NAMES[band],
                            format_freq(entry.freq_hz),
                            entry.gain_db
                        );
                        let response = response.on_hover_text(tip);
                        changed |= response.changed();
                        let eq_band = crate::midi::EqBand::ALL[band];
                        targets.push((
                            response,
                            vec![
                                crate::midi::Control::EqGain { track: index, band: eq_band },
                                crate::midi::Control::EqFreq { track: index, band: eq_band },
                            ],
                        ));
                    }
                });
                // The sends: AUX (PRE or POST) and EFF, in both modes.
                section(ui, "AUX", BAND_AUX, |ui| {
                    let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                    let channel = &mut track.channel;
                    let tip = "PRE: the AUX send does not depend on EQ, fader and MUTE (a headphone mix)";
                    let pre = place(ui, cx - 36.0, top, vec2(34.0, KEY_NARROW_H), |ui| {
                        KeyCap::new("PRE", keys::NARROW).colour(KeyColour::Green).lamp(channel.aux_pre, palette::LED_GREEN).show(ui)
                    });
                    let pre = pre.on_hover_text(tip);
                    if pre.clicked() {
                        toggles.push(crate::midi::Control::Pre { track: index });
                    }
                    targets.push((pre, vec![crate::midi::Control::Pre { track: index }]));
                    let aux = place(ui, cx, top, vec2(30.0, 30.0), |ui| {
                        knob(ui, &mut channel.aux_db, MIN_DB..=MAX_DB, MIN_DB, palette::GREEN, 30.0, true)
                    })
                    .on_hover_text(format!(
                        "AUX {}: PRE before EQ and fader, POST after the fader (double-click: off)",
                        format_db(channel.aux_db)
                    ));
                    changed |= aux.changed() || aux.double_clicked();
                    targets.push((aux, vec![crate::midi::Control::Aux { track: index }]));
                    tag(ui, pos2(cx - 22.0, top + 51.0), Align2::RIGHT_CENTER, "EFF");
                    let eff = place(ui, cx, top + 36.0, vec2(30.0, 30.0), |ui| {
                        knob(ui, &mut channel.eff_db, MIN_DB..=MAX_DB, MIN_DB, palette::BLUE, 30.0, true)
                    })
                    .on_hover_text(format!("EFF {}: after the fader, to the echo (double-click: off)", format_db(channel.eff_db)));
                    changed |= eff.changed() || eff.double_clicked();
                    targets.push((eff, vec![crate::midi::Control::Eff { track: index }]));
                });
            }
            // ASSIGN to the PGM buses and to L-R: the keys in one column, their numbers in front.
            if !simple {
                section(ui, "ASSIGN", BAND_ASSIGN, |ui| {
                    let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                    let key_x = cx - 8.0;
                    for row in 0..5 {
                        let y = top + 8.0 + 17.0 * row as f32;
                        let (name, on, colour) = if row < 4 {
                            (format!("{}-{}", 2 * row + 1, 2 * row + 2), track.channel.assign[row], KeyColour::Beige)
                        } else {
                            ("L-R".to_string(), track.channel.lr, KeyColour::Red)
                        };
                        let label = tag(ui, pos2(key_x - 15.0, y), Align2::RIGHT_CENTER, &name);
                        keys::paint_lamp(ui.painter(), pos2(label.left() - 6.0, y), on, palette::LED_GREEN);
                        let key =
                            place(ui, key_x, y - 7.0, keys::NARROW, |ui| KeyCap::new("", keys::NARROW).colour(colour).bare().show(ui));
                        let tip = if row < 4 {
                            format!("To PGM bus {} (PAN left) and {} (PAN right)", 2 * row + 1, 2 * row + 2)
                        } else {
                            "L-R: to the stereo bus. With a channel on L-R you hear only the L-R channels, not the MONITOR".to_string()
                        };
                        let control = if row < 4 {
                            crate::midi::Control::Assign { track: index, bus: row }
                        } else {
                            crate::midi::Control::Lr { track: index }
                        };
                        let key = key.on_hover_text(tip);
                        if key.clicked() {
                            toggles.push(control);
                        }
                        targets.push((key, vec![control]));
                    }
                    let tip = format!(
                        "DIRECT: track {} records this channel (after TRIM and EQ, before the fader) instead of PGM bus {}",
                        index + 1,
                        index + 1
                    );
                    let direct = place(ui, cx + 32.0, top, vec2(46.0, KEY_NARROW_H), |ui| {
                        KeyCap::new("DIRECT", keys::NARROW).lamp(track.channel.direct, palette::LED_GREEN).show(ui)
                    });
                    let direct = direct.on_hover_text(tip);
                    if direct.clicked() {
                        toggles.push(crate::midi::Control::Direct { track: index });
                    }
                    targets.push((direct, vec![crate::midi::Control::Direct { track: index }]));
                    let tip = "AUTO: the tape, and the input once this track is on REC (with INSERT from the punch-in point). The take gets no EQ";
                    let auto = place(ui, cx + 32.0, top + 36.0, vec2(46.0, KEY_NARROW_H), |ui| {
                        KeyCap::new("AUTO", keys::NARROW).lamp(track.channel.auto, palette::LED_GREEN).show(ui)
                    });
                    let auto = auto.on_hover_text(tip);
                    if auto.clicked() {
                        toggles.push(crate::midi::Control::Auto { track: index });
                    }
                    targets.push((auto, vec![crate::midi::Control::Auto { track: index }]));
                });
            }
            section(ui, "PAN", BAND_PAN, |ui| {
                let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                let pan_tip = if simple {
                    format!("PAN {:+.2} (double-click: centre)", track.pan)
                } else {
                    format!("PAN {:+.2}: left to the odd bus, right to the even bus (double-click: centre)", track.pan)
                };
                let pan = place(ui, cx, top, vec2(30.0, 30.0), |ui| knob(ui, &mut track.pan, -1.0..=1.0, 0.0, palette::CREAM, 30.0, true))
                    .on_hover_text(pan_tip);
                changed |= pan.changed() || pan.double_clicked();
                targets.push((pan, vec![crate::midi::Control::Pan { track: index }]));
                let (left, right) = if simple { ("L", "R") } else { ("ODD", "EVEN") };
                tag(ui, pos2(cx - 18.0, top + 26.0), Align2::RIGHT_CENTER, left);
                tag(ui, pos2(cx + 18.0, top + 26.0), Align2::LEFT_CENTER, right);
            });
            section(ui, "", BAND_KEYS, |ui| {
                let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                // REC FUNCTION: blinks when ready, lit while recording, as on the 388.
                let lit = recording || (track.armed && blink);
                let rec = place(ui, cx - 34.0, top, vec2(34.0, KEY_NARROW_H), |ui| {
                    KeyCap::new("REC", keys::NARROW).colour(KeyColour::Red).lamp(lit, palette::LED).show(ui)
                });
                let rec = rec.on_hover_text("REC FUNCTION: track ready to record");
                if rec.clicked() {
                    toggles.push(crate::midi::Control::Arm { track: index });
                }
                targets.push((rec, vec![crate::midi::Control::Arm { track: index }]));
                let mute = place(ui, cx, top, vec2(34.0, KEY_NARROW_H), |ui| {
                    KeyCap::new("MUTE", keys::NARROW).lamp(track.mute, palette::LED_ORANGE).show(ui)
                });
                if mute.clicked() {
                    toggles.push(crate::midi::Control::Mute { track: index });
                }
                targets.push((mute, vec![crate::midi::Control::Mute { track: index }]));
                // SOLO is a DAW habit, not a 388 control: it only changes what you hear.
                let button = place(ui, cx + 34.0, top, vec2(34.0, KEY_NARROW_H), |ui| {
                    KeyCap::new("SOLO", keys::NARROW).lamp(track.solo, palette::LED_GREEN).show(ui)
                });
                let button = button.on_hover_text("SOLO: hear only the soloed tracks. Recordings and buses are not affected");
                if button.clicked() {
                    toggles.push(crate::midi::Control::Solo { track: index });
                }
                targets.push((button, vec![crate::midi::Control::Solo { track: index }]));
            });
            ui.add_space(FADER_GAP);
            let fader = fader(ui, &mut track.fader_db, palette::CREAM);
            if fader.changed() || fader.double_clicked() {
                changed = true;
            }
            targets.push((fader, vec![crate::midi::Control::Fader { track: index }]));
            ui.label(RichText::new(format_db(track.fader_db)).size(11.0).color(palette::TEXT_DIM));
            // The number and the name under the fader, as on the 388.
            self.strip_numbers[index] = ui.label(bold(format!("{}", index + 1)).size(20.0).color(palette::CREAM)).rect;
            let (name, colour) = match missing.first() {
                _ if loading => ("loading...".to_string(), palette::ORANGE),
                Some(path) => (format!("missing: {}", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()), palette::KEY_RED),
                None if has_content => (track.name.clone(), skin::tape::INK),
                // A name typed on an empty track, as in TRACKS: in pencil, as it were.
                None if !track.name.is_empty() => (track.name.clone(), skin::tape::INK.gamma_multiply(0.55)),
                // Empty tape: nothing written on it yet.
                None => (String::new(), skin::tape::INK),
            };
            // The name in felt pen on the strip of masking tape, as on a 388 in a studio.
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), skin::tape::HEIGHT), Sense::hover());
            self.tape_rows[index] = row;
            self.name_line = row.center().y;
            skin::tape::paint(ui.painter(), row.left(), row.right(), row, origin, index == 0, index == TRACKS - 1);
            match &mut renaming {
                Some((track_index, text, focus)) if *track_index == index => {
                    let field = ui.put(row.shrink2(vec2(6.0, 1.0)), egui::TextEdit::singleline(text).font(FontId::proportional(11.0)));
                    if *focus {
                        field.request_focus();
                        *focus = false;
                    }
                    // An egui text field also loses its focus on Escape: look at that first.
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        renaming = None;
                    } else if field.lost_focus() {
                        renamed = renaming.take().map(|(_, text, _)| text);
                    }
                }
                _ => {
                    skin::tape::write(ui.painter(), row, origin, &name, colour);
                    let label = ui.interact(row, egui::Id::unique(("tape-name", index)), Sense::click());
                    let label = if missing.is_empty() {
                        label.on_hover_text("Double-click: rename")
                    } else {
                        let paths: Vec<String> = missing.iter().map(|p| p.display().to_string()).collect();
                        label.on_hover_text(format!("Not found: {}", paths.join(", ")))
                    };
                    if label.double_clicked() {
                        renaming = Some((index, track.name.clone(), true));
                    }
                }
            }
        });
        self.editor.renaming = renaming;
        for (response, controls) in targets {
            self.midi_targets(&response, &controls);
        }
        if let Some(name) = renamed {
            self.rename(index, name);
        }
        for control in toggles {
            self.toggle_key(control);
        }
        if changed {
            self.send_channel(index);
            self.mark_dirty();
        }
        if let Some(on) = link_key {
            self.set_link(link::pair_of(index), on);
        }
        if load {
            self.import(index);
        }
        if clear {
            self.clear_track(index);
        }
    }

    /// The left master column: EFFECT RTN, the plate and the echo, and in the 388 routing the
    /// MONITOR section with the PGM MASTERS under it, the faders on the line of the channel faders.
    pub(crate) fn return_monitor_column(&mut self, ui: &mut Ui) {
        let classic = self.mixer.mode == Routing::Classic;
        let compact = self.compact;
        let mut mixer_changed = false;
        let mut monitors = Vec::new();
        // The controls MIDI can be bound to, given their menu once the mixer is free again.
        let mut targets: Vec<(egui::Response, crate::midi::Control)> = Vec::new();
        let quarter = 60.0 / self.metronome.bpm.clamp(20.0, 400.0) as f32;
        column(ui, 196.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // The compact console leaves out the effects: RTN, the plate and the echo.
            if !compact {
                section(ui, "EFFECT RTN", BAND_RTN, |ui| {
                    let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                    tag(ui, pos2(cx - 21.0, top - 8.0), Align2::CENTER_CENTER, "GAIN");
                    tag(ui, pos2(cx + 21.0, top - 8.0), Align2::CENTER_CENTER, "PAN");
                    for (index, name) in ["plate", "echo"].into_iter().enumerate() {
                        let y = top + 16.0 + 34.0 * index as f32;
                        tag(ui, pos2(cx - 56.0, y), Align2::CENTER_CENTER, &format!("{}", index + 1));
                        let rtn = &mut self.mixer.effects.rtn[index];
                        let tip = format!("RTN {} ({name}) {} (double-click: 0 dB)", index + 1, format_db(rtn.gain_db));
                        let gain = place(ui, cx - 21.0, y - 15.0, vec2(30.0, 30.0), |ui| {
                            knob(ui, &mut rtn.gain_db, MIN_DB..=MAX_DB, 0.0, palette::BLUE, 30.0, true)
                        });
                        let gain = gain.on_hover_text(tip);
                        mixer_changed |= gain.changed() || gain.double_clicked();
                        targets.push((gain, crate::midi::Control::RtnGain { rtn: index }));
                        let tip = format!("PAN RTN {} {:+.2} (double-click: centre)", index + 1, rtn.pan);
                        let pan = place(ui, cx + 21.0, y - 15.0, vec2(30.0, 30.0), |ui| {
                            knob(ui, &mut rtn.pan, -1.0..=1.0, 0.0, palette::CREAM, 30.0, true)
                        });
                        let pan = pan.on_hover_text(tip);
                        mixer_changed |= pan.changed() || pan.double_clicked();
                        targets.push((pan, crate::midi::Control::RtnPan { rtn: index }));
                    }
                    // TO PGM: the returns onto a pair of buses, as an effect patched into the
                    // 388's PGM BUSS IN. Only the 388 routing has buses.
                    if classic {
                        tag(ui, pos2(cx + 71.0, top - 8.0), Align2::CENTER_CENTER, "TO PGM");
                        let text = |pair: Option<usize>| pair.map_or("–".to_string(), |p| format!("{}-{}", 2 * p + 1, 2 * p + 2));
                        let mut to_pgm = self.mixer.effects.to_pgm;
                        place(ui, cx + 71.0, top + 6.0, vec2(46.0, 20.0), |ui| {
                            keys::led_style(ui);
                            // Narrow, with a small arrow: it keeps clear of the PAN knobs.
                            let spacing = ui.spacing_mut();
                            spacing.button_padding = vec2(3.0, 1.0);
                            spacing.icon_width = 9.0;
                            spacing.icon_spacing = 3.0;
                            egui::ComboBox::from_id_salt("rtn-to-pgm")
                                .selected_text(text(to_pgm))
                                .wrap_mode(egui::TextWrapMode::Extend)
                                .width(44.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut to_pgm, None, text(None));
                                    for pair in 0..TRACKS / 2 {
                                        ui.selectable_value(&mut to_pgm, Some(pair), text(Some(pair)));
                                    }
                                })
                                .response
                        })
                        .on_hover_text("TO PGM: the returns go onto these two buses instead of STEREO, so reverb and echo are recorded");
                        if to_pgm != self.mixer.effects.to_pgm {
                            self.mixer.effects.to_pgm = to_pgm;
                            mixer_changed = true;
                        }
                    }
                });
                // Three knobs side by side on the same three columns for the plate and the echo.
                let turn = |ui: &mut Ui,
                            x: f32,
                            top: f32,
                            value: &mut f32,
                            range: std::ops::RangeInclusive<f32>,
                            default: f32,
                            colour,
                            enabled,
                            tip: String| {
                    place(ui, x, top, vec2(30.0, 30.0), |ui| knob(ui, value, range, default, colour, 30.0, enabled)).on_hover_text(tip)
                };
                let effects = &mut self.mixer.effects;
                section(ui, "PLATE (AUX)", BAND_PLATE, |ui| {
                    let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                    let plate = &mut effects.plate;
                    let tip = format!("DECAY {:.1} s: how long the reverb lasts (double-click: 2 s)", plate.decay_s);
                    let response = turn(ui, cx - 48.0, top, &mut plate.decay_s, PLATE_DECAY_S, 2.0, palette::GREEN, true, tip);
                    mixer_changed |= response.changed() || response.double_clicked();
                    targets.push((response, crate::midi::Control::PlateDecay));
                    let tip = format!("PRE-DELAY {:.0} ms: wait before the reverb starts (double-click: 20 ms)", plate.predelay_ms);
                    let response = turn(ui, cx, top, &mut plate.predelay_ms, PLATE_PREDELAY_MS, 20.0, palette::GREEN, true, tip);
                    mixer_changed |= response.changed() || response.double_clicked();
                    targets.push((response, crate::midi::Control::PlatePredelay));
                    let tip = format!("TONE {:.0}%: from dark to bright (double-click: centre)", plate.tone * 100.0);
                    let response = turn(ui, cx + 48.0, top, &mut plate.tone, TONE, 0.5, palette::GREEN, true, tip);
                    mixer_changed |= response.changed() || response.double_clicked();
                    targets.push((response, crate::midi::Control::PlateTone));
                    for (x, name) in [(cx - 48.0, "DECAY"), (cx, "PRE"), (cx + 48.0, "TONE")] {
                        tag(ui, pos2(x, top + 38.0), Align2::CENTER_CENTER, name);
                    }
                });
                section(ui, "ECHO (EFF)", BAND_ECHO, |ui| {
                    let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                    let echo = &mut effects.echo;
                    let synced = echo.sync != EchoSyncEntry::Off;
                    let sync_ms = 1000.0
                        * match echo.sync {
                            EchoSyncEntry::Off => echo.time_ms / 1000.0,
                            EchoSyncEntry::Quarter => quarter,
                            EchoSyncEntry::Eighth => quarter / 2.0,
                            EchoSyncEntry::DottedEighth => quarter * 0.75,
                        };
                    let tip = if synced {
                        format!("TIME {:.0} ms, follows the tempo (choose FREE to set it yourself)", sync_ms.min(2000.0))
                    } else {
                        format!("TIME {:.0} ms (double-click: 300 ms)", echo.time_ms)
                    };
                    let response = turn(ui, cx - 48.0, top, &mut echo.time_ms, ECHO_TIME_MS, 300.0, palette::BLUE, !synced, tip);
                    mixer_changed |= response.changed() || response.double_clicked();
                    targets.push((response, crate::midi::Control::EchoTime));
                    let tip = format!("FEEDBACK {:.0}%: how many repeats (double-click: 35%)", echo.feedback * 100.0);
                    let response = turn(ui, cx, top, &mut echo.feedback, ECHO_FEEDBACK, 0.35, palette::BLUE, true, tip);
                    mixer_changed |= response.changed() || response.double_clicked();
                    targets.push((response, crate::midi::Control::EchoFeedback));
                    let tip = format!("TONE {:.0}%: how dark the repeats get (double-click: centre)", echo.tone * 100.0);
                    let response = turn(ui, cx + 48.0, top, &mut echo.tone, TONE, 0.5, palette::BLUE, true, tip);
                    mixer_changed |= response.changed() || response.double_clicked();
                    targets.push((response, crate::midi::Control::EchoTone));
                    for (x, name) in [(cx - 48.0, "TIME"), (cx, "FEEDB."), (cx + 48.0, "TONE")] {
                        tag(ui, pos2(x, top + 38.0), Align2::CENTER_CENTER, name);
                    }
                    for (column, (sync, label, tip)) in [
                        (EchoSyncEntry::Off, "FREE", "TIME in milliseconds"),
                        (EchoSyncEntry::Quarter, "1/4", "A quarter note of the metronome tempo"),
                        (EchoSyncEntry::Eighth, "1/8", "An eighth note of the metronome tempo"),
                        (EchoSyncEntry::DottedEighth, "1/8.", "A dotted eighth of the metronome tempo"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let on = echo.sync == sync;
                        let x = cx - 63.0 + 42.0 * column as f32;
                        let key = place(ui, x, top + 48.0, vec2(34.0, KEY_NARROW_H), |ui| {
                            KeyCap::new(label, keys::NARROW).lamp(on, palette::LED_GREEN).show(ui)
                        });
                        if key.on_hover_text(tip).clicked() && !on {
                            echo.sync = sync;
                            mixer_changed = true;
                        }
                    }
                });
            }
            if classic {
                section(ui, "MONITOR", BAND_MONITOR, |ui| {
                    let rows = self.monitor_rows(ui);
                    monitors = rows;
                });
            }
            let space = fader_top(classic, compact) - return_bands(classic, compact) + FADER_GAP;
            if !classic {
                // Without MONITOR and PGM MASTERS this column is empty below ECHO (or entirely, compact): a blanking
                // plate makes that look meant rather than missing.
                // Drawn by the mixer view, which knows where the strips end: both plates end on one line.
                self.return_plate = Some(Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 0.0)));
            }
            ui.add_space(space);
            if classic {
                // `horizontal_top`: both faders start on the fader line (`horizontal` would
                // centre them on each other).
                ui.horizontal_top(|ui| {
                    // ODD and EVEN side by side in the middle of the column, as on the 388.
                    ui.add_space((ui.available_width() - 2.0 * 74.0 - ui.spacing().item_spacing.x) / 2.0);
                    for (label, db, control) in [
                        ("ODD", &mut self.mixer.odd_db, crate::midi::Control::Odd),
                        ("EVEN", &mut self.mixer.even_db, crate::midi::Control::Even),
                    ] {
                        // A column as wide as the fader, so the labels under it do not push EVEN away.
                        column(ui, 74.0, |ui| {
                            let response = fader(ui, db, palette::ORANGE);
                            mixer_changed |= response.changed() || response.double_clicked();
                            targets.push((response, control));
                            ui.label(RichText::new(format_db(*db)).size(10.0).color(palette::TEXT_DIM));
                            ui.label(RichText::new(label).size(10.0).color(palette::TEXT_DIM));
                        });
                    }
                });
                // On the line of the track names, as STEREO MASTER.
                name_tag(ui, self.name_line, "PGM MASTERS");
            }
        });
        for (response, control) in targets {
            self.midi_target(&response, control);
        }
        for index in &monitors {
            self.send_monitor(*index);
        }
        if mixer_changed {
            self.send_mixer();
        }
        if !monitors.is_empty() || mixer_changed {
            self.mark_dirty();
        }
    }

    /// The MONITOR rows on fixed columns: per track GAIN, PAN, M and the TRK/PGM meter, then MON.
    /// Returns the tracks whose monitor GAIN or PAN changed.
    fn monitor_rows(&mut self, ui: &mut Ui) -> Vec<usize> {
        let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
        let mut changed = Vec::new();
        let (gain_x, pan_x, m_x, bar_x) = (cx - 44.0, cx - 8.0, cx + 30.0, cx + 70.0);
        for (x, name) in [(gain_x, "GAIN"), (pan_x, "PAN"), (m_x, "M"), (bar_x, "TRK")] {
            tag(ui, pos2(x, top - 8.0), Align2::CENTER_CENTER, name);
        }
        let mut muted = Vec::new();
        // The controls MIDI can be bound to, given their menu once the tracks are free again.
        let mut targets: Vec<(egui::Response, crate::midi::Control)> = Vec::new();
        for (index, track) in self.tracks.iter_mut().enumerate() {
            let y = top + 13.0 + 30.0 * index as f32;
            tag(ui, pos2(cx - 80.0, y), Align2::CENTER_CENTER, &format!("{}", index + 1));
            let monitor = &mut track.monitor;
            let gain = place(ui, gain_x, y - 12.0, vec2(24.0, 24.0), |ui| {
                knob(ui, &mut monitor.gain_db, MIN_DB..=MONITOR_MAX_DB, 0.0, palette::CREAM, 24.0, true)
            })
            .on_hover_text(format!("MONITOR GAIN track {}: {} (double-click: 0 dB)", index + 1, format_db(monitor.gain_db)));
            let pan =
                place(ui, pan_x, y - 12.0, vec2(24.0, 24.0), |ui| knob(ui, &mut monitor.pan, -1.0..=1.0, 0.0, palette::CREAM, 24.0, true))
                    .on_hover_text(format!("MONITOR PAN {:+.2} (double-click: centre)", monitor.pan));
            keys::paint_lamp(ui.painter(), pos2(m_x - 18.0, y), monitor.mute, palette::LED_ORANGE);
            let mute = place(ui, m_x, y - 7.0, keys::NARROW, |ui| KeyCap::new("", keys::NARROW).bare().show(ui));
            if mute.clicked() {
                muted.push(index);
            }
            if gain.changed() || gain.double_clicked() || pan.changed() || pan.double_clicked() {
                changed.push(index);
            }
            targets.push((gain, crate::midi::Control::MonitorGain { track: index }));
            targets.push((pan, crate::midi::Control::MonitorPan { track: index }));
            targets.push((mute, crate::midi::Control::MonitorMute { track: index }));
            let db = track.trk_meter_db;
            place(ui, bar_x, y - 3.0, vec2(36.0, 6.0), |ui| level_bar(ui, db));
        }
        let y = top + 243.0;
        tag(ui, pos2(cx - 80.0, y + 20.0), Align2::CENTER_CENTER, "MON");
        for (x, (mon, label, tip)) in [
            (cx - 24.0, (MonSwitch::Cue, "CUE", "Tape or input, following REC FUNCTION and INSERT (as on the 388)")),
            (cx + 24.0, (MonSwitch::Pgm, "PGM", "Always the PGM buses")),
        ] {
            let on = self.mixer.mon == mon;
            let key = place(ui, x, y, vec2(40.0, KEY_SMALL_H), |ui| KeyCap::new(label, keys::SMALL).lamp(on, palette::LED_GREEN).show(ui));
            let key = key.on_hover_text(tip);
            if key.clicked() && !on {
                self.toggle_key(crate::midi::Control::MonPgm);
            }
            // CUE and PGM are one target: MIDI on is PGM, off is CUE.
            targets.push((key, crate::midi::Control::MonPgm));
        }
        for (response, control) in targets {
            self.midi_target(&response, control);
        }
        // `toggle_key` sends and marks what it changed itself.
        for index in muted {
            self.toggle_key(crate::midi::Control::MonitorMute { track: index });
        }
        changed
    }

    /// The right master column: the AUX and EFF masters, the meter keys and MONO, what the main
    /// output plays with its level, and the STEREO MASTER.
    pub(crate) fn master_column(&mut self, ui: &mut Ui) {
        let classic = self.mixer.mode == Routing::Classic;
        let compact = self.compact;
        let mut mixer_changed = false;
        let mut routing = None;
        let mut open_bounce = false;
        // The controls MIDI can be bound to, given their menu once the mixer is free again.
        let mut targets: Vec<(egui::Response, crate::midi::Control)> = Vec::new();
        column(ui, 124.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // SIMPLE or the 388's routing, the switch that was in the header.
            section(ui, "ROUTING", if compact { BAND_ROUTING_COMPACT } else { BAND_ROUTING }, |ui| {
                let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                let mut chosen = usize::from(classic);
                let x = if compact { cx - 16.0 } else { cx };
                let switch = place(ui, x, top, vec2(80.0, 23.0), |ui| keys::slide_switch(ui, &["SIMPLE", "388"], &mut chosen, 80.0)).on_hover_text(
                    "SIMPLE: one strip per track (input, REC and fader), as in most DAWs. 388: the buses, ASSIGN, DIRECT and the MONITOR section",
                );
                if switch.changed() {
                    routing = Some(if chosen == 1 { Routing::Classic } else { Routing::Simple });
                }
                // The compact console has no room under LISTEN: BOUNCE goes beside the switch.
                if compact {
                    open_bounce = bounce_key(ui, cx + 42.0, top);
                }
            });
            // AUX MASTER and EFF MASTER, to their own interface outputs (Instellingen, Audio).
            if !compact {
                section(ui, "MASTER", BAND_MASTER, |ui| {
                    let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                    let aux = place(ui, cx - 24.0, top, vec2(30.0, 30.0), |ui| {
                        knob(ui, &mut self.mixer.aux_master_db, MIN_DB..=MAX_DB, 0.0, palette::GREEN, 30.0, true)
                    })
                    .on_hover_text(format!(
                        "AUX MASTER {} (double-click: 0 dB). Choose its output in Settings, Audio",
                        format_db(self.mixer.aux_master_db)
                    ));
                    mixer_changed |= aux.changed() || aux.double_clicked();
                    targets.push((aux, crate::midi::Control::AuxMaster));
                    let eff = place(ui, cx + 24.0, top, vec2(30.0, 30.0), |ui| {
                        knob(ui, &mut self.mixer.eff_master_db, MIN_DB..=MAX_DB, 0.0, palette::BLUE, 30.0, true)
                    })
                    .on_hover_text(format!(
                        "EFF MASTER {} (double-click: 0 dB). Choose its output in Settings, Audio",
                        format_db(self.mixer.eff_master_db)
                    ));
                    mixer_changed |= eff.changed() || eff.double_clicked();
                    targets.push((eff, crate::midi::Control::EffMaster));
                    tag(ui, pos2(cx - 24.0, top + 38.0), Align2::CENTER_CENTER, "AUX");
                    tag(ui, pos2(cx + 24.0, top + 38.0), Align2::CENTER_CENTER, "EFF");
                });
            }
            // The compact console leaves out the meter keys: the rows below move up one.
            section(ui, "", if compact { BAND_SWITCHES_COMPACT } else { BAND_SWITCHES }, |ui| {
                let (cx, mut top) = (ui.max_rect().center().x, ui.max_rect().top());
                if compact {
                    top -= 35.0;
                }
                for (meter, label, tip, x) in [
                    (MeterSwitch::Lr, "L-R", "The stereo meters show left and right", cx - 24.0),
                    (MeterSwitch::AuxEff, "AUX-EFF", "The stereo meters show AUX and EFF after their master", cx + 24.0),
                ] {
                    if compact {
                        break;
                    }
                    let on = self.mixer.meter == meter;
                    let key = place(ui, x, top, vec2(48.0, KEY_SMALL_H), |ui| {
                        KeyCap::new(label, keys::SMALL).lamp(on, palette::LED_GREEN).show(ui)
                    });
                    if key.on_hover_text(tip).clicked() && !on {
                        self.mixer.meter = meter;
                        mixer_changed = true;
                    }
                }
                // In the 388 routing the TRK meters follow the MONITOR section, as on the machine;
                // only the simple mode chooses the channel before or after the fader.
                let choices: &[(bool, &str, &str, f32)] = if classic {
                    &[]
                } else {
                    &[
                        (false, "PRE", "TRK meters show the channel after TRIM and EQ, before the fader", cx - 24.0),
                        (true, "POST", "TRK meters show the channel after fader and mute", cx + 24.0),
                    ]
                };
                for &(post, label, tip, x) in choices {
                    let lit = self.meter_post == post;
                    let key = place(ui, x, top + 35.0, vec2(48.0, KEY_SMALL_H), |ui| {
                        KeyCap::new(label, keys::SMALL).lamp(lit, palette::LED_GREEN).show(ui)
                    });
                    let key = key.on_hover_text(tip);
                    if key.clicked() && !lit {
                        self.toggle_key(crate::midi::Control::MeterPost);
                    }
                    // PRE and POST are one target: MIDI on is POST, off is PRE.
                    targets.push((key, crate::midi::Control::MeterPost));
                }
                let mono = place(ui, cx, top + MONO_TOP, vec2(48.0, KEY_SMALL_H), |ui| {
                    KeyCap::new("MONO", keys::SMALL).lamp(self.mixer.mono, palette::LED_GREEN).show(ui)
                });
                let mono = mono.on_hover_text("Left and right together on both sides");
                if mono.clicked() {
                    self.toggle_key(crate::midi::Control::Mono);
                }
                targets.push((mono, crate::midi::Control::Mono));
            });
            section(ui, "LISTEN", if compact { BAND_LISTEN_COMPACT } else { BAND_LISTEN }, |ui| {
                let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                for (listen, label, tip, x) in [
                    (ListenSwitch::Stereo, "STEREO", "The main output gets the STEREO MASTER", cx - 40.0),
                    (ListenSwitch::Aux, "AUX", "The main output gets AUX, mono on both sides", cx),
                    (ListenSwitch::Eff, "EFF", "The main output gets EFF, mono on both sides", cx + 40.0),
                ] {
                    let on = self.mixer.listen == listen;
                    let key = place(ui, x, top, vec2(40.0, KEY_SMALL_H), |ui| {
                        KeyCap::new(label, keys::SMALL).lamp(on, palette::LED_GREEN).show(ui)
                    });
                    if key.on_hover_text(tip).clicked() && !on {
                        self.mixer.listen = listen;
                        mixer_changed = true;
                    }
                }
                tag(ui, pos2(cx, top + 78.0), Align2::CENTER_CENTER, "PHONES");
                let phones = place(ui, cx, top + 42.0, vec2(30.0, 30.0), |ui| {
                    knob(ui, &mut self.mixer.phones_db, MIN_DB..=MAX_DB, 0.0, palette::CREAM, 30.0, true)
                })
                .on_hover_text(format!(
                    "MONITOR/PHONES {}: level of the main output. The click has its own volume (double-click: 0 dB)",
                    format_db(self.mixer.phones_db)
                ));
                mixer_changed |= phones.changed() || phones.double_clicked();
                targets.push((phones, crate::midi::Control::Phones));
            });
            if !compact {
                section(ui, "", BAND_BOUNCE, |ui| {
                    let (cx, top) = (ui.max_rect().center().x, ui.max_rect().top());
                    open_bounce = bounce_key(ui, cx, top + 4.0);
                });
            }
            ui.add_space(fader_top(classic, compact) - master_bands(compact) + FADER_GAP);
            let response = fader(ui, &mut self.master_db, palette::RED);
            self.midi_target(&response, crate::midi::Control::Master);
            // OL beside the top of the scale: the mix went over 0 dBFS and clips.
            let lamp = pos2(response.rect.center().x + 30.0, response.rect.top() + FADER_MARGIN);
            let lit = self.now < self.master_ol_until;
            ui.painter().circle_filled(lamp, 3.0, if lit { palette::LED } else { palette::PANEL_DARK });
            tag(ui, lamp + vec2(5.0, 0.0), Align2::LEFT_CENTER, "OL");
            ui.interact(Rect::from_center_size(lamp + vec2(8.0, 0.0), vec2(22.0, 12.0)), ui.scope_id().with("master-ol"), Sense::hover())
                .on_hover_text(
                    "OL: the STEREO MASTER went over 0 dBFS. That clips at the output and in an export: turn it or the faders down",
                );
            if response.changed() || response.double_clicked() {
                let gain = db_to_gain(self.master_db);
                self.engine_send(Command::SetMaster(gain));
                self.mark_dirty();
            }
            ui.label(RichText::new(format_db(self.master_db)).size(11.0).color(palette::TEXT_DIM));
            name_tag(ui, self.name_line, "STEREO MASTER");
        });
        for (response, control) in targets {
            self.midi_target(&response, control);
        }
        if open_bounce {
            self.open_bounce();
        }
        if let Some(mode) = routing {
            self.set_routing(mode);
        }
        if mixer_changed {
            self.send_mixer();
            self.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_faders_start_below_all_bands() {
        assert_eq!(fader_top(true, false), 552.0);
        assert_eq!(fader_top(false, false), 552.0 - BAND_ASSIGN, "no ASSIGN in the simple mode");
        assert_eq!(fader_top(false, true), 232.0, "no EQ and AUX in the compact console");
        for compact in [false, true] {
            for classic in [false, true] {
                let top = fader_top(classic, compact);
                assert!(return_bands(classic, compact) <= top, "EFFECT RTN, PLATE, ECHO and MONITOR fit above the faders");
                assert!(master_bands(compact) <= top, "the MASTER column fits");
                if compact && !classic {
                    assert_eq!(master_bands(compact), top, "on the lines of the strips");
                }
            }
        }
    }
}
