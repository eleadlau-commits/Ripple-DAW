//! The Bin (N7d), as the page's (`index.html` `aside.bin`, app.js renderBin, layout.js
//! binShown): beside the arrangement, the song's recordings from Flowstate that aren't on the
//! time scale yet (lite.js binOf), each with its length and takes. Drag one onto a track to
//! place it there (`moveClip`, one undo step). It shows by itself when it holds something or
//! the song came from Flowstate (a `.briktion` file); "Show or hide the Bin" (`show-bin`)
//! overrides that, remembered on this computer as the page keeps it in localStorage.

use egui::WidgetInfo;
use egui::{pos2, vec2, Align2, CornerRadius, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui};
use ripple_song::json::Value;
use ripple_song::Song;

use crate::app::Workspace;
use crate::tokens as t;

/// The commands this module runs.
pub const USABLE: [&str; 1] = ["show-bin"];

/// Where the choice is remembered (the page's `ripple-lite:bin`): "show" or "hide".
pub const PREF: &str = "bin";

/// A recording in the Bin.
#[derive(Clone, Debug, PartialEq)]
pub struct BinItem {
    /// The item's id as the song keeps it (a string, or a number in old songs).
    pub id: Value,
    pub name: String,
    /// The active take's length (s).
    pub seconds: f64,
    pub takes: usize,
}

/// model.js activeTake: the take `active` names, else the last.
fn active_take(item: &Value) -> Option<&Value> {
    let takes = item.get("takes").and_then(Value::as_arr)?;
    let want = item.get("active");
    want.and_then(|w| takes.iter().find(|t| t.get("id") == Some(w)))
        .or_else(|| takes.last())
}

/// lite.js binOf: the room's voice memos with no place on the time scale, not thrown away,
/// that have a take.
pub fn bin_of(song: &Song) -> Vec<BinItem> {
    let room = song.room_id();
    let mut out = Vec::new();
    for item in song.items() {
        if item.get("room") != Some(&room)
            || item.get("kind").and_then(Value::as_str) != Some("memo")
        {
            continue;
        }
        if item.get("at").is_some_and(|a| !a.is_null())
            || ripple_song::js::truthy(item.get("binned"))
        {
            continue;
        }
        let Some(take) = active_take(item) else {
            continue;
        };
        let name = item
            .get("text")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                take.get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("Recording")
            .to_string();
        out.push(BinItem {
            id: item.get("id").cloned().unwrap_or(Value::Null),
            name,
            seconds: take.get("seconds").and_then(Value::as_f64).unwrap_or(0.0),
            takes: item
                .get("takes")
                .and_then(Value::as_arr)
                .map_or(0, |a| a.len()),
        });
    }
    out
}

/// model.js seconds: `m:ss`.
pub fn seconds_text(n: f64) -> String {
    if !n.is_finite() {
        return String::new();
    }
    let s = ripple_song::js::round(n).max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// An item's second line (app.js renderBin): "0:02 · 1 take".
pub fn item_line(i: &BinItem) -> String {
    format!(
        "{} \u{b7} {} take{}",
        seconds_text(i.seconds),
        i.takes,
        if i.takes == 1 { "" } else { "s" }
    )
}

/// layout.js binShown: the choice made ("show", "hide"), else by itself.
pub fn shown(items: usize, handoff: bool, choice: Option<&str>) -> bool {
    match choice {
        Some("show") => true,
        Some("hide") => false,
        _ => items > 0 || handoff,
    }
}

/// The Bin's state that isn't the song's.
#[derive(Clone, Debug, Default)]
pub struct Bin {
    /// A recording being dragged out: its id and name.
    pub dragging: Option<(Value, String)>,
    /// The panel's rect last drawn (nothing while hidden).
    pub rect: Option<Rect>,
    /// The items as last read, and the song's version and item count they were read at.
    cache: Option<((u64, usize), Vec<BinItem>)>,
}

impl Workspace {
    /// The recordings in the Bin (read again only when the song changed).
    pub fn bin_items(&mut self) -> Vec<BinItem> {
        let key = (self.mirror.version, self.song.items().len());
        match &self.recbin.cache {
            Some((k, items)) if *k == key => items.clone(),
            _ => {
                let items = bin_of(&self.song);
                self.recbin.cache = Some((key, items.clone()));
                items
            }
        }
    }

    /// Whether the Bin shows now.
    pub fn bin_shown(&mut self) -> bool {
        let items = self.bin_items().len();
        shown(
            items,
            self.came_from_flowstate(),
            self.prefs.text(PREF).as_deref(),
        )
    }

    /// The song was opened from a Flowstate room file.
    fn came_from_flowstate(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.path
                .as_ref()
                .and_then(|p| p.extension())
                .is_some_and(|e| e.eq_ignore_ascii_case("briktion"))
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    /// Runs `show-bin`: None if it isn't this module's.
    pub(crate) fn bin_run(&mut self, id: &str) -> Option<()> {
        if id != "show-bin" {
            return None;
        }
        let on = !self.bin_shown();
        self.prefs
            .set(PREF, Some(Value::from(if on { "show" } else { "hide" })));
        self.status = if on {
            "The Bin shows".into()
        } else {
            "The Bin is hidden".into()
        };
        Some(())
    }

    /// The Bin at the right of the arrangement (when it shows), and a recording dragged out
    /// of it.
    pub(crate) fn bin_ui(&mut self, root: &mut Ui) {
        self.bin_drag(root.ctx());
        if !self.bin_shown() || self.mixer.inline() {
            self.recbin.rect = None;
            return;
        }
        let items = self.bin_items();
        let enabled = !self.shell_modal();
        egui::Panel::right("bin")
            .exact_size(t::BIN_W)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(t::PANEL)
                    .inner_margin(egui::Margin::same(12))
                    .stroke(Stroke::new(1.0, t::LINE)),
            )
            .show(root, |ui| {
                self.recbin.rect = Some(ui.max_rect());
                let h = ui.label(
                    egui::RichText::new("BIN")
                        .font(t::small())
                        .strong()
                        .color(t::MUTED),
                );
                h.widget_info(|| WidgetInfo::labeled(Role::Label, true, "Bin"));
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(
                        "Recordings from Flowstate that aren't on the time scale yet. Drag one onto a track.",
                    )
                    .font(t::small())
                    .color(t::QUIET),
                );
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt("bin-list")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.label(egui::RichText::new("Empty").color(t::QUIET));
                        }
                        for it in &items {
                            let w = ui.available_width();
                            let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::drag());
                            resp.widget_info(|| {
                                let mut i =
                                    WidgetInfo::labeled(Role::Button, enabled, &it.name);
                                i.current_text_value = Some(item_line(it));
                                i
                            });
                            let resp = resp.on_hover_text("Drag onto a track to place it");
                            if ui.is_rect_visible(r) {
                                let p = ui.painter();
                                p.rect(
                                    r,
                                    CornerRadius::same(t::RADIUS),
                                    t::PANEL_2,
                                    Stroke::new(
                                        1.0,
                                        if resp.hovered() { t::LINE_HOVER } else { t::LINE },
                                    ),
                                    StrokeKind::Inside,
                                );
                                p.with_clip_rect(r.shrink(2.0)).text(
                                    pos2(r.min.x + 10.0, r.min.y + 15.0),
                                    Align2::LEFT_CENTER,
                                    &it.name,
                                    t::body(),
                                    t::TEXT,
                                );
                                p.text(
                                    pos2(r.min.x + 10.0, r.min.y + 31.0),
                                    Align2::LEFT_CENTER,
                                    item_line(it),
                                    t::small(),
                                    t::MUTED,
                                );
                            }
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                            }
                            if enabled && resp.drag_started() {
                                self.recbin.dragging = Some((it.id.clone(), it.name.clone()));
                            }
                            ui.add_space(6.0);
                        }
                    });
            });
    }

    /// A recording dragged from the Bin: a label follows the pointer; let go over a track's
    /// lane, it is placed there at the time under the pointer (on the grid).
    fn bin_drag(&mut self, ctx: &egui::Context) {
        let Some((id, name)) = self.recbin.dragging.clone() else {
            return;
        };
        let (pos, released, down) = ctx.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.any_released(),
                i.pointer.any_down(),
            )
        });
        if let Some(p) = pos {
            let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("bin-drag"));
            let painter = ctx.layer_painter(layer);
            let g = painter.layout_no_wrap(name, t::small(), t::TEXT);
            let r = Rect::from_min_size(p + vec2(12.0, 8.0), g.size() + vec2(12.0, 6.0));
            painter.rect(
                r,
                CornerRadius::same(t::RADIUS_CHIP),
                t::PANEL_2,
                Stroke::new(1.0, t::ACCENT),
                StrokeKind::Inside,
            );
            painter.galley(r.min + vec2(6.0, 3.0), g, t::TEXT);
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if !(released || !down) {
            return;
        }
        self.recbin.dragging = None;
        let Some(p) = pos else { return };
        if let Some((lane, at)) = self.lane_time_at(p) {
            self.place_recording(&id, lane, at);
        } else if !self.recbin.rect.is_some_and(|r| r.contains(p)) {
            self.status = "Drop it on a track".into();
        }
    }

    /// The track and time (s, on the grid) under a point of the arrangement's lanes.
    pub fn lane_time_at(&self, p: egui::Pos2) -> Option<(usize, f64)> {
        let a = &self.view.arrange;
        if !a.lanes.contains(p) {
            return None;
        }
        let row = a.rows().at(p.y - a.lanes.min.y + self.view.scroll_y)?;
        let lane = a.rows().lanes[row];
        let t = a.time.time((p.x - a.lanes.min.x) as f64);
        Some((lane, a.snap_time(t)))
    }

    /// app.js's drop of a Bin item: `moveClip` onto `lane` at `at` (s).
    pub fn place_recording(&mut self, id: &Value, lane: usize, at: f64) {
        let cmd = crate::arrange::obj(&[
            ("cmd", "moveClip".into()),
            ("id", id.clone()),
            ("at", Value::Num(at.max(0.0))),
            ("lane", Value::Num(lane as f64)),
            ("label", "Place recording".into()),
        ]);
        match self.apply(cmd) {
            Ok(v) => {
                self.view.arrange.answered(&v);
                self.view.selected = lane;
                self.status = "Recording placed".into();
            }
            Err(e) => self.status = e.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bin_shows_by_itself_unless_told() {
        assert!(!shown(0, false, None));
        assert!(shown(1, false, None));
        assert!(shown(0, true, None));
        assert!(shown(0, false, Some("show")));
        assert!(!shown(3, true, Some("hide")));
    }

    #[test]
    fn items_read_as_the_page_writes_them() {
        assert_eq!(seconds_text(2.4), "0:02");
        assert_eq!(seconds_text(125.6), "2:06");
        let i = BinItem {
            id: Value::from("a"),
            name: "Hook idea".into(),
            seconds: 2.0,
            takes: 1,
        };
        assert_eq!(item_line(&i), "0:02 \u{b7} 1 take");
    }
}
