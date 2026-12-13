//! Renumbering the tracks in one command (the M21 to M25 referees' "O(1) renumbering").
//!
//! Inserting, moving, deleting or grouping tracks renumbers the ones after them. The page
//! used to bring the engine in line by sending every renumbered lane all of its settings
//! again: its devices made again, its instrument, its clips taken off and put back. In a
//! 500-track song that was hundreds of messages, hundreds of chains rebuilt on the audio
//! thread, and the page's time to work them out.
//!
//! [`crate::Command::Relane`] moves every track, as it is, to its new lane instead: its clips,
//! devices, instruments, plug-ins, automation, session, voices and delay lines go with it (the
//! engine's track itself is moved), and everything that names a lane follows (its group,
//! sidechain keys, Audio From, MIDI From and To; the control side's per-lane bookkeeping in
//! [`crate::Controller::relane`]). The engine is then exactly what a full resync of the
//! renumbered song would have made, without a sound out of place: tracks don't stop, restart
//! or lose their tails.
//!
//! A renumbering is a permutation `to` of the lanes `0..to.len()` (old lane → new lane). It
//! travels as the swaps that carry it out ([`Relane::swaps`], made on the control side), so the
//! audio thread applies it to each per-track list in place, with no room of its own: at most
//! `len - 1` swaps each.

/// A renumbering of lanes `0..len()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relane {
    to: Box<[u32]>,
    swaps: Box<[(u32, u32)]>,
}

impl Relane {
    /// The renumbering that moves lane `i` to `to[i]`, if `to` is a permutation of
    /// `0..to.len()`.
    pub fn new(to: &[u32]) -> Option<Relane> {
        let n = to.len();
        let mut seen = vec![false; n];
        for &t in to {
            let t = t as usize;
            if t >= n || std::mem::replace(&mut seen[t], true) {
                return None;
            }
        }
        // Each swap puts one track where it belongs: the classic in-place permutation.
        let mut at: Vec<u32> = to.to_vec();
        let mut swaps = Vec::new();
        for i in 0..n {
            while at[i] as usize != i {
                let k = at[i] as usize;
                swaps.push((i as u32, k as u32));
                at.swap(i, k);
            }
        }
        Some(Relane {
            to: to.into(),
            swaps: swaps.into(),
        })
    }

    /// The lanes it renumbers (`0..len()`); the rest stay.
    pub fn len(&self) -> usize {
        self.to.len()
    }

    pub fn is_empty(&self) -> bool {
        self.to.is_empty()
    }

    /// Whether it moves nothing.
    pub fn is_identity(&self) -> bool {
        self.swaps.is_empty()
    }

    /// The swaps that carry it out, in order.
    pub fn swaps(&self) -> &[(u32, u32)] {
        &self.swaps
    }

    /// A lane's new number: a track's, and a rack chain's lane of a track
    /// ([`crate::racks::chain_lane`]) with its track; any other lane (a return, the master, a
    /// lane past `len()`) is itself.
    pub fn lane(&self, lane: usize) -> usize {
        if let Some(&t) = self.to.get(lane) {
            return t as usize;
        }
        match crate::racks::chain_of(lane) {
            Some((t, c)) if t < self.to.len() => crate::racks::chain_lane(self.to[t] as usize, c),
            _ => lane,
        }
    }

    /// Puts the items of a per-track list (one item per lane, from lane 0) on their new lanes.
    /// Never allocates. A list shorter than `len()` is left as it is.
    pub fn apply<T>(&self, v: &mut [T]) {
        if v.len() < self.len() {
            return;
        }
        for &(a, b) in self.swaps.iter() {
            v.swap(a as usize, b as usize);
        }
    }

    /// As [`Relane::apply`], with a swap of one's own (for items that can't be swapped as
    /// values, such as atomics).
    pub fn apply_with(&self, len: usize, mut swap: impl FnMut(usize, usize)) {
        if len < self.len() {
            return;
        }
        for &(a, b) in self.swaps.iter() {
            swap(a as usize, b as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_carry_out_the_renumbering() {
        let cases: &[&[u32]] = &[
            &[],
            &[0],
            &[0, 1, 2],
            &[1, 2, 3, 0],    // a track inserted at 0 (the old lane 3 is the free one)
            &[0, 2, 3, 4, 1], // lane 1 moved to the end
            &[4, 0, 1, 2, 3], // the last moved first
            &[2, 0, 1, 5, 3, 4], // two cycles
        ];
        for &to in cases {
            let r = Relane::new(to).expect("a permutation");
            let mut v: Vec<usize> = (0..to.len()).collect();
            r.apply(&mut v);
            for (old, &new) in to.iter().enumerate() {
                assert_eq!(v[new as usize], old, "{to:?}");
            }
            assert!(r.swaps().len() < to.len().max(1), "{to:?}");
            for (old, &new) in to.iter().enumerate() {
                assert_eq!(r.lane(old), new as usize);
            }
        }
    }

    #[test]
    fn only_permutations() {
        assert!(Relane::new(&[0, 0]).is_none());
        assert!(Relane::new(&[1, 2]).is_none());
        assert!(Relane::new(&[1, 0]).is_some());
    }

    #[test]
    fn chain_lanes_follow_their_tracks_and_other_lanes_stay() {
        use crate::racks::chain_lane;
        let r = Relane::new(&[2, 0, 1]).unwrap();
        assert_eq!(r.lane(chain_lane(0, 5)), chain_lane(2, 5));
        assert_eq!(r.lane(chain_lane(7, 5)), chain_lane(7, 5));
        assert_eq!(r.lane(3), 3);
        assert_eq!(r.lane(crate::RETURN_LANE + 1), crate::RETURN_LANE + 1);
        assert!(r.lane(usize::MAX) == usize::MAX);
        // A list too short is left alone.
        let mut short = [9, 8];
        r.apply(&mut short);
        assert_eq!(short, [9, 8]);
    }
}
