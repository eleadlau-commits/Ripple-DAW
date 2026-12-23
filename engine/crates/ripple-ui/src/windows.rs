//! Panels in windows of their own (N7e), as the page's detach.js: the devices
//! (`window-devices`, Ctrl+Alt+Shift+D) and the browser (`window-browser`, Ctrl+Alt+Shift+B)
//! open in a second window, to put on another screen, and come back when it closes or the
//! command runs again (the mixer's, `window-mixer`, is the mixer's own: `mixer/mod.rs`). The
//! panel itself moves: the same state, drawn by the same code on the same song. egui's
//! immediate viewports: a second native window on the desktop; in the browser and the tests,
//! where there is one window, a window inside it.
//!
//! While a panel is out, its show-or-hide command (Shift+Tab, Ctrl+Alt+B) brings its window to
//! the front, as the page's `detach.focus`. Where each window was is kept on this computer
//! (`Prefs` key `windows`, the page's `ripple-lite:panel-windows`), so it opens there again.

use egui::{Rect, Ui};
use ripple_song::json::{Obj, Value};

use crate::app::Workspace;
use crate::prefs::Prefs;
use crate::tokens as t;

/// The commands this module runs.
pub const USABLE: [&str; 2] = ["window-devices", "window-browser"];
/// The Prefs key for the windows' places.
pub const PREFS: &str = "windows";

/// A panel that can have a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Devices,
    Browser,
}

impl Pane {
    pub fn name(self) -> &'static str {
        match self {
            Pane::Devices => "devices",
            Pane::Browser => "browser",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Pane::Devices => "Devices",
            Pane::Browser => "Browser",
        }
    }
    /// The size it first opens at (detach.js's panels).
    pub fn size(self) -> [f32; 2] {
        match self {
            Pane::Devices => [1280.0, 360.0],
            Pane::Browser => [420.0, 820.0],
        }
    }
    fn viewport(self) -> egui::ViewportId {
        egui::ViewportId::from_hash_of(("ripple-panel", self.name()))
    }
    fn of(id: &str) -> Option<Pane> {
        match id {
            "window-devices" => Some(Pane::Devices),
            "window-browser" => Some(Pane::Browser),
            _ => None,
        }
    }
}

/// Which panels are out, and where their windows were.
#[derive(Clone, Debug, Default)]
pub struct Windows {
    pub devices: bool,
    pub browser: bool,
    /// Each window's place as last seen (outer rect, points), by pane name.
    places: Obj,
    changed: bool,
    /// A window to bring to the front this frame.
    focus: Option<Pane>,
}

/// A place as kept: [left, top, width, height] (detach.js savePlace).
pub fn place_value(r: Rect) -> Value {
    Value::Arr(
        [r.min.x, r.min.y, r.width(), r.height()]
            .iter()
            .map(|v| Value::Num(v.round() as f64))
            .collect(),
    )
}

/// A kept place read back (detach.js windowFeatures: at least 320 by 200).
pub fn place_of(v: Option<&Value>) -> Option<Rect> {
    let a = v?.as_arr()?;
    let n: Vec<f32> = a
        .iter()
        .filter_map(Value::as_f64)
        .map(|x| x as f32)
        .collect();
    if n.len() != 4 || n.iter().any(|x| !x.is_finite()) {
        return None;
    }
    Some(Rect::from_min_size(
        egui::pos2(n[0], n[1]),
        egui::vec2(n[2].max(320.0), n[3].max(200.0)),
    ))
}

impl Windows {
    pub fn from_prefs(p: &Prefs) -> Windows {
        Windows {
            places: p
                .value(PREFS)
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default(),
            ..Windows::default()
        }
    }
    pub fn keep(&mut self, p: &mut Prefs) {
        if std::mem::take(&mut self.changed) {
            p.set(PREFS, Some(Value::Obj(self.places.clone())));
        }
    }
    /// Whether `pane` is in a window of its own.
    pub fn out(&self, pane: Pane) -> bool {
        match pane {
            Pane::Devices => self.devices,
            Pane::Browser => self.browser,
        }
    }
    fn set(&mut self, pane: Pane, on: bool) {
        match pane {
            Pane::Devices => self.devices = on,
            Pane::Browser => self.browser = on,
        }
    }
    /// Where `pane`'s window was.
    pub fn place(&self, pane: Pane) -> Option<Rect> {
        place_of(self.places.get(pane.name()))
    }
    fn saw(&mut self, pane: Pane, r: Rect) {
        let v = place_value(r);
        if self.places.get(pane.name()) != Some(&v) {
            self.places.insert(pane.name(), v);
            self.changed = true;
        }
    }
}

impl Workspace {
    /// Runs the windows' commands, and the panels' own while they are out (they bring the
    /// window to the front). `Some` if it took the command.
    pub(crate) fn windows_run(&mut self, id: &str) -> Option<()> {
        if let Some(pane) = Pane::of(id) {
            let out = !self.windows.out(pane);
            self.windows.set(pane, out);
            match pane {
                Pane::Devices => {
                    if out && !self.devices.shown {
                        self.devices.shown = true;
                        self.devices.prefs_changed = true;
                    }
                }
                Pane::Browser => {
                    if out {
                        self.browser.set_open(true);
                    }
                }
            }
            self.status = match (pane, out) {
                (Pane::Devices, true) => {
                    "The devices are in their own window (Ctrl+Alt+Shift+D brings them back)"
                }
                (Pane::Devices, false) => "The devices are back in the main window",
                (Pane::Browser, true) => {
                    "The browser is in its own window (Ctrl+Alt+Shift+B brings it back)"
                }
                (Pane::Browser, false) => "The browser is back in the main window",
            }
            .into();
            return Some(());
        }
        let pane = match id {
            "devices" => Pane::Devices,
            "browser" => Pane::Browser,
            _ => return None,
        };
        if self.windows.out(pane) {
            self.windows.focus = Some(pane);
            return Some(());
        }
        None
    }

    /// Every frame: the panels that are out, each in its window.
    pub(crate) fn windows_ui(&mut self, ctx: &egui::Context) {
        for pane in [Pane::Devices, Pane::Browser] {
            if self.windows.out(pane) {
                self.pane_window(ctx, pane);
            }
        }
        self.windows.keep(&mut self.prefs);
    }

    fn pane_window(&mut self, ctx: &egui::Context, pane: Pane) {
        let mut builder = egui::ViewportBuilder::default().with_title(pane.title());
        builder = match self.windows.place(pane) {
            Some(r) => builder.with_position(r.min).with_inner_size(r.size()),
            None => builder.with_inner_size(pane.size()),
        };
        let focus = self.windows.focus == Some(pane);
        if focus {
            self.windows.focus = None;
        }
        let closed = ctx.show_viewport_immediate(pane.viewport(), builder, |ui, class| {
            let ctx = ui.ctx().clone();
            let closed = ui.input(|i| i.viewport().close_requested());
            if focus {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if class != egui::ViewportClass::EmbeddedWindow {
                if let Some(r) = ui.input(|i| i.viewport().outer_rect) {
                    self.windows.saw(pane, r);
                }
            }
            egui::CentralPanel::no_frame()
                .frame(egui::Frame::new().fill(t::PANEL))
                .show(ui, |ui| {
                    // Its keys work in its own window too; an embedded one shares the main
                    // window's.
                    if class != egui::ViewportClass::EmbeddedWindow {
                        // The browser's list takes its keys first while it has the keyboard.
                        if pane == Pane::Browser {
                            let acts = crate::browser::view::keys(&ctx, &mut self.browser);
                            self.browser_acts(acts);
                        }
                        self.keys(&ctx);
                    }
                    self.pane_body(ui, pane);
                });
            closed
        });
        if closed {
            self.windows.set(pane, false);
        }
    }

    /// The panel in its window, under the button that brings it back.
    fn pane_body(&mut self, ui: &mut Ui, pane: Pane) {
        let enabled = !self.palette_open() && !self.prompt_open();
        let back = ui
            .horizontal(|ui| {
                crate::widgets::button(
                    ui,
                    "Back into the main window",
                    "Back into the main window",
                    enabled,
                )
                .clicked()
            })
            .inner;
        if back {
            self.run(match pane {
                Pane::Devices => "window-devices",
                Pane::Browser => "window-browser",
            });
            return;
        }
        let rest = Rect::from_min_max(
            egui::pos2(ui.max_rect().min.x, ui.cursor().min.y + 4.0),
            ui.max_rect().max,
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rest));
        match pane {
            Pane::Devices => self.devices_ui(&mut child, true),
            Pane::Browser => self.browser_ui_in(&mut child, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_kept_and_read_back() {
        let r = Rect::from_min_size(egui::pos2(100.4, 50.0), egui::vec2(800.0, 300.0));
        let v = place_value(r);
        assert_eq!(v.to_json(), "[100,50,800,300]");
        assert_eq!(
            place_of(Some(&v)),
            Some(Rect::from_min_size(
                egui::pos2(100.0, 50.0),
                egui::vec2(800.0, 300.0)
            ))
        );
        // Too small: kept to 320 by 200 (windowFeatures).
        let small = ripple_song::json::parse("[0,0,10,10]").unwrap();
        assert_eq!(
            place_of(Some(&small)).unwrap().size(),
            egui::vec2(320.0, 200.0)
        );
        assert!(place_of(None).is_none());
        assert!(place_of(Some(&Value::Null)).is_none());
    }

    #[test]
    fn the_windows_remember_their_places() {
        let mut w = Windows::default();
        let r = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(640.0, 400.0));
        w.saw(Pane::Browser, r);
        let mut p = Prefs::memory();
        w.keep(&mut p);
        let back = Windows::from_prefs(&p);
        assert_eq!(back.place(Pane::Browser), Some(r));
        assert_eq!(back.place(Pane::Devices), None);
    }
}
