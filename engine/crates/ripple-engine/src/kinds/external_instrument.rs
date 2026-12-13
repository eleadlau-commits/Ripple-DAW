//! External Instrument (Live's device of the same name): the track's notes and controllers go
//! out to a hardware instrument over USB MIDI (a port and a channel), and its sound comes back
//! through a pair (or one) of the audio interface's inputs, with a gain.
//!
//! **Timing.** Each note is queued with the engine frame it plays on
//! ([`external::Io::midi`]); the desktop app sends it as that frame is heard
//! (`ripple_native::external::MidiSender`). What the instrument plays comes back the round trip
//! later: the card's **Ping** plays a note and times the first frame of its attack in the
//! return ([`external::onset`]); the page saves that as the device's `latency`, which delay
//! compensation then counts on (as Live's Hardware Latency, measured instead of set by ear).
//!
//! **Off an interface** (the browser, offline renders) it is silent and sends nothing.
//! It hears the interface's inputs, so its track runs inside the audio callback
//! ([`Instrument::live_only`]).

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::KindInfo;
use crate::external::{self, Io, Meter, MAX_LATENCY};
use crate::instrument::{Instrument, InstrumentInfo};
use crate::kinds::external_fx::{channel_of, gain_db_of, latency_of};
use crate::EventKind;

/// Its instrument code and its parameters' holder (the page's `external-instrument.js` has
/// the same). Never change them.
pub const CODE: u8 = 18;
pub const PARAMS: u16 = 112;
/// The MIDI port's key (two numbers), the channel (0..15), Audio From (first input channel,
/// -1 none) and whether it is a pair, the gain (dB), the latency (frames), and the device's key
/// (two numbers: the page's holder gives it, from the device's id).
pub const FLOATS: usize = 9;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/externalInstrument.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 112,
    key: "externalInstrument",
    name: "External Instrument",
    role: crate::chain::Role::Params,
    about: "Plays a hardware synth from the track: notes and controllers go out over USB MIDI, and its sound comes back through the audio interface’s inputs. Ping times a note’s round trip so delay compensation keeps it in time. It plays in the desktop app only.",
    tags: &["instrument", "external", "hardware", "synth", "midi", "out", "outboard"],
    fields: &[
        Field::linear("midiTo", "Midi To", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("midiTo", "Midi To", 0.0, 1.0, 0.0, "").computed(),
        Field::int("channel", "Channel", 0.0, 15.0, 0.0).computed(),
        Field::linear("audioFrom", "Audio From", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("audioFrom", "Audio From", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("gain", "Gain", -70.0, 24.0, 0.0, "dB")
            .param("External Instrument gain"),
        Field::int("latency", "Latency", 0.0, 9600.0, 0.0),
        Field::linear("id", "Id", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("id", "Id", 0.0, 1.0, 0.0, "").computed(),
    ],
    // The MIDI channel as saved, 1..16 (the engine's number is one less).
    extra: &[Field::int("channel", "Channel", 1.0, 16.0, 1.0)],
    presets: &[
        ("Hardware Synth (3/4, channel 1)", &[("audioFrom", Value::Name("3/4")), ("channel", Value::Num(1.0))]),
    ],
    round_trip: Some(|v| ExternalInstrumentSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "externalInstrumentParams",
    CODE,
    FLOATS,
)
.manifest(&MANIFEST)];

pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "externalInstrument",
    floats: FLOATS,
    make: |_| Box::new(ExternalInstrument::new()),
}];

/// The note a ping plays (middle C, loud), and how long it holds it.
pub const PING_NOTE: u8 = 60;
pub const PING_VELOCITY: u8 = 100;
const PING_HOLD: usize = 4800;
/// Frames a ping listens for an attack.
const PING_LISTEN: usize = MAX_LATENCY + 4800;
/// The quietest attack a ping takes, and how far above the noise before it one must be.
const PING_FLOOR: f32 = 0.01;
const PING_OVER_NOISE: f32 = 4.0;
/// The longest stretch it reads at once (longer ones are read in parts).
const STRETCH: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExternalInstrumentSettings {
    /// The MIDI output's key ([`external::port_key`] of its name), 0 none.
    pub port: u32,
    pub channel: u8,
    pub from: Option<usize>,
    pub from_stereo: bool,
    pub gain: f32,
    pub latency: usize,
    pub key: u32,
}

impl Default for ExternalInstrumentSettings {
    fn default() -> Self {
        Self {
            port: 0,
            channel: 0,
            from: None,
            from_stereo: true,
            gain: 0.0,
            latency: 0,
            key: 0,
        }
    }
}

impl ExternalInstrumentSettings {
    pub fn from_floats(v: &[f32]) -> Self {
        let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let ch = g(2);
        Self {
            port: external::floats_key(v.get(0..2).unwrap_or(&[])),
            channel: if ch.is_finite() {
                ch.clamp(0.0, 15.0) as u8
            } else {
                0
            },
            from: channel_of(g(3)),
            from_stereo: g(4) != 0.0,
            gain: gain_db_of(g(5)),
            latency: latency_of(g(6)),
            key: external::floats_key(v.get(7..9).unwrap_or(&[])),
        }
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        let p = external::key_floats(self.port);
        let k = external::key_floats(self.key);
        [
            p[0],
            p[1],
            self.channel as f32,
            self.from.map_or(-1.0, |c| c as f32),
            self.from_stereo as u8 as f32,
            self.gain,
            self.latency as f32,
            k[0],
            k[1],
        ]
    }
}

/// A MIDI message for a controller, on `channel` (None for what MIDI 1.0 has no message for).
pub fn control_message(channel: u8, kind: EventKind, number: u8, value: f32) -> Option<[u8; 3]> {
    let ch = channel & 15;
    let v7 = |x: f32| (x.clamp(0.0, 1.0) * 127.0).round() as u8;
    match kind {
        EventKind::Cc => Some([0xB0 | ch, number & 127, v7(value)]),
        EventKind::Pressure => Some([0xD0 | ch, v7(value), 0]),
        EventKind::Bend => {
            let b = ((value.clamp(-1.0, 1.0) + 1.0) * 8192.0).round().min(16383.0) as u16;
            Some([0xE0 | ch, (b & 127) as u8, (b >> 7) as u8])
        }
        _ => None,
    }
}

/// The length of a channel message by its status byte.
fn message_len(status: u8) -> u8 {
    match status & 0xF0 {
        0xC0 | 0xD0 => 2,
        _ => 3,
    }
}

pub struct ExternalInstrument {
    s: ExternalInstrumentSettings,
    io: Io,
    /// Frames into the block so far (the stretches played since [`Instrument::block`]).
    pos: usize,
    /// The notes held on the hardware (bit per pitch), to let go of.
    held: [u64; 2],
    back: [Box<[f32]>; 2],
    /// A ping: its number, the frame its note went out on, what came back since, the noise
    /// before it, and whether its note is still held.
    asked: u32,
    ping_start: Option<u64>,
    ping_number: u32,
    heard: Box<[f32]>,
    got: usize,
    noise: f32,
    ping_held: bool,
    meter: Option<&'static Meter>,
    meter_key: u32,
}

impl Default for ExternalInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl ExternalInstrument {
    pub fn new() -> Self {
        Self {
            s: ExternalInstrumentSettings::default(),
            io: Io::NONE,
            pos: 0,
            held: [0; 2],
            back: [
                vec![0.0; STRETCH].into_boxed_slice(),
                vec![0.0; STRETCH].into_boxed_slice(),
            ],
            asked: 0,
            ping_start: None,
            ping_number: 0,
            heard: vec![0.0; PING_LISTEN].into_boxed_slice(),
            got: 0,
            noise: 0.0,
            ping_held: false,
            meter: None,
            meter_key: 0,
        }
    }

    fn send(&self, bytes: [u8; 3]) {
        if self.s.port != 0 {
            self.io
                .midi(self.pos, self.s.port, bytes, message_len(bytes[0]));
        }
    }

    fn live(&self) -> bool {
        self.io.bus().is_some()
    }

    fn note(&mut self, pitch: u8, velocity: u8) {
        let p = pitch & 127;
        let (w, b) = ((p / 64) as usize, p % 64);
        if velocity > 0 {
            self.held[w] |= 1 << b;
            self.send([0x90 | self.s.channel, p, velocity.min(127)]);
        } else {
            self.held[w] &= !(1 << b);
            self.send([0x80 | self.s.channel, p, 0]);
        }
    }

    /// A ping's part of a stretch of `len` frames at `frame` (its return in `back[0]`).
    fn ping_step(&mut self, frame: u64, len: usize) {
        let Some(start) = self.ping_start else {
            return;
        };
        for (i, &x) in self.back[0][..len].iter().enumerate() {
            let at = (frame + i as u64).wrapping_sub(start) as usize;
            if at < PING_LISTEN {
                self.heard[at] = x;
                self.got = self.got.max(at + 1);
            }
        }
        let since = (frame + len as u64).saturating_sub(start) as usize;
        if self.ping_held && since >= PING_HOLD {
            self.ping_held = false;
            if self.held[(PING_NOTE / 64) as usize] & (1 << (PING_NOTE % 64)) == 0 {
                self.send([0x80 | self.s.channel, PING_NOTE, 0]);
            }
        }
        if self.got >= PING_LISTEN {
            let threshold = (self.noise * PING_OVER_NOISE).max(PING_FLOOR);
            let result = external::onset(&self.heard[..self.got], 0, threshold)
                .map_or(external::PING_FAILED, |f| f as i32);
            if let Some(m) = self.meter {
                m.pinged(self.ping_number, result);
            }
            self.ping_start = None;
        }
    }
}

impl Instrument for ExternalInstrument {
    fn set(&mut self, v: &[f32]) {
        let was = self.s;
        self.s = ExternalInstrumentSettings::from_floats(v);
        // Another port or channel: what the old one holds is let go of there.
        if (was.port, was.channel) != (self.s.port, self.s.channel) && self.held != [0; 2] {
            let now = self.s;
            self.s = was;
            self.release_all();
            self.s = now;
        }
    }
    fn block(&mut self, io: Io) {
        self.io = io;
        self.pos = 0;
        let Some(bus) = self.io.bus() else { return };
        if self.meter_key != self.s.key {
            self.meter_key = self.s.key;
            self.meter = bus.meter(self.s.key, io.frame);
            // A ping asked before this device met its meter is not its own (another engine's
            // device of the same key, a real-time render's or the live one's): never re-run it.
            self.asked = self.meter.map_or(self.asked, |m| m.wanted());
        }
        let want = self.meter.map_or(self.asked, |m| m.wanted());
        if want != self.asked {
            self.asked = want;
            if want != 0 {
                self.ping_number = want;
                self.ping_start = Some(io.frame);
                self.got = 0;
                self.ping_held = true;
                // The noise floor: what the last stretch brought back.
                self.noise = self.back[0]
                    .iter()
                    .chain(self.back[1].iter())
                    .fold(0.0, |m, x| m.max(x.abs()));
                self.send([0x90 | self.s.channel, PING_NOTE, PING_VELOCITY]);
            }
        }
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let v = (velocity.clamp(0.0, 1.0) * 127.0).round().max(1.0) as u8;
        self.note(pitch, v);
    }
    fn note_off(&mut self, pitch: u8) {
        self.note(pitch, 0);
    }
    fn control(&mut self, kind: EventKind, number: u8, value: f32) {
        if let Some(m) = control_message(self.s.channel, kind, number, value) {
            self.send(m);
        }
    }
    fn reset_controls(&mut self) {
        self.send([0xE0 | self.s.channel, 0, 64]);
        self.send([0xB0 | self.s.channel, 1, 0]);
        self.send([0xB0 | self.s.channel, 64, 0]);
    }
    fn release_all(&mut self) {
        for w in 0..2 {
            let mut bits = self.held[w];
            while bits != 0 {
                let b = bits.trailing_zeros() as u8;
                bits &= bits - 1;
                self.send([0x80 | self.s.channel, w as u8 * 64 + b, 0]);
            }
        }
        self.held = [0; 2];
    }
    fn active(&self) -> bool {
        self.live()
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let n = left.len().min(right.len());
        if !self.live() {
            self.pos += n;
            return false;
        }
        let g = external::db_gain(self.s.gain);
        let mut at = 0;
        let mut in_peak = 0.0f32;
        while at < n {
            let len = (n - at).min(STRETCH);
            let io = self.io.later(self.pos);
            let [bl, br] = &mut self.back;
            let (bl, br) = (&mut bl[..len], &mut br[..len]);
            match self.s.from {
                Some(from) => {
                    io.read(from, bl);
                    if self.s.from_stereo {
                        io.read(from + 1, br);
                    } else {
                        br.copy_from_slice(bl);
                    }
                }
                None => {
                    bl.fill(0.0);
                    br.fill(0.0);
                }
            }
            for i in 0..len {
                let (l, r) = (bl[i] * g, br[i] * g);
                in_peak = in_peak.max(l.abs()).max(r.abs());
                left[at + i] += l;
                right[at + i] += r;
            }
            if self.ping_start.is_some() {
                self.ping_step(io.frame, len);
            }
            self.pos += len;
            at += len;
        }
        if let Some(m) = self.meter {
            m.peaks(self.io.frame, 0.0, in_peak);
        }
        true
    }
    fn latency(&self) -> usize {
        self.s.latency
    }
    fn live_only(&self) -> bool {
        // Set up to play through the interface: its track runs in the callback, rolling or
        // not (a ping, a note from the keyboard, the hardware's sound coming back).
        self.s.port != 0 || self.s.from.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let s = ExternalInstrumentSettings {
            port: external::port_key("Moog Sub 37"),
            channel: 9,
            from: Some(6),
            from_stereo: false,
            gain: -3.0,
            latency: 512,
            key: external::key_of("inst-7"),
        };
        assert_eq!(ExternalInstrumentSettings::from_floats(&s.to_floats()), s);
        let d = ExternalInstrumentSettings::from_floats(&[0.0; FLOATS]);
        assert_eq!(d.port, 0);
        assert_eq!(d.from, Some(0));
    }

    #[test]
    fn controllers_become_midi() {
        assert_eq!(
            control_message(2, EventKind::Cc, 74, 1.0),
            Some([0xB2, 74, 127])
        );
        assert_eq!(
            control_message(0, EventKind::Bend, 0, 0.0),
            Some([0xE0, 0, 64])
        );
        assert_eq!(
            control_message(0, EventKind::Bend, 0, 1.0),
            Some([0xE0, 127, 127])
        );
        assert_eq!(
            control_message(15, EventKind::Pressure, 0, 0.5),
            Some([0xDF, 64, 0])
        );
        assert_eq!(control_message(0, EventKind::NoteSlide, 60, 0.5), None);
        assert_eq!(message_len(0xD3), 2);
        assert_eq!(message_len(0x93), 3);
    }

    #[test]
    fn off_an_interface_it_is_silent_and_says_so() {
        let mut u = ExternalInstrument::new();
        u.set(&ExternalInstrumentSettings::default().to_floats());
        u.block(Io::NONE);
        u.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        assert!(!u.process(&mut l, &mut r));
        assert!(!u.active());
        assert!(!u.live_only());
        assert!(l.iter().all(|x| *x == 0.0));
    }
}
