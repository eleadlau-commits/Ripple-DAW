//! Drawing the browser and its keys (the page's browser.js: the panel, the virtual list, the
//! row menu, the keys while the list has the keyboard).

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Rect, Response, Role, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo,
};

use super::content::{self, Item};
use super::index::{self, is_folder, Id as NodeId, Nav};
use super::tags::{self, COLLECTIONS};
use super::{clamp_width, Act, Browser, Dragged, CATS_W, DEFAULT_W, ROW_H};
use crate::arrange::menus::{self, Answer, Item as MenuItem, Menu, MenuKind};
use crate::tokens as t;

/// The collections' menu ids (1..7, then 0: out of all).
const COL_IDS: [&str; 8] = ["c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7"];

/// What the view needs from the Workspace.
pub struct ViewCx<'a> {
    pub enabled: bool,
    /// The name of the track hot-swap loads onto.
    pub track: &'a str,
    /// What the preview plays now (its name).
    pub now: Option<&'a str>,
}

/// The browser in `ui` (the left panel's), and what it asked.
pub fn show(ui: &mut Ui, b: &mut Browser, cx: ViewCx<'_>) -> Vec<Act> {
    let mut out = Vec::new();
    b.ensure_built();
    let full = ui.max_rect();
    b.rect = full;
    let screen = ui.ctx().content_rect().width();
    edge(ui, b, full, screen);
    let inner = Rect::from_min_max(
        full.min + vec2(8.0, 8.0),
        pos2(full.max.x - 10.0, full.max.y - 6.0),
    );
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    ui.set_clip_rect(full);
    let ui = &mut ui;
    search(ui, b, &mut out);
    tag_bar(ui, b);
    sound_bar(ui, b);
    if let Some(text) = b.hot_text(cx.track) {
        ui.add_space(4.0);
        let r = ui.label(egui::RichText::new(text).font(t::small()).color(t::ACCENT));
        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, "Hot-Swap"));
    }
    ui.add_space(6.0);
    b.refresh();
    let foot_h = 26.0;
    let body = Rect::from_min_max(ui.cursor().min, pos2(inner.max.x, inner.max.y - foot_h));
    let cats_r = Rect::from_min_max(body.min, pos2(body.min.x + CATS_W, body.max.y));
    let list_r = Rect::from_min_max(pos2(cats_r.max.x + 6.0, body.min.y), body.max);
    categories(ui, b, cats_r, &mut out);
    list(ui, b, list_r, &mut out, cx.enabled);
    let foot = Rect::from_min_max(pos2(inner.min.x, body.max.y + 4.0), inner.max);
    footer(ui, b, foot, cx.now, &mut out);
    row_menu(ui.ctx(), b, &mut out);
    dragging(ui.ctx(), b, &mut out);
    // A press elsewhere takes the keyboard away from the list.
    let pressed_out = ui.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !list_r.contains(p))
    });
    if pressed_out {
        b.has_keys = false;
    }
    out
}

/// The right edge: drag to resize, double-click to reset (panesize.js).
fn edge(ui: &mut Ui, b: &mut Browser, full: Rect, screen: f32) {
    let r = Rect::from_min_max(
        pos2(full.max.x - 6.0, full.min.y),
        pos2(full.max.x + 2.0, full.max.y),
    );
    let resp = ui.interact(r, Id::unique("browser-edge"), Sense::click_and_drag());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Splitter, true, "Browser width");
        i.value = Some(b.width as f64);
        i
    });
    let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    if resp.drag_started() {
        b.resize_from = Some(b.width);
    }
    if resp.dragged() {
        let from = b.resize_from.unwrap_or(b.width);
        let dx = resp.total_drag_delta().map_or(0.0, |d| d.x);
        let w = clamp_width(from + dx, screen);
        if w != b.width {
            b.width = w;
            b.prefs_changed = true;
        }
    }
    if resp.drag_stopped() {
        b.resize_from = None;
    }
    if resp.double_clicked() {
        b.width = clamp_width(DEFAULT_W, screen);
        b.prefs_changed = true;
    }
    let lit = resp.hovered() || resp.dragged();
    ui.painter()
        .vline(full.max.x - 0.5, full.y_range(), Stroke::new(1.0, t::LINE));
    if lit {
        let c = r.center();
        ui.painter().rect_filled(
            Rect::from_center_size(c, vec2(4.0, 44.0)),
            CornerRadius::same(2),
            t::ACCENT,
        );
    }
}

fn search(ui: &mut Ui, b: &mut Browser, out: &mut Vec<Act>) {
    let mut q = b.query.clone();
    let field = ui.add(
        egui::TextEdit::singleline(&mut q)
            .id(Id::unique("browser-search"))
            .hint_text("Search (Ctrl+F; #tag)")
            .font(t::small())
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::text_edit(true, "", &b.query, "Search the browser"));
    if b.focus_search {
        b.focus_search = false;
        field.request_focus();
    }
    if field.changed() {
        b.set_query(&q);
    }
    if field.has_focus() {
        let (down, _enter, esc, close) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::B) && i.modifiers.command && i.modifiers.alt,
            )
        });
        if close {
            b.set_open(false);
        } else if down && !b.rows.is_empty() {
            field.surrender_focus();
            b.has_keys = true;
            b.select(0);
            preview_selected(b, out);
        } else if esc {
            if b.query.is_empty() {
                field.surrender_focus();
            } else {
                b.set_query("");
            }
        }
    }
    // Enter in the field (it lets go of the focus on Enter): the first row loads.
    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        if let Some(n) = b.selected().filter(|n| n.item.loadable()) {
            out.push(Act::Load(n.id.clone(), None));
        }
    }
}

fn tag_bar(ui: &mut Ui, b: &mut Browser) {
    let all = tags::all_tags(&b.marks);
    if all.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (tag, n) in all.iter().take(24) {
            let on = b.tag_filter.as_deref() == Some(tag.as_str());
            let r = crate::widgets::toggle(
                ui,
                &format!("Tag {tag}"),
                &format!("#{tag}"),
                on,
                t::ACCENT,
            )
            .on_hover_text(format!(
                "{n} item{} tagged {tag}: click to show only them",
                if *n == 1 { "" } else { "s" }
            ));
            if r.clicked() {
                b.tag_filter = if on { None } else { Some(tag.clone()) };
                b.sel = 0;
                b.dirty();
            }
        }
    });
}

/// N7d: the sound types and forms the browser hears in its sounds (similar.js soundTags; the
/// page's Type and Form tag groups), and Show Similar's rows with a way out.
fn sound_bar(ui: &mut Ui, b: &mut Browser) {
    if !b.native {
        return;
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if let Some((name, _)) = b.similar.clone() {
            let r = crate::widgets::toggle(
                ui,
                "End Show Similar",
                &format!("Like {name} ×"),
                true,
                t::ACCENT,
            );
            if r.clicked() {
                b.similar = None;
                b.sel = 0;
                b.dirty();
            }
        }
        // The types fold away behind one chip (a picked one keeps them shown).
        let open = b.sounds_open || b.sound_filter.is_some();
        let r = crate::widgets::toggle(ui, "Sound types", "Sounds…", open, t::ACCENT);
        let r = crate::widgets::hover_text(r, || {
            "The sound types and forms the browser hears in its sounds".to_string()
        });
        if r.clicked() {
            b.sounds_open = !open;
            if !b.sounds_open && b.sound_filter.take().is_some() {
                b.dirty();
            }
        }
        if !b.sounds_open && b.sound_filter.is_none() {
            return;
        }
        for tag in super::similar::FORMS
            .iter()
            .chain(super::similar::SOUND_TYPES.iter())
        {
            let on = b.sound_filter.as_deref() == Some(*tag);
            let r = crate::widgets::toggle(ui, &format!("Sound {tag}"), tag, on, t::ACCENT);
            let r = crate::widgets::hover_text(r, || {
                format!("Only the sounds that sound like a {tag} (heard by the browser)")
            });
            if r.clicked() {
                b.sound_filter = if on { None } else { Some(tag.to_string()) };
                b.analyse_wanted = !on;
                b.sel = 0;
                b.dirty();
            }
        }
    });
}

/// A button of the categories' column.
fn cat_button(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    name: &str,
    on: bool,
    dot: Option<Color32>,
    count: Option<usize>,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Tab, true, name);
        i.selected = Some(on);
        i
    });
    resp.ctx
        .accesskit_node_builder(resp.id, |n| n.set_selected(on));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if on {
            p.rect_filled(rect, CornerRadius::same(t::RADIUS_CHIP), t::PANEL_2);
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(t::RADIUS_CHIP), t::SUNKEN);
        }
        let mut x = rect.min.x + 6.0;
        if let Some(c) = dot {
            p.circle_filled(pos2(x + 3.0, rect.center().y), 3.5, c);
            x += 11.0;
        }
        let fg = if on { t::TEXT } else { t::MUTED };
        let g = crate::widgets::elided(ui, name, rect.max.x - x - 16.0, fg);
        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        if let Some(n) = count.filter(|n| *n > 0) {
            p.text(
                pos2(rect.max.x - 4.0, rect.center().y),
                Align2::RIGHT_CENTER,
                n.to_string(),
                t::small(),
                t::QUIET,
            );
        }
    }
    resp
}

fn head(ui: &Ui, y: f32, x: f32, text: &str) {
    ui.painter().text(
        pos2(x + 6.0, y + 10.0),
        Align2::LEFT_CENTER,
        text.to_uppercase(),
        t::tiny(),
        t::QUIET,
    );
}

fn categories(ui: &mut Ui, b: &mut Browser, r: Rect, out: &mut Vec<Act>) {
    let (resp_r, _) = (r, ());
    ui.painter().rect_filled(
        resp_r,
        CornerRadius::same(t::RADIUS_CHIP),
        t::SUNKEN.gamma_multiply(0.6),
    );
    let mut y = r.min.y + 2.0;
    let h = 20.0;
    let listing = b.query.trim().is_empty() && b.collection.is_none() && b.hot.is_none();
    let mut places = false;
    let roots = b.tree.roots.clone();
    for id in roots {
        let Some(n) = b.tree.get(&id) else { continue };
        let place = matches!(n.item, Item::Place(_));
        if place && !places {
            places = true;
            head(ui, y, r.min.x, "Places");
            y += 20.0;
        }
        let name = n.name.clone();
        let hint = n.hint.clone();
        let rect = Rect::from_min_size(pos2(r.min.x + 2.0, y), vec2(r.width() - 4.0, h));
        y += h;
        let resp = cat_button(
            ui,
            rect,
            Id::unique(("browser-cat", &*id)),
            &name,
            listing && b.top == id,
            None,
            None,
        );
        let resp = if hint.is_empty() {
            resp
        } else {
            resp.on_hover_text(hint)
        };
        if resp.clicked() {
            b.hot = None;
            b.pick_category(&id);
        }
        if resp.secondary_clicked() {
            if let Some(Item::Place(Some(_))) = b.tree.get(&id).map(|n| &n.item) {
                b.menu = Some((
                    id.clone(),
                    Menu {
                        kind: MenuKind::Named("Place menu"),
                        items: vec![MenuItem::new("remove-place", "Remove from Places")],
                        pos: resp.interact_pointer_pos().unwrap_or(rect.left_bottom()),
                        fresh: true,
                    },
                ));
            }
        }
    }
    y += 4.0;
    head(ui, y, r.min.x, "Collections");
    y += 20.0;
    for (n, name, color) in COLLECTIONS {
        let count = b.marks.values().filter(|m| m.colors.contains(&n)).count();
        let rect = Rect::from_min_size(pos2(r.min.x + 2.0, y), vec2(r.width() - 4.0, h));
        y += h;
        let on = b.collection == Some(n) && b.query.trim().is_empty();
        if cat_button(ui, rect, Id::unique(("browser-col", n)), name, on, Some(color), Some(count))
            .on_hover_text(format!("{name}: select a row and press {n} to put it here (0 takes it out of every collection)"))
            .clicked()
        {
            b.hot = None;
            b.pick_collection(n);
        }
    }
    if cfg!(windows) && b.native {
        y += 4.0;
        let rect = Rect::from_min_size(pos2(r.min.x + 2.0, y), vec2(r.width() - 4.0, h));
        if cat_button(
            ui,
            rect,
            Id::unique("browser-add-folder"),
            "+ Add Folder…",
            false,
            None,
            None,
        )
        .on_hover_text("Add a folder of samples to Places (right-click a place to remove it)")
        .clicked()
        {
            out.push(Act::AddFolder);
        }
    }
}

/// The selected row is heard (with Preview on), or the preview stops.
fn preview_selected(b: &Browser, out: &mut Vec<Act>) {
    if !b.preview_on {
        return;
    }
    match b.selected() {
        Some(n) if n.item.previewable() => out.push(Act::Preview(Some(n.id.clone()))),
        _ if b.previewing.is_some() => out.push(Act::Preview(None)),
        _ => {}
    }
}

fn list(ui: &mut Ui, b: &mut Browser, r: Rect, out: &mut Vec<Act>, enabled: bool) {
    let bg = ui.interact(r, Id::unique("browser-list"), Sense::click());
    bg.widget_info(|| WidgetInfo::labeled(Role::Tree, true, "Browser"));
    b.list_h = r.height();
    let total = b.rows.len() as f32 * ROW_H;
    let max = (total - r.height()).max(0.0);
    if let Some(s) = b.scroll_to.take() {
        b.scroll = s;
    }
    if ui.rect_contains_pointer(r) {
        let d = ui.input(|i| i.smooth_scroll_delta.y);
        b.scroll -= d;
    }
    b.scroll = b.scroll.clamp(0.0, max);
    if bg.clicked() {
        b.has_keys = true;
    }
    let range = index::window_of(b.rows.len(), ROW_H, b.scroll, r.height(), 2);
    let painter = ui.painter().with_clip_rect(r);
    if b.rows.is_empty() {
        let text = if !b.query.trim().is_empty() {
            "Nothing found"
        } else if b.collection.is_some() {
            "Nothing here yet: select a row and press 1 to 7"
        } else {
            "Empty"
        };
        painter.text(
            r.center_top() + vec2(0.0, 20.0),
            Align2::CENTER_CENTER,
            text,
            t::small(),
            t::QUIET,
        );
    }
    let mut clicked: Option<(usize, bool)> = None;
    let mut double: Option<usize> = None;
    let mut menu_at: Option<(usize, egui::Pos2)> = None;
    for i in range {
        let row = b.rows[i].clone();
        let Some(n) = b.tree.get(&row.id) else {
            continue;
        };
        let y = r.min.y + i as f32 * ROW_H - b.scroll;
        let rect = Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), ROW_H));
        let folder = is_folder(n) && !row.hit;
        let open = b.folders_open.contains(&row.id);
        let name = n.name.clone();
        let loadable = n.item.loadable();
        let resp = ui.interact(
            rect.intersect(r),
            Id::unique(("browser-row", &*row.id)),
            if enabled {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        let selected = i == b.sel;
        resp.widget_info(|| {
            let mut w = WidgetInfo::labeled(Role::TreeItem, true, &name);
            w.selected = Some(selected);
            w
        });
        resp.ctx.accesskit_node_builder(resp.id, |nb| {
            nb.set_selected(selected);
            if folder {
                nb.set_expanded(open);
            }
        });
        let tw = Rect::from_min_size(
            pos2(rect.min.x + 4.0 + row.depth as f32 * 14.0, y),
            vec2(14.0, ROW_H),
        );
        if resp.clicked() {
            let on_twisty = resp.interact_pointer_pos().is_some_and(|p| tw.contains(p));
            clicked = Some((i, on_twisty && folder));
        }
        if resp.double_clicked() {
            double = Some(i);
        }
        if resp.secondary_clicked() && n.item_kind_note() {
            menu_at = Some((i, resp.interact_pointer_pos().unwrap_or(rect.left_bottom())));
        }
        if resp.drag_started() && loadable {
            b.dragging = Some(row.id.clone());
            egui::DragAndDrop::set_payload(ui.ctx(), Dragged(row.id.to_string()));
        }
        // Drawing.
        if selected {
            painter.rect_filled(
                rect,
                CornerRadius::same(t::RADIUS_CHIP),
                if b.has_keys { t::SELECTED } else { t::PANEL_2 },
            );
        } else if resp.hovered() {
            painter.rect_filled(rect, CornerRadius::same(t::RADIUS_CHIP), t::SUNKEN);
        }
        if row.rank == 0 && b.hot.is_some() {
            painter.rect_stroke(
                rect.shrink(0.5),
                CornerRadius::same(t::RADIUS_CHIP),
                Stroke::new(1.0, t::ACCENT),
                StrokeKind::Inside,
            );
        }
        if folder {
            let c = tw.center();
            let st = Stroke::new(1.2, t::MUTED);
            let pts = if open {
                vec![
                    c + vec2(-3.5, -1.5),
                    c + vec2(0.0, 2.5),
                    c + vec2(3.5, -1.5),
                ]
            } else {
                vec![
                    c + vec2(-1.5, -3.5),
                    c + vec2(2.5, 0.0),
                    c + vec2(-1.5, 3.5),
                ]
            };
            painter.add(egui::Shape::line(pts, st));
        }
        let mut x = tw.max.x + 2.0;
        badge(&painter, &n.item, pos2(x + 4.0, rect.center().y));
        x += 12.0;
        let fg = match n.item {
            Item::Note => t::QUIET,
            Item::Folder | Item::Place(_) | Item::Cat => t::TEXT,
            _ if loadable => t::TEXT,
            _ => t::MUTED,
        };
        // Its collections' dots at the right, then its hint (a hit's folders).
        let mut right = rect.max.x - 4.0;
        if let Some(m) = b.marks.get(&*row.id) {
            for c in m.colors.iter().rev() {
                painter.circle_filled(
                    pos2(right - 3.0, rect.center().y),
                    3.0,
                    COLLECTIONS[(*c - 1) as usize].2,
                );
                right -= 8.0;
            }
            if let Some(tag) = m.tags.first() {
                let g = painter.layout_no_wrap(format!("#{tag}"), t::tiny(), t::QUIET);
                right -= g.size().x + 4.0;
                painter.galley(pos2(right, rect.center().y - g.size().y / 2.0), g, t::QUIET);
            }
        }
        let hint = if row.hit {
            b.tree
                .path(&row.id)
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(" › ")
        } else {
            n.hint.clone()
        };
        let name_w = (right - x - 6.0).max(20.0);
        let g = crate::widgets::elided(ui, &name, name_w, fg);
        let used = g.size().x;
        painter.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        if !hint.is_empty() && right - x - used > 30.0 {
            let w = right - x - used - 12.0;
            let g = crate::widgets::elided(ui, &hint, w, t::QUIET);
            painter.galley(
                pos2(right - 4.0 - g.size().x, rect.center().y - g.size().y / 2.0),
                g,
                t::QUIET,
            );
        }
        // N7f: one of your own being renamed, or asked about deleting.
        let field_r = Rect::from_min_max(pos2(x, y + 1.0), pos2(right, y + ROW_H - 1.0));
        if b.renaming.as_ref().is_some_and(|(id, _)| *id == row.id) {
            rename_field(ui, b, field_r, out);
        }
        if b.deleting.as_ref().is_some_and(|id| *id == row.id) {
            delete_ask(ui, b, rect, &name, out);
        }
        if b.tagging.as_ref().is_some_and(|(id, _)| *id == row.id) {
            tag_field(
                ui,
                b,
                Rect::from_min_max(pos2(x, y + 1.0), pos2(right, y + ROW_H - 1.0)),
            );
        }
    }
    if let Some((i, twisty)) = clicked {
        b.has_keys = true;
        let id = b.rows[i].id.clone();
        if twisty {
            b.sel = i;
            let on = !b.folders_open.contains(&id);
            b.toggle_folder(&id, on);
        } else {
            b.select(i);
            preview_selected(b, out);
        }
    }
    if let Some(i) = double {
        let id = b.rows[i].id.clone();
        if let Some(n) = b.tree.get(&id) {
            if n.item.loadable() {
                out.push(Act::Load(id, None));
            } else if is_folder(n) {
                let on = !b.folders_open.contains(&id);
                b.toggle_folder(&id, on);
            }
        }
    }
    if let Some((i, pos)) = menu_at {
        b.select(i);
        open_row_menu(b, pos);
    }
    // A scroll bar when the rows don't fit.
    if total > r.height() {
        let h = (r.height() * r.height() / total).max(24.0);
        let y = r.min.y + (r.height() - h) * (b.scroll / max.max(1.0));
        painter.rect_filled(
            Rect::from_min_size(pos2(r.max.x - 4.0, y), vec2(3.0, h)),
            CornerRadius::same(2),
            t::LINE_HOVER,
        );
    }
}

impl index::Node {
    /// Whether a row has a menu (not a note).
    fn item_kind_note(&self) -> bool {
        !matches!(self.item, Item::Note)
    }
}

/// A small mark of what a row is (drawn, so it needs no font of its own).
fn badge(p: &egui::Painter, item: &Item, c: egui::Pos2) {
    let col = match item {
        Item::Instrument(_) => Color32::from_rgb(0xb7, 0x7d, 0xff),
        Item::Device(_) => Color32::from_rgb(0x5a, 0xa9, 0xff),
        Item::MidiFx(_) => Color32::from_rgb(0xf5, 0xe6, 0x63),
        Item::Preset(..) | Item::UserPreset(_) => t::MUTED,
        Item::Plugin(_) => Color32::from_rgb(0xff, 0x9f, 0x43),
        Item::Sample(_) => Color32::from_rgb(0x5e, 0xe3, 0xa1),
        Item::Clip { midi: true, .. } | Item::UserClip(_) => Color32::from_rgb(0xf5, 0xe6, 0x63),
        Item::Clip { .. } => Color32::from_rgb(0x5e, 0xe3, 0xa1),
        _ => return,
    };
    match item {
        Item::Preset(..) => {
            p.circle_stroke(c, 2.5, Stroke::new(1.0, col));
        }
        Item::UserPreset(_) => {
            p.circle_filled(c, 2.5, col);
        }
        Item::Sample(_) | Item::Clip { .. } | Item::UserClip(_) => {
            p.rect_filled(
                Rect::from_center_size(c, vec2(7.0, 5.0)),
                CornerRadius::same(1),
                col,
            );
        }
        _ => {
            p.rect_filled(
                Rect::from_center_size(c, vec2(6.0, 6.0)),
                CornerRadius::same(1),
                col,
            );
        }
    }
}

/// The field a tag is typed in, in a row's place.
fn tag_field(ui: &mut Ui, b: &mut Browser, rect: Rect) {
    let Some((id, mut text)) = b.tagging.clone() else {
        return;
    };
    let r = ui.put(
        rect,
        egui::TextEdit::singleline(&mut text)
            .id(Id::unique("browser-tag"))
            .hint_text("tag")
            .font(t::small()),
    );
    r.widget_info(|| WidgetInfo::text_edit(true, "", &text, "Tag"));
    if !r.has_focus() && !r.lost_focus() {
        r.request_focus();
    }
    if r.lost_focus() {
        let keep = !ui.input(|i| i.key_pressed(Key::Escape));
        b.tagging = None;
        if keep && !tags::norm_tag(&text).is_empty() {
            b.tag(&id, &text);
        }
        b.has_keys = true;
        return;
    }
    b.tagging = Some((id, text));
}

/// N7f: the field a row of your own is renamed in, in its place: Enter keeps the name, Esc
/// leaves it.
fn rename_field(ui: &mut Ui, b: &mut Browser, rect: Rect, out: &mut Vec<Act>) {
    let Some((id, mut text)) = b.renaming.clone() else {
        return;
    };
    let r = ui.put(
        rect,
        egui::TextEdit::singleline(&mut text)
            .id(Id::unique("browser-rename"))
            .font(t::small()),
    );
    r.widget_info(|| WidgetInfo::text_edit(true, "", &text, "Name"));
    if !r.has_focus() && !r.lost_focus() {
        r.request_focus();
    }
    if r.lost_focus() {
        let keep = !ui.input(|i| i.key_pressed(Key::Escape));
        b.renaming = None;
        b.has_keys = true;
        if keep {
            out.push(Act::Rename(id, text));
        }
        return;
    }
    b.renaming = Some((id, text));
}

/// N7f: "Delete “Name”?" over a row of your own: Delete deletes it, Keep (or Esc) keeps it.
fn delete_ask(ui: &mut Ui, b: &mut Browser, rect: Rect, name: &str, out: &mut Vec<Act>) {
    let Some(id) = b.deleting.clone() else { return };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(t::RADIUS_CHIP), t::PANEL_2);
    let g = crate::widgets::elided(
        ui,
        &format!("Delete “{name}”?"),
        rect.width() - 110.0,
        t::TEXT,
    );
    p.galley(
        pos2(rect.min.x + 6.0, rect.center().y - g.size().y / 2.0),
        g,
        t::TEXT,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                pos2(rect.max.x - 104.0, rect.min.y + 1.0),
                rect.max,
            ))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if crate::widgets::button(&mut child, "Delete it", "Delete", true).clicked() {
        b.deleting = None;
        out.push(Act::Delete(id));
    } else if crate::widgets::button(&mut child, "Keep it", "Keep", true).clicked() {
        b.deleting = None;
    }
}

fn open_row_menu(b: &mut Browser, pos: egui::Pos2) {
    let Some(n) = b.selected() else { return };
    let id = n.id.clone();
    let m = b.marks.get(&*id).cloned().unwrap_or_default();
    let mut items: Vec<MenuItem> = COLLECTIONS
        .iter()
        .map(|(c, name, _)| {
            MenuItem::toggle(
                COL_IDS[*c as usize],
                format!("{name} ({c})"),
                m.colors.contains(c),
            )
        })
        .collect();
    items.push(MenuItem::Sep);
    items.push(MenuItem::new("tag", "Add Tag… (T)"));
    for (i, tg) in m.tags.iter().enumerate().take(crate::devices::IDX.len()) {
        items.push(MenuItem::new(
            crate::devices::IDX[i],
            format!("Remove #{tg}"),
        ));
    }
    if super::sounds::similarable(&n.item) {
        items.push(MenuItem::Sep);
        items.push(MenuItem::new("show-similar", "Show Similar"));
    }
    if matches!(n.item, Item::Place(Some(_))) && n.parent.is_none() {
        items.push(MenuItem::Sep);
        items.push(MenuItem::new("remove-place", "Remove from Places"));
    }
    // N7f: your own: rename or delete it.
    if super::mine::own(n).is_some() {
        items.push(MenuItem::Sep);
        items.push(MenuItem::new("rename", "Rename (F2)"));
        items.push(MenuItem::new("delete", "Delete"));
    }
    b.menu = Some((
        id,
        Menu {
            kind: MenuKind::Named("Browser row menu"),
            items,
            pos,
            fresh: true,
        },
    ));
}

fn row_menu(ctx: &egui::Context, b: &mut Browser, out: &mut Vec<Act>) {
    let Some((id, mut menu)) = b.menu.take() else {
        return;
    };
    let fresh = menu.fresh;
    let answer = menus::show(ctx, &mut menu);
    menu.fresh = false;
    match answer {
        Answer::Open => b.menu = Some((id, menu)),
        Answer::Closed => {
            if fresh {
                b.menu = Some((id, menu));
            }
        }
        Answer::Picked(p) => {
            if let Some(c) = COL_IDS.iter().position(|x| *x == p) {
                b.collect(&id, c as u8);
            } else if p == "show-similar" {
                out.push(Act::Similar(id.clone()));
            } else if p == "tag" {
                b.tagging = Some((id, String::new()));
            } else if p == "rename" {
                let name = b.tree.get(&id).map_or(String::new(), |n| n.name.clone());
                b.renaming = Some((id, name));
            } else if p == "delete" {
                b.deleting = Some(id);
            } else if p == "remove-place" {
                b.remove_place(&id);
                out.push(Act::Status(
                    "Removed from Places: the folder stays where it is".into(),
                ));
            } else if let Ok(i) = p.parse::<usize>() {
                if let Some(tg) = b.marks.get(&*id).and_then(|m| m.tags.get(i)).cloned() {
                    b.untag(&id, &tg);
                }
            }
        }
    }
}

/// A row dragged out: a label follows the pointer; let go outside the browser, it loads there.
fn dragging(ctx: &egui::Context, b: &mut Browser, out: &mut Vec<Act>) {
    let Some(id) = b.dragging.clone() else { return };
    let (pos, released, down) = ctx.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.any_released(),
            i.pointer.any_down(),
        )
    });
    if let Some(p) = pos {
        let name = b.tree.get(&id).map_or(String::new(), |n| n.name.clone());
        let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("browser-drag"));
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
    if released || !down {
        b.dragging = None;
        egui::DragAndDrop::clear_payload(ctx);
        if let Some(p) = pos.filter(|p| !b.rect.contains(*p)) {
            out.push(Act::Drop(id, p));
        }
    }
}

fn footer(ui: &mut Ui, b: &mut Browser, r: Rect, now: Option<&str>, out: &mut Vec<Act>) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(r)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut child;
    let pv = crate::widgets::toggle(ui, "Preview", "Preview", b.preview_on, t::ACCENT)
        .on_hover_text("Preview: play samples as they are selected");
    if pv.clicked() {
        b.preview_on = !b.preview_on;
        b.prefs_changed = true;
        if !b.preview_on && b.previewing.is_some() {
            out.push(Act::Preview(None));
        }
    }
    // N7d: Sync (preview.js): loops at the song's tempo, on the next beat while it plays.
    let sy = crate::widgets::toggle(ui, "Sync", "Sync", b.sync, t::ACCENT);
    let sy = crate::widgets::hover_text(sy, || {
        "Sync: loops preview at the song's tempo (pitch kept), on the next beat while it plays"
            .to_string()
    });
    if sy.clicked() {
        b.sync = !b.sync;
        b.prefs_changed = true;
        b.synced = None;
    }
    // The preview's volume: a small bar to drag.
    let (vr, vresp) = ui.allocate_exact_size(vec2(64.0, 14.0), Sense::click_and_drag());
    vresp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Slider, true, "Preview volume");
        i.value = Some((b.volume * 100.0).round() as f64);
        i
    });
    if let Some(p) = vresp
        .interact_pointer_pos()
        .filter(|_| vresp.dragged() || vresp.clicked())
    {
        b.volume = ((p.x - vr.min.x) / vr.width()).clamp(0.0, 1.0);
        b.prefs_changed = true;
    }
    if vresp.double_clicked() {
        b.volume = 0.7;
        b.prefs_changed = true;
    }
    let vresp = vresp.on_hover_text(format!("Preview volume: {}%", (b.volume * 100.0).round()));
    let p = ui.painter();
    p.rect_filled(vr.shrink2(vec2(0.0, 5.0)), CornerRadius::same(2), t::SUNKEN);
    p.rect_filled(
        Rect::from_min_max(
            pos2(vr.min.x, vr.min.y + 5.0),
            pos2(vr.min.x + vr.width() * b.volume, vr.max.y - 5.0),
        ),
        CornerRadius::same(2),
        if vresp.hovered() { t::ACCENT } else { t::KNOB },
    );
    if let Some(n) = now {
        ui.label(
            egui::RichText::new(format!("Playing {n}"))
                .font(t::small())
                .color(t::MUTED),
        );
    }
}

/// The list's keys while it has the keyboard (as Ableton's browser): ↑ ↓ move (and preview),
/// → opens a folder or steps in, ← closes or steps out, Enter loads (or opens), Esc ends
/// hot-swap or lets the keyboard go, 1 to 7 put the row in a collection (0 out of all), T tags
/// it, Delete takes a place away. Hot-swapping: ← → jump between kinds. Takes the keys it
/// uses out of the frame's input.
pub fn keys(ctx: &egui::Context, b: &mut Browser) -> Vec<Act> {
    let mut out = Vec::new();
    if !b.open
        || !b.has_keys
        || b.tagging.is_some()
        || b.renaming.is_some()
        || b.menu.is_some()
        || ctx.text_edit_focused()
    {
        return out;
    }
    // N7f: asked about deleting one of your own: Enter or Delete deletes, Esc keeps it.
    if let Some(id) = b.deleting.clone() {
        let (yes, no) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::Enter)
                    || i.consume_key(egui::Modifiers::NONE, Key::Delete)
                    || i.consume_key(egui::Modifiers::NONE, Key::Backspace),
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        });
        if yes {
            b.deleting = None;
            out.push(Act::Delete(id));
        } else if no {
            b.deleting = None;
        }
        return out;
    }
    // N7f: F2 or Ctrl+R renames one of your own.
    let rename = ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::NONE, Key::F2)
            || i.consume_key(egui::Modifiers::COMMAND, Key::R)
    });
    if rename {
        if let Some(n) = b.selected().filter(|n| super::mine::own(n).is_some()) {
            b.renaming = Some((n.id.clone(), n.name.clone()));
        }
        return out;
    }
    b.refresh();
    let mut taken = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = e
            else {
                return true;
            };
            if modifiers.command || modifiers.alt {
                return true;
            }
            let ours = matches!(
                key,
                Key::ArrowUp
                    | Key::ArrowDown
                    | Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::Home
                    | Key::End
                    | Key::Enter
                    | Key::Escape
                    | Key::Delete
                    | Key::Backspace
                    | Key::T
                    | Key::Num0
                    | Key::Num1
                    | Key::Num2
                    | Key::Num3
                    | Key::Num4
                    | Key::Num5
                    | Key::Num6
                    | Key::Num7
            );
            if ours {
                taken.push(*key);
            }
            !ours
        });
    });
    for key in taken {
        let n = b.selected().cloned();
        match key {
            Key::Enter => match n {
                Some(n) if n.item.loadable() => out.push(Act::Load(n.id.clone(), None)),
                Some(n) if is_folder(&n) => {
                    let on = !b.folders_open.contains(&n.id);
                    b.toggle_folder(&n.id, on);
                }
                _ => {}
            },
            Key::Escape => {
                if b.hot.is_some() {
                    b.hot_swap(None);
                } else {
                    if b.previewing.is_some() {
                        out.push(Act::Preview(None));
                    }
                    b.has_keys = false;
                }
            }
            Key::T => {
                if let Some(n) = n.filter(|n| !matches!(n.item, Item::Note)) {
                    b.tagging = Some((n.id.clone(), String::new()));
                }
            }
            Key::Delete | Key::Backspace => {
                if let Some(n) = n.as_ref().filter(|n| super::mine::own(n).is_some()) {
                    // N7f: one of your own: asked first.
                    b.deleting = Some(n.id.clone());
                } else if let Some(n) =
                    n.filter(|n| matches!(n.item, Item::Place(Some(_))) && n.parent.is_none())
                {
                    b.remove_place(&n.id);
                }
            }
            Key::Num0
            | Key::Num1
            | Key::Num2
            | Key::Num3
            | Key::Num4
            | Key::Num5
            | Key::Num6
            | Key::Num7 => {
                let c = match key {
                    Key::Num1 => 1,
                    Key::Num2 => 2,
                    Key::Num3 => 3,
                    Key::Num4 => 4,
                    Key::Num5 => 5,
                    Key::Num6 => 6,
                    Key::Num7 => 7,
                    _ => 0,
                };
                if let Some(n) = n.filter(|n| !matches!(n.item, Item::Note | Item::Cat)) {
                    b.collect(&n.id, c);
                }
            }
            Key::ArrowLeft | Key::ArrowRight if b.hot.is_some() => {
                let dir = if key == Key::ArrowRight { 1 } else { -1 };
                let i = content::step_group(&b.rows, b.sel, dir);
                b.select(i);
                preview_selected(b, &mut out);
            }
            _ => {
                let nav = match key {
                    Key::ArrowUp => Nav::Up,
                    Key::ArrowDown => Nav::Down,
                    Key::ArrowLeft => Nav::Left,
                    Key::ArrowRight => Nav::Right,
                    Key::Home => Nav::Home,
                    _ => Nav::End,
                };
                let Some(m) = index::navigate(&b.tree, &b.rows, b.sel, nav, &b.folders_open) else {
                    continue;
                };
                b.sel = m.index;
                if let Some(f) = m.open {
                    b.toggle_folder(&f, true);
                } else if let Some(f) = m.close {
                    b.toggle_folder(&f, false);
                } else {
                    b.select(m.index);
                    preview_selected(b, &mut out);
                }
                b.refresh();
            }
        }
    }
    out
}

/// The id of a row as AccessKit names it (tests).
pub fn row_name(b: &Browser, id: &NodeId) -> Option<String> {
    b.tree.get(id).map(|n| n.name.clone())
}
