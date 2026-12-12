//! CPU meters: how much of the audio thread's time the engine, each track and each device take
//! (Live's CPU meter, Performance Impact and per-device load).
//!
//! The audio side only reads a cycle counter before and after each piece of work and adds the
//! difference to a running total ([`Status`](crate::Status)'s atomics, one writer each). Natively
//! the counter is the CPU's time-stamp counter (`rdtsc`: 20 cycles on a desktop, but up to
//! about 50 ns a pair in a virtual machine); elsewhere it is a nanosecond clock. Only one
//! callback every [`EVERY`] frames is timed: the whole callback, and in it each track,
//! instrument and device (a pair each), so with hundreds of them the meters still cost well
//! under 1% of the work. In the browser (wasm) the clock is the page's, imported. An AudioWorklet has no
//! `performance`, so that clock is `Date.now`'s whole milliseconds: a piece of work reads 0 or
//! 1 ms, as often as it takes that share of a millisecond, so the readings average out to the
//! truth over many blocks, and the browser's meters are smoothed over about a second.
//!
//! The control side ([`Meters`]) takes the totals every so often, turns the growth since its
//! last look into a share of the time the audio took to play (the deadline), and smooths it.

use std::sync::atomic::Ordering;
use std::sync::OnceLock;

/// A callback is timed once this many frames have played since the last that was
/// ([`sampled`]): natively about 12 times a second, whatever the buffer (the counter is exact,
/// so a sample of the blocks is enough); in the browser every other block of 128, as its coarse
/// clock needs many.
pub const EVERY: u64 = if cfg!(target_arch = "wasm32") {
    256
} else {
    4096
};

/// Whether a block, `since` frames after the last that timed its tracks, times them: and the
/// count from here on.
pub fn sampled(since: u64, frames: u64) -> (bool, u64) {
    if since >= EVERY {
        (true, frames)
    } else {
        (false, since + frames)
    }
}

/// The page's clock in wasm (nanoseconds), given by its host ([`set_clock`]).
static CLOCK: OnceLock<fn() -> u64> = OnceLock::new();

/// Gives the engine a clock where it has none of its own (wasm): nanoseconds, any origin.
pub fn set_clock(f: fn() -> u64) {
    let _ = CLOCK.set(f);
}

/// The counter now, in ticks ([`ticks_per_second`]). Real-time safe.
#[inline(always)]
pub fn now() -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: rdtsc only reads the time-stamp counter, which every x86-64 CPU has.
        unsafe { core::arch::x86_64::_rdtsc() }
    }
    #[cfg(target_arch = "wasm32")]
    {
        CLOCK.get().map_or(0, |f| f())
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "wasm32")))]
    {
        static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
        EPOCH
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_nanos() as u64
    }
}

/// Ticks of [`now`] a second. Measured once natively (against the system clock, about 2 ms);
/// the control side's to call, never the audio thread's.
pub fn ticks_per_second() -> f64 {
    #[cfg(target_arch = "x86_64")]
    {
        static TPS: OnceLock<f64> = OnceLock::new();
        *TPS.get_or_init(|| {
            let t0 = std::time::Instant::now();
            let c0 = now();
            while t0.elapsed() < std::time::Duration::from_millis(2) {
                std::hint::spin_loop();
            }
            let (c1, secs) = (now(), t0.elapsed().as_secs_f64());
            per_second(c1.wrapping_sub(c0), secs)
        })
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        1e9
    }
}

/// Ticks a second from `ticks` counted over `secs` (1 GHz where nothing was measured).
pub fn per_second(ticks: u64, secs: f64) -> f64 {
    if ticks == 0 || secs.is_nan() || secs <= 0.0 {
        1e9
    } else {
        ticks as f64 / secs
    }
}

/// Adds `dt` ticks to a total that only one thread writes (no locked add: a load and a store).
#[inline(always)]
pub fn add(total: &std::sync::atomic::AtomicU64, dt: u64) {
    total.store(
        total.load(Ordering::Relaxed).wrapping_add(dt),
        Ordering::Relaxed,
    );
}

/// The share of the deadline `ticks` of work took, when `frames` frames played: 1.0 is all
/// of the time the audio lasted (more than 1 is possible on several threads).
pub fn load(ticks: u64, frames: u64, ticks_per_second: f64) -> f32 {
    if frames == 0 || ticks_per_second.is_nan() || ticks_per_second <= 0.0 {
        return 0.0;
    }
    let deadline = frames as f64 / crate::SAMPLE_RATE as f64 * ticks_per_second;
    (ticks as f64 / deadline) as f32
}

/// One step of the meters' smoothing: `k` of the way from `prev` to `next` (0..1). With
/// `spikes`, a rise shows at once if it is more than twice the reading, so a spike isn't hidden.
pub fn smooth(prev: f32, next: f32, k: f32, spikes: bool) -> f32 {
    if spikes && next > 2.0 * prev + 0.01 {
        next
    } else {
        prev + (next - prev) * k.clamp(0.0, 1.0)
    }
}

/// How much a running total grew since `prev` (it only grows, wrapping round).
pub fn grew(prev: u64, now: u64) -> u64 {
    now.wrapping_sub(prev)
}

/// What one lane (a track, a return, the master) has in the status's totals: the whole lane,
/// its instrument, then each device slot and each VST3 insert slot.
pub const ROW: usize = 2 + crate::chain::SLOTS + crate::INSERTS;
/// A lane's row: the whole lane.
pub const LANE: usize = 0;
/// A lane's row: its instrument (a built-in, a VST3 instrument or an Instrument or Drum Rack).
pub const INSTRUMENT: usize = 1;
/// Where device slot `s` is in a row.
pub const fn device(s: usize) -> usize {
    2 + s
}
/// Where VST3 insert slot `s` is in a row.
pub const fn insert(s: usize) -> usize {
    2 + crate::chain::SLOTS + s
}

/// The control side's view of the meters: the totals as of its last look, and the loads
/// worked out from them. Made once (it allocates); [`Meters::update`] doesn't.
pub struct Meters {
    tps: f64,
    /// The smoothing step ([`smooth`]), and whether a spike shows at once (not where the clock
    /// is coarse: there one block's reading is mostly noise).
    k: f32,
    spikes: bool,
    frames: u64,
    engine: u64,
    load: f32,
    /// Per lane (the status's order: tracks, returns, the master), the lane's total and its
    /// instrument's, then their loads.
    lanes: Vec<[u64; 2]>,
    lane_load: Vec<[f32; 2]>,
    /// The lane whose devices are watched, its devices' totals and loads.
    watch: Option<usize>,
    fresh: bool,
    row: Vec<u64>,
    row_load: Vec<f32>,
}

impl Meters {
    pub fn new(status: &crate::Status) -> Self {
        let lanes = status.cpu_lanes();
        let coarse = cfg!(target_arch = "wasm32");
        Self {
            tps: ticks_per_second(),
            k: if coarse { 0.02 } else { 0.25 },
            spikes: !coarse,
            frames: 0,
            engine: 0,
            load: 0.0,
            lanes: vec![[0; 2]; lanes],
            lane_load: vec![[0.0; 2]; lanes],
            watch: None,
            fresh: true,
            row: vec![0; ROW],
            row_load: vec![0.0; ROW],
        }
    }

    /// Watches a lane's devices (a track, `RETURN_LANE + r` or `MASTER_TRACK`), or none.
    pub fn watch(&mut self, status: &crate::Status, lane: Option<usize>) {
        let lane = lane.and_then(|l| status.cpu_slot(l));
        if lane != self.watch {
            self.watch = lane;
            self.fresh = true;
            self.row_load.fill(0.0);
        }
    }

    /// Reads the totals and works out the loads since the last call. Nothing happens until
    /// some audio has played since then.
    pub fn update(&mut self, status: &crate::Status) {
        // Over the callbacks timed since the last look.
        let frames = status.cpu_sampled.load(Ordering::Relaxed);
        let df = grew(self.frames, frames);
        if df == 0 {
            return;
        }
        let (k, spikes) = (self.k, self.spikes);
        let first = self.frames == 0;
        self.frames = frames;
        let total = status.cpu_ticks.load(Ordering::Relaxed);
        let now = load(grew(self.engine, total), df, self.tps);
        self.engine = total;
        self.load = if first {
            now
        } else {
            smooth(self.load, now, k, spikes)
        };
        for (i, (prev, shown)) in self.lanes.iter_mut().zip(&mut self.lane_load).enumerate() {
            for j in [LANE, INSTRUMENT] {
                let t = status.cpu_total(i, j);
                let l = load(grew(prev[j], t), df, self.tps);
                prev[j] = t;
                shown[j] = if first {
                    l
                } else {
                    smooth(shown[j], l, k, spikes)
                };
            }
        }
        if let Some(lane) = self.watch {
            for (j, (prev, shown)) in self.row.iter_mut().zip(&mut self.row_load).enumerate() {
                let t = status.cpu_total(lane, j);
                if !self.fresh {
                    *shown = smooth(*shown, load(grew(*prev, t), df, self.tps), k, spikes);
                }
                *prev = t;
            }
            self.fresh = false;
        }
    }

    /// The engine's share of the deadline, smoothed (Live's CPU meter).
    pub fn load(&self) -> f32 {
        self.load
    }

    /// A lane's share (a track, `RETURN_LANE + r`, `MASTER_TRACK`): Performance Impact.
    pub fn lane(&self, lane: usize, status: &crate::Status) -> f32 {
        status
            .cpu_slot(lane)
            .and_then(|i| self.lane_load.get(i))
            .map_or(0.0, |l| l[LANE])
    }

    /// A lane's instrument's share.
    pub fn instrument(&self, lane: usize, status: &crate::Status) -> f32 {
        status
            .cpu_slot(lane)
            .and_then(|i| self.lane_load.get(i))
            .map_or(0.0, |l| l[INSTRUMENT])
    }

    /// The watched lane's row of loads ([`ROW`]: the lane, its instrument, each device slot,
    /// each insert slot); zeros while nothing is watched.
    pub fn row(&self) -> &[f32] {
        &self.row_load
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_deadline_reads_one() {
        // 480 frames are 10 ms; at 1 GHz that's 10 M ticks.
        assert!((load(10_000_000, 480, 1e9) - 1.0).abs() < 1e-6);
        assert!((load(2_500_000, 480, 1e9) - 0.25).abs() < 1e-6);
        assert_eq!(load(5, 0, 1e9), 0.0);
        assert_eq!(load(5, 10, 0.0), 0.0);
    }

    #[test]
    fn smoothing_follows_and_shows_spikes() {
        let mut v = 0.5;
        for _ in 0..50 {
            v = smooth(v, 0.1, 0.25, true);
        }
        assert!((v - 0.1).abs() < 1e-3);
        assert_eq!(smooth(0.1, 0.9, 0.25, true), 0.9);
        assert!(smooth(0.5, 0.6, 0.25, true) < 0.6);
        // Without spikes a rise is smoothed too.
        assert!((smooth(0.1, 0.9, 0.25, false) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_block_is_sampled_every_so_many_frames() {
        let (mut since, mut timed) = (EVERY, 0);
        for _ in 0..(EVERY / 32) * 10 {
            let (on, next) = sampled(since, 32);
            since = next;
            timed += on as u32;
        }
        assert_eq!(timed, 10);
        // A long block is timed every time once it covers the stretch.
        assert!(sampled(EVERY, EVERY).0 && sampled(EVERY, EVERY).1 == EVERY);
    }

    #[test]
    fn totals_grow_round_the_wrap() {
        assert_eq!(grew(10, 25), 15);
        assert_eq!(grew(u64::MAX - 1, 3), 5);
    }

    #[test]
    fn the_counter_moves_and_has_a_rate() {
        let a = now();
        let mut x = 0u64;
        for i in 0..100_000u64 {
            x = x.wrapping_add(std::hint::black_box(i));
        }
        std::hint::black_box(x);
        assert!(now() > a);
        let tps = ticks_per_second();
        assert!(tps > 1e7 && tps < 1e11, "{tps}");
        assert_eq!(per_second(0, 1.0), 1e9);
        assert_eq!(per_second(3_000, 1e-6), 3e9);
    }

    #[test]
    fn the_row_places_dont_overlap() {
        assert_eq!(device(0), 2);
        assert_eq!(insert(0), device(crate::chain::SLOTS));
        assert_eq!(insert(crate::INSERTS - 1), ROW - 1);
    }
}
