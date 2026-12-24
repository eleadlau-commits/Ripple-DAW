//! The mixer's controls, drawn with the tokens only: the fader's law (the page's fader.js: the
//! fourth root of the gain spreads the useful range over the travel, 0 dB about 84% up), the
//! vertical fader with its meter beside it, the meters' ballistics (peak, a peak tick that
//! holds, and the average level under it), the value box (the page's text knobs: volume, pan,
//! a send as a dial or as a slider), and Performance Impact's bars (cpumeter.js).

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Rect, Response, Role, Sense, Stroke};
use egui::{StrokeKind, Ui, WidgetInfo};

use crate::knob::{self, Turn};
use crate::meter::{self, Channel};
use crate::tokens as t;

/// The top of the fader, dB.
pub const FADER_MAX_DB: f64 = 6.0;

fn max_root() -> f64 {
    10f64.powf(FADER_MAX_DB / 80.0)
}

/// dB to a place along the travel, 0 (silence) .. 1 (+6 dB) (fader.js faderPos).
pub fn fader_pos(db: f64) -> f64 {
    if db.is_nan() || db <= -70.0 {
        return 0.0;
    }
    let g = 10f64.powf(db.min(FADER_MAX_DB) / 20.0);
    (g.powf(0.25) / max_root()).min(1.0)
}

/// A place along the travel to dB (fader.js faderDb).
pub fn fader_db(pos: f64) -> f64 {
    if pos <= 0.002 {
        return -70.0;
    }
    let g = (pos.min(1.0) * max_root()).powi(4);
    (20.0 * g.log10()).clamp(-70.0, FADER_MAX_DB)
}

/// A meter's height for a level in dB: the fader's law, so a sound at the fader's mark shows
/// at the mark's height (fader.js meterPos).
pub fn meter_pos(db: f32) -> f32 {
    if db <= meter::FLOOR_DB {
        0.0
    } else {
        fader_pos(db as f64) as f32
    }
}

/// How long the average level looks back (s): about an RMS meter's window.
pub const AVERAGE_S: f32 = 0.3;

/// One meter channel: the peak's ballistics (`meter::Channel`: rises at once, falls 24 dB a
/// second, the tick holds 1.5 s) and the average power over [`AVERAGE_S`] (the body under the
/// peak, Live's RMS): N7f: the true power the engine measured (the mean square of every
/// sample, ripple-bridge `Meters::power`), or, from an engine that reports peaks only, the
/// power of its block peaks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub peak: Channel,
    /// Mean power (linear amplitude squared).
    power: f32,
}

impl Default for Level {
    fn default() -> Self {
        Level {
            peak: Channel::default(),
            power: 0.0,
        }
    }
}

impl Level {
    /// The engine's peak since the last frame and, where it measures it, the true mean square
    /// (None: the peak's square stands in for it).
    pub fn feed(&mut self, peak: f32, power: Option<f32>, dt: f32) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.peak.feed(peak, dt);
        let k = (dt / AVERAGE_S).min(1.0);
        let p = match power {
            Some(p) if p.is_finite() => p.max(0.0),
            Some(_) => 0.0,
            None if peak.is_finite() => peak * peak,
            None => 0.0,
        };
        self.power += (p - self.power) * k;
        if self.power < 1e-12 {
            self.power = 0.0;
        }
    }
    /// The average level, dB.
    pub fn average(&self) -> f32 {
        meter::db(self.power.sqrt())
    }
    pub fn moving(&self) -> bool {
        self.peak.moving() || self.power > 0.0
    }
}

/// The meter's colour at a level (the page's gradient: the accent, yellow near 0 dB, red at
/// it).
fn colour_at(db: f32) -> Color32 {
    if db >= -0.5 {
        t::RECORD
    } else if db >= -6.0 {
        t::MUTE
    } else {
        t::ACCENT
    }
}

/// Draws meter channels side by side in `rect`: each its average as the bright body, its
/// peak above it dimmer, and the peak tick.
pub fn paint_meter(p: &egui::Painter, rect: Rect, levels: &[Level]) {
    p.rect_filled(rect, CornerRadius::same(2), t::SUNKEN);
    let n = levels.len().max(1) as f32;
    let gap = 1.0;
    let w = (rect.width() - gap * (n - 1.0)) / n;
    let h = rect.height();
    for (i, l) in levels.iter().enumerate() {
        let x0 = rect.min.x + i as f32 * (w + gap);
        let col = |y0: f32, y1: f32, c: Color32| {
            if y1 > y0 {
                p.rect_filled(
                    Rect::from_min_max(pos2(x0, rect.max.y - y1), pos2(x0 + w, rect.max.y - y0)),
                    CornerRadius::ZERO,
                    c,
                );
            }
        };
        // The peak, in its zones' colours, dimmed; the average over it at full strength.
        let zones = [(-70.0, -6.0), (-6.0, -0.5), (-0.5, 12.0)];
        for (body, alpha) in [(l.peak.level, 0.45), (l.average(), 1.0)] {
            for (lo, hi) in zones {
                let top = body.min(hi);
                if top <= lo {
                    continue;
                }
                let y0 = if lo <= -70.0 { 0.0 } else { meter_pos(lo) * h };
                col(
                    y0,
                    meter_pos(top) * h,
                    colour_at(lo + 0.01).gamma_multiply(alpha),
                );
            }
        }
        if l.peak.peak > meter::FLOOR_DB {
            let y = rect.max.y - meter_pos(l.peak.peak) * h;
            p.hline(x0..=x0 + w, y, Stroke::new(1.5, colour_at(l.peak.peak)));
        }
    }
}

/// The fader's scale marks (dB).
pub const MARKS: [f64; 6] = [6.0, 0.0, -6.0, -12.0, -24.0, -48.0];
/// Their labels, made once (N7d: not formatted every frame).
const MARK_TEXT: [&str; 6] = ["+6", "0", "-6", "-12", "-24", "-48"];
/// The thumb's size.
pub const THUMB: egui::Vec2 = egui::Vec2::new(16.0, 16.0);

/// A vertical fader in `rect` (its scale on the left, the groove, its meter on the right):
/// `db` as shown; dragged (Shift: a tenth as fast) it answers [`Turn::Moved`], let go
/// [`Turn::Done`]; a double-click puts it at 0 dB; clicked, the arrows move it a hundredth of
/// its travel. AccessKit reads it as a slider named `name` with its value in dB.
#[allow(clippy::too_many_arguments)]
pub fn fader(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    name: &str,
    db: f64,
    levels: &[Level],
    automated: bool,
    overridden: bool,
    enabled: bool,
) -> (Response, Turn) {
    let scale_w = 20.0;
    let track = Rect::from_min_max(pos2(rect.min.x + scale_w, rect.min.y), rect.max);
    let resp = ui.interact(track, id, Sense::click_and_drag());
    let text = knob::db_text(db);
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Slider, enabled, name);
        i.value = Some(db);
        i.current_text_value = Some(text.clone());
        i
    });
    let resp = crate::widgets::hover_text(resp, || {
        format!("{name}: {text}. Drag (Shift: finer), double-click for 0 dB")
    });
    let travel = (rect.height() - THUMB.y).max(1.0);
    let pos = fader_pos(db);
    let mut turn = Turn::None;
    let start_id = id.with("start");
    if enabled {
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(start_id, pos));
            resp.request_focus();
        }
        if resp.clicked() {
            resp.request_focus();
        }
        if let Some(v) = knob::arrow_keys(ui, &resp, pos, 0.01, false) {
            let v = v.clamp(0.0, 1.0);
            if v != pos {
                turn = Turn::Done(fader_db(v));
            }
        }
        if resp.dragged() {
            let start: f64 = ui.data(|d| d.get_temp(start_id)).unwrap_or(pos);
            let (dy, fine) = ui.input(|i| {
                let d = match (i.pointer.interact_pos(), i.pointer.press_origin()) {
                    (Some(p), Some(o)) => p.y - o.y,
                    _ => 0.0,
                };
                (d, i.modifiers.shift)
            });
            let d = -(dy / travel) as f64 * if fine { 0.1 } else { 1.0 };
            let v = fader_db((start + d).clamp(0.0, 1.0));
            if v != db {
                turn = Turn::Moved(v);
            }
        }
        if resp.drag_stopped() {
            turn = match turn {
                Turn::Moved(v) => Turn::Done(v),
                _ => {
                    let start: f64 = ui.data(|d| d.get_temp(start_id)).unwrap_or(pos);
                    if start != pos {
                        Turn::Done(db)
                    } else {
                        Turn::None
                    }
                }
            };
        }
        if resp.double_clicked() {
            turn = Turn::Done(0.0);
        }
    }
    if !ui.is_rect_visible(rect) {
        return (resp, turn);
    }
    let p = ui.painter();
    let y_of = |pos: f64| track.min.y + THUMB.y / 2.0 + (1.0 - pos as f32) * travel;
    for (m, text) in MARKS.iter().zip(MARK_TEXT) {
        p.text(
            pos2(rect.min.x + scale_w - 3.0, y_of(fader_pos(*m))),
            Align2::RIGHT_CENTER,
            text,
            t::tiny(),
            t::QUIET,
        );
    }
    let groove = Rect::from_min_max(
        pos2(track.min.x + 6.0, track.min.y + THUMB.y / 2.0),
        pos2(track.min.x + 10.0, track.max.y - THUMB.y / 2.0),
    );
    p.rect(
        groove,
        CornerRadius::same(2),
        t::SUNKEN,
        Stroke::new(1.0, t::LINE),
        StrokeKind::Inside,
    );
    let zero = y_of(fader_pos(0.0));
    p.hline(
        track.min.x + 2.0..=track.min.x + 14.0,
        zero,
        Stroke::new(1.0, t::LINE_HOVER),
    );
    let meter_w = if levels.len() > 1 { 10.0 } else { 6.0 };
    let meter = Rect::from_min_max(
        pos2(track.min.x + 20.0, groove.min.y),
        pos2(track.min.x + 20.0 + meter_w, groove.max.y),
    );
    paint_meter(p, meter, levels);
    let thumb = Rect::from_center_size(pos2(track.min.x + 8.0, y_of(pos)), THUMB);
    let fill = if overridden {
        t::AUTO_OVERRIDDEN
    } else if automated {
        t::AUTO_LINE
    } else if resp.hovered() || resp.dragged() {
        t::FADER_THUMB_HOT
    } else {
        t::FADER_THUMB
    };
    p.rect(
        thumb,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0, t::BG),
        StrokeKind::Inside,
    );
    p.hline(
        thumb.min.x + 3.0..=thumb.max.x - 3.0,
        thumb.center().y,
        Stroke::new(1.0, t::BG),
    );
    if resp.has_focus() {
        p.rect_stroke(
            track.expand(1.0),
            CornerRadius::same(3),
            Stroke::new(1.0, t::ACCENT),
            StrokeKind::Outside,
        );
    }
    (resp, turn)
}

/// A value box (the page's text knobs): its value as text, dragged up and down (`sideways`:
/// left and right) to turn it, Shift finer, double-click resets, the arrows once clicked;
/// `fill` draws it as a slider filled that far (a send as Live 13's slider).
pub struct ValueBox<'a> {
    pub name: &'a str,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub reset: f64,
    /// Units a point of drag moves it.
    pub per_point: f64,
    pub sideways: bool,
    pub text: &'a str,
    pub fill: Option<f32>,
    pub color: Color32,
    pub automated: bool,
    pub overridden: bool,
}

pub fn value_box(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    b: &ValueBox<'_>,
    enabled: bool,
) -> (Response, Turn) {
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Slider, enabled, b.name);
        i.value = Some(b.value);
        i.current_text_value = Some(b.text.to_string());
        i
    });
    let resp = crate::widgets::hover_text(resp, || format!("{}: {}", b.name, b.text));
    let mut turn = Turn::None;
    let start_id = id.with("start");
    if enabled {
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(start_id, b.value));
            resp.request_focus();
        }
        if resp.clicked() {
            resp.request_focus();
        }
        if let Some(v) = knob::arrow_keys(ui, &resp, b.value, (b.max - b.min) / 100.0, b.sideways) {
            let v = v.clamp(b.min, b.max);
            if v != b.value {
                turn = Turn::Done(v);
            }
        }
        if resp.dragged() {
            let start: f64 = ui.data(|d| d.get_temp(start_id)).unwrap_or(b.value);
            let (d, fine) = ui.input(|i| {
                let d = match (i.pointer.interact_pos(), i.pointer.press_origin()) {
                    (Some(p), Some(o)) => p - o,
                    _ => egui::Vec2::ZERO,
                };
                (d, i.modifiers.shift)
            });
            let pts = if b.sideways { d.x } else { -d.y } as f64;
            let step = b.per_point * if fine { 0.1 } else { 1.0 };
            let v = (start + pts * step).clamp(b.min, b.max);
            if v != b.value {
                turn = Turn::Moved(v);
            }
        }
        if resp.drag_stopped() {
            let start: f64 = ui.data(|d| d.get_temp(start_id)).unwrap_or(b.value);
            turn = match turn {
                Turn::Moved(v) => Turn::Done(v),
                _ if start != b.value => Turn::Done(b.value),
                _ => Turn::None,
            };
        }
        if resp.double_clicked() {
            turn = Turn::Done(b.reset);
        }
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let line = if b.overridden {
            t::AUTO_OVERRIDDEN
        } else if b.automated {
            t::AUTO_LINE
        } else if resp.hovered() || resp.dragged() || resp.has_focus() {
            t::LINE_HOVER
        } else {
            t::LINE
        };
        p.rect(
            rect,
            // A chip's radius: its corners take half the vertices of a radius over 4.5 (N7d).
            CornerRadius::same(t::RADIUS_CHIP + 1),
            t::SUNKEN,
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        if let Some(f) = b.fill {
            let w = (rect.width() - 2.0) * f.clamp(0.0, 1.0);
            if w > 0.0 {
                p.rect_filled(
                    Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(w, rect.height() - 2.0)),
                    CornerRadius::same(t::RADIUS_CHIP + 1),
                    b.color.gamma_multiply(0.3),
                );
            }
        }
        let fg = if b.automated && !b.overridden {
            t::AUTO_LINE
        } else {
            t::MUTED
        };
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            b.text,
            t::tiny_mono(),
            fg,
        );
    }
    (resp, turn)
}

/// Performance Impact's steps: a strip's share of the audio deadline, each bar about doubling
/// the last (cpumeter.js IMPACT_STEPS).
pub const IMPACT_STEPS: [f32; 5] = [0.005, 0.02, 0.05, 0.1, 0.2];

/// How many of the bars a load lights (cpumeter.js impactBars).
pub fn impact_bars(v: f32) -> usize {
    IMPACT_STEPS.iter().filter(|s| v >= **s).count()
}

/// A load as a percentage (cpumeter.js cpuText).
pub fn cpu_text(v: f32) -> String {
    if v.is_nan() || v <= 0.0 {
        "0%".into()
    } else if v < 0.01 {
        "<1%".into()
    } else {
        format!("{}%", (v * 100.0).round())
    }
}

/// Performance Impact in `rect`: the bars lit by `load`; AccessKit reads it as a meter.
pub fn impact(ui: &mut Ui, rect: Rect, id: Id, load: f32) {
    let resp = ui.interact(rect, id, Sense::hover());
    let n = impact_bars(load);
    let text = cpu_text(load);
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Meter, true, "Performance Impact");
        i.value = Some(n as f64);
        i.current_text_value = Some(format!("{n} of {} bars, {text}", IMPACT_STEPS.len()));
        i
    });
    crate::widgets::hover_text(resp, || {
        format!("Performance Impact: {text} of the audio deadline")
    });
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    let k = IMPACT_STEPS.len() as f32;
    let w = (rect.width() - (k - 1.0) * 2.0) / k;
    for i in 0..IMPACT_STEPS.len() {
        let r = Rect::from_min_size(
            pos2(rect.min.x + i as f32 * (w + 2.0), rect.min.y),
            vec2(w, rect.height()),
        );
        let c = if i < n {
            if i >= 4 {
                t::RECORD
            } else if i >= 3 {
                t::MONITOR
            } else {
                t::ACCENT
            }
        } else {
            t::PANEL_2
        };
        p.rect_filled(r, CornerRadius::same(1), c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_law_goes_both_ways_as_the_page_s() {
        assert_eq!(fader_pos(-70.0), 0.0);
        assert_eq!(fader_pos(6.0), 1.0);
        assert!((fader_pos(0.0) - 0.841).abs() < 0.01, "{}", fader_pos(0.0));
        assert!((fader_pos(-12.0) - 0.596).abs() < 0.01);
        assert!((fader_pos(-48.0) - 0.211).abs() < 0.01);
        for db in [-60.0, -24.0, -6.0, 0.0, 3.0] {
            assert!((fader_db(fader_pos(db)) - db).abs() < 1e-9, "{db}");
        }
        assert_eq!(fader_db(0.0), -70.0);
        assert_eq!(fader_db(2.0), FADER_MAX_DB);
        assert_eq!(meter_pos(0.0), fader_pos(0.0) as f32);
        assert_eq!(meter_pos(meter::FLOOR_DB), 0.0);
    }

    #[test]
    fn the_average_lags_the_peak() {
        let mut l = Level::default();
        l.feed(1.0, None, 0.016);
        assert_eq!(l.peak.level, 0.0);
        assert!(l.average() < -10.0, "{}", l.average());
        for _ in 0..60 {
            l.feed(1.0, None, 0.016);
        }
        assert!(l.average() > -1.0);
        for _ in 0..400 {
            l.feed(0.0, None, 0.05);
        }
        assert!(!l.moving());
    }

    #[test]
    fn the_body_shows_the_true_power_where_the_engine_measures_it() {
        // A sine at full scale peaks at 1 and has an RMS of 1/sqrt 2: -3 dB.
        let mut l = Level::default();
        for _ in 0..200 {
            l.feed(1.0, Some(0.5), 0.016);
        }
        assert!((l.average() + 3.01).abs() < 0.05, "{}", l.average());
        assert!(l.peak.level > -0.5);
        // Peaks only (the browser's engine): the peak's square stands in.
        let mut e = Level::default();
        for _ in 0..200 {
            e.feed(1.0, None, 0.016);
        }
        assert!(e.average() > -0.1, "{}", e.average());
        // A lane the engine reported no power for is silent, whatever its peak.
        let mut q = Level::default();
        for _ in 0..200 {
            q.feed(0.5, Some(f32::NAN), 0.016);
        }
        assert!(q.average() <= meter::FLOOR_DB + 0.1, "{}", q.average());
    }

    #[test]
    fn impact_lights_a_bar_per_step() {
        assert_eq!(impact_bars(0.0), 0);
        assert_eq!(impact_bars(0.005), 1);
        assert_eq!(impact_bars(0.06), 3);
        assert_eq!(impact_bars(1.0), 5);
        assert_eq!(cpu_text(0.004), "<1%");
        assert_eq!(cpu_text(0.256), "26%");
    }
}
