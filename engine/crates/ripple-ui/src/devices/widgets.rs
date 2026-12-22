//! The small widgets the rack and plug-in cards are made of, drawn with the tokens only: a card's
//! frame and title, text buttons and M/S toggles, a labelled knob ([`crate::knob`]), a zone bar
//! (an Instrument or MIDI Effect Rack's key, velocity or chain-select zone) and Ripple's own
//! right-click menu. Each has an AccessKit name.
//!
//! The device panel (ui-devices) brings a widget set of its own; these are the few the racks
//! need, to be merged with it.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Pos2, Rect, Response, Role, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo,
};

use crate::knob::{knob, Knob, Turn};
use crate::tokens as t;

/// Whether `kind` is an instrument that plays a chain (lite.js isPlainInstrument).
pub fn is_instrument(kind: &str) -> bool {
    ripple_song::devices::registry().is_ok_and(|r| r.schema().is_plain(kind))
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

/// What a labelled knob shows.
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
    /// A macro moves it: ringed in the accent.
    pub mapped: bool,
    /// Its value as read out while it is turned (else `text`).
    pub fmt: Option<&'a dyn Fn(f64) -> String>,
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
        }
    }
}

/// A knob with its label above and its value below (the page's `param`). While it is turned it
/// shows where it is (the song changes only when it is let go).
pub fn knob_cell(ui: &mut Ui, id: Id, k: &KnobSpec<'_>) -> (Response, Turn) {
    let held = id.with("held");
    let value = ui.data(|d| d.get_temp::<f64>(held)).unwrap_or(k.value);
    let text = match (k.fmt, value != k.value) {
        (Some(f), _) => f(value),
        (None, true) => format!("{value:.2}"),
        (None, false) => k.text.clone(),
    };
    let w = 54.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, 62.0), Sense::hover());
    let p = ui.painter();
    p.text(
        pos2(rect.center().x, rect.min.y + 6.0),
        Align2::CENTER_CENTER,
        k.label,
        t::small(),
        t::MUTED,
    );
    let kr = Rect::from_center_size(pos2(rect.center().x, rect.min.y + 28.0), vec2(30.0, 30.0));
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
        text: text.clone(),
        automated: false,
        overridden: false,
    };
    let (resp, turn) = knob(ui, kr, id, &spec, true);
    match turn {
        Turn::Moved(v) => {
            ui.data_mut(|d| d.insert_temp(held, v));
        }
        _ if !resp.dragged() => {
            ui.data_mut(|d| d.remove::<f64>(held));
        }
        _ => {}
    }
    if k.mapped {
        ui.painter()
            .circle_stroke(kr.center(), 16.5, Stroke::new(1.5, t::MONITOR));
    }
    ui.painter().text(
        pos2(rect.center().x, rect.max.y - 7.0),
        Align2::CENTER_CENTER,
        &text,
        t::small(),
        t::TEXT,
    );
    (resp, turn)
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
        super::model::obj(vec![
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

// ---- Ripple's own right-click menu ----

/// One line of a menu: an id the card reads back, its label, and a check for toggles.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub id: String,
    pub label: String,
    pub on: Option<bool>,
}

/// An open menu: what it acts on (the card's own words), its items, where.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub what: String,
    pub items: Vec<MenuItem>,
    pub pos: Pos2,
    pub fresh: bool,
}

/// Draws the open menu. The id of the item picked, or None; `close` set when it went away.
pub fn show_menu(ctx: &egui::Context, menu: &mut Menu, close: &mut bool) -> Option<String> {
    let size = vec2(t::MENU_W, menu.items.len() as f32 * t::MENU_ITEM_H + 8.0);
    let screen = ctx.content_rect();
    let pos = pos2(
        menu.pos
            .x
            .min(screen.max.x - size.x - 4.0)
            .max(screen.min.x + 4.0),
        menu.pos
            .y
            .min(screen.max.y - size.y - 4.0)
            .max(screen.min.y + 4.0),
    );
    let mut picked = None;
    let area = egui::Area::new(Id::unique("ripple-device-menu"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
            resp.widget_info(|| WidgetInfo::labeled(Role::Menu, true, "Device menu"));
            let p = ui.painter();
            p.rect(
                rect,
                CornerRadius::same(t::RADIUS_MENU),
                t::PANEL,
                Stroke::new(1.0, t::MENU_LINE),
                StrokeKind::Inside,
            );
            for (i, item) in menu.items.iter().enumerate() {
                let r = Rect::from_min_size(
                    pos2(
                        rect.min.x + 4.0,
                        rect.min.y + 4.0 + i as f32 * t::MENU_ITEM_H,
                    ),
                    vec2(rect.width() - 8.0, t::MENU_ITEM_H),
                );
                let resp = ui.interact(
                    r,
                    Id::unique(("ripple-device-menu-item", i)),
                    Sense::click(),
                );
                resp.widget_info(|| {
                    let role = if item.on.is_some() {
                        Role::MenuItemCheckBox
                    } else {
                        Role::MenuItem
                    };
                    let mut w = WidgetInfo::labeled(role, true, &item.label);
                    w.selected = item.on;
                    w
                });
                let p = ui.painter();
                if resp.hovered() {
                    p.rect_filled(r, CornerRadius::same(t::RADIUS_CHIP), t::PANEL_2);
                }
                if item.on == Some(true) {
                    let c = pos2(r.min.x + 11.0, r.center().y);
                    p.add(egui::Shape::line(
                        vec![
                            c + vec2(-4.0, 0.0),
                            c + vec2(-1.0, 3.0),
                            c + vec2(4.0, -3.5),
                        ],
                        Stroke::new(1.5, t::ACCENT),
                    ));
                }
                p.text(
                    pos2(r.min.x + 22.0, r.center().y),
                    Align2::LEFT_CENTER,
                    &item.label,
                    t::body(),
                    t::TEXT,
                );
                if resp.clicked() {
                    picked = Some(item.id.clone());
                }
            }
        });
    let fresh = std::mem::take(&mut menu.fresh);
    let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    let elsewhere = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|p| !area.response.rect.contains(p))
    });
    *close = picked.is_some() || escape || (!fresh && elsewhere);
    picked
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
