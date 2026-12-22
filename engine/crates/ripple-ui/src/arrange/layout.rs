//! Where things are on the arrangement: time to points and back (zoom, scroll, follow), and the
//! rows of tracks (each its own height, a folded group's tracks taking none), found by binary
//! search so only the rows on screen are ever drawn. Plain numbers, tested without a screen.

use std::ops::Range;

use crate::mirror::TrackRow;

/// Zoomed all the way out and in (points a second), as the page (view.js MIN_PPS, MAX_PPS).
pub const MIN_PPS: f64 = 4.0;
pub const MAX_PPS: f64 = 2000.0;
/// A new song's zoom.
pub const DEFAULT_PPS: f64 = 60.0;

/// The horizontal view: how many points a second, and the second at the left edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeView {
    pub pps: f64,
    pub scroll_x: f64,
}

impl Default for TimeView {
    fn default() -> Self {
        TimeView {
            pps: DEFAULT_PPS,
            scroll_x: 0.0,
        }
    }
}

impl TimeView {
    /// Points from the lanes' left edge to time `t`.
    pub fn x(&self, t: f64) -> f64 {
        (t - self.scroll_x) * self.pps
    }
    /// The time at `x` points from the lanes' left edge.
    pub fn time(&self, x: f64) -> f64 {
        self.scroll_x + x / self.pps
    }

    /// Zooms by `factor`, the time under `x` staying under it.
    pub fn zoom(&mut self, factor: f64, x: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let t = self.time(x);
        self.pps = (self.pps * factor).clamp(MIN_PPS, MAX_PPS);
        self.scroll_x = (t - x / self.pps).max(0.0);
    }

    /// `seconds` of song across `width` points, with a little room at the end (view.js fit).
    pub fn fit(&mut self, seconds: f64, width: f64) {
        self.pps = (width / (seconds * 1.1).max(4.0)).clamp(MIN_PPS, MAX_PPS);
        self.scroll_x = 0.0;
    }

    /// `a..b` across `width` points, a twentieth of it spare on each side (Live's Z).
    pub fn show(&mut self, a: f64, b: f64, width: f64) {
        let span = (b - a).max(1e-3);
        self.pps = (width * 0.9 / span).clamp(MIN_PPS, MAX_PPS);
        let mid = (a + b) / 2.0;
        self.scroll_x = (mid - width / 2.0 / self.pps).max(0.0);
    }

    /// Scrolls by `dx` points (right is later).
    pub fn scroll_by(&mut self, dx: f64) {
        self.scroll_x = (self.scroll_x + dx / self.pps).max(0.0);
    }

    /// Keeps `t` on screen while playing: pages along when it nears the right edge or is off
    /// the left (view.js follow). Whether it moved.
    pub fn follow(&mut self, t: f64, width: f64) -> bool {
        let x = self.x(t);
        if x > width * 0.92 || x < 0.0 {
            self.scroll_x = (t - width * 0.08 / self.pps).max(0.0);
            return true;
        }
        false
    }
}

/// The track rows: the shown lanes in order and where each row starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    /// The lane of each row.
    pub lanes: Vec<usize>,
    /// The top of each row from the first's, and the bottom of the last (`lanes.len() + 1`).
    pub tops: Vec<f32>,
    /// Every lane's row (a hidden lane: its folded group's row).
    pub row_of: Vec<usize>,
    /// Each row's take lanes' height under the track (N7b comping; empty: none anywhere).
    pub takes: Vec<f32>,
}

impl Rows {
    /// The rows of `tracks`, each `height(lane)` tall.
    pub fn build(tracks: &[TrackRow], height: impl Fn(usize) -> f32) -> Rows {
        let mut r = Rows::default();
        r.rebuild(tracks, height);
        r
    }

    /// [`Rows::build`] in place (reusing the lists).
    pub fn rebuild(&mut self, tracks: &[TrackRow], height: impl Fn(usize) -> f32) {
        self.rebuild_with_takes(tracks, height, |_| 0.0);
    }

    /// [`Rows::rebuild`] with `takes(lane)` points of take lanes under each track (view.js
    /// takesOf × TAKE_H): the row is the track's height and its take lanes together.
    pub fn rebuild_with_takes(
        &mut self,
        tracks: &[TrackRow],
        height: impl Fn(usize) -> f32,
        takes: impl Fn(usize) -> f32,
    ) {
        self.lanes.clear();
        self.tops.clear();
        self.row_of.clear();
        self.takes.clear();
        let mut y = 0.0;
        let mut any = false;
        for t in tracks {
            if !t.hidden {
                let k = takes(t.lane).max(0.0);
                any |= k > 0.0;
                self.lanes.push(t.lane);
                self.tops.push(y);
                self.takes.push(k);
                y += height(t.lane) + k;
            }
            self.row_of.push(self.lanes.len().saturating_sub(1));
        }
        self.tops.push(y);
        if !any {
            self.takes.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.lanes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }
    /// The rows' height together.
    pub fn total(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }
    /// Row `i`'s track: its top and bottom (its take lanes, if any, below that).
    pub fn span(&self, i: usize) -> (f32, f32) {
        (self.tops[i], self.tops[i + 1] - self.takes_h(i))
    }
    /// Row `i`'s top and bottom with its take lanes.
    pub fn full(&self, i: usize) -> (f32, f32) {
        (self.tops[i], self.tops[i + 1])
    }
    /// The height of row `i`'s take lanes.
    pub fn takes_h(&self, i: usize) -> f32 {
        self.takes.get(i).copied().unwrap_or(0.0)
    }
    /// The take lane at `y` (from the first row's top): its row and how far into the take
    /// lanes (points), or None on a track or past the last row.
    pub fn take_at(&self, y: f32) -> Option<(usize, f32)> {
        let r = self.at(y)?;
        let own = self.span(r).1;
        (y >= own && self.takes_h(r) > 0.0).then_some((r, y - own))
    }
    /// The row a lane is shown on.
    pub fn row(&self, lane: usize) -> Option<usize> {
        self.row_of.get(lane).copied().filter(|_| !self.is_empty())
    }

    /// The row at `y` points from the first row's top (None past the last).
    pub fn at(&self, y: f32) -> Option<usize> {
        if self.is_empty() || y < 0.0 || y >= self.total() {
            return None;
        }
        // The last top at or above y.
        Some(self.tops.partition_point(|t| *t <= y) - 1)
    }

    /// The rows that show between `y0` and `y1` (from the first row's top).
    pub fn visible(&self, y0: f32, y1: f32) -> Range<usize> {
        let n = self.len();
        if n == 0 || y1 <= y0 {
            return 0..0;
        }
        let a = self
            .tops
            .partition_point(|t| *t <= y0)
            .saturating_sub(1)
            .min(n);
        let b = self.tops[..n].partition_point(|t| *t < y1).max(a);
        a..b
    }

    /// The shown lanes from `a` to `b` (rows, either order), inclusive.
    pub fn lanes_between(&self, a: usize, b: usize) -> Vec<usize> {
        let (a, b) = (a.min(b), a.max(b));
        self.lanes[a.min(self.len())..(b + 1).min(self.len())].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

    fn rows(n: usize, hidden: &[usize]) -> Vec<TrackRow> {
        (0..n)
            .map(|lane| TrackRow {
                lane,
                name: format!("Track {}", lane + 1),
                color: Color32::WHITE,
                group: false,
                folded: false,
                frozen: false,
                mute: false,
                solo: false,
                depth: 0,
                hidden: hidden.contains(&lane),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn zooms_around_the_pointer_and_keeps_its_limits() {
        let mut v = TimeView {
            scroll_x: 10.0,
            ..Default::default()
        };
        let t = v.time(300.0);
        v.zoom(2.0, 300.0);
        assert_eq!(v.pps, 120.0);
        assert!((v.time(300.0) - t).abs() < 1e-9);
        v.zoom(1e9, 0.0);
        assert_eq!(v.pps, MAX_PPS);
        v.zoom(1e-9, 0.0);
        assert_eq!(v.pps, MIN_PPS);
        // Never scrolled before the start.
        v.zoom(100.0, 0.0);
        v.scroll_by(-1e9);
        assert_eq!(v.scroll_x, 0.0);
        v.fit(100.0, 1100.0);
        assert!((v.pps - 10.0).abs() < 1e-9 && v.scroll_x == 0.0);
        v.show(20.0, 30.0, 1000.0);
        assert_eq!(v.pps, 90.0);
        assert!((v.x(25.0) - 500.0).abs() < 1e-9);
    }

    #[test]
    fn follows_the_playhead_a_page_at_a_time() {
        let mut v = TimeView::default();
        assert!(!v.follow(5.0, 1000.0));
        assert!(v.follow(16.0, 1000.0));
        assert!((v.x(16.0) - 80.0).abs() < 1e-9);
        assert!(v.follow(1.0, 1000.0));
        assert_eq!(v.scroll_x, 0.0);
    }

    #[test]
    fn rows_skip_folded_tracks_and_find_by_y() {
        let tracks = rows(6, &[2, 3]);
        let r = Rows::build(&tracks, |l| if l == 1 { 100.0 } else { 50.0 });
        assert_eq!(r.lanes, vec![0, 1, 4, 5]);
        assert_eq!(r.tops, vec![0.0, 50.0, 150.0, 200.0, 250.0]);
        assert_eq!(r.row_of, vec![0, 1, 1, 1, 2, 3]);
        assert_eq!(r.at(0.0), Some(0));
        assert_eq!(r.at(149.9), Some(1));
        assert_eq!(r.at(150.0), Some(2));
        assert_eq!(r.at(250.0), None);
        assert_eq!(r.visible(60.0, 160.0), 1..3);
        assert_eq!(r.visible(0.0, 1e9), 0..4);
        assert_eq!(r.lanes_between(3, 1), vec![1, 4, 5]);
        assert_eq!(r.take_at(10.0), None);
    }

    #[test]
    fn take_lanes_sit_under_their_track() {
        let tracks = rows(3, &[]);
        let mut r = Rows::default();
        r.rebuild_with_takes(&tracks, |_| 50.0, |l| if l == 1 { 60.0 } else { 0.0 });
        assert_eq!(r.tops, vec![0.0, 50.0, 160.0, 210.0]);
        assert_eq!(r.span(1), (50.0, 100.0));
        assert_eq!(r.full(1), (50.0, 160.0));
        assert_eq!(r.take_at(99.0), None);
        assert_eq!(r.take_at(130.0), Some((1, 30.0)));
        assert_eq!(r.at(130.0), Some(1));
        assert_eq!(r.take_at(170.0), None);
        r.rebuild(&tracks, |_| 50.0);
        assert!(r.takes.is_empty());
        assert_eq!(r.span(1), (50.0, 100.0));
    }

    #[test]
    fn five_hundred_rows_show_only_a_screenful() {
        let tracks = rows(500, &[]);
        let r = Rows::build(&tracks, |_| 72.0);
        let v = r.visible(72.0 * 250.0 + 10.0, 72.0 * 250.0 + 800.0);
        assert_eq!(v, 250..262);
    }
}
