//! A tap: samples handed between the audio callback and another thread through a fixed ring of
//! atomics (one writer, one reader), so the callback never allocates, locks or waits. What
//! doesn't fit is dropped and counted; a reader that falls behind loses the oldest it missed,
//! never the callback's time. The Tempo Follower listens to an input through one
//! ([`crate::tempo_follow`]), and Link Audio sends the master and plays a peer's channel through
//! two more ([`crate::link::audio`]).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

pub struct Tap {
    ring: Box<[AtomicU32]>,
    /// Samples written and read in all (positions mod the ring's length).
    written: AtomicUsize,
    read: AtomicUsize,
    /// Whether the writer should write at all (the reader switches it).
    pub on: AtomicBool,
    /// Samples the writer dropped because the ring was full.
    pub dropped: AtomicU64,
}

impl Tap {
    /// A tap holding up to `len` samples (made off the audio thread).
    pub fn new(len: usize) -> Self {
        Self {
            ring: (0..len.max(1)).map(|_| AtomicU32::new(0)).collect(),
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            on: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
        }
    }

    pub fn capacity(&self) -> usize {
        self.ring.len()
    }

    /// Samples waiting to be read.
    pub fn len(&self) -> usize {
        self.written
            .load(Ordering::Acquire)
            .wrapping_sub(self.read.load(Ordering::Acquire))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Room left for the writer.
    pub fn room(&self) -> usize {
        self.capacity().saturating_sub(self.len())
    }

    /// The writer's side: as many of `xs` as fit (the rest dropped and counted). Never blocks.
    pub fn write(&self, xs: impl ExactSizeIterator<Item = f32>) -> usize {
        let n = xs.len();
        let fit = n.min(self.room());
        let at = self.written.load(Ordering::Relaxed);
        let len = self.ring.len();
        for (i, x) in xs.take(fit).enumerate() {
            self.ring[(at + i) % len].store(x.to_bits(), Ordering::Relaxed);
        }
        self.written.store(at.wrapping_add(fit), Ordering::Release);
        if fit < n {
            self.dropped.fetch_add((n - fit) as u64, Ordering::Relaxed);
        }
        fit
    }

    /// The reader's side: up to `out.len()` samples, oldest first; how many.
    pub fn read(&self, out: &mut [f32]) -> usize {
        let n = out.len().min(self.len());
        let at = self.read.load(Ordering::Relaxed);
        let len = self.ring.len();
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = f32::from_bits(self.ring[(at + i) % len].load(Ordering::Relaxed));
        }
        self.read.store(at.wrapping_add(n), Ordering::Release);
        n
    }

    /// The reader's side: drops what is waiting (switching on, or after falling behind).
    pub fn clear(&self) {
        self.read
            .store(self.written.load(Ordering::Acquire), Ordering::Release);
    }
}

impl Default for Tap {
    /// About 2.7 s of stereo at 48 kHz.
    fn default() -> Self {
        Self::new(1 << 18)
    }
}

/// Which input channel the Tempo Follower hears, plus one (0: off), for the callback.
#[derive(Default)]
pub struct Choice(AtomicU32);

impl Choice {
    pub fn set(&self, channel: Option<usize>) {
        self.0
            .store(channel.map_or(0, |c| c as u32 + 1), Ordering::Relaxed);
    }
    pub fn get(&self) -> Option<usize> {
        match self.0.load(Ordering::Relaxed) {
            0 => None,
            c => Some(c as usize - 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_hands_samples_over_in_order_and_drops_what_does_not_fit() {
        let t = Tap::new(8);
        assert_eq!(t.write([1.0, 2.0, 3.0].into_iter()), 3);
        let mut out = [0.0; 2];
        assert_eq!(t.read(&mut out), 2);
        assert_eq!(out, [1.0, 2.0]);
        // Around the end of the ring.
        assert_eq!(t.write((4..11).map(|x| x as f32)), 7);
        assert_eq!(t.len(), 8);
        assert_eq!(t.write([11.0].into_iter()), 0);
        assert_eq!(t.dropped.load(Ordering::Relaxed), 1);
        let mut all = [0.0; 10];
        assert_eq!(t.read(&mut all), 8);
        assert_eq!(&all[..8], &[3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
        assert!(t.is_empty());
        t.write([1.0, 2.0].into_iter());
        t.clear();
        assert!(t.is_empty());
    }

    #[test]
    fn a_tap_between_two_threads_loses_nothing_it_had_room_for() {
        let t = std::sync::Arc::new(Tap::new(1024));
        let w = t.clone();
        let writer = std::thread::spawn(move || {
            let mut next = 0u32;
            while next < 200_000 {
                let room = w.room().min(64);
                next += w.write((next..next + room as u32).map(|x| x as f32)) as u32;
            }
        });
        let mut want = 0u32;
        let mut buf = [0.0f32; 100];
        while want < 200_000 {
            let n = t.read(&mut buf);
            for &x in &buf[..n] {
                assert_eq!(x, want as f32);
                want += 1;
            }
        }
        writer.join().unwrap();
        assert_eq!(t.dropped.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn the_follower_choice_is_a_channel_or_none() {
        let c = Choice::default();
        assert_eq!(c.get(), None);
        c.set(Some(3));
        assert_eq!(c.get(), Some(3));
        c.set(None);
        assert_eq!(c.get(), None);
    }
}
