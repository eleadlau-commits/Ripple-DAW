//! Instrument Racks, Drum Racks and MIDI Effect Racks: parallel chains chosen per note.
//!
//! An **Instrument Rack** sits where a track's instrument does. Each of its chains holds a
//! built-in instrument ([`crate::instrument::Builtin`], one per chain, kept on the track) and
//! its own audio effects (slots of the track's free chain, in an [`Order`]). A note goes to every
//! chain whose key and velocity zones it falls in and whose chain-select zone holds the rack's
//! selector; the chains are summed with their volume, pan, mute and solo.
//!
//! A **Drum Rack** is the same, with a chain per pad: a pad's key zone is the one note it
//! receives, it plays its instrument at its own note ([`ChainSpec::play`]), pads of a choke
//! group cut each other off, and each pad sends to the rack's return chains ([`RETURNS`]),
//! which are summed with the pads (Live's Drum Rack return chains).
//!
//! A **MIDI Effect Rack** sits among a track's MIDI effects: each chain hears the notes in its
//! zones, runs its MIDI effects over them, and what all chains make is merged.
//!
//! **Zones** ([`Zone`]): a range `lo..=hi` (notes, velocities or the selector's 0..127) with a
//! fade at each end, inside the range: across `fade_lo` steps up from `lo` (and down from `hi`)
//! a note's level rises from nearly nothing to full. A key or velocity fade scales the note's
//! velocity (as Live's MIDI Effect Racks do; the instruments' velocity sensitivity then sets how
//! much quieter it is); a chain-select fade scales the chain's volume, so moving the selector
//! crossfades chains.
//!
//! **Round Robin** ([`ChainLayout::round_robin`], Live 13): in place of the chain selector, each
//! note-on goes to one chain, the next in turn among those whose key and velocity zones take
//! it ([`round_robin`]), so repeated notes cycle through the chains (1, 2, 3, 1, ...).
//!
//! **Limits.** [`CHAINS`] chains a rack (128: one per note, for a Drum Rack; the page lets an
//! Instrument or MIDI Effect Rack have 16), [`RETURNS`] return chains a Drum Rack, and the
//! effects inside take the owner's free-chain slots ([`crate::chain::SLOTS`]). Everything is
//! made on the control side ([`ChainLayout`] by [`crate::Command::SetChainLayout`], the state
//! with the rack's device): the audio thread only reads them.

use crate::chain::{self, Ctx, Instance, Order, ORDER};
use crate::instrument::Builtin;
use crate::{dsp, NoteEvent, Plugin, Transport};

/// Chains a rack holds: a Drum Rack's pads, or an Instrument or MIDI Effect Rack's chains.
pub const CHAINS: usize = 128;
/// A Drum Rack's return chains (Live's six).
pub const RETURNS: usize = 6;
/// Choke groups (1..=16; 0 is none).
pub const CHOKE_GROUPS: u8 = 16;
/// Events one block can hold in a MIDI Effect Rack (as the engine's block).
pub const EVENTS: usize = 1024;
/// Where rack chains' lanes start: a command for a built-in instrument naming
/// `CHAIN_LANE + track * CHAINS + chain` sets the instrument of chain `chain` of that track's
/// Instrument or Drum Rack (`RETURN_LANE` for returns is below it, the master above).
pub const CHAIN_LANE: usize = 0x10000;
/// Tracks whose chains have lanes.
pub const CHAIN_TRACKS: usize = 512;
/// A [`ChainSpec::play`] that plays the note as it came.
pub const PLAY_AS_IS: u8 = 255;

/// The lane of chain `chain` of `track`'s rack.
pub fn chain_lane(track: usize, chain: usize) -> usize {
    CHAIN_LANE + track * CHAINS + chain
}

/// The track and chain a chain lane names.
pub fn chain_of(lane: usize) -> Option<(usize, usize)> {
    let x = lane.checked_sub(CHAIN_LANE)?;
    (x < CHAIN_TRACKS * CHAINS).then_some((x / CHAINS, x % CHAINS))
}

/// A key, velocity or chain-select zone: `lo..=hi` (0..127) with fades inside each end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zone {
    pub lo: f32,
    pub hi: f32,
    pub fade_lo: f32,
    pub fade_hi: f32,
}

impl Default for Zone {
    fn default() -> Self {
        Self {
            lo: 0.0,
            hi: 127.0,
            fade_lo: 0.0,
            fade_hi: 0.0,
        }
    }
}

impl Zone {
    pub fn new(lo: f32, hi: f32, fade_lo: f32, fade_hi: f32) -> Self {
        Self {
            lo,
            hi,
            fade_lo,
            fade_hi,
        }
    }
}

/// How loud a zone lets value `v` through: 0 outside it, 1 inside its fades, and across a fade
/// rising in equal steps to full (at `lo` itself `1 / (fade_lo + 1)`).
pub fn zone_gain(z: &Zone, v: f32) -> f32 {
    if !(v >= z.lo && v <= z.hi) {
        return 0.0;
    }
    let mut g = 1.0f32;
    if z.fade_lo > 0.0 {
        g = g.min((v - z.lo + 1.0) / (z.fade_lo + 1.0));
    }
    if z.fade_hi > 0.0 {
        g = g.min((z.hi - v + 1.0) / (z.fade_hi + 1.0));
    }
    g.clamp(0.0, 1.0)
}

/// One chain of a rack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChainSpec {
    /// Its effects (slots of the owner's free chain, or VST3 insert slots).
    pub order: Order,
    pub key: Zone,
    pub vel: Zone,
    pub sel: Zone,
    /// Volume as a gain (0..4), pan -1..1.
    pub volume: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    /// Its choke group, 1..=[`CHOKE_GROUPS`], or 0 for none (Drum Rack pads).
    pub choke: u8,
    /// The note its instrument hears, or [`PLAY_AS_IS`] (Drum Rack pads play theirs).
    pub play: u8,
    /// How much it sends to each return chain (gains 0..1, after its volume and pan).
    pub sends: [f32; RETURNS],
}

impl Default for ChainSpec {
    fn default() -> Self {
        Self {
            order: Order::default(),
            key: Zone::default(),
            vel: Zone::default(),
            sel: Zone::default(),
            volume: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            choke: 0,
            play: PLAY_AS_IS,
            sends: [0.0; RETURNS],
        }
    }
}

/// One of a Drum Rack's return chains.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReturnSpec {
    pub order: Order,
    pub volume: f32,
    pub pan: f32,
    pub mute: bool,
}

impl Default for ReturnSpec {
    fn default() -> Self {
        Self {
            order: Order::default(),
            volume: 1.0,
            pan: 0.0,
            mute: false,
        }
    }
}

/// A rack's chains and return chains ([`crate::Command::SetChainLayout`]; boxed, given back).
#[derive(Debug, Clone, PartialEq)]
pub struct ChainLayout {
    pub chains: [ChainSpec; CHAINS],
    pub count: usize,
    pub returns: [ReturnSpec; RETURNS],
    pub return_count: usize,
    /// Each note-on goes to the next chain in turn that takes it, and the chain selector is
    /// left out ([`round_robin`]).
    pub round_robin: bool,
}

impl Default for ChainLayout {
    fn default() -> Self {
        Self {
            chains: [ChainSpec::default(); CHAINS],
            count: 0,
            returns: [ReturnSpec::default(); RETURNS],
            return_count: 0,
            round_robin: false,
        }
    }
}

impl ChainLayout {
    pub fn chains(&self) -> &[ChainSpec] {
        &self.chains[..self.count.min(CHAINS)]
    }

    pub fn returns(&self) -> &[ReturnSpec] {
        &self.returns[..self.return_count.min(RETURNS)]
    }

    /// Which chains are heard: those not muted, or only the soloed ones when any is.
    pub fn heard(&self) -> u128 {
        let chains = self.chains();
        let solo = chains.iter().any(|c| c.solo);
        chains.iter().enumerate().fold(0, |m, (i, c)| {
            let on = if solo { c.solo } else { !c.mute };
            m | ((on as u128) << i)
        })
    }
}

/// A chain's volume and pan as left and right gains: a balance, so a centred chain at 0 dB
/// passes its instrument's sound unchanged (as the track's own instrument plays it).
pub fn chain_gains(volume: f32, pan: f32) -> [f32; 2] {
    let v = volume.max(0.0);
    let p = if pan.is_finite() {
        pan.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    [v * (1.0 - p).min(1.0), v * (1.0 + p).min(1.0)]
}

/// Numbers per chain in [`ChainLayout::from_floats`] before its entries: key, velocity and
/// chain-select zones (lo, hi, fade lo, fade hi each), volume, pan, mute, solo, choke group,
/// play note (or [`PLAY_AS_IS`]), the sends, then the count of entries.
pub const CHAIN_FIELDS: usize = 12 + 6 + RETURNS + 1;
/// Numbers per return chain before its entries: volume, pan, mute, the count of entries.
pub const RETURN_FIELDS: usize = 4;
/// The most numbers a layout takes (the last says whether it plays Round Robin).
pub const LAYOUT_FLOATS: usize =
    CHAINS * (CHAIN_FIELDS + ORDER) + RETURNS * (RETURN_FIELDS + ORDER) + 1;

impl ChainLayout {
    /// A layout from the page's numbers (core/lite.js `chainLayoutFloats`): `chains` chains
    /// then `returns` return chains, each its fields then its entries ([`CHAIN_FIELDS`],
    /// [`RETURN_FIELDS`]), then 1 for [`ChainLayout::round_robin`] (absent: 0). What runs
    /// short reads as nothing.
    pub fn from_floats(v: &[f32], chains: usize, returns: usize) -> Self {
        let mut l = Self::default();
        let g = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let zone = |i: usize| Zone::new(g(i), g(i + 1), g(i + 2).max(0.0), g(i + 3).max(0.0));
        let entries = |at: usize, n: usize, out: &mut Order| {
            let mut list = [0u16; ORDER];
            let n = n.min(ORDER);
            for (k, e) in list.iter_mut().take(n).enumerate() {
                *e = g(at + k).clamp(0.0, u16::MAX as f32) as u16;
            }
            *out = Order::new(&list[..n]);
        };
        let mut at = 0;
        l.count = chains.min(CHAINS);
        for c in 0..l.count {
            let s = &mut l.chains[c];
            s.key = zone(at);
            s.vel = zone(at + 4);
            s.sel = zone(at + 8);
            s.volume = g(at + 12).clamp(0.0, 4.0);
            s.pan = g(at + 13).clamp(-1.0, 1.0);
            s.mute = g(at + 14) != 0.0;
            s.solo = g(at + 15) != 0.0;
            s.choke = g(at + 16).clamp(0.0, CHOKE_GROUPS as f32) as u8;
            s.play = g(at + 17).clamp(0.0, 255.0) as u8;
            for (r, x) in s.sends.iter_mut().enumerate() {
                *x = g(at + 18 + r).clamp(0.0, 1.0);
            }
            let n = g(at + CHAIN_FIELDS - 1).max(0.0) as usize;
            entries(at + CHAIN_FIELDS, n, &mut s.order);
            at += CHAIN_FIELDS + n.min(ORDER);
        }
        l.return_count = returns.min(RETURNS);
        for r in 0..l.return_count {
            let s = &mut l.returns[r];
            s.volume = g(at).clamp(0.0, 4.0);
            s.pan = g(at + 1).clamp(-1.0, 1.0);
            s.mute = g(at + 2) != 0.0;
            let n = g(at + 3).max(0.0) as usize;
            entries(at + RETURN_FIELDS, n, &mut s.order);
            at += RETURN_FIELDS + n.min(ORDER);
        }
        l.round_robin = g(at) != 0.0;
        l
    }
}

/// How loud chain `c` plays a note-on of `pitch` at `velocity` (0..1): its key and velocity
/// zones' gains (0: it doesn't get it).
pub fn note_gain(spec: &ChainSpec, pitch: u8, velocity: f32) -> f32 {
    zone_gain(&spec.key, pitch as f32) * zone_gain(&spec.vel, (velocity * 127.0).round())
}

/// Round Robin: the chain a note-on goes to among `takers` (a bit per chain that would take
/// it), the first at or after `next` and round to the start; `None` when no chain takes it.
/// The caller's next turn starts one past it.
pub fn round_robin(next: usize, takers: u128) -> Option<usize> {
    if takers == 0 {
        return None;
    }
    let from = if next >= 128 {
        0
    } else {
        takers >> next << next
    };
    Some(if from != 0 { from } else { takers }.trailing_zeros() as usize)
}

/// For a Round Robin layout, the chain each of the block's note-ons goes to, as a bit per
/// event in `picks` (0 for anything else): among the first `count` chains that are `heard`,
/// that `can` play, and whose key and velocity zones take the note, in turn from `next`.
#[allow(clippy::too_many_arguments)]
fn choose(
    layout: &ChainLayout,
    next: &mut usize,
    picks: &mut Vec<u128>,
    events: &[NoteEvent],
    count: usize,
    heard: u128,
    can: impl Fn(usize) -> bool,
) {
    picks.clear();
    for e in events.iter().take(EVENTS) {
        let mut bit = 0;
        if e.is_note() && e.on {
            let mut takers = 0u128;
            for (c, spec) in layout.chains()[..count].iter().enumerate() {
                if heard & (1 << c) != 0 && can(c) && note_gain(spec, e.pitch, e.velocity) > 0.0 {
                    takers |= 1 << c;
                }
            }
            if let Some(c) = round_robin(*next, takers) {
                bit = 1u128 << c;
                *next = c + 1;
            }
        }
        picks.push(bit);
    }
}

/// Delay compensation inside a rack: chains whose effects add less delay than the slowest
/// chain's are held back by the difference, so the chains sum sample-aligned (a look-ahead
/// limiter in one chain no longer combs against the dry chain beside it), as Live's racks do.
/// Chains that need the same delay share one line: they are summed into a bus and the bus is
/// delayed once, so a Drum Rack of 128 pads with a limiter on one needs one line, not 127.
/// [`PDC_BUSES`] different delays can be made at once (a chain needing a fifth is heard
/// unaligned), each up to [`CHAIN_PDC`] frames. Fixed buffers, made with the rack.
pub const PDC_BUSES: usize = 4;
/// The longest delay a chain is held back by (85 ms: the spectral devices' 2,048 frames and
/// most plug-ins' look-ahead fit).
pub const CHAIN_PDC: usize = 4096;

struct PdcBus {
    delay: dsp::Delay,
    /// The delay this bus makes, and whether a chain added into it this block.
    d: usize,
    used: bool,
    buf: [Vec<f32>; 2],
}

/// A rack's delay-compensation buses ([`PDC_BUSES`]).
pub struct Pdc {
    buses: Vec<PdcBus>,
}

/// Which bus makes delay `d` (`ds`: each bus's delay, `busy`: whether it is in use, this block
/// or still ringing): the one already making it, else a free one; `None` when all are busy
/// making others.
pub fn pick_bus(ds: &[usize], busy: &[bool], d: usize) -> Option<usize> {
    (0..ds.len())
        .find(|&i| ds[i] == d && busy[i])
        .or_else(|| (0..ds.len()).find(|&i| ds[i] == d))
        .or_else(|| (0..ds.len()).find(|&i| !busy[i]))
}

impl Pdc {
    /// Buses for blocks up to `max_block` frames (none for 0: a rack that keeps no audio).
    pub fn new(max_block: usize) -> Self {
        let buses = if max_block == 0 { 0 } else { PDC_BUSES };
        Self {
            buses: (0..buses)
                .map(|_| PdcBus {
                    delay: dsp::Delay::new(CHAIN_PDC),
                    d: 0,
                    used: false,
                    buf: [vec![0.0; max_block], vec![0.0; max_block]],
                })
                .collect(),
        }
    }

    /// Starts a block: no bus has been added to yet.
    pub fn begin(&mut self) {
        for b in &mut self.buses {
            b.used = false;
        }
    }

    /// Where a chain that must be held back `d` frames adds its `n` frames: a bus (cleared on
    /// its first use in the block), or `None` to add it straight to the rack's output (`d` is
    /// 0, or every bus makes another delay).
    pub fn bus(&mut self, d: usize, n: usize) -> Option<(&mut [f32], &mut [f32])> {
        if d == 0 || self.buses.is_empty() {
            return None;
        }
        let d = d.min(CHAIN_PDC);
        let mut ds = [0usize; PDC_BUSES];
        let mut busy = [false; PDC_BUSES];
        for (i, b) in self.buses.iter().enumerate() {
            ds[i] = b.d;
            busy[i] = b.used || b.delay.ringing();
        }
        let i = pick_bus(&ds[..self.buses.len()], &busy[..self.buses.len()], d)?;
        let b = &mut self.buses[i];
        if b.d != d {
            if b.delay.ringing() {
                b.delay.set(d); // a latency changed: crossfade to the new delay
            } else {
                b.delay.forget();
                b.delay.set(d);
            }
            b.d = d;
        }
        let n = n.min(b.buf[0].len());
        let [l, r] = &mut b.buf;
        if !b.used {
            l[..n].fill(0.0);
            r[..n].fill(0.0);
            b.used = true;
        }
        Some((&mut l[..n], &mut r[..n]))
    }

    /// Ends a block: each bus in use or still ringing is delayed and added to `left` and
    /// `right`. Whether any added sound.
    pub fn finish(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let mut any = false;
        for b in &mut self.buses {
            if !b.used && !b.delay.ringing() {
                continue;
            }
            let n = left.len().min(right.len()).min(b.buf[0].len());
            let [l, r] = &mut b.buf;
            if !b.used {
                l[..n].fill(0.0);
                r[..n].fill(0.0);
            }
            b.delay.process(&mut l[..n], &mut r[..n], b.used);
            for i in 0..n {
                left[i] += l[i];
                right[i] += r[i];
            }
            any = true;
        }
        any
    }

    /// Whether a bus still has sound to let out.
    pub fn ringing(&self) -> bool {
        self.buses.iter().any(|b| b.delay.ringing())
    }

    /// Drops what the buses hold (the playhead jumped).
    pub fn forget(&mut self) {
        for b in &mut self.buses {
            b.delay.forget();
        }
    }
}

/// The delay a chain's effects add: its built-in devices' ([`chain::latency_of`]) and its VST3
/// inserts' (which the rack's own report leaves out of the track's compensation, but which
/// must line up with the other chains all the same).
pub fn order_latency(
    pool: &[Option<Box<Instance>>],
    inserts: &[Option<Box<dyn Plugin>>],
    entries: &[u16],
    depth: usize,
) -> usize {
    let mut t = chain::latency_of(pool, entries, depth);
    for &e in entries {
        if e >= chain::INSERT_BASE {
            if let Some(p) = inserts
                .get((e - chain::INSERT_BASE) as usize)
                .and_then(Option::as_ref)
            {
                t += p.latency() as usize;
            }
        }
    }
    t
}

/// Each chain's delay, and the slowest's: kept until a device, its settings or the layout
/// change ([`RackChains::latency_moved`]), and worked out every block only while a VST3 plug-in
/// (whose latency can change under it) plays in a chain.
struct Latencies {
    per: [u32; CHAINS],
    most: usize,
    stale: bool,
    plugins: bool,
}

impl Default for Latencies {
    fn default() -> Self {
        Self {
            per: [0; CHAINS],
            most: 0,
            stale: true,
            plugins: false,
        }
    }
}

impl Latencies {
    /// The slowest of the first `count` chains' delays, each chain's in `per`.
    fn of(
        &mut self,
        layout: &ChainLayout,
        pool: &[Option<Box<Instance>>],
        inserts: &[Option<Box<dyn Plugin>>],
        players: &[Option<Box<dyn Plugin>>],
        count: usize,
    ) -> usize {
        let playing = players.iter().take(count).any(Option::is_some);
        if !self.stale && !self.plugins && !playing {
            return self.most;
        }
        let mut most = 0;
        let mut plugins = playing;
        for c in 0..count {
            let fx = layout.chains[c].order.entries();
            plugins |= fx.iter().any(|&e| e >= chain::INSERT_BASE);
            let mut l = if fx.is_empty() {
                0
            } else {
                order_latency(pool, inserts, fx, 1)
            };
            // A VST3 instrument's own delay (its notes sound that late).
            if let Some(pl) = players.get(c).and_then(Option::as_ref) {
                l += pl.latency() as usize;
            }
            self.per[c] = l as u32;
            most = most.max(l);
        }
        self.most = most;
        self.plugins = plugins;
        self.stale = false;
        most
    }
}

/// A rack's running state (made with its device, on the control side).
pub struct RackChains {
    pub layout: Box<ChainLayout>,
    /// Per note, the chains a note-on of it went to (so its note-off follows, whatever the
    /// zones or the selector do meanwhile).
    held: [u128; 128],
    /// Each chain's left and right gains at the end of the last block, and its sends'.
    current: [[f32; 2]; CHAINS],
    send_current: [[f32; RETURNS]; CHAINS],
    ret_current: [[f32; 2]; RETURNS],
    /// Frames each chain's effects (and each return's) still ring for.
    ring: [u64; CHAINS],
    ret_ring: [u64; RETURNS],
    work: [Vec<f32>; 2],
    rets: [[Vec<f32>; 2]; RETURNS],
    /// Per event of the block, the choke groups its note-on hits (Drum Racks).
    groups: Vec<u32>,
    /// A MIDI Effect Rack's events: one chain's, and every chain's merged.
    ev_chain: Vec<NoteEvent>,
    ev_out: Vec<NoteEvent>,
    /// Each chain's effects' delay, and the compensation that lines them up.
    lat: Latencies,
    pub pdc: Pdc,
    /// Round Robin: the chain whose turn is next, and each event's chosen chain this block.
    rr_next: usize,
    picks: Vec<u128>,
}

impl RackChains {
    pub fn new(max_block: usize) -> Self {
        let buf = || [vec![0.0; max_block], vec![0.0; max_block]];
        Self {
            layout: Box::default(),
            held: [0; 128],
            current: [[0.0; 2]; CHAINS],
            send_current: [[0.0; RETURNS]; CHAINS],
            ret_current: [[0.0; 2]; RETURNS],
            ring: [0; CHAINS],
            ret_ring: [0; RETURNS],
            work: buf(),
            rets: std::array::from_fn(|_| buf()),
            groups: Vec::with_capacity(EVENTS),
            ev_chain: Vec::with_capacity(EVENTS),
            ev_out: Vec::with_capacity(EVENTS),
            lat: Latencies::default(),
            pdc: Pdc::new(max_block),
            rr_next: 0,
            picks: Vec::with_capacity(EVENTS),
        }
    }

    /// A device in the owner's chain, its settings or its latency changed: the chains' delays
    /// are worked out again at the next block.
    pub fn latency_moved(&mut self) {
        self.lat.stale = true;
    }

    /// A new layout; the old one comes back.
    pub fn set_layout(&mut self, layout: Box<ChainLayout>) -> Box<ChainLayout> {
        self.lat.stale = true;
        if self.rr_next >= layout.count {
            self.rr_next = 0;
        }
        std::mem::replace(&mut self.layout, layout)
    }

    /// Whether any chain still sounds or rings.
    pub fn ringing(&self, insts: &[Option<Box<Builtin>>]) -> bool {
        let n = self.layout.count.min(CHAINS);
        (0..n).any(|c| {
            self.ring[c] > 0
                || insts
                    .get(c)
                    .and_then(|i| i.as_deref())
                    .is_some_and(Builtin::active)
        }) || self.ret_ring.iter().any(|&r| r > 0)
            || self.pdc.ringing()
    }

    /// Forgets which chains hold which notes (everything was let go).
    pub fn forget_notes(&mut self) {
        self.held = [0; 128];
    }

    /// The longest delay its chains' effects add (the others are held back to it, [`Pdc`]).
    pub fn latency(&self, pool: &[Option<Box<Instance>>], depth: usize) -> usize {
        self.layout
            .chains()
            .iter()
            .map(|c| chain::latency_of(pool, c.order.entries(), depth + 1))
            .max()
            .unwrap_or(0)
    }
}

/// What an Instrument or Drum Rack plays with.
pub struct Play<'a> {
    pub inserts: &'a mut [Option<Box<dyn Plugin>>],
    pub transport: &'a Transport,
    pub ctx: &'a Ctx<'a>,
    /// The frame everything held is let go on (the session took the track over), if any.
    pub cut: Option<usize>,
    /// Pads (chains below 32) that started a note, one bit each.
    pub hits: u32,
    /// Each chain's VST3 instrument, if it has one (it plays in place of the chain's built-in
    /// instrument; [`crate::Command::SetPlugin`] on the chain's lane, [`chain_lane`]).
    pub players: &'a mut [Option<Box<dyn Plugin>>],
}

/// Plays an Instrument or Drum Rack over a block: the block's events (in time order) go to its
/// chains, each chain's instrument and effects run, and the chains (and return chains) are
/// added to `left` and `right`. Whether it made any sound.
#[allow(clippy::too_many_arguments)]
pub fn play(
    st: &mut RackChains,
    selector: f32,
    pool: &mut [Option<Box<Instance>>],
    insts: &mut [Option<Box<Builtin>>],
    events: &[NoteEvent],
    p: &mut Play,
    left: &mut [f32],
    right: &mut [f32],
) -> bool {
    let n = left.len().min(st.work[0].len());
    let layout = &*st.layout;
    let count = layout.count.min(CHAINS).min(insts.len());
    let heard = layout.heard();
    let beat = 60.0 * crate::SAMPLE_RATE as f64 / p.transport.bpm.max(1.0);
    // The choke groups each note-on hits (on the chains that take it).
    st.groups.clear();
    let choking = layout.chains()[..count].iter().any(|c| c.choke > 0);
    if choking {
        for e in events.iter().take(EVENTS) {
            let mut g = 0u32;
            if e.is_note() && e.on {
                for (c, spec) in layout.chains()[..count].iter().enumerate() {
                    if spec.choke > 0
                        && heard & (1 << c) != 0
                        && note_gain(spec, e.pitch, e.velocity) > 0.0
                    {
                        g |= 1 << spec.choke.min(CHOKE_GROUPS);
                    }
                }
            }
            st.groups.push(g);
        }
    }
    // Round Robin: which chain each note-on goes to.
    let rr = layout.round_robin;
    if rr {
        let players = &*p.players;
        let can = |c: usize| insts[c].is_some() || players.get(c).is_some_and(Option::is_some);
        choose(
            layout,
            &mut st.rr_next,
            &mut st.picks,
            events,
            count,
            heard,
            can,
        );
    }
    // Each chain's delay, and the slowest's: the others are held back to it.
    let most = st.lat.of(layout, pool, p.inserts, p.players, count);
    st.pdc.begin();
    let mut any = false;
    let mut sent = [false; RETURNS];
    for c in 0..count {
        let spec = layout.chains[c];
        let has_player = p.players.get(c).is_some_and(Option::is_some);
        if insts[c].is_none() && !has_player {
            continue;
        }
        let sel = if rr {
            1.0
        } else {
            zone_gain(&spec.sel, selector)
        };
        let open = heard & (1 << c) != 0 && sel > 0.0;
        let target = if open {
            let g = chain_gains(spec.volume, spec.pan);
            [g[0] * sel, g[1] * sel]
        } else {
            [0.0, 0.0]
        };
        let bit = 1u128 << c;
        // Event `i` reaches this chain (in Round Robin, a note-on only on its turn).
        let picks = &st.picks;
        let takes = |i: usize, e: &NoteEvent, held: &[u128; 128]| -> bool {
            if !e.is_note() {
                return true;
            }
            if e.on {
                open && note_gain(&spec, e.pitch, e.velocity) > 0.0
                    && (!rr || picks.get(i).is_some_and(|m| m & bit != 0))
            } else {
                held[e.pitch as usize & 127] & bit != 0
            }
        };
        let chokes = |i: usize| {
            spec.choke > 0
                && st
                    .groups
                    .get(i)
                    .is_some_and(|g| g & (1 << spec.choke.min(CHOKE_GROUPS)) != 0)
        };
        let mut made = false;
        let mut hits = 0;
        let player = if has_player {
            p.players.get_mut(c).and_then(|x| x.as_deref_mut())
        } else {
            None
        };
        if let Some(pl) = player {
            // A VST3 instrument: the chain's notes for the block (at its play note, its zones'
            // velocity), as one list with their frames, and one call.
            let play_note = |pitch: u8| {
                if spec.play == PLAY_AS_IS {
                    pitch
                } else {
                    spec.play.min(127)
                }
            };
            st.ev_chain.clear();
            let mut choked = false;
            for (i, e) in events.iter().enumerate() {
                if st.ev_chain.len() >= EVENTS {
                    break;
                }
                if !takes(i, e, &st.held) {
                    choked |= e.is_note() && e.on && chokes(i);
                    continue;
                }
                if !e.is_note() {
                    st.ev_chain.push(*e);
                } else if e.on {
                    let g = note_gain(&spec, e.pitch, e.velocity);
                    st.ev_chain.push(NoteEvent {
                        pitch: play_note(e.pitch),
                        velocity: (e.velocity * g).max(1.0 / 127.0),
                        ..*e
                    });
                    st.held[e.pitch as usize & 127] |= bit;
                } else {
                    st.ev_chain.push(NoteEvent {
                        pitch: play_note(e.pitch),
                        ..*e
                    });
                    st.held[e.pitch as usize & 127] &= !bit;
                }
            }
            let sounding = pl.sounding();
            if !sounding && st.ring[c] == 0 && st.ev_chain.is_empty() && p.cut.is_none() {
                st.current[c] = target;
                st.send_current[c] = [0.0; RETURNS];
                continue;
            }
            if !sounding && st.ring[c] == 0 {
                st.current[c] = target;
            }
            if p.cut.is_some() || choked {
                // The session took the track over, or a pad of its choke group hit: what it
                // holds goes (at the block's start: a plug-in takes its notes as one list).
                pl.release_all();
                if p.cut.is_some() {
                    for h in st.held.iter_mut() {
                        *h &= !bit;
                    }
                }
            }
            let [wl, wr] = &mut st.work;
            wl[..n].fill(0.0);
            wr[..n].fill(0.0);
            pl.process(p.transport, &st.ev_chain, &mut wl[..n], &mut wr[..n]);
            made = true;
        } else if let Some(inst) = insts[c].as_deref_mut() {
            let busy = inst.active()
                || st.ring[c] > 0
                || p.cut.is_some()
                || events.iter().enumerate().any(|(i, e)| {
                    (e.is_note() && takes(i, e, &st.held)) || (e.is_note() && e.on && chokes(i))
                });
            if !busy {
                st.current[c] = target;
                st.send_current[c] = [0.0; RETURNS];
                continue;
            }
            // A chain coming in from silence starts at its gains (it has no sound to ramp).
            if !inst.active() && st.ring[c] == 0 {
                st.current[c] = target;
            }
            let [wl, wr] = &mut st.work;
            let (wl, wr) = (&mut wl[..n], &mut wr[..n]);
            wl.fill(0.0);
            wr.fill(0.0);
            let mut pos = 0;
            let mut cut = p.cut;
            let play_note = |pitch: u8| {
                if spec.play == PLAY_AS_IS {
                    pitch
                } else {
                    spec.play.min(127)
                }
            };
            for (i, e) in events.iter().enumerate() {
                let at = (e.at as usize).min(n);
                if let Some(k) = cut.filter(|&k| at >= k) {
                    if k > pos {
                        made |= inst.process(&mut wl[pos..k], &mut wr[pos..k]);
                        pos = k;
                    }
                    inst.release_all();
                    for h in st.held.iter_mut() {
                        *h &= !bit;
                    }
                    cut = None;
                }
                let mine = takes(i, e, &st.held);
                let choke = e.is_note() && e.on && !mine && chokes(i);
                if !mine && !choke {
                    continue;
                }
                if at > pos {
                    made |= inst.process(&mut wl[pos..at], &mut wr[pos..at]);
                    pos = at;
                }
                if choke {
                    inst.choke();
                } else if !e.is_note() {
                    inst.control(e.kind, e.pitch, e.velocity);
                } else if e.on {
                    let g = note_gain(&spec, e.pitch, e.velocity);
                    inst.note(true, play_note(e.pitch), (e.velocity * g).max(1.0 / 127.0));
                    st.held[e.pitch as usize & 127] |= bit;
                } else {
                    inst.note(false, play_note(e.pitch), 0.0);
                    st.held[e.pitch as usize & 127] &= !bit;
                }
            }
            if let Some(k) = cut {
                let k = k.min(n);
                if k > pos {
                    made |= inst.process(&mut wl[pos..k], &mut wr[pos..k]);
                    pos = k;
                }
                inst.release_all();
                for h in st.held.iter_mut() {
                    *h &= !bit;
                }
            }
            if pos < n {
                made |= inst.process(&mut wl[pos..], &mut wr[pos..]);
            }
            hits = inst.take_hits();
        }
        if hits != 0 && c < 32 {
            p.hits |= 1 << c;
        }
        let [wl, wr] = &mut st.work;
        let (wl, wr) = (&mut wl[..n], &mut wr[..n]);
        let fx = spec.order.entries();
        if !fx.is_empty() {
            chain::run_list(pool, p.inserts, p.transport, fx, wl, wr, p.ctx, 1);
        }
        st.ring[c] = if made {
            chain::tail_of(pool, fx, beat, 1)
        } else {
            st.ring[c].saturating_sub(n as u64)
        };
        let from = st.current[c];
        st.current[c] = target;
        match st.pdc.bus(most - st.lat.per[c] as usize, n) {
            Some((bl, br)) => dsp::apply_ramp_add(wl, wr, from, target, bl, br),
            None => dsp::apply_ramp_add(wl, wr, from, target, &mut left[..n], &mut right[..n]),
        };
        any = true;
        // Its sends: after its volume (and the selector), before its pan.
        let level = if open {
            spec.volume.max(0.0) * sel
        } else {
            0.0
        };
        for r in 0..layout.returns().len() {
            let s0 = st.send_current[c][r];
            let s1 = level * spec.sends[r].clamp(0.0, 1.0);
            st.send_current[c][r] = s1;
            if s0 == 0.0 && s1 == 0.0 {
                continue;
            }
            let [rl, rr] = &mut st.rets[r];
            if !sent[r] {
                rl[..n].fill(0.0);
                rr[..n].fill(0.0);
                sent[r] = true;
            }
            dsp::apply_ramp_add(wl, wr, [s0, s0], [s1, s1], &mut rl[..n], &mut rr[..n]);
        }
    }
    any |= st.pdc.finish(&mut left[..n], &mut right[..n]);
    // The return chains: what the pads sent them, through their effects, added in.
    for (r, ret) in layout.returns().iter().enumerate() {
        if !sent[r] && st.ret_ring[r] == 0 {
            st.ret_current[r] = [0.0, 0.0];
            continue;
        }
        let [rl, rr] = &mut st.rets[r];
        if !sent[r] {
            rl[..n].fill(0.0);
            rr[..n].fill(0.0);
        }
        let fx = ret.order.entries();
        if !fx.is_empty() {
            chain::run_list(
                pool,
                p.inserts,
                p.transport,
                fx,
                &mut rl[..n],
                &mut rr[..n],
                p.ctx,
                1,
            );
        }
        st.ret_ring[r] = if sent[r] {
            chain::tail_of(pool, fx, beat, 1).max(n as u64)
        } else {
            st.ret_ring[r].saturating_sub(n as u64)
        };
        let target = if ret.mute {
            [0.0, 0.0]
        } else {
            chain_gains(ret.volume, ret.pan)
        };
        let from = st.ret_current[r];
        st.ret_current[r] = target;
        dsp::apply_ramp_add(
            &rl[..n],
            &rr[..n],
            from,
            target,
            &mut left[..n],
            &mut right[..n],
        );
        any = true;
    }
    any
}

/// Runs a MIDI Effect Rack over the block's events (in time order) in place: each chain gets
/// the notes in its zones (a fade scales their velocity), runs its MIDI effects, and every
/// chain's notes are merged, in time order.
#[allow(clippy::too_many_arguments)]
pub fn midi(
    st: &mut RackChains,
    selector: f32,
    pool: &mut [Option<Box<Instance>>],
    events: &mut Vec<NoteEvent>,
    spare: &mut Vec<NoteEvent>,
    scratch: &mut [NoteEvent],
    clock: &crate::midifx::FxClock,
) {
    let layout = &*st.layout;
    let heard = layout.heard();
    let rr = layout.round_robin;
    if rr {
        let count = layout.chains().len();
        choose(
            layout,
            &mut st.rr_next,
            &mut st.picks,
            events,
            count,
            heard,
            |_| true,
        );
    }
    st.ev_out.clear();
    for (c, spec) in layout.chains().iter().enumerate() {
        let bit = 1u128 << c;
        let sel = if rr {
            1.0
        } else {
            zone_gain(&spec.sel, selector)
        };
        let open = heard & bit != 0 && sel > 0.0;
        st.ev_chain.clear();
        for (i, e) in events.iter().enumerate() {
            if st.ev_chain.len() >= EVENTS {
                break;
            }
            let p = e.pitch as usize & 127;
            if !e.is_note() {
                if open {
                    st.ev_chain.push(*e);
                }
            } else if e.on {
                let g = note_gain(spec, e.pitch, e.velocity) * sel;
                let turn = !rr || st.picks.get(i).is_some_and(|m| m & bit != 0);
                if open && g > 0.0 && turn {
                    st.ev_chain.push(NoteEvent {
                        velocity: (e.velocity * g).max(1.0 / 127.0),
                        ..*e
                    });
                    st.held[p] |= bit;
                }
            } else if st.held[p] & bit != 0 {
                st.ev_chain.push(*e);
                st.held[p] &= !bit;
            }
        }
        for &s in spec.order.entries() {
            if let Some(inst) = pool.get_mut(s as usize).and_then(|x| x.as_deref_mut()) {
                inst.run_midi(&mut st.ev_chain, spare, scratch, clock);
            }
        }
        let room = EVENTS.saturating_sub(st.ev_out.len());
        let k = st.ev_chain.len().min(room);
        st.ev_out.extend_from_slice(&st.ev_chain[..k]);
    }
    events.clear();
    let k = st.ev_out.len().min(events.capacity());
    events.extend_from_slice(&st.ev_out[..k]);
    dsp::sort_stable_by_key(events, scratch, |e| (e.at, e.on));
}

/// Whether any MIDI effect in a MIDI Effect Rack's chains may still make notes.
pub fn midi_busy(st: &RackChains, pool: &[Option<Box<Instance>>]) -> bool {
    st.layout.chains().iter().any(|c| {
        c.order.entries().iter().any(|&s| {
            pool.get(s as usize)
                .and_then(|x| x.as_deref())
                .is_some_and(Instance::midi_busy)
        })
    })
}

/// A chain's order from up to [`ORDER`] entries.
pub fn order(entries: &[u16]) -> Order {
    Order::new(&entries[..entries.len().min(ORDER)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_robin_takes_the_chains_in_turn() {
        // Three chains that all take the note: 0, 1, 2, 0, ...
        let mut next = 0;
        let mut got = vec![];
        for _ in 0..5 {
            let c = round_robin(next, 0b111).unwrap();
            got.push(c);
            next = c + 1;
        }
        assert_eq!(got, [0, 1, 2, 0, 1]);
        // Chains that don't take it are passed over; none takes it: no chain.
        assert_eq!(round_robin(1, 0b101), Some(2));
        assert_eq!(round_robin(3, 0b101), Some(0));
        assert_eq!(round_robin(0, 0), None);
        assert_eq!(round_robin(128, 1 << 127), Some(127));
        assert_eq!(round_robin(127, 1 << 127), Some(127));
    }

    #[test]
    fn a_layout_says_round_robin_after_its_returns() {
        let mut v = vec![
            0.0, 127.0, 0.0, 0.0, 0.0, 127.0, 0.0, 0.0, 0.0, 127.0, 0.0, 0.0,
        ];
        v.extend([
            1.0, 0.0, 0.0, 0.0, 0.0, 255.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ]);
        assert!(
            !ChainLayout::from_floats(&v, 1, 0).round_robin,
            "absent: off"
        );
        v.push(1.0);
        assert!(ChainLayout::from_floats(&v, 1, 0).round_robin);
    }

    #[test]
    fn zones_fade_inside_their_ends() {
        let z = Zone::new(60.0, 72.0, 3.0, 0.0);
        assert_eq!(zone_gain(&z, 59.0), 0.0);
        assert_eq!(zone_gain(&z, 73.0), 0.0);
        assert!((zone_gain(&z, 60.0) - 0.25).abs() < 1e-6);
        assert!((zone_gain(&z, 61.0) - 0.5).abs() < 1e-6);
        assert_eq!(zone_gain(&z, 63.0), 1.0);
        assert_eq!(zone_gain(&z, 72.0), 1.0);
        let all = Zone::default();
        assert_eq!(zone_gain(&all, 0.0), 1.0);
        assert_eq!(zone_gain(&all, 127.0), 1.0);
        assert_eq!(zone_gain(&all, f32::NAN), 0.0);
    }

    #[test]
    fn layouts_read_from_numbers() {
        let mut v = vec![
            60.0, 72.0, 2.0, 0.0, 0.0, 127.0, 0.0, 0.0, 0.0, 127.0, 0.0, 0.0,
        ];
        v.extend([
            0.5, -1.0, 0.0, 1.0, 3.0, 36.0, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 4.0, 32768.0,
        ]);
        v.extend([2.0, 0.5, 1.0, 1.0, 7.0]);
        let l = ChainLayout::from_floats(&v, 1, 1);
        let c = &l.chains[0];
        assert_eq!(c.key, Zone::new(60.0, 72.0, 2.0, 0.0));
        assert_eq!((c.volume, c.pan, c.mute, c.solo), (0.5, -1.0, false, true));
        assert_eq!((c.choke, c.play, c.sends[0]), (3, 36, 0.25));
        assert_eq!(c.order.entries(), &[4, 0x8000]);
        assert_eq!(l.returns[0].order.entries(), &[7]);
        assert!(l.returns[0].mute && l.returns[0].volume == 2.0);
        // Short numbers read as nothing.
        let l = ChainLayout::from_floats(&[], 2, 0);
        assert_eq!(l.chains[1].order.entries(), &[] as &[u16]);
    }

    #[test]
    fn a_centred_chain_passes_its_sound_unchanged() {
        assert_eq!(chain_gains(1.0, 0.0), [1.0, 1.0]);
        assert_eq!(chain_gains(2.0, -1.0), [2.0, 0.0]);
        assert_eq!(chain_gains(1.0, 0.5), [0.5, 1.0]);
    }

    #[test]
    fn chains_needing_the_same_delay_share_a_bus() {
        // Bus 1 makes 64 and is busy: a chain needing 64 joins it; 32 takes a free bus.
        assert_eq!(
            pick_bus(&[0, 64, 0, 0], &[false, true, false, false], 64),
            Some(1)
        );
        assert_eq!(
            pick_bus(&[0, 64, 0, 0], &[false, true, false, false], 32),
            Some(0)
        );
        // An idle bus that made it last is picked again (no fade).
        assert_eq!(
            pick_bus(&[10, 32, 0, 0], &[true, false, false, false], 32),
            Some(1)
        );
        // All busy with other delays: none (heard unaligned).
        assert_eq!(pick_bus(&[1, 2, 3, 4], &[true; 4], 5), None);
    }

    #[test]
    fn a_bus_holds_back_what_goes_in_and_lets_its_tail_out() {
        let mut p = Pdc::new(8);
        p.begin();
        assert!(p.bus(0, 8).is_none(), "no delay: straight out");
        let (l, r) = p.bus(3, 8).expect("a bus");
        l[0] = 1.0;
        r[1] = 0.5;
        let (mut ol, mut or) = ([0.0f32; 8], [0.0f32; 8]);
        assert!(p.finish(&mut ol, &mut or));
        assert_eq!(ol, [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(or[4], 0.5);
        assert!(p.ringing());
        p.begin();
        let (mut ol, mut or) = ([0.0f32; 8], [0.0f32; 8]);
        p.finish(&mut ol, &mut or);
        assert_eq!(ol, [0.0; 8]);
        assert!(
            Pdc::new(0).bus(5, 8).is_none(),
            "a rack with no audio has no buses"
        );
    }

    #[test]
    fn chain_lanes_round_trip() {
        assert_eq!(chain_of(chain_lane(3, 17)), Some((3, 17)));
        assert_eq!(chain_of(0x1000), None);
        assert_eq!(chain_of(0xffff), None, "the master is not a chain");
        assert_eq!(chain_of(chain_lane(511, 127)), Some((511, 127)));
        assert_eq!(chain_of(chain_lane(512, 0)), None);
        assert_eq!(chain_of(5), None);
    }

    #[test]
    fn solo_and_mute_pick_the_chains_heard() {
        let mut l = ChainLayout {
            count: 3,
            ..Default::default()
        };
        assert_eq!(l.heard(), 0b111);
        l.chains[1].mute = true;
        assert_eq!(l.heard(), 0b101);
        l.chains[2].solo = true;
        assert_eq!(l.heard(), 0b100);
    }

    #[test]
    fn velocity_zones_cross_over() {
        let a = ChainSpec {
            vel: Zone::new(0.0, 100.0, 0.0, 40.0),
            ..Default::default()
        };
        let b = ChainSpec {
            vel: Zone::new(60.0, 127.0, 40.0, 0.0),
            ..Default::default()
        };
        let soft = 50.0 / 127.0;
        assert_eq!(note_gain(&a, 60, soft), 1.0);
        assert_eq!(note_gain(&b, 60, soft), 0.0);
        let mid = 80.0 / 127.0;
        let (ga, gb) = (note_gain(&a, 60, mid), note_gain(&b, 60, mid));
        assert!(ga > 0.4 && ga < 0.6 && gb > 0.4 && gb < 0.6, "{ga} {gb}");
    }
}
