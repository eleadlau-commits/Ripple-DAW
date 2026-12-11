//! The song's clock as the session view needs it, in the engine: where quantisation lines fall
//! under the song's tempo (a steady grid or a tempo map), how a frame keeps its beat when the
//! tempo changes, and Ableton's follow actions (which clip plays next, and by chance) with a
//! small random generator seeded from the page. Plain arithmetic on copies: nothing here
//! allocates, so the audio thread runs all of it.

use crate::dsp::{Grid, TempoMap};
use std::sync::Arc;

/// The song's tempo as the engine has it: the map when there is one, else the steady grid.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timeline<'a> {
    grid: Grid,
    map: Option<&'a TempoMap>,
}

impl<'a> Timeline<'a> {
    pub fn new(grid: Grid, map: Option<&'a TempoMap>) -> Self {
        Self { grid, map }
    }

    /// The frame (fractional) `beat` falls on; beat 0 is bar one's first.
    pub fn frame_at(&self, beat: f64) -> f64 {
        match self.map {
            Some(m) => m.frame_at(beat),
            None => self.grid.offset + beat * self.grid.beat,
        }
    }

    /// The beat (fractional, negative before bar one) at `frame`.
    pub fn beat_at(&self, frame: f64) -> f64 {
        match self.map {
            Some(m) => m.beat_at(frame),
            None => (frame - self.grid.offset) / self.grid.beat,
        }
    }

    /// The bar `beat` is in: its index (0 is bar one), the beat it starts on, its length in
    /// quarter notes.
    pub fn bar_at(&self, beat: f64) -> (i64, f64, f64) {
        match self.map {
            Some(m) => m.bar_at(beat),
            None => {
                let q = self.grid.bar();
                let n = (beat / q + 1e-9).floor();
                (n as i64, n * q, q)
            }
        }
    }

    /// The beat bar `bar` (0 is bar one) starts on.
    pub fn bar_beat(&self, bar: i64) -> f64 {
        match self.map {
            Some(m) => m.bar_beat(bar),
            None => bar as f64 * self.grid.bar(),
        }
    }

    /// Frames a beat at `frame` (the grid's own without a map).
    pub fn frames_per_beat(&self, frame: f64) -> f64 {
        match self.map {
            Some(m) => crate::SAMPLE_RATE as f64 * 60.0 / m.bpm_at(frame),
            None => self.grid.beat,
        }
    }

    /// Whether the two put every beat on the same frame (and every bar on the same beat).
    pub fn same(&self, other: &Timeline) -> bool {
        match (self.map, other.map) {
            (Some(a), Some(b)) => a == b,
            (None, None) => {
                self.grid.beat == other.grid.beat
                    && self.grid.offset == other.grid.offset
                    && self.grid.beats == other.grid.beats
                    && self.grid.unit == other.grid.unit
            }
            _ => false,
        }
    }
}

/// Where `frame` goes when the tempo changes from `old` to `new` and the music keeps its
/// place: the frame of the same beat under the new tempo (Live's transport keeps the beat).
pub(crate) fn keep_beat(old: &Timeline, new: &Timeline, frame: f64) -> f64 {
    new.frame_at(old.beat_at(frame))
}

/// A tempo held on to: the one a clip's frames were worked out under, kept when the tempo
/// changes so the clip can be played by its beats until the page sends it again. The map goes
/// back to the control side to be freed ([`crate::Engine`] hands it back).
#[derive(Debug, Clone)]
pub(crate) struct Base {
    pub grid: Grid,
    pub map: Option<Arc<TempoMap>>,
}

impl Base {
    pub fn timeline(&self) -> Timeline<'_> {
        Timeline::new(self.grid, self.map.as_deref())
    }
}

/// The timeline frame (rounded) where `frame` of `old` falls under `new`, keeping its beat:
/// how a clip's frames, worked out under an earlier tempo, are heard now.
pub(crate) fn remap(old: &Timeline, new: &Timeline, frame: u64) -> u64 {
    keep_beat(old, new, frame as f64).round().max(0.0) as u64
}

/// A launch quantisation (the page's `quantBeats`): none, every `n` bars (counted in the
/// song's bars, time signatures included), or every so many beats from bar one.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Quant {
    #[default]
    None,
    Bars(u32),
    Beats(f64),
}

/// The first line of `q` at or after `frame` (as the page's `nextLine`), or `None` for none.
pub(crate) fn next_line(tl: &Timeline, frame: u64, q: Quant) -> Option<u64> {
    let at = |b: f64| tl.frame_at(b).round().max(0.0) as u64;
    let b = tl.beat_at(frame as f64) - 1e-9;
    match q {
        Quant::None => None,
        Quant::Bars(n) => {
            let n = n.max(1) as i64;
            let (mut bar, start, _) = tl.bar_at(b);
            if at(start) < frame {
                bar += 1;
            }
            let bar = bar.div_euclid(n) * n + if bar.rem_euclid(n) > 0 { n } else { 0 };
            Some(at(tl.bar_beat(bar)))
        }
        Quant::Beats(q) if q > 1e-9 => Some(at((b / q).ceil() * q)),
        Quant::Beats(_) => None,
    }
}

/// One of Ableton's follow actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FollowAction {
    #[default]
    None,
    Stop,
    Again,
    Previous,
    Next,
    First,
    Last,
    Any,
    Other,
    Jump,
}

impl FollowAction {
    /// From the page's number (0 none, then the order above).
    pub fn from_index(i: u32) -> Self {
        use FollowAction as F;
        [
            F::None,
            F::Stop,
            F::Again,
            F::Previous,
            F::Next,
            F::First,
            F::Last,
            F::Any,
            F::Other,
            F::Jump,
        ]
        .get(i as usize)
        .copied()
        .unwrap_or_default()
    }
}

/// A clip's follow action: after its loop `times` times (linked) or after `time` beats
/// (unlinked), action A or B by their chances; Jump goes to a scene (row) of its own.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Follow {
    pub on: bool,
    pub linked: bool,
    pub times: u32,
    pub time: f64,
    pub actions: [FollowAction; 2],
    pub chances: [f32; 2],
    pub jumps: [Option<u16>; 2],
}

/// What a follow action does on a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Nothing: the clip plays on.
    Nothing,
    Stop,
    Scene(usize),
}

impl Follow {
    /// Which action happens with `r` in 0..1 (the dice), and its jump: A or B by their
    /// chances; `None` for none (as the page's `pickFollow`).
    pub fn pick(&self, r: f64) -> Option<(FollowAction, Option<u16>)> {
        let total = (self.chances[0] + self.chances[1]) as f64;
        if !self.on || total <= 0.0 {
            return None;
        }
        let i = if r * total < self.chances[0] as f64 {
            0
        } else {
            1
        };
        (self.actions[i] != FollowAction::None).then_some((self.actions[i], self.jumps[i]))
    }
}

/// The scene a follow action launches on a track with `n` scenes, `filled(i)` those with a
/// clip, `current` the one playing; `r` in 0..1 for Any and Other (as the page's
/// `followTarget`). Next and Previous go round the ends; empty slots are skipped; Other with
/// no other clip plays this one again; a jump to an empty slot stops.
pub(crate) fn follow_target(
    action: FollowAction,
    jump: Option<u16>,
    n: usize,
    filled: impl Fn(usize) -> bool,
    current: usize,
    r: f64,
) -> Target {
    let count = (0..n).filter(|&i| filled(i)).count();
    // The k-th filled scene.
    let nth = |k: usize| (0..n).filter(|&i| filled(i)).nth(k);
    let pos = (0..n).filter(|&i| filled(i)).position(|i| i == current);
    let scene = |s: Option<usize>| s.map_or(Target::Stop, Target::Scene);
    let pick = |m: usize| ((r * m as f64).floor() as usize).min(m.saturating_sub(1));
    match action {
        FollowAction::None => Target::Nothing,
        FollowAction::Stop => Target::Stop,
        FollowAction::Again => Target::Scene(current),
        _ if count == 0 && action != FollowAction::Jump => Target::Stop,
        FollowAction::Next => scene(nth(pos.map_or(0, |i| (i + 1) % count))),
        FollowAction::Previous => scene(nth(pos.map_or(count - 1, |i| (i + count - 1) % count))),
        FollowAction::First => scene(nth(0)),
        FollowAction::Last => scene(nth(count - 1)),
        FollowAction::Any => scene(nth(pick(count))),
        FollowAction::Other => {
            let others = count - usize::from(pos.is_some());
            if others == 0 {
                return Target::Scene(current);
            }
            let k = pick(others);
            // The k-th filled scene that isn't the current one.
            scene((0..n).filter(|&i| filled(i) && i != current).nth(k))
        }
        FollowAction::Jump => match jump {
            None => Target::Nothing,
            Some(j) if (j as usize) < n && filled(j as usize) => Target::Scene(j as usize),
            Some(_) => Target::Stop,
        },
    }
}

/// A small random generator (xorshift64*) for the follow actions' dice, seeded from the page.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Default for Rng {
    fn default() -> Self {
        Self(0x9e37_79b9_7f4a_7c15)
    }
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    /// The next number in 0..1.
    pub fn unit(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steady(bpm: f32, beats: u32, offset: u64) -> Grid {
        Grid::new(bpm, beats, offset)
    }

    #[test]
    fn lines_fall_on_the_bars_and_beats_of_a_grid_and_of_a_map() {
        let g = steady(120.0, 4, 0);
        let tl = Timeline::new(g, None);
        // A bar is 96000 frames, a beat 24000.
        assert_eq!(next_line(&tl, 0, Quant::Bars(1)), Some(0));
        assert_eq!(next_line(&tl, 1, Quant::Bars(1)), Some(96_000));
        assert_eq!(next_line(&tl, 96_000, Quant::Bars(1)), Some(96_000));
        assert_eq!(next_line(&tl, 100_000, Quant::Bars(2)), Some(192_000));
        assert_eq!(next_line(&tl, 100_000, Quant::Beats(1.0)), Some(120_000));
        assert_eq!(next_line(&tl, 100_000, Quant::Beats(0.25)), Some(102_000));
        assert_eq!(next_line(&tl, 5, Quant::None), None);
        // 60 bpm from bar 2 (beat 4) and 3/4 from bar 3.
        let map = TempoMap::new(0, &[(0.0, 120.0, false), (4.0, 60.0, false)], &[(2, 3)]);
        let tl = Timeline::new(g, Some(&map));
        assert_eq!(next_line(&tl, 1, Quant::Bars(1)), Some(96_000));
        // Bar 2 lasts 4 beats at 60: 192000 frames; bar 3 starts at 288000.
        assert_eq!(next_line(&tl, 96_001, Quant::Bars(1)), Some(288_000));
        // Bar 4 is 3 beats on: 144000 later.
        assert_eq!(next_line(&tl, 288_001, Quant::Bars(1)), Some(432_000));
        assert_eq!(next_line(&tl, 96_001, Quant::Beats(1.0)), Some(144_000));
        assert_eq!(next_line(&tl, 1, Quant::Bars(2)), Some(288_000));
    }

    #[test]
    fn bars_of_seven_eighths_quantise_launches() {
        // 7/8 at 120: a bar is 3.5 quarters, 84000 frames, on the grid and on a map.
        let g = Grid::meter(120.0, 7, 8, 0);
        let tl = Timeline::new(g, None);
        assert_eq!(next_line(&tl, 1, Quant::Bars(1)), Some(84_000));
        assert_eq!(next_line(&tl, 84_001, Quant::Bars(2)), Some(168_000));
        assert_eq!(tl.bar_at(4.0), (1, 3.5, 3.5));
        let map = TempoMap::with_units(0, &[(0.0, 120.0, false)], &[(1, 7, 8)]);
        let tm = Timeline::new(Grid::default(), Some(&map));
        assert_eq!(next_line(&tm, 1, Quant::Bars(1)), Some(96_000));
        assert_eq!(next_line(&tm, 96_001, Quant::Bars(1)), Some(180_000));
        assert!(!tl.same(&Timeline::new(Grid::meter(120.0, 7, 4, 0), None)));
    }

    #[test]
    fn a_frame_keeps_its_beat_when_the_tempo_changes() {
        let a = steady(120.0, 4, 0);
        let b = steady(60.0, 4, 0);
        let (ta, tb) = (Timeline::new(a, None), Timeline::new(b, None));
        // Bar 2 beat 2 (beat 5) at 120 is frame 120000; at 60 it is 240000.
        assert_eq!(keep_beat(&ta, &tb, 120_000.0), 240_000.0);
        let map = TempoMap::new(0, &[(0.0, 120.0, false), (4.0, 60.0, false)], &[]);
        let tm = Timeline::new(a, Some(&map));
        assert_eq!(keep_beat(&ta, &tm, 96_000.0), 96_000.0);
        assert_eq!(keep_beat(&ta, &tm, 120_000.0), 144_000.0);
        assert!(ta.same(&Timeline::new(steady(120.0, 4, 0), None)));
        assert!(!ta.same(&tb));
        assert!(!ta.same(&tm));
    }

    #[test]
    fn follow_actions_pick_their_scenes_as_the_page_does() {
        let filled = |i: usize| {
            [true, false, true, true, false]
                .get(i)
                .copied()
                .unwrap_or(false)
        };
        let t = |a, j, cur, r| follow_target(a, j, 5, filled, cur, r);
        use FollowAction as F;
        assert_eq!(t(F::Next, None, 0, 0.0), Target::Scene(2));
        assert_eq!(t(F::Next, None, 3, 0.0), Target::Scene(0), "round the end");
        assert_eq!(t(F::Previous, None, 0, 0.0), Target::Scene(3));
        assert_eq!(
            t(F::Previous, None, 1, 0.0),
            Target::Scene(3),
            "from an empty slot"
        );
        assert_eq!(
            t(F::Next, None, 1, 0.0),
            Target::Scene(0),
            "from an empty slot"
        );
        assert_eq!(t(F::First, None, 3, 0.0), Target::Scene(0));
        assert_eq!(t(F::Last, None, 0, 0.0), Target::Scene(3));
        assert_eq!(t(F::Again, None, 2, 0.0), Target::Scene(2));
        assert_eq!(t(F::Stop, None, 2, 0.0), Target::Stop);
        assert_eq!(t(F::Any, None, 0, 0.0), Target::Scene(0));
        assert_eq!(t(F::Any, None, 0, 0.99), Target::Scene(3));
        assert_eq!(t(F::Other, None, 0, 0.0), Target::Scene(2));
        assert_eq!(t(F::Other, None, 0, 0.99), Target::Scene(3));
        assert_eq!(t(F::Jump, Some(3), 0, 0.0), Target::Scene(3));
        assert_eq!(
            t(F::Jump, Some(1), 0, 0.0),
            Target::Stop,
            "an empty slot stops"
        );
        assert_eq!(t(F::Jump, None, 0, 0.0), Target::Nothing);
        let only = |i: usize| i == 2;
        assert_eq!(
            follow_target(F::Other, None, 5, only, 2, 0.5),
            Target::Scene(2)
        );
        assert_eq!(
            follow_target(F::Next, None, 5, |_| false, 0, 0.5),
            Target::Stop
        );
        let f = Follow {
            on: true,
            chances: [1.0, 3.0],
            actions: [F::Next, F::None],
            ..Default::default()
        };
        assert_eq!(f.pick(0.2), Some((F::Next, None)));
        assert_eq!(f.pick(0.3), None, "B: no action");
        assert_eq!(Follow { on: false, ..f }.pick(0.0), None);
    }

    #[test]
    fn the_dice_spread_evenly_and_repeat_from_a_seed() {
        let mut r = Rng::new(42);
        let mut counts = [0; 4];
        for _ in 0..4000 {
            let x = r.unit();
            assert!((0.0..1.0).contains(&x));
            counts[(x * 4.0) as usize] += 1;
        }
        assert!(
            counts.iter().all(|&c| (850..1150).contains(&c)),
            "{counts:?}"
        );
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        assert_eq!(a.unit(), b.unit());
    }
}
