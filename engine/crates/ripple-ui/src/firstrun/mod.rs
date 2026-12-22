//! The first run (N5), as the page's (`app/web/lite/firstrun.js`): a short flow that sets up the
//! audio (Audio and MIDI setup's body), then starts a song from a template ([`templates`]); a
//! six-step tour of the app that can be skipped and taken again from the palette (`tour`); and
//! What's new, read from the CHANGELOG (`whats-new`).
//!
//! It shows once per computer (the prefs' `firstrun`), never when the app opens a song it was
//! given, and never in a Workspace made for a test (their prefs are in memory: nothing starts on
//! its own). "New song from a template…" opens the flow at its templates.

pub mod templates;

use crate::audio_setup::AudioSetupState;
use crate::bridge::Bridge;
use crate::prefs::Prefs;
use crate::tokens as t;
use egui::{Color32, Id, Key, Rect, Role, Stroke, WidgetInfo};
use ripple_song::json::Value;

/// The prefs' keys (the page's `ripple-lite:firstrun`, `tour`, `news-seen`).
pub const DONE: &str = "firstrun";
pub const TOUR_DONE: &str = "tour";
pub const SEEN: &str = "news-seen";

/// The CHANGELOG, built in.
pub const CHANGELOG: &str = include_str!("../../../../../CHANGELOG.md");

/// A release of the CHANGELOG.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub title: String,
    pub items: Vec<String>,
}

/// The CHANGELOG as releases, newest first: each `## ` heading a release, each `- ` line under
/// it a change (a line indented under one continues it): firstrun.js parseChangelog.
pub fn parse_changelog(text: &str) -> Vec<Release> {
    let mut out: Vec<Release> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        if let Some(t) = line.strip_prefix("## ") {
            out.push(Release {
                title: t.trim().to_string(),
                items: Vec::new(),
            });
            continue;
        }
        let Some(cur) = out.last_mut() else {
            continue;
        };
        if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            cur.items.push(item.trim().to_string());
        } else if line.starts_with(char::is_whitespace) && !line.trim().is_empty() {
            if let Some(last) = cur.items.last_mut() {
                last.push(' ');
                last.push_str(line.trim());
            }
        }
    }
    out.retain(|r| !r.title.is_empty());
    out
}

/// The releases newer than the one last seen (all when none was; none when it is the newest).
pub fn unseen<'a>(all: &'a [Release], seen: Option<&str>) -> &'a [Release] {
    match seen.and_then(|s| all.iter().position(|r| r.title == s)) {
        Some(i) => &all[..i],
        None => all,
    }
}

/// A step of the tour: what it points at (a place the Workspace names), its title and words.
pub const TOUR: [(&str, &str, &str); 6] = [
    ("transport", "Play and record", "Space plays and stops. Arm a track, then R records."),
    ("arrangement", "Arrangement", "Your song on a timeline. Drag clips to move them. Double-click an instrument track for a MIDI clip."),
    ("browser", "Browser", "Sounds, devices and samples. Drag one onto a track."),
    ("session", "Session View", "Launch loops and scenes to try ideas. Tab switches views."),
    ("devices", "Devices", "The selected track\u{2019}s instrument and effects. + adds one."),
    ("palette", "Every command", "Ctrl+K finds any command, this tour and What\u{2019}s new too."),
];

/// Which step of the flow shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Audio,
    Start,
}

/// The flow while it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flow {
    pub step: Step,
    /// Opened for one step only: just the audio (from the palette), or straight to the
    /// templates (New from Template).
    pub only: bool,
}

/// What the first run asks the Workspace to do.
#[derive(Clone, Debug, PartialEq)]
pub enum FirstAct {
    /// Open a template (the flow ends once it has).
    Template(String),
}

#[derive(Default)]
pub struct FirstRun {
    pub flow: Option<Flow>,
    /// The tour's step while it shows.
    pub tour: Option<usize>,
    pub news: bool,
    pub audio: AudioSetupState,
    /// Where the tour's steps point: the places the Workspace drew this frame (a step whose
    /// place isn't here sits in the middle).
    pub targets: Vec<(&'static str, Rect)>,
}

impl FirstRun {
    /// Whether anything of it shows (it has the keyboard then).
    pub fn showing(&self) -> bool {
        self.flow.is_some() || self.tour.is_some() || self.news
    }

    /// At the app's start: the flow on a first run, else a note after an update. Returns the
    /// note for the status line.
    pub fn start(&mut self, prefs: &mut Prefs) -> Option<String> {
        if prefs.flag(DONE) != Some(true) {
            self.open(Flow {
                step: Step::Audio,
                only: false,
            });
            return None;
        }
        let all = parse_changelog(CHANGELOG);
        let newest = all.first()?;
        let seen = prefs.text(SEEN);
        if seen.as_deref() == Some(newest.title.as_str()) {
            return None;
        }
        if seen.is_none() {
            prefs.set(SEEN, Some(Value::Str(newest.title.clone())));
            return None;
        }
        Some(format!(
            "Updated: {}. What\u{2019}s new is in the palette (Ctrl+K).",
            newest.title
        ))
    }

    pub fn open(&mut self, flow: Flow) {
        self.flow = Some(flow);
        self.audio = AudioSetupState::default();
    }

    /// Skipped: an empty song, and the flow doesn't come back (the tour stays in the palette).
    pub fn skip(&mut self, prefs: &mut Prefs) {
        if self.flow.is_some_and(|f| !f.only) {
            finished(prefs);
        }
        self.flow = None;
    }

    /// A template opened from the flow: done, and the tour starts if it never ran.
    pub fn opened(&mut self, prefs: &mut Prefs) {
        let first = self.flow.is_some_and(|f| !f.only);
        if self.flow.is_some() {
            finished(prefs);
        }
        self.flow = None;
        if first && prefs.flag(TOUR_DONE) != Some(true) {
            self.tour = Some(0);
        }
    }

    /// Ends the tour (skipped or finished): it doesn't start on its own again.
    pub fn end_tour(&mut self, prefs: &mut Prefs) {
        if self.tour.take().is_some() {
            prefs.set(TOUR_DONE, Some(Value::Bool(true)));
        }
    }

    pub fn step_tour(&mut self, by: i32, prefs: &mut Prefs) {
        let Some(i) = self.tour else {
            return;
        };
        let next = i as i32 + by;
        if next < 0 {
            return;
        }
        if next as usize >= TOUR.len() {
            self.end_tour(prefs);
        } else {
            self.tour = Some(next as usize);
        }
    }

    pub fn open_news(&mut self) {
        self.news = true;
    }

    /// Takes the keys the tour and the flow answer (before the Workspace's own).
    pub fn keys(&mut self, ctx: &egui::Context, prefs: &mut Prefs) {
        if self.tour.is_some() {
            let (esc, next, back) = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, Key::Escape),
                    i.consume_key(egui::Modifiers::NONE, Key::ArrowRight)
                        | i.consume_key(egui::Modifiers::NONE, Key::Enter),
                    i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft),
                )
            });
            if esc {
                self.end_tour(prefs);
            } else if next {
                self.step_tour(1, prefs);
            } else if back {
                self.step_tour(-1, prefs);
            }
            return;
        }
        if self.news || self.flow.is_some() {
            let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            if esc {
                if self.news {
                    self.news = false;
                } else {
                    self.skip(prefs);
                }
            }
        }
    }

    /// Draws whatever of it shows; what it asked.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        bridge: &mut dyn Bridge,
        web: Option<Option<f64>>,
        prefs: &mut Prefs,
    ) -> Vec<FirstAct> {
        let mut acts = Vec::new();
        if let Some(flow) = self.flow {
            self.flow_ui(ctx, flow, bridge, web, prefs, &mut acts);
        }
        if self.news {
            self.news_ui(ctx, prefs);
        }
        if self.tour.is_some() {
            self.tour_ui(ctx, prefs);
        }
        acts
    }

    fn flow_ui(
        &mut self,
        ctx: &egui::Context,
        flow: Flow,
        bridge: &mut dyn Bridge,
        web: Option<Option<f64>>,
        prefs: &mut Prefs,
        acts: &mut Vec<FirstAct>,
    ) {
        let mut next = None;
        let mut skip = false;
        let id = Id::unique("first-run");
        egui::Modal::new(id)
            .backdrop_color(Color32::from_rgba_unmultiplied(5, 6, 9, 158))
            .frame(card_frame())
            .show(ctx, |ui| {
                ui.set_width(620.0);
                let region = ui.interact(ui.max_rect(), id.with("region"), egui::Sense::hover());
                region.widget_info(|| {
                    WidgetInfo::labeled(Role::Dialog, true, "Welcome to Ripple Workspace")
                });
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Ripple Workspace")
                            .strong()
                            .size(18.0)
                            .color(t::TEXT),
                    );
                    if !flow.only {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            for s in [Step::Start, Step::Audio] {
                                let w = if s == flow.step { 20.0 } else { 7.0 };
                                let (r, _) = ui
                                    .allocate_exact_size(egui::vec2(w, 7.0), egui::Sense::hover());
                                ui.painter().rect_filled(
                                    r,
                                    egui::CornerRadius::same(4),
                                    if s == flow.step {
                                        t::ACCENT
                                    } else {
                                        t::LINE_HOVER
                                    },
                                );
                            }
                        });
                    }
                });
                match flow.step {
                    Step::Audio => {
                        let native = web.is_none();
                        title(
                            ui,
                            if native { "Audio and MIDI" } else { "Audio" },
                            if native {
                                "Pick your audio interface."
                            } else {
                                "Pick where the sound goes. Ripple plays at 48 kHz."
                            },
                        );
                        self.audio.body(ui, bridge, web);
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if flow.only {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if primary(ui, "Done").clicked() {
                                            skip = true;
                                        }
                                    },
                                );
                            } else {
                                if crate::widgets::button(ui, "Skip setup", "Skip setup", true)
                                    .clicked()
                                {
                                    skip = true;
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if primary(ui, "Next").clicked() {
                                            next = Some(Step::Start);
                                        }
                                    },
                                );
                            }
                        });
                    }
                    Step::Start => {
                        title(
                            ui,
                            "Start with",
                            "Pick a template. You can change everything.",
                        );
                        egui::Grid::new("fr-templates")
                            .num_columns(2)
                            .spacing([10.0, 10.0])
                            .show(ui, |ui| {
                                for (i, tpl) in templates::list().into_iter().enumerate() {
                                    let text =
                                        egui::RichText::new(format!("{}\n{}", tpl.name, tpl.about))
                                            .color(t::TEXT);
                                    let b = ui.add_sized(
                                        [300.0, 64.0],
                                        egui::Button::new(text)
                                            .fill(t::PANEL_2)
                                            .corner_radius(egui::CornerRadius::same(12))
                                            .wrap(),
                                    );
                                    let name = format!("Template: {}", tpl.name);
                                    b.widget_info(|| {
                                        WidgetInfo::labeled(Role::Button, true, &name)
                                    });
                                    if b.clicked() {
                                        acts.push(FirstAct::Template(tpl.id.clone()));
                                    }
                                    if i % 2 == 1 {
                                        ui.end_row();
                                    }
                                }
                            });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let back = if flow.only { "Cancel" } else { "Back" };
                            if crate::widgets::button(ui, back, back, true).clicked() {
                                if flow.only {
                                    skip = true;
                                } else {
                                    next = Some(Step::Audio);
                                }
                            }
                        });
                    }
                }
            });
        if let Some(s) = next {
            if let Some(f) = &mut self.flow {
                f.step = s;
            }
        }
        if skip {
            self.skip(prefs);
        }
    }

    fn news_ui(&mut self, ctx: &egui::Context, prefs: &mut Prefs) {
        let all = parse_changelog(&crate::help::printable(ctx, CHANGELOG));
        let fresh: Vec<String> = unseen(&all, prefs.text(SEEN).as_deref())
            .iter()
            .map(|r| r.title.clone())
            .collect();
        let mut close = false;
        let modal = egui::Modal::new(Id::unique("whats-new"))
            .frame(card_frame())
            .show(ctx, |ui| {
                ui.set_width(620.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("What\u{2019}s new")
                            .strong()
                            .size(20.0)
                            .color(t::TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::button(ui, "Close What's new", "×", true).clicked() {
                            close = true;
                        }
                    });
                });
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.7)
                    .show(ui, |ui| {
                        for (i, r) in all.iter().enumerate() {
                            let new = fresh.contains(&r.title);
                            let head = if new {
                                format!("{}   New", r.title)
                            } else {
                                r.title.clone()
                            };
                            egui::CollapsingHeader::new(egui::RichText::new(head).strong())
                                .id_salt(("release", i))
                                .default_open(i == 0)
                                .show(ui, |ui| {
                                    for it in &r.items {
                                        ui.horizontal_top(|ui| {
                                            ui.label(egui::RichText::new("•").color(t::MUTED));
                                            ui.label(egui::RichText::new(it).color(t::TEXT));
                                        });
                                    }
                                });
                        }
                    });
            });
        if let Some(newest) = all.first() {
            prefs.set(SEEN, Some(Value::Str(newest.title.clone())));
        }
        if close || modal.should_close() {
            self.news = false;
        }
    }

    fn tour_ui(&mut self, ctx: &egui::Context, prefs: &mut Prefs) {
        let Some(i) = self.tour else {
            return;
        };
        let (place, head, text) = TOUR[i];
        let screen = ctx.content_rect();
        let target = self
            .targets
            .iter()
            .find(|(n, _)| *n == place)
            .map(|(_, r)| r.expand(6.0).intersect(screen.shrink(4.0)));
        // The spotlight: the window dimmed but for the step's place.
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("tour-dim"),
        ));
        let dim = Color32::from_rgba_unmultiplied(5, 6, 9, 150);
        match target {
            Some(r) => {
                for part in [
                    Rect::from_min_max(screen.min, egui::pos2(screen.max.x, r.min.y)),
                    Rect::from_min_max(egui::pos2(screen.min.x, r.max.y), screen.max),
                    Rect::from_min_max(
                        egui::pos2(screen.min.x, r.min.y),
                        egui::pos2(r.min.x, r.max.y),
                    ),
                    Rect::from_min_max(
                        egui::pos2(r.max.x, r.min.y),
                        egui::pos2(screen.max.x, r.max.y),
                    ),
                ] {
                    painter.rect_filled(part, 0, dim);
                }
                painter.rect_stroke(
                    r,
                    egui::CornerRadius::same(8),
                    Stroke::new(2.0, t::ACCENT),
                    egui::StrokeKind::Outside,
                );
            }
            None => {
                painter.rect_filled(screen, 0, dim);
            }
        }
        // The bubble: below its place when there's room, else above, else inside.
        let (bw, bh) = (300.0, 150.0);
        let pos = match target {
            Some(r) => {
                let top = if r.max.y + 12.0 + bh < screen.max.y {
                    r.max.y + 12.0
                } else if r.min.y - 12.0 - bh > screen.min.y {
                    r.min.y - 12.0 - bh
                } else {
                    r.min.y + 16.0
                };
                let left = (r.center().x - bw / 2.0).clamp(12.0, screen.max.x - bw - 12.0);
                egui::pos2(left, top)
            }
            None => screen.center() - egui::vec2(bw / 2.0, bh / 2.0),
        };
        let mut step = 0;
        let mut end = false;
        egui::Area::new(Id::unique("tour-bubble"))
            .fixed_pos(pos)
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                card_frame().show(ui, |ui| {
                    ui.set_width(bw - 30.0);
                    let r = ui.label(
                        egui::RichText::new(format!("{} of {}", i + 1, TOUR.len()))
                            .font(t::small())
                            .color(t::MUTED),
                    );
                    r.widget_info(|| {
                        let mut w = WidgetInfo::labeled(Role::Status, true, "Tour step");
                        w.current_text_value = Some(format!("{} of {}: {head}", i + 1, TOUR.len()));
                        w
                    });
                    ui.label(egui::RichText::new(head).strong().size(15.0).color(t::TEXT));
                    ui.label(egui::RichText::new(text).color(t::TEXT));
                    ui.horizontal(|ui| {
                        if crate::widgets::button(ui, "Skip tour", "Skip tour", true).clicked() {
                            end = true;
                        }
                        if i > 0 && crate::widgets::button(ui, "Back", "Back", true).clicked() {
                            step = -1;
                        }
                        let last = i + 1 == TOUR.len();
                        let label = if last { "Done" } else { "Next" };
                        if primary(ui, label).clicked() {
                            step = 1;
                        }
                    });
                });
            });
        if end {
            self.end_tour(prefs);
        } else if step != 0 {
            self.step_tour(step, prefs);
        }
    }
}

/// The flow and the tour are done on this computer (it doesn't start again).
fn finished(prefs: &mut Prefs) {
    prefs.set(DONE, Some(Value::Bool(true)));
    if let Some(r) = parse_changelog(CHANGELOG).first() {
        prefs.set(SEEN, Some(Value::Str(r.title.clone())));
    }
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(t::PANEL)
        .stroke(Stroke::new(1.0, t::LINE_HOVER))
        .corner_radius(egui::CornerRadius::same(16))
        .inner_margin(egui::Margin::symmetric(24, 20))
}

fn title(ui: &mut egui::Ui, head: &str, sub: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(head).strong().size(20.0).color(t::TEXT));
    ui.label(egui::RichText::new(sub).color(t::MUTED));
    ui.add_space(6.0);
}

/// The step's main button, in the accent.
pub fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let b = ui.add(
        egui::Button::new(egui::RichText::new(text).color(t::ON_ACCENT).strong())
            .fill(t::ACCENT)
            .min_size(egui::vec2(72.0, 28.0)),
    );
    b.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_changelog_newest_first() {
        let all = parse_changelog("# T\n\nintro\n\n## B\n\n- one\n  more\n- two\n\n## A\n* x\n");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].title, "B");
        assert_eq!(all[0].items, ["one more", "two"]);
        assert_eq!(unseen(&all, Some("A")).len(), 1);
        assert_eq!(unseen(&all, Some("B")).len(), 0);
        assert_eq!(unseen(&all, None).len(), 2);
        assert!(!parse_changelog(CHANGELOG).is_empty());
    }

    #[test]
    fn shows_once_per_computer_and_the_tour_after_a_template() {
        let mut p = Prefs::memory();
        let mut f = FirstRun::default();
        assert_eq!(f.start(&mut p), None);
        assert_eq!(
            f.flow,
            Some(Flow {
                step: Step::Audio,
                only: false
            })
        );
        f.opened(&mut p);
        assert_eq!(p.flag(DONE), Some(true));
        assert_eq!(f.tour, Some(0));
        for _ in 0..TOUR.len() {
            f.step_tour(1, &mut p);
        }
        assert_eq!(f.tour, None);
        assert_eq!(p.flag(TOUR_DONE), Some(true));
        // Again: nothing (the newest release seen with it).
        let mut g = FirstRun::default();
        assert_eq!(g.start(&mut p), None);
        assert!(!g.showing());
        // After an update: a note.
        p.set(SEEN, Some(Value::Str("M1".into())));
        assert!(g.start(&mut p).unwrap().starts_with("Updated: "));
    }

    #[test]
    fn skipping_from_the_palette_leaves_the_first_run_to_come() {
        let mut p = Prefs::memory();
        let mut f = FirstRun::default();
        f.open(Flow {
            step: Step::Audio,
            only: true,
        });
        f.skip(&mut p);
        assert_eq!(p.flag(DONE), None);
        f.open(Flow {
            step: Step::Audio,
            only: false,
        });
        f.skip(&mut p);
        assert_eq!(p.flag(DONE), Some(true));
        assert_eq!(f.tour, None, "skipping takes no tour");
    }
}
