//! The transport bar's own controls (N7a), as the page's top bar (`app/web/index.html`,
//! `app.js`): the position as bars.beats.sixteenths beside the time, the tempo field (drag it up
//! or down, Shift finer; click to type; the arrows step it while typing), Tap tempo, the time
//! signature, the CPU meter (`cpumeter.js`) and the view and file buttons (Browser, Session,
//! Mixer, Open, Save, Export, Help).
//!
//! Every change is a ripple-song command (`setTempo`, `setTimeSig`), one undo step: a drag
//! changes the song when it is let go, a typed tempo on Enter (or when the field lets go).
//! The rules are plain functions, tested here; `tests/transport.rs` drives the widgets.

use egui::{Align2, CornerRadius, Id, Key, Modifiers, Response, Role, Sense, Stroke, Ui};
use egui::{Vec2, WidgetInfo};
use ripple_song::json::Value;

use crate::app::Workspace;
use crate::bridge::RATE;
use crate::tokens as t;

/// The slowest and fastest tempos (lite.js tempoOf's clamp).
pub const BPM_MIN: f64 = 20.0;
pub const BPM_MAX: f64 = 999.0;
/// Points of drag a bpm (Shift: a hundredth).
const DRAG_PX: f64 = 2.0;
/// Taps further apart than this start counting again (s).
const TAP_GAP: f64 = 2.0;
/// The taps averaged (the last few intervals).
const TAP_KEEP: usize = 5;

/// A tempo kept to two decimals, between [`BPM_MIN`] and [`BPM_MAX`].
pub fn clamp_bpm(v: f64) -> f64 {
    ((v.clamp(BPM_MIN, BPM_MAX)) * 100.0).round() / 100.0
}

/// The tempo as the field shows it (`120.00`).
pub fn bpm_text(bpm: f64) -> String {
    format!("{bpm:.2}")
}

/// A tempo typed into the field: a number (a comma for the point too), clamped; None if it
/// isn't one.
pub fn parse_bpm(text: &str) -> Option<f64> {
    let v: f64 = text.trim().replace(',', ".").parse().ok()?;
    v.is_finite().then(|| clamp_bpm(v))
}

/// The tempo a drag `dy` points down from `start` asks for: a bpm every two points up, a
/// hundredth with Shift (`fine`), as Live's tempo field.
pub fn drag_bpm(start: f64, dy: f32, fine: bool) -> f64 {
    let steps = (-(dy as f64) / DRAG_PX).round();
    clamp_bpm(start + steps * if fine { 0.01 } else { 1.0 })
}

/// lite.js parseMeter: "7/8", "3 4" or "5" (beats a bar in quarters): beats 1 to 32 over 1, 2,
/// 4, 8 or 16.
pub fn parse_meter(text: &str) -> Option<(u32, u32)> {
    let s = text.trim();
    let n = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (a, rest) = s.split_at(n);
    let rest = rest.trim_start();
    let b = match rest.strip_prefix('/') {
        Some(r) => Some(r.trim_start()),
        // "3 4": a space between them (the space already trimmed off).
        None if !rest.is_empty() && n < s.len() && s[n..].starts_with(char::is_whitespace) => {
            Some(rest)
        }
        None if rest.is_empty() => None,
        None => return None,
    };
    let digits = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit());
    if !digits(a) || b.is_some_and(|b| !digits(b)) {
        return None;
    }
    let beats: u32 = a.parse().ok()?;
    let unit: u32 = match b {
        Some(b) => b.parse().ok()?,
        None => 4,
    };
    ((1..=32).contains(&beats) && [1, 2, 4, 8, 16].contains(&unit)).then_some((beats, unit))
}

/// Tap tempo: the tempo of the last few taps (a gap of two seconds starts again).
#[derive(Clone, Debug, Default)]
pub struct TapTempo {
    taps: Vec<f64>,
}

impl TapTempo {
    /// A tap at `now` (s): the tempo the taps so far make, from the second one on.
    pub fn tap(&mut self, now: f64) -> Option<f64> {
        if self
            .taps
            .last()
            .is_some_and(|l| now - l > TAP_GAP || now <= *l)
        {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > TAP_KEEP + 1 {
            self.taps.remove(0);
        }
        let n = self.taps.len();
        if n < 2 {
            return None;
        }
        let beat = (self.taps[n - 1] - self.taps[0]) / (n - 1) as f64;
        (beat > 0.0).then(|| clamp_bpm(60.0 / beat))
    }

    /// How many taps count now.
    pub fn count(&self) -> usize {
        self.taps.len()
    }
}

/// cpumeter.js cpuText: a load (a share of the block's time) as a percentage.
pub fn cpu_text(v: f64) -> String {
    if v.is_nan() || v <= 0.0 {
        "0%".into()
    } else if v < 0.01 {
        "<1%".into()
    } else {
        format!("{}%", (v * 100.0).round())
    }
}

/// cpumeter.js cpuLevel: 0 calm, 1 busy (past half), 2 near the edge (past 85%).
pub fn cpu_level(v: f64) -> u8 {
    if v >= 0.85 {
        2
    } else if v >= 0.5 {
        1
    } else {
        0
    }
}

/// The transport bar's state that isn't the song's.
#[derive(Clone, Debug, Default)]
pub struct TransportBar {
    /// A tempo drag: where it began and what it shows now.
    drag: Option<(f64, f64)>,
    /// The tempo being typed.
    tempo_text: Option<String>,
    /// The time signature being typed.
    sig_text: Option<String>,
    /// The field just opened for typing takes the keyboard.
    focus: bool,
    pub tap: TapTempo,
    /// The CPU load, eased (the meter doesn't flicker).
    cpu: f64,
    /// The bar's right-hand part's width and the view buttons' as last drawn (the title
    /// between them is cut short to fit).
    pub right_w: f32,
    views_w: f32,
    /// N7d: which controls gave way to the ⋯ menu (layout.js), and their widths.
    pub fold: Fold,
    /// N7d: the logo's textures.
    pub logo: crate::brand::Logo,
    /// The title's width as last drawn.
    title_w: f32,
}

// ---- N7d: the bar that fits (layout.js) ----

/// The bar's controls, the first to give way first (layout.js GIVE_WAY, in this bar's names);
/// anything not named here always stays: the transport, the position and tempo, the loop, the
/// title, Browser, Session, Mixer, Open, Save, Export, Help and Ctrl+K. The logo gives way
/// first, to its mark.
pub const GIVE_WAY: [&str; 14] = [
    "logo",
    "reenable",
    "overdub",
    "auto-mode",
    "link",
    "midimap",
    "rec-quant",
    "countin",
    "auto-arm",
    "capture",
    "cpu",
    "tap",
    "undo",
    "meter",
];

/// The title's least width before the bar folds more.
pub const TITLE_MIN: f32 = 80.0;
/// What the ⋯ button takes, with its gap.
pub const MORE_W: f32 = 34.0;
/// layout.js SPARE: what a control brought back must leave, so a rounding never makes it flap.
pub const SPARE: f32 = 2.0;

/// A control's part in [`plan`]: the width it frees (0 when it isn't shown at all), whether
/// it is hidden now, and whether it goes into the menu (the logo shrinks in place).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldItem {
    pub id: &'static str,
    pub save: f32,
    pub hidden: bool,
    pub menu: bool,
}

/// layout.js plan: gives way in order until the bar's `need` fits `room` (less `reserve` for
/// the ⋯ button once anything is in its menu), then brings back, the last to go first, what
/// fits again with [`SPARE`]. What is hidden is always a prefix of the order.
pub fn plan(items: &[FoldItem], need: f32, room: f32, reserve: f32) -> Vec<&'static str> {
    let mut hidden: Vec<&'static str> = items.iter().filter(|i| i.hidden).map(|i| i.id).collect();
    let in_menu = |h: &Vec<&'static str>| items.iter().any(|i| i.menu && h.contains(&i.id));
    let fits = |n: f32, h: &Vec<&'static str>| n <= room - if in_menu(h) { reserve } else { 0.0 };
    let mut n = need;
    for it in items {
        if fits(n, &hidden) {
            break;
        }
        if hidden.contains(&it.id) || it.save <= 0.0 {
            continue;
        }
        hidden.push(it.id);
        n -= it.save;
    }
    for it in items.iter().rev() {
        let Some(at) = hidden.iter().position(|h| *h == it.id) else {
            continue;
        };
        hidden.remove(at);
        if !fits(n + it.save + SPARE, &hidden) {
            hidden.push(it.id);
            break;
        }
        n += it.save;
    }
    hidden
}

/// The bar's fold: what is hidden, each control's width as last drawn, and the width the bar
/// needed then.
#[derive(Clone, Debug, Default)]
pub struct Fold {
    pub hidden: Vec<&'static str>,
    widths: Vec<(&'static str, f32)>,
    /// The bar's width last frame with the title at [`TITLE_MIN`], without the ⋯ button.
    pub need: f32,
    /// The room it had.
    pub room: f32,
}

impl Fold {
    /// Whether control `id` is on the bar (not in the ⋯ menu).
    pub fn shows(&self, id: &str) -> bool {
        !self.hidden.contains(&id)
    }

    /// The width control `id` took when last drawn (with its gap).
    pub fn width(&self, id: &str) -> f32 {
        self.widths.iter().find(|w| w.0 == id).map_or(0.0, |w| w.1)
    }

    fn measured(&mut self, id: &'static str, w: f32) {
        match self.widths.iter_mut().find(|x| x.0 == id) {
            Some(x) => x.1 = w,
            None => self.widths.push((id, w)),
        }
    }

    /// Anything in the ⋯ menu.
    pub fn menu(&self) -> bool {
        self.hidden.iter().any(|h| *h != "logo")
    }

    /// The fold for a bar `room` wide (from what was measured last frame).
    pub fn fit(&mut self, room: f32) {
        self.room = room;
        if self.need <= 0.0 {
            return;
        }
        let items: Vec<FoldItem> = GIVE_WAY
            .iter()
            .map(|&id| {
                let w = self.width(id);
                FoldItem {
                    id,
                    save: if id == "logo" {
                        (w - crate::brand::MARK_W - 4.0).max(0.0)
                    } else {
                        w
                    },
                    hidden: !self.shows(id),
                    menu: id != "logo",
                }
            })
            .collect();
        self.hidden = plan(&items, self.need, room, MORE_W);
    }
}

impl TransportBar {
    /// Whether a field is being typed into (the Workspace's keys wait).
    pub fn typing(&self) -> bool {
        self.tempo_text.is_some() || self.sig_text.is_some()
    }
}

fn set_tempo(bpm: f64, label: &str) -> Value {
    crate::arrange::obj(&[
        ("cmd", "setTempo".into()),
        ("changes", crate::arrange::obj(&[("bpm", Value::Num(bpm))])),
        ("label", label.into()),
    ])
}

/// A field's frame and text (the tempo, the time signature).
fn field_frame(ui: &Ui, rect: egui::Rect, text: &str, hot: bool) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(t::RADIUS_FIELD),
        t::SUNKEN,
        Stroke::new(1.0, if hot { t::LINE_HOVER } else { t::LINE }),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        t::readout(),
        t::TEXT,
    );
}

/// What a typed field did this frame.
enum Typed {
    Editing,
    Done(String),
    Cancelled,
}

/// A one-line field typed into in place of a readout (`name` for AccessKit); Enter or a click
/// elsewhere keeps it, Escape lets it go. Up and Down step a number by `step` (Shift: a tenth).
fn typed_field(
    ui: &mut Ui,
    id: Id,
    name: &str,
    text: &mut String,
    width: f32,
    focus: &mut bool,
    step: Option<f64>,
) -> Typed {
    let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    let has = ui.memory(|m| m.has_focus(id));
    let mut stepped = None;
    if has {
        if let Some(step) = step {
            let (up, down, shift) = ui.input_mut(|i| {
                let shift = i.modifiers.shift;
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp)
                        || i.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown)
                        || i.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                    shift,
                )
            });
            if up || down {
                let by = if shift { step / 10.0 } else { step } * if up { 1.0 } else { -1.0 };
                if let Some(v) = parse_bpm(text) {
                    *text = bpm_text(clamp_bpm(v + by));
                    stepped = Some(text.clone());
                }
            }
        }
    }
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .desired_width(width - 8.0)
            .font(t::readout())
            .align(egui::Align2::CENTER_CENTER),
    );
    r.widget_info(|| WidgetInfo::text_edit(true, String::new(), text.clone(), name));
    // An arrow's step: heard at once, the field still open (drawn this frame, so it keeps
    // the keyboard).
    if let Some(v) = stepped {
        return Typed::Done(v);
    }
    if std::mem::take(focus) {
        r.request_focus();
        // Everything selected, so typing replaces it.
        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            );
            st.cursor.set_char_range(Some(all));
            st.store(ui.ctx(), id);
        }
        return Typed::Editing;
    }
    if has && escape {
        return Typed::Cancelled;
    }
    if r.lost_focus() || (has && enter) {
        if escape {
            return Typed::Cancelled;
        }
        return Typed::Done(text.clone());
    }
    Typed::Editing
}

impl Workspace {
    /// The position (bars.beats.sixteenths and the time), the tempo field, Tap and the time
    /// signature, in the transport bar.
    pub(crate) fn transport_readouts(&mut self, ui: &mut Ui) {
        let tr = self.bridge.transport();
        let secs = tr.position / RATE;
        let meter = self.view.arrange.meter(&self.mirror).clone();
        let pos = meter.position(secs);
        let clock = crate::app::clock(secs);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(128.0, 30.0), Sense::hover());
        resp.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Status, true, "Position");
            i.current_text_value = Some(pos.clone());
            i
        });
        let time = ui.interact(rect, Id::unique("transport-time"), Sense::hover());
        time.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Status, true, "Time");
            i.current_text_value = Some(clock.clone());
            i
        });
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            p.rect_filled(rect, CornerRadius::same(t::RADIUS_FIELD), t::SUNKEN);
            p.text(
                rect.left_center() + Vec2::new(8.0, 0.0),
                Align2::LEFT_CENTER,
                &pos,
                t::readout(),
                t::TEXT,
            );
            p.text(
                rect.right_center() - Vec2::new(8.0, 0.0),
                Align2::RIGHT_CENTER,
                &clock,
                t::small(),
                t::MUTED,
            );
        }
        self.tempo_field(ui);
        self.fold_item(ui, "tap", |w, ui| w.tap_button(ui));
        self.sig_field(ui, &meter, secs);
    }

    fn tempo_field(&mut self, ui: &mut Ui) {
        let bpm = self.mirror.bpm();
        let id = Id::unique("transport-tempo-text");
        let w = 74.0;
        if let Some(mut text) = self.transport.tempo_text.take() {
            let mut focus = std::mem::take(&mut self.transport.focus);
            let r = ui
                .allocate_ui(Vec2::new(w, 30.0), |ui| {
                    typed_field(ui, id, "Tempo", &mut text, w, &mut focus, Some(1.0))
                })
                .inner;
            match r {
                Typed::Editing => self.transport.tempo_text = Some(text),
                Typed::Cancelled => {}
                Typed::Done(s) => {
                    let still = ui.memory(|m| m.has_focus(id));
                    match parse_bpm(&s) {
                        Some(v) if (v - bpm).abs() > 1e-9 => {
                            self.tempo_command(v, "Tempo");
                        }
                        Some(_) => {}
                        None => self.status = "The tempo is a number of beats a minute".into(),
                    }
                    // An arrow's step keeps the field open.
                    if still {
                        self.transport.tempo_text = Some(s);
                    }
                }
            }
            return;
        }
        let shown = self.transport.drag.map_or(bpm, |d| d.1);
        let text = bpm_text(shown);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click_and_drag());
        let resp = resp.on_hover_text(
            "Tempo (beats per minute): drag up or down (Shift: finer), click to type",
        );
        resp.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::SpinButton, true, "Tempo");
            i.current_text_value = Some(text.clone());
            i.value = Some(shown);
            i
        });
        field_frame(ui, rect, &text, resp.hovered() || resp.dragged());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if resp.drag_started() {
            self.transport.drag = Some((bpm, bpm));
        }
        if resp.dragged() {
            if let Some(d) = &mut self.transport.drag {
                let total = ui.input(|i| {
                    i.pointer
                        .press_origin()
                        .zip(i.pointer.interact_pos())
                        .map_or(0.0, |(a, b)| b.y - a.y)
                });
                let fine = ui.input(|i| i.modifiers.shift);
                d.1 = drag_bpm(d.0, total, fine);
            }
        }
        if resp.drag_stopped() {
            if let Some((from, to)) = self.transport.drag.take() {
                if (to - from).abs() > 1e-9 {
                    self.tempo_command(to, "Tempo");
                }
            }
        }
        if resp.clicked() {
            self.transport.tempo_text = Some(bpm_text(bpm));
            self.transport.focus = true;
        }
    }

    /// Sets the song's tempo (its first: the one a song without changes plays at).
    pub fn tempo_command(&mut self, bpm: f64, label: &str) {
        if let Err(e) = self.apply(set_tempo(clamp_bpm(bpm), label)) {
            self.status = e.to_string();
        } else {
            self.status = format!("Tempo {} bpm", bpm_text(clamp_bpm(bpm)));
        }
    }

    fn tap_button(&mut self, ui: &mut Ui) {
        let b = crate::widgets::toggle(ui, "Tap tempo", "Tap", false, t::ACCENT)
            .on_hover_text("Tap tempo: click in time (four taps or more for a steady tempo)");
        if b.clicked() {
            let now = ui.input(|i| i.time);
            self.tap(now);
        }
    }

    /// A tap of Tap tempo at `now` (s): from the second tap on, the song takes the tempo.
    pub fn tap(&mut self, now: f64) {
        if let Some(bpm) = self.transport.tap.tap(now) {
            if (bpm - self.mirror.bpm()).abs() > 1e-9 {
                self.tempo_command(bpm, "Tap tempo");
            }
        } else {
            self.status = "Tap tempo: keep tapping in time".into();
        }
    }

    fn sig_field(&mut self, ui: &mut Ui, meter: &crate::arrange::grid::Meter, secs: f64) {
        let bar = meter.bar_at(meter.map.beat_at(secs.max(0.0)) + 1e-9);
        // The signature in force at the playhead, from the bar where it starts.
        let sig = meter
            .map
            .sigs
            .iter()
            .rev()
            .find(|s| s.bar <= bar.bar)
            .copied();
        let from = sig.map_or(0.0, |s| s.bar);
        let shown = format!("{}/{}", bar.count(), bar.unit);
        let id = Id::unique("transport-sig-text");
        let w = 52.0;
        if let Some(mut text) = self.transport.sig_text.take() {
            let mut focus = std::mem::take(&mut self.transport.focus);
            let r = ui
                .allocate_ui(Vec2::new(w, 30.0), |ui| {
                    typed_field(ui, id, "Time signature", &mut text, w, &mut focus, None)
                })
                .inner;
            match r {
                Typed::Editing => self.transport.sig_text = Some(text),
                Typed::Cancelled => {}
                Typed::Done(s) => self.time_sig_command(from as u32 + 1, &s),
            }
            return;
        }
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
        let resp = resp.on_hover_text(if from > 0.0 {
            format!(
                "Time signature from bar {}: click to type (7/8, 3/4…)",
                from + 1.0
            )
        } else {
            "Time signature: click to type (7/8, 3/4…)".to_string()
        });
        resp.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Button, true, "Time signature");
            i.current_text_value = Some(shown.clone());
            i
        });
        field_frame(ui, rect, &shown, resp.hovered());
        if resp.clicked() {
            self.transport.sig_text = Some(shown);
            self.transport.focus = true;
        }
    }

    /// The time signature typed for bar `bar` (1 is the song's own): `setTimeSig`, or
    /// `removeTimeSig` when emptied after bar 1 (app.js editTimeSig).
    pub fn time_sig_command(&mut self, bar: u32, text: &str) {
        let cmd = match parse_meter(text) {
            Some((beats, unit)) => crate::arrange::obj(&[
                ("cmd", "setTimeSig".into()),
                ("bar", Value::Num(bar as f64)),
                ("beats", Value::Num(beats as f64)),
                ("unit", Value::Num(unit as f64)),
                ("label", "Time signature".into()),
            ]),
            None if text.trim().is_empty() && bar > 1 => crate::arrange::obj(&[
                ("cmd", "removeTimeSig".into()),
                ("bar", Value::Num(bar as f64)),
                ("label", "Remove time signature".into()),
            ]),
            None if text.trim().is_empty() => return,
            None => {
                self.status =
                    "A time signature is beats/unit: 7/8, 3/4, 5/16 (1 to 32 over 1, 2, 4, 8 or 16)"
                        .into();
                return;
            }
        };
        if let Err(e) = self.apply(cmd) {
            self.status = e.to_string();
        }
    }

    /// The CPU meter (cpumeter.js): a short bar and the percentage of each block's time the
    /// engine takes.
    pub(crate) fn cpu_meter(&mut self, ui: &mut Ui) {
        let load = self.bridge.cpu().map_or(0.0, |c| c.load as f64);
        let dt = ui.input(|i| i.stable_dt).min(0.1) as f64;
        // Up at once, down over a quarter second.
        let c = &mut self.transport.cpu;
        *c = if load >= *c {
            load
        } else {
            *c + (load - *c) * (dt / 0.25).min(1.0)
        };
        let v = *c;
        let text = cpu_text(v);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(64.0, 30.0), Sense::hover());
        let resp = resp.on_hover_text(format!(
            "CPU: the audio engine takes {text} of the time each block of audio lasts. Over 100% the sound drops out."
        ));
        resp.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Meter, true, "CPU");
            i.current_text_value = Some(text.clone());
            i.value = Some(v);
            i
        });
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            p.text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                "CPU",
                t::small(),
                t::QUIET,
            );
            let bar = egui::Rect::from_min_size(
                rect.left_center() + Vec2::new(26.0, -3.0),
                Vec2::new(14.0, 6.0),
            );
            p.rect_filled(bar, CornerRadius::same(2), t::SUNKEN);
            let fill = match cpu_level(v) {
                2 => t::RECORD,
                1 => t::MONITOR,
                _ => t::ACCENT,
            };
            let mut f = bar;
            f.set_width(bar.width() * v.clamp(0.0, 1.0) as f32);
            p.rect_filled(f, CornerRadius::same(2), fill);
            p.text(
                rect.right_center(),
                Align2::RIGHT_CENTER,
                &text,
                t::small(),
                t::MUTED,
            );
        }
        if self.bridge.transport().playing {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// The song's title, cut to the room left, then Browser, Session and Mixer.
    pub(crate) fn title_and_views(&mut self, ui: &mut Ui) {
        let room =
            ui.available_width() - self.transport.right_w - self.transport.views_w - 2.0 * t::GAP;
        if room > 24.0 {
            let title = self.title_text();
            let x0 = ui.cursor().min.x;
            ui.allocate_ui(Vec2::new(room.min(320.0), 30.0), |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(title).strong().color(t::TEXT)).truncate(),
                );
            });
            ui.add_space(t::GAP);
            self.transport.title_w = ui.cursor().min.x - x0;
        } else {
            self.transport.title_w = 0.0;
        }
        let x0 = ui.cursor().min.x;
        self.view_buttons(ui);
        self.transport.views_w = ui.cursor().min.x - x0;
    }

    /// Draws control `id` with `draw` when it is on the bar, and measures it (N7d: the fold).
    pub(crate) fn fold_item(
        &mut self,
        ui: &mut Ui,
        id: &'static str,
        draw: impl FnOnce(&mut Self, &mut Ui),
    ) {
        if !self.transport.fold.shows(id) {
            return;
        }
        let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
        let x0 = if rtl {
            ui.cursor().max.x
        } else {
            ui.cursor().min.x
        };
        draw(self, ui);
        let w = if rtl {
            x0 - ui.cursor().max.x
        } else {
            ui.cursor().min.x - x0
        };
        self.transport.fold.measured(id, w.max(0.0));
    }

    /// The logo: the wordmark, or its mark when the bar is short of room; it opens Settings.
    pub(crate) fn logo_item(&mut self, ui: &mut Ui) {
        let tight = !self.transport.fold.shows("logo");
        let x0 = ui.cursor().min.x;
        let r = self.transport.logo.show(ui, tight, t::TEXT);
        let r = r.on_hover_text("Settings: audio, MIDI, keyboard shortcuts and sync");
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Ripple Workspace: Settings"));
        if r.clicked() {
            self.run("settings");
        }
        if !tight {
            self.transport.fold.measured("logo", ui.cursor().min.x - x0);
        }
    }

    /// The bar's width as it stands, for the next frame's fold: the left part (with the title
    /// at its least) and the right part, without the ⋯ button.
    pub(crate) fn fold_measure(&mut self, left: f32, right: f32) {
        let more = if self.transport.fold.menu() {
            MORE_W
        } else {
            0.0
        };
        self.transport.fold.need =
            left - self.transport.title_w + TITLE_MIN + t::GAP + (right - more).max(0.0);
    }

    /// The ⋯ menu of the controls the bar has no room for (layout.js: the page's More
    /// controls), in the bar's order.
    pub(crate) fn more_menu(&mut self, ui: &mut Ui) {
        if !self.transport.fold.menu() {
            return;
        }
        let mut run: Option<String> = None;
        let shows = |id: &str| self.transport.fold.shows(id);
        let rows: Vec<(String, String, bool)> = {
            let mut v = Vec::new();
            let mut row = |id: &str, text: String, cmd: &str, on: bool| {
                if !shows(id) {
                    v.push((text, cmd.to_string(), on));
                }
            };
            row(
                "countin",
                if self.record.count_in == 0 {
                    "Count-in: off".to_string()
                } else {
                    format!("Count-in: {}", self.record.count_in_label())
                },
                "countin",
                true,
            );
            row(
                "overdub",
                format!(
                    "MIDI overdub: {}",
                    if self.record.overdub { "on" } else { "off" }
                ),
                "midi-overdub",
                true,
            );
            let q = crate::record::notes::REC_QUANTS
                .get(self.record.rec_quant)
                .map_or("none", |q| q.0);
            row(
                "rec-quant",
                format!("Record quantise: {}", if q == "none" { "off" } else { q }),
                "rec-quant",
                true,
            );
            row("capture", "Capture MIDI".into(), "capture-midi", true);
            row("tap", "Tap tempo".into(), "tap", true);
            row("link", "Ableton Link".into(), "link", self.usable("link"));
            row(
                "auto-arm",
                format!(
                    "Automation arm: {}",
                    if self.view.arrange.auto.armed {
                        "on"
                    } else {
                        "off"
                    }
                ),
                "automation-arm",
                true,
            );
            let latch = self.view.arrange.auto.latch;
            row(
                "auto-mode",
                if latch {
                    "Automation: Latch (click for Touch)".into()
                } else {
                    "Automation: Touch (click for Latch)".into()
                },
                if latch { "auto-touch" } else { "auto-latch" },
                true,
            );
            row(
                "reenable",
                "Re-enable automation".into(),
                "reenable-automation",
                !self.view.arrange.auto.overrides.is_empty(),
            );
            row("undo", "Undo".into(), "undo", self.song.can_undo());
            row("undo", "Redo".into(), "redo", self.song.can_redo());
            let cpu = self.bridge.cpu().map_or(0.0, |c| c.load as f64);
            row("cpu", format!("CPU: {}", cpu_text(cpu)), "", false);
            row(
                "midimap",
                "MIDI map".into(),
                "midi-map",
                self.usable("midi-map"),
            );
            v
        };
        let r = ui.menu_button(
            egui::RichText::new("\u{2022}\u{2022}\u{2022}").color(t::MUTED),
            |ui| {
                for (text, id, on) in &rows {
                    if ui.add_enabled(*on, egui::Button::new(text)).clicked() {
                        run = Some(id.clone());
                        ui.close();
                    }
                }
            },
        );
        r.response
            .widget_info(|| WidgetInfo::labeled(Role::Button, true, "More controls"));
        let r = r
            .response
            .on_hover_text("More controls: the ones the window has no room for");
        let _ = r;
        match run.as_deref() {
            Some("auto-latch") => self.set_latch(true),
            Some("auto-touch") => self.set_latch(false),
            Some("tap") => {
                let now = ui.input(|i| i.time);
                self.tap(now);
            }
            Some("rec-quant") => {
                self.record.rec_quant =
                    (self.record.rec_quant + 1) % crate::record::notes::REC_QUANTS.len();
            }
            Some("") | None => {}
            Some(id) => {
                self.run(id);
            }
        }
    }

    /// Browser, Session and Mixer (lit while they show), as the page's top bar.
    pub(crate) fn view_buttons(&mut self, ui: &mut Ui) {
        let views = [
            (
                "Browser",
                "browser",
                self.browser.open,
                "Browser: sounds, samples, devices, plug-ins and clips (Ctrl+Alt+B)",
            ),
            (
                "Session",
                "session",
                self.session.open,
                "Session View: launch clips and scenes (Tab)",
            ),
            (
                "Mixer",
                "mixer",
                self.mixer.open,
                "Mixer: every track, return and the master as channel strips (Ctrl+Alt+M)",
            ),
        ];
        for (text, id, on, tip) in views {
            let name = format!("Show {text}");
            let b = crate::widgets::toggle(ui, &name, text, on, t::ACCENT);
            let spot = match id {
                "session" => "session-btn",
                "mixer" => "mixer-btn",
                _ => "browser-btn",
            };
            crate::help::lessons::spot(ui, spot, b.rect);
            if b.on_hover_text(tip).clicked() {
                self.run(id);
            }
        }
    }

    /// Open, Save, Export and Help (the page's file buttons, drawn as its icons, and its
    /// Help), laid right to left.
    pub(crate) fn file_buttons(&mut self, ui: &mut Ui) {
        let files = [
            (
                FileIcon::Open,
                "Open a song",
                "open",
                "Open a song (Ctrl+O)",
            ),
            (
                FileIcon::Save,
                "Save the song",
                "save",
                "Save the song (Ctrl+S)",
            ),
            (
                FileIcon::Export,
                "Export audio",
                "export",
                "Export audio: WAV, FLAC or MP3 (Ctrl+Shift+R)",
            ),
            (FileIcon::Help, "Show Help", "help", "Help: the manual (F1)"),
        ];
        for (icon, name, id, tip) in files.into_iter().rev() {
            let usable = self.usable(id);
            let b = file_button(ui, icon, name, usable);
            if id == "export" {
                crate::help::lessons::spot(ui, "export", b.rect);
            }
            if b.on_hover_text(tip).clicked() {
                self.run(id);
            }
        }
    }
}

/// The file buttons' icons (the page's SVGs, drawn as lines).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FileIcon {
    Open,
    Save,
    Export,
    Help,
}

/// A small square button with a file icon.
pub fn file_button(ui: &mut Ui, icon: FileIcon, name: &str, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(26.0, 26.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fg = if !enabled {
            t::QUIET
        } else if resp.hovered() {
            t::TEXT
        } else {
            t::MUTED
        };
        if resp.hovered() && enabled {
            p.rect_filled(rect, CornerRadius::same(t::RADIUS_FIELD), t::PANEL_2);
        }
        draw_file_icon(p, icon, rect.center(), fg);
    }
    resp
}

/// Draws an icon 16 points square round `c` (the page's 16-unit SVG paths).
fn draw_file_icon(p: &egui::Painter, icon: FileIcon, c: egui::Pos2, fg: egui::Color32) {
    let s = Stroke::new(1.4, fg);
    // The SVG's 0..16 units, centred on `c`.
    let q = |x: f32, y: f32| egui::pos2(c.x + x - 8.0, c.y + y - 8.0);
    let line = |pts: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            pts.iter().map(|(x, y)| q(*x, *y)).collect(),
            s,
        ));
    };
    match icon {
        FileIcon::Open => {
            line(&[
                (1.5, 4.0),
                (1.5, 13.0),
                (13.0, 13.0),
                (14.5, 7.0),
                (4.5, 7.0),
                (3.0, 13.0),
            ]);
            line(&[
                (1.5, 4.0),
                (1.5, 2.75),
                (5.5, 2.75),
                (6.75, 4.25),
                (12.5, 4.25),
                (12.5, 7.0),
            ]);
        }
        FileIcon::Save => {
            line(&[
                (2.5, 2.5),
                (11.5, 2.5),
                (13.5, 4.5),
                (13.5, 13.5),
                (2.5, 13.5),
                (2.5, 2.5),
            ]);
            line(&[(5.0, 2.5), (5.0, 6.0), (10.5, 6.0), (10.5, 2.5)]);
            line(&[(5.0, 13.5), (5.0, 9.0), (11.0, 9.0), (11.0, 13.5)]);
        }
        FileIcon::Export => {
            line(&[(8.0, 10.0), (8.0, 1.75)]);
            line(&[(5.0, 4.5), (8.0, 1.5), (11.0, 4.5)]);
            line(&[(3.0, 7.5), (3.0, 13.5), (13.0, 13.5), (13.0, 7.5)]);
        }
        FileIcon::Help => {
            p.circle_stroke(c, 6.5, s);
            p.text(
                c + Vec2::new(0.0, 0.5),
                Align2::CENTER_CENTER,
                "?",
                t::small(),
                fg,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_tempo_is_a_number_kept_in_range() {
        assert_eq!(parse_bpm("128"), Some(128.0));
        assert_eq!(parse_bpm(" 92,5 "), Some(92.5));
        assert_eq!(parse_bpm("120.123"), Some(120.12));
        assert_eq!(parse_bpm("5"), Some(BPM_MIN));
        assert_eq!(parse_bpm("4000"), Some(BPM_MAX));
        assert_eq!(parse_bpm("fast"), None);
        assert_eq!(parse_bpm(""), None);
        assert_eq!(bpm_text(120.0), "120.00");
    }

    #[test]
    fn a_drag_moves_a_bpm_every_two_points_and_shift_is_finer() {
        assert_eq!(drag_bpm(120.0, -20.0, false), 130.0);
        assert_eq!(drag_bpm(120.0, 20.0, false), 110.0);
        assert_eq!(drag_bpm(120.0, -20.0, true), 120.1);
        assert_eq!(drag_bpm(21.0, 400.0, false), BPM_MIN);
    }

    #[test]
    fn meters_parse_as_lite_js_parse_meter() {
        assert_eq!(parse_meter("7/8"), Some((7, 8)));
        assert_eq!(parse_meter(" 3 / 4 "), Some((3, 4)));
        assert_eq!(parse_meter("3 4"), Some((3, 4)));
        assert_eq!(parse_meter("5"), Some((5, 4)));
        assert_eq!(parse_meter("33/4"), None);
        assert_eq!(parse_meter("4/3"), None);
        assert_eq!(parse_meter("0/4"), None);
        assert_eq!(parse_meter("a/4"), None);
        assert_eq!(parse_meter(""), None);
    }

    #[test]
    fn taps_average_their_intervals_and_a_pause_starts_again() {
        let mut tap = TapTempo::default();
        assert_eq!(tap.tap(10.0), None);
        assert_eq!(tap.tap(10.5), Some(120.0));
        assert_eq!(tap.tap(11.0), Some(120.0));
        // Uneven taps: the average of the intervals.
        assert_eq!(tap.tap(11.6), Some(112.5));
        // A pause: counting again.
        assert_eq!(tap.tap(20.0), None);
        assert_eq!(tap.count(), 1);
        assert_eq!(tap.tap(20.4), Some(150.0));
        // Only the last few count.
        let mut tap = TapTempo::default();
        for i in 0..20 {
            tap.tap(i as f64 * 0.5);
        }
        assert_eq!(tap.count(), TAP_KEEP + 1);
    }

    #[test]
    fn the_cpu_reads_as_cpumeter_js() {
        assert_eq!(cpu_text(0.0), "0%");
        assert_eq!(cpu_text(0.004), "<1%");
        assert_eq!(cpu_text(0.236), "24%");
        assert_eq!(cpu_level(0.2), 0);
        assert_eq!(cpu_level(0.5), 1);
        assert_eq!(cpu_level(0.9), 2);
    }
}
