//! The session view: each track can play one clip on a loop, launched on a frame of the
//! timeline (the page quantises it to the bar) and stopped the same way. A track that has
//! launched anything leaves the arrangement until [`crate::Command::BackToArrangement`].
//!
//! Timing follows Live's: session clips run on the song's clock.
//! - **A late launch** (its frame already passed when the block that sees it starts, as when
//!   the page's message arrives just after the bar line) starts at once, but its loop is
//!   counted from the frame it was asked for: it plays from the right place in the clip and
//!   stays on the bar grid. Notes that would have started in the frames it missed, and still
//!   sound, start at once.
//! - **A jump of the playhead** (a seek, the arrangement's loop coming round) keeps every loop
//!   on the song's bars: its place is worked out from the frame it was launched on, so after a
//!   jump it plays what it would have played had it been running there all along (and a jump
//!   back before its launch counts its loop backwards). A request still waiting keeps its
//!   distance from the playhead, so it neither waits for the old frame to come round nor
//!   fires at once off the grid; the page then sends it again, quantised to the new
//!   position's next bar (`app/web/lite/session.js`, `seeked`).
//! - **Legato** ([`SessionClip::origin`]): a clip can start on its frame but count its loop
//!   from an earlier one (the clip it takes over from was launched there), so it carries on
//!   from the place the other one had reached instead of from its start.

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
    /// The timeline frame its loop is counted from, if not the frame it starts on: an earlier
    /// one (legato). Later frames count as the start.
    pub origin: Option<u64>,
}

/// One track's session state.
#[derive(Debug, Default)]
pub(crate) struct Session {
    /// It has launched something: the arrangement is not heard on it.
    pub active: bool,
    playing: Option<Box<SessionClip>>,
    /// The timeline frame its loop is counted from: the frame it was launched for (even if
    /// the launch came late), moved back only by whole loops. Jumps don't move it.
    base: u64,
    /// Where the last block ended: a block starting anywhere else is a jump. 0 until known
    /// (frames here are at least `V`).
    last: u64,
    /// What happens next (a clip, or stop), on which frame, and how many frames before that
    /// frame its loop is counted from (legato; 0 otherwise).
    next: Option<(Option<Box<SessionClip>>, u64, u64)>,
}

impl Session {
    /// Asks for `clip` (or a stop) from frame `at` on; hands back a request it replaced.
    pub fn launch(&mut self, clip: Option<Box<SessionClip>>, at: u64) -> Option<Box<SessionClip>> {
        let back = clip
            .as_ref()
            .and_then(|c| c.origin)
            .map_or(0, |o| at.saturating_sub(o));
        self.next
            .replace((clip, at + V, back))
            .and_then(|(c, _, _)| c)
    }

    /// Back to the arrangement: hands back everything it held.
    pub fn leave(&mut self) -> [Option<Box<SessionClip>>; 2] {
        self.active = false;
        [
            self.playing.take(),
            self.next.take().and_then(|(c, _, _)| c),
        ]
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
        let (_, at, _) = self.next.as_ref()?;
        let s = at.saturating_sub(from);
        (s < n as u64).then_some(s as usize)
    }

    /// The playhead was moved to `at` (a seek): see [`Session::follow`].
    pub fn seek(&mut self, at: u64) {
        self.follow(at + V);
    }

    /// Follows a jump of the playhead to `from` (if it moved): a waiting request keeps its
    /// distance from the playhead, and the loop stays counted from where it was launched.
    fn follow(&mut self, from: u64) {
        if self.last != 0 && from != self.last {
            if let Some((_, at, _)) = &mut self.next {
                *at = (*at + from).saturating_sub(self.last).max(1);
            }
        }
        self.last = from;
        if let Some(c) = &self.playing {
            self.base = loop_base(self.base, c.len, from);
        }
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
        if let (Some(cut), Some((Some(c), at, back))) = (cut, &self.next) {
            // Counted from the frame it was asked for (earlier than `cut` if it came late), or
            // from its origin before that (legato).
            any |= mix_loop(
                c,
                (*at).min(cut).saturating_sub(*back),
                cut,
                to,
                from,
                left,
                right,
            );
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
            ok &= notes_loop(c, self.base, from, from, from, cut, to, events);
        }
        if let (Some(cut), Some((Some(c), at, back))) = (cut, &self.next) {
            // Late (or legato): notes it missed since its loop came round, still sounding,
            // start now.
            let at = (*at).min(cut).saturating_sub(*back);
            let len = c.len.max(1);
            let since = at + (cut - at) / len * len;
            ok &= notes_loop(c, at, from, since, cut, None, to, events);
        }
        ok
    }

    /// After the block: the request made, if it was due. Hands back the clip it let go of.
    pub fn advance(&mut self, from: u64, n: usize) -> Option<Box<SessionClip>> {
        let from = from + V;
        self.follow(from);
        self.last = from + n as u64;
        let s = self.switch_v(from, n)?;
        let (clip, at, back) = self.next.take()?;
        self.active = true;
        // Counted from the frame asked for, not the one it started on if that was later (or
        // from its origin: legato).
        self.base = at.min(from + s as u64).saturating_sub(back);
        std::mem::replace(&mut self.playing, clip)
    }
}

/// Where a loop of `len` frames counted from `base` is counted from for the playhead at
/// `from`: `base` itself, or (when `from` is before it, after a jump back) moved back by whole
/// loops to at or before `from`.
fn loop_base(base: u64, len: u64, from: u64) -> u64 {
    if from >= base {
        return base;
    }
    let len = len.max(1);
    base.saturating_sub((base - from).div_ceil(len) * len)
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

/// The block's note events of `c` looping from `base`, from frame `from` on; notes that
/// started from `since` (at most `from`) and still sound start on `from`.
#[allow(clippy::too_many_arguments)]
fn notes_loop(
    c: &SessionClip,
    base: u64,
    block: u64,
    since: u64,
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
        ok &= crate::note_events_at(&m.notes, s, end - s, block, since, from, hi, events);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_counts_back_by_whole_loops_before_its_launch() {
        assert_eq!(loop_base(1000, 100, 1500), 1000);
        assert_eq!(loop_base(1000, 100, 1000), 1000);
        assert_eq!(loop_base(1000, 100, 999), 900);
        assert_eq!(loop_base(1000, 100, 950), 900);
        assert_eq!(loop_base(1000, 100, 900), 900);
        assert_eq!(loop_base(1000, 100, 0), 0);
        assert_eq!(loop_base(V + 1000, 300, V + 5), V - 200);
        assert_eq!(loop_base(1000, 0, 998), 998);
    }
}
