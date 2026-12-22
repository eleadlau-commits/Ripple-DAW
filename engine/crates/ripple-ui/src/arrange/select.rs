//! What is selected on the arrangement: clips (by id: a click, Shift or Ctrl one more or
//! fewer, a box dragged over empty space), tracks (a click picks one, Shift a run of them from the
//! last picked, Ctrl one more or one fewer) and a time range across some of them (a drag over
//! the lanes, Live's time selection). Lanes are the song's; when a command renumbers them
//! (ripple-song's `relanes` answer) the selection follows.

use std::collections::BTreeSet;

/// A range of time over a run of tracks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeSel {
    /// Seconds, `start < end` once dragged (equal while it is only a point).
    pub start: f64,
    pub end: f64,
    /// The first and last lane it covers (the shown lanes between them too).
    pub first: usize,
    pub last: usize,
}

impl TimeSel {
    pub fn len(&self) -> f64 {
        self.end - self.start
    }
    /// Whether it is a range (not a point).
    pub fn is_range(&self) -> bool {
        self.end > self.start
    }
    pub fn covers(&self, lane: usize) -> bool {
        (self.first..=self.last).contains(&lane)
    }
}

/// How a click picks tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Only this one.
    Only,
    /// From the last picked to this one (Shift).
    Run,
    /// This one in or out (Ctrl).
    Toggle,
}

/// The selection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    /// The selected tracks (the focused one among them).
    pub lanes: BTreeSet<usize>,
    /// Where a Shift run starts.
    pub anchor: usize,
    pub time: Option<TimeSel>,
    /// The selected clips (ids: audio items' and MIDI clips').
    pub clips: BTreeSet<String>,
}

impl Selection {
    /// Picks `lane` (shown lanes in order: `shown`) and answers the focused lane.
    pub fn pick(&mut self, lane: usize, how: Pick, shown: &[usize]) -> usize {
        match how {
            Pick::Only => {
                self.lanes.clear();
                self.lanes.insert(lane);
                self.anchor = lane;
            }
            Pick::Run => {
                let at = |l: usize| shown.iter().position(|x| *x == l);
                match (at(self.anchor), at(lane)) {
                    (Some(a), Some(b)) => {
                        self.lanes.clear();
                        let (a, b) = (a.min(b), a.max(b));
                        self.lanes.extend(&shown[a..=b]);
                    }
                    _ => {
                        self.lanes.clear();
                        self.lanes.insert(lane);
                        self.anchor = lane;
                    }
                }
            }
            Pick::Toggle => {
                if !self.lanes.remove(&lane) {
                    self.lanes.insert(lane);
                }
                self.anchor = lane;
                if self.lanes.is_empty() {
                    self.lanes.insert(lane);
                }
            }
        }
        lane
    }

    /// Lets go of the clips and the time selected (the tracks stay: one is always focused).
    pub fn clear(&mut self) {
        self.clips.clear();
        self.time = None;
    }

    /// Only this clip.
    pub fn only(&mut self, id: &str) {
        self.clips.clear();
        self.clips.insert(id.to_string());
    }

    /// This clip in or out (Shift or Ctrl).
    pub fn toggle(&mut self, id: &str) {
        if !self.clips.remove(id) {
            self.clips.insert(id.to_string());
        }
    }

    /// The selected lanes, or `focus` alone when none are (sorted).
    pub fn lanes_or(&self, focus: usize) -> Vec<usize> {
        if self.lanes.is_empty() {
            vec![focus]
        } else {
            self.lanes.iter().copied().collect()
        }
    }

    /// Lanes renumbered by a track command: `map[old]` is the new lane, or -1 (gone).
    pub fn relane(&mut self, map: &[f64]) {
        let to = |l: usize| -> Option<usize> {
            map.get(l)
                .copied()
                .filter(|n| *n >= 0.0)
                .map(|n| n as usize)
        };
        self.lanes = self.lanes.iter().filter_map(|l| to(*l)).collect();
        if let Some(a) = to(self.anchor) {
            self.anchor = a;
        }
        if let Some(t) = self.time {
            self.time = match (to(t.first), to(t.last)) {
                (Some(a), Some(b)) => Some(TimeSel {
                    first: a.min(b),
                    last: a.max(b),
                    ..t
                }),
                _ => None,
            };
        }
    }

    /// Lanes past the song's last (`n` tracks) let go (after an undo took tracks away).
    pub fn fit(&mut self, n: usize) {
        self.lanes.retain(|l| *l < n);
        if let Some(t) = self.time.as_mut() {
            if t.first >= n {
                self.time = None;
            } else {
                t.last = t.last.min(n - 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_shift_click_and_ctrl_click() {
        let shown = [0, 1, 4, 5, 6];
        let mut s = Selection::default();
        s.pick(1, Pick::Only, &shown);
        s.pick(5, Pick::Run, &shown);
        assert_eq!(s.lanes_or(0), vec![1, 4, 5]);
        s.pick(4, Pick::Toggle, &shown);
        assert_eq!(s.lanes_or(0), vec![1, 5]);
        // A run from the last toggled.
        s.pick(6, Pick::Run, &shown);
        assert_eq!(s.lanes_or(0), vec![4, 5, 6]);
        s.pick(0, Pick::Only, &shown);
        assert_eq!(s.lanes_or(9), vec![0]);
        // The last one can't be toggled away.
        s.pick(0, Pick::Toggle, &shown);
        assert_eq!(s.lanes_or(9), vec![0]);
    }

    #[test]
    fn follows_renumbered_lanes() {
        let mut s = Selection::default();
        s.lanes.extend([1, 2, 3]);
        s.anchor = 2;
        s.time = Some(TimeSel {
            start: 1.0,
            end: 2.0,
            first: 1,
            last: 3,
        });
        // A track inserted at 2; lane 3 deleted.
        s.relane(&[0.0, 1.0, 3.0, -1.0, 4.0]);
        assert_eq!(s.lanes_or(0), vec![1, 3]);
        assert_eq!(s.anchor, 3);
        assert_eq!(s.time, None, "its last lane went");
        s.time = Some(TimeSel {
            start: 1.0,
            end: 2.0,
            first: 0,
            last: 9,
        });
        s.fit(4);
        assert_eq!(s.time.unwrap().last, 3);
        s.fit(0);
        assert!(s.time.is_none() && s.lanes.is_empty());
    }
}
