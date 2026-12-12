//! Free device chains: any device kind, any number of times, in any order, on a track, a
//! return or the master, and Racks (parallel chains summed, with macros).
//!
//! A track holds a fixed pool of device slots ([`SLOTS`]), each empty or holding
//! one [`Instance`]: a device of some kind with its settings as a list of numbers (its *float
//! layout*). The order the top level runs in is an [`Order`] of slot numbers (and VST3 insert
//! slots); a Rack is an instance whose [`RackLayout`] lists, per parallel chain, the slots that
//! chain runs. Everything is made on the control side ([`make`]) and handed over by command;
//! what the engine lets go of goes back to be freed. The audio thread only moves boxes and
//! runs them.
//!
//! **Adding a kind.** Write a type that implements [`Unit`] (`set` reads the kind's numbers,
//! `process` runs a block) in a file of its own under `src/kinds/`, give it a [`KindInfo`] (code,
//! name, float count, how to make one), and list the file in the device registry
//! ([`crate::kinds`]): one line. The page does the same with one module under `core/devices/`.
//! Nothing else in the engine changes: automation, macros, racks, ordering, presets and the
//! desktop's messages all address a device by slot and float index. See `docs/devices.md`.

use crate::effects;
use crate::midifx::FxClock;
pub use crate::routing::SIDECHAINS;
use crate::{dsp, Envelope, NoteEvent, Plugin, Transport};
use std::sync::atomic::AtomicU64;
use std::sync::Arc;

/// Device slots per track, return and the master (made with the engine; a rack's devices take
/// slots too).
pub const SLOTS: usize = 64;
/// The most numbers a device's settings take.
pub const FLOATS: usize = 96;
/// The most entries one order (the top level, or one of a rack's chains) holds.
pub const ORDER: usize = 32;
/// An entry at or past this in an [`Order`] is VST3 insert slot `entry - INSERT_BASE`.
pub const INSERT_BASE: u16 = 0x8000;
/// A rack's parallel chains, macros and macro mappings. 32 macros (Live 13's; songs from
/// before have 8, the page shows as many as a rack's `macroCount`).
pub const RACK_CHAINS: usize = 8;
pub const MACROS: usize = 32;
pub const MACRO_MAPS: usize = 64;
/// The numbers of a rack: its macros (0..1), then per chain volume (a gain), pan, mute, solo,
/// then its split ([`SPLIT_AT`]).
pub const RACK_FLOATS: usize = SPLIT_AT + crate::splitter::SPLIT_FLOATS;
/// Where a rack's split is in its numbers: kind (0 none: its chains run in parallel, 1 a
/// Multiband Rack, 2 a Mid-Side Rack), bands, three crossovers ([`crate::splitter::split_of`]).
pub const SPLIT_AT: usize = MACROS + 4 * RACK_CHAINS;
/// How many device parameters one owner can automate at once.
pub const UNIT_AUTOS: usize = 64;
/// How deep racks nest (a rack in a rack's chain counts one more).
pub const DEPTH: usize = 4;
/// The compressor's and the gate's last number: the track sidechain it hears, `1 +` its index
/// (below [`SIDECHAINS`]), or 0 for its own sound.
pub const KEY_FLOAT: usize = 7;

/// The sidechain a compressor's or gate's numbers name, if any.
pub fn key_of(v: &[f32]) -> Option<usize> {
    key_at(v, KEY_FLOAT)
}

/// The sidechain number `i` of a device's numbers names (`1 +` its index; 0, or anything
/// past the sidechains, names none). A Vocoder names its carrier this way too
/// ([`crate::fx2::VocoderUnit`]).
pub fn key_at(v: &[f32], i: usize) -> Option<usize> {
    let k = f(v, i);
    (k >= 1.0 && k < SIDECHAINS as f32 + 1.0).then(|| k as usize - 1)
}

impl Ctx<'_> {
    /// What sidechain `key` hears this block.
    pub fn key(&self, key: Option<usize>) -> Option<(&[f32], &[f32])> {
        key.and_then(|k| self.keys.get(k).copied().flatten())
    }
}

/// What a kind of device does with sound and notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Changes the sound passing through (after the instrument).
    Audio,
    /// Changes notes on their way to the instrument.
    Midi,
    /// An Audio Effect Rack: parallel chains of audio devices, summed.
    Rack,
    /// An Instrument Rack or a Drum Rack ([`crate::racks`]): plays the track's notes in place
    /// of its instrument; its chains' instruments are the track's.
    Instrument,
    /// A MIDI Effect Rack: parallel chains of MIDI effects, merged.
    MidiRack,
    /// A built-in instrument's parameters ([`crate::instparams`]): it runs nothing; the owner
    /// lays its numbers over the instrument it stands for. It lives in the slots past the
    /// devices' ([`FreeChain::params_slot`]).
    Params,
}

/// What a block gives the devices.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub clock: effects::Clock,
    /// What each of the track's sidechains hears this block (`None`: no sources); a
    /// compressor or gate names the one it hears in its number [`KEY_FLOAT`], a Vocoder its
    /// carrier in its last number.
    pub keys: [Option<(&'a [f32], &'a [f32])>; SIDECHAINS],
    /// Whether the limiters may look ahead this block.
    pub lookahead: bool,
    /// The owner's row of CPU totals ([`crate::cpu::ROW`]), where each device's time adds up;
    /// `None` times nothing (offline renders).
    pub cpu: Option<&'a [AtomicU64]>,
    /// Where the block falls on the audio interface's clock, for the devices that send to its
    /// outputs or hear its inputs ([`crate::external`]); [`crate::external::Io::NONE`] off one.
    pub io: crate::external::Io,
}

/// One device's processing. Made on the control side, run on the audio thread: nothing here
/// may allocate, free, lock or block.
pub trait Unit: Send {
    /// New settings, as the kind's numbers (at least as many as [`KindInfo::floats`]; values are
    /// held to their ranges here).
    fn set(&mut self, v: &[f32]);
    /// Runs one block in place.
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32], _ctx: &Ctx) {}
    /// Frames it rings on once its input stops, at this tempo.
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        0
    }
    /// Frames it makes the sound late (for delay compensation).
    fn latency(&self) -> usize {
        0
    }
    /// It hears the audio interface's inputs ([`crate::external`]), so its track must run
    /// inside the callback, never a block ahead ([`crate::ahead`]).
    fn live_only(&self) -> bool {
        false
    }
    /// It sends to the interface whether or not the track sounds (a CV device's levels,
    /// `kinds/cv_*.rs`): its track runs every block, silent or not.
    fn always(&self) -> bool {
        false
    }
    /// Its gain reduction now, dB (0 or below), for the meters.
    fn reduction(&self) -> f32 {
        0.0
    }
    /// A MIDI effect: runs the block's events in place (in time order; `spare` and `scratch`
    /// have their capacity).
    fn midi(
        &mut self,
        _events: &mut Vec<NoteEvent>,
        _spare: &mut Vec<NoteEvent>,
        _scratch: &mut [NoteEvent],
        _clock: &FxClock,
    ) {
    }
    /// A MIDI effect that has anything to do this block.
    fn midi_active(&self) -> bool {
        false
    }
    /// A MIDI effect that may still make notes with nothing coming in.
    fn midi_busy(&self) -> bool {
        false
    }
    /// Forgets held notes (the transport stopped or jumped).
    fn midi_reset(&mut self) {}
    /// Takes buffers made for it on the control side ([`memory`]), giving back the
    /// ones they replace; buffers that aren't its kind's come straight back.
    fn give(&mut self, m: Box<dyn std::any::Any + Send>) -> Option<Box<dyn std::any::Any + Send>> {
        Some(m)
    }
    /// A modulator ([`crate::modulators`]): its value now, 0..1, which its mappings carry to
    /// parameters as a rack's macro 0 carries its own.
    fn modulation(&self) -> Option<f32> {
        None
    }
    /// An audio effect that follows notes ([`KindInfo::notes`]: Auto Shift's MIDI sidechain):
    /// the block's notes on its track, before its `process` (in time order, frames inside the
    /// block). Called only for kinds marked so.
    fn notes(&mut self, _events: &[NoteEvent]) {}
}

/// What [`make`] needs to know.
#[derive(Debug, Clone, Copy)]
pub struct MakeCtx {
    pub max_block: usize,
    /// Whether limiters may look ahead (the engine compensates their latency).
    pub lookahead: bool,
}

/// One kind of device: its code (saved by the page), name, how many numbers its settings
/// take, its role, and how to make one. Used on the control side only: the audio thread runs
/// the [`Unit`] it makes, through the one call per block it always had.
pub struct KindInfo {
    pub code: u16,
    pub name: &'static str,
    pub floats: usize,
    pub role: Role,
    pub make: fn(&MakeCtx) -> Box<dyn Unit>,
    /// A modulator: its unit's value drives its mappings ([`Unit::modulation`]).
    pub modulator: bool,
    /// Buffers that follow its settings, made on the control side ([`memory`]).
    pub memory: Option<Memory>,
    /// Its row in the bench and the speed gate: what it is doing, and its numbers
    /// ([`crate::bench::device_rows`]; a registered instrument's parameters' holder:
    /// [`crate::bench::instrument_rows`]).
    pub bench: Option<BenchRow>,
    /// A registered instrument's parameters' holder ([`KindInfo::instrument_params`]): that
    /// instrument's code.
    pub params_for: Option<u8>,
    /// An audio effect that hears its track's notes ([`Unit::notes`]).
    pub notes: bool,
    /// A registered instrument's parameters' holder: buffers its instrument needs that follow
    /// its settings (a Patch Instrument's loaded patch; [`instrument_memory`]). The holder
    /// itself never gets them.
    pub instrument_memory: Option<Memory>,
}

/// A kind's bench row: what it is doing, and how to make its numbers.
pub type BenchRow = (&'static str, fn() -> Vec<f32>);

/// Buffers a kind needs that follow its settings (a Hybrid Reverb's impulse response): `key`
/// says when new settings need new buffers (`None`: none needed), `make` makes them
/// (allocates; control side only). The unit takes them in [`Unit::give`].
#[derive(Clone, Copy)]
pub struct Memory {
    pub key: fn(&[f32]) -> Option<u64>,
    pub make: fn(&[f32]) -> Option<Box<dyn std::any::Any + Send>>,
}

impl KindInfo {
    /// A kind with nothing special: neither a modulator nor holding buffers of its settings.
    pub const fn new(
        code: u16,
        name: &'static str,
        floats: usize,
        role: Role,
        make: fn(&MakeCtx) -> Box<dyn Unit>,
    ) -> Self {
        Self {
            code,
            name,
            floats,
            role,
            make,
            modulator: false,
            memory: None,
            bench: None,
            params_for: None,
            notes: false,
            instrument_memory: None,
        }
    }

    /// The parameters' holder of the registered instrument `instrument`
    /// ([`crate::instrument::InstrumentInfo::code`]): its numbers are the instrument's settings
    /// in `from_floats` order (`floats` of them, at most [`crate::instparams::MOST`]), and what
    /// automation, macros and clip envelopes move of them is laid over the settings the page
    /// sends ([`crate::instrument::Builtin::set_params`]). It runs nothing. A `.bench(..)` on it
    /// gives the instrument a row (64 tracks playing hits, [`crate::bench::instrument_rows`]).
    pub const fn instrument_params(
        code: u16,
        name: &'static str,
        instrument: u8,
        floats: usize,
    ) -> Self {
        Self {
            params_for: Some(instrument),
            ..Self::new(code, name, floats, Role::Params, |_| Box::new(Passthrough))
        }
    }

    /// This kind (an audio effect) hearing its track's notes ([`Unit::notes`]): those an
    /// instrument track plays, after its MIDI effects, or those another track sends an audio
    /// track (its MIDI From).
    pub const fn notes(self) -> Self {
        Self {
            notes: true,
            ..self
        }
    }

    /// A holder whose instrument takes buffers that follow its settings
    /// ([`crate::instrument::Instrument::give`], sent by the controller ahead of its settings).
    pub const fn instrument_memory(self, memory: Memory) -> Self {
        Self {
            instrument_memory: Some(memory),
            ..self
        }
    }

    /// This kind as a modulator.
    pub const fn modulator(self) -> Self {
        Self {
            modulator: true,
            ..self
        }
    }

    /// This kind with a row in the bench and the speed gate (`examples/bench.rs`,
    /// `tests/benchmark.rs`): 64 tracks of it (16 in the gate) over noise, with these numbers.
    pub const fn bench(self, what: &'static str, floats: fn() -> Vec<f32>) -> Self {
        Self {
            bench: Some((what, floats)),
            ..self
        }
    }

    /// This kind with buffers that follow its settings.
    pub const fn memory(self, memory: Memory) -> Self {
        Self {
            memory: Some(memory),
            ..self
        }
    }
}

impl std::fmt::Debug for KindInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.code)
    }
}

/// The racks' kinds (every other kind lives with its device and is listed in
/// [`crate::kinds`], the device registry). Codes 1..15 are the round-one devices
/// ([`crate::units`]); 16..21 are effects round two ([`crate::fx2`]), 22..29 effects round three
/// ([`crate::fx3`], [`crate::kinds::auto_pan`]), 30 and 31 are free for new audio effects,
/// 32..47 are MIDI effects, 64 the Audio Effect Rack, 65..67 the racks of chains; 68..76 are
/// effects round six (instrument parameter kinds, [`crate::instparams`], take 96 on), 78..83 are effects round four
/// ([`crate::fx4`]) and 84..86 the modulators ([`crate::modulators`]); new kinds take 87 on.
pub const KINDS: &[KindInfo] = &[
    // A Multiband Rack's linear-phase filters follow its numbers (crate::splitter).
    KindInfo::new(RACK, "rack", RACK_FLOATS, Role::Rack, |_| {
        Box::new(Passthrough)
    })
    .memory(Memory {
        key: crate::splitter::linear_memory_key,
        make: crate::splitter::linear_memory,
    }),
    KindInfo::new(
        INSTRUMENT_RACK,
        "instrumentRack",
        CHAIN_RACK_FLOATS,
        Role::Instrument,
        |_| Box::new(Passthrough),
    ),
    KindInfo::new(
        DRUM_RACK,
        "drumRack",
        CHAIN_RACK_FLOATS,
        Role::Instrument,
        |_| Box::new(Passthrough),
    ),
    KindInfo::new(
        MIDI_RACK,
        "midiRack",
        CHAIN_RACK_FLOATS,
        Role::MidiRack,
        |_| Box::new(Passthrough),
    ),
];

/// The Instrument Rack's, the Drum Rack's and the MIDI Effect Rack's codes.
pub const INSTRUMENT_RACK: u16 = 65;
pub const DRUM_RACK: u16 = 66;
pub const MIDI_RACK: u16 = 67;
/// Their numbers: the macros (0..1), then the chain selector (0..127).
pub const CHAIN_RACK_FLOATS: usize = MACROS + 1;
/// Where the chain selector is in their numbers.
pub const SELECTOR: usize = MACROS;

/// The Audio Effect Rack's code.
pub const RACK: u16 = 64;

/// Every kind in the registry ([`crate::kinds::KINDS`]).
pub fn kinds() -> impl Iterator<Item = &'static KindInfo> {
    crate::kinds::KINDS.iter().flat_map(|k| k.iter())
}

/// The kind with this code.
pub fn kind(code: u16) -> Option<&'static KindInfo> {
    kinds().find(|k| k.code == code)
}

/// The kind with this name (the page's `kind`).
pub fn kind_named(name: &str) -> Option<&'static KindInfo> {
    kinds().find(|k| k.name == name)
}

/// When a device of kind `code` with these numbers needs new buffers ([`Memory::key`]).
pub fn memory_key(code: u16, v: &[f32]) -> Option<u64> {
    (kind(code)?.memory?.key)(v)
}

/// The buffers a device of kind `code` needs for these numbers (made here: allocates).
pub fn memory(code: u16, v: &[f32]) -> Option<Box<dyn std::any::Any + Send>> {
    (kind(code)?.memory?.make)(v)
}

/// When registered instrument `code`'s settings need new buffers: its parameters' holder's
/// [`Memory::key`] ([`KindInfo::instrument_memory`]).
pub fn instrument_memory_key(code: u8, v: &[f32]) -> Option<u64> {
    (kinds()
        .find(|k| k.params_for == Some(code))?
        .instrument_memory?
        .key)(v)
}

/// The buffers registered instrument `code` needs for these settings (made here: allocates).
pub fn instrument_memory(code: u8, v: &[f32]) -> Option<Box<dyn std::any::Any + Send>> {
    (kinds()
        .find(|k| k.params_for == Some(code))?
        .instrument_memory?
        .make)(v)
}

/// A device of `code`'s kind with these settings, on or bypassed, made on the control side
/// with everything it will need (a rack its buffers). `None` for a code that isn't a kind.
pub fn make(code: u16, on: bool, v: &[f32], m: &MakeCtx) -> Option<Box<Instance>> {
    let info = kind(code)?;
    let mut floats = [0.0; FLOATS];
    let n = v.len().min(FLOATS);
    floats[..n].copy_from_slice(&v[..n]);
    if info.role == Role::Rack {
        // A rack that was given no numbers starts with its chains at unity, centred.
        if n == 0 {
            rack_defaults(&mut floats);
        }
    }
    let chained = matches!(info.role, Role::Instrument | Role::MidiRack);
    let modulator = info.modulator;
    let mut unit = (info.make)(m);
    unit.set(&floats);
    // Buffers that follow its settings (a Hybrid Reverb's impulse response, a Multiband
    // Rack's linear-phase filters) come with it.
    let mut mem = memory(code, &floats);
    if info.role != Role::Rack {
        if let Some(mem) = mem.take() {
            drop(unit.give(mem));
        }
    }
    Some(Box::new(Instance {
        kind: code,
        role: info.role,
        on,
        base: floats,
        eff: floats,
        over: [f32::NAN; FLOATS],
        driven: false,
        fresh: info.role == Role::Params,
        unit,
        // Racks of every kind map macros (a rack of chains keeps no audio in its RackState).
        rack: match info.role {
            Role::Rack => {
                let mut r = Box::new(RackState::new(m.max_block));
                if let Some(mem) = mem {
                    drop(r.give(mem));
                }
                Some(r)
            }
            // A modulator maps its value as a rack maps a macro.
            _ if chained || modulator => Some(Box::new(RackState::new(0))),
            _ => None,
        },
        modulator,
        chains: chained.then(|| Box::new(crate::racks::RackChains::new(m.max_block))),
        hears: info.notes,
    }))
}

/// A rack's numbers at rest: macros at 0, every chain at unity gain, centred, playing.
pub fn rack_defaults(v: &mut [f32]) {
    for c in 0..RACK_CHAINS {
        if let Some(x) = v.get_mut(MACROS + 4 * c) {
            *x = 1.0;
        }
    }
}

/// One device on a track: its kind, whether it runs, its settings as set and as last given
/// to it (with automation and macros), and what runs it.
pub struct Instance {
    pub kind: u16,
    pub role: Role,
    on: bool,
    base: [f32; FLOATS],
    eff: [f32; FLOATS],
    /// This block's automation and macro values (NaN where none).
    over: [f32; FLOATS],
    /// Automation or a macro moves it: its settings are worked out each block.
    driven: bool,
    /// An instrument's parameters ([`Role::Params`]) that changed since the owner last took
    /// them ([`FreeChain::take_params`]).
    fresh: bool,
    unit: Box<dyn Unit>,
    rack: Option<Box<RackState>>,
    /// An Instrument, Drum or MIDI Effect Rack's chains.
    chains: Option<Box<crate::racks::RackChains>>,
    /// A modulator: runs as a device, and its value drives its mappings ([`Unit::modulation`]).
    modulator: bool,
    /// It hears its track's notes ([`KindInfo::notes`]).
    hears: bool,
}

impl std::fmt::Debug for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Instance({}, on {})", self.kind, self.on)
    }
}

impl Instance {
    pub fn on(&self) -> bool {
        self.on
    }

    /// Whether it runs chains of its own over the slots around it (a rack, not a modulator).
    pub fn holds_chains(&self) -> bool {
        (self.rack.is_some() && !self.modulator) || self.chains.is_some()
    }

    /// The settings as given to it now (with automation and macros).
    pub fn values(&self) -> &[f32] {
        &self.eff
    }

    pub fn reduction(&self) -> f32 {
        if self.on {
            self.unit.reduction()
        } else {
            0.0
        }
    }

    /// A MIDI effect: runs the events, if it is on and has anything to do.
    pub(crate) fn run_midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        if self.role == Role::Midi && self.on && self.unit.midi_active() {
            self.unit.midi(events, spare, scratch, clock);
        }
    }

    /// A MIDI effect that may still make notes with nothing coming in.
    pub(crate) fn midi_busy(&self) -> bool {
        self.role == Role::Midi && self.on && self.unit.midi_busy()
    }

    /// The chain selector of a rack of chains (0..127).
    pub fn selector(&self) -> f32 {
        self.eff[SELECTOR]
    }
}

/// New settings for a device ([`crate::Command::SetDeviceParams`]; boxed, and given back).
#[derive(Debug, Clone)]
pub struct DeviceParams {
    pub on: bool,
    pub floats: [f32; FLOATS],
}

impl DeviceParams {
    pub fn new(on: bool, v: &[f32]) -> Self {
        let mut floats = [0.0; FLOATS];
        let n = v.len().min(FLOATS);
        floats[..n].copy_from_slice(&v[..n]);
        Self { on, floats }
    }
}

/// The slots one level runs, in order: slot numbers, or [`INSERT_BASE`] + a VST3 insert slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    list: [u16; ORDER],
    len: u8,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            list: [0; ORDER],
            len: 0,
        }
    }
}

impl Order {
    /// The first [`ORDER`] of these entries.
    pub fn new(entries: &[u16]) -> Self {
        let mut o = Self::default();
        let n = entries.len().min(ORDER);
        o.list[..n].copy_from_slice(&entries[..n]);
        o.len = n as u8;
        o
    }

    pub fn entries(&self) -> &[u16] {
        &self.list[..self.len as usize]
    }
}

/// What a macro moves: a parameter of a device in a slot, or of a VST3 plug-in in an insert
/// slot (normalised 0..1, by its id). A mapping onto one of its own rack's macros (`target`
/// the rack's slot, `param` below [`MACROS`]) is a modulation: it adds to that macro's value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MacroMap {
    pub macro_index: u8,
    /// A device slot, or [`INSERT_BASE`] + an insert slot.
    pub target: u16,
    /// The float index in the device's layout, or the plug-in parameter's id.
    pub param: u32,
    /// Where the macro's 0 and 1 put the parameter, in its own unit; `log` goes between them
    /// on a log scale (frequencies, times).
    pub min: f32,
    pub max: f32,
    pub log: bool,
    /// Its curve, -1..1 (0 a straight line), a power curve or an S-curve
    /// ([`dsp::macro_curve`]).
    pub curve: f32,
    pub s_curve: bool,
}

impl Default for MacroMap {
    fn default() -> Self {
        Self {
            macro_index: 0,
            target: 0,
            param: 0,
            min: 0.0,
            max: 1.0,
            log: false,
            curve: 0.0,
            s_curve: false,
        }
    }
}

/// The value of a mapping at macro position `m` (0..1), through its curve.
pub fn macro_value(map: &MacroMap, m: f32) -> f32 {
    let m = dsp::macro_curve(m, map.curve, map.s_curve);
    if map.log && map.min > 0.0 && map.max > 0.0 {
        map.min * (map.max / map.min).powf(m)
    } else {
        map.min + (map.max - map.min) * m
    }
}

/// A rack's structure: its chains (the slots each runs), and its macros' mappings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RackLayout {
    pub chains: [Order; RACK_CHAINS],
    pub count: u8,
    pub maps: [MacroMap; MACRO_MAPS],
    pub map_count: u8,
}

impl Default for RackLayout {
    fn default() -> Self {
        Self {
            chains: [Order::default(); RACK_CHAINS],
            count: 0,
            maps: [MacroMap::default(); MACRO_MAPS],
            map_count: 0,
        }
    }
}

impl RackLayout {
    pub fn chains(&self) -> &[Order] {
        &self.chains[..(self.count as usize).min(RACK_CHAINS)]
    }

    pub fn maps(&self) -> &[MacroMap] {
        &self.maps[..(self.map_count as usize).min(MACRO_MAPS)]
    }
}

/// A chain's volume and pan as left and right gains.
pub fn chain_gains(v: &[f32], c: usize) -> [f32; 2] {
    let at = MACROS + 4 * c;
    dsp::pan_gains(v[at].max(0.0), v[at + 1])
}

/// Which of a rack's `count` chains are heard: those not muted, or only the soloed ones when
/// any is.
pub fn chains_heard(v: &[f32], count: usize) -> u8 {
    let count = count.min(RACK_CHAINS);
    let flag = |c: usize, k: usize| v[MACROS + 4 * c + k] != 0.0;
    let solo = (0..count).any(|c| flag(c, 3));
    (0..count).fold(0, |m, c| {
        let heard = if solo { flag(c, 3) } else { !flag(c, 2) };
        m | ((heard as u8) << c)
    })
}

/// What a rack holds while it runs: its layout, and buffers made with it.
pub struct RackState {
    layout: Box<RackLayout>,
    input: [Vec<f32>; 2],
    sum: [Vec<f32>; 2],
    /// Each chain's gains at the end of the last block.
    current: [[f32; 2]; RACK_CHAINS],
    /// The delay compensation between its chains ([`crate::racks::Pdc`]).
    pdc: crate::racks::Pdc,
    /// A Multiband or Mid-Side Rack's split ([`crate::splitter`]), and whether it split the
    /// last block (one that starts again starts clean, at its crossovers).
    split: crate::splitter::Splitter,
    splitting: bool,
    /// Each chain's own buffer and the chains' time, to run them side by side when heavy
    /// ([`crate::parchains`]).
    chain_bufs: Box<[[Vec<f32>; 2]]>,
    cost: crate::parchains::Cost,
}

impl RackState {
    /// Takes buffers made for it on the control side (a Multiband Rack's linear-phase
    /// filters), giving back what they replace; anything else comes straight back.
    fn give(&mut self, m: Box<dyn std::any::Any + Send>) -> Option<Box<dyn std::any::Any + Send>> {
        match m.downcast::<crate::linphase::LinearBands>() {
            Ok(b) => self
                .split
                .give_linear(b)
                .map(|old| old as Box<dyn std::any::Any + Send>),
            Err(m) => Some(m),
        }
    }

    fn new(max_block: usize) -> Self {
        let buf = || [vec![0.0; max_block], vec![0.0; max_block]];
        Self {
            chain_bufs: (0..if max_block == 0 { 0 } else { RACK_CHAINS })
                .map(|_| buf())
                .collect(),
            cost: crate::parchains::Cost::default(),
            layout: Box::default(),
            input: buf(),
            sum: buf(),
            current: [[0.0; 2]; RACK_CHAINS],
            pdc: crate::racks::Pdc::new(max_block),
            split: crate::splitter::Splitter::new(crate::splitter::Split::Bands(2), &[], max_block),
            splitting: false,
        }
    }
}

/// One automated device parameter.
#[derive(Debug, Default, Clone)]
struct UnitAuto {
    slot: u16,
    index: u16,
    envelope: Option<Arc<Envelope>>,
}

/// What a change hands back to be freed.
pub enum Freed {
    Instance(Box<Instance>),
    Params(Box<DeviceParams>),
    Layout(Box<RackLayout>),
    Envelope(Arc<Envelope>),
}

/// A track's (a return's, the master's) devices: the slots, the order the top level runs in,
/// and the automation of their parameters.
pub struct FreeChain {
    /// The owner runs this chain in place of its fixed devices (set by the first order).
    pub on: bool,
    pool: Box<[Option<Box<Instance>>]>,
    order: Order,
    autos: Box<[UnitAuto]>,
    auto_count: usize,
    /// Any rack maps a macro.
    macros: bool,
    /// Settings must be worked out again at the next block (automation was taken off).
    dirty: bool,
    /// Where the instruments' parameter slots start (the devices' count).
    params_at: usize,
    /// Some instrument's parameters changed ([`FreeChain::take_params`]).
    params_fresh: bool,
    /// One past the last slot that holds a device: the per-block loops stop there (M20: the
    /// parameters' slots made the pool 3 times longer, and most of it is empty).
    used: usize,
    /// It holds an Instrument, Drum or MIDI Effect Rack (whose chains' delays are kept until
    /// something here changes: [`FreeChain::latency_moved`]).
    chained: bool,
}

/// The instruments' parameter slots past the devices': the owner's instrument, then each of
/// its rack's chains' ([`crate::racks::CHAINS`]).
pub const PARAM_SLOTS: usize = 1 + crate::racks::CHAINS;

impl FreeChain {
    /// `slots` device slots, then [`PARAM_SLOTS`] for instruments' parameters.
    pub fn new(slots: usize) -> Self {
        Self {
            on: false,
            params_at: slots,
            params_fresh: false,
            pool: (0..slots + PARAM_SLOTS).map(|_| None).collect(),
            order: Order::default(),
            autos: vec![UnitAuto::default(); UNIT_AUTOS].into_boxed_slice(),
            auto_count: 0,
            macros: false,
            dirty: false,
            used: 0,
            chained: false,
        }
    }

    /// A device, its settings or its delay changed: the racks of chains here work their
    /// chains' delays out again at their next block.
    fn latency_moved(&mut self) {
        if !self.chained {
            return;
        }
        for inst in self.live().iter_mut().flatten() {
            if let Some(c) = inst.chains.as_deref_mut() {
                c.latency_moved();
            }
        }
    }

    /// The slots up to the last that holds a device.
    fn live(&mut self) -> &mut [Option<Box<Instance>>] {
        let used = self.used.min(self.pool.len());
        &mut self.pool[..used]
    }

    /// The device slots (the instruments' parameter slots come after).
    pub fn slots(&self) -> usize {
        self.params_at
    }

    /// The slot of the parameters of the owner's instrument (`None`) or of its rack's chain
    /// `Some(c)`'s.
    pub fn params_slot(&self, chain: Option<usize>) -> usize {
        self.params_at + chain.map_or(0, |c| c + 1)
    }

    /// Each instrument's parameters that changed since the last call: `f(None, ..)` for the
    /// owner's instrument, `f(Some(c), ..)` for its rack's chain `c`'s, with the holder's kind
    /// and its numbers as automation and macros leave them, and as set. Cheap when none did.
    pub fn take_params(&mut self, mut f: impl FnMut(Option<usize>, u16, &[f32], &[f32])) {
        if !std::mem::take(&mut self.params_fresh) {
            return;
        }
        let at = self.params_at;
        for (i, s) in self.pool[at..].iter_mut().enumerate() {
            if let Some(inst) = s.as_deref_mut().filter(|x| x.fresh) {
                inst.fresh = false;
                f(i.checked_sub(1), inst.kind, &inst.eff, &inst.base);
            }
        }
    }

    pub fn order(&self) -> &Order {
        &self.order
    }

    pub fn get(&self, slot: usize) -> Option<&Instance> {
        self.pool.get(slot).and_then(|s| s.as_deref())
    }

    /// Puts a device in a slot (or empties it). What was there, and the automation of that
    /// slot (it belonged to the device that was there), go to `free`; a device for a slot past
    /// the pool goes there too, and false says so.
    pub fn set(
        &mut self,
        slot: usize,
        device: Option<Box<Instance>>,
        mut free: impl FnMut(Freed),
    ) -> bool {
        // Instruments' parameters go past the devices' slots, devices before them.
        let fits = device
            .as_deref()
            .is_none_or(|d| (d.role == Role::Params) == (slot >= self.params_at));
        let Some(place) = self.pool.get_mut(slot).filter(|_| fits) else {
            if let Some(d) = device {
                free(Freed::Instance(d));
            }
            return false;
        };
        if device.as_deref().is_some_and(|d| d.role == Role::Params) {
            self.params_fresh = true;
        }
        let filled = device.is_some();
        if let Some(old) = std::mem::replace(place, device) {
            free(Freed::Instance(old));
        }
        if filled {
            self.used = self.used.max(slot + 1);
        } else {
            while self.used > 0 && self.pool[self.used - 1].is_none() {
                self.used -= 1;
            }
        }
        self.chained = self.live().iter().flatten().any(|i| i.chains.is_some());
        self.latency_moved();
        let mut i = 0;
        while i < self.auto_count {
            if self.autos[i].slot as usize == slot {
                if let Some(e) = self.autos[i].envelope.take() {
                    free(Freed::Envelope(e));
                }
                self.auto_count -= 1;
                self.autos.swap(i, self.auto_count);
            } else {
                i += 1;
            }
        }
        self.refresh();
        true
    }

    /// New settings for the device in a slot; the box comes back to be freed. False if the
    /// slot is empty.
    pub fn set_params(&mut self, slot: usize, p: &DeviceParams) -> bool {
        let Some(inst) = self.pool.get_mut(slot).and_then(|s| s.as_deref_mut()) else {
            return false;
        };
        inst.on = p.on;
        inst.base = p.floats;
        if !inst.driven {
            inst.eff = p.floats;
            inst.unit.set(&inst.eff);
            if inst.role == Role::Params {
                inst.fresh = true;
                self.params_fresh = true;
            }
        } else {
            self.dirty = true;
        }
        self.latency_moved();
        true
    }

    /// New buffers for the device in a slot; the ones they replace come back (or, from a
    /// device that doesn't take them, the same ones). `Err` gives them back when the slot is
    /// empty.
    #[allow(clippy::type_complexity)]
    pub fn give(
        &mut self,
        slot: usize,
        m: Box<dyn std::any::Any + Send>,
    ) -> Result<Option<Box<dyn std::any::Any + Send>>, Box<dyn std::any::Any + Send>> {
        match self.pool.get_mut(slot).and_then(|s| s.as_deref_mut()) {
            Some(inst) if inst.role == Role::Rack => match inst.rack.as_deref_mut() {
                Some(r) => Ok(r.give(m)),
                None => Ok(Some(m)),
            },
            Some(inst) => Ok(inst.unit.give(m)),
            None => Err(m),
        }
    }

    /// A rack's new layout; the old one comes back. `Err` gives the new one back when the slot
    /// holds no rack.
    pub fn set_layout(
        &mut self,
        slot: usize,
        layout: Box<RackLayout>,
    ) -> Result<Box<RackLayout>, Box<RackLayout>> {
        let Some(rack) = self
            .pool
            .get_mut(slot)
            .and_then(|s| s.as_deref_mut())
            .and_then(|i| i.rack.as_deref_mut())
        else {
            return Err(layout);
        };
        let old = std::mem::replace(&mut rack.layout, layout);
        self.refresh();
        self.latency_moved();
        Ok(old)
    }

    /// A rack of chains' new layout ([`crate::racks::ChainLayout`]); the old one comes back.
    /// `Err` gives the new one back when the slot holds no such rack.
    #[allow(clippy::type_complexity)]
    pub fn set_chain_layout(
        &mut self,
        slot: usize,
        layout: Box<crate::racks::ChainLayout>,
    ) -> Result<Box<crate::racks::ChainLayout>, Box<crate::racks::ChainLayout>> {
        match self
            .pool
            .get_mut(slot)
            .and_then(|s| s.as_deref_mut())
            .and_then(|i| i.chains.as_deref_mut())
        {
            Some(c) => Ok(c.set_layout(layout)),
            None => Err(layout),
        }
    }

    /// The slot of the Instrument or Drum Rack that plays the owner's notes: the first at the
    /// top of the order.
    pub fn instrument_rack(&self) -> Option<usize> {
        self.order.entries().iter().copied().find_map(|e| {
            let i = self.pool.get(e as usize)?.as_deref()?;
            (i.role == Role::Instrument).then_some(e as usize)
        })
    }

    /// Plays the Instrument or Drum Rack in `slot` over a block ([`crate::racks::play`]): its
    /// chains' instruments are `insts`. Whether it made any sound.
    #[allow(clippy::too_many_arguments)]
    pub fn play_rack(
        &mut self,
        slot: usize,
        insts: &mut [Option<Box<crate::instrument::Builtin>>],
        events: &[NoteEvent],
        play: &mut crate::racks::Play,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        let Some(mut inst) = self.pool.get_mut(slot).and_then(Option::take) else {
            return false;
        };
        let selector = inst.selector();
        let on = inst.on;
        let made = match inst.chains.as_deref_mut() {
            Some(st) if on => crate::racks::play(
                st,
                selector,
                &mut self.pool,
                insts,
                events,
                play,
                left,
                right,
            ),
            _ => false,
        };
        self.pool[slot] = Some(inst);
        made
    }

    /// Whether the rack in `slot`'s chains still sound or ring.
    pub fn rack_ringing(
        &self,
        slot: usize,
        insts: &[Option<Box<crate::instrument::Builtin>>],
    ) -> bool {
        self.get(slot)
            .and_then(|i| i.chains.as_deref())
            .is_some_and(|c| c.ringing(insts))
    }

    /// Every rack of chains forgets which notes its chains hold (all were let go).
    pub fn forget_notes(&mut self) {
        for inst in self.pool.iter_mut().flatten() {
            if let Some(c) = inst.chains.as_deref_mut() {
                c.forget_notes();
            }
        }
    }

    pub fn set_order(&mut self, order: Order) {
        self.order = order;
        self.on = true;
    }

    /// Automates float `index` of the device in `slot`, or stops (`None`); the old envelope
    /// comes back. `Err` gives the new one back when every automation place is taken.
    pub fn set_auto(
        &mut self,
        slot: u16,
        index: u16,
        envelope: Option<Arc<Envelope>>,
    ) -> Result<Option<Arc<Envelope>>, Option<Arc<Envelope>>> {
        let at = self.autos[..self.auto_count]
            .iter()
            .position(|a| a.slot == slot && a.index == index);
        let old = match (at, envelope) {
            (Some(i), Some(e)) => self.autos[i].envelope.replace(e),
            (Some(i), None) => {
                let old = self.autos[i].envelope.take();
                self.auto_count -= 1;
                self.autos.swap(i, self.auto_count);
                old
            }
            (None, Some(e)) => {
                if self.auto_count >= self.autos.len() || index as usize >= FLOATS {
                    return Err(Some(e));
                }
                self.autos[self.auto_count] = UnitAuto {
                    slot,
                    index,
                    envelope: Some(e),
                };
                self.auto_count += 1;
                None
            }
            (None, None) => None,
        };
        self.refresh();
        Ok(old)
    }

    /// Works out which devices automation and macros move.
    fn refresh(&mut self) {
        for inst in self.live().iter_mut().flatten() {
            inst.driven = false;
        }
        let mut macros = false;
        for a in &self.autos[..self.auto_count] {
            if let Some(inst) = self
                .pool
                .get_mut(a.slot as usize)
                .and_then(|s| s.as_deref_mut())
            {
                inst.driven = true;
            }
        }
        // Racks are only ever in the device slots, never in the instruments' parameters' ones
        // past them (`set` keeps each role to its own), so only those are looked through.
        for i in 0..self.params_at.min(self.used).min(self.pool.len()) {
            let mut targets = [u16::MAX; MACRO_MAPS];
            if let Some(rack) = self.pool[i].as_deref().and_then(|x| x.rack.as_deref()) {
                for (t, m) in targets.iter_mut().zip(rack.layout.maps()) {
                    *t = m.target;
                    macros = true;
                }
            }
            for t in targets {
                if let Some(inst) = self.pool.get_mut(t as usize).and_then(|s| s.as_deref_mut()) {
                    inst.driven = true;
                }
            }
        }
        self.macros = macros;
        self.dirty = true;
    }

    /// Whether the devices' settings are worked out each block.
    pub fn moving(&self) -> bool {
        self.auto_count > 0 || self.macros || self.dirty
    }

    /// Automation and macros at frame `end` (the block's end): each moved device gets its set
    /// values with the moved ones in their place, when they changed. Macros mapped to plug-in
    /// parameters set them on `inserts`.
    pub fn drive(&mut self, end: u64, inserts: &mut [Option<Box<dyn Plugin>>]) {
        self.drive_over(end, inserts, &[]);
    }

    /// Settings must be worked out again at the next block, from the set values (a session
    /// clip's envelopes started or stopped moving them).
    pub fn touch(&mut self) {
        self.dirty = true;
    }

    /// [`FreeChain::drive`], with `extra` values (slot, float index, value) over the
    /// automation's: a playing session clip's envelopes. They feed a rack's macros as
    /// automation does. While there are any, every device is worked out again; call
    /// [`FreeChain::touch`] each block they play and once when they stop.
    pub fn drive_over(
        &mut self,
        end: u64,
        inserts: &mut [Option<Box<dyn Plugin>>],
        extra: &[(u16, u16, f32)],
    ) {
        let over_all = !extra.is_empty();
        for inst in self.live().iter_mut().flatten() {
            if inst.driven || over_all {
                inst.over = [f32::NAN; FLOATS];
            }
        }
        for a in &self.autos[..self.auto_count] {
            let v = a.envelope.as_ref().and_then(|e| e.at(end));
            if let (Some(v), Some(inst)) = (
                v,
                self.pool
                    .get_mut(a.slot as usize)
                    .and_then(|s| s.as_deref_mut()),
            ) {
                inst.over[a.index as usize] = v;
            }
        }
        // The clip's envelopes win over the track's automation.
        for &(slot, index, v) in extra {
            if let Some(inst) = self
                .pool
                .get_mut(slot as usize)
                .and_then(|s| s.as_deref_mut())
            {
                if (index as usize) < FLOATS {
                    inst.over[index as usize] = v;
                }
            }
        }
        if self.macros {
            // Racks are only in the device slots (see `refresh`).
            for i in 0..self.params_at.min(self.used).min(self.pool.len()) {
                let Some(inst) = self.pool[i].as_deref() else {
                    continue;
                };
                let Some(rack) = inst.rack.as_deref() else {
                    continue;
                };
                let mut macro_at = [0.0f32; MACROS];
                if inst.modulator {
                    // A modulator's value is its every macro; switched off, it moves nothing.
                    match inst.unit.modulation() {
                        Some(v) if inst.on => macro_at = [v; MACROS],
                        _ => continue,
                    }
                } else {
                    for (k, m) in macro_at.iter_mut().enumerate() {
                        let o = inst.over[k];
                        *m = if o.is_nan() { inst.base[k] } else { o };
                    }
                }
                let count = rack.layout.maps().len();
                // Macros as modulation sources: a mapping onto one of the rack's own macros
                // adds to it (within 0..1) before that macro's own mappings read it. The
                // sources are read as set, so one modulation never feeds another.
                if !inst.modulator {
                    let set = macro_at;
                    for map in rack.layout.maps() {
                        let k = map.param as usize;
                        if map.target as usize == i && k < MACROS {
                            let from = set[(map.macro_index as usize).min(MACROS - 1)];
                            macro_at[k] = (macro_at[k] + macro_value(map, from)).clamp(0.0, 1.0);
                        }
                    }
                }
                for j in 0..count {
                    // One mapping at a time (the rack's slot is borrowed again for each).
                    let Some(map) = self.pool[i]
                        .as_deref()
                        .and_then(|x| x.rack.as_deref())
                        .map(|r| r.layout.maps[j])
                    else {
                        break;
                    };
                    if map.target as usize == i && (map.param as usize) < MACROS {
                        continue;
                    }
                    let map = &map;
                    let v = macro_value(map, macro_at[(map.macro_index as usize).min(MACROS - 1)]);
                    if map.target >= INSERT_BASE {
                        let slot = (map.target - INSERT_BASE) as usize;
                        if let Some(p) = inserts.get_mut(slot).and_then(Option::as_mut) {
                            p.set_param_at(map.param, 0, v.clamp(0.0, 1.0) as f64);
                        }
                    } else if let Some(t) = self
                        .pool
                        .get_mut(map.target as usize)
                        .and_then(|s| s.as_deref_mut())
                    {
                        if (map.param as usize) < FLOATS {
                            t.over[map.param as usize] = v;
                        }
                    }
                }
            }
        }
        let all = std::mem::take(&mut self.dirty);
        let mut params_fresh = false;
        let chained = self.chained;
        let mut late = false;
        for inst in self.live().iter_mut().flatten() {
            if !inst.driven && !all && !over_all {
                continue;
            }
            let mut next = inst.base;
            if inst.driven || over_all {
                for (n, o) in next.iter_mut().zip(inst.over.iter()) {
                    if !o.is_nan() {
                        *n = *o;
                    }
                }
            }
            if next != inst.eff {
                inst.eff = next;
                // A setting that moves a device's delay (where racks of chains line theirs up).
                let was = if chained { inst.unit.latency() } else { 0 };
                inst.unit.set(&inst.eff);
                late |= chained && inst.unit.latency() != was;
                if inst.role == Role::Params {
                    inst.fresh = true;
                    params_fresh = true;
                }
            }
        }
        self.params_fresh |= params_fresh;
        if late {
            self.latency_moved();
        }
    }

    /// Runs the top level's audio devices (and plug-ins) over a block.
    pub fn process(
        &mut self,
        inserts: &mut [Option<Box<dyn Plugin>>],
        transport: &Transport,
        left: &mut [f32],
        right: &mut [f32],
        ctx: &Ctx,
    ) {
        let order = self.order;
        run_list(
            &mut self.pool,
            inserts,
            transport,
            order.entries(),
            left,
            right,
            ctx,
            0,
        );
    }

    /// Runs the top level's MIDI effects over the block's events, in order.
    pub fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        let order = self.order;
        for &e in order.entries() {
            let Some(place) = self.pool.get_mut(e as usize) else {
                continue;
            };
            match place.as_deref_mut() {
                Some(inst) if inst.role == Role::MidiRack => {
                    if !inst.on {
                        continue;
                    }
                    // It steps out of the pool while its chains run the slots around it.
                    let mut inst = place.take().expect("a MIDI Effect Rack");
                    let selector = inst.selector();
                    if let Some(st) = inst.chains.as_deref_mut() {
                        crate::racks::midi(
                            st,
                            selector,
                            &mut self.pool,
                            events,
                            spare,
                            scratch,
                            clock,
                        );
                    }
                    self.pool[e as usize] = Some(inst);
                }
                Some(inst) => inst.run_midi(events, spare, scratch, clock),
                None => {}
            }
        }
    }

    fn top(&self) -> impl Iterator<Item = &Instance> + '_ {
        self.order
            .entries()
            .iter()
            .filter_map(|&e| self.pool.get(e as usize).and_then(|s| s.as_deref()))
    }

    /// Whether any MIDI effect at the top has anything to do.
    pub fn midi_active(&self) -> bool {
        self.top().any(|i| {
            (i.role == Role::Midi && i.on && i.unit.midi_active())
                || (i.role == Role::MidiRack
                    && i.on
                    && i.chains.as_deref().is_some_and(|c| c.layout.count > 0))
        })
    }

    pub fn midi_busy(&self) -> bool {
        self.top().any(|i| match i.role {
            Role::Midi => i.midi_busy(),
            Role::MidiRack => {
                i.on && i
                    .chains
                    .as_deref()
                    .is_some_and(|c| crate::racks::midi_busy(c, &self.pool))
            }
            _ => false,
        })
    }

    /// Whether any device on it, on, hears the track's notes ([`KindInfo::notes`]).
    pub fn hears_notes(&self) -> bool {
        // Asked of every playing track every block: only the slots in use (M20's `used`).
        self.pool[..self.used.min(self.pool.len())]
            .iter()
            .flatten()
            .any(|i| i.hears && i.on)
    }

    /// Hands the block's notes to the devices that hear them (in racks too: they live in the
    /// same pool), before the audio runs.
    pub fn notes(&mut self, events: &[NoteEvent]) {
        for inst in self.live().iter_mut().flatten() {
            if inst.hears && inst.on {
                inst.unit.notes(events);
            }
        }
    }

    pub fn midi_reset(&mut self) {
        for inst in self.pool.iter_mut().flatten() {
            inst.unit.midi_reset();
        }
    }

    /// Whether the top level runs any VST3 insert.
    pub fn has_inserts(&self) -> bool {
        self.order.entries().iter().any(|&e| e >= INSERT_BASE)
    }

    /// [`FreeChain::live_only`] and [`FreeChain::always`] in one pass (for anticipative
    /// processing, which asks both of every track as it hands out blocks).
    pub fn io_use(&self) -> (bool, bool) {
        let (mut live, mut always) = (false, false);
        for i in self.pool[..self.used.min(self.pool.len())].iter().flatten() {
            if i.on {
                live |= i.unit.live_only();
                always |= i.unit.always();
            }
        }
        (live, always)
    }

    /// Whether a device here, on, sends to the interface every block ([`Unit::always`]).
    pub fn always(&self) -> bool {
        self.pool[..self.used.min(self.pool.len())]
            .iter()
            .flatten()
            .any(|i| i.on && i.unit.always())
    }

    /// Whether a device here, on, must run inside the callback ([`Unit::live_only`]).
    pub fn live_only(&self) -> bool {
        self.pool[..self.used.min(self.pool.len())]
            .iter()
            .flatten()
            .any(|i| i.on && i.unit.live_only())
    }

    /// Whether any audio device it runs is on.
    pub fn any_on(&self) -> bool {
        self.top()
            .any(|i| i.on && matches!(i.role, Role::Audio | Role::Rack))
    }

    /// How long what it runs rings on once its input stops.
    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        tail_of(&self.pool, self.order.entries(), frames_per_beat, 0)
    }

    /// The frames its devices (not its plug-ins) make the sound late: in series they add up,
    /// a rack's chains take the longest.
    pub fn latency(&self) -> usize {
        latency_of(&self.pool, self.order.entries(), 0)
    }

    /// The deepest gain reduction among its devices now, dB (0 or below); `limiters` picks
    /// the limiters' alone, otherwise every other device's.
    pub fn reduction(&self, limiters: bool) -> f32 {
        self.pool[..self.used.min(self.pool.len())]
            .iter()
            .flatten()
            .filter(|i| (i.kind == LIMITER) == limiters)
            .map(|i| i.reduction())
            .fold(0.0, f32::min)
    }

    /// Empties every slot, the order and the automation, handing back what it held.
    pub fn clear(&mut self, mut free: impl FnMut(Freed)) {
        for s in self.pool.iter_mut() {
            if let Some(i) = s.take() {
                free(Freed::Instance(i));
            }
        }
        self.used = 0;
        for a in self.autos[..self.auto_count].iter_mut() {
            if let Some(e) = a.envelope.take() {
                free(Freed::Envelope(e));
            }
        }
        self.auto_count = 0;
        self.order = Order::default();
        self.on = false;
        self.refresh();
    }
}

/// Reads number `i` (0 when missing or not finite).
fn f(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0)
}

/// A kind's numbers, made finite (a missing or broken one reads 0): for [`Unit::set`].
pub fn clean<const N: usize>(v: &[f32]) -> [f32; N] {
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(v) {
        *o = if x.is_finite() { *x } else { 0.0 };
    }
    out
}

/// A rack's own unit: the rack runs its chains itself (and an instrument's parameters' holder,
/// which runs nothing).
pub struct Passthrough;

impl Unit for Passthrough {
    fn set(&mut self, _v: &[f32]) {}
}

/// The Limiter's code.
pub const LIMITER: u16 = 13;

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_list(
    pool: &mut [Option<Box<Instance>>],
    inserts: &mut [Option<Box<dyn Plugin>>],
    transport: &Transport,
    list: &[u16],
    left: &mut [f32],
    right: &mut [f32],
    ctx: &Ctx,
    depth: usize,
) {
    let row = ctx.cpu;
    let mut i = 0;
    while i < list.len() {
        let e = list[i];
        i += 1;
        if e >= INSERT_BASE {
            // This insert and the ones right after it, together: plug-ins that can run as one
            // ([`crate::Plugin::process_run`], sandboxes handing the block on) do.
            let mut slots = [0usize; crate::INSERTS];
            let mut k = 0;
            slots[k] = (e - INSERT_BASE) as usize;
            k += 1;
            while k < crate::INSERTS && i < list.len() && list[i] >= INSERT_BASE {
                slots[k] = (list[i] - INSERT_BASE) as usize;
                k += 1;
                i += 1;
            }
            crate::run_inserts(inserts, &slots[..k], transport, left, right, row);
            continue;
        }
        let Some(place) = pool.get_mut(e as usize) else {
            continue;
        };
        let at = crate::cpu::device(e as usize);
        match place.as_deref_mut() {
            Some(inst) if !inst.on || !matches!(inst.role, Role::Audio | Role::Rack) => {}
            Some(inst) if inst.rack.is_none() || inst.modulator => {
                timed(row, at, || inst.unit.process(left, right, ctx))
            }
            Some(_) if depth < DEPTH => {
                // A rack runs its chains over the slots around it: it steps out of the pool
                // while it does (a move, no allocation), so a chain can't reach it.
                let mut inst = place.take().expect("a rack");
                timed(row, at, || {
                    run_rack(pool, inserts, transport, &mut inst, left, right, ctx, depth)
                });
                pool[e as usize] = Some(inst);
            }
            _ => {}
        }
    }
}

/// Runs `f`, adding the time it took to total `at` of the CPU row, if there is one.
#[inline(always)]
pub(crate) fn timed<R>(row: Option<&[AtomicU64]>, at: usize, f: impl FnOnce() -> R) -> R {
    match row.and_then(|r| r.get(at)) {
        Some(total) => {
            let t0 = crate::cpu::now();
            let r = f();
            crate::cpu::add(total, crate::cpu::now().wrapping_sub(t0));
            r
        }
        None => f(),
    }
}

/// One chain of a heavy rack, run side by side with the others ([`crate::parchains`]): its
/// buffer and its devices, lent out of the rack's pool for the block.
#[derive(Default)]
struct ChainJob<'a> {
    c: usize,
    buf: Option<(&'a mut [f32], &'a mut [f32])>,
    lent: crate::parchains::Lent,
}

#[allow(clippy::too_many_arguments)]
fn run_rack(
    pool: &mut [Option<Box<Instance>>],
    inserts: &mut [Option<Box<dyn Plugin>>],
    transport: &Transport,
    inst: &mut Instance,
    left: &mut [f32],
    right: &mut [f32],
    ctx: &Ctx,
    depth: usize,
) {
    let v = inst.eff;
    let Some(rack) = inst.rack.as_deref_mut() else {
        return;
    };
    let n = left.len().min(rack.input[0].len());
    let layout = *rack.layout;
    let count = layout.chains().len();
    if count == 0 || n == 0 {
        return; // an empty rack passes its sound on
    }
    let heard = chains_heard(&v, count);
    // A Multiband or Mid-Side Rack feeds each chain its own band (crate::splitter).
    let split = crate::splitter::split_of(&v[SPLIT_AT..]);
    let branches = split.map_or(0, |(s, _)| s.branches());
    let mid_side = matches!(split, Some((crate::splitter::Split::MidSide, _)));
    // Each chain's delay; the faster ones are held back to the slowest (racks::Pdc).
    let mut lat = [0usize; RACK_CHAINS];
    for (c, chain) in layout.chains().iter().enumerate() {
        if !chain.entries().is_empty() {
            lat[c] = crate::racks::order_latency(pool, inserts, chain.entries(), depth + 1);
        }
    }
    let most = lat.iter().copied().max().unwrap_or(0);
    rack.pdc.begin();
    let [il, ir] = &mut rack.input;
    il[..n].copy_from_slice(&left[..n]);
    ir[..n].copy_from_slice(&right[..n]);
    if let Some((s, freqs)) = split {
        rack.split.set(s, &freqs);
        rack.split
            .set_linear(crate::splitter::linear_of(&v[SPLIT_AT..]));
        if !rack.splitting {
            rack.split.reset();
        }
        rack.split.split(&il[..n], &ir[..n]);
    }
    rack.splitting = split.is_some();
    // Each chain's gains, and the chains that run this block (a split feeds only as many
    // chains as it has bands).
    let chains = if split.is_some() {
        count.min(branches)
    } else {
        count
    };
    let mut gains = [([0.0f32; 2], [0.0f32; 2]); RACK_CHAINS];
    let mut runs = [0usize; RACK_CHAINS];
    let mut running = 0;
    for c in 0..chains {
        let target = if heard & (1 << c) != 0 {
            if split.is_some() {
                crate::splitter::band_gains(v[MACROS + 4 * c], v[MACROS + 4 * c + 1])
            } else {
                chain_gains(&v, c)
            }
        } else {
            [0.0, 0.0]
        };
        let from = rack.current[c];
        rack.current[c] = target;
        if from == [0.0, 0.0] && target == [0.0, 0.0] {
            continue;
        }
        gains[c] = (from, target);
        runs[running] = c;
        running += 1;
    }
    // Each chain's buffer: its band, or a copy of the input.
    let RackState {
        split: splitter,
        chain_bufs,
        sum,
        pdc,
        cost,
        ..
    } = rack;
    let mut bufs: [Option<(&mut [f32], &mut [f32])>; RACK_CHAINS] = Default::default();
    if split.is_some() {
        for (c, b) in splitter.branches_mut().into_iter().enumerate() {
            bufs[c] = Some(b);
        }
    } else {
        for (c, [wl, wr]) in chain_bufs.iter_mut().enumerate().take(chains) {
            if gains[c] != ([0.0; 2], [0.0; 2]) {
                wl[..n].copy_from_slice(&il[..n]);
                wr[..n].copy_from_slice(&ir[..n]);
            }
            bufs[c] = Some((&mut wl[..n], &mut wr[..n]));
        }
    }
    // The chains, side by side when heavy and apart (crate::parchains).
    let parallel = running > 1
        && cost.heavy()
        && crate::parchains::apart(
            pool,
            runs[..running].iter().map(|&c| layout.chains[c].entries()),
        );
    let run = |pool: &mut [Option<Box<Instance>>],
               inserts: &mut [Option<Box<dyn Plugin>>],
               c: usize,
               buf: &mut Option<(&mut [f32], &mut [f32])>| {
        let Some((wl, wr)) = buf.as_mut() else { return };
        run_list(
            pool,
            inserts,
            transport,
            layout.chains[c].entries(),
            wl,
            wr,
            ctx,
            depth + 1,
        );
        if mid_side {
            crate::splitter::fold_mid_side(wl, wr, c == 1);
        }
    };
    if parallel {
        // Each chain's job holds its own buffer and its devices, lent (moved) out of the pool
        // and back after: the jobs share nothing they change (crate::parchains::run_each).
        let mut jobs: [ChainJob; RACK_CHAINS] = Default::default();
        for (job, &c) in jobs.iter_mut().zip(&runs[..running]) {
            job.c = c;
            job.buf = bufs[c].take();
            job.lent.take(pool, inserts, layout.chains[c].entries());
        }
        crate::parchains::run_each(&mut jobs[..running], cost, &|job: &mut ChainJob| {
            let ChainJob { c, buf, lent } = job;
            run(&mut lent.pool, &mut lent.inserts, *c, buf);
        });
        for job in &mut jobs[..running] {
            job.lent
                .give_back(pool, inserts, layout.chains[job.c].entries());
            bufs[job.c] = job.buf.take();
        }
    } else {
        crate::parchains::in_order(cost, || {
            for &c in &runs[..running] {
                run(pool, inserts, c, &mut bufs[c]);
            }
        });
    }
    // Summed in chain order.
    let [sl, sr] = sum;
    sl[..n].fill(0.0);
    sr[..n].fill(0.0);
    for &c in &runs[..running] {
        let Some((wl, wr)) = bufs[c].as_mut() else {
            continue;
        };
        let (from, target) = gains[c];
        match pdc.bus(most - lat[c], n) {
            Some((bl, br)) => dsp::apply_ramp_add(wl, wr, from, target, bl, br),
            None => dsp::apply_ramp_add(wl, wr, from, target, &mut sl[..n], &mut sr[..n]),
        };
    }
    // Bands with no chain of their own pass as they are (held back as the slowest chain).
    for (c, buf) in bufs.iter_mut().enumerate().take(branches).skip(count) {
        let Some((wl, wr)) = buf.as_mut() else {
            continue;
        };
        if mid_side {
            crate::splitter::fold_mid_side(wl, wr, c == 1);
        }
        match pdc.bus(most, n) {
            Some((bl, br)) => dsp::apply_ramp_add(wl, wr, [1.0; 2], [1.0; 2], bl, br),
            None => dsp::apply_ramp_add(wl, wr, [1.0; 2], [1.0; 2], &mut sl[..n], &mut sr[..n]),
        };
    }
    pdc.finish(&mut sl[..n], &mut sr[..n]);
    left[..n].copy_from_slice(&sl[..n]);
    right[..n].copy_from_slice(&sr[..n]);
}

pub(crate) fn tail_of(
    pool: &[Option<Box<Instance>>],
    list: &[u16],
    beat: f64,
    depth: usize,
) -> u64 {
    let mut t = 0u64;
    for &e in list {
        let Some(inst) = pool.get(e as usize).and_then(|s| s.as_deref()) else {
            continue;
        };
        if !inst.on {
            continue;
        }
        let own = match &inst.rack {
            Some(r) if depth < DEPTH => r
                .layout
                .chains()
                .iter()
                .map(|c| tail_of(pool, c.entries(), beat, depth + 1))
                .max()
                .unwrap_or(0),
            _ => inst.unit.tail(beat),
        };
        // In series the tails add up, at most: the longest is a fair measure.
        t = t.max(own);
    }
    t
}

pub(crate) fn latency_of(pool: &[Option<Box<Instance>>], list: &[u16], depth: usize) -> usize {
    let mut t = 0;
    for &e in list {
        let Some(inst) = pool.get(e as usize).and_then(|s| s.as_deref()) else {
            continue;
        };
        if !inst.on {
            continue;
        }
        if let Some(c) = inst.chains.as_deref() {
            if inst.role == Role::Instrument && depth < DEPTH {
                t += c.latency(pool, depth);
            }
            continue;
        }
        t += match &inst.rack {
            Some(r) if depth < DEPTH => {
                // A Multiband Rack's linear-phase bands come late by their filters' delay.
                let split = if inst.role == Role::Rack {
                    crate::splitter::split_latency(&inst.eff[SPLIT_AT..])
                } else {
                    0
                };
                split
                    + r.layout
                        .chains()
                        .iter()
                        .map(|c| latency_of(pool, c.entries(), depth + 1))
                        .max()
                        .unwrap_or(0)
            }
            _ => inst.unit.latency(),
        };
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: MakeCtx = MakeCtx {
        max_block: 256,
        lookahead: false,
    };

    fn ctx() -> Ctx<'static> {
        Ctx {
            clock: effects::Clock::STOPPED,
            keys: [None; SIDECHAINS],
            lookahead: false,
            cpu: None,
            io: crate::external::Io::NONE,
        }
    }

    fn transport() -> Transport {
        Transport {
            playing: false,
            position: 0,
            bpm: 120.0,
            beats: 4,
            unit: 4,
            offset: 0,
            anchor: (0, 0.0),
            bar_from: 0.0,
        }
    }

    fn run(ch: &mut FreeChain, l: &mut [f32], r: &mut [f32]) {
        let mut inserts: [Option<Box<dyn Plugin>>; 0] = [];
        ch.process(&mut inserts, &transport(), l, r, &ctx());
    }

    fn utility(gain_db: f32) -> Vec<f32> {
        vec![1.0, gain_db, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]
    }

    #[test]
    fn every_kind_has_a_unique_code_and_name_and_makes() {
        let all: Vec<_> = kinds().collect();
        assert!(all.len() > 50);
        for (i, k) in all.iter().enumerate() {
            assert!(
                all[..i]
                    .iter()
                    .all(|o| o.code != k.code && o.name != k.name),
                "{k:?}"
            );
            assert!(k.floats <= FLOATS);
            let inst = make(k.code, true, &[], &M).expect("makes");
            assert_eq!(inst.kind, k.code);
            assert_eq!(kind_named(k.name).map(|x| x.code), Some(k.code));
            assert_eq!(inst.modulator, crate::modulators::is_modulator(k.code));
        }
        assert!(make(999, true, &[], &M).is_none());
    }

    #[test]
    fn the_per_block_loops_stop_at_the_last_slot_in_use() {
        let mut ch = FreeChain::new(8);
        assert_eq!(ch.used, 0);
        assert!(ch.set(1, make(5, true, &utility(0.0), &M), drop));
        assert!(ch.set(5, make(5, true, &utility(0.0), &M), drop));
        assert_eq!(ch.used, 6);
        // An instrument's parameters' holder, past the devices.
        let holder = kinds().find(|k| k.role == Role::Params).unwrap();
        let p = ch.params_slot(Some(3));
        assert!(ch.set(p, make(holder.code, true, &[], &M), drop));
        assert_eq!(ch.used, p + 1);
        assert_eq!(ch.live().len(), p + 1);
        // Emptying the last falls back to the one before it; one in the middle leaves it.
        assert!(ch.set(p, None, drop));
        assert_eq!(ch.used, 6);
        assert!(ch.set(1, None, drop));
        assert_eq!(ch.used, 6);
        assert!(ch.set(5, None, drop));
        assert_eq!(ch.used, 0);
        // A refused device changes nothing.
        assert!(!ch.set(p, make(5, true, &utility(0.0), &M), drop));
        assert_eq!(ch.used, 0);
        assert!(ch.set(7, make(5, true, &utility(0.0), &M), drop));
        ch.clear(drop);
        assert_eq!(ch.used, 0);
    }

    #[test]
    fn two_utilities_in_series_add_up_and_bypass_skips() {
        let mut ch = FreeChain::new(8);
        assert!(ch.set(0, make(5, true, &utility(-6.0), &M), drop));
        assert!(ch.set(3, make(5, true, &utility(-6.0), &M), drop));
        ch.set_order(Order::new(&[3, 0]));
        let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
        run(&mut ch, &mut l, &mut r);
        // The utility glides its gain over a block: the end is where it lands.
        let want = 10f32.powf(-12.0 / 20.0);
        assert!((l[63] - want).abs() < 1e-3, "{}", l[63]);
        ch.set_params(3, &DeviceParams::new(false, &utility(-6.0)));
        let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
        for _ in 0..4 {
            l.fill(1.0);
            r.fill(1.0);
            run(&mut ch, &mut l, &mut r);
        }
        assert!((l[63] - 10f32.powf(-6.0 / 20.0)).abs() < 1e-3, "{}", l[63]);
    }

    #[test]
    fn a_rack_sums_its_chains_with_their_volumes() {
        let mut ch = FreeChain::new(8);
        let mut rv = [0.0; RACK_FLOATS];
        rack_defaults(&mut rv);
        rv[MACROS + 4] = 0.5; // chain 2 at half
        assert!(ch.set(0, make(RACK, true, &rv, &M), drop));
        assert!(ch.set(1, make(5, true, &utility(0.0), &M), drop));
        assert!(ch.set(2, make(5, true, &utility(0.0), &M), drop));
        let mut layout = RackLayout {
            count: 2,
            ..Default::default()
        };
        layout.chains[0] = Order::new(&[1]);
        layout.chains[1] = Order::new(&[2]);
        ch.set_layout(0, Box::new(layout)).unwrap();
        ch.set_order(Order::new(&[0]));
        let mut out = 0.0;
        for _ in 0..3 {
            let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
            run(&mut ch, &mut l, &mut r);
            out = l[63];
        }
        // Centred chains: -3 dB each side (equal power), so (1 + 0.5) * 0.7071.
        assert!(
            (out - 1.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3,
            "{out}"
        );
        // Solo the second: only it is heard.
        rv[MACROS + 4 + 3] = 1.0;
        ch.set_params(0, &DeviceParams::new(true, &rv));
        for _ in 0..3 {
            let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
            run(&mut ch, &mut l, &mut r);
            out = l[63];
        }
        assert!(
            (out - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3,
            "{out}"
        );
    }

    #[test]
    fn a_macro_moves_two_params_between_min_and_max() {
        let mut ch = FreeChain::new(8);
        let mut rv = [0.0; RACK_FLOATS];
        rack_defaults(&mut rv);
        assert!(ch.set(0, make(RACK, true, &rv, &M), drop));
        assert!(ch.set(1, make(5, true, &utility(0.0), &M), drop));
        assert!(ch.set(2, make(5, true, &utility(0.0), &M), drop));
        let mut layout = RackLayout {
            count: 1,
            map_count: 2,
            ..Default::default()
        };
        layout.chains[0] = Order::new(&[1, 2]);
        layout.maps[0] = MacroMap {
            macro_index: 0,
            target: 1,
            param: 1,
            min: 0.0,
            max: -12.0,
            log: false,
            ..Default::default()
        };
        layout.maps[1] = MacroMap {
            macro_index: 0,
            target: 2,
            param: 2,
            min: 1.0,
            max: 0.0,
            log: false,
            ..Default::default()
        };
        ch.set_layout(0, Box::new(layout)).unwrap();
        ch.set_order(Order::new(&[0]));
        assert!(ch.moving());
        rv[0] = 0.5;
        ch.set_params(0, &DeviceParams::new(true, &rv));
        let mut inserts: [Option<Box<dyn Plugin>>; 0] = [];
        ch.drive(0, &mut inserts);
        assert_eq!(ch.get(1).unwrap().values()[1], -6.0);
        assert_eq!(ch.get(2).unwrap().values()[2], 0.5);
        assert_eq!(
            macro_value(
                &MacroMap {
                    min: 100.0,
                    max: 10_000.0,
                    log: true,
                    ..Default::default()
                },
                0.5
            ),
            1000.0
        );
    }

    #[test]
    fn automation_moves_one_instance_and_comes_back_off() {
        let mut ch = FreeChain::new(4);
        assert!(ch.set(0, make(5, true, &utility(0.0), &M), drop));
        assert!(ch.set(1, make(5, true, &utility(0.0), &M), drop));
        ch.set_order(Order::new(&[0, 1]));
        let env = Arc::new(Envelope::new(vec![(0, -10.0)]));
        assert!(ch.set_auto(1, 1, Some(env)).unwrap().is_none());
        let mut inserts: [Option<Box<dyn Plugin>>; 0] = [];
        ch.drive(64, &mut inserts);
        assert_eq!(ch.get(1).unwrap().values()[1], -10.0);
        assert_eq!(ch.get(0).unwrap().values()[1], 0.0);
        assert!(ch.set_auto(1, 1, None).unwrap().is_some());
        ch.drive(64, &mut inserts);
        assert_eq!(ch.get(1).unwrap().values()[1], 0.0);
        assert!(!ch.moving());
    }

    #[test]
    fn chains_heard_follows_mute_and_solo() {
        let mut v = [0.0; RACK_FLOATS];
        rack_defaults(&mut v);
        assert_eq!(chains_heard(&v, 3), 0b111);
        v[MACROS + 4 + 2] = 1.0; // mute chain 2
        assert_eq!(chains_heard(&v, 3), 0b101);
        v[MACROS + 8 + 3] = 1.0; // solo chain 3
        assert_eq!(chains_heard(&v, 3), 0b100);
    }
}
