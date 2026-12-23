//! A Session slot's take lanes (N7f; the page's slottakes-ui.js and session.js compSlot,
//! auditionTake, consolidateComp, compToArrangement): a slot's loop recording's passes (its
//! `takes`) as lanes under its properties, under a Comp lane that shows which take plays
//! where. A drag across a take puts that stretch of it in the comp (snapped to sixteenths, Alt
//! free; one undo step), a click puts the take in the comp's stretch under the pointer; ▶
//! auditions a whole take in the slot (again: back to the comp). Consolidate comp puts the
//! comp in a slot of its own; Comp to Arrangement puts the takes on the track's take lanes with
//! the comp in its main lane.
//!
//! An audio comp plays a recording of its own, rendered here ([`render_comp`]: equal-power
//! crossfades where two takes meet, as the arrangement's comp segments) and kept with the song;
//! a MIDI comp the notes of each stretch's take. Every change is ripple-song's `setSlotComp`,
//! `consolidateComp` or `compToArrangement`.

use std::collections::HashMap;

use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Stroke, Ui, UiBuilder, WidgetInfo};
use ripple_song::json::{Obj, Value};

use crate::app::Workspace;
use crate::bridge::RATE;
use crate::tokens as t;
use crate::widgets;

/// A lane's height, the header's and the name column's width (slottakes-ui.js NAME_W).
pub const ROW_H: f32 = 22.0;
pub const HEAD_H: f32 = 24.0;
const NAME_W: f32 = 92.0;
/// The crossfade where two takes meet (lite.js COMP_FADE, s).
pub const COMP_FADE: f64 = ripple_song::cmd::clips::COMP_FADE;

/// How tall a slot's take lanes are with `takes` takes (none: 0).
pub fn height(takes: usize) -> f32 {
    if takes == 0 {
        return 0.0;
    }
    HEAD_H + (takes + 1) as f32 * ROW_H + 6.0
}

/// slottakes-ui.js takeBeat: one beat in a slot's takes' unit (beats for MIDI, seconds of the
/// recording for audio).
pub fn take_beat(slot: &Obj) -> f64 {
    if slot.get("kind").and_then(Value::as_str) == Some("midi") {
        return 1.0;
    }
    let w = slot.get("warp");
    if w.and_then(|w| w.get("on")) == Some(&Value::Bool(true)) {
        if let Some(b) = w.and_then(|w| w.get("bpm")).and_then(Value::as_f64) {
            return 60.0 / b.max(1.0);
        }
    }
    let lp = slot.get("loop").and_then(Value::as_f64).unwrap_or(0.0);
    if lp > 0.0 {
        ripple_song::session::slot_take_length(slot) / lp
    } else {
        0.0
    }
}

/// slottakes-ui.js snapTo: `t` on sixteenth notes (`beat` one beat in the takes' unit), kept
/// inside the takes.
pub fn snap_to(t: f64, beat: f64, length: f64) -> f64 {
    if beat <= 0.0 {
        return t;
    }
    let q = beat / 4.0;
    ((t / q).round() * q).clamp(0.0, length)
}

/// A comp's spans: (from, to, take id).
pub fn spans_of(slot: &Obj) -> Vec<(f64, f64, String)> {
    slot.get("comp")
        .and_then(Value::as_arr)
        .map(|l| {
            l.iter()
                .map(|c| {
                    let n = |k: &str| c.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                    (
                        n("from"),
                        n("to"),
                        c.get("take")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// takes.js renderComp: a comp as one recording, `n` frames at `rate`: each span's stretch of
/// its take (`takes`: by id, left and right), equal-power crossfades of `fade` seconds centred
/// where two spans meet (the last span runs to the end).
pub fn render_comp(
    comp: &[(f64, f64, String)],
    takes: &HashMap<String, (Vec<f32>, Vec<f32>)>,
    n: usize,
    rate: f64,
    fade: f64,
) -> (Vec<f32>, Vec<f32>) {
    let mut left = vec![0.0f32; n];
    let mut right = vec![0.0f32; n];
    let h = ((fade * rate) / 2.0).round().max(1.0) as usize;
    let cut = |t: f64| ((t * rate).round().max(0.0) as usize).min(n);
    let last = comp.len().saturating_sub(1);
    for (i, (from, to, take)) in comp.iter().enumerate() {
        let Some((sl, sr)) = takes.get(take) else {
            continue;
        };
        let a = cut(*from);
        let b = if i == last { n } else { cut(*to) };
        let lo = if i > 0 { a.saturating_sub(h) } else { a };
        let hi = if i < last { (b + h).min(n) } else { b };
        let sr = if sr.is_empty() { sl } else { sr };
        for k in lo..hi {
            let mut g = 1.0f64;
            if i > 0 && k < a + h {
                let x = (k + h) as f64 - a as f64 + 0.5;
                g *= ((x / (2 * h) as f64) * std::f64::consts::FRAC_PI_2).sin();
            }
            if i < last && k + h >= b {
                let x = (k + h) as f64 - b as f64 + 0.5;
                g *= ((x / (2 * h) as f64) * std::f64::consts::FRAC_PI_2).cos();
            }
            if let Some(v) = sl.get(k) {
                left[k] += v * g as f32;
            }
            if let Some(v) = sr.get(k) {
                right[k] += v * g as f32;
            }
        }
    }
    (left, right)
}

/// A swipe on a take's lane under way.
#[derive(Clone, Debug, PartialEq)]
struct Swipe {
    take: String,
    /// Where it began (the takes' unit, as snapped) and where the pointer is now.
    a: f64,
    b: f64,
    /// Where it began, unsnapped (a click comps the stretch under it).
    t0: f64,
    x0: f32,
    moved: bool,
}

/// The take lanes' own state (none of it saved).
#[derive(Clone, Debug, Default)]
pub struct SlotTakes {
    swipe: Option<Swipe>,
    /// A take playing in its slot in place of the comp: (lane, scene id, take id).
    pub audition: Option<(usize, String, String)>,
    /// The lanes last drawn (tests): each take's lane rect, by take id.
    pub lanes: Vec<(String, Rect)>,
}

/// The selected slot's (lane, scene id, slot) while it has takes.
fn selected(w: &mut Workspace) -> Option<(usize, String, Obj)> {
    let (lane, scene) = w.session.selected_slot()?;
    let room = w.mirror.song().room().as_obj()?;
    let x =
        ripple_song::session::session_slot(room, &Value::Num(lane as f64), &scene.as_str().into())?;
    x.get("takes")
        .and_then(Value::as_arr)
        .is_some_and(|t| !t.is_empty())
        .then_some((lane, scene, x))
}

impl Workspace {
    /// Draws the selected slot's take lanes where the grid left room for them.
    pub(crate) fn slot_takes_ui(&mut self, ui: &mut Ui, enabled: bool) {
        let Some(r) = self.session.takes_rect else {
            return;
        };
        let Some((lane, scene, slot)) = selected(self) else {
            return;
        };
        let color = self
            .mirror
            .tracks()
            .get(lane)
            .map_or(t::ACCENT, |row| row.color);
        let takes: Vec<(String, String, String, f64)> = slot
            .get("takes")
            .and_then(Value::as_arr)
            .map(|l| {
                l.iter()
                    .map(|x| {
                        let s =
                            |k: &str| x.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                        (
                            s("id"),
                            s("name"),
                            s("media"),
                            x.get("seconds").and_then(Value::as_f64).unwrap_or(0.0),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let midi = slot.get("kind").and_then(Value::as_str) == Some("midi");
        let length = ripple_song::session::slot_take_length(&slot);
        let beat = take_beat(&slot);
        let comp = spans_of(&slot);
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, t::PANEL);
        // The header: what to do, Consolidate comp and Comp to Arrangement.
        let head = Rect::from_min_size(r.min + vec2(12.0, 0.0), vec2(r.width() - 24.0, HEAD_H));
        let mut hu = ui.new_child(
            UiBuilder::new()
                .max_rect(head)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if !enabled {
            hu.disable();
        }
        hu.spacing_mut().item_spacing.x = 8.0;
        hu.label(
            egui::RichText::new("Takes")
                .font(t::small())
                .strong()
                .color(t::MUTED),
        );
        hu.label(
            egui::RichText::new(format!(
                "{} passes · drag across a take to comp that stretch · click a take for the comp's stretch under the pointer · the play button auditions a whole take",
                takes.len()
            ))
            .font(t::small())
            .color(t::QUIET),
        );
        let mut consolidate = false;
        let mut to_arr = false;
        hu.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            to_arr = widgets::button(ui, "Comp to Arrangement", "Comp to Arrangement", true)
                .on_hover_text("Comp to Arrangement: the takes go onto the track from the bar the playhead is in, as take lanes with the comp in the main lane")
                .clicked();
            consolidate = widgets::button(ui, "Consolidate comp", "Consolidate comp", true)
                .on_hover_text("Consolidate comp to a new slot: the comp as a clip of its own (no takes) in the next empty slot below")
                .clicked();
        });
        let x0 = r.min.x + 12.0 + NAME_W;
        let x1 = r.max.x - 12.0;
        let lane_x = |u: f64| x0 + ((u / length.max(1e-9)) as f32) * (x1 - x0);
        let unit_of = |x: f32| (((x - x0) / (x1 - x0).max(1.0)) as f64).clamp(0.0, 1.0) * length;
        let names: HashMap<&str, usize> = takes
            .iter()
            .enumerate()
            .map(|(i, x)| (x.0.as_str(), i))
            .collect();
        // The comp: a block per span, named by its take.
        let row0 = Rect::from_min_max(
            pos2(x0, r.min.y + HEAD_H),
            pos2(x1, r.min.y + HEAD_H + ROW_H - 2.0),
        );
        p.text(
            pos2(r.min.x + 12.0 + 22.0, row0.center().y),
            Align2::LEFT_CENTER,
            "Comp",
            t::small(),
            t::MUTED,
        );
        for (from, to, take) in &comp {
            let i = names.get(take.as_str()).copied().unwrap_or(0);
            let a = if i % 2 == 1 { 0.55 } else { 0.75 };
            let br = Rect::from_min_max(
                pos2(lane_x(*from) + 0.5, row0.min.y + 1.0),
                pos2(lane_x(*to) - 0.5, row0.max.y - 1.0),
            );
            p.rect_filled(br, 0.0, color.gamma_multiply(a));
            let name = takes.get(i).map_or("", |x| x.1.as_str());
            let g = p.layout_no_wrap(name.to_string(), t::small(), t::ON_ACCENT);
            if br.width() > g.size().x + 6.0 {
                p.galley(
                    pos2(br.min.x + 4.0, br.center().y - g.size().y / 2.0),
                    g,
                    t::ON_ACCENT,
                );
            }
        }
        let mut lanes = Vec::new();
        let mut audition = None;
        let mut comp_ask: Option<(String, f64, f64)> = None;
        let on = self
            .session
            .slot_takes
            .audition
            .as_ref()
            .filter(|(l, s, _)| *l == lane && *s == scene)
            .map(|x| x.2.clone());
        let alt = ui.input(|i| i.modifiers.alt);
        for (k, (id, name, media, secs)) in takes.iter().enumerate() {
            let y = r.min.y + HEAD_H + (k + 1) as f32 * ROW_H;
            let lr = Rect::from_min_max(pos2(x0, y), pos2(x1, y + ROW_H - 2.0));
            lanes.push((id.clone(), lr));
            // ▶ and the take's name.
            let br = Rect::from_min_size(pos2(r.min.x + 12.0, y + 2.0), vec2(18.0, ROW_H - 6.0));
            let b = ui.interact(br, Id::unique(("slot-take-aud", k)), Sense::click());
            let lit = on.as_deref() == Some(id.as_str());
            b.widget_info(|| {
                let mut i =
                    WidgetInfo::labeled(egui::Role::Button, enabled, format!("Audition {name}"));
                i.selected = Some(lit);
                i
            });
            p.rect_filled(br, 3.0, if lit { t::ACCENT } else { t::PANEL_2 });
            let c = br.center();
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + vec2(-3.0, -4.5),
                    c + vec2(4.5, 0.0),
                    c + vec2(-3.0, 4.5),
                ],
                if lit { t::ON_ACCENT } else { t::TEXT },
                Stroke::NONE,
            ));
            if enabled && b.clicked() {
                audition = Some(id.clone());
            }
            p.text(
                pos2(br.max.x + 4.0, lr.center().y),
                Align2::LEFT_CENTER,
                name,
                t::small(),
                t::TEXT,
            );
            // The lane: lit where the comp plays it, the beat lines, the take's sound.
            p.rect_filled(lr, 0.0, Color32::from_white_alpha(10));
            for (from, to, take) in comp.iter().filter(|c| c.2 == *id) {
                let cr =
                    Rect::from_min_max(pos2(lane_x(*from), lr.min.y), pos2(lane_x(*to), lr.max.y));
                p.rect_filled(cr, 0.0, color.gamma_multiply(0.3));
                let _ = take;
            }
            if beat > 0.0 && length / beat <= 256.0 {
                let mut b = beat;
                while b < length - 1e-9 {
                    let x = lane_x(b).round() + 0.5;
                    p.vline(
                        x,
                        lr.y_range(),
                        Stroke::new(1.0, Color32::from_white_alpha(20)),
                    );
                    b += beat;
                }
            }
            if midi {
                paint_notes(&p, lr, &slot, id, length);
            } else if !media.is_empty() && *secs > 0.0 {
                let whole = crate::clips::AudioClip {
                    id: format!("slot-take:{media}"),
                    lane,
                    at: 0.0,
                    len: *secs,
                    offset: 0.0,
                    length: *secs,
                    media: media.clone(),
                    raw: *secs,
                    gain: 1.0,
                    map: vec![[0.0, 0.0], [*secs, *secs]],
                    ..Default::default()
                };
                let pps = (x1 - x0) as f64 / length.max(1e-9);
                let tx = crate::clips::TimeX::new(x0, 0.0, pps);
                let painter = self.clip_env.painter(&self.mirror);
                painter.peaks.repaint_on_arrival(ui.ctx());
                painter.begin_frame();
                painter.paint_wave(
                    &p.with_clip_rect(lr),
                    lr,
                    tx,
                    &whole,
                    Color32::from_rgba_unmultiplied(230, 236, 245, 200),
                );
            }
            // A press on the lane: a drag comps the stretch it covers, a click the comp's
            // stretch under it.
            let resp = ui.interact(
                lr,
                Id::unique(("slot-take-lane", k)),
                Sense::click_and_drag(),
            );
            resp.widget_info(|| {
                WidgetInfo::labeled(egui::Role::Canvas, enabled, format!("{name} lane"))
            });
            if !enabled {
                continue;
            }
            let snap = |u: f64| if alt { u } else { snap_to(u, beat, length) };
            if resp.is_pointer_button_down_on()
                && self
                    .session
                    .slot_takes
                    .swipe
                    .as_ref()
                    .is_none_or(|s| s.take != *id)
            {
                // From where the press began (the pointer may have moved on by now).
                let origin = ui.input(|i| i.pointer.press_origin());
                if let Some(pp) = origin.or(resp.interact_pointer_pos()) {
                    let t0 = unit_of(pp.x);
                    self.session.slot_takes.swipe = Some(Swipe {
                        take: id.clone(),
                        a: snap(t0),
                        b: snap(t0),
                        t0,
                        x0: pp.x,
                        moved: false,
                    });
                }
            }
            if let (Some(sw), Some(pp)) = (
                self.session.slot_takes.swipe.as_mut(),
                resp.interact_pointer_pos(),
            ) {
                if sw.take == *id && resp.is_pointer_button_down_on() {
                    if (pp.x - sw.x0).abs() > 3.0 {
                        sw.moved = true;
                    }
                    if sw.moved {
                        sw.b = snap(unit_of(pp.x));
                    }
                }
            }
            let released = resp.drag_stopped() || resp.clicked();
            if released {
                if let Some(sw) = self
                    .session
                    .slot_takes
                    .swipe
                    .take()
                    .filter(|s| s.take == *id)
                {
                    if sw.moved {
                        if (sw.b - sw.a).abs() > 1e-9 {
                            comp_ask = Some((id.clone(), sw.a.min(sw.b), sw.a.max(sw.b)));
                        }
                    } else if let Some(c) = comp.iter().find(|c| sw.t0 >= c.0 && sw.t0 < c.1) {
                        comp_ask = Some((id.clone(), c.0, c.1));
                    }
                }
            }
            if let Some(sw) = self
                .session
                .slot_takes
                .swipe
                .as_ref()
                .filter(|s| s.take == *id && s.moved)
            {
                let sr = Rect::from_min_max(
                    pos2(lane_x(sw.a.min(sw.b)), lr.min.y),
                    pos2(
                        lane_x(sw.a.max(sw.b)).max(lane_x(sw.a.min(sw.b)) + 1.0),
                        lr.max.y,
                    ),
                );
                p.rect_stroke(sr, 0.0, Stroke::new(1.0, t::TEXT), egui::StrokeKind::Inside);
                p.rect_filled(sr, 0.0, Color32::from_white_alpha(30));
            }
        }
        // The playhead round the slot's loop.
        if let Some(ph) = self.slot_phase(lane, &scene) {
            let x = x0 + ph as f32 * (x1 - x0);
            p.vline(
                x,
                (r.min.y + HEAD_H)..=(r.max.y - 6.0),
                Stroke::new(1.0, t::TEXT),
            );
            ui.ctx().request_repaint();
        }
        self.session.slot_takes.lanes = lanes;
        if consolidate {
            self.consolidate_comp(lane, &scene);
        }
        if to_arr {
            self.comp_to_arrangement(lane, &scene);
        }
        if let Some(take) = audition {
            self.audition_take(lane, &scene, &take);
        }
        if let Some((take, from, to)) = comp_ask {
            self.comp_slot(lane, &scene, &take, from, to);
        }
    }

    /// How far round its loop slot (lane, scene) is (0..1) while it plays.
    fn slot_phase(&self, lane: usize, scene: &str) -> Option<f64> {
        let tr = self.bridge.transport();
        if !tr.playing {
            return None;
        }
        let p = self.session.play.get(lane)?.playing.as_ref()?;
        if p.scene != scene {
            return None;
        }
        crate::session::clock::phase(p.base, p.loop_start, p.len, tr.position)
    }

    /// session.js compSlot: `from`..`to` (the takes' unit) of slot (lane, scene) played by
    /// take `take`, one undo step. An audio comp is rendered to a recording of its own.
    pub fn comp_slot(&mut self, lane: usize, scene: &str, take: &str, from: f64, to: f64) {
        let Some(room) = self.mirror.song().room().as_obj() else {
            return;
        };
        let Some(x) =
            ripple_song::session::session_slot(room, &Value::Num(lane as f64), &scene.into())
        else {
            return;
        };
        let Some(comp) = ripple_song::session::comp_spans(&x, take, from, to) else {
            return;
        };
        if self
            .session
            .slot_takes
            .audition
            .as_ref()
            .is_some_and(|a| a.0 == lane)
        {
            self.session.slot_takes.audition = None;
        }
        let mut changes = Obj::new();
        let mut cmds = Vec::new();
        let midi = x.get("kind").and_then(Value::as_str) == Some("midi");
        changes.insert("comp", Value::Arr(comp.clone()));
        if midi {
            changes.insert(
                "notes",
                Value::Arr(ripple_song::session::comp_notes_in(&x, take, from, to)),
            );
        } else {
            let mut probe = x.clone();
            probe.insert("comp", Value::Arr(comp));
            match self.comp_audio(&probe, &mut cmds) {
                Some((media, seconds)) => {
                    changes.insert("media", media.as_str());
                    changes.insert("seconds", seconds);
                }
                None => {
                    self.status = "The takes' recordings could not be read".into();
                    return;
                }
            }
        }
        cmds.push(Value::Obj(super::obj(&[
            ("cmd", "setSlotComp".into()),
            ("lane", Value::Num(lane as f64)),
            ("scene", scene.into()),
            ("changes", Value::Obj(changes)),
        ])));
        let cmd = Value::Obj(super::obj(&[
            ("cmd", "batch".into()),
            ("cmds", Value::Arr(cmds)),
            ("label", "Comp".into()),
        ]));
        match self.apply(cmd) {
            Ok(_) => self.status = "Comped".into(),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// session.js compAudio: the recording an audio comp plays: one take's own when it plays
    /// them all, else rendered (its file goes in `cmds`).
    fn comp_audio(&mut self, x: &Obj, cmds: &mut Vec<Value>) -> Option<(String, f64)> {
        let comp = spans_of(x);
        let takes = x.get("takes").and_then(Value::as_arr)?.clone();
        let find = |id: &str| {
            takes
                .iter()
                .find(|t| t.get("id").and_then(Value::as_str) == Some(id))
        };
        if comp.len() == 1 {
            let t = find(&comp[0].2)?;
            return Some((
                t.get("media")?.as_str()?.to_string(),
                t.get("seconds").and_then(Value::as_f64).unwrap_or(0.0),
            ));
        }
        let mut bufs = HashMap::new();
        for (_, _, id) in &comp {
            if bufs.contains_key(id) {
                continue;
            }
            let media = find(id)?.get("media")?.as_str()?.to_string();
            bufs.insert(id.clone(), self.media_audio(&media)?);
        }
        let n = (ripple_song::session::slot_take_length(x) * RATE).round() as usize;
        let (left, right) = render_comp(&comp, &bufs, n, RATE, COMP_FADE);
        Some(self.keep_audio(left, right, cmds))
    }

    /// A recording of the song (its file, or the song folder's), 48 kHz left and right.
    fn media_audio(&self, media: &str) -> Option<(Vec<f32>, Vec<f32>)> {
        let inline = self
            .song
            .files()
            .get(media)
            .and_then(|f| f.get("data"))
            .and_then(Value::as_str)
            .and_then(ripple_bridge::media::base64);
        #[cfg(not(target_arch = "wasm32"))]
        let inline = inline.or_else(|| {
            use crate::clips::MediaSource;
            let folder = self.song_folder()?;
            match crate::clips::SongFolder(folder).open(media)? {
                crate::clips::MediaData::File(p) => std::fs::read(p).ok(),
                crate::clips::MediaData::Bytes(b) => Some(b.to_vec()),
                _ => None,
            }
        });
        let c = crate::import::convert(&inline?, "take.wav").ok()?;
        Some((c.audio.left, c.audio.right))
    }

    /// session.js auditionTake: take `take` plays in its slot in place of the comp from the
    /// next line of the global quantisation (again: back to the comp), carrying on from where
    /// the slot's loop has got to.
    pub fn audition_take(&mut self, lane: usize, scene: &str, take: &str) {
        let again = self
            .session
            .slot_takes
            .audition
            .as_ref()
            .is_some_and(|a| a.0 == lane && a.1 == scene && a.2 == take);
        let pick = if again {
            self.session.slot_takes.audition = None;
            None
        } else {
            self.session.slot_takes.audition = Some((lane, scene.to_string(), take.to_string()));
            Some(take.to_string())
        };
        let scene = scene.to_string();
        self.with_session(|s, cx, _| s.play_in_slot(cx, lane, &scene, pick.as_deref()));
    }

    /// session.js consolidateComp: the comp as a clip of its own in the next empty slot below.
    pub fn consolidate_comp(&mut self, lane: usize, scene: &str) {
        let cmd = Value::Obj(super::obj(&[
            ("cmd", "consolidateComp".into()),
            ("lane", Value::Num(lane as f64)),
            ("scene", scene.into()),
            ("label", "Consolidate comp to a new slot".into()),
        ]));
        match self.apply(cmd) {
            Ok(made) => {
                if let Some(id) = made.get("scene").and_then(Value::as_str) {
                    let id = id.to_string();
                    self.with_session(|s, cx, _| s.loaded_into(cx, lane, &id));
                    self.status = "The comp is a clip of its own in the slot below".into();
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// session.js compToArrangement: the slot's takes onto its track from the bar the playhead
    /// is in.
    pub fn comp_to_arrangement(&mut self, lane: usize, scene: &str) {
        let meter = crate::arrange::grid::Meter::of_room(self.mirror.song().room());
        let pos = self.bridge.transport().position / RATE;
        let bar = meter.bar_at(meter.map.beat_at(pos));
        let at = meter.map.time_at(bar.b0).max(0.0);
        let audio = ripple_song::session::session_slot(
            self.mirror.song().room().as_obj().unwrap_or(&Obj::new()),
            &Value::Num(lane as f64),
            &scene.into(),
        )
        .is_some_and(|x| x.get("kind").and_then(Value::as_str) == Some("audio"));
        let cmd = Value::Obj(super::obj(&[
            ("cmd", "compToArrangement".into()),
            ("lane", Value::Num(lane as f64)),
            ("scene", scene.into()),
            ("at", Value::Num(at)),
            ("label", "Comp to Arrangement".into()),
        ]));
        match self.apply(cmd) {
            Ok(made) if made.as_arr().is_some_and(|a| !a.is_empty()) => {
                self.status = format!(
                    "The comp is in the arrangement at bar {}{}",
                    bar.bar + 1.0,
                    if audio {
                        ", its takes in lanes under the track"
                    } else {
                        ""
                    }
                );
            }
            Ok(_) => {}
            Err(e) => self.status = e.to_string(),
        }
    }
}

/// A MIDI take's notes in its lane (slottakes-ui.js drawNotes).
fn paint_notes(p: &egui::Painter, lr: Rect, slot: &Obj, take: &str, length: f64) {
    let notes: Vec<(f64, f64, f64)> = slot
        .get("takes")
        .and_then(Value::as_arr)
        .and_then(|ts| {
            ts.iter()
                .find(|t| t.get("id").and_then(Value::as_str) == Some(take))
        })
        .and_then(|t| t.get("notes"))
        .and_then(Value::as_arr)
        .map(|l| {
            l.iter()
                .map(|n| {
                    let m = |k: &str, d: f64| n.get(k).and_then(Value::as_f64).unwrap_or(d);
                    (m("t", 0.0), m("d", 0.25), m("p", 60.0))
                })
                .collect()
        })
        .unwrap_or_default();
    if notes.is_empty() || length <= 0.0 {
        return;
    }
    let lo = notes.iter().map(|n| n.2).fold(f64::INFINITY, f64::min);
    let hi = notes.iter().map(|n| n.2).fold(f64::NEG_INFINITY, f64::max);
    let rows = (hi - lo + 1.0).max(12.0);
    let nh = ((lr.height() - 4.0) as f64 / rows).max(1.0) as f32;
    let w = lr.width();
    for (tt, d, pp) in notes {
        let x = lr.min.x + (tt / length) as f32 * w;
        let y = lr.min.y + 2.0 + (hi - pp) as f32 * nh;
        let nw = ((d / length) as f32 * w - 1.0).max(2.0);
        p.rect_filled(
            Rect::from_min_size(pos2(x, y), vec2(nw, (nh - 1.0).max(1.5))),
            0.0,
            Color32::from_rgba_unmultiplied(230, 236, 245, 216),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comp_renders_each_takes_stretch_with_crossfades_where_they_meet() {
        let mut takes = HashMap::new();
        takes.insert("a".to_string(), (vec![1.0f32; 1000], vec![1.0f32; 1000]));
        takes.insert("b".to_string(), (vec![-1.0f32; 1000], vec![]));
        let comp = vec![(0.0, 0.5, "a".to_string()), (0.5, 1.0, "b".to_string())];
        let (l, r) = render_comp(&comp, &takes, 1000, 1000.0, 0.02);
        assert_eq!(l.len(), 1000);
        // Well away from the cut: each take alone.
        assert!((l[100] - 1.0).abs() < 1e-6);
        assert!((l[900] + 1.0).abs() < 1e-6);
        // The right channel of a mono take is its left.
        assert!((r[900] + 1.0).abs() < 1e-6);
        // At the cut, both at equal power (sin = cos), so +1 and -1 cancel.
        assert!(l[500].abs() < 0.1);
        // An unknown take is silence.
        let (l, _) = render_comp(&[(0.0, 1.0, "z".into())], &takes, 10, 10.0, 0.01);
        assert!(l.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn sixteenths_in_a_slots_takes_unit() {
        assert_eq!(snap_to(0.3, 1.0, 4.0), 0.25);
        assert_eq!(snap_to(9.0, 1.0, 4.0), 4.0);
        assert_eq!(snap_to(0.3, 0.0, 4.0), 0.3);
        let mut s = Obj::new();
        s.insert("kind", "audio");
        s.insert("loop", 4.0);
        let w = ripple_song::json::parse(r#"{"on":true,"bpm":120}"#).unwrap();
        s.insert("warp", w);
        assert_eq!(take_beat(&s), 0.5);
        s.insert("kind", "midi");
        assert_eq!(take_beat(&s), 1.0);
        assert_eq!(height(0), 0.0);
        assert_eq!(height(2), HEAD_H + 3.0 * ROW_H + 6.0);
    }
}
