//! Where tracks send their sound (the master, or a group track) and which tracks key another
//! track's compressor or gate (sidechains), and the order that makes every track run after
//! everything it hears. Sized for every track up front; changing a route never allocates.

/// How many tracks one sidechain can listen to at once; what they make is summed into its key.
pub const KEY_SOURCES: usize = 3;
/// A track's sidechains: each is a key (up to [`KEY_SOURCES`] tracks, summed) that any of its
/// compressors and gates can hear. The fixed chain's compressor hears sidechain 0 and its gate
/// sidechain 1 ([`crate::Command::SetSidechain`]); a free chain's compressor or gate names the
/// one it hears in its settings (`chain::KEY_FLOAT`), so each device can have its own.
pub use ripple_device_sdk::SIDECHAINS;
/// A track's sidechain slots: sidechain `d`, source `j` is slot `d * KEY_SOURCES + j`.
pub const KEYS: usize = SIDECHAINS * KEY_SOURCES;
/// A track's sidechain inputs, by slot (see [`KEYS`]).
pub type Keys = [Option<usize>; KEYS];
/// Everything a track hears from other tracks, for the order: its sidechain keys, its Audio
/// From (when that track runs first) and its MIDI From.
pub const HEARS: usize = KEYS + 2;
pub type Hears = [Option<usize>; HEARS];
/// Where a track's sound and its MIDI go: its group (or none: the master), and its MIDI To.
pub type Feeds = [Option<usize>; 2];
/// The most tracks one track hears MIDI from: its MIDI From and the tracks whose MIDI To is it.
pub const MIDI_INS: usize = 4;
/// Room for each track's MIDI as another track hears it, per block.
pub const MIDI_ROOM: usize = 256;

/// Left and right of one block.
pub type Stereo<'a> = (&'a [f32], &'a [f32]);

/// Where on a track another track listens (Audio From, a sidechain), as in Live: before its
/// devices (`PreFx`: its clips, instrument or input), after them (`PostFx`, before its fader
/// and mute), or as it leaves (`PostMixer`: after the fader, pan, mute and solo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tap {
    PreFx,
    PostFx,
    #[default]
    PostMixer,
}

/// The three taps.
pub const TAPS: usize = 3;

impl Tap {
    pub fn index(self) -> usize {
        self as usize
    }
    /// 0 pre FX, 1 post FX, 2 post mixer; anything else post mixer.
    pub fn from_code(code: u32) -> Tap {
        match code {
            0 => Tap::PreFx,
            1 => Tap::PostFx,
            _ => Tap::PostMixer,
        }
    }
}

/// What a track records and monitors in place of the interface's input: another track (a
/// group, or a return), or the master (resampling).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Lane(usize),
    Master,
}

/// A track's side of the crossfader: A fades out as it moves to B, and B as it moves to A.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

/// The gain the crossfader at `pos` (-1 all A, 0 the middle, 1 all B) gives a track on
/// `side`. Both sides play at full level in the middle; each fades out with an equal-power
/// (quarter-cosine) curve over the far half, as a DJ mixer's constant curve does.
pub fn crossfade_gain(side: Option<Side>, pos: f32) -> f32 {
    let p = pos.clamp(-1.0, 1.0);
    let away = match side {
        None => return 1.0,
        Some(Side::A) => p,
        Some(Side::B) => -p,
    };
    if away <= 0.0 {
        1.0
    } else {
        (away * std::f32::consts::FRAC_PI_2).cos().max(0.0)
    }
}

/// The part of a block of `n` frames starting at timeline frame `from` that the punch-in
/// (`start`) and punch-out (`end`) locators let a recording keep: (offset, frames), or `None`
/// if none of it. Either locator may be off.
pub fn punch_span(
    from: u64,
    n: usize,
    start: Option<u64>,
    end: Option<u64>,
) -> Option<(usize, usize)> {
    let a = start.map_or(from, |s| s.max(from));
    let b = end.map_or(from + n as u64, |e| e.min(from + n as u64));
    (b > a).then(|| ((a - from) as usize, (b - a) as usize))
}

/// Room for [`order`]'s working state, sized for `tracks` up front.
pub struct OrderScratch {
    indeg: Vec<u32>,
    /// For each track, where its list of listening tracks starts in `heard` (CSR, one past
    /// the end at `tracks`).
    start: Vec<u32>,
    heard: Vec<u32>,
}

impl OrderScratch {
    pub fn new(tracks: usize) -> Self {
        OrderScratch {
            indeg: vec![0; tracks],
            start: vec![0; tracks + 1],
            heard: vec![0; tracks * HEARS],
        }
    }
}

/// Puts in `out` an order of the `feeds.len()` tracks in which each track comes after every
/// track that feeds it (its group's children, the tracks whose MIDI goes to it) and every
/// track it hears (its sidechains' sources, its Audio and MIDI From). False if there is no
/// such order (a loop), and `out` is then incomplete. Linear in the number of tracks; `s` and
/// `out` need room for every track, so nothing here allocates.
pub fn order(feeds: &[Feeds], hears: &[Hears], s: &mut OrderScratch, out: &mut Vec<usize>) -> bool {
    let n = feeds.len();
    let (indeg, start, heard) = (&mut s.indeg, &mut s.start, &mut s.heard);
    indeg[..n].fill(0);
    start[..=n].fill(0);
    for t in 0..n {
        for &g in feeds[t].iter().flatten() {
            if g >= n {
                return false;
            }
            indeg[g] += 1;
        }
        for &k in hears[t].iter().flatten() {
            if k >= n {
                return false;
            }
            indeg[t] += 1;
            start[k + 1] += 1;
        }
    }
    for v in 0..n {
        start[v + 1] += start[v];
    }
    // Fill each source's list, using `start[v]` as a cursor, then shift the starts back.
    for (t, ks) in hears.iter().enumerate().take(n) {
        for &k in ks.iter().flatten() {
            heard[start[k] as usize] = t as u32;
            start[k] += 1;
        }
    }
    for v in (1..=n).rev() {
        start[v] = start[v - 1];
    }
    start[0] = 0;
    out.clear();
    out.extend((0..n).filter(|&t| indeg[t] == 0));
    let mut i = 0;
    while i < out.len() {
        let v = out[i];
        i += 1;
        for &g in feeds[v].iter().flatten() {
            indeg[g] -= 1;
            if indeg[g] == 0 {
                out.push(g);
            }
        }
        for &t in &heard[start[v] as usize..start[v + 1] as usize] {
            let t = t as usize;
            indeg[t] -= 1;
            if indeg[t] == 0 {
                out.push(t);
            }
        }
    }
    out.len() == n
}

/// The routing levels of `order` (made by [`order`]): a track's level is one more than the
/// highest level of what feeds it or what it hears (0 for a track that hears nothing). Puts in
/// `ends` where each level ends in `order`. [`order`]'s queue already lists the tracks level by
/// level (a track joins it when the last of what it depends on runs, and that is one of the
/// highest level), so each level is one stretch of it; where one is not (never, but cheap to
/// check), the stretch ends there, so a level never holds two tracks where one hears the
/// other. Linear in the tracks and their edges; never allocates (`level` has room for every
/// track, `ends` for one more).
pub fn levels(
    order: &[usize],
    feeds: &[Feeds],
    hears: &[Hears],
    level: &mut [u32],
    ends: &mut Vec<usize>,
) {
    let n = order.len();
    level[..n].fill(0);
    // What each track depends on is in `hears` (its sources) and in the others' `feeds`:
    // push levels forward along the order.
    for &v in order {
        let mut l = level[v];
        for &k in hears[v].iter().flatten() {
            l = l.max(level[k] + 1);
        }
        level[v] = l;
        for &g in feeds[v].iter().flatten() {
            level[g] = level[g].max(l + 1);
        }
    }
    ends.clear();
    for i in 1..n {
        if level[order[i]] != level[order[i - 1]] {
            ends.push(i);
        }
    }
    if n > 0 {
        ends.push(n);
    }
}

/// Whether track `t` may sound under solo: it is soloed, or a group it feeds (at any depth)
/// is, or a track feeding it (at any depth) is, so a soloed track's groups carry it to the
/// master and a soloed group brings its children.
pub fn solo_reaches(t: usize, outputs: &[Option<usize>], solo: &[bool]) -> bool {
    let n = outputs.len();
    // Follows t's groups upward; true if `hit` is met. Bounded, in case of a loop.
    let up = |from: Option<usize>, hit: &dyn Fn(usize) -> bool| {
        let mut at = from;
        for _ in 0..=n {
            match at {
                Some(x) if hit(x) => return true,
                Some(x) => at = outputs[x],
                None => break,
            }
        }
        false
    };
    // t or one of its groups is soloed, or a soloed track sends into t.
    up(Some(t), &|x| solo[x]) || (0..n).any(|s| s != t && solo[s] && up(outputs[s], &|x| x == t))
}

/// The engine's routing state and the buffers it needs, made once. It covers the tracks and,
/// after them, the return tracks (track `tracks + r` is return `r`): returns hear the tracks'
/// sends and earlier returns' sends, and always run after every track, in their own order.
pub(crate) struct Routing {
    pub outputs: Vec<Option<usize>>,
    pub keys: Vec<Keys>,
    /// Per track and sidechain slot: where on its source the key listens.
    pub key_tap: Vec<[Tap; KEYS]>,
    /// Per track: what it records and monitors in place of the interface's input (Audio From).
    pub from: Vec<Option<(Source, Tap)>>,
    /// Per track: with an Audio From naming a track, the extra output of that track's
    /// instrument plug-in it hears in place of the track (W1, [`crate::Command::SetPluginOut`]).
    pub from_out: Vec<Option<u8>>,
    /// How many tracks hear each track's plug-in outputs, and per listening track, what it
    /// hears of them this block (written by its source as it plays) and whether it was.
    pub plug_heard: Vec<u32>,
    plug_out: Vec<f32>,
    plug_ok: Vec<bool>,
    /// Per track: the track whose MIDI it plays (MIDI From), and the track its MIDI goes to in
    /// place of its own instrument (MIDI To).
    pub midi_from: Vec<Option<usize>>,
    pub midi_to: Vec<Option<usize>>,
    /// Per track: every track it hears MIDI from (both of the above, made by `reorder`).
    pub midi_ins: Vec<[Option<usize>; MIDI_INS]>,
    /// Per track: its crossfader side, and where the crossfader is.
    pub side: Vec<Option<Side>>,
    pub crossfader: f32,
    /// Tracks in the order they run, then the returns.
    pub order: Vec<usize>,
    /// Where each routing level of the tracks ends in `order` (the tracks of one level hear
    /// nothing of each other, so they may run side by side; see [`levels`]).
    pub level_ends: Vec<usize>,
    level: Vec<u32>,
    scratch: Vec<usize>,
    graph: OrderScratch,
    feeds: Vec<Feeds>,
    hears: Vec<Hears>,
    /// How many of them are tracks; the rest are returns.
    pub tracks: usize,
    /// How many tracks feed each track (a group has some).
    pub children: Vec<u32>,
    /// How many tracks listen to each track at each tap (sidechains and Audio From), and to
    /// its MIDI.
    pub heard: Vec<[u32; TAPS]>,
    pub midi_heard: Vec<u32>,
    /// Per return, then the master (index `returns`): which taps a track listens to. Those
    /// run after the tracks, so a track hears what they made in the block before.
    pub late_heard: Vec<[bool; TAPS]>,
    /// Per track and channel, max_block frames: what its children (or, for a return, its
    /// sends) add up to.
    pub bus: Vec<f32>,
    /// Per tap, track and channel: its sound at that tap, for the tracks that listen to it.
    taps: [Vec<f32>; TAPS],
    /// The returns' and the master's taps from the last block (late sources), by
    /// `late_slot`, with whether each was written then.
    late: Vec<f32>,
    pub late_ok: Vec<bool>,
    /// Where the last block started on the timeline, how long it was, and whether it rolled:
    /// what a recording of a late source places its audio by.
    pub last_from: u64,
    pub last_n: usize,
    pub last_rolled: bool,
    /// Per track, the MIDI it played this block (after its MIDI effects), for the tracks that
    /// hear it, and whether it was made this block.
    pub midi_out: Vec<Vec<crate::NoteEvent>>,
    pub midi_made: Vec<bool>,
    /// This block: whether the track's bus got anything, and whether each tap was written.
    pub fed: Vec<bool>,
    tapped: [Vec<bool>; TAPS],
    /// Whether each track may sound under the current solos (recomputed when solos change),
    /// and whether its sends may: soloing only returns leaves the tracks feeding them.
    pub solo_ok: Vec<bool>,
    pub send_ok: Vec<bool>,
    soloed: Vec<bool>,
    pub zeros: Vec<f32>,
    pub max_block: usize,
    /// A route changed since the order was last made: reorder once, after this block's commands.
    pub dirty: bool,
    stack: Vec<usize>,
    seen: Vec<bool>,
    /// How many of the tracks' sources (sidechain keys, MIDI From, Audio From heard in the
    /// same block) name each lane, kept by [`Routing::hearing`]: [`Routing::reaches`] scans
    /// for a lane's listeners only when it has any.
    listeners: Vec<u32>,
    /// Plug-in delay compensation: the frames each track's own plug-ins add, how far each must
    /// hold its sound back, and how late the master hears the song (see `compensate`).
    pub own: Vec<u32>,
    /// Frames each track is made early by (a negative Track Delay, [`crate::trackdelay`]):
    /// counted as late as that where the paths meet, so the others wait for it.
    pub early: Vec<u32>,
    pub comp: Vec<u32>,
    pub latency: u32,
    arrive: Vec<u32>,
    /// Per return: which later returns it sends to (an edge for compensation).
    pub rsend: Vec<[bool; crate::RETURNS]>,
    /// How long each track's sends wait so they all reach the returns together.
    pub sdelay: Vec<u32>,
    /// How long each track's sidechain keys (per device) wait so they line up with what it
    /// hears: for the latest of a key's sources.
    pub kdelay: Vec<[u32; SIDECHAINS]>,
    /// Per return: how long the tracks' sends wait at its input (to meet earlier returns'
    /// sends), and how long its own send to each later return waits.
    pub in_delay: Vec<u32>,
    pub pair: Vec<[u32; crate::RETURNS]>,
}

impl Routing {
    pub fn new(tracks: usize, returns: usize, max_block: usize) -> Self {
        let all = tracks + returns;
        let tap_buf = || vec![0.0; all * 2 * max_block];
        let mut r = Routing {
            outputs: vec![None; all],
            keys: vec![[None; KEYS]; all],
            key_tap: vec![[Tap::PostMixer; KEYS]; all],
            from: vec![None; all],
            from_out: vec![None; all],
            plug_heard: vec![0; all],
            plug_out: vec![0.0; tracks * 2 * max_block],
            plug_ok: vec![false; tracks],
            midi_from: vec![None; all],
            midi_to: vec![None; all],
            midi_ins: vec![[None; MIDI_INS]; all],
            side: vec![None; all],
            crossfader: 0.0,
            order: Vec::with_capacity(all),
            level_ends: Vec::with_capacity(all + 1),
            level: vec![0; all],
            scratch: Vec::with_capacity(all),
            graph: OrderScratch::new(all),
            feeds: vec![[None; 2]; all],
            hears: vec![[None; HEARS]; all],
            tracks,
            children: vec![0; all],
            heard: vec![[0; TAPS]; all],
            midi_heard: vec![0; all],
            late_heard: vec![[false; TAPS]; returns + 1],
            bus: tap_buf(),
            taps: [tap_buf(), tap_buf(), tap_buf()],
            late: vec![0.0; (returns + 1) * TAPS * 2 * max_block],
            late_ok: vec![false; (returns + 1) * TAPS],
            last_from: 0,
            last_n: 0,
            last_rolled: false,
            midi_out: (0..all).map(|_| Vec::with_capacity(MIDI_ROOM)).collect(),
            midi_made: vec![false; all],
            fed: vec![false; all],
            tapped: [vec![false; all], vec![false; all], vec![false; all]],
            solo_ok: vec![true; all],
            send_ok: vec![true; all],
            soloed: vec![false; all],
            zeros: vec![0.0; max_block],
            max_block,
            dirty: false,
            stack: Vec::with_capacity(all),
            seen: vec![false; all],
            listeners: vec![0; all],
            own: vec![0; all],
            early: vec![0; all],
            comp: vec![0; all],
            latency: 0,
            arrive: vec![0; all],
            rsend: vec![[false; crate::RETURNS]; returns],
            sdelay: vec![0; all],
            kdelay: vec![[0; SIDECHAINS]; all],
            in_delay: vec![0; returns],
            pair: vec![[0; crate::RETURNS]; returns],
        };
        r.order.extend(0..all);
        r.level_ends.push(tracks);
        r
    }

    fn returns(&self) -> usize {
        self.outputs.len() - self.tracks
    }

    /// The tracks are renumbered ([`crate::Command::Relane`]): each track's routes move with
    /// it, and every route naming a renumbered lane names its new one. The order, the counts
    /// and the compensation are made again ([`Routing::dirty`]); a renumbering makes no loop.
    pub fn relane(&mut self, r: &crate::relane::Relane) {
        let t = self.tracks;
        if r.len() > t {
            return;
        }
        r.apply(&mut self.outputs[..t]);
        r.apply(&mut self.keys[..t]);
        r.apply(&mut self.key_tap[..t]);
        r.apply(&mut self.from[..t]);
        r.apply(&mut self.from_out[..t]);
        r.apply(&mut self.midi_from[..t]);
        r.apply(&mut self.midi_to[..t]);
        r.apply(&mut self.side[..t]);
        r.apply(&mut self.own[..t]);
        r.apply(&mut self.early[..t]);
        r.apply(&mut self.midi_out[..t]);
        let lane = |l: usize| r.lane(l);
        for v in 0..self.outputs.len() {
            self.outputs[v] = self.outputs[v].map(lane);
            for k in self.keys[v].iter_mut() {
                *k = k.map(lane);
            }
            if let Some((Source::Lane(s), _)) = &mut self.from[v] {
                *s = lane(*s);
            }
            self.midi_from[v] = self.midi_from[v].map(lane);
            self.midi_to[v] = self.midi_to[v].map(lane);
        }
        self.listeners.fill(0);
        for v in 0..self.outputs.len() {
            self.count_sources(v, true);
        }
        self.dirty = true;
    }

    /// The track a track's Audio From hears in the same block (a track or group, which runs
    /// first), if that is what it hears.
    fn early_from(&self, t: usize) -> Option<usize> {
        match self.from[t] {
            Some((Source::Lane(s), _)) if s < self.tracks => Some(s),
            _ => None,
        }
    }

    /// Changes what track `t` listens to (its sidechain keys, MIDI From or Audio From) through
    /// `change`, keeping the count of each lane's listeners that [`Routing::reaches`] uses.
    pub fn hearing(&mut self, t: usize, change: impl FnOnce(&mut Self)) {
        self.count_sources(t, false);
        change(self);
        self.count_sources(t, true);
    }

    fn count_sources(&mut self, t: usize, add: bool) {
        let early = self.early_from(t);
        let sources = self.keys[t].into_iter().chain([self.midi_from[t], early]);
        for v in sources.flatten() {
            if let Some(h) = self.listeners.get_mut(v) {
                *h = if add { *h + 1 } else { *h - 1 };
            }
        }
    }

    /// Whether `to` hears `from` (at any depth): following what `from` feeds (its group, its
    /// MIDI To) and the tracks that listen to it (sidechains, Audio and MIDI From). A new edge
    /// `a -> b` makes a loop exactly when `reaches(b, a)`. Visits only what lies downstream of
    /// `from`; never allocates.
    pub fn reaches(&mut self, from: usize, to: usize) -> bool {
        let n = self.outputs.len();
        if from >= n || to >= n {
            return false;
        }
        self.seen[..n].fill(false);
        self.stack.clear();
        self.stack.push(from);
        self.seen[from] = true;
        while let Some(v) = self.stack.pop() {
            if v == to {
                return true;
            }
            for g in [self.outputs[v], self.midi_to[v]].into_iter().flatten() {
                if g < n && !self.seen[g] {
                    self.seen[g] = true;
                    self.stack.push(g);
                }
            }
            if self.listeners[v] == 0 {
                continue;
            }
            for t in 0..n {
                let hears = self.keys[t].contains(&Some(v))
                    || self.midi_from[t] == Some(v)
                    || self.early_from(t) == Some(v);
                if !self.seen[t] && hears {
                    self.seen[t] = true;
                    self.stack.push(t);
                }
            }
        }
        false
    }

    /// How many tracks would hear `d`'s MIDI with `midi_from` and `midi_to` as they are.
    pub fn midi_sources(&self, d: usize) -> usize {
        let n = self.outputs.len();
        self.midi_from[d].is_some() as usize
            + (0..n).filter(|&t| self.midi_to[t] == Some(d)).count()
    }

    /// Plug-in delay compensation, after a change to the order, to a track's own latency
    /// (`own`) or to which returns feed which (`rsend`): how many frames each track must hold
    /// its sound back (`comp`) so that everything meeting at a group or at the master lines up,
    /// and how late the master hears the song (`latency`). A group hears its tracks as late as
    /// the latest of them, then adds its own. Sends leave a track after its devices, before its
    /// compensation, and wait (`sdelay`) to reach the returns together; a return hears earlier
    /// returns' sends as late as the latest of them (the tracks' sends wait for that at its
    /// input, `in_delay`, and earlier returns' sends in `pair`), then adds its own, and the
    /// master waits for the latest return too. A sidechain key waits (`kdelay`) until the track
    /// it keys hears its own input. Linear in the tracks; never allocates.
    pub fn compensate(&mut self) {
        let t = self.tracks;
        self.arrive.fill(0);
        let mut master = 0;
        // The order runs every track before the group it feeds.
        for &v in &self.order[..t] {
            let out = self.arrive[v] + (self.own[v] + self.early[v]);
            match self.outputs[v] {
                Some(g) => self.arrive[g] = self.arrive[g].max(out),
                None => master = master.max(out),
            }
        }
        let sends = (0..t)
            .map(|v| self.arrive[v] + (self.own[v] + self.early[v]))
            .max()
            .unwrap_or(0);
        for r in 0..self.returns() {
            let mut at = sends;
            for q in 0..r {
                if self.rsend[q][r] {
                    at = at.max(self.arrive[t + q] + (self.own[t + q] + self.early[t + q]));
                }
            }
            self.arrive[t + r] = at;
            self.in_delay[r] = at - sends;
            master = master.max(at + (self.own[t + r] + self.early[t + r]));
        }
        for &v in &self.order[..t] {
            let out = self.arrive[v] + (self.own[v] + self.early[v]);
            let meet = self.outputs[v].map_or(master, |g| self.arrive[g]);
            self.comp[v] = meet - out;
            self.sdelay[v] = sends - out;
            for d in 0..SIDECHAINS {
                let mut late = 0;
                for j in 0..KEY_SOURCES {
                    let k = d * KEY_SOURCES + j;
                    if let Some(s) = self.keys[v][k] {
                        let heard = self.lateness(s, self.key_tap[v][k]);
                        late = late.max(self.arrive[v].saturating_sub(heard));
                    }
                }
                self.kdelay[v][d] = late;
            }
        }
        for r in 0..self.returns() {
            let out = self.arrive[t + r] + (self.own[t + r] + self.early[t + r]);
            self.comp[t + r] = master - out;
            for q in 0..crate::RETURNS {
                self.pair[r][q] = if q > r && q < self.returns() && self.rsend[r][q] {
                    self.arrive[t + q] - out
                } else {
                    0
                };
            }
        }
        self.latency = master;
    }

    /// How late (frames, for the plug-ins' delays) track `s`'s sound is at a tap, against the
    /// timeline: what reaches it, plus its own plug-ins after its devices.
    pub fn lateness(&self, s: usize, tap: Tap) -> u32 {
        let own = if tap == Tap::PreFx { 0 } else { self.own[s] };
        self.arrive[s] + own
    }

    /// Recomputes the order after a change to the routes; false (and nothing changed but
    /// those) if the change made a loop.
    pub fn reorder(&mut self) -> bool {
        let t = self.tracks;
        for v in 0..t {
            self.feeds[v] = [self.outputs[v], self.midi_to[v]];
            let mut h = [None; HEARS];
            h[..KEYS].copy_from_slice(&self.keys[v]);
            h[KEYS] = self.early_from(v);
            h[KEYS + 1] = self.midi_from[v];
            self.hears[v] = h;
        }
        if !order(
            &self.feeds[..t],
            &self.hears[..t],
            &mut self.graph,
            &mut self.scratch,
        ) {
            return false;
        }
        levels(
            &self.scratch,
            &self.feeds[..t],
            &self.hears[..t],
            &mut self.level,
            &mut self.level_ends,
        );
        // The returns come after every track, in their own order (each feeds only later ones).
        self.scratch.extend(t..self.outputs.len());
        std::mem::swap(&mut self.order, &mut self.scratch);
        self.children.fill(0);
        self.heard.fill([0; TAPS]);
        self.midi_heard.fill(0);
        self.plug_heard.fill(0);
        self.late_heard.fill([false; TAPS]);
        self.midi_ins.fill([None; MIDI_INS]);
        let returns = self.returns();
        for v in 0..self.outputs.len() {
            if let Some(g) = self.outputs[v] {
                self.children[g] += 1;
            }
            for (k, src) in self.keys[v].iter().enumerate() {
                if let Some(s) = *src {
                    self.heard[s][self.key_tap[v][k].index()] += 1;
                }
            }
            match self.from[v] {
                Some((Source::Lane(s), _)) if s < t && self.from_out[v].is_some() => {
                    self.plug_heard[s] += 1
                }
                Some((Source::Lane(s), tap)) if s < t => self.heard[s][tap.index()] += 1,
                Some((Source::Lane(s), tap)) if s - t < returns => {
                    self.late_heard[s - t][tap.index()] = true
                }
                Some((Source::Master, _)) => {
                    self.late_heard[returns][Tap::PostMixer.index()] = true
                }
                _ => {}
            }
            let mut add = |d: usize, s: usize, heard: &mut Vec<u32>| {
                if let Some(slot) = self.midi_ins[d].iter_mut().find(|x| x.is_none()) {
                    *slot = Some(s);
                    heard[s] += 1;
                }
            };
            if let Some(s) = self.midi_from[v] {
                add(v, s, &mut self.midi_heard);
            }
            if let Some(d) = self.midi_to[v] {
                add(d, v, &mut self.midi_heard);
            }
        }
        true
    }

    /// Recomputes who may sound from each track's solo switch: the same answer as
    /// [`solo_reaches`] for every track, in time linear in tracks times group depth. Returns
    /// play on while tracks are soloed (solo in place); soloing returns silences the other
    /// returns and every track's own sound, but the tracks still feed the returns.
    pub fn update_solo(&mut self, solo: impl Fn(usize) -> bool) {
        let n = self.tracks;
        for (t, s) in self.soloed.iter_mut().enumerate() {
            *s = solo(t);
        }
        let any_track = self.soloed[..n].iter().any(|&s| s);
        let any_return = self.soloed[n..].iter().any(|&s| s);
        if !any_track && !any_return {
            self.solo_ok.fill(true);
            self.send_ok.fill(true);
            return;
        }
        self.solo_ok.fill(false);
        for t in 0..n {
            if !any_track {
                break;
            }
            // Itself or one of its groups soloed (bounded, in case of a loop).
            let mut at = Some(t);
            for _ in 0..=n {
                match at {
                    Some(x) if self.soloed[x] => {
                        self.solo_ok[t] = true;
                        break;
                    }
                    Some(x) => at = self.outputs[x],
                    None => break,
                }
            }
            // A soloed track carries every group above it.
            if self.soloed[t] {
                let mut at = self.outputs[t];
                for _ in 0..=n {
                    match at {
                        Some(x) => {
                            self.solo_ok[x] = true;
                            at = self.outputs[x];
                        }
                        None => break,
                    }
                }
            }
        }
        for t in 0..n {
            self.send_ok[t] = !any_track || self.solo_ok[t];
        }
        for r in n..self.outputs.len() {
            self.solo_ok[r] = !any_return || self.soloed[r];
            self.send_ok[r] = true;
        }
    }

    fn at(&self, t: usize, c: usize) -> usize {
        (t * 2 + c) * self.max_block
    }

    /// Clears what the last block wrote: the buses, taps and MIDI count as unwritten.
    pub fn begin_block(&mut self) {
        self.fed.fill(false);
        for t in &mut self.tapped {
            t.fill(false);
        }
        self.midi_made.fill(false);
        self.plug_ok.fill(false);
    }

    /// Whether track t's tap is listened to this block: by a track, or (a return's) by a
    /// track in the next block.
    pub fn wants(&self, t: usize, tap: Tap) -> bool {
        self.heard[t][tap.index()] > 0
            || t.checked_sub(self.tracks)
                .is_some_and(|r| self.late_heard[r][tap.index()])
    }

    /// Whether anything listens to track t before its fader (it then runs while muted).
    pub fn heard_before_fader(&self, t: usize) -> bool {
        self.heard[t][Tap::PreFx.index()] + self.heard[t][Tap::PostFx.index()] + self.plug_heard[t]
            > 0
    }

    /// The plug-in output track `t` hears through its Audio From (W1), if that is what it hears.
    fn plug_from(&self, t: usize) -> Option<(usize, usize)> {
        let k = self.from_out.get(t).copied().flatten()?;
        match self.from[t] {
            Some((Source::Lane(s), _)) if s < self.tracks && t < self.tracks => {
                Some((s, k as usize))
            }
            _ => None,
        }
    }

    /// Track t's tap, both channels, n frames; silence if it wasn't written this block.
    pub fn tap(&self, t: usize, n: usize, tap: Tap) -> (&[f32], &[f32]) {
        let k = tap.index();
        if !self.tapped[k][t] {
            return (&self.zeros[..n], &self.zeros[..n]);
        }
        let a = self.at(t, 0);
        let m = self.max_block;
        (&self.taps[k][a..a + n], &self.taps[k][a + m..a + m + n])
    }

    /// Where a late source's tap (return `src`, or the master at `src == returns`) is kept.
    fn late_slot(&self, src: usize, tap: Tap) -> usize {
        src * TAPS + tap.index()
    }

    /// Keeps a return's (or, at `src == returns`, the master's) tap for the next block, if a
    /// track listens to it there.
    pub fn keep_late(&mut self, src: usize, tap: Tap, l: &[f32], r: &[f32]) {
        if !self.late_heard[src][tap.index()] {
            return;
        }
        let k = self.late_slot(src, tap);
        let m = self.max_block;
        let n = l.len().min(m);
        let a = k * 2 * m;
        self.late[a..a + n].copy_from_slice(&l[..n]);
        self.late[a + m..a + m + n].copy_from_slice(&r[..n]);
        self.late[a + n..a + m].fill(0.0);
        self.late[a + m + n..a + 2 * m].fill(0.0);
        self.late_ok[k] = true;
    }

    /// Marks every return's kept taps as not written: called once all the tracks have heard
    /// them, before the returns run again.
    pub fn forget_late_returns(&mut self) {
        let r = self.returns();
        self.late_ok[..r * TAPS].fill(false);
    }

    /// A late source's tap as the last block left it, n frames (silence if it wasn't written).
    pub fn late(&self, src: usize, tap: Tap, n: usize) -> (&[f32], &[f32]) {
        let k = self.late_slot(src, tap);
        if !self.late_ok[k] {
            return (&self.zeros[..n], &self.zeros[..n]);
        }
        let m = self.max_block;
        let a = k * 2 * m;
        (&self.late[a..a + n], &self.late[a + m..a + m + n])
    }

    /// What track t hears from its Audio From this block, n frames, with whether it is from
    /// the last block (a return or the master), or `None` if it has none.
    pub fn source(&self, t: usize, n: usize) -> Option<(Stereo<'_>, bool)> {
        let (src, tap) = self.from[t]?;
        if self.plug_from(t).is_some() {
            if !self.plug_ok[t] {
                return Some(((&self.zeros[..n], &self.zeros[..n]), false));
            }
            let a = self.at(t, 0);
            let m = self.max_block;
            return Some((
                (&self.plug_out[a..a + n], &self.plug_out[a + m..a + m + n]),
                false,
            ));
        }
        Some(match src {
            Source::Lane(s) if s < self.tracks => (self.tap(s, n, tap), false),
            Source::Lane(s) => (self.late(s - self.tracks, tap, n), true),
            Source::Master => (self.late(self.returns(), Tap::PostMixer, n), true),
        })
    }

    /// How late track t's Audio From is against the timeline (frames), for a recording of it.
    pub fn source_lateness(&self, t: usize) -> u32 {
        match self.from[t] {
            Some((Source::Lane(s), tap)) => self.lateness(s, tap),
            Some((Source::Master, _)) => self.latency,
            None => 0,
        }
    }

    /// The crossfader's gain on track t.
    pub fn crossfade(&self, t: usize) -> f32 {
        crossfade_gain(self.side[t], self.crossfader)
    }

    /// Track t's bus, both channels, n frames.
    pub fn bus_mut(&mut self, t: usize, n: usize) -> (&mut [f32], &mut [f32]) {
        let a = self.at(t, 0);
        let (l, r) = self.bus[a..a + 2 * self.max_block].split_at_mut(self.max_block);
        (&mut l[..n], &mut r[..n])
    }

    /// Track g's bus to add to, n frames: silence first if nothing went in yet this block.
    pub fn feed(&mut self, g: usize, n: usize) -> (&mut [f32], &mut [f32]) {
        let first = !self.fed[g];
        self.fed[g] = true;
        let (l, r) = self.bus_mut(g, n);
        if first {
            l.fill(0.0);
            r.fill(0.0);
        }
        (l, r)
    }
}

/// The routing as the tracks of one level see it while they run side by side
/// ([`crate::Engine`]'s worker pool): everything that only changes between blocks is read
/// through [`Routing`] itself (this derefs to it), and the parts tracks write while they run
/// (their taps, their MIDI for other tracks, their bus as they read it; a return's late taps)
/// are reached through raw pointers, each track only its own. Made from `&mut Routing`, so
/// nothing else touches the routing while it lives.
///
/// The methods here shadow [`Routing`]'s of the same names, so a track's code reads the same
/// either way.
pub(crate) struct RtView<'a> {
    r: &'a Routing,
    taps: [*mut f32; TAPS],
    tapped: [*mut bool; TAPS],
    late: *mut f32,
    late_ok: *mut bool,
    midi_out: *mut Vec<crate::NoteEvent>,
    midi_made: *mut bool,
    bus: *mut f32,
    plug_out: *mut f32,
    plug_ok: *mut bool,
}

// SAFETY: the tracks of one level write only their own slots through the pointers (their own
// tap, bus and MIDI rows; returns, which write the late taps, never run side by side), and
// read only the slots of the tracks they hear, which ran at an earlier level and are not
// written again this block. `Routing` itself is only read.
unsafe impl Sync for RtView<'_> {}

impl std::ops::Deref for RtView<'_> {
    type Target = Routing;
    fn deref(&self) -> &Routing {
        self.r
    }
}

impl<'a> RtView<'a> {
    pub fn new(r: &'a mut Routing) -> Self {
        let taps = [
            r.taps[0].as_mut_ptr(),
            r.taps[1].as_mut_ptr(),
            r.taps[2].as_mut_ptr(),
        ];
        let tapped = [
            r.tapped[0].as_mut_ptr(),
            r.tapped[1].as_mut_ptr(),
            r.tapped[2].as_mut_ptr(),
        ];
        let late = r.late.as_mut_ptr();
        let late_ok = r.late_ok.as_mut_ptr();
        let midi_out = r.midi_out.as_mut_ptr();
        let midi_made = r.midi_made.as_mut_ptr();
        let bus = r.bus.as_mut_ptr();
        let plug_out = r.plug_out.as_mut_ptr();
        let plug_ok = r.plug_ok.as_mut_ptr();
        RtView {
            r,
            taps,
            tapped,
            late,
            late_ok,
            midi_out,
            midi_made,
            bus,
            plug_out,
            plug_ok,
        }
    }

    /// Hands track `s`'s instrument plug-in's extra outputs (W1) to the tracks whose Audio From
    /// hears them, `n` frames: each listening track's row, written by its one source.
    pub fn give_outs(&self, s: usize, p: &dyn crate::Plugin, n: usize) {
        if self.r.plug_heard.get(s).copied().unwrap_or(0) == 0 {
            return;
        }
        let m = self.r.max_block;
        for t in 0..self.r.tracks {
            let Some((src, k)) = self.r.plug_from(t) else {
                continue;
            };
            if src != s || k >= p.extra_outs().min(crate::PLUGIN_OUTS) {
                continue;
            }
            let Some((l, r)) = p.extra_out(k, n) else {
                continue;
            };
            let n = n.min(m).min(l.len()).min(r.len());
            // SAFETY: in bounds (t < tracks, n <= max_block); track t's row is written only by
            // its Audio From's source (this track), and read by t, which runs at a later level.
            unsafe {
                let a = self.plug_out.add(self.r.at(t, 0));
                std::slice::from_raw_parts_mut(a, n).copy_from_slice(&l[..n]);
                std::slice::from_raw_parts_mut(a.add(m), n).copy_from_slice(&r[..n]);
                *self.plug_ok.add(t) = true;
            }
        }
    }

    /// What track t hears of a plug-in's extra output through its Audio From, if that is it.
    fn plug_source(&self, t: usize, n: usize) -> Option<Stereo<'_>> {
        self.r.plug_from(t)?;
        let m = self.r.max_block;
        assert!(n <= m);
        // SAFETY: in bounds; written by t's source, which ran at an earlier level.
        unsafe {
            if !*self.plug_ok.add(t) {
                return Some((&self.r.zeros[..n], &self.r.zeros[..n]));
            }
            let a = self.plug_out.add(self.r.at(t, 0));
            Some((
                std::slice::from_raw_parts(a, n),
                std::slice::from_raw_parts(a.add(m), n),
            ))
        }
    }

    /// Track t's tap (see [`Routing::tap`]).
    pub fn tap(&self, t: usize, n: usize, tap: Tap) -> (&[f32], &[f32]) {
        let k = tap.index();
        let m = self.r.max_block;
        let all = self.r.outputs.len();
        assert!(t < all && n <= m);
        // SAFETY: in bounds (t < all, n <= max_block); see the type's note on who writes.
        unsafe {
            if !*self.tapped[k].add(t) {
                return (&self.r.zeros[..n], &self.r.zeros[..n]);
            }
            let a = self.taps[k].add(self.r.at(t, 0));
            (
                std::slice::from_raw_parts(a, n),
                std::slice::from_raw_parts(a.add(m), n),
            )
        }
    }

    /// Writes track t's tap from l and r.
    pub fn set_tap(&self, t: usize, l: &[f32], r: &[f32], tap: Tap) {
        let (tl, tr) = self.tap_mut(t, l.len(), tap);
        tl.copy_from_slice(l);
        tr.copy_from_slice(r);
    }

    /// Track t's tap to write; only track t's own code calls it.
    #[allow(clippy::mut_from_ref)]
    pub fn tap_mut(&self, t: usize, n: usize, tap: Tap) -> (&mut [f32], &mut [f32]) {
        let k = tap.index();
        let m = self.r.max_block;
        assert!(t < self.r.outputs.len() && n <= m);
        // SAFETY: in bounds; track t's rows are written by track t alone.
        unsafe {
            *self.tapped[k].add(t) = true;
            let a = self.taps[k].add(self.r.at(t, 0));
            (
                std::slice::from_raw_parts_mut(a, n),
                std::slice::from_raw_parts_mut(a.add(m), n),
            )
        }
    }

    /// Track t's bus, as it reads what its children sent (see [`Routing::bus_mut`]).
    #[allow(clippy::mut_from_ref)]
    pub fn bus_mut(&self, t: usize, n: usize) -> (&mut [f32], &mut [f32]) {
        let m = self.r.max_block;
        assert!(t < self.r.outputs.len() && n <= m);
        // SAFETY: in bounds; a bus is fed only after its track's level ran.
        unsafe {
            let a = self.bus.add(self.r.at(t, 0));
            (
                std::slice::from_raw_parts_mut(a, n),
                std::slice::from_raw_parts_mut(a.add(m), n),
            )
        }
    }

    /// A late source's tap (see [`Routing::late`]).
    pub fn late(&self, src: usize, tap: Tap, n: usize) -> (&[f32], &[f32]) {
        let k = self.r.late_slot(src, tap);
        let m = self.r.max_block;
        assert!(k < self.r.late_ok.len() && n <= m);
        // SAFETY: in bounds; late taps are written only by returns, which run one at a time.
        unsafe {
            if !*self.late_ok.add(k) {
                return (&self.r.zeros[..n], &self.r.zeros[..n]);
            }
            let a = self.late.add(k * 2 * m);
            (
                std::slice::from_raw_parts(a, n),
                std::slice::from_raw_parts(a.add(m), n),
            )
        }
    }

    /// Keeps return t's tap for the next block.
    pub fn keep_late_tap(&self, t: usize, n: usize, tap: Tap) {
        let Some(r) = t.checked_sub(self.r.tracks) else {
            return;
        };
        let k = tap.index();
        if !self.r.late_heard[r][k] {
            return;
        }
        let m = self.r.max_block;
        let n = n.min(m);
        let slot = self.r.late_slot(r, tap);
        // SAFETY: in bounds (the late rows are sized for every return's taps); returns run
        // one at a time, and only they write these rows.
        unsafe {
            if !*self.tapped[k].add(t) {
                return;
            }
            let src = self.taps[k].add(self.r.at(t, 0));
            let dst = self.late.add(slot * 2 * m);
            for c in 0..2 {
                std::ptr::copy_nonoverlapping(src.add(c * m), dst.add(c * m), n);
                std::slice::from_raw_parts_mut(dst.add(c * m + n), m - n).fill(0.0);
            }
            *self.late_ok.add(slot) = true;
        }
    }

    /// What track t hears from its Audio From (see [`Routing::source`]).
    pub fn source(&self, t: usize, n: usize) -> Option<(Stereo<'_>, bool)> {
        let (src, tap) = self.r.from[t]?;
        if let Some(x) = self.plug_source(t, n) {
            return Some((x, false));
        }
        Some(match src {
            Source::Lane(s) if s < self.r.tracks => (self.tap(s, n, tap), false),
            Source::Lane(s) => (self.late(s - self.r.tracks, tap, n), true),
            Source::Master => (self.late(self.r.returns(), Tap::PostMixer, n), true),
        })
    }

    /// Hands track t's MIDI to the tracks that hear it.
    pub fn give_midi(&self, t: usize, events: &[crate::NoteEvent]) {
        if self.r.midi_heard[t] == 0 {
            return;
        }
        assert!(t < self.r.outputs.len());
        // SAFETY: track t's row, written by track t alone; within its capacity.
        unsafe {
            let out = &mut *self.midi_out.add(t);
            out.clear();
            let room = out.capacity();
            out.extend_from_slice(&events[..events.len().min(room)]);
            *self.midi_made.add(t) = true;
        }
    }

    /// The MIDI track t hears from other tracks.
    pub fn take_midi(&self, t: usize, listening: bool, events: &mut Vec<crate::NoteEvent>) {
        for &s in self.r.midi_ins[t].iter().flatten() {
            assert!(s < self.r.outputs.len());
            // SAFETY: the rows of tracks t hears, made at an earlier level.
            let (made, out) = unsafe { (*self.midi_made.add(s), &*self.midi_out.add(s)) };
            if !made {
                continue;
            }
            for e in out {
                if events.len() == events.capacity() {
                    return;
                }
                if listening || (e.is_note() && !e.on) {
                    events.push(*e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sidechain keys per track (the compressor's first source and the gate's).
    type Two = [Option<usize>; 2];

    fn keys_of(k: Two) -> Keys {
        let mut out = [None; KEYS];
        out[0] = k[0];
        out[KEY_SOURCES] = k[1];
        out
    }

    fn ordered(outputs: &[Option<usize>], keys: &[Two]) -> Option<Vec<usize>> {
        let feeds: Vec<Feeds> = outputs.iter().map(|&o| [o, None]).collect();
        let hears: Vec<Hears> = keys
            .iter()
            .map(|k| {
                let mut h = [None; HEARS];
                h[..KEYS].copy_from_slice(&keys_of(*k));
                h
            })
            .collect();
        let mut s = OrderScratch::new(outputs.len());
        let mut out = Vec::with_capacity(outputs.len());
        order(&feeds, &hears, &mut s, &mut out).then_some(out)
    }

    #[test]
    fn every_track_runs_after_what_it_hears() {
        // 3 → group 0 → group 1; track 2 keys track 3.
        let outputs = [Some(1), None, None, Some(0)];
        let keys = [[None; 2], [None; 2], [None; 2], [Some(2), None]];
        let o = ordered(&outputs, &keys).unwrap();
        let at = |t: usize| o.iter().position(|&x| x == t).unwrap();
        assert!(at(3) < at(0) && at(0) < at(1));
        assert!(at(2) < at(3));
        assert_eq!(o.len(), 4);
    }

    #[test]
    fn loops_have_no_order() {
        assert!(ordered(&[Some(1), Some(0)], &[[None; 2]; 2]).is_none());
        assert!(ordered(&[Some(0)], &[[None; 2]]).is_none());
        // 1 feeds group 0, and 0 keys 1: 1 would have to run both before and after 0.
        assert!(ordered(&[None, Some(0)], &[[None; 2], [Some(0), None]]).is_none());
        assert!(ordered(&[Some(5)], &[[None; 2]]).is_none());
    }

    #[test]
    fn solo_reaches_up_and_down_the_groups() {
        // 2 → 1 → 0, and 3 alone.
        let outputs = [None, Some(0), Some(1), None];
        let solo_child = [false, false, true, false];
        assert!(solo_reaches(2, &outputs, &solo_child));
        assert!(solo_reaches(1, &outputs, &solo_child) && solo_reaches(0, &outputs, &solo_child));
        assert!(!solo_reaches(3, &outputs, &solo_child));
        let solo_group = [false, true, false, false];
        assert!(
            solo_reaches(2, &outputs, &solo_group),
            "a soloed group brings its tracks"
        );
        assert!(
            solo_reaches(0, &outputs, &solo_group),
            "and its own group carries it"
        );
        assert!(!solo_reaches(3, &outputs, &solo_group));
    }

    /// A small deterministic generator, so the tests need no crate.
    fn rng(seed: &mut u64) -> usize {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 33) as usize
    }

    /// The search `reaches` made before M17's referee pass: every track scanned for each
    /// lane visited, whether anything listens to it or not.
    fn reaches_by_scanning(r: &Routing, from: usize, to: usize) -> bool {
        let n = r.outputs.len();
        let mut seen = vec![false; n];
        let mut stack = vec![from];
        seen[from] = true;
        while let Some(v) = stack.pop() {
            if v == to {
                return true;
            }
            for g in [r.outputs[v], r.midi_to[v]].into_iter().flatten() {
                if g < n && !seen[g] {
                    seen[g] = true;
                    stack.push(g);
                }
            }
            for t in 0..n {
                let hears = r.keys[t].contains(&Some(v))
                    || r.midi_from[t] == Some(v)
                    || r.early_from(t) == Some(v);
                if !seen[t] && hears {
                    seen[t] = true;
                    stack.push(t);
                }
            }
        }
        false
    }

    #[test]
    fn reaching_with_listener_counts_agrees_with_scanning_every_track() {
        let mut seed = 17u64;
        for round in 0..100 {
            let (tracks, returns) = (1 + round % 12, round % 4);
            let mut r = Routing::new(tracks, returns, 16);
            let n = tracks + returns;
            let pick = |seed: &mut u64, odds: usize| {
                rng(seed).is_multiple_of(odds).then(|| rng(seed) % (n + 2))
            };
            for step in 0..60 {
                // Change one route, as the commands do (listening through `hearing`).
                let t = rng(&mut seed) % n;
                match rng(&mut seed) % 5 {
                    0 => r.outputs[t] = pick(&mut seed, 2),
                    1 => r.midi_to[t] = pick(&mut seed, 2),
                    2 => {
                        let v = pick(&mut seed, 2);
                        r.hearing(t, |r| r.midi_from[t] = v);
                    }
                    3 => {
                        let (k, v) = (rng(&mut seed) % KEYS, pick(&mut seed, 2));
                        r.hearing(t, |r| r.keys[t][k] = v);
                    }
                    _ => {
                        let v = match rng(&mut seed) % 3 {
                            0 => Some((Source::Lane(rng(&mut seed) % (n + 2)), Tap::PostFx)),
                            1 => Some((Source::Master, Tap::PreFx)),
                            _ => None,
                        };
                        r.hearing(t, |r| r.from[t] = v);
                    }
                }
                for v in 0..n {
                    let count = (0..n)
                        .map(|t| {
                            let early = r.early_from(t);
                            r.keys[t]
                                .iter()
                                .chain([&r.midi_from[t], &early])
                                .filter(|&&s| s == Some(v))
                                .count()
                        })
                        .sum::<usize>();
                    assert_eq!(r.listeners[v] as usize, count, "round {round} step {step}");
                }
                for a in 0..n {
                    for b in 0..n {
                        assert_eq!(
                            r.reaches(a, b),
                            reaches_by_scanning(&r, a, b),
                            "round {round} step {step}: {a} -> {b}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn each_level_is_one_stretch_of_the_order_and_none_hears_its_own_level() {
        let mut seed = 11u64;
        for _ in 0..500 {
            let n = 1 + rng(&mut seed) % 40;
            let pick = |seed: &mut u64| rng(seed).is_multiple_of(3).then(|| rng(seed) % n);
            let mut r = Routing::new(n, 2, 4);
            for t in 0..n {
                r.outputs[t] = pick(&mut seed);
                r.keys[t] = keys_of([pick(&mut seed), pick(&mut seed)]);
                r.midi_from[t] = pick(&mut seed).filter(|_| rng(&mut seed).is_multiple_of(2));
            }
            if !r.reorder() {
                continue;
            }
            assert_eq!(*r.level_ends.last().unwrap(), n);
            let mut level = vec![0; n];
            let mut start = 0;
            for (l, &end) in r.level_ends.iter().enumerate() {
                assert!(end > start);
                for &t in &r.order[start..end] {
                    level[t] = l;
                }
                start = end;
            }
            // Everything a track depends on is at a lower level.
            for t in 0..n {
                if let Some(g) = r.outputs[t] {
                    assert!(level[t] < level[g]);
                }
                for &k in r.keys[t].iter().flatten().chain(r.midi_from[t].iter()) {
                    assert!(level[k] < level[t]);
                }
            }
            // And the levels are the longest paths: as few as can be.
            let deepest = (0..n).map(|t| level[t]).max().unwrap();
            assert_eq!(deepest + 1, r.level_ends.len());
        }
    }

    #[test]
    fn linear_order_and_solo_agree_with_the_definitions() {
        let mut seed = 7u64;
        for _ in 0..300 {
            let n = 1 + rng(&mut seed) % 12;
            let pick = |seed: &mut u64| rng(seed).is_multiple_of(3).then(|| rng(seed) % n);
            let outputs: Vec<_> = (0..n).map(|_| pick(&mut seed)).collect();
            let keys: Vec<Two> = (0..n).map(|_| [pick(&mut seed), pick(&mut seed)]).collect();
            if let Some(o) = ordered(&outputs, &keys) {
                let at = |t: usize| o.iter().position(|&x| x == t).unwrap();
                for t in 0..n {
                    if let Some(g) = outputs[t] {
                        assert!(at(t) < at(g));
                    }
                    for &k in keys[t].iter().flatten() {
                        assert!(at(k) < at(t));
                    }
                }
                let mut r = Routing::new(n, 0, 4);
                r.outputs.copy_from_slice(&outputs);
                for (t, k) in keys.iter().enumerate() {
                    r.keys[t] = keys_of(*k);
                }
                assert!(r.reorder());
                let solo: Vec<bool> = (0..n).map(|_| rng(&mut seed).is_multiple_of(4)).collect();
                r.update_solo(|t| solo[t]);
                let any = solo.iter().any(|&s| s);
                for (t, &ok) in r.solo_ok.iter().enumerate() {
                    assert_eq!(ok, !any || solo_reaches(t, &outputs, &solo));
                }
            } else {
                // A loop: some track must sit on a cycle of feeds or keys. Brute force:
                // repeatedly drop tracks with no remaining inputs; something must remain.
                let mut alive = vec![true; n];
                loop {
                    let mut dropped = false;
                    for t in 0..n {
                        let fed = (0..n).any(|c| alive[c] && outputs[c] == Some(t));
                        let keyed = keys[t].iter().flatten().any(|&k| k >= n || alive[k]);
                        if alive[t] && !fed && !keyed && outputs[t].is_none_or(|g| g < n) {
                            alive[t] = false;
                            dropped = true;
                        }
                    }
                    if !dropped {
                        break;
                    }
                }
                assert!(alive.iter().any(|&a| a));
            }
        }
    }

    #[test]
    fn compensation_lines_up_every_path_at_its_group_and_the_master() {
        // 0 and 1 feed group 4 (0 adds 100, the group 30); 2 adds 50 to the master; 3 is dry.
        let mut r = Routing::new(5, 0, 8);
        r.outputs[0] = Some(4);
        r.outputs[1] = Some(4);
        assert!(r.reorder());
        r.own[0] = 100;
        r.own[2] = 50;
        r.own[4] = 30;
        r.compensate();
        assert_eq!(r.latency, 130);
        assert_eq!(r.comp[..], [0, 100, 80, 130, 0]);
        // Through each path to the master: its own latencies plus its compensation, all equal.
        let path = |t: usize| {
            let mut sum = r.own[t] + r.comp[t];
            let mut at = t;
            while let Some(g) = r.outputs[at] {
                sum += r.own[g] + r.comp[g];
                at = g;
            }
            sum
        };
        assert!((0..4).all(|t| path(t) == 130));
        r.own = vec![0; 5];
        r.compensate();
        assert_eq!((r.latency, r.comp.iter().sum::<u32>()), (0, 0));
    }

    #[test]
    fn returns_meet_their_sends_and_the_master_meets_the_latest_return() {
        // Tracks 0 and 1, then returns A (2) and B (3). Track 0 adds 40 and goes into group 1,
        // which adds 10; A adds 100 and feeds B; B adds 5.
        let mut r = Routing::new(2, 2, 8);
        r.outputs[0] = Some(1);
        assert!(r.reorder());
        assert_eq!(&r.order[2..], [2, 3], "the returns run last, in order");
        r.own = vec![40, 10, 100, 5];
        r.rsend[0][1] = true;
        r.compensate();
        // Sends leave after each track's devices: 0 at 40, the group at 50; they meet at 50.
        assert_eq!(r.sdelay[..2], [10, 0]);
        // A hears them at 50 and leaves at 150; B waits for A: the tracks' sends 100 more.
        assert_eq!(r.in_delay, [0, 100]);
        assert_eq!(r.pair[0][1], 0);
        // The master meets B at 155: the group's sound waits 105, A's 5.
        assert_eq!(r.latency, 155);
        assert_eq!(r.comp, [0, 105, 5, 0]);
        // A sidechain on the group keyed by track 0 waits until the group hears its input.
        r.keys[1] = keys_of([Some(0), None]);
        r.compensate();
        assert_eq!(r.kdelay[1], [0; SIDECHAINS]);
        r.own[0] = 0;
        r.outputs[0] = None;
        r.keys[1] = [None; KEYS];
        r.keys[0] = keys_of([Some(1), None]);
        assert!(r.reorder());
        r.compensate();
        assert_eq!(
            r.kdelay[0], [0; SIDECHAINS],
            "a plain track hears its key as soon as it is made"
        );
    }
}
