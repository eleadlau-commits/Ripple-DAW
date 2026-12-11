//! Where tracks send their sound (the master, or a group track) and which tracks key another
//! track's compressor or gate (sidechains), and the order that makes every track run after
//! everything it hears. Sized for every track up front; changing a route never allocates.

/// A track's sidechain inputs, by device: [compressor, gate].
pub type Keys = [Option<usize>; 2];

/// Room for [`order`]'s working state, sized for `tracks` up front.
pub struct OrderScratch {
    indeg: Vec<u32>,
    /// For each track, where its list of keyed tracks starts in `keyed` (CSR, one past the
    /// end at `tracks`).
    start: Vec<u32>,
    keyed: Vec<u32>,
}

impl OrderScratch {
    pub fn new(tracks: usize) -> Self {
        OrderScratch {
            indeg: vec![0; tracks],
            start: vec![0; tracks + 1],
            keyed: vec![0; tracks * 2],
        }
    }
}

/// Puts in `out` an order of the `outputs.len()` tracks in which each track comes after every
/// track that feeds it (its group's children) and every track that keys it. False if there is
/// no such order (a loop), and `out` is then incomplete. Linear in the number of tracks;
/// `s` and `out` need room for every track, so nothing here allocates.
pub fn order(
    outputs: &[Option<usize>],
    keys: &[Keys],
    s: &mut OrderScratch,
    out: &mut Vec<usize>,
) -> bool {
    let n = outputs.len();
    let (indeg, start, keyed) = (&mut s.indeg, &mut s.start, &mut s.keyed);
    indeg[..n].fill(0);
    start[..=n].fill(0);
    for t in 0..n {
        if let Some(g) = outputs[t] {
            if g >= n {
                return false;
            }
            indeg[g] += 1;
        }
        for &k in keys[t].iter().flatten() {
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
    for (t, ks) in keys.iter().enumerate().take(n) {
        for &k in ks.iter().flatten() {
            keyed[start[k] as usize] = t as u32;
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
        if let Some(g) = outputs[v] {
            indeg[g] -= 1;
            if indeg[g] == 0 {
                out.push(g);
            }
        }
        for &t in &keyed[start[v] as usize..start[v + 1] as usize] {
            let t = t as usize;
            indeg[t] -= 1;
            if indeg[t] == 0 {
                out.push(t);
            }
        }
    }
    out.len() == n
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
    /// Tracks in the order they run, then the returns.
    pub order: Vec<usize>,
    scratch: Vec<usize>,
    graph: OrderScratch,
    /// How many of them are tracks; the rest are returns.
    pub tracks: usize,
    /// How many tracks feed each track (a group has some).
    pub children: Vec<u32>,
    /// Per track and device: whether its sidechain listens before its source's fader (and
    /// mute), not after.
    pub pre: Vec<[bool; 2]>,
    /// How many sidechains listen to each track after its fader, and before it.
    pub keyed: Vec<u32>,
    pub keyed_pre: Vec<u32>,
    /// Per track and channel, max_block frames: what its children (or, for a return, its
    /// sends) add up to.
    pub bus: Vec<f32>,
    /// Per track and channel: its sound as it leaves (after its fader), for the tracks it keys.
    pub taps: Vec<f32>,
    /// The same, after its devices but before its fader and mute.
    pub taps_pre: Vec<f32>,
    /// This block: whether the track's bus got anything, and whether its tap was written.
    pub fed: Vec<bool>,
    pub tapped: Vec<bool>,
    pub tapped_pre: Vec<bool>,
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
    /// Plug-in delay compensation: the frames each track's own plug-ins add, how far each must
    /// hold its sound back, and how late the master hears the song (see `compensate`).
    pub own: Vec<u32>,
    pub comp: Vec<u32>,
    pub latency: u32,
    arrive: Vec<u32>,
    /// Per return: which later returns it sends to (an edge for compensation).
    pub rsend: Vec<[bool; crate::RETURNS]>,
    /// How long each track's sends wait so they all reach the returns together.
    pub sdelay: Vec<u32>,
    /// How long each track's sidechain keys wait so they line up with what it hears.
    pub kdelay: Vec<[u32; 2]>,
    /// Per return: how long the tracks' sends wait at its input (to meet earlier returns'
    /// sends), and how long its own send to each later return waits.
    pub in_delay: Vec<u32>,
    pub pair: Vec<[u32; crate::RETURNS]>,
}

impl Routing {
    pub fn new(tracks: usize, returns: usize, max_block: usize) -> Self {
        let all = tracks + returns;
        let mut r = Routing {
            outputs: vec![None; all],
            keys: vec![[None; 2]; all],
            order: Vec::with_capacity(all),
            scratch: Vec::with_capacity(all),
            graph: OrderScratch::new(all),
            tracks,
            children: vec![0; all],
            pre: vec![[false; 2]; all],
            keyed: vec![0; all],
            keyed_pre: vec![0; all],
            bus: vec![0.0; all * 2 * max_block],
            taps: vec![0.0; all * 2 * max_block],
            taps_pre: vec![0.0; all * 2 * max_block],
            fed: vec![false; all],
            tapped: vec![false; all],
            tapped_pre: vec![false; all],
            solo_ok: vec![true; all],
            send_ok: vec![true; all],
            soloed: vec![false; all],
            zeros: vec![0.0; max_block],
            max_block,
            dirty: false,
            stack: Vec::with_capacity(all),
            seen: vec![false; all],
            own: vec![0; all],
            comp: vec![0; all],
            latency: 0,
            arrive: vec![0; all],
            rsend: vec![[false; crate::RETURNS]; returns],
            sdelay: vec![0; all],
            kdelay: vec![[0; 2]; all],
            in_delay: vec![0; returns],
            pair: vec![[0; crate::RETURNS]; returns],
        };
        r.order.extend(0..all);
        r
    }

    fn returns(&self) -> usize {
        self.outputs.len() - self.tracks
    }

    /// Whether `to` hears `from` (at any depth): following what `from` feeds (its group) and
    /// what it keys. A new edge `a -> b` makes a loop exactly when `reaches(b, a)`. Visits only
    /// what lies downstream of `from`; never allocates.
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
            if let Some(g) = self.outputs[v] {
                if g < n && !self.seen[g] {
                    self.seen[g] = true;
                    self.stack.push(g);
                }
            }
            for t in 0..n {
                if !self.seen[t] && self.keys[t].contains(&Some(v)) {
                    self.seen[t] = true;
                    self.stack.push(t);
                }
            }
        }
        false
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
            let out = self.arrive[v] + self.own[v];
            match self.outputs[v] {
                Some(g) => self.arrive[g] = self.arrive[g].max(out),
                None => master = master.max(out),
            }
        }
        let sends = (0..t)
            .map(|v| self.arrive[v] + self.own[v])
            .max()
            .unwrap_or(0);
        for r in 0..self.returns() {
            let mut at = sends;
            for q in 0..r {
                if self.rsend[q][r] {
                    at = at.max(self.arrive[t + q] + self.own[t + q]);
                }
            }
            self.arrive[t + r] = at;
            self.in_delay[r] = at - sends;
            master = master.max(at + self.own[t + r]);
        }
        for &v in &self.order[..t] {
            let out = self.arrive[v] + self.own[v];
            let meet = self.outputs[v].map_or(master, |g| self.arrive[g]);
            self.comp[v] = meet - out;
            self.sdelay[v] = sends - out;
            for d in 0..2 {
                self.kdelay[v][d] = self.keys[v][d].map_or(0, |s| {
                    self.arrive[v].saturating_sub(self.arrive[s] + self.own[s])
                });
            }
        }
        for r in 0..self.returns() {
            let out = self.arrive[t + r] + self.own[t + r];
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

    /// Recomputes the order after a change to `outputs` or `keys`; false (and nothing changed
    /// but those) if the change made a loop.
    pub fn reorder(&mut self) -> bool {
        let t = self.tracks;
        if !order(
            &self.outputs[..t],
            &self.keys[..t],
            &mut self.graph,
            &mut self.scratch,
        ) {
            return false;
        }
        // The returns come after every track, in their own order (each feeds only later ones).
        self.scratch.extend(t..self.outputs.len());
        std::mem::swap(&mut self.order, &mut self.scratch);
        self.children.fill(0);
        self.keyed.fill(0);
        self.keyed_pre.fill(0);
        for t in 0..self.outputs.len() {
            if let Some(g) = self.outputs[t] {
                self.children[g] += 1;
            }
            for (d, k) in self.keys[t].iter().enumerate() {
                if let Some(k) = *k {
                    if self.pre[t][d] {
                        self.keyed_pre[k] += 1;
                    } else {
                        self.keyed[k] += 1;
                    }
                }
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

    /// Track t's tap (before its fader if `pre`), both channels, n frames; silence if it
    /// wasn't written this block.
    pub fn tap(&self, t: usize, n: usize, pre: bool) -> (&[f32], &[f32]) {
        let written = if pre {
            self.tapped_pre[t]
        } else {
            self.tapped[t]
        };
        if !written {
            return (&self.zeros[..n], &self.zeros[..n]);
        }
        let a = self.at(t, 0);
        let m = self.max_block;
        let taps = if pre { &self.taps_pre } else { &self.taps };
        (&taps[a..a + n], &taps[a + m..a + m + n])
    }

    /// Writes track t's tap from l and r.
    pub fn set_tap(&mut self, t: usize, l: &[f32], r: &[f32], pre: bool) {
        let a = self.at(t, 0);
        let m = self.max_block;
        let n = l.len();
        let taps = if pre {
            self.tapped_pre[t] = true;
            &mut self.taps_pre
        } else {
            self.tapped[t] = true;
            &mut self.taps
        };
        taps[a..a + n].copy_from_slice(l);
        taps[a + m..a + m + n].copy_from_slice(r);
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

    /// Track t's tap to write (before its fader if `pre`), n frames; counted as written.
    pub fn tap_mut(&mut self, t: usize, n: usize, pre: bool) -> (&mut [f32], &mut [f32]) {
        let a = self.at(t, 0);
        let m = self.max_block;
        let taps = if pre {
            self.tapped_pre[t] = true;
            &mut self.taps_pre
        } else {
            self.tapped[t] = true;
            &mut self.taps
        };
        let (l, r) = taps[a..a + 2 * m].split_at_mut(m);
        (&mut l[..n], &mut r[..n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordered(outputs: &[Option<usize>], keys: &[Keys]) -> Option<Vec<usize>> {
        let mut s = OrderScratch::new(outputs.len());
        let mut out = Vec::with_capacity(outputs.len());
        order(outputs, keys, &mut s, &mut out).then_some(out)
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

    #[test]
    fn linear_order_and_solo_agree_with_the_definitions() {
        let mut seed = 7u64;
        for _ in 0..300 {
            let n = 1 + rng(&mut seed) % 12;
            let pick = |seed: &mut u64| rng(seed).is_multiple_of(3).then(|| rng(seed) % n);
            let outputs: Vec<_> = (0..n).map(|_| pick(&mut seed)).collect();
            let keys: Vec<Keys> = (0..n).map(|_| [pick(&mut seed), pick(&mut seed)]).collect();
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
                r.keys.copy_from_slice(&keys);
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
        r.keys[1] = [Some(0), None];
        r.compensate();
        assert_eq!(r.kdelay[1], [0, 0]);
        r.own[0] = 0;
        r.outputs[0] = None;
        r.keys[1] = [None, None];
        r.keys[0] = [Some(1), None];
        assert!(r.reorder());
        r.compensate();
        assert_eq!(
            r.kdelay[0],
            [0, 0],
            "a plain track hears its key as soon as it is made"
        );
    }
}
