//! The Workspace's side of recording (a child of `app`, so it reaches the song, the mirror and
//! the bridge): the commands, the transport bar's buttons, every frame's MIDI, the takes
//! landing as clips, Capture MIDI and Capture Automation, Session slot recording. See
//! `record/mod.rs`.

use egui::Ui;
use ripple_bridge::{MidiInKind, Take};
use ripple_song::json::Value;
use ripple_song::tempo::TempoMap;

use super::{icon_button, obj, Icon, Workspace};
use crate::arrange::menus::LoopState;
use crate::bridge::RATE;
use crate::record::notes::{self, ControlEvent, Note, NoteEvent};
use crate::record::{autocap, mpe, takes, Held, Rec, SlotRec};
use crate::tokens as t;

fn num(x: f64) -> Value {
    Value::Num(x)
}
fn ms(t: f64) -> f64 {
    (t * 1000.0).round() / 1000.0
}
fn notes_value(notes: &[Note]) -> Value {
    notes_with(notes, &[])
}
/// Notes with each one's own expression (`xs[i]` note i's, in seconds from its start; none
/// past the end of `xs`).
fn notes_with(notes: &[Note], xs: &[mpe::Expr]) -> Value {
    Value::Arr(
        notes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let mut o = obj(&[
                    ("p", num(n.p as f64)),
                    ("t", num(n.t)),
                    ("d", num(n.d)),
                    ("v", num(n.v as f64)),
                ]);
                if let (Some(x), Value::Obj(o)) = (xs.get(i).and_then(mpe::expr_value), &mut o) {
                    o.insert("x", x);
                }
                o
            })
            .collect(),
    )
}
fn lanes_value(lanes: &[usize]) -> Value {
    Value::Arr(lanes.iter().map(|l| num(*l as f64)).collect())
}

impl Workspace {
    // ---- The commands ----

    /// Runs a recording command (None: not one of them).
    pub(super) fn record_run(&mut self, id: &str) -> Option<()> {
        match id {
            "record" => self.record(),
            "countin" => {
                self.record.count_in = (self.record.count_in + 1) % 3;
                self.send_count_in();
                self.status = match self.record.count_in {
                    0 => "No count-in".into(),
                    n => format!("Count-in: {}", if n == 1 { "1 bar" } else { "2 bars" }),
                };
            }
            "midi-overdub" => {
                self.record.overdub = !self.record.overdub;
                self.status = if self.record.overdub {
                    "MIDI overdub on: recording over a MIDI clip adds to it".into()
                } else {
                    "MIDI overdub off: recording makes new clips".into()
                };
            }
            "computer-midi" => {
                self.record.computer = !self.record.computer;
                if !self.record.computer {
                    for h in std::mem::take(&mut self.record.held) {
                        self.note_off(h.pitch, &h.lanes);
                    }
                }
                self.status = if self.record.computer {
                    "Computer MIDI keyboard on: A W S E D F T G Y H U J K O L P play from C, Z and X the octave, C and V the velocity".into()
                } else {
                    "Computer MIDI keyboard off".into()
                };
            }
            "capture-midi" => self.capture_midi(),
            "capture-automation" => self.capture_automation(),
            "capture-automation-bars" => {
                let n = self.record.autocap.next_bars();
                self.status = format!("Capture Automation keeps the last {n} bars");
            }
            "session-record" => self.session_record(),
            "take-lanes" => self.toggle_take_lanes(),
            "mpe-input" => self.toggle_mpe(),
            _ => return None,
        }
        Some(())
    }

    /// The count-in's frames to the engine, at the tempo where the playhead is.
    fn send_count_in(&mut self) {
        let bars = self.record.count_in as f64;
        let frames = if bars > 0.0 {
            let tm = self.tempo_map();
            (bars * tm.bar_length(self.playhead()) * RATE).round() as u64
        } else {
            0
        };
        self.bridge.set_count_in(frames);
    }

    fn tempo_map(&self) -> TempoMap {
        self.mirror
            .song()
            .room()
            .as_obj()
            .map(TempoMap::of_room)
            .unwrap_or_else(|| TempoMap::of_room(&ripple_song::Obj::new()))
    }

    /// The armed instrument tracks (they record notes) and the armed audio tracks.
    fn armed_split(&mut self) -> (Vec<usize>, Vec<usize>) {
        let armed: Vec<usize> = self.view.arrange.armed.iter().copied().collect();
        let rows = self.mirror.tracks();
        let inst = armed
            .iter()
            .copied()
            .filter(|l| rows.get(*l).is_some_and(|r| r.instrument))
            .collect();
        let audio = armed
            .iter()
            .copied()
            .filter(|l| rows.get(*l).is_some_and(|r| !r.instrument && !r.group))
            .collect();
        (inst, audio)
    }

    /// app.js record: R or F9 starts recording on the armed tracks (the selected one armed
    /// first if none is), from the playhead, with the count-in; again, punches out (playback
    /// carries on).
    fn record(&mut self) {
        if !self.record.slots.is_empty() && self.record.rec.is_none() {
            self.status = "Slots are recording: Session Record stops them".into();
            return;
        }
        if self.record.rec.is_some() {
            self.end_recording();
            return;
        }
        let auto_armed = self.view.arrange.auto.armed;
        if self.view.arrange.armed.is_empty() && !auto_armed {
            let lane = self.view.selected;
            let ok = self
                .mirror
                .tracks()
                .get(lane)
                .is_some_and(|r| !r.group && !r.frozen);
            if ok {
                self.view.arrange.armed.insert(lane);
                self.arm(lane, true);
            }
        }
        if self.view.arrange.armed.is_empty() && !auto_armed {
            self.status =
                "Arm a track to record (A): a group or a frozen track records nothing".into();
            return;
        }
        let lp = LoopState::of_room(self.mirror.song().room());
        let has = lp.has();
        self.record.rec = Some(Rec {
            from: self.playhead(),
            looped: (lp.on && has).then(|| {
                (
                    (lp.start * RATE).round() as u64,
                    (lp.end * RATE).round() as u64,
                )
            }),
            punch: (
                if lp.punch_in && has {
                    lp.start
                } else {
                    f64::NEG_INFINITY
                },
                if lp.punch_out && has {
                    lp.end
                } else {
                    f64::INFINITY
                },
            ),
        });
        self.record.started = false;
        self.record.start_writing();
        // Takes left from before are not this recording's.
        let _ = self.bridge.take_recordings();
        self.bridge.record(true);
        if !self.bridge.transport().playing {
            self.send_count_in();
            self.master.reset_heard();
            self.bridge.play();
        }
        self.status = if self.record.count_in > 0 {
            "Counting in…".into()
        } else {
            "Recording".into()
        };
    }

    /// app.js endRecording: the notes played become MIDI clips on the armed instrument tracks
    /// (or go into the clip underneath with overdub on), the audio takes clips (loop
    /// recording's passes takes on take lanes); the engine hands the takes out whole.
    fn end_recording(&mut self) {
        let Some(rec) = self.record.rec.take() else {
            return;
        };
        self.bridge.record(false);
        let to = self.playhead();
        self.land_midi(&rec, to);
        self.record.stop_writing();
        let takes = self.bridge.take_recordings();
        let note = self.bridge.take_note();
        let n = self.land_audio(takes, rec.looped);
        if let Some(note) = note {
            self.status = note;
        } else if n > 0 {
            // land_audio said what landed.
        } else if self.status == "Recording" || self.status.starts_with("Counting") {
            self.status = "Recording stopped".into();
        }
    }

    /// recordMidi: what was played on the armed instrument tracks from `rec.from` to `to`.
    fn land_midi(&mut self, rec: &Rec, to: f64) {
        let (lanes, _) = self.armed_split();
        let events = std::mem::take(&mut self.record.events);
        let controls = std::mem::take(&mut self.record.controls);
        let exprs = std::mem::take(&mut self.record.exprs);
        if lanes.is_empty() || (events.is_empty() && controls.is_empty()) {
            return;
        }
        let tm = self.tempo_map();
        let (s, e) = rec
            .looped
            .map_or((0.0, 0.0), |(a, b)| (a as f64 / RATE, b as f64 / RATE));
        let passes = notes::passes_of(
            &events,
            if rec.looped.is_some() { e } else { to },
            to,
            if rec.looped.is_some() { e - s } else { 0.0 },
        );
        let looped = rec.looped.is_some() && passes.len() > 1;
        let n_passes = passes.len();
        let notes = notes::punch_notes(passes.into_iter().flatten().collect(), rec.punch);
        let mut range = if looped {
            (rec.from.min(s), e)
        } else {
            (rec.from, to)
        };
        range = (range.0.max(rec.punch.0), range.1.min(rec.punch.1));
        if range.1 <= range.0 {
            return;
        }
        let b0 = tm.beat_at(range.0);
        let cc = if looped {
            Vec::new()
        } else {
            let kept: Vec<ControlEvent> = controls
                .into_iter()
                .filter(|c| c.t >= range.0 && c.t <= range.1)
                .collect();
            notes::lanes_from(&kept, |t| tm.beat_at(t) - b0)
        };
        if notes.is_empty() && cc.is_empty() {
            return;
        }
        let mut ccv = ripple_song::Obj::new();
        for (k, pts) in cc {
            ccv.insert(
                &k,
                Value::Arr(
                    pts.iter()
                        .map(|p| Value::Arr(vec![num(p[0]), num(p[1])]))
                        .collect(),
                ),
            );
        }
        let label = if looped {
            "Loop record MIDI"
        } else {
            "Record MIDI"
        };
        let cmd = obj(&[
            ("cmd", "recordMidi".into()),
            ("lanes", lanes_value(&lanes)),
            ("from", num(range.0)),
            ("to", num(range.1)),
            (
                "notes",
                notes_with(&notes, &mpe::attach_expression(&notes, &exprs, 0.0)),
            ),
            ("grid", num(self.record.grid())),
            ("merge", Value::Bool(self.record.overdub || looped)),
            ("name", "Recorded".into()),
            ("cc", Value::Obj(ccv)),
            ("label", label.into()),
        ]);
        match self.apply(cmd) {
            Ok(v) => {
                self.select_made(&v);
                self.status = if looped {
                    format!(
                        "Recorded {n_passes} passes, {} notes, into one clip",
                        notes.len()
                    )
                } else if self.record.overdub {
                    format!("Overdubbed {} notes", notes.len())
                } else {
                    format!("Recorded {} notes", notes.len())
                };
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Selects the clips a command answered (their ids).
    fn select_made(&mut self, v: &Value) {
        let mut ids = Vec::new();
        fn walk(v: &Value, ids: &mut Vec<String>) {
            match v {
                Value::Arr(a) => a.iter().for_each(|x| walk(x, ids)),
                Value::Obj(_) => {
                    if let Some(Value::Str(id)) = v.get("id") {
                        ids.push(id.clone());
                    }
                }
                _ => {}
            }
        }
        walk(v, &mut ids);
        if let Some(first) = ids.first() {
            self.view.arrange.sel.only(first);
            for id in &ids[1..] {
                self.view.arrange.sel.toggle(id);
            }
        }
    }

    /// Recorded audio kept with the song as 48 kHz 32-bit float WAV (`setFile`), handed to the
    /// engine and the clip painter as it is (no decoding): its media id and seconds.
    pub(crate) fn keep_audio(
        &mut self,
        left: Vec<f32>,
        right: Vec<f32>,
        cmds: &mut Vec<Value>,
    ) -> (String, f64) {
        let media = crate::browser::load::fresh_media(&self.song, "recording");
        let mono = left == right;
        let wav = if mono {
            crate::clips::peaks::wav_f32(RATE as u32, &[&left])
        } else {
            crate::clips::peaks::wav_f32(RATE as u32, &[&left, &right])
        };
        let seconds = ms(left.len() as f64 / RATE);
        cmds.push(obj(&[
            ("cmd", "setFile".into()),
            ("media", media.as_str().into()),
            (
                "file",
                obj(&[
                    ("mime", "audio/wav".into()),
                    ("data", crate::devices::plugin::base64(&wav).into()),
                ]),
            ),
        ]));
        self.clip_painter.add_recording(&media, &left, &right);
        self.bridge
            .add_media(&media, ripple_bridge::Audio { left, right });
        (media, seconds)
    }

    /// How many audio clips the song has (a new recording is named after the next).
    fn audio_clip_count(&self) -> usize {
        self.mirror
            .song()
            .items()
            .iter()
            .filter(|i| i.get("media").is_some() && matches!(i.get("lane"), Some(Value::Num(_))))
            .count()
    }

    /// song.js addRecordings: takes as clips, one undo step; with the loop on, a track that
    /// recorded two passes or more gets one recording with a take a pass (its take lanes
    /// shown), playing the last. How many clips landed.
    fn land_audio(&mut self, recs: Vec<Take>, looped: Option<(u64, u64)>) -> usize {
        let recs: Vec<Take> = recs
            .into_iter()
            .filter(|t| !t.audio.left.is_empty())
            .collect();
        if recs.is_empty() {
            return 0;
        }
        let (groups, plain) = match looped {
            Some((s, e)) => takes::split_passes(recs, s, e),
            None => (Vec::new(), recs),
        };
        let bpm = self.mirror.bpm();
        let count = self.audio_clip_count();
        let mut cmds = Vec::new();
        let mut adds = Vec::new();
        for (i, tk) in plain.into_iter().enumerate() {
            let at = ms(tk.start as f64 / RATE);
            let lane = tk.lane;
            let (media, seconds) = self.keep_audio(tk.audio.left, tk.audio.right, &mut cmds);
            adds.push(obj(&[
                ("cmd", "addClip".into()),
                ("lane", num(lane as f64)),
                ("at", num(at)),
                ("media", media.as_str().into()),
                ("mime", "audio/wav".into()),
                ("seconds", num(seconds)),
                ("takeName", "Take 1".into()),
                ("text", format!("Recording {}", count + i + 1).into()),
                ("warp", obj(&[("on", Value::Bool(true)), ("bpm", num(bpm))])),
            ]));
        }
        let plain_n = adds.len();
        let mut lanes_shown = Vec::new();
        for (i, g) in groups.into_iter().enumerate() {
            let mut list = Vec::new();
            for (k, (l, r)) in g.takes.into_iter().enumerate() {
                let (media, seconds) = self.keep_audio(l, r, &mut cmds);
                list.push(obj(&[
                    ("media", media.as_str().into()),
                    ("mime", "audio/wav".into()),
                    ("seconds", num(seconds)),
                    ("name", format!("Take {}", k + 1).into()),
                ]));
            }
            adds.push(obj(&[
                ("cmd", "addTakeGroup".into()),
                ("lane", num(g.lane as f64)),
                ("at", num(g.at as f64 / RATE)),
                ("takes", Value::Arr(list)),
                (
                    "text",
                    format!("Recording {}", count + plain_n + i + 1).into(),
                ),
                ("bpm", num(bpm)),
            ]));
            lanes_shown.push(g.lane);
        }
        let n = adds.len();
        let loops = !lanes_shown.is_empty();
        let first = cmds.len();
        cmds.extend(adds);
        for l in lanes_shown {
            cmds.push(obj(&[
                ("cmd", "setTrack".into()),
                ("lane", num(l as f64)),
                ("changes", obj(&[("takeLanes", Value::Bool(true))])),
            ]));
        }
        let label = if loops {
            "Loop record"
        } else if n > 1 {
            "Record takes"
        } else {
            "Record"
        };
        let cmd = obj(&[
            ("cmd", "batch".into()),
            ("cmds", Value::Arr(cmds)),
            ("label", label.into()),
        ]);
        match self.apply(cmd) {
            Ok(v) => {
                // The painter has the new recordings already: no need to read the song again.
                self.files_seen = self.files_count();
                if let Value::Arr(a) = &v {
                    let made: Vec<Value> = a.iter().skip(first).take(n).cloned().collect();
                    self.select_made(&Value::Arr(made));
                }
                self.status = if loops {
                    "Recorded takes: they show under the track (Ctrl+Alt+U). Drag across a take and press Enter to comp it".into()
                } else if n > 1 {
                    format!("Recorded {n} takes")
                } else {
                    "Recorded a take".into()
                };
                n
            }
            Err(e) => {
                self.status = format!("The takes couldn't be added: {e}");
                0
            }
        }
    }

    /// Ctrl+Alt+U: the selected track's take lanes shown or hidden (`setTrack takeLanes`).
    fn toggle_take_lanes(&mut self) {
        let lane = self.view.selected;
        let on = self
            .mirror
            .song()
            .room()
            .get("tracks")
            .and_then(Value::as_arr)
            .and_then(|ts| {
                ts.iter()
                    .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
            })
            .and_then(|t| t.get("takeLanes"))
            .is_some_and(|v| ripple_song::js::truthy(Some(v)));
        let has = self.mirror.song().items().iter().any(|i| {
            i.get("lane").and_then(Value::as_f64) == Some(lane as f64)
                && i.get("takes")
                    .and_then(Value::as_arr)
                    .is_some_and(|t| t.len() > 1)
        });
        if !on && !has {
            self.status = "No takes on this track yet: loop a range (Ctrl+L) and record over it (R) to make some".into();
            return;
        }
        let cmd = obj(&[
            ("cmd", "setTrack".into()),
            ("lane", num(lane as f64)),
            ("changes", obj(&[("takeLanes", Value::Bool(!on))])),
            (
                "label",
                if on {
                    "Hide take lanes"
                } else {
                    "Show take lanes"
                }
                .into(),
            ),
        ]);
        if let Err(e) = self.command(cmd) {
            self.status = e;
        }
    }

    // ---- MIDI ----

    /// The armed instrument tracks hear the keyboards (sent when they change).
    fn sync_targets(&mut self) {
        let (inst, _) = self.armed_split();
        if inst != self.record.targets {
            self.bridge.set_midi_targets(&inst);
            self.record.targets = inst;
        }
    }

    fn note_off(&mut self, pitch: u8, lanes: &[usize]) {
        for l in lanes {
            self.bridge.note(*l, pitch, 0.0, false);
        }
        let e = NoteEvent {
            p: pitch,
            v: 0,
            t: self.playhead(),
            w: (self.record.clock)(),
            id: 0,
        };
        let playing = self.bridge.transport().playing;
        self.record.note(e, playing, lanes.to_vec());
    }

    /// The computer keyboard (while on): its keys are notes on the armed instrument tracks
    /// (as midi-input.js key: Z X octave, C V velocity), taken out of the frame's input.
    fn computer_keys(&mut self, ctx: &egui::Context) {
        if !self.record.computer || ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut evs = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } = e
                else {
                    return true;
                };
                if modifiers.ctrl || modifiers.command || modifiers.alt {
                    return true;
                }
                let name = key.name();
                let ch = name.chars().next().filter(|_| name.len() == 1);
                let Some(ch) = ch else { return true };
                let note = notes::key_note(ch, 0).is_some();
                if !note && !"ZXCV".contains(ch) {
                    return true;
                }
                evs.push((*key, ch, *pressed, *repeat));
                false
            });
        });
        let lanes = self.record.targets.clone();
        let playing = self.bridge.transport().playing;
        for (key, ch, down, repeat) in evs {
            if down && repeat {
                continue;
            }
            let r = &mut self.record;
            if down {
                match ch {
                    'Z' => {
                        r.octave = r.octave.saturating_sub(12);
                        continue;
                    }
                    'X' => {
                        r.octave = (r.octave + 12).min(108);
                        continue;
                    }
                    'C' => {
                        r.velocity = r.velocity.saturating_sub(20).max(1);
                        continue;
                    }
                    'V' => {
                        r.velocity = (r.velocity + 20).min(127);
                        continue;
                    }
                    _ => {}
                }
            }
            let Some(pitch) = notes::key_note(ch, self.record.octave) else {
                continue;
            };
            if down {
                if self.record.held.iter().any(|h| h.key == key) {
                    continue;
                }
                let v = self.record.velocity;
                for l in &lanes {
                    self.bridge.note(*l, pitch, v as f32 / 127.0, false);
                }
                self.record.held.push(Held {
                    key,
                    pitch,
                    lanes: lanes.clone(),
                });
                let e = NoteEvent {
                    p: pitch,
                    v,
                    t: self.playhead(),
                    w: (self.record.clock)(),
                    id: 0,
                };
                self.record.note(e, playing, lanes.clone());
            } else if let Some(i) = self.record.held.iter().position(|h| h.key == key) {
                let h = self.record.held.remove(i);
                self.note_off(h.pitch, &h.lanes);
            }
        }
        if !lanes.is_empty() || !self.record.held.is_empty() {
            ctx.request_repaint();
        }
    }

    /// The keyboards' notes and controllers since the last frame, written down.
    fn midi_in(&mut self) {
        let got = self.bridge.take_midi();
        if got.is_empty() {
            return;
        }
        let tr = self.bridge.transport();
        let here = tr.position / RATE;
        let lanes = self.record.targets.clone();
        for m in got {
            // The controllers see it first (a mapped knob, a grid controller's pad): one they
            // take is not recorded (midi-input.js `nativeNote` / `nativeControl`).
            if ripple_bridge::ControlMsg::of_midi(&m).is_some_and(|c| self.controller_message(&c)) {
                continue;
            }
            match m.kind {
                MidiInKind::Note { pitch, velocity } => {
                    let e = NoteEvent {
                        p: pitch,
                        v: velocity,
                        t: if m.t.is_finite() { m.t } else { here },
                        w: m.wall,
                        id: self.mpe_id(m.channel),
                    };
                    self.record.note(e, tr.playing, lanes.clone());
                }
                MidiInKind::Control {
                    kind,
                    number,
                    value,
                } if kind < 3 => {
                    self.record.control(ControlEvent {
                        kind,
                        number,
                        value,
                        t: here,
                    });
                }
                // A note's own expression (MPE, polyphonic aftertouch): written into it.
                MidiInKind::Control {
                    kind,
                    number,
                    value,
                } => {
                    let id = self.mpe_id(m.channel);
                    self.record.expr(mpe::ExprEvent {
                        kind,
                        p: number,
                        value,
                        t: if m.t.is_finite() { m.t } else { here },
                        id,
                    });
                }
            }
        }
    }

    // ---- Every frame ----

    /// Every frame, before the keys: the keyboards, the computer keyboard, the MIDI targets,
    /// recording ending with the transport, slot recordings landing.
    pub(super) fn record_frame(&mut self, ctx: &egui::Context) {
        self.sync_targets();
        self.midi_in();
        self.computer_keys(ctx);
        let tr = self.bridge.transport();
        if self.record.rec.is_some() {
            if tr.playing {
                self.record.started = true;
                if !tr.counting && self.status.starts_with("Counting") {
                    self.status = "Recording".into();
                }
            } else if self.record.started {
                // Stopped: the recording ends as with Stop (app.js playStop).
                self.end_recording();
            }
            ctx.request_repaint();
        }
        if !self.record.slots.is_empty() {
            self.slots_tick(tr.playing);
            ctx.request_repaint();
        }
    }

    /// Records a knob's live move for Capture Automation (only while the song plays and
    /// nothing writes automation).
    pub(super) fn record_live(&mut self, target: &ripple_bridge::LiveTarget, v: f64) {
        let tr = self.bridge.transport();
        if !tr.playing || tr.recording {
            return;
        }
        if let Some((lane, key)) = autocap::key_of(target) {
            let w = (self.record.clock)();
            self.record
                .autocap
                .record(lane, key, v, tr.position / RATE, w);
        }
    }

    /// Ctrl+Alt+A: the moves of the last bars become automation, one undo step.
    fn capture_automation(&mut self) {
        let bars = self.record.autocap.bars;
        let window = bars as f64 * self.tempo_map().bar_length(self.playhead());
        let now = (self.record.clock)();
        let got = self.record.autocap.take(now, window);
        if got.is_empty() {
            self.status = format!("Nothing to capture: move knobs, faders or macros while the song plays (not recording); the last {bars} bars are kept");
            return;
        }
        let mut cmds = Vec::new();
        let version = self.mirror.version;
        for (lane, key, passes) in &got {
            let base = self
                .view
                .arrange
                .auto
                .points(self.mirror.song(), version, *lane, key);
            let mut pts: Vec<crate::automation::env::Point> = base.to_vec();
            let before = passes.first().and_then(|p| p.pts.first()).map(|p| p.1);
            for p in passes {
                pts = crate::automation::env::write_pass(&pts, &p.pts, key, p.t0, p.t1, before);
            }
            cmds.push(crate::automation::set_command(
                *lane,
                key,
                &pts,
                "Capture Automation",
            ));
        }
        let n = got.len();
        let cmd = obj(&[
            ("cmd", "batch".into()),
            ("cmds", Value::Arr(cmds)),
            ("label", "Capture Automation".into()),
        ]);
        match self.command(cmd) {
            Ok(()) => {
                self.status = format!(
                    "Captured the moves of {n} control{} as automation",
                    if n == 1 { "" } else { "s" }
                )
            }
            Err(e) => self.status = e,
        }
    }

    /// app.js captureMidi (Ctrl+Shift+C): what was just played on the armed tracks becomes a
    /// clip without having been recorded: where it was played while the transport ran (over
    /// the loop if it wrapped), or, played while stopped, a new loop at the playhead with its
    /// own tempo (the song's, when the song has no clips). In the Session View: into slots.
    fn capture_midi(&mut self) {
        let Some((got, playing)) = self.record.capture() else {
            self.status = "Nothing to capture: play some notes on an armed instrument track first (Ctrl+Shift+K plays the computer keyboard)".into();
            return;
        };
        let rows = self.mirror.tracks().to_vec();
        let mut lanes: Vec<usize> = Vec::new();
        for p in &got {
            for l in &p.lanes {
                if !lanes.contains(l) && rows.get(*l).is_some_and(|r| r.instrument) {
                    lanes.push(*l);
                }
            }
        }
        if lanes.is_empty() {
            let sel = self.view.selected;
            if rows.get(sel).is_some_and(|r| r.instrument) {
                lanes.push(sel);
            } else {
                self.status = "Capture MIDI needs an instrument track: arm one and play".into();
                return;
            }
        }
        let events: Vec<NoteEvent> = got.iter().map(|p| p.e).collect();
        let tm = self.tempo_map();
        let grid = self.record.grid();
        let lv = lanes_value(&lanes);
        let session = self.session.open;
        let from_scene = self.session.sel.scene as f64;
        if playing {
            let lp = LoopState::of_room(self.mirror.song().room());
            let last = events.last().map_or(0.0, |e| e.t);
            let passes = notes::passes_of(
                &events,
                if lp.on { lp.end } else { last },
                last,
                if lp.on { lp.end - lp.start } else { 0.0 },
            );
            let n_passes = passes.len();
            let notes: Vec<Note> = passes.into_iter().flatten().collect();
            if notes.is_empty() {
                self.status = "Nothing to capture".into();
                return;
            }
            let range = if lp.on && n_passes > 1 {
                (lp.start, lp.end)
            } else {
                let beats: Vec<(f64, f64)> = notes
                    .iter()
                    .map(|n| {
                        let b = tm.beat_at(n.t);
                        (b, tm.beat_at(n.t + n.d) - b)
                    })
                    .collect();
                let (a, b) = notes::captured_span(&beats, |b| self.bar_at_beat(b));
                (tm.time_at(a), tm.time_at(b))
            };
            let cmd = if session {
                obj(&[
                    ("cmd", "captureSlots".into()),
                    ("lanes", lv),
                    ("from", num(from_scene)),
                    ("notes", notes_value(&notes)),
                    ("at", num(range.0)),
                    ("to", num(range.1)),
                    ("grid", num(grid)),
                    ("label", "Capture MIDI".into()),
                ])
            } else {
                obj(&[
                    ("cmd", "recordMidi".into()),
                    ("lanes", lv),
                    ("from", num(range.0)),
                    ("to", num(range.1)),
                    ("notes", notes_value(&notes)),
                    ("grid", num(grid)),
                    ("merge", Value::Bool(self.record.overdub)),
                    ("name", "Captured".into()),
                    ("label", "Capture MIDI".into()),
                ])
            };
            self.captured(cmd, session, format!("Captured {} notes", notes.len()));
        } else {
            // Stopped: the phrase's own timing (a steady clock), its tempo found from it.
            let ons: Vec<f64> = events.iter().filter(|e| e.v > 0).map(|e| e.w).collect();
            let w0 = ons.iter().copied().fold(f64::INFINITY, f64::min);
            let w_end = events.iter().map(|e| e.w).fold(f64::NEG_INFINITY, f64::max);
            let steady: Vec<NoteEvent> =
                events.iter().map(|e| NoteEvent { t: e.w, ..*e }).collect();
            let played = notes::notes_from(&steady, w0, w_end);
            let quarters = ripple_song::time::bar_quarters(self.mirror.song().room().get("tempo"));
            let found = notes::detect_tempo(&ons, quarters);
            let empty = self.audio_clip_count() == 0
                && self
                    .mirror
                    .song()
                    .room()
                    .get("midi")
                    .and_then(Value::as_arr)
                    .is_none_or(|a| a.is_empty());
            let bpm = match found {
                Some((b, _)) if empty => b,
                _ => 60.0 / (tm.time_at(tm.beat_at(self.playhead()) + 1.0) - self.playhead()),
            };
            let beat = 60.0 / bpm;
            let notes = notes::quantize_beats(
                played
                    .iter()
                    .map(|n| Note {
                        t: n.t / beat,
                        d: (n.d / beat).max(1.0 / 64.0),
                        ..*n
                    })
                    .collect(),
                grid,
            );
            let last_on = (ons.iter().copied().fold(f64::NEG_INFINITY, f64::max) - w0) / beat;
            let gap = notes::onsets_gap(&ons) / beat;
            let bars = match found {
                Some((_, b)) if empty => b,
                _ => notes::bars_of((last_on + gap) * beat, bpm, quarters),
            };
            let n = notes.len();
            let set_bpm = empty && found.is_some();
            let cmd = if session {
                let mut cmds = Vec::new();
                if set_bpm {
                    cmds.push(obj(&[
                        ("cmd", "setTempo".into()),
                        ("changes", obj(&[("bpm", num(bpm))])),
                    ]));
                }
                cmds.push(obj(&[
                    ("cmd", "captureSlots".into()),
                    ("lanes", lv),
                    ("from", num(from_scene)),
                    ("notes", notes_value(&notes)),
                    ("beats", num(bars as f64 * quarters)),
                ]));
                obj(&[
                    ("cmd", "batch".into()),
                    ("cmds", Value::Arr(cmds)),
                    ("label", "Capture MIDI".into()),
                ])
            } else {
                let mut fields = vec![
                    ("cmd", Value::from("captureLoop")),
                    ("lanes", lv),
                    ("at", num(self.playhead())),
                    ("bars", num(bars as f64)),
                    ("notes", notes_value(&notes)),
                    ("label", "Capture MIDI".into()),
                ];
                if set_bpm {
                    fields.push(("bpm", num(bpm)));
                }
                obj(&fields)
            };
            let s = if bars > 1 { "s" } else { "" };
            let msg = if set_bpm {
                format!("Captured {n} notes at {bpm} bpm, {bars} bar{s}")
            } else {
                format!("Captured {n} notes, {bars} bar{s}")
            };
            self.captured(cmd, session, msg);
        }
    }

    /// The bar beat `b` is in: its first beat and its beats (the song's meters).
    fn bar_at_beat(&self, b: f64) -> (f64, f64) {
        let bar =
            crate::arrange::grid::Meter::of_room(self.mirror.song().room()).bar_at(b.max(0.0));
        (bar.b0, bar.beats)
    }

    /// A capture's command run; into slots, the slots made launch.
    fn captured(&mut self, cmd: Value, session: bool, msg: String) {
        match self.apply(cmd) {
            Ok(v) => {
                self.view.arrange.answered(&v);
                if session {
                    let made = match &v {
                        Value::Arr(a) if a.last().is_some_and(|x| matches!(x, Value::Arr(_))) => {
                            a.last().cloned().unwrap_or_default()
                        }
                        v => v.clone(),
                    };
                    let cells: Vec<(usize, usize)> = made
                        .as_arr()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| {
                                    Some((
                                        x.get("lane")?.as_f64()? as usize,
                                        x.get("row")?.as_f64()? as usize,
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if cells.is_empty() {
                        self.status = "Capture into a slot needs an instrument track".into();
                        return;
                    }
                    self.with_session(|s, cx, _| s.launch_cells(cx, &cells));
                    self.status = format!(
                        "{msg} into {}",
                        if cells.len() == 1 {
                            "a slot".to_string()
                        } else {
                            format!("{} slots", cells.len())
                        }
                    );
                } else {
                    self.select_made(&v);
                    self.status = msg;
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    // ---- Session slot recording (session.js recordSlots, landRecordings) ----

    /// Session Record: each armed track records into the selected scene's slot, or the next
    /// empty one below; pressed while slots record, they end.
    fn session_record(&mut self) {
        if !self.record.slots.is_empty() {
            let lanes: Vec<usize> = self.record.slots.iter().map(|r| r.lane).collect();
            for l in lanes {
                self.finish_slot(l);
            }
            return;
        }
        let armed: Vec<usize> = self.view.arrange.armed.iter().copied().collect();
        let rows = self.mirror.tracks().to_vec();
        let lanes: Vec<usize> = armed
            .into_iter()
            .filter(|l| rows.get(*l).is_some_and(|r| !r.group))
            .collect();
        if lanes.is_empty() {
            self.status = "Arm a track first (A), then Session Record records into its slot".into();
            return;
        }
        let m = self.session.model(&mut self.mirror);
        let from = self.session.sel.scene;
        let list: Vec<(usize, usize)> = lanes
            .iter()
            .filter_map(|l| {
                (from..m.scenes.len())
                    .find(|r| m.slot(*l, *r).is_none())
                    .map(|r| (*l, r))
            })
            .collect();
        if list.is_empty() {
            self.status = "No empty slot below the selected scene: insert one (Ctrl+I)".into();
            return;
        }
        self.record_slots(&list);
    }

    /// An empty slot's ■ pressed on an armed track (or Session Record): records into it; a
    /// slot already recording there ends.
    pub(super) fn record_slot(&mut self, lane: usize, row: usize) {
        if self.record.slots.iter().any(|r| r.lane == lane) {
            self.finish_slot(lane);
            return;
        }
        self.record_slots(&[(lane, row)]);
    }

    /// Armed tracks record into slots (empty ones) from the next line of the global
    /// quantisation; the tracks leave the arrangement as it starts.
    fn record_slots(&mut self, list: &[(usize, usize)]) {
        if self.record.rec.is_some() {
            self.status = "The arrangement is recording: stop it first (R)".into();
            return;
        }
        let m = self.session.model(&mut self.mirror);
        let rows = self.mirror.tracks().to_vec();
        let tr = self.bridge.transport();
        let lp = LoopState::of_room(self.mirror.song().room());
        let lp = lp
            .on
            .then(|| ((lp.start * RATE).round(), (lp.end * RATE).round()));
        let at = crate::session::clock::launch_at(tr.position, tr.playing, &m.quant, &m.meter, lp);
        // N7f: a record length ends it there, or (Takes) goes round it, a take per pass.
        self.session.rec.load(&self.prefs);
        let rec = self.session.rec;
        let len = crate::session::reclen::record_length(at, rec.bars, &m.meter);
        let passes = len.filter(|_| rec.takes);
        let mut any = false;
        for &(lane, row) in list {
            let ok = self.view.arrange.armed.contains(&lane)
                && rows.get(lane).is_some_and(|r| !r.group)
                && !self.record.slots.iter().any(|r| r.lane == lane)
                && m.slot(lane, row).is_none();
            let Some(sc) = m.scenes.get(row) else {
                continue;
            };
            if !ok {
                continue;
            }
            self.record.slots.push(SlotRec {
                lane,
                scene: sc.id.clone(),
                row,
                at,
                end: len.filter(|_| passes.is_none()).map(|l| at + l),
                midi: rows.get(lane).is_some_and(|r| r.instrument),
                pass: passes,
            });
            // The track leaves the arrangement (or its clip) as recording starts.
            self.bridge.launch_slot(lane, row, at);
            any = true;
        }
        if !any {
            return;
        }
        if !self.record.slot_engine {
            self.record.slot_engine = true;
            self.record.slot_takes.clear();
            if self.record.rec.is_none() {
                self.record.start_writing();
            }
            let _ = self.bridge.take_recordings();
            self.bridge.record(true);
        }
        if !tr.playing {
            self.master.reset_heard();
            self.bridge.play();
        }
        self.status = "Recording into the slot".into();
    }

    /// session.js finishRecording: a slot recording ends on the first line of the global
    /// quantisation a whole number of lines from its start (so it loops in time); one not
    /// begun yet is called off.
    fn finish_slot(&mut self, lane: usize) {
        let tr = self.bridge.transport();
        let m = self.session.model(&mut self.mirror);
        let Some(i) = self.record.slots.iter().position(|r| r.lane == lane) else {
            return;
        };
        let r = &mut self.record.slots[i];
        if r.end.is_some() {
            return;
        }
        let p = tr.position;
        if p < r.at as f64 {
            self.record.slots.remove(i);
            self.bridge.stop_slot(lane, p as u64);
            if self.record.slots.is_empty() {
                self.end_slot_engine();
            }
            return;
        }
        r.end = Some(slot_end(r.at, p, &m.quant, &m.meter));
    }

    fn end_slot_engine(&mut self) {
        if !self.record.slot_engine {
            return;
        }
        self.record.slot_engine = false;
        self.bridge.record(false);
        self.record.stop_writing();
    }

    /// Every frame while slots record: those whose end has passed land; the transport
    /// stopped, every one ends where it got to.
    fn slots_tick(&mut self, playing: bool) {
        let p = self.bridge.transport().position;
        let stopping = !playing
            && self
                .record
                .slots
                .iter()
                .any(|r| p > r.at as f64 || r.end.is_some());
        if stopping {
            let edge = p.round() as u64;
            self.record
                .slots
                .retain(|r| edge > r.at + 1 || r.end.is_some());
            for r in &mut self.record.slots {
                r.end = Some(r.end.unwrap_or(u64::MAX).min(edge));
            }
        }
        let due: Vec<SlotRec> = self
            .record
            .slots
            .iter()
            .filter(|r| {
                r.end
                    .is_some_and(|e| stopping || p >= e as f64 + 0.05 * RATE)
            })
            .cloned()
            .collect();
        if due.is_empty() {
            if self.record.slots.is_empty() {
                self.end_slot_engine();
            }
            return;
        }
        self.record.slots.retain(|r| !due.contains(r));
        let last = self.record.slots.is_empty();
        if last {
            // The engine's switch off first, so the takes come back whole.
            self.bridge.record(false);
            self.record.slot_engine = false;
        }
        let got = self.bridge.take_recordings();
        self.record.slot_takes.extend(got);
        let kept = self.record.slot_takes.clone();
        let events = self.record.events.clone();
        if last {
            self.record.slot_takes.clear();
            self.record.stop_writing();
        }
        self.land_slots(&due, &kept, &events, stopping);
    }

    /// Slot recordings as clips in their slots (one undo step), then each plays at once in
    /// its loop counted from where it began.
    fn land_slots(&mut self, due: &[SlotRec], kept: &[Take], events: &[NoteEvent], stopping: bool) {
        let tm = self.tempo_map();
        let beat_of = |f: u64| tm.beat_at(f as f64 / RATE);
        let count = self.slot_count();
        let mut cmds = Vec::new();
        let mut most = 0usize;
        let mut due = due.to_vec();
        for (i, r) in due.iter_mut().enumerate() {
            let mut end = r.end.unwrap_or(r.at);
            if end <= r.at {
                continue;
            }
            let name = format!("Recording {}", count + i + 1);
            // Loop recording: two passes or more are the slot's takes; one is a plain recording.
            let passes = r
                .pass
                .map(|len| takes::slot_passes(r.at, end, len, takes::SHORTEST))
                .unwrap_or_default();
            if passes.len() > 1 {
                most = most.max(passes.len());
                if r.midi {
                    let from = r.at as f64 / RATE;
                    let notes = notes::notes_from(events, from, end as f64 / RATE);
                    let xs = mpe::attach_expression(&notes, &self.record.exprs, from);
                    let list: Vec<Value> = passes
                        .iter()
                        .map(|p| obj(&[("from", num(p.from as f64)), ("to", num(p.to as f64))]))
                        .collect();
                    cmds.push(obj(&[
                        ("cmd", "recordSlot".into()),
                        ("lane", num(r.lane as f64)),
                        ("scene", r.scene.as_str().into()),
                        ("at", num(r.at as f64)),
                        ("end", num(end as f64)),
                        ("rate", num(RATE)),
                        ("notes", notes_with(&notes, &xs)),
                        ("name", name.as_str().into()),
                        ("passes", Value::Arr(list)),
                        ("pass", num(r.pass.unwrap_or(0) as f64)),
                        ("take", num(takes::played_pass(&passes) as f64)),
                    ]));
                } else {
                    let slot = self.passes_slot(r, end, &passes, kept, &name, &mut cmds);
                    cmds.push(obj(&[
                        ("cmd", "setSlot".into()),
                        ("lane", num(r.lane as f64)),
                        ("scene", r.scene.as_str().into()),
                        ("slot", slot),
                    ]));
                }
                continue;
            }
            if passes.len() == 1 && passes[0].full {
                end = passes[0].to;
                r.end = Some(end);
            }
            if r.midi {
                let from = r.at as f64 / RATE;
                let notes = notes::notes_from(events, from, end as f64 / RATE);
                let xs = mpe::attach_expression(&notes, &self.record.exprs, from);
                cmds.push(obj(&[
                    ("cmd", "recordSlot".into()),
                    ("lane", num(r.lane as f64)),
                    ("scene", r.scene.as_str().into()),
                    ("at", num(r.at as f64)),
                    ("end", num(end as f64)),
                    ("rate", num(RATE)),
                    ("notes", notes_with(&notes, &xs)),
                    ("name", name.as_str().into()),
                ]));
            } else {
                let (left, right) = takes::cut_takes(kept, r.lane, r.at, end);
                let lp = beat_of(end) - beat_of(r.at);
                let bpm = ms(60.0 / (tm.time_at(beat_of(r.at) + 1.0) - r.at as f64 / RATE));
                let (media, seconds) = self.keep_audio(left, right, &mut cmds);
                cmds.push(obj(&[
                    ("cmd", "setSlot".into()),
                    ("lane", num(r.lane as f64)),
                    ("scene", r.scene.as_str().into()),
                    (
                        "slot",
                        obj(&[
                            ("kind", "audio".into()),
                            ("media", media.as_str().into()),
                            ("name", name.as_str().into()),
                            ("seconds", num(seconds)),
                            ("offset", num(0.0)),
                            ("len", num(seconds)),
                            ("warp", obj(&[("on", Value::Bool(true)), ("bpm", num(bpm))])),
                            ("loop", num(lp)),
                        ]),
                    ),
                ]));
            }
        }
        if cmds.is_empty() {
            return;
        }
        let label = if most > 0 {
            "Loop record into slot"
        } else if due.len() > 1 {
            "Record into slots"
        } else {
            "Record into slot"
        };
        let cmd = obj(&[
            ("cmd", "batch".into()),
            ("cmds", Value::Arr(cmds)),
            ("label", label.into()),
        ]);
        if let Err(e) = self.apply(cmd) {
            self.status = e.to_string();
            return;
        }
        self.files_seen = self.files_count();
        self.status = if most > 0 {
            format!("Recorded {most} takes: the clip properties show them as lanes. Drag across a take to comp it")
        } else if due.len() > 1 {
            format!("Recorded into {} slots", due.len())
        } else {
            "Recorded into the slot".into()
        };
        if stopping {
            return;
        }
        // Each plays from where the recording ended, its loop counted from where it began.
        for r in &due {
            let (Some(end), at) = (r.end, r.at) else {
                continue;
            };
            self.bridge.launch_slot_from(r.lane, r.row, end, Some(at));
        }
    }

    /// session.js passesSlot: an audio slot recording's passes as a slot with a take each,
    /// playing the last full pass (what was played after it was stopped left out).
    fn passes_slot(
        &mut self,
        r: &SlotRec,
        end: u64,
        passes: &[takes::Pass],
        kept: &[Take],
        name: &str,
        cmds: &mut Vec<Value>,
    ) -> Value {
        let tm = self.tempo_map();
        let len = r.pass.unwrap_or(0);
        let lp = tm.beat_at((r.at + len) as f64 / RATE) - tm.beat_at(r.at as f64 / RATE);
        let bpm =
            ms(60.0 / (tm.time_at(tm.beat_at(r.at as f64 / RATE) + 1.0) - r.at as f64 / RATE));
        let k = takes::played_pass(passes);
        let mut list = Vec::new();
        for (j, ps) in passes.iter().enumerate() {
            let (mut left, mut right) = takes::cut_takes(kept, r.lane, ps.from, ps.to.min(end));
            left.resize(len as usize, 0.0);
            right.resize(len as usize, 0.0);
            let (media, seconds) = self.keep_audio(left, right, cmds);
            list.push((
                format!("t{}", j + 1),
                format!("Take {}", j + 1),
                media,
                seconds,
            ));
        }
        let (id, _, media, seconds) = list[k].clone();
        let takes_v: Vec<Value> = list
            .iter()
            .map(|(id, n, m, s)| {
                obj(&[
                    ("id", id.as_str().into()),
                    ("name", n.as_str().into()),
                    ("media", m.as_str().into()),
                    ("seconds", num(*s)),
                ])
            })
            .collect();
        obj(&[
            ("kind", "audio".into()),
            ("media", media.as_str().into()),
            ("name", name.into()),
            ("seconds", num(seconds)),
            ("offset", num(0.0)),
            ("len", num(seconds)),
            ("loop", num(lp)),
            ("warp", obj(&[("on", Value::Bool(true)), ("bpm", num(bpm))])),
            ("takes", Value::Arr(takes_v)),
            (
                "comp",
                Value::Arr(vec![obj(&[
                    ("from", num(0.0)),
                    ("to", num(seconds)),
                    ("take", id.as_str().into()),
                ])]),
            ),
        ])
    }

    /// How many slots the song's session holds (a recording is named after the next).
    fn slot_count(&mut self) -> usize {
        let m = self.session.model(&mut self.mirror);
        m.slots
            .values()
            .map(|v| v.iter().filter(|s| s.is_some()).count())
            .sum()
    }

    // ---- The transport bar ----

    /// Record, the count-in, MIDI overdub, the record quantisation and Capture MIDI, after
    /// Play and Stop (the page's #rec, #countin, #overdub, #rec-quant, #capture).
    pub(super) fn record_buttons(&mut self, ui: &mut Ui) {
        let on = self.record.rec.is_some() || !self.record.slots.is_empty();
        let r = icon_button(ui, Icon::Record, "Record", on, true);
        crate::help::lessons::spot(ui, "record", r.rect);
        if r.clicked() {
            self.run("record");
        }
        // N7d: each gives way to the ⋯ menu when the bar is short of room.
        self.fold_item(ui, "countin", |w, ui| {
            let label = w.record.count_in_label();
            let b =
                crate::widgets::toggle(ui, "Count-in", &label, w.record.count_in > 0, t::ACCENT)
                    .on_hover_text("Count-in: none, 1 bar, 2 bars (Shift+C)");
            if b.clicked() {
                w.run("countin");
            }
        });
        self.fold_item(ui, "overdub", |w, ui| {
            let b = crate::widgets::toggle(
                ui,
                "MIDI Arrangement Overdub",
                "OVR",
                w.record.overdub,
                t::ACCENT,
            )
            .on_hover_text("MIDI Arrangement Overdub: recording over a MIDI clip adds to it");
            if b.clicked() {
                w.run("midi-overdub");
            }
        });
        self.fold_item(ui, "rec-quant", |w, ui| {
            let q = notes::REC_QUANTS[w.record.rec_quant].0;
            let text = if q == "none" {
                "Rec Q off".to_string()
            } else {
                format!("Rec {q}")
            };
            let b = crate::widgets::toggle(
                ui,
                "Record quantisation",
                &text,
                w.record.rec_quant > 0,
                t::ACCENT,
            )
            .on_hover_text(
                "Record quantisation: recorded notes' starts on this grid (click for the next)",
            );
            if b.clicked() {
                w.record.rec_quant = (w.record.rec_quant + 1) % notes::REC_QUANTS.len();
            }
        });
        self.fold_item(ui, "capture", |w, ui| {
            if icon_button(ui, Icon::Capture, "Capture MIDI", false, true).clicked() {
                w.run("capture-midi");
            }
        });
    }
}

/// session.js recordEndAt: a slot recording begun on frame `start`, asked to end at `now`:
/// the first line of the quantisation a whole number of lines from `start` (none: at `now`).
pub fn slot_end(start: u64, now: f64, quant: &str, m: &crate::arrange::grid::Meter) -> u64 {
    let bar = crate::session::clock::bar_beats(m);
    let Some(q) = crate::session::clock::quant_beats(quant, bar) else {
        return (start + 1).max(now.round() as u64);
    };
    let b0 = m.map.beat_at(start as f64 / RATE);
    let b = m.map.beat_at(now / RATE);
    let k = ((b - b0) / q - 1e-9).ceil().max(1.0);
    (m.map.time_at(b0 + k * q) * RATE).round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_recording_ends_a_whole_number_of_lines_from_its_start() {
        let m = crate::arrange::grid::Meter::of_room(&Value::Null);
        // 120 bpm, a bar of 4: a bar is 2 s, 96,000 frames.
        assert_eq!(slot_end(0, 50_000.0, "1", &m), 96_000);
        assert_eq!(slot_end(0, 200_000.0, "1", &m), 288_000);
        assert_eq!(slot_end(0, 12_345.0, "none", &m), 12_345);
    }

    #[test]
    fn notes_are_written_as_the_song_takes_them() {
        let v = notes_value(&[Note {
            p: 60,
            t: 0.5,
            d: 0.25,
            v: 100,
            id: 0,
        }]);
        assert_eq!(v.as_arr().map(|a| a.len()), Some(1));
        assert!(crate::record::USABLE.contains(&"record"));
    }
}
