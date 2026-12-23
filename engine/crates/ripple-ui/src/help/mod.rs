//! Help (N5), as the page's (`app/web/lite/help.js`, `info.js`, `report.js`):
//!
//! - the Help panel (F1, `help`): the user manual (`docs/manual/*.md`, built in), the device
//!   reference and the keyboard shortcut sheet made from the commands, with a search across
//!   them. It sits at the right and leaves the song playable while open; F1 opens it on the
//!   device picked (its page in the reference) or the view in front (the mixer); F1 or Esc
//!   closes it.
//! - the Info View (`?`, `info`): a box at the bottom left saying what the control under the
//!   mouse is and does, read from the name and hover text every control already carries for
//!   AccessKit.
//! - Report a problem (`report-problem`): `report.rs`, one zip in the page's layout (`zip.rs`).

pub mod lessons;
pub mod manual;
pub mod report;
pub mod zip;

use crate::tokens as t;
use egui::{Align2, Id, Key, Role, Stroke, WidgetInfo};
use manual::{Block, Link, Run};

/// The Help panel's state.
#[derive(Debug, Default)]
pub struct Help {
    pub open: bool,
    /// The page shown (an id of `manual::PAGES`, or `manual::SHORTCUTS`) and the heading to
    /// show (scrolled to once).
    pub page: String,
    pub anchor: String,
    scroll: bool,
    /// What the search field holds.
    pub query: String,
    /// The lessons finished (the Lessons tab marks them).
    pub finished: Vec<String>,
}

/// What the panel asked the Workspace to do.
pub enum HelpAct {
    OpenUrl(String),
    /// Start this lesson (the Lessons tab).
    Lesson(&'static str),
}

impl Help {
    /// Shows `page` at `anchor`.
    pub fn go(&mut self, page: &str, anchor: &str) {
        self.page = page.to_string();
        self.anchor = anchor.to_string();
        self.scroll = true;
        self.query.clear();
    }

    /// F1: opens on `target` (a page and anchor: the device picked, the view in front), else
    /// where it was, else Getting started; open, it closes.
    pub fn toggle(&mut self, target: Option<(String, String)>) {
        if self.open {
            self.open = false;
            return;
        }
        self.open = true;
        match target {
            Some((p, a)) => self.go(&p, &a),
            None if self.page.is_empty() => self.go("getting-started", ""),
            None => self.scroll = true,
        }
    }

    /// Draws the panel (while open), at the right under the transport bar.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        commands: &[crate::commands::Command],
    ) -> Vec<HelpAct> {
        let mut acts = Vec::new();
        if !self.open {
            return acts;
        }
        // Esc or F1 closes it while it has the keyboard (the search field focused).
        let screen = ctx.content_rect();
        let h = (screen.height() - t::BAR_H - 6.0 - 32.0).max(200.0);
        let w = 560.0f32.min(screen.width() - 16.0);
        let mut close = false;
        let mut go: Option<(String, String)> = None;
        // Placed by hand (the frame's margins and stroke are 22 points): an anchor goes by the
        // size the area had last frame, which is the whole screen on its first.
        let left = screen.right() - 8.0 - w - 22.0;
        egui::Area::new(Id::unique("help-panel"))
            .fixed_pos(egui::pos2(
                left.max(screen.left()),
                screen.top() + t::BAR_H + 6.0,
            ))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::LINE_HOVER))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(w);
                        ui.set_height(h);
                        let region = ui.interact(
                            ui.max_rect(),
                            Id::unique("help-region"),
                            egui::Sense::hover(),
                        );
                        region.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "Help (F1)"));
                        ui.horizontal(|ui| {
                            let title = ui.label(egui::RichText::new("Help").strong().size(15.0));
                            let field = ui
                                .add(
                                    egui::TextEdit::singleline(&mut self.query)
                                        .hint_text("Search the manual")
                                        .desired_width(w - 120.0),
                                )
                                .labelled_by(title.id);
                            if field.has_focus()
                                && ui
                                    .input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::F1))
                            {
                                close = true;
                            }
                            if crate::widgets::button(ui, "Close help", "×", true)
                                .on_hover_text("Close (Esc or F1)")
                                .clicked()
                            {
                                close = true;
                            }
                        });
                        ui.separator();
                        ui.horizontal_top(|ui| {
                            // The pages.
                            ui.vertical(|ui| {
                                ui.set_width(140.0);
                                let mut items: Vec<(&str, &str)> =
                                    manual::PAGES.iter().map(|p| (p.0, p.2)).collect();
                                items.push((manual::SHORTCUTS, "Shortcuts"));
                                items.push((lessons::PAGE, "Lessons"));
                                for (id, name) in items {
                                    let on = self.page == id && self.query.trim().is_empty();
                                    let b = ui.add_sized(
                                        [140.0, 22.0],
                                        egui::Button::selectable(
                                            on,
                                            egui::RichText::new(name).font(t::small()),
                                        ),
                                    );
                                    let label = format!("Page: {name}");
                                    b.widget_info(|| {
                                        let mut i = WidgetInfo::labeled(Role::Button, true, &label);
                                        i.selected = Some(on);
                                        i
                                    });
                                    if b.clicked() {
                                        go = Some((id.to_string(), String::new()));
                                    }
                                }
                            });
                            crate::widgets::vrule(ui);
                            let page_w = (w - 160.0).max(200.0);
                            // A fixed rect: whatever the page holds, the panel keeps its size.
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(page_w, h - 50.0),
                                egui::Sense::hover(),
                            );
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(rect)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                                |ui| {
                                    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                                    egui::ScrollArea::vertical()
                                        .id_salt(("help-page", self.page.clone()))
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            ui.set_max_width(page_w - 12.0);
                                            if self.query.trim().is_empty()
                                                && self.page == lessons::PAGE
                                            {
                                                draw_markdown(ui, lessons::INTRO, "", "", false);
                                                if let Some(l) =
                                                    lessons::list_ui(ui, &self.finished)
                                                {
                                                    acts.push(HelpAct::Lesson(l));
                                                }
                                            } else if self.query.trim().is_empty() {
                                                let md = manual::text_of(&self.page, commands)
                                                    .unwrap_or_default();
                                                let scroll = std::mem::take(&mut self.scroll);
                                                let anchor = self.anchor.clone();
                                                if let Some(l) = draw_markdown(
                                                    ui, &md, &self.page, &anchor, scroll,
                                                ) {
                                                    match l {
                                                        Link::Page { page, anchor } => {
                                                            go = Some((page, anchor))
                                                        }
                                                        Link::Url(u) => {
                                                            acts.push(HelpAct::OpenUrl(u))
                                                        }
                                                    }
                                                }
                                            } else {
                                                go = go.take().or(self.results(ui, commands));
                                            }
                                        });
                                },
                            );
                        });
                    });
            });
        if let Some((p, a)) = go {
            self.go(&p, &a);
        }
        if close {
            self.open = false;
        }
        acts
    }

    /// The search's hits as links; the one clicked.
    fn results(
        &mut self,
        ui: &mut egui::Ui,
        commands: &[crate::commands::Command],
    ) -> Option<(String, String)> {
        let mut pages: Vec<(String, String, String)> = manual::PAGES
            .iter()
            .map(|p| (p.0.to_string(), p.2.to_string(), p.3.to_string()))
            .collect();
        pages.push((
            manual::SHORTCUTS.into(),
            "Shortcuts".into(),
            manual::shortcuts_markdown(commands),
        ));
        pages.extend(lessons::pages());
        let q = self.query.trim().to_string();
        let hits = manual::search(&pages, &q, 30);
        let head = if hits.is_empty() {
            format!("Nothing found for \u{201c}{q}\u{201d}")
        } else {
            format!("Results for \u{201c}{q}\u{201d}")
        };
        ui.label(egui::RichText::new(head).strong().size(18.0));
        let mut picked = None;
        for h in hits {
            let text = printable(
                ui.ctx(),
                &format!("{}\n{}: {}", h.heading, h.title, h.snippet),
            );
            let r = ui.add(
                egui::Button::new(egui::RichText::new(text).font(t::small()))
                    .frame(false)
                    .wrap(),
            );
            r.widget_info(|| WidgetInfo::labeled(Role::Link, true, &h.heading));
            if r.clicked() {
                // A lesson's hit opens the Lessons tab, where it starts.
                picked = Some(if h.page.starts_with("lesson-") {
                    (lessons::PAGE.to_string(), String::new())
                } else {
                    (h.page.clone(), h.anchor.clone())
                });
            }
        }
        picked
    }
}

/// `s` with what the app's fonts can't draw spelled out (the manual's arrows and marks).
pub fn printable(ctx: &egui::Context, s: &str) -> String {
    if s.is_ascii() {
        return s.to_string();
    }
    let font = t::body();
    ctx.fonts_mut(|f| {
        s.chars()
            .map(|c| {
                if c.is_ascii() || f.has_glyph(&font, c) {
                    return c.to_string();
                }
                match c {
                    '\u{2192}' => "->",
                    '\u{2190}' => "<-",
                    '\u{2191}' => "up",
                    '\u{2193}' => "down",
                    '\u{21c4}' => "<->",
                    '\u{22ef}' | '\u{2026}' => "...",
                    '\u{25be}' => "v",
                    '\u{2713}' => "*",
                    '\u{25b6}' => ">",
                    '\u{25cf}' | '\u{2022}' => "*",
                    '\u{2019}' => "'",
                    '\u{b7}' => "-",
                    _ => "?",
                }
                .to_string()
            })
            .collect()
    })
}

/// Draws a page's Markdown; the link clicked, if one was. The heading whose anchor is `anchor`
/// is scrolled to when `scroll`.
pub fn draw_markdown(
    ui: &mut egui::Ui,
    md: &str,
    from: &str,
    anchor: &str,
    scroll: bool,
) -> Option<Link> {
    let mut clicked = None;
    let ctx = ui.ctx().clone();
    let md = &printable(&ctx, md);
    let mut runs = |ui: &mut egui::Ui, mark: &str, text: &str, size: Option<f32>, color| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if !mark.is_empty() {
                ui.label(egui::RichText::new(mark).color(t::MUTED));
            }
            for r in manual::inline(text) {
                let sized = |rt: egui::RichText| match size {
                    Some(s) => rt.size(s).strong(),
                    None => rt,
                };
                match r {
                    Run::Text(s) => {
                        ui.label(sized(egui::RichText::new(s).color(color)));
                    }
                    Run::Bold(s) => {
                        ui.label(sized(egui::RichText::new(s).strong().color(t::TEXT)));
                    }
                    Run::Code(s) => {
                        ui.label(
                            egui::RichText::new(s)
                                .monospace()
                                .background_color(t::PANEL_2)
                                .color(t::TEXT),
                        );
                    }
                    Run::Link { text, href } => {
                        let l = ui.link(sized(egui::RichText::new(&text).color(t::ACCENT)));
                        if l.clicked() {
                            clicked = manual::resolve_link(&href, from);
                        }
                    }
                }
            }
        })
        .response
    };
    for b in manual::parse_blocks(md) {
        match b {
            Block::Heading { level, text, id } => {
                ui.add_space(if level == 1 { 6.0 } else { 10.0 });
                let (size, color) = match level {
                    1 => (18.0, t::TEXT),
                    2 => (15.0, t::TEXT),
                    _ => (13.0, t::ACCENT),
                };
                let r = runs(ui, "", &text, Some(size), color);
                if scroll && !anchor.is_empty() && id == anchor {
                    r.scroll_to_me(Some(egui::Align::TOP));
                }
            }
            Block::Para(text) => {
                runs(ui, "", &text, None, t::TEXT);
            }
            Block::List { ordered, items } => {
                for (i, it) in items.iter().enumerate() {
                    // The mark leads the item's line; its text wraps under the page's width.
                    let mark = if ordered {
                        format!("  {}.  ", i + 1)
                    } else {
                        "  \u{2022}  ".into()
                    };
                    runs(ui, &mark, it, None, t::TEXT);
                }
            }
            Block::Code(text) => {
                egui::Frame::new()
                    .fill(t::BG)
                    .stroke(Stroke::new(1.0, t::LINE))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(text).monospace().color(t::TEXT))
                                .wrap(),
                        );
                    });
            }
        }
        ui.add_space(4.0);
    }
    clicked
}

/// The heading and text for a help string: "Volume: drag up or down" → ("Volume", "drag up or
/// down"); a sentence with no short name first stays whole, under `fallback` (info.js
/// infoParts).
pub fn info_parts(help: &str, fallback: &str) -> Option<(String, String)> {
    let s = help.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((a, b)) = s.split_once(':') {
        let a = a.trim();
        let b = b.trim();
        let short = !a.is_empty()
            && a.chars().count() <= 40
            && !a.contains(['.', '!', '?'])
            && !b.is_empty();
        if short {
            return Some((a.to_string(), b.to_string()));
        }
    }
    let head = if fallback.is_empty() {
        s.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
    } else {
        fallback.to_string()
    };
    Some((head, s.to_string()))
}

/// The Info View's state.
#[derive(Debug, Default)]
pub struct Info {
    pub open: bool,
    /// What it shows: the heading and the text.
    pub shown: Option<(String, String)>,
    /// It switched AccessKit on (the names it reads are AccessKit's), so it switches it off
    /// again when it closes.
    switched_on: bool,
}

impl Info {
    pub fn toggle(&mut self, ctx: &egui::Context) {
        self.open = !self.open;
        if self.open {
            // Names and hover texts are written for AccessKit only while it runs.
            let running = ctx.viewport(|v| v.this_pass.accesskit_state.is_some());
            if !running {
                ctx.enable_accesskit();
                self.switched_on = true;
            }
        } else if std::mem::take(&mut self.switched_on) {
            ctx.disable_accesskit();
        }
    }

    /// Reads what is under the mouse (after the frame's widgets) and draws the box.
    pub fn ui(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let hovered: Vec<Id> =
            ctx.viewport(|v| v.interact_widgets.hovered.iter().copied().collect());
        let mut best: Option<(String, String)> = None;
        for id in hovered {
            if !ctx.has_accesskit_node(id) {
                continue;
            }
            let (label, desc) = ctx
                .accesskit_node_builder(id, |n| {
                    (
                        n.label().map(str::to_string),
                        n.description().map(str::to_string),
                    )
                })
                .unwrap_or_default();
            let label = label.unwrap_or_default();
            let parts = match desc {
                Some(d) if !d.is_empty() => info_parts(&d, &label),
                _ => info_parts(&label, &label).map(|(h, _)| (h, String::new())),
            };
            // A control with its own words wins over one with only a name.
            if let Some(p) = parts {
                let better = best
                    .as_ref()
                    .is_none_or(|b| b.1.is_empty() && !p.1.is_empty());
                if better {
                    best = Some(p);
                }
            }
        }
        if best.is_some() {
            self.shown = best;
        }
        let (head, body) = self.shown.clone().unwrap_or_else(|| {
            (
                "Info View".into(),
                "Move the mouse over a control to see what it does. ? hides this.".into(),
            )
        });
        egui::Area::new(Id::unique("info-view"))
            .anchor(Align2::LEFT_BOTTOM, [8.0, -32.0])
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::LINE))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(260.0);
                        let h = ui.label(egui::RichText::new(&head).strong().color(t::TEXT));
                        h.widget_info(|| {
                            let mut i = WidgetInfo::labeled(Role::Status, true, "Info View");
                            i.current_text_value = Some(format!("{head}: {body}"));
                            i
                        });
                        if !body.is_empty() {
                            ui.label(egui::RichText::new(&body).font(t::small()).color(t::MUTED));
                        }
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_parts_split_a_name_from_its_words() {
        assert_eq!(
            info_parts("Volume: drag up or down", ""),
            Some(("Volume".into(), "drag up or down".into()))
        );
        assert_eq!(
            info_parts("Plays the song. Space: again", "Play"),
            Some(("Play".into(), "Plays the song. Space: again".into()))
        );
        assert_eq!(info_parts("  ", "x"), None);
        assert_eq!(
            info_parts("One two three four five", "").map(|p| p.0),
            Some("One two three four".into())
        );
    }

    #[test]
    fn f1_toggles_and_remembers_the_page() {
        let mut h = Help::default();
        h.toggle(None);
        assert!(h.open);
        assert_eq!(h.page, "getting-started");
        h.go("mixer", "sends");
        h.toggle(None);
        assert!(!h.open);
        h.toggle(None);
        assert_eq!(h.page, "mixer");
        h.toggle(None);
        h.toggle(Some(("device-reference".into(), "reverb".into())));
        assert_eq!(
            (h.page.as_str(), h.anchor.as_str()),
            ("device-reference", "reverb")
        );
    }
}
