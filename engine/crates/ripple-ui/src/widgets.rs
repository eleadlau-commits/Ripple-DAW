//! The controls a device card is made of, reusable anywhere (E restyles them in one place:
//! they draw with the tokens only): a labelled knob ([`param_knob`] in a card's cell, or
//! [`knob_cell`] in a layout: its name above, its value with its unit below), a slider for
//! whole numbers ([`slider`]), an on/off switch ([`switch`]), a menu's chip ([`menu_chip`],
//! whose menu is Ripple's own, `arrange::menus`), a head's small button ([`head_button`]), a
//! text chip ([`button`], [`toggle`]: M, S, a zone tab), a card's frame with its title
//! ([`card`]) and a zone bar ([`zone_bar`]: a rack chain's key, velocity or chain-select
//! zone). Each has an AccessKit name; knobs and sliders turn as `knob.rs` says (drag, Shift
//! finer, double-click resets, the arrows once clicked) and answer a [`Turn`].

use egui::{pos2, vec2, Align2, CornerRadius, Id, Rect, Response, Role, Sense, Stroke, Ui};
use egui::{Color32, StrokeKind, WidgetInfo};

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
    /// A rack's macro moves it: ringed in the monitor colour.
    pub mapped: bool,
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
    knob_in(ui, rect, id, c.label, &k, c.enabled, c.mapped)
}

/// Any knob in a cell at `rect` (in its own units): `label` above, its text below, ringed when
/// a macro maps it.
fn knob_in(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    label_text: &str,
    k: &Knob<'_>,
    enabled: bool,
    mapped: bool,
) -> (Response, Turn) {
    label(
        ui,
        Rect::from_min_size(rect.min, vec2(rect.width(), 12.0)),
        label_text,
        t::MUTED,
    );
    let centre = pos2(rect.center().x, rect.min.y + 14.0 + KNOB_D / 2.0);
    let kr = Rect::from_center_size(centre, vec2(KNOB_D, KNOB_D));
    let (resp, turn) = knob::knob(ui, kr, id, k, enabled);
    if mapped {
        ui.painter()
            .circle_stroke(centre, KNOB_D / 2.0 + 2.5, Stroke::new(1.5, t::MONITOR));
    }
    let color = if resp.has_focus() { t::ACCENT } else { t::TEXT };
    label(
        ui,
        Rect::from_min_size(
            pos2(rect.min.x, rect.min.y + 16.0 + KNOB_D),
            vec2(rect.width(), 12.0),
        ),
        &k.text,
        color,
    );
    (resp, turn)
}

/// What a knob laid out in a row shows ([`knob_cell`]), in its own units.
pub struct KnobSpec<'a> {
    pub label: &'a str,
    /// Its AccessKit name (the label with what it belongs to).
    pub name: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub reset: f64,
    pub text: String,
    pub sideways: bool,
    pub centred: bool,
    /// A macro moves it: ringed.
    pub mapped: bool,
    /// Its value as read out while it is turned (else `text`).
    pub fmt: Option<&'a dyn Fn(f64) -> String>,
    /// Automation moves it (and, overridden by hand, greyed until re-enabled).
    pub automated: bool,
    pub overridden: bool,
}

impl<'a> KnobSpec<'a> {
    pub fn new(label: &'a str, name: String, value: f64, (min, max): (f64, f64)) -> Self {
        KnobSpec {
            label,
            name,
            value,
            min,
            max,
            reset: min,
            text: format!("{value:.2}"),
            sideways: false,
            centred: false,
            mapped: false,
            fmt: None,
            automated: false,
            overridden: false,
        }
    }
}

/// A knob in a layout (a rack's macros, a chain's volume): a [`CELL`] allocated, drawn as
/// [`param_knob`]. While it is turned it shows where it is (the song changes only when it is
/// let go).
pub fn knob_cell(ui: &mut Ui, id: Id, k: &KnobSpec<'_>) -> (Response, Turn) {
    let held = id.with("held");
    let value = ui.data(|d| d.get_temp::<f64>(held)).unwrap_or(k.value);
    let text = match (k.fmt, value != k.value) {
        (Some(f), _) => f(value),
        (None, true) => format!("{value:.2}"),
        (None, false) => k.text.clone(),
    };
    let (rect, _) = ui.allocate_exact_size(CELL, Sense::hover());
    let span = (k.max - k.min).abs().max(1e-9);
    let spec = Knob {
        name: &k.name,
        value,
        min: k.min,
        max: k.max,
        reset: k.reset,
        per_point: span / 150.0,
        sideways: k.sideways,
        centred: k.centred,
        text,
        automated: k.automated,
        overridden: k.overridden,
    };
    let (resp, turn) = knob_in(ui, rect, id, k.label, &spec, true, k.mapped);
    match turn {
        Turn::Moved(v) => {
            ui.data_mut(|d| d.insert_temp(held, v));
        }
        _ if !resp.dragged() => {
            ui.data_mut(|d| d.remove::<f64>(held));
        }
        _ => {}
    }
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
            "⇄" => {
                // Two arrows, one each way (hot-swap).
                p.line_segment([m + vec2(-5.0, -2.5), m + vec2(5.0, -2.5)], st);
                p.line_segment([m + vec2(5.0, -2.5), m + vec2(2.5, -5.0)], st);
                p.line_segment([m + vec2(-5.0, 2.5), m + vec2(5.0, 2.5)], st);
                p.line_segment([m + vec2(-5.0, 2.5), m + vec2(-2.5, 5.0)], st);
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

// ---- Laid-out widgets (a rack's chains, the Plug-ins card) ----

/// A vertical rule between parts of a row, as tall as the row is so far (not the space left:
/// a card sized to what it shows stays that size).
pub fn vrule(ui: &mut Ui) {
    let h = ui.min_rect().height().max(16.0);
    let (r, _) = ui.allocate_exact_size(vec2(9.0, h), Sense::hover());
    ui.painter()
        .vline(r.center().x, r.y_range(), Stroke::new(1.0, t::LINE));
}

/// A card: a panel with a title row (an on switch when `on` is some), then `body`. Returns
/// whether the switch was clicked.
pub fn card<R>(
    ui: &mut Ui,
    id: Id,
    title: &str,
    on: Option<bool>,
    body: impl FnOnce(&mut Ui) -> R,
) -> (bool, R) {
    let mut toggled = false;
    let r = egui::Frame::new()
        .fill(t::PANEL)
        .stroke(Stroke::new(1.0, t::LINE))
        .corner_radius(CornerRadius::same(t::RADIUS))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.push_id(id, |ui| {
                ui.horizontal(|ui| {
                    if let Some(on) = on {
                        let (rect, resp) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::click());
                        resp.widget_info(|| {
                            let mut i =
                                WidgetInfo::labeled(Role::CheckBox, true, format!("{title} on"));
                            i.selected = Some(on);
                            i
                        });
                        ui.painter().circle(
                            rect.center(),
                            5.0,
                            if on { t::ACCENT } else { t::PANEL_2 },
                            Stroke::new(1.0, if on { t::ACCENT } else { t::LINE_HOVER }),
                        );
                        toggled = resp.on_hover_text(format!("{title} on or off")).clicked();
                    }
                    ui.label(
                        egui::RichText::new(title)
                            .font(t::body())
                            .strong()
                            .color(if on == Some(false) { t::MUTED } else { t::TEXT }),
                    );
                });
                ui.add_space(4.0);
                body(ui)
            })
            .inner
        });
    (toggled, r.inner)
}

/// A small text button.
pub fn button(ui: &mut Ui, name: &str, text: &str, enabled: bool) -> Response {
    chip(ui, name, text, false, enabled, t::ACCENT)
}

/// A toggle chip (M, S, a zone tab, In app): lit in `color` when `on`.
pub fn toggle(ui: &mut Ui, name: &str, text: &str, on: bool, color: Color32) -> Response {
    chip(ui, name, text, on, true, color)
}

fn chip(ui: &mut Ui, name: &str, text: &str, on: bool, enabled: bool, color: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.into(), t::small(), t::TEXT);
    let size = vec2((galley.size().x + 10.0).max(20.0), 18.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Button, enabled, name);
        i.selected = Some(on);
        i
    });
    resp.ctx
        .accesskit_node_builder(resp.id, |b| b.set_selected(on));
    if ui.is_rect_visible(rect) {
        let (fill, stroke, fg) = if on {
            (color, color, t::ON_ACCENT)
        } else if !enabled {
            (t::PANEL_2, t::LINE, t::QUIET)
        } else if resp.hovered() {
            (t::PANEL_2, t::LINE_HOVER, t::TEXT)
        } else {
            (t::PANEL_2, t::LINE, t::MUTED)
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(t::RADIUS_CHIP),
            fill,
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        p.text(rect.center(), Align2::CENTER_CENTER, text, t::small(), fg);
    }
    resp
}

/// A zone over 0..127 (lite.js zoneRangeOf).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub lo: f64,
    pub hi: f64,
    pub fade_lo: f64,
    pub fade_hi: f64,
}

impl Zone {
    pub fn of(v: Option<&ripple_song::Value>, lo: f64, hi: f64) -> Zone {
        let g = |k: &str, d: f64| {
            v.and_then(|v| v.get(k))
                .and_then(|x| x.as_f64())
                .unwrap_or(d)
        };
        Zone {
            lo: g("lo", lo),
            hi: g("hi", hi),
            fade_lo: g("fadeLo", 0.0),
            fade_hi: g("fadeHi", 0.0),
        }
        .valid()
    }
    /// Whole notes in 0..127, hi ≥ lo, fades within the zone (zoneRangeOf).
    pub fn valid(self) -> Zone {
        let lo = self.lo.round().clamp(0.0, 127.0);
        let hi = self.hi.round().clamp(0.0, 127.0).max(lo);
        Zone {
            lo,
            hi,
            fade_lo: self.fade_lo.round().clamp(0.0, hi - lo),
            fade_hi: self.fade_hi.round().clamp(0.0, hi - lo),
        }
    }
    pub fn to_value(self) -> ripple_song::Value {
        crate::devices::model::obj(vec![
            ("lo", self.lo.into()),
            ("hi", self.hi.into()),
            ("fadeLo", self.fade_lo.into()),
            ("fadeHi", self.fade_hi.into()),
        ])
    }
    /// The zone a drag from `from` to `to` (0..127) makes: near an end moves that end (Shift:
    /// its fade), inside moves the whole zone (racks-ui.js zoneBar).
    pub fn dragged(self, from: f64, to: f64, fade: bool) -> Zone {
        let z = self;
        let near = ((z.hi - z.lo) / 6.0).round().max(2.0);
        let lo_end = (from - z.lo).abs() <= near && from <= (z.lo + z.hi) / 2.0;
        let hi_end = !lo_end && (from - z.hi).abs() <= near;
        let q = if fade && lo_end {
            Zone {
                fade_lo: (to - z.lo).max(0.0),
                ..z
            }
        } else if fade && hi_end {
            Zone {
                fade_hi: (z.hi - to).max(0.0),
                ..z
            }
        } else if lo_end {
            Zone {
                lo: to.min(z.hi),
                ..z
            }
        } else if hi_end {
            Zone {
                hi: to.max(z.lo),
                ..z
            }
        } else {
            let d = (to - from).clamp(-z.lo, 127.0 - z.hi);
            Zone {
                lo: z.lo + d,
                hi: z.hi + d,
                ..z
            }
        };
        q.valid()
    }
}

/// What a zone bar's drag did this frame.
pub enum ZoneTurn {
    None,
    Moved(Zone),
    Done(Zone),
}

/// A zone bar: drag inside to move it, near an end to move that end (Shift: its fade). The
/// chain selector's place marked when `selector` is some.
pub fn zone_bar(ui: &mut Ui, id: Id, name: &str, z: Zone, selector: Option<f64>) -> ZoneTurn {
    let (rect, resp) = ui.allocate_exact_size(vec2(128.0, 14.0), Sense::drag());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Slider, true, name);
        i.current_text_value = Some(format!("{} to {}", z.lo, z.hi));
        i
    });
    let at = |x: f32| {
        (((x - rect.min.x) / rect.width()) * 128.0)
            .floor()
            .clamp(0.0, 127.0) as f64
    };
    let start = id.with("from");
    let mut shown = z;
    let mut turn = ZoneTurn::None;
    if resp.drag_started() {
        if let Some(p) = resp.interact_pointer_pos() {
            ui.data_mut(|d| d.insert_temp(start, at(p.x)));
        }
    }
    if resp.dragged() || resp.drag_stopped() {
        let from: Option<f64> = ui.data(|d| d.get_temp(start));
        let to = ui.input(|i| i.pointer.interact_pos()).map(|p| at(p.x));
        let fade = ui.input(|i| i.modifiers.shift);
        if let (Some(from), Some(to)) = (from, to) {
            shown = z.dragged(from, to, fade);
            turn = if resp.drag_stopped() {
                if shown != z {
                    ZoneTurn::Done(shown)
                } else {
                    ZoneTurn::None
                }
            } else if shown != z {
                ZoneTurn::Moved(shown)
            } else {
                ZoneTurn::None
            };
        }
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(t::RADIUS_CHIP), t::SUNKEN);
        let x = |v: f64| rect.min.x + v as f32 / 128.0 * rect.width();
        let fill = Rect::from_min_max(
            pos2(x(shown.lo), rect.min.y + 2.0),
            pos2(x(shown.hi + 1.0), rect.max.y - 2.0),
        );
        p.rect_filled(fill, CornerRadius::same(2), t::ACCENT.gamma_multiply(0.55));
        // Fades: the ends fade towards the zone's edge.
        if shown.fade_lo > 0.0 {
            let f = Rect::from_min_max(fill.min, pos2(x(shown.lo + shown.fade_lo), fill.max.y));
            p.rect_filled(f, 0, t::SUNKEN.gamma_multiply(0.6));
        }
        if shown.fade_hi > 0.0 {
            let f = Rect::from_min_max(
                pos2(x(shown.hi + 1.0 - shown.fade_hi), fill.min.y),
                fill.max,
            );
            p.rect_filled(f, 0, t::SUNKEN.gamma_multiply(0.6));
        }
        if let Some(s) = selector {
            let sx = x(s + 0.5);
            p.vline(sx, rect.y_range(), Stroke::new(1.5, t::MONITOR));
        }
    }
    turn
}

/// `r.on_hover_text(text())`, the text made only while the pointer is over it (N7d: the
/// mixer's strips formatted every tooltip every frame).
pub fn hover_text(r: egui::Response, text: impl FnOnce() -> String) -> egui::Response {
    if r.contains_pointer() {
        r.on_hover_text(text())
    } else {
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_drag_moves_an_end_its_fade_or_the_whole_zone() {
        let z = Zone {
            lo: 20.0,
            hi: 80.0,
            fade_lo: 0.0,
            fade_hi: 0.0,
        };
        assert_eq!(z.dragged(21.0, 10.0, false).lo, 10.0);
        assert_eq!(z.dragged(79.0, 100.0, false).hi, 100.0);
        let m = z.dragged(50.0, 60.0, false);
        assert_eq!((m.lo, m.hi), (30.0, 90.0));
        // Not past either end of the keyboard.
        let m = z.dragged(50.0, 127.0, false);
        assert_eq!((m.lo, m.hi), (67.0, 127.0));
        assert_eq!(z.dragged(21.0, 30.0, true).fade_lo, 10.0);
        assert_eq!(z.dragged(79.0, 70.0, true).fade_hi, 10.0);
        // An end never passes the other.
        assert_eq!(z.dragged(21.0, 120.0, false).lo, 80.0);
    }
}
