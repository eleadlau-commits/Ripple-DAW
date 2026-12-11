//! Parallel rack chains (M21): a heavy rack's chains (an Audio Effect Rack's chains, a
//! Multiband or Mid-Side Rack's bands, an Instrument or Drum Rack's chains) run side by side on
//! the worker pool ([`crate::pool::fork`]), each into its own buffer, and are then summed in
//! chain order, so the mix is bit for bit the one a single thread makes.
//!
//! A rack goes parallel only while its chains' measured time ([`Cost`]) is above
//! [`HEAVY_NS`] a block, so a small rack never pays for the hand-off; and only when its chains
//! share no device and hold no rack of their own ([`apart`]): each chain's devices are then
//! touched by one thread. Without a pool (the browser), nothing is timed and the chains run in
//! order as they always did.

use crate::chain::{Instance, INSERT_BASE};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// A rack whose chains take longer than this a block (nanoseconds, a running average) runs
/// them side by side: about what handing chains to a woken worker costs, several times over.
pub const HEAVY_NS: f32 = 100_000.0;

/// A rack's chains' measured time a block (a running average, nanoseconds).
#[derive(Debug, Default, Clone, Copy)]
pub struct Cost(f32);

impl Cost {
    /// Folds one block's time in.
    pub fn add(&mut self, ns: u64) {
        self.0 = blend(self.0, ns as f32);
    }

    pub fn heavy(&self) -> bool {
        self.0 > HEAVY_NS
    }

    pub fn ns(&self) -> f32 {
        self.0
    }
}

/// A running average: an eighth of the new block's time each block.
pub fn blend(avg: f32, ns: f32) -> f32 {
    avg + (ns - avg) * 0.125
}

/// Whether the chains `lists` reach disjoint devices (slots below 64, inserts below 64) and no
/// rack of their own, so they can run on different threads.
pub fn apart<'a>(
    pool: &[Option<Box<Instance>>],
    lists: impl IntoIterator<Item = &'a [u16]>,
) -> bool {
    let (mut slots, mut inserts) = (0u64, 0u64);
    for list in lists {
        for &e in list {
            let (set, i) = if e >= INSERT_BASE {
                (&mut inserts, (e - INSERT_BASE) as usize)
            } else {
                if pool
                    .get(e as usize)
                    .and_then(|s| s.as_deref())
                    .is_some_and(Instance::holds_chains)
                {
                    return false;
                }
                (&mut slots, e as usize)
            };
            if i >= 64 || *set & (1 << i) != 0 {
                return false;
            }
            *set |= 1 << i;
        }
    }
    true
}

/// Racks' blocks whose chains ran on more than one thread, since the program started.
static SPREAD: AtomicU64 = AtomicU64::new(0);

/// How many racks' blocks ran their chains side by side so far (for tests and benchmarks).
pub fn spread() -> u64 {
    SPREAD.load(Ordering::Relaxed)
}

/// Instrument and Drum Racks' waves of chains that ran side by side so far.
static WAVES: AtomicU64 = AtomicU64::new(0);

/// How many waves of an Instrument or Drum Rack's chains ran side by side so far.
pub fn waves() -> u64 {
    WAVES.load(Ordering::Relaxed)
}

/// Counts a wave that ran side by side.
pub(crate) fn note_wave() {
    WAVES.fetch_add(1, Ordering::Relaxed);
}

/// A pointer the chain jobs share; each job reaches only its own chain's part through it.
pub struct Shared<T: ?Sized>(pub *mut T);

// SAFETY: the jobs touch disjoint parts (their own chain's buffers and devices; see `apart`).
unsafe impl<T: ?Sized> Sync for Shared<T> {}

impl<T: ?Sized> Shared<T> {
    pub fn get(&self) -> *mut T {
        self.0
    }
}

/// Runs `job(i)` for each of `jobs` chains: side by side when `parallel` (and the thread has a
/// pool), else in order. Times them when the thread has a pool, into `cost`.
pub fn run<F: Fn(usize) + Sync>(jobs: usize, parallel: bool, cost: &mut Cost, job: &F) -> bool {
    if !crate::pool::can_fork() {
        (0..jobs).for_each(job);
        return false;
    }
    if parallel && jobs > 1 {
        let spent = AtomicU64::new(0);
        if crate::pool::fork(jobs, &|i| {
            let t = Instant::now();
            job(i);
            spent.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }) {
            SPREAD.fetch_add(1, Ordering::Relaxed);
            cost.add(spent.load(Ordering::Relaxed));
            return true;
        }
        cost.add(spent.load(Ordering::Relaxed));
    } else {
        let t = Instant::now();
        (0..jobs).for_each(job);
        cost.add(t.elapsed().as_nanos() as u64);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cost_follows_the_blocks() {
        let mut c = Cost::default();
        assert!(!c.heavy());
        for _ in 0..64 {
            c.add(300_000);
        }
        assert!(c.heavy() && (c.ns() - 300_000.0).abs() < 300.0);
        for _ in 0..64 {
            c.add(1_000);
        }
        assert!(!c.heavy());
        assert_eq!(blend(0.0, 800.0), 100.0);
    }

    #[test]
    fn chains_sharing_a_device_are_not_apart() {
        let pool: Vec<Option<Box<Instance>>> = (0..8).map(|_| None).collect();
        let a: &[u16] = &[0, 1];
        let b: &[u16] = &[2, INSERT_BASE];
        let c: &[u16] = &[1];
        let d: &[u16] = &[INSERT_BASE];
        assert!(apart(&pool, [a, b]));
        assert!(!apart(&pool, [a, c]));
        assert!(!apart(&pool, [b, d]));
        assert!(!apart(&pool, [&[70u16][..]]), "a slot past 64");
    }
}
