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
use crate::Plugin;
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
            if i >= LENT || *set & (1 << i) != 0 {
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

/// One chain's devices, lent to the job that runs it: its places in the device pool and in the
/// inserts, moved out of the rack's owner and back (pointers only: nothing allocates or frees).
/// Indexed as the pool is, so [`crate::chain::run_list`] runs on it unchanged. Only for chains
/// that are [`apart`]: their entries are below [`LENT`] and no two chains share one.
pub struct Lent {
    pub pool: [Option<Box<Instance>>; LENT],
    pub inserts: [Option<Box<dyn Plugin>>; LENT],
}

/// The places a [`Lent`] holds: [`apart`]'s bound on a chain's entries.
pub const LENT: usize = 64;

impl Default for Lent {
    fn default() -> Self {
        Lent {
            pool: std::array::from_fn(|_| None),
            inserts: std::array::from_fn(|_| None),
        }
    }
}

impl Lent {
    /// Moves the devices `list` names out of `pool` and `inserts` into this.
    pub fn take(
        &mut self,
        pool: &mut [Option<Box<Instance>>],
        inserts: &mut [Option<Box<dyn Plugin>>],
        list: &[u16],
    ) {
        for &e in list {
            if e >= INSERT_BASE {
                let s = (e - INSERT_BASE) as usize;
                if let (Some(src), Some(dst)) = (inserts.get_mut(s), self.inserts.get_mut(s)) {
                    debug_assert!(dst.is_none());
                    *dst = src.take();
                }
            } else if let (Some(src), Some(dst)) =
                (pool.get_mut(e as usize), self.pool.get_mut(e as usize))
            {
                debug_assert!(dst.is_none());
                *dst = src.take();
            }
        }
    }

    /// Moves them back (the same `list`), leaving this empty.
    pub fn give_back(
        &mut self,
        pool: &mut [Option<Box<Instance>>],
        inserts: &mut [Option<Box<dyn Plugin>>],
        list: &[u16],
    ) {
        for &e in list {
            if e >= INSERT_BASE {
                let s = (e - INSERT_BASE) as usize;
                if let (Some(dst), Some(src)) = (inserts.get_mut(s), self.inserts.get_mut(s)) {
                    *dst = src.take();
                }
            } else if let (Some(dst), Some(src)) =
                (pool.get_mut(e as usize), self.pool.get_mut(e as usize))
            {
                *dst = src.take();
            }
        }
    }
}

/// Runs `job` on each of `items` (a heavy rack's chains), side by side on the thread's pool
/// ([`crate::pool::fork`]) when it can, else in order; adds their time to `cost`. Whether they
/// ran on more than one thread.
///
/// Each item is reached by one job alone, as a `&mut`: nothing the jobs share is mutable, so
/// there is no aliasing to reason about outside this function. Everything a chain's job
/// touches is moved into its item first ([`Lent`], the chain's instrument) or borrowed apart
/// (its buffers, through `iter_mut`).
pub fn run_each<T: Send, F: Fn(&mut T) + Sync>(items: &mut [T], cost: &mut Cost, job: &F) -> bool {
    /// The items' base, shared by the jobs; each job makes a `&mut` to its own item only.
    struct Items<T>(*mut T, usize);
    // SAFETY: the jobs only make `&mut` to distinct items (below), and `T: Send` lets each
    // item go to the thread that runs its job.
    unsafe impl<T: Send> Sync for Items<T> {}
    impl<T> Items<T> {
        /// Item `i`.
        ///
        /// # Safety
        /// No other reference to item `i` may be live while the one returned is.
        #[allow(clippy::mut_from_ref)]
        unsafe fn get(&self, i: usize) -> &mut T {
            assert!(i < self.1);
            // SAFETY: in bounds (above); unique by the caller's promise.
            unsafe { &mut *self.0.add(i) }
        }
    }
    let at = Items(items.as_mut_ptr(), items.len());
    let spent = AtomicU64::new(0);
    let spread = crate::pool::fork(items.len(), &|i| {
        // SAFETY: `fork` runs each index of `0..len` exactly once (one claim each, on one
        // thread), so no two `&mut` to the same item exist at once; `items` stays mutably
        // borrowed by this call until every job has returned.
        let item = unsafe { at.get(i) };
        let t = Instant::now();
        job(item);
        spent.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    });
    if spread {
        SPREAD.fetch_add(1, Ordering::Relaxed);
    }
    cost.add(spent.load(Ordering::Relaxed));
    spread
}

/// Runs `f` (a rack's chains, one by one), timing it into `cost` when the thread has a pool (it
/// could go side by side next time); untimed without one (the browser).
pub fn in_order<R>(cost: &mut Cost, f: impl FnOnce() -> R) -> R {
    if !crate::pool::can_fork() {
        return f();
    }
    let t = Instant::now();
    let r = f();
    cost.add(t.elapsed().as_nanos() as u64);
    r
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

    #[test]
    fn each_item_is_reached_once_whether_spread_or_not() {
        let pool = crate::pool::Pool::new(3).unwrap();
        pool.enter();
        let mut cost = Cost::default();
        let mut spread = 0;
        for round in 0..200 {
            let mut items: Vec<(usize, u32)> = (0..1 + round % 8).map(|i| (i, 0)).collect();
            spread += run_each(&mut items, &mut cost, &|it: &mut (usize, u32)| {
                it.1 += 1;
                for _ in 0..(it.0 * 300) {
                    std::hint::spin_loop();
                }
            }) as u32;
            assert!(items.iter().all(|it| it.1 == 1), "round {round}: {items:?}");
        }
        crate::pool::leave();
        assert!(spread > 0, "some rounds ran on more than one thread");
        // Without a pool: in order, on this thread.
        let mut items = [0u32; 4];
        assert!(!run_each(&mut items, &mut cost, &|x: &mut u32| *x += 1));
        assert_eq!(items, [1; 4]);
    }

    #[test]
    fn lent_devices_go_back_where_they_were() {
        let m = crate::chain::MakeCtx {
            max_block: 64,
            lookahead: false,
            sample_rate: crate::SAMPLE_RATE as f32,
        };
        let mut pool: Vec<Option<Box<Instance>>> = (0..80).map(|_| None).collect();
        for e in [3, 9, 20] {
            pool[e] = crate::chain::make(crate::chain::LIMITER, true, &[], &m);
        }
        let at = |p: &[Option<Box<Instance>>], e: usize| p[e].as_deref().map(|i| i as *const _);
        let before: Vec<_> = (0..80).map(|e| at(&pool, e)).collect();
        let mut inserts: Vec<Option<Box<dyn Plugin>>> = (0..4).map(|_| None).collect();
        // An insert past the track's own (70) is in neither place, as `run_list` finds it.
        let list: &[u16] = &[9, 3, INSERT_BASE + 70];
        let mut lent = Lent::default();
        lent.take(&mut pool, &mut inserts, list);
        assert!(pool[3].is_none() && pool[9].is_none() && pool[20].is_some());
        assert!(lent.pool[3].is_some() && lent.pool[9].is_some() && lent.pool[20].is_none());
        lent.give_back(&mut pool, &mut inserts, list);
        assert!(lent.pool.iter().all(Option::is_none));
        let after: Vec<_> = (0..80).map(|e| at(&pool, e)).collect();
        assert_eq!(before, after, "the same devices, in the same places");
    }
}
