//! What the VST3 and CLAP faces share: the parameters' values (atomics, read and written from
//! any thread), and the devices themselves (registry units, made on the control side and run
//! on the audio thread, where nothing allocates, frees, locks or blocks).

use crate::spec::PluginInfo;
use ripple_engine::chain::{kind_named, Ctx, MakeCtx, Unit, FLOATS};
use ripple_engine::effects::Clock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The parameters' values (flat, as [`PluginInfo::params`]), each held to its field, as f64
/// bits; and what the audio side reports back.
pub struct Shared {
    pub info: &'static PluginInfo,
    values: Box<[AtomicU64]>,
    /// Moved on whenever values change outside `process` (a state loaded, CLAP's flush): the
    /// audio side then reads them all again.
    gen: AtomicU32,
    /// Frames the plug-in rings on now.
    tail: AtomicU32,
    /// The plug-in's latency, frames: the same whatever its settings (see [`Dsp`]).
    latency: u32,
}

impl Shared {
    pub fn new(info: &'static PluginInfo) -> Self {
        let values = info
            .defaults()
            .into_iter()
            .map(|v| AtomicU64::new(v.to_bits()))
            .collect();
        Self {
            info,
            values,
            gen: AtomicU32::new(1),
            tail: AtomicU32::new(0),
            latency: full_latency(info).iter().sum::<usize>() as u32,
        }
    }

    pub fn get(&self, i: usize) -> f64 {
        f64::from_bits(self.values[i].load(Ordering::Relaxed))
    }

    /// Sets value `i` (held to its field), as the audio side does in `process`.
    pub fn set(&self, i: usize, v: f64) {
        if let Some((_, f)) = self.info.field(i) {
            self.values[i].store(f.hold(v).to_bits(), Ordering::Relaxed);
        }
    }

    /// Sets value `i` from outside `process`: the audio side picks it up at its next block.
    pub fn set_outside(&self, i: usize, v: f64) {
        self.set(i, v);
        self.gen.fetch_add(1, Ordering::Release);
    }

    /// Every value (flat).
    pub fn values(&self) -> Vec<f64> {
        (0..self.values.len()).map(|i| self.get(i)).collect()
    }

    /// The state ([`crate::state`]) of the values now.
    pub fn save(&self) -> Vec<u8> {
        crate::state::write(self.info, &self.values())
    }

    /// Loads a state; false (and nothing changed) if it isn't one.
    pub fn load(&self, bytes: &[u8]) -> bool {
        let Some(v) = crate::state::read(self.info, bytes) else {
            return false;
        };
        for (i, x) in v.into_iter().enumerate() {
            self.set(i, x);
        }
        self.gen.fetch_add(1, Ordering::Release);
        true
    }

    pub fn latency(&self) -> u32 {
        self.latency
    }

    pub fn tail(&self) -> u32 {
        self.tail.load(Ordering::Relaxed)
    }
}

/// One parameter change in a block: at frame `at`, value `index` (flat) to `value`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Change {
    pub at: u32,
    pub index: u32,
    pub value: f64,
}

/// The most changes one block keeps (the rest of a busier block are dropped, as a full event
/// list would drop them).
pub const CHANGES: usize = 1024;

/// What the devices hear of the host's transport at a block's start.
#[derive(Debug, Clone, Copy)]
pub struct Transport {
    pub playing: bool,
    /// Quarter notes from the song's start.
    pub quarters: f64,
    pub bpm: f64,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            playing: false,
            quarters: 0.0,
            bpm: 120.0,
        }
    }
}

/// The latency of each device of `info` when it is on, frames: a device's switches named `on`
/// are turned on and its other fields left at their defaults.
pub fn full_latency(info: &PluginInfo) -> Vec<usize> {
    let m = MakeCtx {
        max_block: 64,
        lookahead: false,
        sample_rate: ripple_engine::SAMPLE_RATE as f32,
    };
    info.devices
        .iter()
        .map(|dev| {
            let Some(k) = kind_named(dev.kind) else {
                return 0;
            };
            let mut u = (k.make)(&m);
            let mut f = [0.0f32; FLOATS];
            for (x, field) in f.iter_mut().zip(dev.fields) {
                *x = if field.key == "on" {
                    1.0
                } else {
                    field.default as f32
                };
            }
            u.set(&f);
            u.latency()
        })
        .collect()
}

/// A delay of up to `len` frames, after a device whose own latency is below its full one
/// (switched off), so the plug-in's latency never changes.
struct Delay {
    l: Box<[f32]>,
    r: Box<[f32]>,
    pos: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self {
            l: vec![0.0; len + 1].into_boxed_slice(),
            r: vec![0.0; len + 1].into_boxed_slice(),
            pos: 0,
        }
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], late: usize) {
        let n = self.l.len();
        let late = late.min(n - 1);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.l[self.pos] = *a;
            self.r[self.pos] = *b;
            let from = (self.pos + n - late) % n;
            *a = self.l[from];
            *b = self.r[from];
            self.pos = (self.pos + 1) % n;
        }
    }

    fn clear(&mut self) {
        self.l.fill(0.0);
        self.r.fill(0.0);
    }
}

/// The devices, made for a sample rate and a longest block on the control side; run on the
/// audio thread.
pub struct Dsp {
    shared: std::sync::Arc<Shared>,
    units: Vec<Box<dyn Unit>>,
    floats: Vec<[f32; FLOATS]>,
    /// Where each device's values start in the flat list.
    first: Vec<usize>,
    full: Vec<usize>,
    delays: Vec<Delay>,
    dirty: Vec<bool>,
    max_block: usize,
    rate: f64,
    seen: u32,
    /// The transport, advanced through the block.
    quarters: f64,
}

impl Dsp {
    /// Makes every device (allocates: control side only).
    pub fn new(shared: std::sync::Arc<Shared>, rate: f64, max_block: usize) -> Self {
        let info = shared.info;
        let max_block = max_block.clamp(1, 1 << 16);
        let m = MakeCtx {
            max_block,
            lookahead: false,
            sample_rate: ripple_engine::SAMPLE_RATE as f32,
        };
        let full = full_latency(info);
        let mut first = Vec::with_capacity(info.devices.len());
        let mut at = 0;
        let units = info
            .devices
            .iter()
            .map(|dev| {
                first.push(at);
                at += dev.fields.len();
                let k = kind_named(dev.kind)
                    .unwrap_or_else(|| panic!("{} is not a registry kind", dev.kind));
                (k.make)(&m)
            })
            .collect();
        let n = info.devices.len();
        let mut dsp = Self {
            shared,
            units,
            floats: vec![[0.0; FLOATS]; n],
            first,
            delays: full.iter().map(|&f| Delay::new(f)).collect(),
            full,
            dirty: vec![false; n],
            max_block,
            rate: if rate.is_finite() && rate > 0.0 {
                rate
            } else {
                48_000.0
            },
            seen: 0,
            quarters: 0.0,
        };
        dsp.reload();
        dsp
    }

    /// Reads every value again and hands each device its numbers.
    fn reload(&mut self) {
        self.seen = self.shared.gen.load(Ordering::Acquire);
        for d in 0..self.units.len() {
            let fields = self.shared.info.devices[d].fields;
            for (k, _) in fields.iter().enumerate() {
                self.floats[d][k] = self.shared.get(self.first[d] + k) as f32;
            }
            self.units[d].set(&self.floats[d]);
            self.dirty[d] = false;
        }
    }

    fn apply(&mut self, c: &Change) {
        let i = c.index as usize;
        let Some((d, f)) = self.shared.info.field(i) else {
            return;
        };
        let v = f.hold(c.value);
        self.shared.set(i, v);
        self.floats[d][i - self.first[d]] = v as f32;
        self.dirty[d] = true;
    }

    /// Runs a block in place, with `changes` (sorted by frame) applied at their frames.
    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        transport: &Transport,
        changes: &[Change],
    ) {
        if self.shared.gen.load(Ordering::Acquire) != self.seen {
            self.reload();
        }
        let n = left.len().min(right.len());
        let fpb = self.rate * 60.0 / transport.bpm.clamp(1.0, 999.0);
        self.quarters = transport.quarters;
        let mut next = 0;
        let mut start = 0;
        while start < n || next < changes.len() {
            while next < changes.len() && (changes[next].at as usize) <= start {
                self.apply(&changes[next]);
                next += 1;
            }
            if start >= n {
                // Changes past the block's end take effect for the next.
                while next < changes.len() {
                    self.apply(&changes[next]);
                    next += 1;
                }
            }
            for d in 0..self.units.len() {
                if self.dirty[d] {
                    self.units[d].set(&self.floats[d]);
                    self.dirty[d] = false;
                }
            }
            if start >= n {
                break;
            }
            let end = changes
                .get(next)
                .map_or(n, |c| (c.at as usize).min(n))
                .min(start + self.max_block);
            let clock = Clock {
                playing: transport.playing,
                quarters: self.quarters,
                frames_per_beat: fpb,
            };
            self.run(&mut left[start..end], &mut right[start..end], clock);
            if transport.playing {
                self.quarters += (end - start) as f64 / fpb;
            }
            start = end;
        }
        let tail: u64 = self.units.iter().map(|u| u.tail(fpb)).sum();
        self.shared
            .tail
            .store(tail.min(u32::MAX as u64) as u32, Ordering::Relaxed);
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], clock: Clock) {
        let ctx = Ctx {
            clock,
            keys: Default::default(),
            lookahead: false,
            cpu: None,
            io: ripple_engine::external::Io::NONE,
            sample_rate: ripple_engine::SAMPLE_RATE as f32,
        };
        for d in 0..self.units.len() {
            self.units[d].process(l, r, &ctx);
            let late = self.full[d].saturating_sub(self.units[d].latency());
            if self.full[d] > 0 {
                self.delays[d].run(l, r, late);
            }
        }
    }

    /// Forgets the compensating delays' audio (CLAP's reset).
    pub fn reset(&mut self) {
        for d in &mut self.delays {
            d.clear();
        }
    }
}

/// Sorts a block's changes by frame, keeping their order within a frame (no allocation).
pub fn sort_changes(c: &mut [Change]) {
    for i in 1..c.len() {
        let mut j = i;
        while j > 0 && c[j - 1].at > c[j].at {
            c.swap(j - 1, j);
            j -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delay_holds_back_by_what_is_asked() {
        let mut d = Delay::new(4);
        let mut l: Vec<f32> = (1..=8).map(|x| x as f32).collect();
        let mut r = l.clone();
        d.run(&mut l, &mut r, 3);
        assert_eq!(l, [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        let mut l = vec![9.0, 10.0];
        let mut r = l.clone();
        d.run(&mut l, &mut r, 0);
        assert_eq!(l, [9.0, 10.0]);
    }

    #[test]
    fn changes_sort_by_frame_and_keep_their_order() {
        let mut c = [(5, 0), (1, 1), (5, 2), (0, 3)].map(|(at, index)| Change {
            at,
            index,
            value: 0.0,
        });
        sort_changes(&mut c);
        assert_eq!(c.map(|c| c.index), [3, 1, 0, 2]);
    }
}
