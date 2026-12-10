//! The session view: each track can play one clip on a loop, launched on a frame of the
//! timeline (the page quantises it to the bar) and stopped the same way. A track that has
//! launched anything leaves the arrangement until [`crate::Command::BackToArrangement`].

use crate::{Clip, MidiClip, NoteEvent};

/// Frames here are the timeline's moved this far on, so a loop's start can sit before the
/// song's (after a jump back) without going below zero. Only differences of frames matter.
const V: u64 = 1 << 40;

/// A clip launched in the session view: audio or notes, looped every `len` frames (the
/// clip plays `min(its length, len)` of each loop; the rest is silence). The audio clip's and
/// the MIDI clip's own `start` are not used.
#[derive(Debug, Clone)]
pub struct SessionClip {
    pub audio: Option<Clip>,
    pub midi: Option<MidiClip>,
    pub len: u64,
}

/// One track's session state.
#[derive(Debug, Default)]
pub(crate) struct Session {
    /// It has launched something: the arrangement is not heard on it.
    pub active: bool,
    playing: Option<Box<SessionClip>>,
    /// The timeline frame its loop began on (moved along with jumps of the playhead).
    base: u64,
    /// Where the last block ended: a block starting anywhere else is a jump.
    last: u64,
    /// What happens next (a clip, or stop), and on which frame.
    next: Option<(Option<Box<SessionClip>>, u64)>,
}

impl Session {
    /// Asks for `clip` (or a stop) from frame `at` on; hands back a request it replaced.
    pub fn launch(&mut self, clip: Option<Box<SessionClip>>, at: u64) -> Option<Box<SessionClip>> {
        self.next.replace((clip, at + V)).and_then(|(c, _)| c)
    }

    /// Back to the arrangement: hands back everything it held.
    pub fn leave(&mut self) -> [Option<Box<SessionClip>>; 2] {
        self.active = false;
        [self.playing.take(), self.next.take().and_then(|(c, _)| c)]
    }

    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Whether something is to happen in the block `[from, from + n)`.
    pub fn busy(&self, from: u64, n: usize) -> bool {
        let from = from + V;
        self.playing.is_some() || self.switch_v(from, n).is_some()
    }

    /// The frame (within the block) the waiting request happens on, if it is this block.
    pub fn switch(&self, from: u64, n: usize) -> Option<usize> {
        self.switch_v(from + V, n)
    }

    fn switch_v(&self, from: u64, n: usize) -> Option<usize> {
        let (_, at) = self.next.as_ref()?;
        let s = at.saturating_sub(from);
        (s < n as u64).then_some(s as usize)
    }

    /// Keeps the loop's place across a jump of the playhead.
    fn follow(&mut self, from: u64) {
        if self.playing.is_some() && from != self.last {
            self.base = if from >= self.last {
                self.base + (from - self.last)
            } else {
                self.base.saturating_sub(self.last - from)
            };
        }
        self.last = from;
    }

    /// Adds the block's audio. Returns whether anything sounded.
    pub fn mix(&mut self, from: u64, left: &mut [f32], right: &mut [f32]) -> bool {
        let from = from + V;
        self.follow(from);
        let n = left.len();
        let to = from + n as u64;
        let cut = self.switch_v(from, n).map(|s| from + s as u64);
        let mut any = false;
        if let Some(c) = &self.playing {
            any |= mix_loop(c, self.base, from, cut.unwrap_or(to), from, left, right);
        }
        if let (Some(at), Some((Some(c), _))) = (cut, &self.next) {
            any |= mix_loop(c, at, at, to, from, left, right);
        }
        any
    }

    /// Adds the block's note events (in no order). Returns false if `events` filled up.
    pub fn notes(&mut self, from: u64, n: usize, events: &mut Vec<NoteEvent>) -> bool {
        let from = from + V;
        self.follow(from);
        let to = from + n as u64;
        let cut = self.switch_v(from, n).map(|s| from + s as u64);
        let mut ok = true;
        if let Some(c) = &self.playing {
            // Cut where the next one starts: its notes end on that frame.
            ok &= notes_loop(c, self.base, from, from, cut, to, events);
        }
        if let (Some(at), Some((Some(c), _))) = (cut, &self.next) {
            ok &= notes_loop(c, at, from, at, None, to, events);
        }
        ok
    }

    /// After the block: the request made, if it was due. Hands back the clip it let go of.
    pub fn advance(&mut self, from: u64, n: usize) -> Option<Box<SessionClip>> {
        let from = from + V;
        self.follow(from);
        self.last = from + n as u64;
        let s = self.switch_v(from, n)?;
        let (clip, _) = self.next.take()?;
        self.active = true;
        self.base = from + s as u64;
        std::mem::replace(&mut self.playing, clip)
    }
}

/// The loop iterations of `c` (begun at `base`) that touch `[from, to)`: (their start, how
/// many frames they play).
fn iterations(c: &SessionClip, base: u64, from: u64, to: u64) -> impl Iterator<Item = (u64, u64)> {
    let len = c.len.max(1);
    // The one sounding at `from`, or the one that just ended on it (its notes end there).
    let first = from.saturating_sub(base).saturating_sub(1) / len;
    (first..)
        .map(move |k| base + k * len)
        .take_while(move |&s| s < to)
        .map(move |s| (s, len))
}

fn mix_loop(
    c: &SessionClip,
    base: u64,
    from: u64,
    to: u64,
    block: u64,
    left: &mut [f32],
    right: &mut [f32],
) -> bool {
    let Some(a) = &c.audio else {
        return false;
    };
    let mut any = false;
    for (s, len) in iterations(c, base, from, to) {
        let lo = from.max(s);
        let hi = to.min(s + len);
        if lo >= hi {
            continue;
        }
        let (o, e) = ((lo - block) as usize, (hi - block) as usize);
        any |= crate::dsp::mix_clip_at(a, s, len, lo, &mut left[o..e], &mut right[o..e]);
    }
    any
}

fn notes_loop(
    c: &SessionClip,
    base: u64,
    block: u64,
    from: u64,
    cut: Option<u64>,
    to: u64,
    events: &mut Vec<NoteEvent>,
) -> bool {
    let Some(m) = &c.midi else {
        return true;
    };
    let mut ok = true;
    let stop = cut.unwrap_or(u64::MAX);
    for (s, len) in iterations(c, base, from, cut.unwrap_or(to)) {
        // Each time round ends its notes at the loop's end (or where the clip stops).
        let end = (s + len.min(m.len)).min(stop);
        if end < s {
            continue;
        }
        // Up to and including the end frame, so a note cut off there ends on it.
        let hi = to.min(end + 1);
        ok &= crate::note_events_at(&m.notes, s, end - s, block, from, hi, events);
    }
    ok
}
