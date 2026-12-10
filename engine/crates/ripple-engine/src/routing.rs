//! Where tracks send their sound (the master, or a group track) and which tracks key another
//! track's compressor or gate (sidechains), and the order that makes every track run after
//! everything it hears. Sized for every track up front; changing a route never allocates.

/// A track's sidechain inputs, by device: [compressor, gate].
pub type Keys = [Option<usize>; 2];

/// Puts in `out` an order of the `outputs.len()` tracks in which each track comes after every
/// track that feeds it (its group's children) and every track that keys it. False if there is
/// no such order (a loop), and `out` is then incomplete. `indeg` and `out` need room for every
/// track; nothing here allocates.
pub fn order(
    outputs: &[Option<usize>],
    keys: &[Keys],
    indeg: &mut [u32],
    out: &mut Vec<usize>,
) -> bool {
    let n = outputs.len();
    indeg[..n].fill(0);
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
        }
    }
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
        for t in 0..n {
            for &k in keys[t].iter().flatten() {
                if k == v {
                    indeg[t] -= 1;
                    if indeg[t] == 0 {
                        out.push(t);
                    }
                }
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

/// The engine's routing state and the buffers it needs, made once.
pub(crate) struct Routing {
    pub outputs: Vec<Option<usize>>,
    pub keys: Vec<Keys>,
    /// Tracks in the order they run.
    pub order: Vec<usize>,
    scratch: Vec<usize>,
    indeg: Vec<u32>,
    /// How many tracks feed each track (a group has some).
    pub children: Vec<u32>,
    /// How many tracks each track keys.
    pub keyed: Vec<u32>,
    /// Per track and channel, max_block frames: what its children add up to.
    pub bus: Vec<f32>,
    /// Per track and channel: its sound as it leaves (after its fader), for the tracks it keys.
    pub taps: Vec<f32>,
    /// This block: whether the track's bus got anything, and whether its tap was written.
    pub fed: Vec<bool>,
    pub tapped: Vec<bool>,
    /// Whether each track may sound under the current solos (recomputed when solos change).
    pub solo_ok: Vec<bool>,
    soloed: Vec<bool>,
    pub zeros: Vec<f32>,
    pub max_block: usize,
}

impl Routing {
    pub fn new(tracks: usize, max_block: usize) -> Self {
        let mut r = Routing {
            outputs: vec![None; tracks],
            keys: vec![[None; 2]; tracks],
            order: Vec::with_capacity(tracks),
            scratch: Vec::with_capacity(tracks),
            indeg: vec![0; tracks],
            children: vec![0; tracks],
            keyed: vec![0; tracks],
            bus: vec![0.0; tracks * 2 * max_block],
            taps: vec![0.0; tracks * 2 * max_block],
            fed: vec![false; tracks],
            tapped: vec![false; tracks],
            solo_ok: vec![true; tracks],
            soloed: vec![false; tracks],
            zeros: vec![0.0; max_block],
            max_block,
        };
        r.order.extend(0..tracks);
        r
    }

    /// Recomputes the order after a change to `outputs` or `keys`; false (and nothing changed
    /// but those) if the change made a loop.
    pub fn reorder(&mut self) -> bool {
        if !order(
            &self.outputs,
            &self.keys,
            &mut self.indeg,
            &mut self.scratch,
        ) {
            return false;
        }
        std::mem::swap(&mut self.order, &mut self.scratch);
        self.children.fill(0);
        self.keyed.fill(0);
        for t in 0..self.outputs.len() {
            if let Some(g) = self.outputs[t] {
                self.children[g] += 1;
            }
            for &k in self.keys[t].iter().flatten() {
                self.keyed[k] += 1;
            }
        }
        true
    }

    /// Recomputes who may sound from each track's solo switch.
    pub fn update_solo(&mut self, solo: impl Fn(usize) -> bool) {
        for (t, s) in self.soloed.iter_mut().enumerate() {
            *s = solo(t);
        }
        let any = self.soloed.iter().any(|&s| s);
        for t in 0..self.solo_ok.len() {
            self.solo_ok[t] = !any || solo_reaches(t, &self.outputs, &self.soloed);
        }
    }

    fn at(&self, t: usize, c: usize) -> usize {
        (t * 2 + c) * self.max_block
    }

    /// Track t's tap, both channels, n frames.
    pub fn tap(&self, t: usize, n: usize) -> (&[f32], &[f32]) {
        let a = self.at(t, 0);
        let m = self.max_block;
        (&self.taps[a..a + n], &self.taps[a + m..a + m + n])
    }

    pub fn tap_mut(&mut self, t: usize, n: usize) -> (&mut [f32], &mut [f32]) {
        let a = self.at(t, 0);
        let (l, r) = self.taps[a..a + 2 * self.max_block].split_at_mut(self.max_block);
        (&mut l[..n], &mut r[..n])
    }

    /// Track t's bus, both channels, n frames.
    pub fn bus_mut(&mut self, t: usize, n: usize) -> (&mut [f32], &mut [f32]) {
        let a = self.at(t, 0);
        let (l, r) = self.bus[a..a + 2 * self.max_block].split_at_mut(self.max_block);
        (&mut l[..n], &mut r[..n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordered(outputs: &[Option<usize>], keys: &[Keys]) -> Option<Vec<usize>> {
        let mut indeg = vec![0; outputs.len()];
        let mut out = Vec::with_capacity(outputs.len());
        order(outputs, keys, &mut indeg, &mut out).then_some(out)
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
}
