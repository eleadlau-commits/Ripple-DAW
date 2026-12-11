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
//! - **The session clock** runs here, not on the page: each track keeps a table of its slots
//!   ([`crate::Command::SetSlot`]: the clip, its follow action, legato and loop length in
//!   beats). When a clip takes over, its follow action is decided at once (the dice are an
//!   engine [`Rng`] seeded by the page) and its launch waits for its frame; Repeat launches the
//!   held clip again on each line of its quantisation; an edited slot that plays takes over at
//!   its next loop. So chains go on with the page hidden, and land on their frames.
//! - **Under a tempo map** a slot's loop is counted in beats from the beat it was launched on:
//!   each time round starts on the map's grid (so loops, the metronome and later launches
//!   agree), and plays its clip at the tempo it was made at (the page makes it at the launch's
//!   tempo), cut off or followed by silence where the map has sped up or slowed down since.
//! - **A tempo change keeps the beat** ([`Session::retime`]): every frame held here moves to
//!   the frame of the same beat under the new tempo, as the transport does.
//! - [`Session::view`] says what plays, from where, and what waits, for the page to show.
//! - **Clip envelopes** ([`SlotEnv`], Live's clip envelopes on session clips): a slot can carry
//!   envelopes for its track's parameters and, an audio clip, its own volume and pan. While its
//!   clip plays they loop with it (each time round its loop starts them again), or on their own
//!   length from the launch (unlinked). [`Session::envelopes`] says where they are each block;
//!   the engine puts their values in place of the track's (as automation, read where the block
//!   ends).

use std::sync::Arc;

use crate::clock::{self, Quant, Rng, Target, Timeline};
use crate::params::DeviceParam;
use crate::{Clip, Envelope, MidiClip, NoteEvent, Param};

/// Frames here are the timeline's moved this far on, so a loop's start can sit before the
/// song's (after a jump back) without going below zero. Only differences of frames matter.
const V: u64 = 1 << 40;

/// How many slots (scenes) a track's table holds.
pub const SCENES: usize = 256;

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

/// What a slot of the table knows besides its clip.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SlotInfo {
    pub follow: clock::Follow,
    /// Carries on from where the clip it takes over had got to.
    pub legato: bool,
    /// The loop's length in beats: each time round starts on the tempo's grid. 0: `len`
    /// frames, whatever the tempo.
    pub beats: f64,
}

/// One slot of a track's table ([`crate::Command::SetSlot`]).
#[derive(Debug)]
pub struct SlotEntry {
    pub clip: SessionClip,
    pub info: SlotInfo,
    /// Its clip envelopes, if it has any (made on the control side, handed back with it).
    pub env: Option<Arc<SlotEnv>>,
}

/// At most this many track parameters a slot's envelopes move (more are left out when made).
pub const SLOT_ENV_PARAMS: usize = 16;

/// A slot's clip envelopes: points at frames from where they start (the clip's loop each time
/// round, or their own loop).
#[derive(Debug, Default)]
pub struct SlotEnv {
    /// Unlinked: they loop every `len` frames from the clip's launch. 0: with the clip's loop.
    pub len: u64,
    /// An audio clip's own volume (linear, times its gain) and pan (balance, -1..1).
    pub clip_gain: Option<Envelope>,
    pub clip_pan: Option<Envelope>,
    /// Track parameters (fader, pan, sends, devices), in place of their values while it plays.
    pub params: Vec<(Param, Envelope)>,
}

impl SlotEnv {
    /// Envelopes for `params` (at most [`SLOT_ENV_PARAMS`]; the same parameter twice keeps the
    /// first) and the clip's own volume and pan, looping every `len` frames (0: with the clip).
    pub fn new(
        len: u64,
        clip_gain: Option<Envelope>,
        clip_pan: Option<Envelope>,
        mut params: Vec<(Param, Envelope)>,
    ) -> Self {
        let mut seen: Vec<Param> = Vec::with_capacity(params.len());
        params.retain(|(p, e)| {
            let keep = !e.points().is_empty() && !seen.contains(p) && seen.len() < SLOT_ENV_PARAMS;
            if keep {
                seen.push(*p);
            }
            keep
        });
        let some = |e: Option<Envelope>| e.filter(|e| !e.points().is_empty());
        Self {
            len,
            clip_gain: some(clip_gain),
            clip_pan: some(clip_pan),
            params,
        }
    }

    /// Whether it moves nothing.
    pub fn is_empty(&self) -> bool {
        self.clip_gain.is_none() && self.clip_pan.is_none() && self.params.is_empty()
    }

    /// Its value for `param` at `pos` frames into its loop, if it moves it.
    pub fn value(&self, param: Param, pos: u64) -> Option<f32> {
        self.params
            .iter()
            .find(|(p, _)| *p == param)
            .and_then(|(_, e)| e.at(pos))
    }

    /// The clip's own gain and balance at `pos` (1 and 0 where it has none).
    pub fn clip_at(&self, pos: u64) -> (f32, f32) {
        let g = self
            .clip_gain
            .as_ref()
            .and_then(|e| e.at(pos))
            .unwrap_or(1.0);
        let p = self
            .clip_pan
            .as_ref()
            .and_then(|e| e.at(pos))
            .unwrap_or(0.0);
        (g.max(0.0), p.clamp(-1.0, 1.0))
    }

    /// Whether it moves any device's parameter (a built-in one's, or one in the free chain).
    pub fn moves_devices(&self) -> bool {
        self.params
            .iter()
            .any(|(p, _)| matches!(p, Param::Device(_) | Param::Unit { .. }))
    }

    /// The device parameters it moves and their values at `pos`: the fixed devices' into
    /// `fixed`, the free chain's (slot, float index, value) into `units`; how many of each.
    pub fn devices_at(
        &self,
        pos: u64,
        fixed: &mut [(DeviceParam, f32); SLOT_ENV_PARAMS],
        units: &mut [(u16, u16, f32); SLOT_ENV_PARAMS],
    ) -> (usize, usize) {
        let (mut f, mut u) = (0, 0);
        for (p, e) in &self.params {
            match (p, e.at(pos)) {
                (Param::Device(d), Some(v)) => {
                    fixed[f] = (*d, v);
                    f += 1;
                }
                (Param::Unit { slot, index }, Some(v)) => {
                    units[u] = (*slot, *index, v);
                    u += 1;
                }
                _ => {}
            }
        }
        (f, u)
    }
}

/// A clip as the session holds it: one sent with its launch, a slot of the table, or a slot's
/// old clip still playing after the slot was changed (until it is let go).
#[derive(Debug)]
pub(crate) enum Held {
    Own(Box<SessionClip>),
    Slot(u16),
    Retired(Box<SlotEntry>),
}

#[derive(Debug)]
struct Play {
    held: Held,
    scene: Option<u16>,
    /// Frames a beat its notes were made at, when that is not the tempo now (it changed
    /// while the clip played or waited): its notes then keep their beats.
    made: Option<f64>,
}

/// What happens next (a clip, or a stop: `held` none), on which frame, and how many frames
/// before that frame its loop is counted from (legato; 0 otherwise).
#[derive(Debug)]
struct Next {
    held: Option<Held>,
    scene: Option<u16>,
    at: u64,
    back: u64,
    /// The engine asked for it (a follow action, Repeat, an edit taking over), not the page.
    auto: bool,
    follow: bool,
    /// As [`Play::made`].
    made: Option<f64>,
}

/// What a track's session does, for the page ([`crate::Status::session`]). Frames are the
/// timeline's.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SessionView {
    /// It has launched something: the arrangement is not heard on it.
    pub active: bool,
    /// Launches the page sent that the engine has taken (to match its own count).
    pub launches: u32,
    pub playing: Option<PlayingView>,
    pub next: Option<NextView>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayingView {
    /// The slot it came from (none: a clip sent with its launch).
    pub scene: Option<u16>,
    /// The frame its loop is counted from, and the frame it started on.
    pub base: u64,
    pub start: u64,
    /// The time round its loop the playhead is in: where it began, and its frames.
    pub loop_start: u64,
    pub loop_len: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NextView {
    pub scene: Option<u16>,
    pub stop: bool,
    pub at: u64,
    pub auto: bool,
    pub follow: bool,
}

/// One track's session state.
#[derive(Debug)]
pub(crate) struct Session {
    /// It has launched something: the arrangement is not heard on it.
    pub active: bool,
    slots: Vec<Option<Box<SlotEntry>>>,
    playing: Option<Play>,
    /// The timeline frame its loop is counted from: the frame it was launched for (even if
    /// the launch came late), moved back only by whole loops. Jumps don't move it.
    base: u64,
    /// The frame it started on (follow actions count from it).
    start: u64,
    /// Where the last block ended: a block starting anywhere else is a jump. 0 until known
    /// (frames here are at least `V`).
    last: u64,
    next: Option<Next>,
    /// Repeat held: the slot launched again on each line of its quantisation.
    repeat: Option<(u16, Quant)>,
    /// The playing clip's follow action has been decided.
    planned: bool,
    /// The playing slot was changed: its new clip takes over at its next loop.
    takeover: bool,
    launches: u32,
    /// Its view was last reported busy (so going idle is reported once more).
    pub shown: bool,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            active: false,
            slots: (0..SCENES).map(|_| None).collect(),
            playing: None,
            base: 0,
            start: 0,
            last: 0,
            next: None,
            repeat: None,
            planned: true,
            takeover: false,
            launches: 0,
            shown: false,
        }
    }
}

/// The clip a held one plays, and its slot's settings.
fn clip_of<'a>(
    slots: &'a [Option<Box<SlotEntry>>],
    h: &'a Held,
) -> Option<(&'a SessionClip, SlotInfo)> {
    match h {
        Held::Own(c) => Some((c, SlotInfo::default())),
        Held::Slot(i) => slots
            .get(*i as usize)
            .and_then(|s| s.as_deref())
            .map(|s| (&s.clip, s.info)),
        Held::Retired(e) => Some((&e.clip, e.info)),
    }
}

/// A frame here (moved on by `V`) for a timeline frame (fractional).
fn fv(frame: f64) -> u64 {
    (frame + V as f64).round().max(0.0) as u64
}

/// The timeline frame (fractional) of a frame here.
fn real(f: u64) -> f64 {
    f as f64 - V as f64
}

impl Session {
    /// Asks for `clip` (or a stop) from frame `at` on; hands back a request it replaced.
    pub fn launch(&mut self, clip: Option<Box<SessionClip>>, at: u64) -> Option<Held> {
        let back = clip
            .as_ref()
            .and_then(|c| c.origin)
            .map_or(0, |o| at.saturating_sub(o));
        self.launches = self.launches.wrapping_add(1);
        self.ask(Next {
            held: clip.map(Held::Own),
            scene: None,
            at: at + V,
            back,
            auto: false,
            follow: false,
            made: None,
        })
    }

    /// Asks for the clip in slot `scene` from frame `at` on, its loop counted from `origin`
    /// (legato) if given; hands back a request it replaced. `Err` if the slot is empty.
    pub fn launch_slot(
        &mut self,
        scene: u16,
        at: u64,
        origin: Option<u64>,
    ) -> Result<Option<Held>, ()> {
        if self.slots.get(scene as usize).is_none_or(Option::is_none) {
            return Err(());
        }
        self.launches = self.launches.wrapping_add(1);
        Ok(self.ask(Next {
            held: Some(Held::Slot(scene)),
            scene: Some(scene),
            at: at + V,
            back: origin.map_or(0, |o| at.saturating_sub(o)),
            auto: false,
            follow: false,
            made: None,
        }))
    }

    fn ask(&mut self, next: Next) -> Option<Held> {
        self.next.replace(next).and_then(|n| n.held)
    }

    /// Puts a clip in slot `scene` of the table (or empties it); hands back what it let go
    /// of. A clip that plays (or waits) from the slot plays on from its old clip; one that
    /// plays takes the new one over at its next loop.
    pub fn set_slot(
        &mut self,
        scene: usize,
        entry: Option<Box<SlotEntry>>,
    ) -> Option<Box<SlotEntry>> {
        let Some(slot) = self.slots.get_mut(scene) else {
            return entry;
        };
        let mut old = std::mem::replace(slot, entry);
        let filled = slot.is_some();
        let me = |h: &Held| matches!(h, Held::Slot(i) if *i as usize == scene);
        if let Some(p) = self.playing.as_mut().filter(|p| me(&p.held)) {
            if let Some(o) = old.take() {
                p.held = Held::Retired(o);
            }
            self.takeover = filled;
        }
        if let Some(n) = self.next.as_mut() {
            if n.held.as_ref().is_some_and(me) && !filled {
                if let Some(o) = old.take() {
                    n.held = Some(Held::Retired(o));
                }
            }
        }
        old
    }

    /// Repeat held on slot `scene` (`None`: let go): it is launched again on each line of
    /// `quant` (a sixteenth for none) as soon as the last one has started.
    pub fn set_repeat(&mut self, repeat: Option<(u16, Quant)>) {
        self.repeat = repeat;
    }

    /// Back to the arrangement: hands back everything it held.
    pub fn leave(&mut self) -> [Option<Held>; 2] {
        self.active = false;
        self.repeat = None;
        self.takeover = false;
        [
            self.playing.take().map(|p| p.held),
            self.next.take().and_then(|n| n.held),
        ]
    }

    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Nothing to report: out of the session, with nothing playing or waiting.
    pub fn idle(&self) -> bool {
        !self.active && self.playing.is_none() && self.next.is_none()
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
        let at = self.next.as_ref()?.at;
        let s = at.saturating_sub(from);
        (s < n as u64).then_some(s as usize)
    }

    /// The playhead was moved to `at` (a seek): see [`Session::follow`].
    pub fn seek(&mut self, at: u64) {
        self.follow(at + V);
    }

    /// The tempo changed from `old` to `new` with the music keeping its place: every frame
    /// held moves to the frame of the same beat.
    /// Notes made at the old tempo keep their beats from then on ([`Play::made`]), except a
    /// clip waiting for `landing` (a scene's tempo landing with it: made at the new tempo).
    pub fn retime(&mut self, old: &Timeline, new: &Timeline, landing: Option<u64>) {
        let fpb = |f: u64| old.frames_per_beat(real(f));
        if let Some(p) = &mut self.playing {
            p.made.get_or_insert(fpb(self.start));
        }
        if let Some(n) = &mut self.next {
            if n.made.is_none() && landing.map(|l| l + V) != Some(n.at) {
                n.made = Some(fpb(n.at));
            }
        }
        let map = |f: u64| fv(clock::keep_beat(old, new, real(f)));
        if self.last != 0 {
            self.last = map(self.last);
        }
        if self.playing.is_some() {
            self.base = map(self.base);
            self.start = map(self.start);
        }
        if let Some(n) = &mut self.next {
            let at = map(n.at);
            n.back = at.saturating_sub(map(n.at.saturating_sub(n.back)));
            n.at = at;
        }
    }

    /// Follows a jump of the playhead to `from` (if it moved): a waiting request keeps its
    /// distance from the playhead, and the loop stays counted from where it was launched.
    fn follow(&mut self, from: u64) {
        if self.last != 0 && from != self.last {
            if let Some(n) = &mut self.next {
                n.at = (n.at + from).saturating_sub(self.last).max(1);
            }
        }
        self.last = from;
        // A loop counted in frames moves back by whole loops (one in beats needs nothing:
        // its times round before the launch are on the grid too).
        if let Some((c, info)) = self
            .playing
            .as_ref()
            .and_then(|p| clip_of(&self.slots, &p.held))
        {
            if info.beats <= 0.0 {
                self.base = loop_base(self.base, c.len, from);
            }
        }
    }

    /// Adds the block's audio. Returns whether anything sounded.
    pub fn mix(&mut self, from: u64, left: &mut [f32], right: &mut [f32], tl: &Timeline) -> bool {
        let from = from + V;
        self.follow(from);
        let n = left.len();
        let to = from + n as u64;
        let cut = self.switch_v(from, n).map(|s| from + s as u64);
        let mut any = false;
        if let Some((c, info)) = self
            .playing
            .as_ref()
            .and_then(|p| clip_of(&self.slots, &p.held))
        {
            any |= mix_loop(
                c,
                &info,
                self.base,
                from,
                cut.unwrap_or(to),
                from,
                left,
                right,
                tl,
            );
        }
        if let (Some(cut), Some(nx)) = (cut, &self.next) {
            if let Some((c, info)) = nx.held.as_ref().and_then(|h| clip_of(&self.slots, h)) {
                // Counted from the frame it was asked for (earlier than `cut` if it came
                // late), or from its origin before that (legato).
                let base = nx.at.min(cut).saturating_sub(nx.back);
                any |= mix_loop(c, &info, base, cut, to, from, left, right, tl);
            }
        }
        any
    }

    /// Adds the block's note events (in no order). Returns false if `events` filled up.
    pub fn notes(
        &mut self,
        from: u64,
        n: usize,
        events: &mut Vec<NoteEvent>,
        tl: &Timeline,
    ) -> bool {
        let from = from + V;
        self.follow(from);
        let to = from + n as u64;
        let cut = self.switch_v(from, n).map(|s| from + s as u64);
        let mut ok = true;
        if let Some((c, info)) = self
            .playing
            .as_ref()
            .and_then(|p| clip_of(&self.slots, &p.held))
        {
            // Cut where the next one starts: its notes end on that frame.
            let made = self.playing.as_ref().and_then(|p| p.made);
            ok &= notes_loop(
                c, &info, made, self.base, from, from, from, cut, to, events, tl,
            );
        }
        if let (Some(cut), Some(nx)) = (cut, &self.next) {
            if let Some((c, info)) = nx.held.as_ref().and_then(|h| clip_of(&self.slots, h)) {
                // Late (or legato): notes it missed since its loop came round, still
                // sounding, start now.
                let at = nx.at.min(cut).saturating_sub(nx.back);
                let since = iterations(c.len, &info, at, cut, cut + 1, tl)
                    .filter(|&(s, _)| s <= cut)
                    .last()
                    .map_or(at, |(s, _)| s.max(at));
                ok &= notes_loop(
                    c, &info, nx.made, at, from, since, cut, None, to, events, tl,
                );
            }
        }
        ok
    }

    /// After the block: the request made, if it was due, then what the session clock asks
    /// for (a follow action, Repeat, an edited slot taking over). What it lets go of goes to
    /// `gone`.
    pub fn advance(
        &mut self,
        from: u64,
        n: usize,
        tl: &Timeline,
        rng: &mut Rng,
        gone: &mut impl FnMut(Held),
    ) {
        let from = from + V;
        self.follow(from);
        let end = from + n as u64;
        self.last = end;
        if let Some(s) = self.switch_v(from, n) {
            if let Some(nx) = self.next.take() {
                self.active = true;
                // Counted from the frame asked for, not the one it started on if that was
                // later (or from its origin: legato).
                let start = nx.at.min(from + s as u64);
                let play = nx.held.map(|held| Play {
                    held,
                    scene: nx.scene,
                    made: nx.made,
                });
                if let Some(old) = std::mem::replace(&mut self.playing, play) {
                    gone(old.held);
                }
                self.base = start.saturating_sub(nx.back);
                self.start = start;
                self.planned = false;
                self.takeover = false;
            }
        }
        self.plan(end, tl, rng, gone);
    }

    /// What the clock asks for next, with the playhead at `now`.
    fn plan(&mut self, now: u64, tl: &Timeline, rng: &mut Rng, gone: &mut impl FnMut(Held)) {
        let Some(p) = &self.playing else {
            self.takeover = false;
            return;
        };
        let free = self.next.as_ref().is_none_or(|n| n.auto);
        if std::mem::take(&mut self.takeover) && free {
            // An edited slot that plays: its new clip at its next loop, counted from the
            // same base (seamless), deciding its follow action again from there.
            if let (Some(sc), Some((c, info))) = (p.scene, clip_of(&self.slots, &p.held)) {
                let at = iterations(c.len, &info, self.base, now, now + 1, tl)
                    .map(|(s, len)| s + len)
                    .find(|&e| e >= now)
                    .unwrap_or(now);
                let old = self.next.replace(Next {
                    held: Some(Held::Slot(sc)),
                    scene: Some(sc),
                    at,
                    back: at.saturating_sub(self.base),
                    auto: true,
                    follow: false,
                    made: None,
                });
                if let Some(h) = old.and_then(|n| n.held) {
                    gone(h);
                }
                self.planned = true;
                return;
            }
        }
        if !std::mem::replace(&mut self.planned, true) && self.next.is_none() {
            self.plan_follow(tl, rng);
        }
        if self.next.is_none() {
            self.plan_repeat(now, tl);
        }
    }

    /// The playing clip's follow action, decided once as it takes over (the dice thrown
    /// now), waiting for its frame.
    fn plan_follow(&mut self, tl: &Timeline, rng: &mut Rng) {
        let Some(p) = &self.playing else { return };
        let Some(cur) = p.scene else { return };
        let Some((c, info)) = clip_of(&self.slots, &p.held) else {
            return;
        };
        let f = info.follow;
        let Some((action, jump)) = f.pick(rng.unit()) else {
            return;
        };
        let slots = &self.slots;
        let target = clock::follow_target(
            action,
            jump,
            SCENES,
            |i| slots[i].is_some(),
            cur as usize,
            rng.unit(),
        );
        let start = self.start;
        let at = if f.linked {
            let times = f.times.max(1);
            if info.beats > 0.0 {
                fv(tl.frame_at(tl.beat_at(real(start)) + info.beats * times as f64))
            } else {
                start + c.len.max(1) * times as u64
            }
        } else {
            fv(tl.frame_at(tl.beat_at(real(start)) + f.time.max(0.0)))
        };
        let next = match target {
            Target::Nothing => return,
            Target::Stop => Next {
                held: None,
                scene: None,
                at,
                back: 0,
                auto: true,
                follow: true,
                made: None,
            },
            Target::Scene(j) => Next {
                held: Some(Held::Slot(j as u16)),
                scene: Some(j as u16),
                at,
                back: self.legato_back(j, at),
                auto: true,
                follow: true,
                made: None,
            },
        };
        self.next = Some(next);
    }

    /// Frames before `at` a launch of slot `j` counts its loop from: legato carries on from
    /// the playing loop's base.
    fn legato_back(&self, j: usize, at: u64) -> u64 {
        let legato = self.slots[j].as_ref().is_some_and(|s| s.info.legato);
        if legato && self.playing.is_some() && self.base < at {
            at - self.base
        } else {
            0
        }
    }

    /// Repeat: the held slot again on the next line of its quantisation once it has started.
    fn plan_repeat(&mut self, now: u64, tl: &Timeline) {
        let Some((sc, q)) = self.repeat else { return };
        let Some(p) = &self.playing else { return };
        if p.scene != Some(sc) || self.slots.get(sc as usize).is_none_or(Option::is_none) {
            return;
        }
        let q = if q == Quant::None {
            Quant::Beats(0.25)
        } else {
            q
        };
        let from = now.max(self.start + 1);
        let Some(at) = clock::next_line(tl, from.saturating_sub(V), q) else {
            return;
        };
        let at = at + V;
        self.next = Some(Next {
            held: Some(Held::Slot(sc)),
            scene: Some(sc),
            at,
            back: self.legato_back(sc as usize, at),
            auto: true,
            follow: false,
            made: None,
        });
    }

    /// The playing slot's clip envelopes, and how far into their loop they are at timeline
    /// frame `at` (round their own loop when unlinked, else round the clip's). None while it
    /// plays the arrangement, plays a clip without them, or before its clip starts.
    pub fn envelopes(&self, at: u64, tl: &Timeline) -> Option<(&SlotEnv, u64)> {
        if !self.active {
            return None;
        }
        let (env, clip, info) = match &self.playing.as_ref()?.held {
            Held::Slot(i) => {
                let s = self.slots.get(*i as usize)?.as_deref()?;
                (s.env.as_deref()?, &s.clip, s.info)
            }
            Held::Retired(e) => (e.env.as_deref()?, &e.clip, e.info),
            Held::Own(_) => return None,
        };
        let p = at + V;
        if p < self.start {
            return None;
        }
        let pos = if env.len > 0 {
            let b = loop_base(self.base, env.len, p);
            (p - b) % env.len
        } else {
            let (s, _) = iterations(clip.len, &info, self.base, p, p + 1, tl)
                .filter(|&(s, _)| s <= p)
                .last()?;
            p - s
        };
        Some((env, pos))
    }

    /// What it does with the playhead at timeline frame `pos`, for the page.
    pub fn view(&self, pos: u64, tl: &Timeline) -> SessionView {
        let r = |f: u64| f.saturating_sub(V);
        let p = pos + V;
        SessionView {
            active: self.active,
            launches: self.launches,
            playing: self.playing.as_ref().map(|pl| {
                let (loop_start, loop_len) = clip_of(&self.slots, &pl.held)
                    .and_then(|(c, info)| {
                        iterations(c.len, &info, self.base, p, p + 1, tl)
                            .filter(|&(s, _)| s <= p)
                            .last()
                    })
                    .unwrap_or((self.base, 0));
                PlayingView {
                    scene: pl.scene,
                    base: r(self.base),
                    start: r(self.start),
                    loop_start: r(loop_start),
                    loop_len,
                }
            }),
            next: self.next.as_ref().map(|n| NextView {
                scene: n.scene,
                stop: n.held.is_none(),
                at: r(n.at),
                auto: n.auto,
                follow: n.follow,
            }),
        }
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

/// The times round a loop (begun at `base`) that touch `[from, to)`: (their start, how many
/// frames they last). In beats (`info.beats`) each starts on the tempo's grid; else every
/// `len` frames.
fn iterations<'a>(
    len: u64,
    info: &SlotInfo,
    base: u64,
    from: u64,
    to: u64,
    tl: &Timeline<'a>,
) -> impl Iterator<Item = (u64, u64)> + 'a {
    let tl = *tl;
    let beats = info.beats;
    let len = len.max(1);
    let (base_beat, first) = if beats > 0.0 {
        let b0 = tl.beat_at(real(base));
        // One before the one sounding at `from` (the one that just ended there ends its
        // notes on it; earlier ones touch nothing).
        (
            b0,
            ((tl.beat_at(real(from)) - b0) / beats).floor() as i64 - 1,
        )
    } else {
        // The one sounding at `from`, or the one that just ended on it.
        (
            0.0,
            (from.saturating_sub(base).saturating_sub(1) / len) as i64,
        )
    };
    (first..)
        .map(move |k| {
            if beats > 0.0 {
                let s = fv(tl.frame_at(base_beat + k as f64 * beats));
                let e = fv(tl.frame_at(base_beat + (k + 1) as f64 * beats));
                (s, e.saturating_sub(s).max(1))
            } else {
                (base + k as u64 * len, len)
            }
        })
        .take_while(move |&(s, _)| s < to)
}

#[allow(clippy::too_many_arguments)]
fn mix_loop(
    c: &SessionClip,
    info: &SlotInfo,
    base: u64,
    from: u64,
    to: u64,
    block: u64,
    left: &mut [f32],
    right: &mut [f32],
    tl: &Timeline,
) -> bool {
    let Some(a) = &c.audio else {
        return false;
    };
    let mut any = false;
    for (s, len) in iterations(c.len, info, base, from, to, tl) {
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
    info: &SlotInfo,
    made: Option<f64>,
    base: u64,
    block: u64,
    since: u64,
    from: u64,
    cut: Option<u64>,
    to: u64,
    events: &mut Vec<NoteEvent>,
    tl: &Timeline,
) -> bool {
    let Some(m) = &c.midi else {
        return true;
    };
    let mut ok = true;
    let stop = cut.unwrap_or(u64::MAX);
    for (s, len) in iterations(c.len, info, base, from, cut.unwrap_or(to), tl) {
        if let (Some(fpb), true) = (made, info.beats > 0.0) {
            // Made at another tempo: each note at its beat from the loop's start.
            let b = tl.beat_at(real(s));
            let at = |r: u64| fv(tl.frame_at(b + r as f64 / fpb));
            let rel = |f: u64| (tl.beat_at(real(f)) - b) * fpb;
            let end = (s + len).min(at(m.len)).min(stop);
            if end < s {
                continue;
            }
            let hi = to.min(end + 1);
            ok &= crate::note_events_remapped(
                &m.notes, s, at, rel, end, block, since, from, hi, events,
            );
            continue;
        }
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
