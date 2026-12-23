//! N7c: the Workspace's side of recording automation (`rec.rs`): each frame the latched
//! passes run on with the playhead and the plug-ins' own windows are heard (their gestures
//! written while recording, else overriding their automation, as the page's onPluginEdits);
//! the transport's Touch/Latch switch (the page's #auto-mode); a plug-in parameter's knob
//! turned or asked to Show automation from its card.

use egui::{Role, Sense, Ui, Vec2, WidgetInfo};
use ripple_bridge::{EditGesture, LiveTarget};
use ripple_song::json::Value;

use super::env;
use super::rec::{Control, HOLD_S, STALE_S};
use crate::app::Workspace;
use crate::tokens as t;

impl Workspace {
    /// Whether the song is recording automation now (the Arm aside): recording, not counting in.
    fn auto_recording(&self) -> bool {
        let tr = self.bridge.transport();
        tr.recording && tr.playing && !tr.counting
    }

    /// Each frame: the plug-ins' edits, then the passes' tick.
    pub(crate) fn auto_rec_frame(&mut self, ctx: &egui::Context) {
        let wall = ctx.input(|i| i.time);
        let edits = self.bridge.take_plugin_edits();
        for e in edits {
            self.plugin_edit(&e, wall);
        }
        let recording = self.auto_recording();
        let playhead = self.playhead();
        let mut out = Vec::new();
        self.view
            .arrange
            .auto
            .tick(recording, playhead, wall, &mut out);
        self.act(out);
        if self.view.arrange.auto.latched_any() {
            ctx.request_repaint();
        }
    }

    /// A plug-in's window moved one of its parameters (or took hold of it, or let it go).
    fn plugin_edit(&mut self, e: &ripple_bridge::PluginEdit, wall: f64) {
        let key = env::plug_key(e.slot, e.id);
        let recording = self.auto_recording();
        let playhead = self.playhead();
        let mut out = Vec::new();
        match e.gesture {
            EditGesture::Begin => {
                self.view.arrange.auto.holding.insert((e.lane, key.clone()));
                if let Some(p) = self
                    .view
                    .arrange
                    .auto
                    .passes
                    .iter_mut()
                    .find(|p| p.lane == e.lane && p.key == key)
                {
                    p.timed = Some(STALE_S);
                }
            }
            EditGesture::End => {
                self.view
                    .arrange
                    .auto
                    .holding
                    .remove(&(e.lane, key.clone()));
                self.view
                    .arrange
                    .auto
                    .let_go(e.lane, &key, playhead, recording, &mut out);
            }
            EditGesture::Move => {
                let Some(v) = e.value else { return };
                let name = self.plugin_param_name(e.lane, e.slot, e.id);
                let version = self.mirror.version;
                let auto = &mut self.view.arrange.auto;
                let points = auto.points(self.mirror.song(), version, e.lane, &key);
                let shown = env::value_at(&points, playhead).unwrap_or(v);
                let held = auto.holding.contains(&(e.lane, key.clone()));
                let c = Control {
                    lane: e.lane,
                    key: &key,
                    points: &points,
                    shown,
                    playhead,
                    recording,
                    target: None,
                    name: &name,
                };
                let pause = if held { STALE_S } else { HOLD_S };
                auto.moved(&c, v, wall, Some(pause), &mut out);
                // The card's knob shows the window's value (devices.js pluginValue).
                if let Some(list) = self.devices.cards.params.get_mut(&(e.lane, e.slot)) {
                    if let Some(q) = list.iter_mut().find(|q| q.id == e.id) {
                        q.value = v;
                        q.text.clear();
                    }
                }
            }
        }
        self.act(out);
    }

    /// A plug-in parameter's name as the card read it, else as the song keeps it.
    fn plugin_param_name(&mut self, lane: usize, slot: i32, id: u32) -> String {
        let plug = self.plugin_entry(lane, slot);
        let plugin = plug
            .as_ref()
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("Plug-in")
            .to_string();
        // Read once from the engine, as the card does.
        if !self.devices.cards.params.contains_key(&(lane, slot)) {
            let list = self.bridge.plugin_params(lane, slot);
            if !list.is_empty() {
                self.devices.cards.params.insert((lane, slot), list);
            }
        }
        let param = self
            .devices
            .cards
            .params
            .get(&(lane, slot))
            .and_then(|l| l.iter().find(|q| q.id == id))
            .map(|q| q.name.clone())
            .or_else(|| {
                plug.as_ref()
                    .and_then(|p| p.get("names"))
                    .and_then(|n| n.get(&id.to_string()))
                    .and_then(Value::as_str)
                    .map(String::from)
            })
            .unwrap_or_else(|| format!("#{id}"));
        format!("{plugin}: {param}")
    }

    /// The song's plug-in entry in `slot` of `lane`.
    fn plugin_entry(&self, lane: usize, slot: i32) -> Option<Value> {
        let room = self.mirror.song().room();
        let tracks = ripple_song::lite::saved_tracks(room);
        tracks
            .get(&lane)?
            .get("plugins")?
            .as_arr()?
            .iter()
            .find(|p| p.get("slot").and_then(Value::as_f64) == Some(slot as f64))
            .cloned()
    }

    /// A plug-in parameter's knob on its card turned (`devices::Act::PlugTurn`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn plug_turn(
        &mut self,
        lane: usize,
        slot: i32,
        id: u32,
        name: &str,
        value: f64,
        shown: f64,
        done: bool,
    ) {
        let key = env::plug_key(slot, id);
        let recording = self.bridge.transport().recording;
        let playhead = self.playhead();
        let version = self.mirror.version;
        let auto = &mut self.view.arrange.auto;
        let points = auto.points(self.mirror.song(), version, lane, &key);
        let plugin = self
            .plugin_entry(lane, slot)
            .and_then(|p| p.get("name").and_then(Value::as_str).map(String::from))
            .unwrap_or_else(|| "Plug-in".into());
        let full = format!("{plugin} {name}");
        let c = Control {
            lane,
            key: &key,
            points: &points,
            shown,
            playhead,
            recording,
            target: Some(LiveTarget::Plugin { lane, slot, id }),
            name: &full,
        };
        let mut out = Vec::new();
        // Committed or not, the plug-in keeps its own value (its settings go into the song when
        // it is saved), so a let-go with nothing written asks for nothing more.
        self.view
            .arrange
            .auto
            .turned(&c, value, done, 0.0, &mut out);
        self.act(out);
    }

    /// Show automation on a plug-in parameter: its name kept with the song (`nameParam`, so
    /// the lane's picker names it), then its lane in automation mode (devices.js plugAuto).
    pub(crate) fn plug_show_auto(
        &mut self,
        lane: usize,
        slot: i32,
        id: u32,
        name: &str,
        value: f64,
    ) {
        let key = env::plug_key(slot, id);
        let named = self
            .plugin_entry(lane, slot)
            .and_then(|p| {
                p.get("names")
                    .and_then(|n| n.get(&id.to_string()))
                    .and_then(Value::as_str)
                    .map(String::from)
            })
            .is_some_and(|n| n == name);
        if !named {
            let cmd = crate::arrange::obj(&[
                ("cmd", "nameParam".into()),
                ("lane", Value::Num(lane as f64)),
                ("slot", Value::Num(slot as f64)),
                ("param", Value::Num(id as f64)),
                ("name", name.into()),
                ("value", Value::Num(value)),
                ("label", "Automate plug-in parameter".into()),
            ]);
            if let Err(e) = self.apply(cmd) {
                self.status = e.to_string();
                return;
            }
        }
        self.view.arrange.auto.set_key(lane, &key);
        self.view.reveal_selected = true;
        if !self.view.arrange.auto.on {
            self.run("automation");
        }
        let plugin = self
            .plugin_entry(lane, slot)
            .and_then(|p| p.get("name").and_then(Value::as_str).map(String::from))
            .unwrap_or_else(|| "Plug-in".into());
        self.status = format!("Automation: {plugin}: {name}");
    }

    /// The write mode: Latch (`on`) or Touch. Going to Touch writes the latched passes.
    pub fn set_latch(&mut self, on: bool) {
        let a = &mut self.view.arrange.auto;
        a.latch = on;
        if !on {
            let playhead = self.playhead();
            let mut out = Vec::new();
            self.view.arrange.auto.finish_latched(playhead, &mut out);
            self.act(out);
        }
        self.status = if on {
            "Latch: a touched control keeps writing its last value until playback stops"
        } else {
            "Touch: writing stops when you let go"
        }
        .into();
    }

    /// The transport's Touch/Latch switch beside the Automation Arm (the page's #auto-mode):
    /// a click picks the other.
    pub(crate) fn write_mode_button(&mut self, ui: &mut Ui) {
        let latch = self.view.arrange.auto.latch;
        let text = if latch { "Latch" } else { "Touch" };
        let font = t::small();
        let galley = ui
            .painter()
            .layout_no_wrap(text.into(), font.clone(), t::TEXT);
        let size = Vec2::new(galley.size().x + 14.0, 22.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let hot = resp.hovered();
        let p = ui.painter();
        p.rect(
            rect,
            egui::CornerRadius::same(4),
            if hot { t::PANEL_2 } else { t::PANEL },
            egui::Stroke::new(1.0, if latch { t::ACCENT } else { t::LINE }),
            egui::StrokeKind::Inside,
        );
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            font,
            if latch { t::TEXT } else { t::MUTED },
        );
        resp.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Button, true, "Automation write mode");
            i.current_text_value = Some(text.into());
            i
        });
        let resp = resp.on_hover_text(
            "Automation write mode: Touch writes while you hold a control, then returns to the envelope; Latch keeps writing the last value until playback stops",
        );
        if resp.clicked() {
            self.set_latch(!latch);
        }
    }
}
