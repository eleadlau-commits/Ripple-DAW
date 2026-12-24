//! The mixer (N4): every track, group, return and the master as a channel strip, as the page's
//! (`app/web/lite/mixer.js`, `mixview.js`, `fader.js`; Q, Ctrl+Alt+M or Alt+M). It takes the
//! arrangement's place between the transport and the bottom panel, or (Ctrl+Alt+Shift+M) a
//! window of its own (egui's immediate viewport: a second native window on the desktop, a
//! floating window inside the page in the browser and in the tests).
//!
//! - `model.rs` the strips read from the mirror through ripple-song's rules (tracksOf,
//!   returnsOf, masterOf; the groups and the routes' loop check from `lite::Lanes`), and the
//!   route menus' choices.
//! - `fader.rs` the controls: the fader's law and the fader with its meter, the meters'
//!   ballistics (peak, peak tick, average), the value boxes, Performance Impact.
//! - `view.rs` how it looks on this computer (Configure Mixer's sections, sends as dials or
//!   sliders, the strips' width, Track Delay's unit: kept in [`Prefs`]), Track Delay typed in,
//!   Unsolo all.
//! - `strip.rs` a strip drawn and what its controls ask.
//!
//! Every edit is a ripple-song command, one undo step (`setTrack`, `setReturn`, `setMaster`,
//! `setTrackDelay`, `addReturn`, a `batch` for Unsolo all). A fader, pan or send is heard while
//! it moves (ripple-bridge `live`) and is one step when let go; automated, it follows its
//! envelope as the song plays and moving it overrides it (or, with the Automation Arm on while
//! recording, writes it), as the track heads' knobs do.

#[cfg(not(target_arch = "wasm32"))]
pub mod bench;
pub mod fader;
pub mod model;
pub mod slots;
mod strip;
pub mod view;

use std::rc::Rc;

use egui::{pos2, vec2, Align2, CornerRadius, Id, Rect, Role, Sense, Stroke, Ui, WidgetInfo};

use crate::app::View;
use crate::arrange::menus::{self, Answer, Item, Menu, MenuKind};
use crate::arrange::Action;
use crate::automation::{MASTER_LANE, RETURN_LANE};
use crate::bridge::{Bridge, Meters, Transport, RATE};
use crate::mirror::Mirror;
use crate::prefs::Prefs;
use crate::tokens as t;
use fader::Level;
use model::{Model, SENDS};
use view::{MixView, SECTIONS};

/// The mixer's commands this build runs.
pub const USABLE: [&str; 5] = [
    "mixer",
    "window-mixer",
    "configure-mixer",
    "mixer-sends-sliders",
    "unsolo-all",
];

/// The CPU readings of the strips (Performance Impact), when the engine gives them.
pub use ripple_bridge::CpuLoads as Loads;

/// Which route menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    In,
    Tap,
    Out,
    MidiTo,
    /// N7f: the master's Cue Out.
    Cue,
}

/// An open route menu.
#[derive(Clone, Debug)]
pub(crate) struct RouteMenu {
    pub lane: usize,
    pub which: Route,
    pub at: egui::Pos2,
    pub fresh: bool,
}

/// The meters as shown: each track's (by lane), each return's, the master's two.
#[derive(Clone, Debug)]
pub struct Bank {
    tracks: Vec<Level>,
    returns: [Level; SENDS],
    master: [Level; 2],
}

impl Default for Bank {
    fn default() -> Self {
        Bank {
            tracks: Vec::new(),
            returns: [Level::default(); SENDS],
            master: [Level::default(); 2],
        }
    }
}

impl Bank {
    /// The engine's meters this frame (`dt` seconds after the last).
    pub fn feed(&mut self, m: &Meters, dt: f32) {
        if self.tracks.len() < m.tracks.len() {
            self.tracks.resize(m.tracks.len(), Level::default());
        }
        // N7f: the true power where the engine measures it (a lane it didn't report is silent).
        let pw = m.power.as_ref();
        let of = |v: Option<&Vec<f32>>, i: usize| v.map(|v| v.get(i).copied().unwrap_or(0.0));
        for (i, l) in self.tracks.iter_mut().enumerate() {
            l.feed(
                m.tracks.get(i).copied().unwrap_or(0.0),
                of(pw.map(|p| &p.tracks), i),
                dt,
            );
        }
        for (i, l) in self.returns.iter_mut().enumerate() {
            l.feed(
                m.returns.get(i).copied().unwrap_or(0.0),
                of(pw.map(|p| &p.returns), i),
                dt,
            );
        }
        self.master[0].feed(m.master[0], pw.map(|p| p.master[0]), dt);
        self.master[1].feed(m.master[1], pw.map(|p| p.master[1]), dt);
    }

    pub fn moving(&self) -> bool {
        self.tracks.iter().any(Level::moving)
            || self.returns.iter().any(Level::moving)
            || self.master.iter().any(Level::moving)
    }

    /// A strip's channels: a track's lane, `RETURN_LANE + r`, the master's.
    pub fn of(&self, lane: usize) -> &[Level] {
        if lane == MASTER_LANE {
            &self.master
        } else if lane >= RETURN_LANE {
            let r = lane - RETURN_LANE;
            self.returns.get(r..r + 1).unwrap_or(&[])
        } else {
            self.tracks.get(lane..lane + 1).unwrap_or(&[])
        }
    }
}

/// The mixer's state: shown or not, its window, its look, what it is doing.
pub struct Mixer {
    pub open: bool,
    /// In a window of its own.
    pub detached: bool,
    pub view: MixView,
    /// How far the tracks and returns are scrolled (points from the left).
    pub scroll: f32,
    /// A scroll to make next frame (the bench's script, a strip brought into view).
    pub scroll_to: Option<f32>,
    model: Option<(u64, Rc<Model>)>,
    pub bank: Bank,
    pub loads: Option<Loads>,
    pub(crate) st: strip::State,
    menu: Option<Menu>,
    /// Configure Mixer asked from the palette: opens at the mixer's top next frame.
    menu_asked: bool,
    /// The section a right-click opened the menu on.
    menu_on: Option<&'static str>,
    /// The strips' width when a resize began.
    resize_from: Option<f32>,
    /// N7f: the Cue Out the engine was told last (None: not yet).
    pub cue_sent: Option<u8>,
}

impl Default for Mixer {
    fn default() -> Self {
        Mixer {
            open: false,
            detached: false,
            view: MixView::default(),
            scroll: 0.0,
            scroll_to: None,
            model: None,
            bank: Bank::default(),
            loads: None,
            st: strip::State::default(),
            menu: None,
            menu_asked: false,
            menu_on: None,
            resize_from: None,
            cue_sent: None,
        }
    }
}

impl Mixer {
    /// As this computer remembers its look.
    pub fn from_prefs(p: &Prefs) -> Mixer {
        Mixer {
            view: MixView::from_prefs(p),
            ..Mixer::default()
        }
    }

    /// Remembers its look.
    pub fn keep(&self, p: &mut Prefs) {
        self.view.keep(p);
    }

    /// Whether it takes the arrangement's place now.
    pub fn inline(&self) -> bool {
        self.open && !self.detached
    }

    /// A new song: what was held and open goes.
    pub fn forget(&mut self) {
        self.model = None;
        self.st = strip::State::default();
        self.menu = None;
        self.bank = Bank::default();
        self.scroll = 0.0;
    }

    /// Closes a menu of the mixer's, if one is open (Escape). Whether one was.
    pub fn escape(&mut self) -> bool {
        let open = self.menu.is_some() || self.st.route.is_some();
        self.menu = None;
        self.st.route = None;
        open
    }

    /// Whether a text field of the mixer has the keyboard (Track Delay being typed).
    pub fn typing(&self) -> bool {
        self.st.delay_edit.is_some()
    }

    /// The strips of the mirror's song (read again when it changes).
    pub fn model(&mut self, mirror: &Mirror) -> Rc<Model> {
        match &self.model {
            Some((v, m)) if *v == mirror.version => m.clone(),
            _ => {
                let m = Rc::new(Model::of(mirror.song()));
                self.model = Some((mirror.version, m.clone()));
                m
            }
        }
    }

    /// The engine's meters this frame (`dt` seconds after the last).
    pub fn feed(&mut self, m: &Meters, dt: f32) {
        self.bank.feed(m, dt);
    }

    /// Whether a meter still moves (the frames keep coming while it falls).
    pub fn moving(&self) -> bool {
        self.open && self.bank.moving()
    }

    /// A strip's meter as shown, the louder channel (tests read it).
    pub fn level(&self, lane: usize) -> Option<Level> {
        self.bank
            .of(lane)
            .iter()
            .copied()
            .reduce(|a, b| if a.peak.level >= b.peak.level { a } else { b })
    }
}

/// Runs one of the mixer's commands; None if `id` isn't one.
pub fn run(id: &str, m: &mut Mixer, mirror: &Mirror) -> Option<Vec<Action>> {
    let mut out = Vec::new();
    match id {
        "mixer" => {
            m.open = !m.open;
            if !m.open {
                m.detached = false;
            }
        }
        "window-mixer" => {
            if m.open && m.detached {
                m.detached = false;
                out.push(Action::Status(
                    "The mixer is back in the main window".into(),
                ));
            } else {
                m.open = true;
                m.detached = true;
                out.push(Action::Status(
                    "The mixer is in its own window (Ctrl+Alt+Shift+M brings it back)".into(),
                ));
            }
        }
        "configure-mixer" => {
            m.open = true;
            m.menu_asked = true;
        }
        "mixer-sends-sliders" => {
            m.view.sliders = !m.view.sliders;
        }
        "unsolo-all" => {
            let model = Model::of(mirror.song());
            match view::unsolo(&model) {
                Some(c) => out.push(Action::Apply(c)),
                None => out.push(Action::Status("Nothing is soloed".into())),
            }
        }
        _ => return None,
    }
    Some(out)
}

/// The menu's items: Show Sends as Sliders (on a send), Hide Section (on a section), then
/// Configure Mixer's sections and Show All (mixview.js openMixMenu).
pub fn menu_items(v: &MixView, section: Option<&str>) -> Vec<Item> {
    let mut items = Vec::new();
    if section == Some("sends") {
        items.push(Item::new(
            "sliders",
            if v.sliders {
                "Show Sends as Dials"
            } else {
                "Show Sends as Sliders"
            },
        ));
    }
    if let Some((_, name)) = SECTIONS.iter().find(|s| Some(s.0) == section) {
        items.push(Item::new("hide", format!("Hide Section ({name})")));
    }
    if !items.is_empty() {
        items.push(Item::Sep);
    }
    for (id, name) in SECTIONS {
        items.push(Item::toggle(section_item(id), name, v.shows(id)));
    }
    items.push(Item::new("all", "Show All"));
    items
}

fn section_item(id: &str) -> &'static str {
    match id {
        "impact" => "section:impact",
        "io" => "section:io",
        "sends" => "section:sends",
        "returns" => "section:returns",
        "slots" => "section:slots",
        _ => "section:xfade",
    }
}

/// What a pick in the menu does to the view.
pub fn menu_pick(v: &mut MixView, on: Option<&str>, id: &str) {
    match id {
        "sliders" => v.sliders = !v.sliders,
        "hide" => {
            if let Some(s) = on {
                v.set_section(s, false);
            }
        }
        "all" => v.hidden.clear(),
        other => {
            if let Some(s) = other.strip_prefix("section:") {
                let on = v.shows(s);
                v.set_section(s, !on);
            }
        }
    }
}

/// The mixer in `ui`'s whole space. `enabled`: no dialog is over it.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    m: &mut Mixer,
    view: &mut View,
    mirror: &Mirror,
    bridge: &dyn Bridge,
    tr: Transport,
    enabled: bool,
) -> Vec<Action> {
    let model = m.model(mirror);
    let area = ui.max_rect();
    ui.painter().rect_filled(area, CornerRadius::ZERO, t::BG);
    let ext = bridge
        .audio_setup()
        .map_or(0, |s| model::ext_pairs(s.outputs));
    // Link Audio is the desktop engine's.
    let link = !cfg!(target_arch = "wasm32") && bridge.audio_setup().is_some();
    let inputs = view.arrange.inputs.clone();
    let Mixer {
        view: mv,
        scroll,
        scroll_to,
        bank,
        loads,
        st,
        menu,
        menu_asked,
        menu_on,
        resize_from,
        ..
    } = m;
    let mut cx = strip::Cx {
        a: &mut view.arrange,
        selected: &mut view.selected,
        model: &model,
        song: mirror.song(),
        version: mirror.version,
        playhead: tr.position / RATE,
        recording: tr.recording,
        enabled,
        ext,
        cue: mv.cue,
        link,
        inputs: &inputs,
        out: Vec::new(),
        sections: Vec::new(),
    };
    let w = mv.width;
    let pad = 10.0;
    let inner = area.shrink2(vec2(pad, 0.0));
    let top = area.min.y + pad;
    let bottom = area.max.y - t::SCROLLBAR - 4.0;
    let lay = strip::Layout::of(mv, &model, loads.is_some(), bottom - top);

    // The master at the right, always in view.
    let master_r = Rect::from_min_max(pos2(inner.max.x - w - 8.0, top), pos2(inner.max.x, bottom));
    let lanes_r = Rect::from_min_max(pos2(inner.min.x, top), pos2(master_r.min.x - 14.0, bottom));

    // What scrolls: the tracks shown, then the returns (or the button that shows them), "+".
    let shown: Vec<usize> = model
        .tracks
        .iter()
        .filter(|s| !s.hidden)
        .map(|s| s.lane)
        .collect();
    let step = w + t::STRIP_GAP;
    let returns_on = mv.shows("returns");
    let can_add = model.returns.len() < model::MAX_RETURNS;
    let rets_x = shown.len() as f32 * step + 14.0;
    let rets_w = if !returns_on {
        0.0
    } else if model.returns_hidden {
        14.0 + 110.0
    } else {
        14.0 + model.returns.len() as f32 * step + if can_add { 40.0 } else { 0.0 }
    };
    let content_w = rets_x + rets_w;
    let max_scroll = (content_w - lanes_r.width()).max(0.0);
    if let Some(x) = scroll_to.take() {
        *scroll = x;
    }
    // The wheel (either way) and a trackpad scroll it sideways.
    if enabled && ui.rect_contains_pointer(lanes_r) {
        let d = ui.input(|i| i.smooth_scroll_delta);
        *scroll -= if d.x.abs() > d.y.abs() { d.x } else { d.y };
    }
    *scroll = scroll.clamp(0.0, max_scroll);

    // The whole mixer for AccessKit.
    let whole = ui.interact(area, Id::unique("mixer-area"), Sense::click());
    whole.widget_info(|| WidgetInfo::labeled(Role::Group, true, "Mixer"));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .id_salt("mixer-strips")
            .accessibility_parent(whole.id),
    );
    let c = &mut child;
    let clip = lanes_r.expand2(vec2(0.0, 2.0));
    let load = |lanes: Option<&Vec<f32>>, i: usize| lanes.and_then(|l| l.get(i)).copied();

    // The track strips on screen (only those: 500 tracks cost a screenful).
    let first = (*scroll / step).floor().max(0.0) as usize;
    let last = (((*scroll + lanes_r.width()) / step).ceil() as usize + 1).min(shown.len());
    for (i, lane) in shown.iter().enumerate().take(last).skip(first) {
        let x = lanes_r.min.x + i as f32 * step - *scroll;
        let r = Rect::from_min_size(pos2(x, top), vec2(w, bottom - top));
        if let Some(s) = model.tracks.get(*lane) {
            let ld = loads
                .as_ref()
                .map(|l| load(Some(&l.tracks), *lane).unwrap_or(0.0));
            strip::strip(c, &mut cx, st, mv, s, r, clip, &lay, bank.of(*lane), ld);
        }
    }

    // The returns: their strips, or (hidden with the song) a button that shows them.
    if returns_on {
        let x0 = lanes_r.min.x + rets_x - *scroll;
        let sep = x0 - 7.0;
        if sep > lanes_r.min.x && sep < lanes_r.max.x {
            c.painter()
                .vline(sep, top..=bottom, Stroke::new(1.0, t::LINE));
        }
        let x0 = x0 + 7.0;
        if model.returns_hidden {
            let r = Rect::from_min_size(pos2(x0, top), vec2(104.0, 28.0));
            if r.intersects(clip) {
                let label = format!("Returns ({})", model.returns.len());
                let b = c.interact(
                    r.intersect(clip),
                    Id::unique("mixer-returns-show"),
                    Sense::click(),
                );
                b.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, "Show return tracks"));
                let b = crate::widgets::hover_text(b, || {
                    String::from(
                    "The return tracks are hidden (they still play): click to show them (Ctrl+Alt+Shift+H)",
                )
                });
                strip::chip_paint(c, r, clip, &label, b.hovered(), false, t::ACCENT);
                if enabled && b.clicked() {
                    cx.out.push(Action::Run("returns-shown".into()));
                }
            }
        } else {
            for (i, s) in model.returns.iter().enumerate() {
                let x = x0 + i as f32 * step;
                let r = Rect::from_min_size(pos2(x, top), vec2(w, bottom - top));
                if r.intersects(clip) {
                    let ld = loads
                        .as_ref()
                        .map(|l| load(Some(&l.returns), i).unwrap_or(0.0));
                    strip::strip(c, &mut cx, st, mv, s, r, clip, &lay, bank.of(s.lane), ld);
                }
            }
            if can_add {
                let x = x0 + model.returns.len() as f32 * step;
                let r = Rect::from_min_size(pos2(x, top), vec2(34.0, 34.0));
                if r.intersects(clip) {
                    let b = c.interact(
                        r.intersect(clip),
                        Id::unique("mixer-add-return"),
                        Sense::click(),
                    );
                    b.widget_info(|| {
                        WidgetInfo::labeled(Role::Button, enabled, "Add return track")
                    });
                    let b = crate::widgets::hover_text(b, || {
                        String::from("Add a return track (Ctrl+Alt+T)")
                    });
                    strip::chip_paint(c, r, clip, "+", b.hovered(), false, t::ACCENT);
                    if enabled && b.clicked() {
                        cx.out.push(Action::Apply(crate::arrange::obj(&[
                            ("cmd", "addReturn".into()),
                            ("label", "Add return track".into()),
                        ])));
                    }
                }
            }
        }
    }

    // The master, last, always in view.
    if let Some(s) = model.master.as_ref() {
        let ld = loads.as_ref().map(|l| l.master);
        let full = Rect::from_min_max(master_r.min, master_r.max);
        c.painter().vline(
            master_r.min.x - 7.0,
            top..=bottom,
            Stroke::new(1.0, t::LINE),
        );
        strip::strip(
            c,
            &mut cx,
            st,
            mv,
            s,
            full,
            full.expand(2.0),
            &lay,
            bank.of(MASTER_LANE),
            ld,
        );
    }

    // The strips' width: drag the edge right of the first strip shown (double-click: back to
    // the page's 88 points). Every strip takes it.
    if let Some(&lane0) = shown.get(first) {
        let _ = lane0;
        let x = lanes_r.min.x + first as f32 * step - *scroll + w + t::STRIP_GAP / 2.0;
        let r = Rect::from_center_size(pos2(x, top + 15.0), vec2(6.0, 30.0));
        if r.intersects(clip) {
            let h = c.interact(
                r.intersect(clip),
                Id::unique("mixer-width"),
                Sense::click_and_drag(),
            );
            h.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::Slider, enabled, "Strip width");
                i.value = Some(w as f64);
                i
            });
            let h = h
                .on_hover_text(
                    "Drag to make the strips wider or narrower (double-click: as they were)",
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if enabled {
                if h.drag_started() {
                    *resize_from = Some(w);
                }
                if h.dragged() {
                    if let (Some(from), Some(d)) = (
                        *resize_from,
                        c.input(
                            |i| match (i.pointer.interact_pos(), i.pointer.press_origin()) {
                                (Some(p), Some(o)) => Some(p.x - o.x),
                                _ => None,
                            },
                        ),
                    ) {
                        mv.width = (from + d)
                            .clamp(view::STRIP_W_MIN, view::STRIP_W_MAX)
                            .round();
                    }
                }
                if h.drag_stopped() {
                    *resize_from = None;
                }
                if h.double_clicked() {
                    mv.width = view::STRIP_W;
                }
            }
            if h.hovered() || h.dragged() {
                c.painter()
                    .vline(x, r.y_range(), Stroke::new(2.0, t::ACCENT));
            }
        }
    }

    // The scroll bar along the foot.
    let bar = Rect::from_min_max(
        pos2(lanes_r.min.x, area.max.y - t::SCROLLBAR - 2.0),
        pos2(lanes_r.max.x, area.max.y - 2.0),
    );
    if max_scroll > 0.0 {
        let frac = lanes_r.width() / content_w;
        let tw = (bar.width() * frac).max(24.0);
        let tx = bar.min.x + (bar.width() - tw) * (*scroll / max_scroll);
        let thumb = Rect::from_min_size(pos2(tx, bar.min.y), vec2(tw, bar.height()));
        let sb = c.interact(bar, Id::unique("mixer-scrollbar"), Sense::click_and_drag());
        sb.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::ScrollBar, enabled, "Mixer scroll");
            i.value = Some(*scroll as f64);
            i
        });
        if enabled && (sb.dragged() || sb.clicked()) {
            if let Some(p) = sb.interact_pointer_pos() {
                let u =
                    ((p.x - bar.min.x - tw / 2.0) / (bar.width() - tw).max(1.0)).clamp(0.0, 1.0);
                *scroll = u * max_scroll;
            }
        }
        c.painter()
            .rect_filled(bar, CornerRadius::same(4), t::PANEL);
        c.painter().rect_filled(
            thumb,
            CornerRadius::same(4),
            if sb.hovered() || sb.dragged() {
                t::LINE_HOVER
            } else {
                t::LINE
            },
        );
    }

    // A right-click anywhere on the mixer: Configure Mixer (Hide Section on a section, the
    // sends' look on a send), as Live 13.
    let secondary = c.input(|i| {
        i.pointer
            .secondary_clicked()
            .then(|| i.pointer.interact_pos())
            .flatten()
    });
    // A right-click on a device slot browses for it instead (mixslots.js).
    let on_slot = st
        .slot_acts
        .iter()
        .any(|a| matches!(a, slots::SlotAct::Browse(_)));
    if enabled {
        if let Some(p) = secondary.filter(|p| area.contains(*p) && !on_slot) {
            let on = cx
                .sections
                .iter()
                .rev()
                .find(|(r, _)| r.contains(p))
                .map(|(_, s)| *s);
            *menu_on = on;
            *menu = Some(Menu {
                kind: MenuKind::Named("Mixer menu"),
                items: menu_items(mv, on),
                pos: p,
                fresh: true,
            });
        }
        if std::mem::take(menu_asked) {
            *menu_on = None;
            *menu = Some(Menu {
                kind: MenuKind::Named("Mixer menu"),
                items: menu_items(mv, None),
                pos: pos2(area.center().x - 100.0, area.min.y + 40.0),
                fresh: true,
            });
        }
    }
    if let Some(mm) = menu.as_mut() {
        match menus::show(ui.ctx(), mm) {
            Answer::Open => {}
            Answer::Closed => *menu = None,
            Answer::Picked(id) => {
                menu_pick(mv, *menu_on, id);
                *menu = None;
            }
        }
    }

    // A route menu open: its choices.
    strip::route_menu(ui, &mut cx, st);
    // N7f: Cue Out picked (this computer's: the Workspace tells the engine).
    if let Some(k) = st.cue_pick.take() {
        mv.cue = k;
    }

    // A press on the mixer's empty space lets the clips and time selected go.
    if enabled && whole.clicked() {
        cx.a.sel.clear();
    }
    let _ = Align2::CENTER_CENTER;
    std::mem::take(&mut cx.out)
}

impl crate::app::Workspace {
    /// N7f: the engine plays the previews and the metronome to Cue Out (this computer's, sent
    /// once it runs and again when it is picked; mixer.js `engine.cueOut`).
    pub(crate) fn cue_frame(&mut self) {
        let k = self.mixer.view.cue;
        if self.mixer.cue_sent != Some(k) {
            self.bridge.set_cue_out(k);
            self.mixer.cue_sent = Some(k);
        }
    }
}
