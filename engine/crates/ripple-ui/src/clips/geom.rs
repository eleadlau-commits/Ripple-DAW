//! The clip painters' arithmetic, as small tested functions: the time scale's mapping, a clip's
//! parts in a lane (header, body), fade and crossfade curves, which columns of a clip are in
//! view, and the rows a MIDI preview gives each pitch.

use egui::{Pos2, Rect};

/// Seconds on the time scale to x: `x0` is where `t0` falls, `pps` pixels a second (the
/// arrangement's horizontal zoom). Linear, as today's timeline (view.js `x(t)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeX {
    pub x0: f32,
    pub t0: f64,
    pub pps: f64,
}

impl TimeX {
    pub fn new(x0: f32, t0: f64, pps: f64) -> TimeX {
        TimeX {
            x0,
            t0,
            pps: pps.max(1e-9),
        }
    }
    #[inline]
    pub fn x(&self, t: f64) -> f32 {
        self.x0 + ((t - self.t0) * self.pps) as f32
    }
    #[inline]
    pub fn t(&self, x: f32) -> f64 {
        self.t0 + (x - self.x0) as f64 / self.pps
    }
}

/// The clip's header (name band) height and the gaps above and below, as today's timeline
/// draws them (timeline.js clipRects: 2 px above, a 16 px header, 3 px below).
pub const HEAD_H: f32 = 16.0;
pub const GAP_TOP: f32 = 2.0;
pub const GAP_BOTTOM: f32 = 3.0;
/// Under this lane height a clip is only its header (no room for a waveform or notes).
pub const MIN_BODY_LANE: f32 = 34.0;
/// The strip at the top of a waveform where warp markers sit (view.js WARP_H).
pub const WARP_H: f32 = 12.0;
/// A stereo recording shows its two channels apart from this body height up.
pub const STEREO_MIN_H: f32 = 36.0;

/// A clip's parts in a lane `row` (its full height) from `x0` to `x1`: the whole clip, its
/// header, and its body (None when the lane is too low for one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipRects {
    pub whole: Rect,
    pub head: Rect,
    pub body: Option<Rect>,
}

pub fn clip_rects(row: Rect, x0: f32, x1: f32) -> ClipRects {
    let x1 = x1.max(x0 + 2.0);
    let top = row.top() + GAP_TOP;
    let bottom = (row.bottom() - GAP_BOTTOM).max(top + 4.0);
    let whole = Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x1, bottom));
    if row.height() < MIN_BODY_LANE {
        return ClipRects {
            whole,
            head: whole,
            body: None,
        };
    }
    let head = Rect::from_min_max(whole.min, Pos2::new(x1, top + HEAD_H));
    ClipRects {
        whole,
        head,
        body: Some(Rect::from_min_max(Pos2::new(x0, head.bottom()), whole.max)),
    }
}

/// A fade's gain `f` of the way through it (0..1): linear, as the engine plays a clip's fades
/// (dsp.rs add_clip); `power`: the equal-power curve a crossfade uses (arrange.js crossfaded).
#[inline]
pub fn fade_gain(f: f32, power: bool) -> f32 {
    let f = f.clamp(0.0, 1.0);
    if power {
        (f * std::f32::consts::FRAC_PI_2).sin()
    } else {
        f
    }
}

/// How many straight pieces draw a curve `px` wide (a piece every 3 px, 1 to 48).
pub fn curve_steps(px: f32, power: bool) -> usize {
    if !power {
        return 1;
    }
    ((px / 3.0).floor() as usize).clamp(1, 48)
}

/// The local columns (pixels from the clip's start x) of a clip `width` px wide that a view
/// from `vis0` to `vis1` (local x) shows; None when none.
pub fn visible_cols(width: f32, vis0: f32, vis1: f32) -> Option<(i32, i32)> {
    let a = vis0.max(0.0).floor() as i32;
    let b = vis1.min(width).ceil() as i32;
    (b > a).then_some((a, b))
}

/// The columns a cached waveform covers around those in view: whole tiles of `TILE` px, one
/// more each side, so a scroll of up to a tile reuses it.
pub const TILE: i32 = 256;
pub fn cover_cols(width: f32, vis: (i32, i32)) -> (i32, i32) {
    let w = width.ceil() as i32;
    let a = (vis.0.div_euclid(TILE) - 1).max(0) * TILE;
    let b = ((vis.1 + TILE - 1).div_euclid(TILE) + 1) * TILE;
    (a.max(0), b.min(w).max(a + 1))
}

/// The rows a MIDI clip's preview has: by pitch from `lo` to `hi`, at least an octave
/// (timeline.js drawNotes), or in drum mode one per pitch it uses (Live's Drum Rack clips:
/// folded to their pads). Returns (rows, the row of each pitch from the bottom, 0-based).
pub fn note_rows(lo: u8, hi: u8, pitches: &[u8], drum: bool) -> (usize, [u8; 128]) {
    let mut row = [0u8; 128];
    if drum && !pitches.is_empty() {
        for (i, &p) in pitches.iter().enumerate() {
            row[p as usize] = i.min(255) as u8;
        }
        return (pitches.len(), row);
    }
    let (lo, hi) = (lo as i32, hi.max(lo) as i32);
    let pad = (12 - (hi - lo)).max(0) / 2;
    let (a, b) = (lo - pad, hi + pad + (12 - (hi - lo)).max(0) % 2);
    for p in 0..128i32 {
        row[p as usize] = (p - a).clamp(0, 255) as u8;
    }
    (((b - a) + 1) as usize, row)
}

/// A colour with its alpha multiplied (premultiplied: every channel scales).
pub fn fade_color(c: egui::Color32, a: f32) -> egui::Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_time_both_ways() {
        let m = TimeX::new(100.0, 10.0, 50.0);
        assert_eq!(m.x(10.0), 100.0);
        assert_eq!(m.x(12.0), 200.0);
        assert!((m.t(150.0) - 11.0).abs() < 1e-9);
    }

    #[test]
    fn lays_a_clip_out_in_its_lane() {
        let row = Rect::from_min_size(Pos2::new(0.0, 100.0), egui::vec2(800.0, 72.0));
        let r = clip_rects(row, 10.0, 200.0);
        assert_eq!(r.whole.top(), 102.0);
        assert_eq!(r.head.height(), HEAD_H);
        assert_eq!(r.body.unwrap().top(), 118.0);
        assert_eq!(r.body.unwrap().bottom(), 169.0);
        // A folded-low lane: the header only. A clip too short to see keeps 2 px.
        let low = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(800.0, 22.0));
        let r = clip_rects(low, 10.0, 10.5);
        assert!(r.body.is_none());
        assert_eq!(r.whole.width(), 2.0);
    }

    #[test]
    fn fades_are_linear_and_crossfades_equal_power() {
        assert_eq!(fade_gain(0.25, false), 0.25);
        let a = fade_gain(0.5, true);
        let b = fade_gain(0.5, true);
        assert!(
            (a * a + b * b - 1.0).abs() < 1e-6,
            "equal power at the middle"
        );
        assert_eq!(fade_gain(2.0, true), 1.0);
        assert_eq!(curve_steps(300.0, false), 1);
        assert_eq!(curve_steps(30.0, true), 10);
        assert_eq!(curve_steps(3000.0, true), 48);
    }

    #[test]
    fn covers_the_view_in_tiles() {
        assert_eq!(visible_cols(1000.0, -50.0, 300.0), Some((0, 300)));
        assert_eq!(visible_cols(1000.0, 1200.0, 1300.0), None);
        assert_eq!(cover_cols(5000.0, (300, 700)), (0, 1024));
        assert_eq!(cover_cols(5000.0, (1000, 1100)), (512, 1536));
        assert_eq!(cover_cols(600.0, (0, 600)), (0, 600));
    }

    #[test]
    fn gives_notes_rows() {
        // A narrow range is widened to an octave, centred.
        let (n, row) = note_rows(60, 62, &[60, 62], false);
        assert_eq!(n, 13);
        assert_eq!(row[60], 5);
        assert_eq!(row[62], 7);
        // Drum mode: a row per pad used.
        let (n, row) = note_rows(36, 46, &[36, 38, 42, 46], true);
        assert_eq!(n, 4);
        assert_eq!((row[36], row[42], row[46]), (0, 2, 3));
        // A wide range keeps its own.
        let (n, _) = note_rows(30, 90, &[30, 90], false);
        assert_eq!(n, 61);
    }
}
