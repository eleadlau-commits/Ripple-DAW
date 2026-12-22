//! The controls a device card is made of, reusable anywhere (E restyles them in one place:
//! they draw with the tokens only): a labelled knob ([`param_knob`]: its name above, its value
//! with its unit below), a slider for whole numbers ([`slider`]), an on/off switch
//! ([`switch`]) and a menu's chip ([`menu_chip`], whose menu is Ripple's own). Each has an
//! AccessKit name; knobs and sliders turn as `knob.rs` says (drag, Shift finer, double-click
//! resets, the arrows once clicked) and answer a [`Turn`].

use egui::{pos2, vec2, Align2, CornerRadius, Id, Rect, Response, Role, Sense, Stroke, Ui};
use egui::{StrokeKind, WidgetInfo};

pub use crate::knob::Turn;
use crate::knob::{self, Knob};
use crate::tokens as t;

/// A cell's size on a card: a knob with its name and value.
pub const CELL: egui::Vec2 = egui::Vec2::new(58.0, 60.0);
/// The knob's diameter in a cell.
pub const KNOB_D: f32 = 28.0;

/// What a labelled control shows.
pub struct Cell<'a> {
    /// Its AccessKit name ("Chorus: Rate").
    pub name: &'a str,
    /// Its label on the card ("Rate").
    pub label: &'a str,
    /// Its place along its travel, 0..1, and where a double-click puts it.
    pub norm: f64,
    pub reset: f64,
    /// Its readout ("1.20 kHz").
    pub text: &'a str,
    /// An arrow key's step along the travel (a slider's; a knob's is a hundredth).
    pub step: f64,
    pub automated: bool,
    pub overridden: bool,
    pub enabled: bool,
}

/// One line of text cut to `width` with an ellipsis (no clip rect of its own: a card's labels
/// stay in one draw call).
pub fn elided(
    ui: &Ui,
    text: &str,
    width: f32,
    color: egui::Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), t::small(), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

fn label(ui: &Ui, rect: Rect, text: &str, color: egui::Color32) {
    let galley = elided(ui, text, rect.width(), color);
    ui.painter().galley(
        pos2(rect.center().x - galley.size().x / 2.0, rect.min.y),
        galley,
        color,
    );
}

/// A knob in its cell at `rect`: the label above, the value below.
pub fn param_knob(ui: &mut Ui, rect: Rect, id: Id, c: &Cell<'_>) -> (Response, Turn) {
    label(
        ui,
        Rect::from_min_size(rect.min, vec2(rect.width(), 12.0)),
        c.label,
        t::MUTED,
    );
    let centre = pos2(rect.center().x, rect.min.y + 14.0 + KNOB_D / 2.0);
    let k = Knob {
        name: c.name,
        value: c.norm,
        min: 0.0,
        max: 1.0,
        reset: c.reset,
        per_point: 1.0 / 200.0,
        sideways: false,
        centred: false,
        text: c.text.to_string(),
        automated: c.automated,
        overridden: c.overridden,
    };
    let kr = Rect::from_center_size(centre, vec2(KNOB_D, KNOB_D));
    let (resp, turn) = knob::knob(ui, kr, id, &k, c.enabled);
    let color = if resp.has_focus() { t::ACCENT } else { t::TEXT };
    label(
        ui,
        Rect::from_min_size(
            pos2(rect.min.x, rect.min.y + 16.0 + KNOB_D),
            vec2(rect.width(), 12.0),
        ),
        c.text,
        color,
    );
    (resp, turn)
}

/// A slider in its cell (whole numbers: Live's number boxes): drag sideways or up, Shift
/// finer, double-click resets, the arrows once clicked.
pub fn slider(ui: &mut Ui, rect: Rect, id: Id, c: &Cell<'_>) -> (Response, Turn) {
    label(
        ui,
        Rect::from_min_size(rect.min, vec2(rect.width(), 12.0)),
        c.label,
        t::MUTED,
    );
    let bar = Rect::from_min_size(
        pos2(rect.min.x + 4.0, rect.min.y + 18.0),
        vec2(rect.width() - 8.0, 18.0),
    );
    let resp = ui.interact(bar, id, Sense::click_and_drag());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Slider, c.enabled, c.name);
        i.value = Some(c.norm);
        i.current_text_value = Some(c.text.to_string());
        i
    });
    let resp = resp.on_hover_ui(|ui| {
        ui.label(format!(
            "{}: {} (drag, Shift finer; double-click resets)",
            c.name, c.text
        ));
    });
    let mut turn = Turn::None;
    let start_id = id.with("start");
    if c.enabled {
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(start_id, c.norm));
        }
        if resp.drag_started() || resp.clicked() {
            resp.request_focus();
        }
        if resp.dragged() {
            let start: f64 = ui.data(|d| d.get_temp(start_id)).unwrap_or(c.norm);
            let (d, fine) = ui.input(|i| {
                let d = match (i.pointer.interact_pos(), i.pointer.press_origin()) {
                    (Some(p), Some(o)) => p - o,
                    _ => egui::Vec2::ZERO,
                };
                (d, i.modifiers.shift)
            });
            let per = if fine { 1.0 / 1000.0 } else { 1.0 / 100.0 };
            let v = (start + (d.x - d.y) as f64 * per).clamp(0.0, 1.0);
            if v != c.norm {
                turn = Turn::Moved(v);
            }
        }
        if resp.drag_stopped() {
            turn = match turn {
                Turn::Moved(v) => Turn::Done(v),
                _ => Turn::Done(c.norm),
            };
        }
        if resp.double_clicked() {
            turn = Turn::Done(c.reset);
        }
        if let Some(v) = knob::arrow_keys(ui, &resp, c.norm, c.step, false) {
            turn = Turn::Done(v.clamp(0.0, 1.0));
        }
    }
    if ui.is_rect_visible(bar) {
        let p = ui.painter();
        let ring = if c.overridden {
            t::AUTO_OVERRIDDEN
        } else if c.automated {
            t::AUTO_LINE
        } else if resp.has_focus() {
            t::ACCENT
        } else if resp.hovered() {
            t::LINE_HOVER
        } else {
            t::LINE
        };
        p.rect(
            bar,
            CornerRadius::same(t::RADIUS_CHIP),
            t::SUNKEN,
            Stroke::new(1.0, ring),
            StrokeKind::Inside,
        );
        let fill = Rect::from_min_size(
            bar.min,
            vec2(bar.width() * c.norm.clamp(0.0, 1.0) as f32, bar.height()),
        );
        p.rect_filled(
            fill.shrink(2.0),
            CornerRadius::same(2),
            t::ACCENT.gamma_multiply(0.35),
        );
        p.text(
            bar.center(),
            Align2::CENTER_CENTER,
            c.text,
            t::small(),
            t::TEXT,
        );
    }
    (resp, turn)
}

/// An on/off switch (a small lit square): a click flips it.
pub fn switch(ui: &mut Ui, rect: Rect, id: Id, name: &str, on: bool, enabled: bool) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, name));
    let resp = resp.on_hover_ui(|ui| {
        ui.label(format!("{name}: {}", if on { "on" } else { "off" }));
    });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if on { t::ACCENT } else { t::PANEL_2 };
        let line = if resp.hovered() {
            t::LINE_HOVER
        } else {
            t::LINE
        };
        p.rect(
            rect,
            CornerRadius::same(t::RADIUS_CHIP),
            fill,
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
    }
    resp
}

/// A labelled switch in a cell: the label above, the switch and "On"/"Off" below.
pub fn switch_cell(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    name: &str,
    text: &str,
    on: bool,
    enabled: bool,
) -> Response {
    label(
        ui,
        Rect::from_min_size(rect.min, vec2(rect.width(), 12.0)),
        text,
        t::MUTED,
    );
    let r = Rect::from_center_size(pos2(rect.center().x, rect.min.y + 27.0), vec2(26.0, 16.0));
    let resp = switch(ui, r, id, name, on, enabled);
    label(
        ui,
        Rect::from_min_size(
            pos2(rect.min.x, rect.min.y + 40.0),
            vec2(rect.width(), 12.0),
        ),
        if on { "On" } else { "Off" },
        if on { t::TEXT } else { t::QUIET },
    );
    resp
}

/// A menu's chip: its value with a ▾ (the caller opens Ripple's menu on a click).
pub fn menu_chip(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    name: &str,
    text: &str,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, id, sense);
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::ComboBox, enabled, name);
        i.current_text_value = Some(text.to_string());
        i
    });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let line = if resp.hovered() {
            t::LINE_HOVER
        } else {
            t::LINE
        };
        p.rect(
            rect,
            CornerRadius::same(t::RADIUS_CHIP),
            t::PANEL_2,
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        let g = elided(ui, text, rect.width() - 16.0, t::TEXT);
        p.galley(
            pos2(rect.min.x + 4.0, rect.center().y - g.size().y / 2.0),
            g,
            t::TEXT,
        );
        caret(p, pos2(rect.max.x - 7.0, rect.center().y), t::MUTED);
    }
    resp
}

/// A small ▾, drawn (the fonts have no such glyph).
pub fn caret(p: &egui::Painter, c: egui::Pos2, color: egui::Color32) {
    p.add(egui::Shape::convex_polygon(
        vec![
            c + vec2(-3.5, -1.5),
            c + vec2(3.5, -1.5),
            c + vec2(0.0, 2.5),
        ],
        color,
        Stroke::NONE,
    ));
}

/// A menu in a cell: the label above, the chip below.
pub fn menu_cell(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    name: &str,
    label_text: &str,
    text: &str,
    enabled: bool,
) -> Response {
    label(
        ui,
        Rect::from_min_size(rect.min, vec2(rect.width(), 12.0)),
        label_text,
        t::MUTED,
    );
    let r = Rect::from_min_size(
        pos2(rect.min.x + 2.0, rect.min.y + 18.0),
        vec2(rect.width() - 4.0, 18.0),
    );
    menu_chip(ui, r, id, name, text, enabled)
}

/// A small button on a card's head: its AccessKit name and what it shows: `×`, `‹`, `›` and
/// `+` drawn as lines, a word ending in ` ▾` with a caret, any other text as it is.
pub fn head_button(ui: &mut Ui, rect: Rect, id: Id, name: &str, glyph: &str, on: bool) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let resp = resp.on_hover_text(name);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if resp.hovered() || on {
            p.rect_filled(rect, CornerRadius::same(t::RADIUS_CHIP), t::PANEL_2);
        }
        let c = if on {
            t::ACCENT
        } else if resp.hovered() {
            t::TEXT
        } else {
            t::MUTED
        };
        let m = rect.center();
        let st = Stroke::new(1.4, c);
        match glyph {
            "×" => {
                p.line_segment([m + vec2(-3.5, -3.5), m + vec2(3.5, 3.5)], st);
                p.line_segment([m + vec2(-3.5, 3.5), m + vec2(3.5, -3.5)], st);
            }
            "+" => {
                p.line_segment([m + vec2(-5.0, 0.0), m + vec2(5.0, 0.0)], st);
                p.line_segment([m + vec2(0.0, -5.0), m + vec2(0.0, 5.0)], st);
            }
            "‹" | "›" => {
                let d = if glyph == "‹" { 1.0 } else { -1.0 };
                p.add(egui::Shape::line(
                    vec![
                        m + vec2(d * 2.0, -4.0),
                        m + vec2(-d * 2.0, 0.0),
                        m + vec2(d * 2.0, 4.0),
                    ],
                    st,
                ));
            }
            g => match g.strip_suffix(" ▾") {
                Some(word) => {
                    p.text(
                        pos2(rect.min.x + 4.0, m.y),
                        Align2::LEFT_CENTER,
                        word,
                        t::small(),
                        c,
                    );
                    caret(p, pos2(rect.max.x - 7.0, m.y), c);
                }
                None => {
                    p.text(m, Align2::CENTER_CENTER, g, t::small(), c);
                }
            },
        }
    }
    resp
}
