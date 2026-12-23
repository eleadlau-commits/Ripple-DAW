//! The piano roll's tool bar and its MIDI tools (N7b), as the page's (pianoroll.js's bar,
//! rollbar.js, groovepool.js): Steps (Alt+S), Draw, the grid (its own, with triplets: Ctrl+1 /
//! Ctrl+2), Scale, Quantise, the groove (the pool's, applied as the clip plays; ▾ its settings;
//! Commit), Legato / Reverse / Invert, Generate… and Transform… (Live 12's MIDI tools,
//! `notegen.rs`), the expression to draw (Alt+X), the controller lane (the common ones, then all
//! 128 CCs) and Clear, and the selection's Vel (Alt+V), Chance (Alt+C) and Vel ± fields (Enter
//! sets them). What doesn't fit gives way into a "⋯" menu, in the page's order.

use egui::{pos2, vec2, Align2, CornerRadius, Id, Role, Stroke, Ui, WidgetInfo};
use ripple_song::json::{Obj, Value};

use super::notegen::{self as gen, LfoTarget, Ornament, Quality, Recombine, SpanMode};
use super::notes::{self, Fold, Note};
use super::{geo, lane_info, open_menu, Roll, Which};
use crate::app::View;
use crate::arrange::menus::Item;
use crate::arrange::Action;
use crate::tokens as t;
use crate::widgets;

/// The commands this file runs (`roll-*` past N3's).
pub const TOOLS: [&str; 40] = [
    "roll-vel-field",
    "roll-expr-mode",
    "roll-chance-field",
    "roll-gen-euclid",
    "roll-gen-seed",
    "roll-gen-stacks",
    "roll-gen-rhythm",
    "roll-gen-shape",
    "roll-connect",
    "roll-recombine-pitch",
    "roll-recombine-shuffle",
    "roll-recombine-velocity",
    "roll-span-legato",
    "roll-span-tenuto",
    "roll-span-staccato",
    "roll-warp-slow",
    "roll-warp-fast",
    "roll-velshape-rise",
    "roll-velshape-fall",
    "roll-velshape-arch",
    "roll-chop-2",
    "roll-chop-4",
    "roll-chop-gate",
    "roll-glissando",
    "roll-lfo-velocity",
    "roll-lfo-pitch",
    "roll-lfo-length",
    "roll-lfo-chance",
    "roll-ornament-grace",
    "roll-ornament-mordent",
    "roll-ornament-turn",
    "roll-ornament-trill",
    "roll-strum",
    "roll-strum-down",
    "roll-flam",
    "roll-arp-up",
    "roll-arp-updown",
    "roll-step-view",
    "roll-notes-to-steps",
    "roll-steps-to-notes",
];

/// Generate… (the page's list, in its order).
pub const GENERATE: [(&str, &str); 5] = [
    ("roll-gen-rhythm", "Rhythm (again for another)"),
    ("roll-gen-euclid", "Euclidean rhythm"),
    ("roll-gen-seed", "Seed (random in the scale)"),
    ("roll-gen-shape", "Shape (again for the next shape)"),
    ("roll-gen-stacks", "Stacks (I–V–vi–IV)"),
];

/// Transform… (the page's list, in its order).
pub const TRANSFORM: [(&str, &str); 29] = [
    ("roll-strum", "Strum up"),
    ("roll-strum-down", "Strum down"),
    ("roll-flam", "Flam"),
    ("roll-arp-up", "Arpeggiate up"),
    ("roll-arp-updown", "Arpeggiate up and down"),
    ("roll-connect", "Connect (fill the gaps)"),
    ("roll-recombine-pitch", "Recombine: rotate pitches"),
    ("roll-recombine-shuffle", "Recombine: shuffle pitches"),
    ("roll-recombine-velocity", "Recombine: mirror velocities"),
    ("roll-span-legato", "Span: legato"),
    ("roll-span-tenuto", "Span: tenuto"),
    ("roll-span-staccato", "Span: staccato"),
    ("roll-warp-slow", "Time Warp: slowing down"),
    ("roll-warp-fast", "Time Warp: speeding up"),
    ("roll-velshape-rise", "Velocity Shaper: crescendo"),
    ("roll-velshape-fall", "Velocity Shaper: diminuendo"),
    ("roll-velshape-arch", "Velocity Shaper: swell"),
    ("roll-chop-2", "Chop in 2"),
    ("roll-chop-4", "Chop in 4"),
    ("roll-chop-gate", "Chop in 4, every other"),
    (
        "roll-glissando",
        "Glissando (each note bends into the next)",
    ),
    ("roll-lfo-velocity", "LFO: velocities in waves"),
    ("roll-lfo-pitch", "LFO: pitches in waves (in the scale)"),
    ("roll-lfo-length", "LFO: lengths in waves"),
    ("roll-lfo-chance", "LFO: chance in waves"),
    ("roll-ornament-grace", "Ornament: grace notes"),
    ("roll-ornament-mordent", "Ornament: mordent"),
    ("roll-ornament-turn", "Ornament: turn"),
    ("roll-ornament-trill", "Ornament: trill"),
];

/// The grid's choices (pianoroll.js GRIDS), with their menu ids.
pub const GRIDS: [(&str, f64); 10] = [
    ("grid-4", 4.0),
    ("grid-2", 2.0),
    ("grid-1", 1.0),
    ("grid-0.5", 0.5),
    ("grid-0.25", 0.25),
    ("grid-0.125", 0.125),
    ("grid-0.0625", 0.0625),
    ("grid-1/3", 1.0 / 3.0),
    ("grid-1/6", 1.0 / 6.0),
    ("grid-1/12", 1.0 / 12.0),
];

/// What drawing over a note writes: notes, or its own bend, slide or pressure (Alt+X steps).
pub const EXPR_MODES: [(&str, &str); 4] = [
    ("notes", "Notes"),
    ("bend", "Draw bend"),
    ("slide", "Draw slide"),
    ("pressure", "Draw pressure"),
];

/// The bar's typed fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Vel,
    Chance,
    Range,
}

/// The fields' text while typed, and a field asked to take the keyboard (Alt+V, Alt+C).
#[derive(Clone, Debug, Default)]
pub struct Fields {
    pub vel: String,
    pub chance: String,
    pub range: String,
    pub focus: Option<Field>,
    /// The fields that had the keyboard last frame.
    editing: Option<Field>,
}

impl Field {
    pub fn id(self) -> Id {
        Id::unique(("roll-field", self as u8))
    }
    pub fn name(self) -> &'static str {
        match self {
            Field::Vel => "Velocity of the selection",
            Field::Chance => "Chance of the selection",
            Field::Range => "Velocity range of the selection",
        }
    }
}

/// The bar's groups that give way when it is narrow (rollbar.js ROLL_GIVE_WAY: first to go
/// first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Hint,
    Expr,
    Edit,
    Tools,
    Range,
    Chance,
    Lane,
    Groove,
    Scale,
    Quantise,
}

const GIVE_WAY: [Group; 10] = [
    Group::Hint,
    Group::Expr,
    Group::Edit,
    Group::Tools,
    Group::Range,
    Group::Chance,
    Group::Lane,
    Group::Groove,
    Group::Scale,
    Group::Quantise,
];

/// The groups in the bar's order (the fixed ones are drawn around them).
const ORDER: [Group; 10] = [
    Group::Scale,
    Group::Quantise,
    Group::Groove,
    Group::Edit,
    Group::Tools,
    Group::Expr,
    Group::Lane,
    Group::Chance,
    Group::Range,
    Group::Hint,
];

/// A first guess at a group's width before it was ever drawn.
fn guess(g: Group) -> f32 {
    match g {
        Group::Hint => 64.0,
        Group::Expr => 112.0,
        Group::Edit => 170.0,
        Group::Tools => 186.0,
        Group::Range => 84.0,
        Group::Chance => 96.0,
        Group::Lane => 206.0,
        Group::Groove => 200.0,
        Group::Scale => 330.0,
        Group::Quantise => 92.0,
    }
}

impl Roll {
    /// The groups shown in the "⋯" menu now.
    pub fn given_way(&self) -> Vec<Group> {
        self.gave_way.clone()
    }

    /// Where a generator writes: the clip's span as shown.
    fn gen_span(&self, grid: f64) -> gen::Span {
        let s = self.clip.as_ref().map(|c| c.span);
        gen::Span {
            from: s.map_or(0.0, |s| s.offset),
            len: s.map_or(4.0, |s| s.beats),
            grid,
        }
    }

    /// The scale the generators keep to: the clip's when it is on.
    fn gen_scale(&self) -> Option<notes::Scale> {
        let s = self.scale();
        s.on.then_some(s)
    }

    /// The lowest selected pitch, else the kick pad (drumpads.js kickPad), else C1.
    fn low_or_kick(&self) -> i32 {
        if let Some(p) = self
            .sel
            .iter()
            .filter_map(|i| self.notes.get(*i))
            .map(|n| n.p)
            .min()
        {
            return p;
        }
        let Some(pads) = self.clip.as_ref().and_then(|c| c.pads.as_ref()) else {
            return 36;
        };
        let mut pads = pads.clone();
        pads.sort_by_key(|x| x.0);
        let kick = pads.iter().find(|(_, n)| {
            let n = n.to_lowercase();
            n.split(|c: char| !c.is_alphanumeric())
                .any(|w| w == "kick" || w == "bd")
                || n.contains("bass drum")
                || n.contains("bassdrum")
        });
        kick.or(pads.first()).map_or(36, |x| x.0)
    }

    /// A generator's notes added (even to an empty clip), selected, as one undo step.
    fn generate(&mut self, label: &str, f: impl FnOnce(&[Note]) -> notes::Edited) -> Vec<Action> {
        if self.id.is_none() {
            return Vec::new();
        }
        let (n, s) = f(&self.notes);
        self.notes = n;
        self.sel = s;
        self.commit(label)
    }

    /// Typed into a field and Enter pressed: the selection's velocity, chance or range.
    fn set_field(&mut self, f: Field) -> Vec<Action> {
        let text = match f {
            Field::Vel => self.fields.vel.trim().to_string(),
            Field::Chance => self.fields.chance.trim().to_string(),
            Field::Range => self.fields.range.trim().to_string(),
        };
        let Ok(v) = text.parse::<f64>() else {
            return Vec::new();
        };
        if !v.is_finite() || self.sel.is_empty() {
            return Vec::new();
        }
        match f {
            Field::Vel => self.edit("Velocity", |n, s| {
                notes::set_velocity(n, s, v.round() as i32)
            }),
            Field::Chance => self.edit("Chance", |n, s| notes::set_chance(n, s, v)),
            Field::Range => self.edit("Velocity range", |n, s| notes::set_vel_range(n, s, v)),
        }
    }

    /// The fields show the selection when not being typed in.
    fn sync_fields(&mut self) {
        let show = |r: Option<(i32, i32)>| match r {
            Some((lo, hi)) if lo == hi => lo.to_string(),
            _ => String::new(),
        };
        let has = !self.sel.is_empty();
        let ed = self.fields.editing;
        if ed != Some(Field::Vel) {
            self.fields.vel = show(
                has.then(|| notes::velocity_of(&self.notes, &self.sel))
                    .flatten(),
            );
        }
        if ed != Some(Field::Chance) {
            self.fields.chance = show(
                has.then(|| notes::chance_of(&self.notes, &self.sel))
                    .flatten(),
            );
        }
        if ed != Some(Field::Range) {
            self.fields.range = show(
                has.then(|| notes::vel_range_of(&self.notes, &self.sel))
                    .flatten(),
            );
        }
    }

    fn placeholder(&self, f: Field) -> String {
        if self.sel.is_empty() {
            return "—".into();
        }
        let r = match f {
            Field::Vel => notes::velocity_of(&self.notes, &self.sel),
            Field::Chance => notes::chance_of(&self.notes, &self.sel),
            Field::Range => notes::vel_range_of(&self.notes, &self.sel),
        };
        r.map_or("—".into(), |(lo, hi)| format!("{lo}–{hi}"))
    }

    /// Asks a field for the keyboard (shown in the "⋯" menu when it gave way).
    fn focus_field(&mut self, f: Field) {
        let g = match f {
            Field::Vel => None,
            Field::Chance => Some(Group::Chance),
            Field::Range => Some(Group::Range),
        };
        if g.is_some_and(|g| self.gave_way.contains(&g)) {
            self.more_pop = true;
        }
        self.fields.focus = Some(f);
    }
}

/// Runs one of [`TOOLS`] (`cmd` without `roll-`); None for another.
pub fn run(cmd: &str, r: &mut Roll) -> Option<Vec<Action>> {
    let has = !r.sel.is_empty();
    let grid = r.grid.max(1.0 / 64.0);
    let sc = r.gen_scale();
    let sc = sc.as_ref();
    let orn = grid.min(1.0 / 16.0) / 2.0;
    Some(match cmd {
        "vel-field" if has => {
            r.focus_field(Field::Vel);
            Vec::new()
        }
        "chance-field" if has => {
            r.focus_field(Field::Chance);
            Vec::new()
        }
        "vel-field" | "chance-field" => Vec::new(),
        "expr-mode" => {
            let i = EXPR_MODES
                .iter()
                .position(|m| Some(m.0) == r.expr || (m.0 == "notes" && r.expr.is_none()))
                .unwrap_or(0);
            let next = EXPR_MODES[(i + 1) % EXPR_MODES.len()];
            r.expr = (next.0 != "notes").then_some(next.0);
            vec![Action::Status(format!("Expression: {}", next.1))]
        }
        "gen-euclid" => {
            let pitch = r.low_or_kick();
            let sp = r.gen_span(grid.min(0.25));
            r.generate("Euclidean rhythm", |n| gen::euclid(n, sp, 16.0, 5.0, pitch))
        }
        "gen-seed" => {
            r.counts[0] += 1;
            let root = 60 + sc.map_or(0, |s| s.root);
            let sp = r.gen_span(grid);
            let count = ((sp.len * 2.0 + 0.5).floor() as usize).max(4);
            let seed = gen::id_seed(r.id.as_deref().unwrap_or(""), r.counts[0]);
            let sc = sc.cloned();
            r.generate("Seed", |n| {
                gen::seed(n, sp, count, root, root + 12, sc.as_ref(), seed)
            })
        }
        "gen-stacks" => {
            let s = sc.cloned().unwrap_or_default();
            let sp = r.gen_span(grid);
            let each = grid.max(sp.len / 4.0);
            r.generate("Stacks", |n| {
                gen::stacks(n, sp.from, &[1, 5, 6, 4], each, 3, 48 + s.root, Some(&s))
            })
        }
        "gen-rhythm" => {
            r.counts[1] += 1;
            let pitch = r.low_or_kick();
            let sp = r.gen_span(grid.min(0.25));
            let pattern = r.counts[1];
            r.generate("Rhythm", |n| gen::rhythm(n, sp, 16.0, 0.5, pattern, pitch))
        }
        "gen-shape" => {
            let name = gen::SHAPES[r.counts[2] as usize % gen::SHAPES.len()];
            r.counts[2] += 1;
            let root = 60 + sc.map_or(0, |s| s.root);
            let sp = r.gen_span(grid.max(0.125));
            let seed = r.counts[2];
            let sc = sc.cloned();
            r.generate(&format!("Shape ({name})"), |n| {
                gen::shape(n, sp, name, root - 5, root + 12, sc.as_ref(), seed)
            })
        }
        "connect" => {
            let sc = sc.cloned();
            r.edit_sel("Connect", |n, s| gen::connect(n, s, grid, sc.as_ref()))
        }
        "recombine-pitch" => r.edit("Recombine", |n, s| {
            gen::recombine(n, s, Quality::Pitch, Recombine::Rotate)
        }),
        "recombine-shuffle" => {
            r.counts[3] += 1;
            let seed = r.counts[3];
            r.edit("Recombine", |n, s| {
                gen::recombine(n, s, Quality::Pitch, Recombine::Shuffle(seed))
            })
        }
        "recombine-velocity" => r.edit("Recombine", |n, s| {
            gen::recombine(n, s, Quality::Velocity, Recombine::Mirror)
        }),
        "span-legato" => r.edit("Span", |n, s| gen::span(n, s, SpanMode::Legato)),
        "span-tenuto" => r.edit("Span", |n, s| gen::span(n, s, SpanMode::Tenuto(0.75))),
        "span-staccato" => r.edit("Span", |n, s| gen::span(n, s, SpanMode::Staccato(0.5))),
        "warp-slow" => r.edit("Time Warp", |n, s| gen::time_warp(n, s, 0.6)),
        "warp-fast" => r.edit("Time Warp", |n, s| gen::time_warp(n, s, -0.6)),
        "velshape-rise" => r.edit("Velocity Shaper", |n, s| {
            gen::velocity_shaper(n, s, "rise", 40.0, 127.0)
        }),
        "velshape-fall" => r.edit("Velocity Shaper", |n, s| {
            gen::velocity_shaper(n, s, "fall", 40.0, 127.0)
        }),
        "velshape-arch" => r.edit("Velocity Shaper", |n, s| {
            gen::velocity_shaper(n, s, "arch", 50.0, 127.0)
        }),
        "chop-2" => r.edit_sel("Chop", |n, s| gen::chop(n, s, 2, false)),
        "chop-4" => r.edit_sel("Chop", |n, s| gen::chop(n, s, 4, false)),
        "chop-gate" => r.edit_sel("Chop", |n, s| gen::chop(n, s, 4, true)),
        "glissando" => r.edit("Glissando", gen::glissando),
        "lfo-velocity" => r.edit("LFO", |n, s| gen::lfo(n, s, LfoTarget::Velocity, None)),
        "lfo-pitch" => {
            let sc = sc.cloned();
            r.edit("LFO", |n, s| gen::lfo(n, s, LfoTarget::Pitch, sc.as_ref()))
        }
        "lfo-length" => r.edit("LFO", |n, s| gen::lfo(n, s, LfoTarget::Length, None)),
        "lfo-chance" => r.edit("LFO", |n, s| gen::lfo(n, s, LfoTarget::Chance, None)),
        "ornament-grace" => r.edit_sel("Ornament", |n, s| gen::flam(n, s, orn, -1, 0.8)),
        "ornament-mordent" => r.edit_sel("Ornament", |n, s| {
            gen::ornament(n, s, Ornament::Mordent, orn, 2)
        }),
        "ornament-turn" => r.edit_sel("Ornament", |n, s| {
            gen::ornament(n, s, Ornament::Turn, orn, 2)
        }),
        "ornament-trill" => r.edit_sel("Ornament", |n, s| {
            gen::ornament(n, s, Ornament::Trill, orn, 2)
        }),
        "strum" => {
            let step = grid.min(1.0 / 32.0);
            r.edit("Strum", |n, s| gen::strum(n, s, step))
        }
        "strum-down" => {
            let step = grid.min(1.0 / 32.0);
            r.edit("Strum", |n, s| gen::strum(n, s, -step))
        }
        "flam" => r.edit_sel("Flam", |n, s| gen::flam(n, s, 1.0 / 32.0, 0, 0.6)),
        "arp-up" => r.edit_sel("Arpeggiate", |n, s| gen::arpeggiate(n, s, grid, false)),
        "arp-updown" => r.edit_sel("Arpeggiate", |n, s| gen::arpeggiate(n, s, grid, true)),
        _ => return None,
    })
}

// ---- The bar ----

/// The tool bar: the fixed controls and the groups that fit, the rest under "⋯".
pub fn bar(ui: &mut Ui, r: &mut Roll, view: &mut View, out: &mut Vec<Action>) {
    if r.clip.is_none() {
        return;
    }
    r.sync_fields();
    let avail = ui.available_width();
    // The fixed part: the name, Steps, Draw, the grid, Vel, and room for "⋯".
    let fixed = 150.0 + 52.0 + 40.0 + 44.0 + 70.0 + 78.0 + 30.0;
    let room = avail - fixed;
    let total: f32 = ORDER.iter().map(|g| r.group_w(*g) + 10.0).sum();
    let mut gone = Vec::new();
    let mut need = total;
    for g in GIVE_WAY {
        if need <= room {
            break;
        }
        need -= r.group_w(g) + 10.0;
        gone.push(g);
    }
    r.gave_way = gone.clone();
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let name = if let Some(m) = &r.multi {
            format!("{} clips", m.len())
        } else {
            r.clip.as_ref().map(|c| c.name.clone()).unwrap_or_default()
        };
        let name = widgets::elided(ui, &name, 140.0, t::TEXT);
        let (_, nr) = ui.allocate_space(vec2(name.size().x.max(20.0), 18.0));
        ui.painter().galley(
            pos2(nr.min.x, nr.center().y - name.size().y / 2.0),
            name,
            t::TEXT,
        );
        ui.add_space(6.0);
        let steps_ok = r.multi.is_none();
        let resp = if steps_ok {
            widgets::toggle(ui, "Step sequencer view", "Steps", r.steps_on, t::ACCENT)
        } else {
            widgets::button(ui, "Step sequencer view", "Steps", false)
        };
        if resp.clicked() {
            out.push(Action::Run("roll-step-view".into()));
        }
        // N7c: the clip's envelopes (Alt+E).
        if r.multi.is_none()
            && widgets::button(ui, "Clip envelopes", "Env", true)
                .on_hover_text("This clip's envelopes: device parameters, volume, pan (Alt+E)")
                .clicked()
        {
            out.push(Action::Run("clip-envelopes".into()));
        }
        if r.steps_on {
            // The step view has its own bar under this one.
            let (_, hr) = ui.allocate_space(vec2(70.0, 18.0));
            ui.painter().text(
                hr.left_center(),
                Align2::LEFT_CENTER,
                "Esc closes",
                t::small(),
                t::QUIET,
            );
            return;
        }
        if widgets::toggle(ui, "Draw mode", "Draw", r.draw, t::ACCENT).clicked() {
            out.push(Action::Run("roll-draw-mode".into()));
        }
        let gname = geo::grid_name(r.grid);
        let snap = view.arrange.snap_on;
        let label = if snap {
            gname
        } else {
            format!("{gname} (off)")
        };
        let gr = super::chip_rect(ui, 64.0);
        if widgets::menu_chip(ui, gr, Id::unique("roll-grid"), "Grid", &label, true).clicked() {
            let mut items: Vec<Item> = GRIDS
                .iter()
                .map(|(id, g)| Item::toggle(id, geo::grid_name(*g), (r.grid - g).abs() < 1e-9))
                .collect();
            items.push(Item::Sep);
            items.push(Item::toggle("snap", "Snap to the grid (Ctrl+4)", snap));
            open_menu(r, Which::Grid, items, gr);
        }
        for g in ORDER {
            if gone.contains(&g) {
                continue;
            }
            if g == Group::Chance {
                // The selection's velocity comes first on the right.
                ui.add_space(6.0);
                field(ui, r, Field::Vel, "Vel", out);
            }
            let x0 = ui.cursor().min.x;
            group(ui, g, r, view, out);
            let w = ui.cursor().min.x - x0;
            r.group_ws.insert(g, w);
            ui.add_space(6.0);
        }
        if gone.contains(&Group::Chance) {
            ui.add_space(6.0);
            field(ui, r, Field::Vel, "Vel", out);
        }
        if !gone.is_empty() {
            let mr = super::chip_rect(ui, 22.0);
            if widgets::head_button(
                ui,
                mr,
                Id::unique("roll-more"),
                "More of the bar",
                "...",
                r.more_pop,
            )
            .clicked()
            {
                r.more_pop = !r.more_pop;
            }
            r.more_at = mr;
        }
    });
    if gone.is_empty() {
        r.more_pop = false;
    }
}

/// The "⋯" menu: the groups that gave way, one a row.
pub fn more_pop(ctx: &egui::Context, r: &mut Roll, view: &mut View, out: &mut Vec<Action>) {
    if !r.more_pop || r.gave_way.is_empty() {
        return;
    }
    let gone = r.gave_way.clone();
    let pos = pos2(r.more_at.max.x - 320.0, r.more_at.max.y + 4.0);
    let area = egui::Area::new(Id::unique("roll-more-pop"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::MENU_LINE))
                .corner_radius(CornerRadius::same(t::RADIUS_MENU))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    for g in GIVE_WAY.iter().rev() {
                        if !gone.contains(g) {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let x0 = ui.cursor().min.x;
                            group(ui, *g, r, view, out);
                            let w = ui.cursor().min.x - x0;
                            r.group_ws.insert(*g, w);
                        });
                    }
                });
        });
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let pressed_out = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer.press_origin().is_some_and(|p| {
                !area.response.rect.contains(p) && !r.more_at.contains(p) && r.menu.is_none()
            })
    });
    if (esc && r.fields.editing.is_none()) || pressed_out {
        r.more_pop = false;
    }
}

/// One of the groups.
fn group(ui: &mut Ui, g: Group, r: &mut Roll, _view: &mut View, out: &mut Vec<Action>) {
    let multi = r.multi.is_some();
    match g {
        Group::Hint => {
            let (_, hr) = ui.allocate_space(vec2(60.0, 18.0));
            ui.painter().text(
                hr.left_center(),
                Align2::LEFT_CENTER,
                "Esc closes",
                t::small(),
                t::QUIET,
            );
        }
        Group::Scale => {
            let sc = r.scale();
            if widgets::toggle(ui, "Scale mode", "Scale", sc.on, t::ACCENT).clicked() {
                let mut s = sc.clone();
                s.on = !s.on;
                out.extend(r.set_scale(s));
            }
            let rr = super::chip_rect(ui, 40.0);
            if widgets::menu_chip(
                ui,
                rr,
                Id::unique("roll-root"),
                "Scale root",
                notes::NOTE_NAMES[sc.root as usize],
                sc.on,
            )
            .clicked()
            {
                let items = notes::NOTE_NAMES
                    .iter()
                    .map(|n| Item::toggle(n, *n, *n == notes::NOTE_NAMES[sc.root as usize]))
                    .collect();
                open_menu(r, Which::Root, items, rr);
            }
            let mr = super::chip_rect(ui, 110.0);
            if widgets::menu_chip(ui, mr, Id::unique("roll-mode"), "Scale", sc.name(), sc.on)
                .clicked()
            {
                let items = notes::SCALE_STEPS
                    .iter()
                    .map(|s| Item::toggle(s.0, s.1, s.0 == sc.mode))
                    .collect();
                open_menu(r, Which::Mode, items, mr);
            }
            let folded = matches!(r.fold, Fold::Notes | Fold::Pads);
            if widgets::toggle(ui, "Fold", "Fold", folded, t::ACCENT).clicked() {
                out.extend(r.set_fold(Fold::Notes));
            }
            if widgets::toggle(
                ui,
                "Fold to scale",
                "Fold to scale",
                r.fold == Fold::Scale,
                t::ACCENT,
            )
            .clicked()
            {
                out.extend(r.set_fold(Fold::Scale));
            }
        }
        Group::Quantise => {
            if widgets::button(ui, "Quantise", "Quantise", !r.notes.is_empty()).clicked() {
                out.extend(r.quantise());
            }
            let qr = super::chip_rect(ui, 16.0);
            if widgets::head_button(
                ui,
                qr,
                Id::unique("roll-quantise-more"),
                "Quantise settings",
                " ▾",
                r.q_pop,
            )
            .clicked()
            {
                r.q_pop = !r.q_pop;
            }
        }
        Group::Groove => {
            let ok = !multi && !r.is_slot();
            let cur = r.clip_groove();
            let list = r.groove_list();
            let name = cur
                .as_ref()
                .and_then(|id| list.iter().find(|g| &g.0 == id))
                .map_or("No groove".to_string(), |g| g.1.clone());
            let gr = super::chip_rect(ui, 116.0);
            if widgets::menu_chip(ui, gr, Id::unique("roll-groove"), "Groove", &name, ok).clicked()
            {
                let mut items = vec![Item::toggle("none", "No groove", cur.is_none())];
                for (i, (id, n)) in list.iter().enumerate().take(super::groove::MAX_LISTED) {
                    items.push(Item::toggle(
                        super::groove::ITEM_IDS[i],
                        n.clone(),
                        cur.as_deref() == Some(id.as_str()),
                    ));
                }
                open_menu(r, Which::Groove, items, gr);
            }
            let pr = super::chip_rect(ui, 16.0);
            if ok
                && widgets::head_button(
                    ui,
                    pr,
                    Id::unique("roll-groove-more"),
                    "The groove pool",
                    " ▾",
                    r.groove_pop,
                )
                .clicked()
            {
                r.groove_pop = !r.groove_pop;
                r.groove_at = pr;
            }
            if widgets::button(ui, "Commit groove", "Commit", ok && cur.is_some()).clicked() {
                if let Some(id) = r.id.clone() {
                    let mut o = Obj::new();
                    o.insert("cmd", "commitGroove");
                    o.insert("id", id.as_str());
                    o.insert("label", "Commit groove");
                    out.push(Action::Apply(Value::Obj(o)));
                }
            }
        }
        Group::Edit => {
            for (id, name) in [
                ("roll-legato", "Legato"),
                ("roll-reverse", "Reverse"),
                ("roll-invert", "Invert"),
            ] {
                if widgets::button(ui, name, name, !r.notes.is_empty()).clicked() {
                    out.push(Action::Run(id.into()));
                }
            }
        }
        Group::Tools => {
            let gr = super::chip_rect(ui, 84.0);
            if widgets::menu_chip(
                ui,
                gr,
                Id::unique("roll-generate"),
                "Generate notes",
                "Generate…",
                true,
            )
            .clicked()
            {
                let items = GENERATE.iter().map(|(id, l)| Item::new(id, *l)).collect();
                open_menu(r, Which::Run, items, gr);
            }
            let xr = super::chip_rect(ui, 90.0);
            if widgets::menu_chip(
                ui,
                xr,
                Id::unique("roll-transform"),
                "Transform notes",
                "Transform…",
                !r.notes.is_empty(),
            )
            .clicked()
            {
                let items = TRANSFORM.iter().map(|(id, l)| Item::new(id, *l)).collect();
                open_menu(r, Which::Run, items, xr);
            }
        }
        Group::Expr => {
            let cur = r.expr.unwrap_or("notes");
            let label = EXPR_MODES
                .iter()
                .find(|m| m.0 == cur)
                .map_or("Notes", |m| m.1);
            let er = super::chip_rect(ui, 106.0);
            if widgets::menu_chip(ui, er, Id::unique("roll-expr"), "Expression", label, true)
                .clicked()
            {
                let items = EXPR_MODES
                    .iter()
                    .map(|(id, l)| Item::toggle(id, *l, *id == cur))
                    .collect();
                open_menu(r, Which::Expr, items, er);
            }
        }
        Group::Lane => {
            let lane_name = r
                .lane
                .as_deref()
                .and_then(lane_info)
                .map_or("No controller lane".to_string(), |i| i.name);
            let lr = super::chip_rect(ui, 150.0);
            if widgets::menu_chip(
                ui,
                lr,
                Id::unique("roll-lane"),
                "Controller lane",
                &lane_name,
                !multi,
            )
            .clicked()
            {
                let items = lane_items(r);
                open_menu(r, Which::Lane, items, lr);
            }
            let has_pts = !multi && !r.lane_pts().is_empty();
            if widgets::button(ui, "Clear controller lane", "Clear", has_pts).clicked() {
                r.set_lane_pts(Vec::new());
                r.cc_sel = None;
                out.extend(r.commit("Clear controller lane"));
            }
        }
        Group::Chance => field(ui, r, Field::Chance, "Chance", out),
        Group::Range => field(ui, r, Field::Range, "Vel ±", out),
    }
}

/// The lane menu: none, the common lanes, then every CC (those with points marked •).
pub fn lane_items(r: &Roll) -> Vec<Item> {
    let mut items = vec![Item::toggle("none", "No controller lane", r.lane.is_none())];
    let mark = |k: &str| if r.cc.get(k).is_some() { " •" } else { "" };
    items.push(Item::Sep);
    for (k, _) in geo::COMMON_LANES {
        let info = lane_info(k).expect("a lane");
        items.push(Item::toggle(
            k,
            format!("{}{}", info.name, mark(k)),
            r.lane.as_deref() == Some(k),
        ));
    }
    items.push(Item::Sep);
    // Every CC (those already listed among the common ones once: a menu's ids are its own).
    for n in 0..128 {
        let k = geo::lane_key(&format!("cc{n}")).expect("a CC lane");
        if geo::COMMON_LANES.iter().any(|c| c.0 == k) {
            continue;
        }
        let info = lane_info(k).expect("a lane");
        items.push(Item::toggle(
            k,
            format!("{}{}", info.name, mark(k)),
            r.lane.as_deref() == Some(k),
        ));
    }
    items
}

/// A typed field with its label: Enter sets it on the selection, Escape gives the keys back.
fn field(ui: &mut Ui, r: &mut Roll, f: Field, label: &str, out: &mut Vec<Action>) {
    let (_, lr) = ui.allocate_space(vec2(
        ui.painter()
            .layout_no_wrap(label.into(), t::small(), t::MUTED)
            .size()
            .x
            + 2.0,
        18.0,
    ));
    ui.painter().text(
        lr.left_center(),
        Align2::LEFT_CENTER,
        label,
        t::small(),
        t::MUTED,
    );
    let enabled = !r.sel.is_empty();
    let hint = r.placeholder(f);
    let text = match f {
        Field::Vel => &mut r.fields.vel,
        Field::Chance => &mut r.fields.chance,
        Field::Range => &mut r.fields.range,
    };
    let resp = ui.add_enabled(
        enabled,
        egui::TextEdit::singleline(text)
            .id(f.id())
            .desired_width(34.0)
            .font(t::small())
            .hint_text(hint)
            .margin(egui::Margin::symmetric(3, 1)),
    );
    let value = text.clone();
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::TextInput, enabled, f.name());
        i.current_text_value = Some(value.clone());
        i
    });
    if r.fields.focus == Some(f) && enabled {
        resp.request_focus();
        // Its text selected, so typing replaces it (pianoroll.js: focus(), select()).
        let mut st = egui::TextEdit::load_state(ui.ctx(), f.id()).unwrap_or_default();
        let all = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(value.chars().count()),
        );
        st.cursor.set_char_range(Some(all));
        st.store(ui.ctx(), f.id());
        r.fields.focus = None;
    }
    if resp.has_focus() {
        r.fields.editing = Some(f);
    } else if r.fields.editing == Some(f) {
        r.fields.editing = None;
    }
    if resp.lost_focus() {
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter {
            out.extend(r.set_field(f));
        }
        r.fields.editing = None;
        r.focus = true;
    }
}

impl Roll {
    fn group_w(&self, g: Group) -> f32 {
        self.group_ws.get(&g).copied().unwrap_or_else(|| guess(g))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_a_command_of_the_list() {
        let list = crate::commands::Commands::standard();
        for id in TOOLS {
            assert!(list.get(id).is_some(), "{id}");
        }
        for (id, _) in GENERATE.iter().chain(TRANSFORM.iter()) {
            assert!(TOOLS.contains(id), "{id}");
        }
    }

    #[test]
    fn the_lane_menu_lists_every_cc() {
        let r = Roll::default();
        let items = lane_items(&r);
        let ccs = items
            .iter()
            .filter_map(Item::pickable)
            .filter(|k| k.starts_with("cc"))
            .count();
        assert_eq!(ccs, 128);
    }
}
