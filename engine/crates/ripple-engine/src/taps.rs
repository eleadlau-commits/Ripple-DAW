//! Stems in one pass: what chosen tracks, groups and returns send on after their faders (to
//! the master or their group), copied out block by block while the song renders. Each stem
//! is what that track adds to the mix, so the stems of the tracks that reach the master and
//! of the returns add up to the master before its chain.
//!
//! Made on the control side with room for the longest call to [`crate::Engine::process`] it
//! will see, handed to the engine with [`crate::Command::SetTaps`] and back with the garbage:
//! the audio thread only copies into it.

/// The taps on some tracks: their sound after the fader for the last call to `process`.
#[derive(Debug)]
pub struct Taps {
    /// The tracks tapped, as commands name them (return r is `RETURN_LANE + r`).
    lanes: Vec<usize>,
    /// For every track slot inside the engine (tracks, then returns): its tap, or `NONE`.
    of: Vec<usize>,
    bufs: Vec<[Vec<f32>; 2]>,
    /// Frames the last call to `process` made (what each tap holds).
    frames: usize,
}

const NONE: usize = usize::MAX;

impl Taps {
    /// Taps on `lanes` (as commands name tracks), each holding up to `frames` frames: at least
    /// as many as each call to `process` will be asked for.
    pub fn new(lanes: &[usize], frames: usize) -> Self {
        Self {
            lanes: lanes.to_vec(),
            of: Vec::new(),
            bufs: lanes
                .iter()
                .map(|_| [vec![0.0; frames], vec![0.0; frames]])
                .collect(),
            frames: 0,
        }
    }

    /// Places the taps on the engine's slots (`slot(lane)`: where a lane is inside it, or
    /// usize::MAX), before it goes to the engine.
    pub(crate) fn place(&mut self, slots: usize, slot: impl Fn(usize) -> usize) {
        self.of = vec![NONE; slots];
        for (i, &lane) in self.lanes.iter().enumerate() {
            if let Some(s) = self.of.get_mut(slot(lane)) {
                *s = i;
            }
        }
    }

    /// The tracks are renumbered ([`crate::Command::Relane`]): each tap stays on its track.
    pub(crate) fn relane(&mut self, r: &crate::relane::Relane) {
        r.apply(&mut self.of);
        for l in &mut self.lanes {
            *l = r.lane(*l);
        }
    }

    pub fn len(&self) -> usize {
        self.bufs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bufs.is_empty()
    }

    /// The lane tap `i` listens to.
    pub fn lane(&self, i: usize) -> usize {
        self.lanes[i]
    }

    /// Tap `i`'s left or right channel (`ch` 0 or 1) for the last call to `process`.
    pub fn channel(&self, i: usize, ch: usize) -> &[f32] {
        &self.bufs[i][ch.min(1)][..self.frames]
    }

    /// Where tap `i`'s channel `ch` starts, for a reader across the WebAssembly boundary.
    pub fn ptr(&self, i: usize, ch: usize) -> *const f32 {
        self.bufs[i][ch.min(1)].as_ptr()
    }

    /// The tap on engine slot `slot`, if it has one.
    #[inline]
    pub(crate) fn of(&self, slot: usize) -> Option<usize> {
        self.of.get(slot).copied().filter(|&i| i != NONE)
    }

    /// A call to `process` of `n` frames begins.
    pub(crate) fn begin(&mut self, n: usize) {
        self.frames = n.min(self.bufs.first().map_or(0, |b| b[0].len()));
    }

    /// Clears frames `at..at + n` of every tap: a block begins (a track that makes nothing
    /// in it adds silence).
    pub(crate) fn clear(&mut self, at: usize, n: usize) {
        for [l, r] in &mut self.bufs {
            let cap = l.len();
            let (a, b) = (at.min(cap), (at + n).min(cap));
            l[a..b].fill(0.0);
            r[a..b].fill(0.0);
        }
    }

    /// Tap `i`'s frames `at..at + n`, to write the block into (shorter if it has no room).
    pub(crate) fn block_mut(&mut self, i: usize, at: usize, n: usize) -> (&mut [f32], &mut [f32]) {
        let [l, r] = &mut self.bufs[i];
        let cap = l.len();
        let (a, b) = (at.min(cap), (at + n).min(cap));
        (&mut l[a..b], &mut r[a..b])
    }
}
