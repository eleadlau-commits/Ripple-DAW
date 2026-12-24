//! Device Slots (N7f; the page's mixslots.js, Live 13's): under each strip's Performance
//! Impact, the devices of its chain, a row each in the chain's order. A click shows the device
//! in the devices panel; a drag up or down moves it in the chain (`placeDevice`, one undo
//! step; MIDI effects and the instrument stay put); a plug-in's double-click opens its window;
//! a right-click or Alt-click opens the browser on it (Contextual Browsing). An empty strip's
//! "No devices" browses into the empty chain on a click or a right-click. Configure Mixer
//! hides or shows the section (`slots`). At most [`MAX_ROWS`] rows show; a longer chain's last
//! row says how many more there are (a click shows the strip's devices).

use egui::{pos2, vec2, CornerRadius, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo};

use super::model::{self, Kind, Model, Slot, Strip};
use super::strip::{Cx, State};
use crate::arrange::select::Pick;
use crate::arrange::Action;
use crate::browser::contextual::Place;
use crate::tokens as t;

/// A row's height.
pub const ROW_H: f32 = 19.0;
/// The most rows the section takes (the page's 136 px).
pub const MAX_ROWS: usize = 6;

/// What a slot asked the Workspace to do.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotAct {
    /// Show device `id` of the strip on `lane` in the devices panel (None: the strip's
    /// devices).
    Show(usize, Option<String>),
    /// Contextual Browsing on a place.
    Browse(Place),
    /// A plug-in's window: (lane, slot).
    Editor(usize, i32),
}

/// The rows every strip's section has (the longest chain's, at least one, at most
/// [`MAX_ROWS`]), so the sections line up.
pub fn rows(m: &Model) -> usize {
    m.tracks
        .iter()
        .filter(|s| !s.hidden)
        .chain(m.returns.iter())
        .chain(m.master.iter())
        .map(|s| s.slots.len())
        .max()
        .unwrap_or(0)
        .clamp(1, MAX_ROWS)
}

/// What Contextual Browsing opens on for a slot (mixslots.js slotTarget): its device in its
/// place (the track's own instrument as the instrument); none: the empty chain.
pub fn slot_place(s: &Strip, e: Option<&Slot>) -> Place {
    let Some(e) = e else {
        let mut p = Place::chain_end(s.lane);
        p.name = "Empty slot".into();
        return p;
    };
    let inst = s.kind == Kind::Track && first_instrument(&s.slots) == Some(e.id.as_str());
    Place {
        lane: s.lane,
        id: (!inst).then(|| e.id.clone()),
        kind: Some(e.kind.clone()),
        inst,
        side: crate::browser::content::Side::Audio,
        name: e.name.clone(),
    }
}

/// The track's own instrument among its slots (the first instrument that isn't a Drum
/// Sampler).
fn first_instrument(slots: &[Slot]) -> Option<&str> {
    slots
        .iter()
        .find(|e| {
            e.kind != "drumSampler"
                && (e.kind == "drums"
                    || matches!(
                        crate::devices::role(&e.kind),
                        "instrument" | "instrumentRack"
                    ))
        })
        .map(|e| e.id.as_str())
}

/// The command that moves `id` to `index` of the chain on `lane`.
fn place_cmd(lane: usize, id: &str, index: usize) -> ripple_song::Value {
    crate::devices::model::command(
        "placeDevice",
        "Move device",
        vec![
            ("lane", crate::devices::model::n(lane as f64)),
            ("id", crate::devices::model::s(id)),
            ("index", crate::devices::model::n(index as f64)),
        ],
    )
}

/// The section in `sec` (its `n` rows).
pub(crate) fn show(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    st: &mut State,
    s: &Strip,
    sec: Rect,
    clip: Rect,
    n: usize,
) {
    let lane = s.lane;
    let p = ui.painter().with_clip_rect(clip);
    let row_r = |i: usize| {
        Rect::from_min_size(
            pos2(sec.min.x, sec.min.y + 2.0 + i as f32 * ROW_H),
            vec2(sec.width(), ROW_H - 2.0),
        )
    };
    let alt = ui.input(|i| i.modifiers.alt);
    if s.slots.is_empty() {
        let r = row_r(0);
        let resp = ui.interact(
            r.intersect(clip),
            Id::unique(("mixer-slot-empty", lane)),
            Sense::click(),
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, cx.enabled, "No devices"));
        let resp = crate::widgets::hover_text(resp, || {
            "Drop a device here from the browser, or add one in the devices panel; click or right-click to browse for one".to_string()
        });
        p.rect_stroke(
            r,
            CornerRadius::same(t::RADIUS_CHIP),
            Stroke::new(
                1.0,
                if resp.hovered() {
                    t::LINE_HOVER
                } else {
                    t::LINE
                },
            ),
            StrokeKind::Inside,
        );
        let g = crate::widgets::elided(ui, "No devices", r.width() - 8.0, t::MUTED);
        p.galley(
            pos2(r.min.x + 4.0, r.center().y - g.size().y / 2.0),
            g,
            t::MUTED,
        );
        if cx.enabled && (resp.clicked() || resp.secondary_clicked()) {
            st.slot_acts.push(SlotAct::Browse(slot_place(s, None)));
        }
        return;
    }
    // A longer chain than the rows: the last says how many more.
    let more = s.slots.len() > n;
    let shown = if more { n - 1 } else { s.slots.len() };
    let dragging = st
        .slot_drag
        .as_ref()
        .filter(|(l, _, _)| *l == lane)
        .cloned();
    for (i, e) in s.slots.iter().take(shown).enumerate() {
        let r = row_r(i);
        let sense = if e.fixed {
            Sense::click()
        } else {
            Sense::click_and_drag()
        };
        let resp = ui.interact(
            r.intersect(clip),
            Id::unique(("mixer-slot", lane, &e.id)),
            sense,
        );
        resp.widget_info(|| {
            let mut w = WidgetInfo::labeled(Role::ListItem, cx.enabled, &e.name);
            w.current_text_value = Some(if e.on { "on".into() } else { "off".into() });
            w
        });
        let resp = crate::widgets::hover_text(resp, || {
            format!(
                "{}: click to show it{}{}; right-click or Alt-click to browse for it",
                e.name,
                if e.plugin.is_some() {
                    ", double-click to open its window"
                } else {
                    ""
                },
                if e.fixed {
                    ""
                } else {
                    ", drag to move it in the chain"
                }
            )
        });
        let moving = dragging.as_ref().is_some_and(|d| d.1 == e.id);
        let fill = if moving {
            t::SELECTED
        } else if resp.hovered() {
            t::PANEL_2
        } else {
            t::SUNKEN
        };
        p.rect(
            r,
            CornerRadius::same(t::RADIUS_CHIP),
            fill,
            Stroke::new(1.0, t::LINE),
            StrokeKind::Inside,
        );
        if e.plugin.is_some() {
            p.rect_filled(
                Rect::from_min_size(r.min + vec2(1.0, 3.0), vec2(2.0, r.height() - 6.0)),
                CornerRadius::same(1),
                t::ACCENT,
            );
        }
        let fg = if !e.on {
            t::MUTED.gamma_multiply(0.7)
        } else if e.fixed {
            t::MUTED
        } else {
            t::TEXT
        };
        let g = crate::widgets::elided(ui, &e.name, r.width() - 10.0, fg);
        p.galley(pos2(r.min.x + 5.0, r.center().y - g.size().y / 2.0), g, fg);
        if !cx.enabled {
            continue;
        }
        if resp.secondary_clicked() || (resp.clicked() && alt) {
            st.slot_acts.push(SlotAct::Browse(slot_place(s, Some(e))));
        } else if resp.double_clicked() {
            if let Some(slot) = e.plugin {
                st.slot_acts.push(SlotAct::Editor(lane, slot));
            }
        } else if resp.clicked() {
            st.slot_acts.push(SlotAct::Show(lane, Some(e.id.clone())));
        }
        if resp.drag_started() && !e.fixed {
            st.slot_drag = Some((lane, e.id.clone(), None));
        }
    }
    if more {
        let r = row_r(n - 1);
        let left = s.slots.len() - shown;
        let text = format!("+{left} more");
        let resp = ui.interact(
            r.intersect(clip),
            Id::unique(("mixer-slot-more", lane)),
            Sense::click(),
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, cx.enabled, &text));
        let g = crate::widgets::elided(ui, &text, r.width() - 8.0, t::MUTED);
        p.galley(
            pos2(r.min.x + 5.0, r.center().y - g.size().y / 2.0),
            g,
            t::MUTED,
        );
        if cx.enabled && resp.clicked() {
            st.slot_acts.push(SlotAct::Show(lane, None));
        }
    }
    // A row dragged: the gap it would land in, marked; let go, it moves there.
    if let Some((_, id, _)) = dragging {
        let (pos, down) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
        let to = pos.map(|p| {
            (0..shown)
                .find(|&i| p.y < row_r(i).center().y)
                .unwrap_or(shown)
        });
        if let Some(to) = to {
            let y = if to < shown {
                row_r(to).min.y - 1.0
            } else {
                row_r(shown.saturating_sub(1)).max.y + 1.0
            };
            if model::slot_move(&s.slots, &id, to).is_some() {
                p.hline(sec.min.x..=sec.max.x, y, Stroke::new(2.0, t::ACCENT));
            }
        }
        st.slot_drag = Some((lane, id.clone(), to));
        if !down {
            st.slot_drag = None;
            if let Some(index) = to.and_then(|to| model::slot_move(&s.slots, &id, to)) {
                cx.out.push(Action::Apply(place_cmd(lane, &id, index)));
            }
        }
    }
}

impl crate::app::Workspace {
    /// Does what the Device Slots asked.
    pub(crate) fn slot_frame(&mut self) {
        let acts = std::mem::take(&mut self.mixer.st.slot_acts);
        for a in acts {
            match a {
                SlotAct::Show(lane, id) => {
                    let a = &mut self.view.arrange;
                    a.sel.clear();
                    if lane >= crate::automation::RETURN_LANE {
                        a.row = Some(lane);
                    } else {
                        a.row = None;
                        a.pick(&mut self.view.selected, lane, Pick::Only);
                    }
                    self.devices.shown = true;
                    if let Some(id) = id {
                        self.devices.picked = Some((lane, id));
                    }
                }
                SlotAct::Browse(p) => self.contextual(p),
                SlotAct::Editor(lane, slot) => {
                    self.device_acts(vec![crate::devices::Act::OpenEditor { lane, slot }])
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::Value;

    fn d(id: &str, kind: &str, extra: &[(&str, Value)]) -> Value {
        let mut o = ripple_song::Obj::new();
        o.insert("id", id);
        o.insert("kind", kind);
        for (k, v) in extra {
            o.insert(*k, v.clone());
        }
        Value::Obj(o)
    }

    /// mixslots.test.mjs: the instrument and MIDI effects stay put, effects move among
    /// themselves.
    #[test]
    fn slot_rows_and_where_a_drag_lands() {
        ripple_bridge::registry::install();
        let devs = vec![
            d("arp", "midiArp", &[]),
            d("analog", "analog", &[]),
            d("eq", "eq", &[]),
            d("comp", "comp", &[("on", Value::Bool(false))]),
            d("plugin-1", "plugin", &[("slot", Value::Num(0.0))]),
        ];
        let mut pl = ripple_song::Obj::new();
        pl.insert("slot", 0.0);
        pl.insert("name", "Shimmer");
        let e = model::slot_entries(&devs, &[Value::Obj(pl)]);
        assert_eq!(
            e.iter().map(|x| x.fixed).collect::<Vec<_>>(),
            [true, true, false, false, false]
        );
        assert!(!e[3].on);
        assert_eq!(e[4].name, "Shimmer");
        assert_eq!(e[4].plugin, Some(0));
        assert_eq!(model::slot_move(&e, "eq", 5), Some(4), "to the end");
        assert_eq!(model::slot_move(&e, "plugin-1", 2), Some(2));
        assert_eq!(
            model::slot_move(&e, "plugin-1", 0),
            Some(2),
            "never before the instrument"
        );
        assert_eq!(
            model::slot_move(&e, "analog", 4),
            None,
            "the instrument stays"
        );
        assert_eq!(model::slot_move(&e, "eq", 2), None, "where it is");
        assert_eq!(model::slot_move(&e, "eq", 3), None, "just after itself");
    }
}
