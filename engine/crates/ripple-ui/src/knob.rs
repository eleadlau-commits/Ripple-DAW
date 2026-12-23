//! A small knob (the page's knob.js): drag up or down to turn it (sideways for a pan knob),
//! Shift for finer steps, double-click to reset; clicked, it has the keys: the arrows turn it a
//! hundredth of its range (Shift: a thousandth). Its value in the tooltip and for AccessKit (a
//! slider). Drawn with the tokens only, so it is restyled in one place.

use egui::{pos2, Id, Rect, Response, Role, Sense, Shape, Stroke, Ui, WidgetInfo};

use crate::tokens as t;

/// What a knob is.
#[derive(Clone, Debug)]
pub struct Knob<'a> {
    /// Its AccessKit name ("Volume").
    pub name: &'a str,
    /// Its value in the units it is turned in (dB, -50..50 for pan).
    pub value: f64,
    pub min: f64,
    pub max: f64,
    /// What a double-click sets.
    pub reset: f64,
    /// Units a point of drag moves it (Shift: a tenth).
    pub per_point: f64,
    /// Turned sideways (pan) rather than up and down.
    pub sideways: bool,
    /// Drawn from the middle (pan) rather than from the left.
    pub centred: bool,
    /// Its value as read out ("-6.0 dB", "25L").
    pub text: String,
    /// Automation moves it: ringed (greyed when overridden by hand).
    pub automated: bool,
    pub overridden: bool,
}

/// What a frame's pointer did to a knob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    None,
    /// Turned to a value (still held).
    Moved(f64),
    /// Let go at a value (a drag's end, or a double-click's reset).
    Done(f64),
}

/// Draws a knob in `rect` and reads the pointer on it.
pub fn knob(ui: &mut Ui, rect: Rect, id: Id, k: &Knob<'_>, enabled: bool) -> (Response, Turn) {
    let (resp, turn) = control(ui, rect, id, k, enabled);
    paint_knob(ui, rect, &resp, k);
    (resp, turn)
}

/// A knob drawn as the page's value box (N7e: the track heads' volume and pan, `.knob` in
/// lite.css): its value as text in a sunken chip, turned the same way (drag up or down, or
/// sideways for pan; Shift finer; double-click resets; the arrows once clicked).
pub fn field(ui: &mut Ui, rect: Rect, id: Id, k: &Knob<'_>, enabled: bool) -> (Response, Turn) {
    let (resp, turn) = control(ui, rect, id, k, enabled);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(if k.sideways {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hot = resp.hovered() || resp.dragged() || resp.has_focus();
        let edge = if k.overridden {
            t::AUTO_OVERRIDDEN
        } else if k.automated {
            t::AUTO_LINE
        } else if hot {
            t::LINE_HOVER
        } else {
            t::LINE
        };
        p.rect(
            rect.shrink(0.5),
            egui::CornerRadius::same(t::RADIUS_CHIP),
            t::SUNKEN,
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            &k.text,
            t::mono_small(),
            if hot { t::TEXT } else { t::MUTED },
        );
    }
    (resp, turn)
}

/// A knob's response and what the pointer and keys did to it (drawn by the caller).
fn control(ui: &mut Ui, rect: Rect, id: Id, k: &Knob<'_>, enabled: bool) -> (Response, Turn) {
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Slider, enabled, k.name);
        i.value = Some(k.value);
        i.current_text_value = Some(k.text.clone());
        i
    });
    let resp = resp.on_hover_ui(|ui| {
        ui.label(format!("{}: {}", k.name, k.text));
    });
    let mut turn = Turn::None;
    let start_id = id.with("start");
    if enabled {
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(start_id, k.value));
        }
        if resp.drag_started() || resp.clicked() {
            resp.request_focus();
        }
        if let Some(v) = arrow_keys(ui, &resp, k.value, (k.max - k.min) / 100.0, k.sideways) {
            let v = v.clamp(k.min, k.max);
            if v != k.value {
                turn = Turn::Done(v);
            }
        }
        if resp.dragged() {
            let start: f64 = ui.data(|d| d.get_temp(start_id)).unwrap_or(k.value);
            let (delta, fine) = ui.input(|i| {
                let d = match (i.pointer.interact_pos(), i.pointer.press_origin()) {
                    (Some(p), Some(o)) => p - o,
                    _ => egui::Vec2::ZERO,
                };
                (d, i.modifiers.shift)
            });
            let pts = if k.sideways { delta.x } else { -delta.y } as f64;
            let step = if fine {
                k.per_point / 10.0
            } else {
                k.per_point
            };
            let v = (start + pts * step).clamp(k.min, k.max);
            if v != k.value {
                turn = Turn::Moved(v);
            }
        }
        if resp.drag_stopped() {
            let start: f64 = ui.data(|d| d.get_temp(start_id)).unwrap_or(k.value);
            if let Turn::Moved(v) = turn {
                turn = Turn::Done(v);
            } else if start != k.value {
                turn = Turn::Done(k.value);
            }
        }
        if resp.double_clicked() {
            turn = Turn::Done(k.reset);
        }
    }
    (resp, turn)
}

fn paint_knob(ui: &mut Ui, rect: Rect, resp: &Response, k: &Knob<'_>) {
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let c = rect.center();
        let r = rect.width().min(rect.height()) / 2.0 - 1.0;
        let ring = if k.overridden {
            t::AUTO_OVERRIDDEN
        } else if k.automated {
            t::AUTO_LINE
        } else if resp.hovered() || resp.dragged() {
            t::LINE_HOVER
        } else {
            t::LINE
        };
        p.circle(c, r, t::PANEL_2, Stroke::new(1.0, ring));
        // The arc from its start (the left, or the top for a centred knob) to the value.
        let start = 0.75 * std::f32::consts::PI;
        let sweep = 1.5 * std::f32::consts::PI;
        let u = ((k.value - k.min) / (k.max - k.min)).clamp(0.0, 1.0) as f32;
        let from: f32 = if k.centred { 0.5 } else { 0.0 };
        let (a0, a1) = (start + sweep * from.min(u), start + sweep * from.max(u));
        let n = (((a1 - a0) / 0.35).ceil() as usize).max(1);
        let arc: Vec<egui::Pos2> = (0..=n)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f32 / n as f32;
                pos2(c.x + (r - 2.0) * a.cos(), c.y + (r - 2.0) * a.sin())
            })
            .collect();
        p.add(Shape::line(arc, Stroke::new(2.0, t::ACCENT)));
        let a = start + sweep * u;
        p.line_segment(
            [
                c,
                pos2(c.x + (r - 2.0) * a.cos(), c.y + (r - 2.0) * a.sin()),
            ],
            Stroke::new(1.5, t::TEXT),
        );
    }
}

/// Where the context remembers which widget's arrows these are (a focused knob or slider).
fn keys_id() -> Id {
    Id::unique("ripple-knob-keys")
}

/// A focused control's arrow keys: `value` moved by `step` (Shift: a tenth of it) for each,
/// the presses taken out of the input (the Workspace's arrows, egui's focus moves). Up and
/// Right turn it up (`sideways`: only Left and Right).
pub fn arrow_keys(
    ui: &mut Ui,
    resp: &Response,
    value: f64,
    step: f64,
    sideways: bool,
) -> Option<f64> {
    if !resp.has_focus() {
        return None;
    }
    let id = resp.id;
    ui.data_mut(|d| d.insert_temp(keys_id(), id));
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
    let mut v = value;
    let mut moved = false;
    ui.input_mut(|i| {
        let fine = i.modifiers.shift;
        let s = if fine { step / 10.0 } else { step };
        for (key, by) in [
            (egui::Key::ArrowUp, 1.0),
            (egui::Key::ArrowRight, 1.0),
            (egui::Key::ArrowDown, -1.0),
            (egui::Key::ArrowLeft, -1.0),
        ] {
            if sideways && matches!(key, egui::Key::ArrowUp | egui::Key::ArrowDown) {
                continue;
            }
            for m in [egui::Modifiers::NONE, egui::Modifiers::SHIFT] {
                while i.consume_key(m, key) {
                    v += by * s;
                    moved = true;
                }
            }
        }
    });
    moved.then_some(v)
}

/// Whether a knob or slider has the keys (the Workspace leaves the arrows to it).
pub fn has_keys(ctx: &egui::Context) -> bool {
    let id: Option<Id> = ctx.data(|d| d.get_temp(keys_id()));
    id.is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
}

/// lite.js toDb: linear gain to dB (-70 for silence).
pub fn to_db(g: f64) -> f64 {
    if g <= 0.0 {
        -70.0
    } else {
        (20.0 * g.log10()).max(-70.0)
    }
}

/// lite.js fromDb: dB to linear gain (-70 and below is silence).
pub fn from_db(db: f64) -> f64 {
    if db <= -70.0 {
        0.0
    } else {
        10f64.powf(db / 20.0)
    }
}

/// The volume knob's readout (the page's dbText).
pub fn db_text(db: f64) -> String {
    if db <= -70.0 {
        "-inf dB".into()
    } else {
        format!("{}{db:.1} dB", if db > 0.0 { "+" } else { "" })
    }
}

/// The pan knob's readout, -50..50 (the page's panText).
pub fn pan_text(p: f64) -> String {
    if p.abs() < 0.5 {
        "C".into()
    } else {
        format!("{}{}", if p < 0.0 { "L" } else { "R" }, p.abs().round())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibels_go_both_ways() {
        assert_eq!(to_db(1.0), 0.0);
        assert_eq!(to_db(0.0), -70.0);
        assert!((from_db(-6.0) - 0.501187).abs() < 1e-6);
        assert_eq!(from_db(-70.0), 0.0);
        assert_eq!(db_text(-70.0), "-inf dB");
        assert_eq!(pan_text(-12.4), "L12");
        assert_eq!(db_text(3.0), "+3.0 dB");
        assert_eq!(pan_text(0.2), "C");
    }
}
