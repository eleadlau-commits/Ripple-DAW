//! Level meters: the master's in the transport bar. Peaks (linear) come from the engine as
//! held since the last read; the meter rises at once, falls at [`FALL_DB_PER_S`], holds its
//! highest for [`HOLD_S`], and draws on a dB scale from [`FLOOR_DB`] to 0 dB.

use crate::tokens as t;
use egui::{CornerRadius, Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo};

/// The bottom of the scale.
pub const FLOOR_DB: f32 = -60.0;
/// How fast a meter falls after a peak.
pub const FALL_DB_PER_S: f32 = 24.0;
/// How long the peak tick stays.
pub const HOLD_S: f32 = 1.5;

/// Linear amplitude in dB (the floor for silence).
pub fn db(x: f32) -> f32 {
    if x > 0.0 {
        (20.0 * x.log10()).max(FLOOR_DB)
    } else {
        FLOOR_DB
    }
}

/// Where `db` sits on the meter, 0..1.
pub fn fraction(db: f32) -> f32 {
    ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

/// One channel's ballistics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// Shown, dB.
    pub level: f32,
    /// The peak tick, dB, and how long it has held.
    pub peak: f32,
    held: f32,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            level: FLOOR_DB,
            peak: FLOOR_DB,
            held: 0.0,
        }
    }
}

impl Channel {
    /// A new peak (linear, since the last read), `dt` seconds after the last.
    pub fn feed(&mut self, peak: f32, dt: f32) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let p = db(peak);
        self.level = p.max(self.level - FALL_DB_PER_S * dt).max(FLOOR_DB);
        self.held += dt;
        if p >= self.peak || self.held > HOLD_S {
            self.peak = p.max(self.level);
            self.held = 0.0;
        }
    }
    /// Whether it still moves (asks for frames until it has fallen).
    pub fn moving(&self) -> bool {
        self.level > FLOOR_DB || self.peak > FLOOR_DB
    }
}

/// The master's two channels, and the loudest seen since the song was opened or played (what
/// a test, or a glance, reads).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stereo {
    pub left: Channel,
    pub right: Channel,
    /// The highest peak fed (linear) since [`Stereo::reset_heard`].
    pub heard: f32,
}

impl Stereo {
    pub fn feed(&mut self, peaks: [f32; 2], dt: f32) {
        self.left.feed(peaks[0], dt);
        self.right.feed(peaks[1], dt);
        self.heard = self.heard.max(peaks[0]).max(peaks[1]);
    }
    pub fn reset_heard(&mut self) {
        self.heard = 0.0;
    }
    pub fn moving(&self) -> bool {
        self.left.moving() || self.right.moving()
    }
    /// The louder channel, dB.
    pub fn level(&self) -> f32 {
        self.left.level.max(self.right.level)
    }
}

/// The colour at a point of the scale: the accent, then yellow near 0 dB, red at it.
fn colour_at(db: f32) -> egui::Color32 {
    if db >= -0.5 {
        t::RECORD
    } else if db >= -6.0 {
        t::MUTE
    } else {
        t::ACCENT
    }
}

/// A stereo meter `size` wide: two bars, their peak ticks; AccessKit reads it as a meter named
/// `name`, its value the louder channel in dB.
pub fn stereo_meter(ui: &mut Ui, name: &str, m: &Stereo, size: Vec2) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let level = m.level();
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Meter, true, name);
        info.value = Some(level as f64);
        info.current_text_value = Some(if level <= FLOOR_DB {
            "silent".into()
        } else {
            format!("{level:.1} dB")
        });
        info
    });
    let resp = resp.on_hover_text(format!(
        "{name}: peak {}",
        if m.left.peak.max(m.right.peak) <= FLOOR_DB {
            "silent".to_string()
        } else {
            format!("{:.1} dB", m.left.peak.max(m.right.peak))
        }
    ));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), t::PANEL_2);
    let gap = 2.0;
    let bar_h = (rect.height() - gap) / 2.0;
    for (i, c) in [m.left, m.right].iter().enumerate() {
        let top = rect.min.y + i as f32 * (bar_h + gap);
        let w = rect.width() * fraction(c.level);
        if w > 0.0 {
            p.rect_filled(
                Rect::from_min_size(egui::pos2(rect.min.x, top), Vec2::new(w, bar_h)),
                CornerRadius::same(2),
                colour_at(c.level),
            );
        }
        if c.peak > FLOOR_DB {
            let x = rect.min.x + rect.width() * fraction(c.peak);
            p.rect_filled(
                Rect::from_min_size(egui::pos2(x - 1.5, top), Vec2::new(1.5, bar_h)),
                CornerRadius::ZERO,
                colour_at(c.peak),
            );
        }
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_and_the_scale() {
        assert_eq!(db(1.0), 0.0);
        assert!((db(0.5) + 6.0206).abs() < 1e-3);
        assert_eq!(db(0.0), FLOOR_DB);
        assert_eq!(db(1e-9), FLOOR_DB);
        assert_eq!(fraction(0.0), 1.0);
        assert_eq!(fraction(FLOOR_DB), 0.0);
        assert_eq!(fraction(-30.0), 0.5);
        assert_eq!(fraction(6.0), 1.0);
    }

    #[test]
    fn a_meter_rises_at_once_falls_slowly_and_holds_its_peak() {
        let mut c = Channel::default();
        c.feed(1.0, 0.016);
        assert_eq!(c.level, 0.0);
        assert_eq!(c.peak, 0.0);
        c.feed(0.0, 0.5);
        assert!((c.level + FALL_DB_PER_S * 0.5).abs() < 1e-4);
        assert_eq!(c.peak, 0.0, "the peak holds");
        c.feed(0.0, HOLD_S);
        assert!(c.peak < 0.0, "then lets go");
        for _ in 0..200 {
            c.feed(0.0, 0.05);
        }
        assert_eq!(c.level, FLOOR_DB);
        assert!(!c.moving());
        let mut s = Stereo::default();
        s.feed([0.25, 0.5], 0.016);
        assert_eq!(s.heard, 0.5);
        assert!((s.level() - db(0.5)).abs() < 1e-5);
        s.reset_heard();
        assert_eq!(s.heard, 0.0);
    }
}
