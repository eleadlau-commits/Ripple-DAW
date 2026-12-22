//! MIDI keyboards straight into the engine, in the desktop app: every MIDI input is opened
//! here (WinMM, through `midir`), and note-ons and -offs go to the engine's live notes on their
//! own queue ([`ripple_engine::LiveInput`]), each stamped with the engine frame it is heard on.
//! That frame comes from the message's timestamp against the audio clock
//! ([`audio::AudioClock`]): every note is heard one audio block after it was played, the same
//! delay for all, on its own frame, whatever the page or the UI thread is doing.
//!
//! Controllers (CCs, pitch bend, channel pressure) go the same way, and the page is told each
//! one too, for MIDI mapping (`on_control`). A controller or note the page has mapped to one of
//! its controls (the `midimapped` message) moves that control only: it is not played.
//!
//! MPE controllers and polyphonic aftertouch ([`crate::mpe`]): each note's own bend, slide and
//! pressure go to the tracks that note went to, as per-note events, and the page is told them
//! (`on_control`, numbered by the pitch) to record them into the note.
//!
//! The page still says which tracks hear the keyboard (the `miditargets` message: armed
//! instrument tracks); it is told each note played, for recording and mapping (`on_note`).

use crate::audio::{self, ClockPoint};
use crate::mpe::{Action, Mpe};
use ripple_engine::{bend_value, EventKind, LiveInput, LiveNote, SAMPLE_RATE};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What a MIDI message is, of what Ripple takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Message {
    /// A note-on or -off: velocity 0 for an off.
    Note { pitch: u8, velocity: u8 },
    /// A controller: `value` in the kind's range (a CC's and pressure's 0..1, a bend's -1..1).
    Control {
        kind: EventKind,
        number: u8,
        value: f32,
    },
}

/// A MIDI message's channel (0..15) and what it is.
pub fn parse(msg: &[u8]) -> Option<(u8, Message)> {
    let (&status, rest) = msg.split_first()?;
    let (&d1, rest) = rest.split_first()?;
    let d2 = rest.first().copied().unwrap_or(0);
    if d1 >= 128 || d2 >= 128 {
        return None;
    }
    let channel = status & 0x0f;
    let m = match status & 0xf0 {
        0x90 => Message::Note {
            pitch: d1,
            velocity: d2,
        },
        0x80 => Message::Note {
            pitch: d1,
            velocity: 0,
        },
        0xb0 if rest.is_empty() => return None,
        0xb0 => Message::Control {
            kind: EventKind::Cc,
            number: d1,
            value: d2 as f32 / 127.0,
        },
        0xe0 if rest.is_empty() => return None,
        0xe0 => Message::Control {
            kind: EventKind::Bend,
            number: 0,
            value: bend_value(d1, d2),
        },
        0xd0 => Message::Control {
            kind: EventKind::Pressure,
            number: 0,
            value: d1 as f32 / 127.0,
        },
        _ => return None,
    };
    Some((channel, m))
}

/// What a mapping listens to: a CC, a note or pitch bend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapKind {
    Cc,
    Note,
    Bend,
}

/// One message the page has mapped to a control: of a kind, on a channel (0..15, or -1 for
/// any), a number (a CC's or a note's; none for a bend), from a device (by its name; none for
/// any).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct MapEntry {
    #[serde(rename = "type")]
    pub kind: MapKind,
    #[serde(default = "any_channel")]
    pub channel: i8,
    #[serde(default)]
    pub number: u8,
    #[serde(default)]
    pub device: Option<String>,
}

fn any_channel() -> i8 {
    -1
}

impl MapEntry {
    /// Whether it hears a message of `kind` and `number` on `channel` from `device`.
    pub fn hears(&self, device: &str, channel: u8, kind: MapKind, number: u8) -> bool {
        self.kind == kind
            && (kind == MapKind::Bend || self.number == number)
            && (self.channel < 0 || self.channel as u8 == channel)
            && self.device.as_deref().is_none_or(|d| d == device)
    }
}

/// The messages the page has mapped to its controls: they move those and are not played.
/// Only the mapped device, channel and number: mapping CC 1 on one keyboard's channel 1 leaves
/// the mod wheel on every other channel and keyboard playing. Set from the UI thread, read in
/// the inputs' callbacks (never on the audio thread).
#[derive(Debug, Default)]
pub struct Mapped {
    entries: std::sync::RwLock<Vec<MapEntry>>,
    /// The page's MPE setting (`midimpe`): member channels are notes' own expression.
    pub mpe: AtomicBool,
}

impl Mapped {
    /// From the page's old message: CCs and notes on any channel and device.
    pub fn set(&self, ccs: &[u8], notes: &[u8]) {
        let entry = |kind, number| MapEntry {
            kind,
            channel: -1,
            number,
            device: None,
        };
        self.set_entries(
            ccs.iter()
                .map(|&n| entry(MapKind::Cc, n))
                .chain(notes.iter().map(|&n| entry(MapKind::Note, n)))
                .filter(|e| e.number < 128)
                .collect(),
        );
    }

    pub fn set_entries(&self, list: Vec<MapEntry>) {
        if let Ok(mut e) = self.entries.write() {
            *e = list;
        }
    }

    /// Whether a message is mapped.
    pub fn hears(&self, device: &str, channel: u8, kind: MapKind, number: u8) -> bool {
        self.entries
            .read()
            .is_ok_and(|e| e.iter().any(|m| m.hears(device, channel, kind, number)))
    }

    pub fn cc(&self, device: &str, channel: u8, number: u8) -> bool {
        number < 128 && self.hears(device, channel, MapKind::Cc, number)
    }

    pub fn note(&self, device: &str, channel: u8, pitch: u8) -> bool {
        pitch < 128 && self.hears(device, channel, MapKind::Note, pitch)
    }
}

/// How far a timestamp clock may drift against the system's, parts per million, before
/// [`StampMap`] follows it.
const DRIFT_PPM: i128 = 200;

/// Maps one input's timestamps (microseconds from when it was opened) onto [`audio::now_ns`].
/// A message can't arrive before it was played, so the offset is the smallest arrival
/// delay seen: the fastest message defines it, and slower ones keep their own timestamps
/// rather than the moment they happened to arrive. It may grow slowly, for clock drift.
#[derive(Debug, Default, Clone)]
pub struct StampMap {
    offset: Option<i128>,
    last_ns: u64,
}

impl StampMap {
    /// When a message stamped `stamp_us` that arrived at `now_ns` was played, as [`audio::now_ns`].
    pub fn map(&mut self, stamp_us: u64, now_ns: u64) -> u64 {
        let stamp = stamp_us as i128 * 1000;
        let seen = now_ns as i128 - stamp;
        let offset = match self.offset {
            Some(o) => {
                let slack = (now_ns.saturating_sub(self.last_ns) as i128) * DRIFT_PPM / 1_000_000;
                seen.min(o + slack)
            }
            None => seen,
        };
        self.offset = Some(offset);
        self.last_ns = now_ns;
        (stamp + offset).clamp(0, now_ns as i128) as u64
    }
}

/// The engine frame a message played at `played_ns` is heard on: a block after the audio
/// callback that was running then would have it, so every note gets the same delay. Never
/// before the block after the last callback (that one is under way), and never more than two
/// blocks after it: when callbacks stall (a buffer change, a driver reset) the engine clock
/// stands still, and a note stamped by the wall clock would otherwise wait that long after
/// they resume.
pub fn frame_for(played_ns: u64, clock: &ClockPoint) -> u64 {
    let since = played_ns as i128 - clock.ns as i128;
    let frames = since * SAMPLE_RATE as i128 / 1_000_000_000;
    let next = clock.frame + clock.block as u64;
    frames.clamp(0, 2 * clock.block as i128) as u64 + next
}

/// Where on the timeline the engine frame `at` falls, in seconds, for recording.
pub fn timeline_seconds(at: u64, clock: &ClockPoint) -> f64 {
    let ahead = if clock.rolling {
        at.saturating_sub(clock.frame)
    } else {
        0
    };
    (clock.position + ahead) as f64 / SAMPLE_RATE as f64
}

/// Where on the timeline a message played at `played_ns` is written down, seconds, for
/// recording: where [`frame_for`] puts it had it arrived at once. One that arrived late (a busy
/// USB stack, delivered after the next callback began) can only sound from the next block, but
/// its timestamp still says where it was played, and the recording keeps that (found by the
/// simulated keyboard test, `tests/sim_midi.rs`: up to a block late otherwise).
pub fn record_seconds(played_ns: u64, clock: &ClockPoint) -> f64 {
    if !clock.rolling {
        return clock.position as f64 / SAMPLE_RATE as f64;
    }
    let since = played_ns as i128 - clock.ns as i128;
    let frames = (since * SAMPLE_RATE as i128 / 1_000_000_000)
        .clamp(-(SAMPLE_RATE as i128), 2 * clock.block as i128)
        + clock.block as i128;
    (clock.position as i128 + frames).max(0) as f64 / SAMPLE_RATE as f64
}

/// Which tracks each held note went to, so its note-off follows it there even if the tracks
/// that listen change while it is held.
#[derive(Debug, Clone)]
pub struct Router {
    held: [Tracks; 128],
    /// The MPE channels (bit `channel`, plus one) holding each pitch: one finger's note-off
    /// leaves the others' notes sounding (M21 referee bug 3).
    fingers: [u32; 128],
    /// The tracks the sustain pedal went down on.
    pedal: Tracks,
}

impl Default for Router {
    fn default() -> Self {
        Self {
            held: [Tracks::default(); 128],
            fingers: [0; 128],
            pedal: Tracks::default(),
        }
    }
}

impl Router {
    /// The tracks a controller goes to: those listening; the sustain pedal coming up also goes
    /// wherever it went down, so no note hangs where the listening tracks changed meanwhile.
    pub fn route_control(
        &mut self,
        kind: EventKind,
        number: u8,
        value: f32,
        targets: Tracks,
        mut out: impl FnMut(usize),
    ) {
        let mut to = targets;
        if kind == EventKind::Cc && number == 64 {
            if value >= 0.5 {
                self.pedal = self.pedal.or(targets);
            } else {
                to = to.or(std::mem::take(&mut self.pedal));
            }
        }
        for t in to.iter() {
            out(t);
        }
    }

    /// The tracks a held note went to (none once it is let go).
    pub fn held(&self, pitch: u8) -> Tracks {
        self.held[pitch as usize & 127]
    }

    /// The (track, velocity) pairs a note becomes, given the tracks listening (`targets`, one
    /// bit per track): a note-on goes to them (ending the same pitch first where it still
    /// sounds), a note-off to where its note-on went.
    pub fn route(&mut self, pitch: u8, velocity: u8, targets: Tracks, out: impl FnMut(usize, f32)) {
        self.route_channel(pitch, velocity, 0, targets, out)
    }

    /// [`Router::route`] for a note on MPE channel `channel` (plus one; 0: none, as `route`).
    /// A note-on on a channel ends only that channel's note on the pitch; a note-off goes
    /// where the pitch was sent, and the pitch is let go once its last channel lifts.
    pub fn route_channel(
        &mut self,
        pitch: u8,
        velocity: u8,
        channel: u8,
        targets: Tracks,
        mut out: impl FnMut(usize, f32),
    ) {
        let p = pitch as usize & 127;
        if channel > 0 {
            let bit = 1u32 << (channel & 31);
            let had = self.fingers[p] & bit != 0;
            if had {
                // Its own channel's note ends (a note-on again, or its note-off).
                for t in self.held[p].iter() {
                    out(t, 0.0);
                }
                self.fingers[p] &= !bit;
            }
            if velocity > 0 {
                self.fingers[p] |= bit;
                self.held[p] = self.held[p].or(targets);
                for t in targets.iter() {
                    out(t, velocity as f32 / 127.0);
                }
            } else if self.fingers[p] == 0 {
                self.held[p] = Tracks::default();
            }
            return;
        }
        let held = std::mem::take(&mut self.held[p]);
        for t in held.iter() {
            out(t, 0.0);
        }
        if velocity > 0 {
            self.held[p] = targets;
            for t in targets.iter() {
                out(t, velocity as f32 / 127.0);
            }
        }
    }
}

/// The most tracks the keyboard can play at once (the page's `MAX_TRACKS`).
pub const MIDI_TRACKS: usize = 512;
const WORDS: usize = MIDI_TRACKS / 64;

/// A set of tracks, one bit each (tracks 0..[`MIDI_TRACKS`]); copied, never allocated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tracks([u64; WORDS]);

impl Tracks {
    pub fn or(self, other: Tracks) -> Tracks {
        let mut out = self;
        for (a, b) in out.0.iter_mut().zip(other.0) {
            *a |= b;
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&w| w == 0)
    }

    /// The tracks in it, lowest first.
    pub fn iter(self) -> impl Iterator<Item = usize> {
        self.0.into_iter().enumerate().flat_map(|(i, mut w)| {
            std::iter::from_fn(move || {
                if w == 0 {
                    return None;
                }
                let t = w.trailing_zeros() as usize;
                w &= w - 1;
                Some(i * 64 + t)
            })
        })
    }
}

/// [`Tracks`] shared between the page's thread and the MIDI callbacks, without a lock.
#[derive(Debug, Default)]
pub struct SharedTracks([AtomicU64; WORDS]);

impl SharedTracks {
    pub fn load(&self) -> Tracks {
        Tracks(std::array::from_fn(|i| self.0[i].load(Ordering::Relaxed)))
    }

    pub fn store(&self, t: Tracks) {
        for (a, w) in self.0.iter().zip(t.0) {
            a.store(w, Ordering::Relaxed);
        }
    }
}

/// The tracks listening to the keyboard (those past [`MIDI_TRACKS`] left out).
pub fn targets_mask(tracks: &[usize]) -> Tracks {
    let mut out = Tracks::default();
    for &t in tracks.iter().filter(|&&t| t < MIDI_TRACKS) {
        out.0[t / 64] |= 1 << (t % 64);
    }
    out
}

/// Told of each note played: the device's name, channel (0..15), pitch, velocity (0..127, 0
/// for an off) and where on the timeline it lands, seconds.
pub type OnNote = Box<dyn FnMut(&str, u8, u8, u8, f64) + Send>;

/// Told of each controller moved, for MIDI mapping: the device's name, channel (0..15), kind,
/// number (a CC's) and value (in the kind's range).
pub type OnControl = Box<dyn FnMut(&str, u8, EventKind, u8, f32) + Send>;

/// Told of each MIDI clock message (tick, start, continue, stop, song position): the device's
/// name, the message, and when it was played ([`audio::now_ns`]), for the page to follow.
pub type OnClock = Box<dyn FnMut(&str, &[u8], u64) + Send>;

/// Whether a message is one MIDI clock is made of.
pub fn is_clock(msg: &[u8]) -> bool {
    matches!(msg.first(), Some(0xf8 | 0xfa | 0xfb | 0xfc | 0xf2))
}

/// What the inputs' callbacks share.
struct State {
    on_clock: Option<OnClock>,
    live: LiveInput,
    router: Router,
    targets: Arc<SharedTracks>,
    mapped: Arc<Mapped>,
    clock: Arc<audio::Shared>,
    on_note: OnNote,
    on_control: OnControl,
    /// Each device's MPE state, by its name.
    mpe: Vec<(String, Mpe)>,
    /// Grid controllers' pads played as notes ([`crate::surface`]).
    pads: Option<Arc<crate::surface::Pads>>,
}

impl State {
    fn handle(&mut self, device: &str, map: &mut StampMap, stamp_us: u64, now_ns: u64, msg: &[u8]) {
        if is_clock(msg) {
            let played = map.map(stamp_us, now_ns);
            if let Some(f) = self.on_clock.as_mut() {
                f(device, msg, played);
            }
            return;
        }
        let Some((channel, _)) = channel_message(msg) else {
            return;
        };
        let played = map.map(stamp_us, now_ns);
        let clock = self.clock.clock.read().unwrap_or(ClockPoint {
            ns: now_ns,
            ..Default::default()
        });
        let at = frame_for(played, &clock);
        let on = self.mapped.mpe.load(Ordering::Relaxed);
        let i = match self.mpe.iter().position(|(d, _)| d == device) {
            Some(i) => i,
            None => {
                self.mpe.push((device.to_string(), Mpe::default()));
                self.mpe.len() - 1
            }
        };
        let (status, d1, d2) = (msg[0], msg[1], msg.get(2).copied().unwrap_or(0));
        // What the message becomes (a few actions at most: a note-on and its expression).
        let mut acts = [None; 4];
        let mut n = 0;
        self.mpe[i].1.feed(status, d1, d2, on, |a| {
            if n < acts.len() {
                acts[n] = Some(a);
                n += 1;
            }
        });
        for a in acts.into_iter().flatten() {
            self.act(device, channel, a, at, played, &clock);
        }
    }

    fn act(
        &mut self,
        device: &str,
        channel: u8,
        a: Action,
        at: u64,
        played: u64,
        clock: &ClockPoint,
    ) {
        let live = &mut self.live;
        let targets = self.targets.load();
        match a {
            Action::Note {
                pitch,
                velocity,
                channel: id,
            } => {
                // A grid controller's pad: the note it stands for, on its tracks; the page hears
                // the press (its light) and the note (to record it).
                if let Some(p) = self
                    .pads
                    .as_ref()
                    .and_then(|p| p.press(device, pitch, velocity))
                {
                    self.router
                        .route_channel(p.pitch, velocity, 0, p.tracks, |track, v| {
                            live.send(LiveNote {
                                track,
                                pitch: p.pitch,
                                velocity: v,
                                at,
                                kind: EventKind::Note,
                                channel: 0,
                            });
                        });
                    let t = record_seconds(played, clock);
                    (self.on_note)(device, channel, pitch, velocity, t);
                    let named = format!("{device}{}", crate::surface::PADS_SUFFIX);
                    (self.on_note)(&named, channel, p.pitch, velocity, t);
                    return;
                }
                // A mapped note presses its control; a note-off still ends one held from before.
                let targets = if self.mapped.note(device, channel, pitch) {
                    Tracks::default()
                } else {
                    targets
                };
                self.router
                    .route_channel(pitch, velocity, id, targets, |track, v| {
                        live.send(LiveNote {
                            track,
                            pitch,
                            velocity: v,
                            at,
                            kind: EventKind::Note,
                            channel: id,
                        });
                    });
                (self.on_note)(
                    device,
                    channel,
                    pitch,
                    velocity,
                    record_seconds(played, clock),
                );
            }
            Action::Control {
                kind,
                number,
                value,
            } => {
                let mapped = match kind {
                    EventKind::Cc => self.mapped.cc(device, channel, number),
                    EventKind::Bend => self.mapped.hears(device, channel, MapKind::Bend, 0),
                    _ => false,
                };
                if !mapped {
                    self.router
                        .route_control(kind, number, value, targets, |track| {
                            live.send(LiveNote {
                                track,
                                pitch: number,
                                velocity: value,
                                at,
                                kind,
                                channel: 0,
                            });
                        });
                }
                (self.on_control)(device, channel, kind, number, value);
            }
            Action::Expr {
                kind,
                pitch,
                value,
                channel: id,
            } => {
                // A grid controller's pad held down (Push's pad pressure): the note it plays.
                let pitch = self
                    .pads
                    .as_ref()
                    .and_then(|p| p.held_note(device, pitch))
                    .unwrap_or(pitch);
                // To where the note went, whatever listens now.
                for track in self.router.held(pitch).iter() {
                    live.send(LiveNote {
                        track,
                        pitch,
                        velocity: value,
                        at,
                        kind,
                        channel: id,
                    });
                }
                (self.on_control)(device, channel, kind, pitch, value);
            }
        }
    }
}

/// A channel message's channel and status kind (0x80..0xe0), its data bytes in range; None
/// for anything else (system messages, running status, a short message).
fn channel_message(msg: &[u8]) -> Option<(u8, u8)> {
    let (&status, rest) = msg.split_first()?;
    if !(0x80..0xf0).contains(&status) {
        return None;
    }
    let kind = status & 0xf0;
    let need = if matches!(kind, 0xc0 | 0xd0) { 1 } else { 2 };
    if rest.len() < need || rest[..need].iter().any(|&b| b >= 128) {
        return None;
    }
    Some((status & 0x0f, kind))
}

/// The open MIDI inputs.
pub struct MidiInputs {
    state: Arc<Mutex<State>>,
    names: Vec<String>,
    /// Every input there is (open or not), as last looked for.
    all: Vec<String>,
    /// The inputs switched off (the first-run flow's choice, kept by the app).
    off: Vec<String>,
    #[cfg(windows)]
    conns: Vec<midir::MidiInputConnection<StampMap>>,
}

impl MidiInputs {
    /// Ready to open inputs ([`MidiInputs::refresh`]): notes and controllers go to `live`, on
    /// the tracks in `targets` (but not those in `mapped`), timed against `clock` (the audio
    /// callbacks').
    pub fn new(
        live: LiveInput,
        targets: Arc<SharedTracks>,
        mapped: Arc<Mapped>,
        clock: Arc<audio::Shared>,
        on_note: OnNote,
        on_control: OnControl,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                on_clock: None,
                live,
                router: Router::default(),
                targets,
                mapped,
                clock,
                on_note,
                on_control,
                mpe: Vec::new(),
                pads: None,
            })),
            names: Vec::new(),
            all: Vec::new(),
            off: Vec::new(),
            #[cfg(windows)]
            conns: Vec::new(),
        }
    }

    /// Switches the inputs named in `off` off and every other on; they open again at the next
    /// [`MidiInputs::refresh`].
    pub fn set_off(&mut self, off: Vec<String>) {
        if off != self.off {
            self.off = off;
            self.all.clear(); // the next refresh opens them afresh
        }
    }

    /// Every input there is, open or not.
    pub fn inputs(&self) -> &[String] {
        &self.all
    }

    /// The inputs switched off.
    pub fn off(&self) -> &[String] {
        &self.off
    }

    /// Where MIDI clock from the inputs goes (it is not played).
    pub fn on_clock(&self, f: OnClock) {
        if let Ok(mut s) = self.state.lock() {
            s.on_clock = Some(f);
        }
    }

    /// Where grid controllers' pads are looked up ([`crate::surface`]; the backend's
    /// [`crate::Backend::surface_pads`]).
    pub fn set_pads(&self, pads: Arc<crate::surface::Pads>) {
        if let Ok(mut s) = self.state.lock() {
            s.pads = Some(pads);
        }
    }

    /// Whether MPE is on for any input: the setting, or a controller that configured itself.
    pub fn mpe(&self) -> bool {
        self.state.lock().is_ok_and(|s| {
            s.mapped.mpe.load(Ordering::Relaxed) || s.mpe.iter().any(|(_, m)| m.configured)
        })
    }

    /// How many inputs are open.
    pub fn count(&self) -> usize {
        self.names.len()
    }

    /// Handles one message as an input's callback does (`map` is that input's, `device` its
    /// name).
    pub fn feed(&self, device: &str, map: &mut StampMap, stamp_us: u64, now_ns: u64, msg: &[u8]) {
        if let Ok(mut s) = self.state.lock() {
            s.handle(device, map, stamp_us, now_ns, msg);
        }
    }

    /// Opens every MIDI input there is but those switched off, again if the list changed (a keyboard plugged in or
    /// out); returns how many are open, or an error if there is no MIDI at all. Call it now and
    /// then from the UI thread.
    #[cfg(windows)]
    pub fn refresh(&mut self) -> Result<usize, String> {
        let probe = midir::MidiInput::new("Ripple Workspace").map_err(|e| e.to_string())?;
        let ports = probe.ports();
        let names: Vec<String> = ports
            .iter()
            .map(|p| probe.port_name(p).unwrap_or_default())
            .collect();
        if names == self.all {
            return Ok(self.count());
        }
        self.conns.clear(); // closes them
        self.names.clear();
        self.all = names.clone();
        let open = wanted(&names, &self.off);
        for (port, name) in ports.iter().zip(names).filter(|(_, n)| open.contains(n)) {
            let Ok(mut input) = midir::MidiInput::new("Ripple Workspace") else {
                continue;
            };
            // Clock messages come through (for following MIDI clock); SysEx and active
            // sensing don't.
            input.ignore(midir::Ignore::SysexAndActiveSense);
            let state = self.state.clone();
            let device = name.clone();
            let conn = input.connect(
                port,
                "Ripple Workspace",
                move |stamp, msg, map: &mut StampMap| {
                    let now = audio::now_ns();
                    if let Ok(mut s) = state.lock() {
                        s.handle(&device, map, stamp, now, msg);
                    }
                },
                StampMap::default(),
            );
            if let Ok(c) = conn {
                self.conns.push(c);
                self.names.push(name);
            }
        }
        Ok(self.count())
    }

    /// No native MIDI here (the desktop app is Windows only): none open.
    #[cfg(not(windows))]
    pub fn refresh(&mut self) -> Result<usize, String> {
        Err("native MIDI is Windows only".into())
    }
}

/// The MIDI outputs there are, by name, without opening any (Settings' Audio and MIDI setup).
#[cfg(windows)]
pub fn output_names() -> Result<Vec<String>, String> {
    let probe = midir::MidiOutput::new("Ripple Workspace").map_err(|e| e.to_string())?;
    Ok(probe
        .ports()
        .iter()
        .map(|p| probe.port_name(p).unwrap_or_default())
        .collect())
}

/// No native MIDI here: no outputs.
#[cfg(not(windows))]
pub fn output_names() -> Result<Vec<String>, String> {
    Err("native MIDI is Windows only".into())
}

/// The inputs to open: every one there is but those switched off.
pub fn wanted(all: &[String], off: &[String]) -> Vec<String> {
    all.iter().filter(|n| !off.contains(n)).cloned().collect()
}

/// The MIDI outputs: a grid controller's lights go to one by name, and MIDI clock to those
/// chosen for it ([`crate::clock::MidiOut`]).
#[derive(Default)]
pub struct MidiOutputs {
    names: Vec<String>,
    /// The outputs that get MIDI clock.
    clock: Vec<String>,
    #[cfg(windows)]
    conns: Vec<midir::MidiOutputConnection>,
    /// What would have been sent where there is no MIDI (tests).
    #[cfg(not(windows))]
    pub log: Vec<(String, Vec<u8>)>,
}

impl MidiOutputs {
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The outputs that get MIDI clock, by name.
    pub fn set_clock(&mut self, names: Vec<String>) {
        self.clock = names;
    }

    /// Sends one message to the output named `device`; false if there is none.
    pub fn send_to(&mut self, device: &str, msg: &[u8]) -> bool {
        let Some(i) = self.names.iter().position(|n| n == device) else {
            return false;
        };
        self.send_at(i, msg);
        true
    }

    #[cfg(windows)]
    fn send_at(&mut self, i: usize, msg: &[u8]) {
        if let Some(c) = self.conns.get_mut(i) {
            let _ = c.send(msg);
        }
    }

    #[cfg(not(windows))]
    fn send_at(&mut self, i: usize, msg: &[u8]) {
        self.log.push((self.names[i].clone(), msg.to_vec()));
    }

    /// Opens every MIDI output, again if the list changed; how many are open.
    #[cfg(windows)]
    pub fn refresh(&mut self) -> Result<usize, String> {
        let probe = midir::MidiOutput::new("Ripple Workspace").map_err(|e| e.to_string())?;
        let ports = probe.ports();
        let names: Vec<String> = ports
            .iter()
            .map(|p| probe.port_name(p).unwrap_or_default())
            .collect();
        if names == self.names {
            return Ok(self.names.len());
        }
        self.conns.clear();
        self.names.clear();
        for (port, name) in ports.iter().zip(names) {
            let Ok(out) = midir::MidiOutput::new("Ripple Workspace") else {
                continue;
            };
            if let Ok(c) = out.connect(port, "Ripple Workspace") {
                self.conns.push(c);
                self.names.push(name);
            }
        }
        Ok(self.names.len())
    }

    /// No native MIDI here: the outputs are only those given (tests).
    #[cfg(not(windows))]
    pub fn refresh(&mut self) -> Result<usize, String> {
        Ok(self.names.len())
    }

    /// Outputs by name, without opening any (tests, where there is no MIDI).
    #[cfg(not(windows))]
    pub fn with_names(names: &[&str]) -> Self {
        Self {
            names: names.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }
}

impl crate::clock::MidiOut for MidiOutputs {
    fn send(&mut self, msg: &[u8]) {
        for i in 0..self.names.len() {
            if self.clock.contains(&self.names[i]) {
                self.send_at(i, msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_switched_off_stay_closed() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let all = s(&["Keys", "Pads", "Push 2"]);
        assert_eq!(wanted(&all, &[]), all);
        assert_eq!(wanted(&all, &s(&["Pads"])), s(&["Keys", "Push 2"]));
        assert_eq!(
            wanted(&all, &s(&["Gone"])),
            all,
            "a name not plugged in changes nothing"
        );
        assert!(wanted(&all, &all).is_empty());
    }

    #[test]
    fn parses_notes_and_controllers() {
        let note = |pitch, velocity| Message::Note { pitch, velocity };
        let ctl = |kind, number, value| Message::Control {
            kind,
            number,
            value,
        };
        assert_eq!(parse(&[0x90, 60, 100]), Some((0, note(60, 100))));
        assert_eq!(
            parse(&[0x93, 61, 0]),
            Some((3, note(61, 0))),
            "a note-on at 0 ends it"
        );
        assert_eq!(parse(&[0x80, 62, 64]), Some((0, note(62, 0))));
        assert_eq!(
            parse(&[0xb0, 1, 127]),
            Some((0, ctl(EventKind::Cc, 1, 1.0)))
        );
        assert_eq!(
            parse(&[0xb5, 64, 0]),
            Some((5, ctl(EventKind::Cc, 64, 0.0)))
        );
        assert_eq!(
            parse(&[0xe0, 0, 64]),
            Some((0, ctl(EventKind::Bend, 0, 0.0))),
            "the bend's centre"
        );
        assert_eq!(
            parse(&[0xe0, 0, 0]),
            Some((0, ctl(EventKind::Bend, 0, -1.0)))
        );
        assert_eq!(
            parse(&[0xd0, 127]),
            Some((0, ctl(EventKind::Pressure, 0, 1.0)))
        );
        assert_eq!(parse(&[0xb0, 7]), None, "cut short");
        assert_eq!(parse(&[0xc0, 5]), None, "a program change");
        assert_eq!(parse(&[0x90, 200, 1]), None);
        assert_eq!(parse(&[0x90]), None);
    }

    #[test]
    fn mapped_notes_and_ccs_are_remembered() {
        let m = Mapped::default();
        m.set(&[1, 127], &[36, 0]);
        assert!(m.cc("A", 0, 1) && m.cc("B", 5, 127) && !m.cc("A", 0, 7) && !m.cc("A", 0, 200));
        assert!(m.note("A", 9, 36) && m.note("A", 0, 0) && !m.note("A", 0, 1));
        assert!(!m.note("A", 0, 1), "a CC's number is not a note's");
        m.set(&[], &[]);
        assert!(!m.cc("A", 0, 1) && !m.note("A", 0, 36));
    }

    #[test]
    fn only_the_mapped_device_channel_and_number_are_swallowed() {
        let m = Mapped::default();
        let list: Vec<MapEntry> = serde_json::from_value(serde_json::json!([
            { "type": "cc", "channel": 0, "number": 1, "device": "Knobs" },
            { "type": "note", "channel": 9, "number": 36 },
            { "type": "bend", "channel": 2 },
            { "type": "cc", "number": 64 },
        ]))
        .unwrap();
        m.set_entries(list);
        // CC 1 mapped on the Knobs' channel 1: the keyboard's mod wheel still plays, and so
        // does the Knobs' CC 1 on channel 2.
        assert!(m.cc("Knobs", 0, 1));
        assert!(!m.cc("Keys", 0, 1), "another device");
        assert!(!m.cc("Knobs", 1, 1), "another channel");
        // A pad on channel 10 doesn't silence that note on channel 1.
        assert!(m.note("Pads", 9, 36) && !m.note("Keys", 0, 36));
        assert!(m.hears("Any", 2, MapKind::Bend, 0) && !m.hears("Any", 0, MapKind::Bend, 0));
        // No channel given: any channel and device.
        assert!(m.cc("Keys", 15, 64));
    }

    #[test]
    fn the_pedal_comes_up_where_it_went_down() {
        let mut r = Router::default();
        let mut got = Vec::new();
        r.route_control(EventKind::Cc, 64, 1.0, targets_mask(&[1]), |t| got.push(t));
        assert_eq!(got, vec![1]);
        got.clear();
        r.route_control(EventKind::Cc, 64, 0.0, targets_mask(&[2]), |t| got.push(t));
        assert_eq!(got, vec![1, 2]);
        got.clear();
        r.route_control(EventKind::Bend, 0, 0.5, targets_mask(&[2]), |t| got.push(t));
        assert_eq!(got, vec![2]);
    }

    #[test]
    fn stamps_map_through_the_fastest_arrival() {
        let mut m = StampMap::default();
        // Opened at 1 s: the first message, stamped 10 ms, arrives 2 ms late.
        assert_eq!(m.map(10_000, 1_012_000_000), 1_012_000_000);
        // One that arrives faster sets the offset lower.
        assert_eq!(m.map(20_000, 1_021_000_000), 1_021_000_000);
        // One held up 8 ms keeps its own time (give or take the drift allowance, 200 ppm).
        let t = m.map(30_000, 1_039_000_000);
        assert!((1_031_000_000..1_031_010_000).contains(&t), "{t}");
        // Never after it arrived.
        assert!(m.map(40_000, 1_041_000_000) <= 1_041_000_000);
    }

    #[test]
    fn a_note_is_heard_a_block_after_it_was_played() {
        let c = ClockPoint {
            frame: 48_000,
            ns: 2_000_000_000,
            block: 128,
            position: 96_000,
            rolling: true,
        };
        // Played as the callback began: the next block's first frame.
        assert_eq!(frame_for(2_000_000_000, &c), 48_128);
        // 1 ms later: 48 frames into it.
        assert_eq!(frame_for(2_001_000_000, &c), 48_176);
        // Before the callback (it arrived late): as soon as it can be.
        assert_eq!(frame_for(1_990_000_000, &c), 48_128);
        // Callbacks stalled for a second: not a second late once they resume, at most two
        // blocks on.
        assert_eq!(frame_for(3_000_000_000, &c), 48_128 + 256);
        assert!((timeline_seconds(48_176, &c) - (96_176.0 / 48_000.0)).abs() < 1e-9);
        let stopped = ClockPoint {
            rolling: false,
            ..c
        };
        assert_eq!(timeline_seconds(48_176, &stopped), 2.0);
        // Recorded where it was played, a block on, even when it arrived after the callback
        // began (it sounds from the next block, but the take keeps its timestamp).
        let at = |ns| (record_seconds(ns, &c) * 48_000.0).round();
        assert_eq!(at(2_001_000_000), 96_176.0);
        assert_eq!(
            at(1_999_000_000),
            96_080.0,
            "played before the callback began"
        );
        assert_eq!(
            at(3_000_000_000),
            96_000.0 + 128.0 * 3.0,
            "a stall: two blocks on at most"
        );
        assert_eq!(record_seconds(2_001_000_000, &stopped), 2.0);
    }

    #[test]
    fn note_offs_follow_their_note_ons() {
        let mut r = Router::default();
        let mut got = Vec::new();
        r.route(60, 127, targets_mask(&[1, 3]), |t, v| got.push((t, v)));
        assert_eq!(got, vec![(1, 1.0), (3, 1.0)]);
        got.clear();
        // The listening tracks change while it is held: its off still goes to 1 and 3.
        r.route(60, 0, targets_mask(&[2]), |t, v| got.push((t, v)));
        assert_eq!(got, vec![(1, 0.0), (3, 0.0)]);
        got.clear();
        r.route(60, 0, targets_mask(&[2]), |t, v| got.push((t, v)));
        assert!(got.is_empty(), "nothing held");
        // Played again while held: ended first.
        r.route(61, 64, targets_mask(&[2]), |_, _| {});
        r.route(61, 100, targets_mask(&[2]), |t, v| got.push((t, v)));
        assert_eq!(got, vec![(2, 0.0), (2, 100.0 / 127.0)]);
        assert_eq!(
            targets_mask(&[0, 63, 64, 511, 512])
                .iter()
                .collect::<Vec<_>>(),
            vec![0, 63, 64, 511]
        );
        assert!(targets_mask(&[]).is_empty());
        let shared = SharedTracks::default();
        shared.store(targets_mask(&[3, 300]));
        assert_eq!(shared.load().iter().collect::<Vec<_>>(), vec![3, 300]);
    }
}
