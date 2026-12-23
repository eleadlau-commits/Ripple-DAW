//! Lessons (Help → Lessons), as the page's (`app/web/lite/lessons.js`): six short hands-on
//! lessons, each on a template song (or Empty). A lesson opens its template, then shows one step
//! at a time on a small card with a ring round the part of the window the step is about. The app
//! is not blocked: the person does the step themselves (keys, clicks, drags), and the lesson
//! watches the song's state and moves on when the step is done. "Show me" does the step for them
//! (the step's command, or a small action of its own).
//!
//! The words live in `docs/manual/lessons/<id>.md` (built in): the title (#), one line about the
//! lesson, then one ## heading and paragraph per step. What each step points at, runs and waits
//! for lives here, in [`LESSONS`], step by step in the same order (the tests check the two agree,
//! and that every command exists).
//!
//! The places a step points at are spots the views name as they draw ([`spot`]: only while a
//! lesson runs), else the tour's places (the transport bar, the arrangement, the bottom panel).

use super::manual::{self, Block, Run};
use crate::app::Workspace;
use crate::prefs::Prefs;
use crate::tokens as t;
use egui::{Id, Rect, Role, Stroke, WidgetInfo};
use ripple_song::json::{Obj, Value};

/// The lessons finished on this computer: `[id]` (lessons.js KEY).
pub const KEY: &str = "ripple-lite:lessons";

/// Help's Lessons tab.
pub const PAGE: &str = "lessons";

/// The Lessons tab's words above the list (help.js).
pub const INTRO: &str = "# Lessons\n\nShort lessons you do in the app, each on a template song. Every step waits for you to do it. **Show me** does it for you.";

/// The commands: the list, and each lesson by name.
pub const USABLE: [&str; 7] = [
    "lessons",
    "lesson-play-and-loop",
    "lesson-make-a-beat",
    "lesson-beat-from-empty",
    "lesson-record-a-take",
    "lesson-launch-scenes",
    "lesson-mix-and-export",
];

// ---- What the lessons watch ----

/// The song and the window as the lessons see them: plain values, compared between ticks
/// (lessons.js snapshot).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub playing: bool,
    pub recording: bool,
    pub armed: usize,
    pub metronome: bool,
    pub looping: bool,
    pub clips: usize,
    pub notes: usize,
    pub roll: bool,
    pub session: bool,
    /// The scenes playing (their ids, sorted).
    pub scenes: Vec<String>,
    pub mixer: bool,
    /// Per track: the fader (×1000, rounded), mute and solo.
    pub gains: Vec<i64>,
    pub mutes: Vec<bool>,
    pub solos: Vec<bool>,
    pub computer: bool,
    pub exporting: bool,
    /// Drum Rack tracks, and their pads holding a sound.
    pub drums: usize,
    pub pads: usize,
}

/// When a step is done: `(now, at the step's start, at the lesson's start)`.
type DoneFn = fn(&Snapshot, &Snapshot, &Snapshot) -> bool;

/// What Show me does beyond the step's command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Show {
    /// The step's command.
    Cmd,
    /// No Show me (the person does it).
    No,
    /// Opens the Drums track's MIDI clip in the piano roll.
    OpenDrumClip,
    /// Runs the command on the track named so (else the first instrument track).
    OnTrack(&'static str),
    /// Runs the command on the first Drum Rack track.
    OnDrums,
    /// Loads the Ripple Kit onto the first Drum Rack track.
    LoadKit,
    /// Launches the first scene; a scene not playing.
    LaunchFirst,
    LaunchOther,
    /// Takes the Chords track's fader down to 70%.
    Level,
}

pub struct Step {
    /// Its heading's slug in the lesson's Markdown.
    pub id: &'static str,
    /// Where it points: the first of these places that shows wins.
    pub at: &'static [&'static str],
    /// The command that does it (its keys in the text follow the person's own).
    pub cmd: &'static str,
    pub done: DoneFn,
    pub show: Show,
}

pub struct Lesson {
    pub id: &'static str,
    pub template: &'static str,
    pub md: &'static str,
    pub steps: &'static [Step],
}

const fn step(
    id: &'static str,
    at: &'static [&'static str],
    cmd: &'static str,
    done: DoneFn,
) -> Step {
    Step {
        id,
        at,
        cmd,
        done,
        show: Show::Cmd,
    }
}

const fn shown(
    id: &'static str,
    at: &'static [&'static str],
    cmd: &'static str,
    done: DoneFn,
    show: Show,
) -> Step {
    Step {
        id,
        at,
        cmd,
        done,
        show,
    }
}

fn playing(s: &Snapshot, _: &Snapshot, _: &Snapshot) -> bool {
    s.playing
}
fn stopped(s: &Snapshot, _: &Snapshot, _: &Snapshot) -> bool {
    !s.playing
}

pub static LESSONS: [Lesson; 6] = [
    Lesson {
        id: "play-and-loop",
        template: "beat",
        md: include_str!("../../../../../docs/manual/lessons/play-and-loop.md"),
        steps: &[
            step("play", &["play"], "play", playing),
            step(
                "turn-on-the-metronome",
                &["metronome"],
                "metronome",
                |s, a, _| s.metronome != a.metronome,
            ),
            step("let-it-run-on", &["loop"], "loop", |s, _, _| !s.looping),
            step("loop-again", &["loop"], "loop", |s, _, _| s.looping),
            step("stop", &["play"], "play", stopped),
        ],
    },
    Lesson {
        id: "make-a-beat",
        template: "beat",
        md: include_str!("../../../../../docs/manual/lessons/make-a-beat.md"),
        steps: &[
            shown(
                "open-the-drum-clip",
                &["arrangement"],
                "piano-roll",
                |s, _, _| s.roll,
                Show::OpenDrumClip,
            ),
            step(
                "add-hits",
                &["roll", "devices"],
                "roll-gen-euclid",
                |s, a, _| s.notes > a.notes,
            ),
            step("hear-it", &["play"], "play", playing),
            shown(
                "solo-the-drums",
                &["heads"],
                "solo",
                |s, a, _| s.solos != a.solos,
                Show::OnTrack("Drums"),
            ),
            step("stop", &["play"], "play", stopped),
        ],
    },
    Lesson {
        id: "beat-from-empty",
        template: "empty",
        md: include_str!("../../../../../docs/manual/lessons/beat-from-empty.md"),
        steps: &[
            step("add-a-drum-rack", &["heads"], "drum-rack", |s, _, _| {
                s.drums > 0
            }),
            shown(
                "load-a-kit",
                &["devices"],
                "browser",
                |s, _, _| s.pads > 0,
                Show::LoadKit,
            ),
            shown(
                "make-a-clip",
                &["arrangement"],
                "midi-clip",
                |s, a, _| s.roll && s.clips > a.clips,
                Show::OnDrums,
            ),
            step(
                "add-hits",
                &["roll", "devices"],
                "roll-gen-euclid",
                |s, a, _| s.notes > a.notes,
            ),
            step("hear-it", &["play"], "play", playing),
            step("stop", &["play"], "play", stopped),
        ],
    },
    Lesson {
        id: "record-a-take",
        template: "song",
        md: include_str!("../../../../../docs/manual/lessons/record-a-take.md"),
        steps: &[
            shown(
                "arm-the-lead",
                &["heads"],
                "arm",
                |s, _, _| s.armed > 0,
                Show::OnTrack("Lead"),
            ),
            step(
                "play-from-the-keyboard",
                &["heads"],
                "computer-midi",
                |s, _, _| s.computer,
            ),
            step("record", &["record"], "record", |s, _, _| s.recording),
            shown(
                "play-then-stop",
                &["play"],
                "play",
                |s, _, first| !s.recording && s.clips > first.clips,
                Show::No,
            ),
            step("keyboard-off", &["heads"], "computer-midi", |s, _, _| {
                !s.computer
            }),
        ],
    },
    Lesson {
        id: "launch-scenes",
        template: "live",
        md: include_str!("../../../../../docs/manual/lessons/launch-scenes.md"),
        steps: &[
            shown(
                "launch-a-scene",
                &["session", "arrangement"],
                "launch-scene",
                |s, _, _| !s.scenes.is_empty(),
                Show::LaunchFirst,
            ),
            shown(
                "change-scenes",
                &["session", "arrangement"],
                "launch-scene",
                |s, a, _| s.scenes.iter().any(|x| !a.scenes.contains(x)),
                Show::LaunchOther,
            ),
            step(
                "stop-the-clips",
                &["session", "arrangement"],
                "stop-all",
                |s, _, _| s.scenes.is_empty(),
            ),
            step("stop-the-transport", &["play"], "play", |s, _, _| {
                !s.playing && s.scenes.is_empty()
            }),
            step(
                "see-the-arrangement",
                &["session-btn"],
                "session",
                |s, _, _| !s.session,
            ),
        ],
    },
    Lesson {
        id: "mix-and-export",
        template: "beat",
        md: include_str!("../../../../../docs/manual/lessons/mix-and-export.md"),
        steps: &[
            step("open-the-mixer", &["mixer-btn"], "mixer", |s, _, _| s.mixer),
            shown(
                "set-a-level",
                &["mixer", "arrangement"],
                "mixer",
                |s, a, _| s.gains != a.gains,
                Show::Level,
            ),
            shown(
                "mute-a-track",
                &["mixer", "arrangement"],
                "mute",
                |s, a, _| s.mutes != a.mutes,
                Show::OnTrack("Bass"),
            ),
            step("export", &["export"], "export", |s, _, _| s.exporting),
            shown(
                "choose-and-save",
                &["export-box"],
                "export",
                |s, _, _| !s.exporting,
                Show::No,
            ),
        ],
    },
];

pub fn lesson_of(id: &str) -> Option<&'static Lesson> {
    LESSONS.iter().find(|l| l.id == id)
}

// ---- The words ----

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub title: String,
    pub about: String,
    pub steps: Vec<StepWords>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepWords {
    pub id: String,
    pub title: String,
    pub text: String,
}

/// A lesson's Markdown as its title, about and steps (lessons.js parseLesson).
pub fn parse_lesson(md: &str) -> Words {
    let mut out = Words::default();
    for b in manual::parse_blocks(md) {
        match b {
            Block::Heading { level: 1, text, .. } => out.title = text,
            Block::Heading { text, id, .. } => out.steps.push(StepWords {
                id,
                title: text,
                text: String::new(),
            }),
            Block::Para(p) => match out.steps.last_mut() {
                Some(s) => {
                    if !s.text.is_empty() {
                        s.text.push_str("\n\n");
                    }
                    s.text.push_str(&p);
                }
                None => {
                    if !out.about.is_empty() {
                        out.about.push(' ');
                    }
                    out.about.push_str(&p);
                }
            },
            _ => {}
        }
    }
    out
}

pub fn words_of(l: &Lesson) -> Words {
    parse_lesson(l.md)
}

/// A step's text with its command's default keys (bold, as written) shown as the keys it is on
/// now, so a lesson stays right after the person changes a shortcut (lessons.js withKeys).
pub fn with_keys(text: &str, cmd: Option<&crate::commands::Command>) -> String {
    let Some(cmd) = cmd else {
        return text.to_string();
    };
    let defaults = crate::settings::keymap::default_keys(&cmd.id);
    let label = |k: &str| crate::commands::Chord::parse(k).map_or(k.to_string(), |c| c.label());
    manual::inline(text)
        .into_iter()
        .map(|r| match r {
            Run::Bold(b) => {
                let shown = if !defaults.contains(&b) {
                    b
                } else if cmd.keys.contains(&b) {
                    label(&b)
                } else if let Some(k) = cmd.keys.first() {
                    label(k)
                } else {
                    "its command in Ctrl+K".to_string()
                };
                format!("**{shown}**")
            }
            Run::Code(c) => format!("`{c}`"),
            Run::Link { text, href } => format!("[{text}]({href})"),
            Run::Text(s) => s,
        })
        .collect()
}

/// A lesson as Markdown again (for Help's search): its title, about and steps.
pub fn lesson_markdown(w: &Words) -> String {
    let mut parts = vec![format!("# {}", w.title), w.about.clone()];
    for s in &w.steps {
        parts.push(format!("## {}", s.title));
        parts.push(s.text.clone());
    }
    parts.retain(|p| !p.is_empty());
    parts.join("\n\n")
}

/// Every lesson as a page for Help's search: `(lesson-<id>, title, markdown)`.
pub fn pages() -> Vec<(String, String, String)> {
    LESSONS
        .iter()
        .map(|l| {
            let w = words_of(l);
            (
                format!("lesson-{}", l.id),
                w.title.clone(),
                lesson_markdown(&w),
            )
        })
        .collect()
}

/// The lessons finished, kept on this computer.
pub fn finished(prefs: &Prefs) -> Vec<String> {
    prefs.strings(KEY)
}

fn mark_finished(prefs: &mut Prefs, id: &str) {
    let mut s = finished(prefs);
    if !s.iter().any(|x| x == id) {
        s.push(id.to_string());
    }
    prefs.set(
        KEY,
        Some(Value::Arr(s.into_iter().map(Value::from).collect())),
    );
}

// ---- The places a step points at ----

fn spots_id() -> Id {
    Id::unique("ripple-lesson-spots")
}
fn on_id() -> Id {
    Id::unique("ripple-lesson-on")
}

#[derive(Clone, Debug, Default)]
struct Spots(Vec<(&'static str, Rect)>);

/// Names the place `rect` as `name` for the lesson's ring (only while a lesson runs).
pub fn spot(ui: &egui::Ui, name: &'static str, rect: Rect) {
    let ctx = ui.ctx();
    if !ctx.data(|d| d.get_temp::<bool>(on_id())).unwrap_or(false)
        || ctx.viewport_id() != egui::ViewportId::ROOT
    {
        return;
    }
    let rect = rect.intersect(ui.clip_rect());
    if rect.is_positive() {
        ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Spots>(spots_id())
                .0
                .push((name, rect))
        });
    }
}

// ---- A lesson under way ----

#[derive(Debug)]
pub struct Running {
    pub lesson: &'static str,
    pub words: Words,
    /// The step shown (`steps.len()`: done).
    pub step: usize,
    pub at: Snapshot,
    pub first: Snapshot,
    /// When the step was seen done (the tick shows a moment before the next step).
    pub ticked: Option<f64>,
    /// Where the ring is.
    pub ring: Option<Rect>,
}

impl Running {
    pub fn done(&self) -> bool {
        self.step >= lesson_of(self.lesson).map_or(0, |l| l.steps.len())
    }
}

#[derive(Debug, Default)]
pub struct Lessons {
    pub run: Option<Running>,
    /// A lesson waiting for its template (the unsaved question is up).
    pub waiting: Option<&'static str>,
}

/// How long the tick shows before the next step (s).
const TICK_S: f64 = 0.45;

impl Workspace {
    /// The song and the window as the lessons see them.
    pub fn lesson_snapshot(&mut self) -> Snapshot {
        let room = self.song.room().as_obj().cloned().unwrap_or_default();
        let mut clips = 0;
        let mut notes = 0;
        for i in self.song.items() {
            if ripple_song::cmd::clips::clip_of(i, &room).is_some() {
                clips += 1;
            }
        }
        for c in midi_clips(&room) {
            clips += 1;
            notes += c
                .get("notes")
                .and_then(Value::as_arr)
                .map_or(0, |a| a.len());
        }
        let mut drums = 0;
        let mut pads = 0;
        if let Some(ts) = room.get("tracks").and_then(Value::as_arr) {
            for tr in ts.iter().filter_map(Value::as_obj) {
                if tr.get("instrumentKind").and_then(Value::as_str) == Some("drums") {
                    drums += 1;
                    pads += tr
                        .get("drums")
                        .and_then(|d| d.get("pads"))
                        .and_then(Value::as_arr)
                        .map_or(0, |ps| {
                            ps.iter()
                                .filter(|p| p.get("media").is_some_and(|m| !m.is_null()))
                                .count()
                        });
                }
            }
        }
        let mut scenes: Vec<String> = self
            .session
            .play
            .lanes
            .values()
            .filter_map(|l| l.playing.as_ref().map(|p| p.scene.clone()))
            .collect();
        scenes.sort();
        scenes.dedup();
        let looping = crate::arrange::menus::LoopState::of_room(self.song.room()).on;
        let metronome = self.metronome();
        let rows = self.mirror.tracks();
        Snapshot {
            playing: self.bridge.transport().playing,
            recording: self.record.rec.is_some(),
            armed: self.view.arrange.armed.len(),
            metronome,
            looping,
            clips,
            notes,
            roll: self.roll.is_open(),
            session: self.session.open,
            scenes,
            mixer: self.mixer.open,
            gains: rows
                .iter()
                .map(|r| (r.gain * 1000.0).round() as i64)
                .collect(),
            mutes: rows.iter().map(|r| r.mute).collect(),
            solos: rows.iter().map(|r| r.solo).collect(),
            computer: self.record.computer,
            exporting: self.shell.export.open,
            drums,
            pads,
        }
    }

    /// Runs `lessons` or `lesson-<id>`; None for another's.
    pub(crate) fn lessons_run(&mut self, id: &str) -> Option<()> {
        if id == "lessons" {
            if !self.shell.help.open {
                self.shell.help.toggle(None);
            }
            self.shell.help.go(PAGE, "");
            return Some(());
        }
        let l = lesson_of(id.strip_prefix("lesson-")?)?;
        self.start_lesson(l.id);
        Some(())
    }

    /// Opens the lesson's template (asks first when the song has unsaved changes) and shows its
    /// first step.
    pub fn start_lesson(&mut self, id: &'static str) {
        let Some(l) = lesson_of(id) else {
            return;
        };
        self.shell.help.open = false;
        self.lessons.run = None;
        self.run(&format!("template-{}", l.template));
        if self.shell.files.asking.is_some() {
            self.lessons.waiting = Some(id);
        } else {
            self.begin_lesson(id);
        }
    }

    fn begin_lesson(&mut self, id: &'static str) {
        let Some(l) = lesson_of(id) else {
            return;
        };
        let first = self.lesson_snapshot();
        self.lessons.run = Some(Running {
            lesson: l.id,
            words: words_of(l),
            step: 0,
            at: first.clone(),
            first,
            ticked: None,
            ring: None,
        });
    }

    pub fn end_lesson(&mut self) {
        self.lessons.run = None;
        self.lessons.waiting = None;
    }

    fn next_step(&mut self) {
        let snap = self.lesson_snapshot();
        let Some(r) = self.lessons.run.as_mut() else {
            return;
        };
        r.step += 1;
        r.ticked = None;
        r.at = snap;
        if r.done() {
            let id = r.lesson;
            mark_finished(&mut self.prefs, id);
        }
    }

    /// Does the step for the person: its own action, or its command.
    pub fn show_me(&mut self) {
        let Some(r) = self.lessons.run.as_ref() else {
            return;
        };
        let Some(step) = lesson_of(r.lesson).and_then(|l| l.steps.get(r.step)) else {
            return;
        };
        match step.show {
            Show::No => {}
            Show::Cmd => {
                self.run(step.cmd);
            }
            Show::OnTrack(name) => {
                self.view.selected = self.lane_named(name);
                self.run(step.cmd);
            }
            Show::OnDrums => {
                self.view.selected = self.drum_lane();
                self.run(step.cmd);
            }
            Show::OpenDrumClip => {
                let lane = self.lane_named("Drums");
                let room = self.song.room().as_obj().cloned().unwrap_or_default();
                let midi: Vec<(usize, String)> = midi_clips(&room)
                    .filter_map(|c| {
                        let lane = c.get("lane").and_then(Value::as_f64)? as usize;
                        Some((lane, c.get("id").and_then(Value::as_str)?.to_string()))
                    })
                    .collect();
                let pick = midi.iter().find(|c| c.0 == lane).or(midi.first()).cloned();
                if let Some((lane, id)) = pick {
                    self.view.selected = lane;
                    self.view.arrange.sel.only(&id);
                    self.run("piano-roll");
                }
            }
            Show::LoadKit => {
                let lane = self.drum_lane();
                self.view.selected = lane;
                let cmds = self.kit_cmds(lane, "Drums");
                if let Err(e) = self.apply(crate::arrange::edit::batch("Load Ripple Kit", cmds)) {
                    self.status = e.to_string();
                }
            }
            Show::LaunchFirst | Show::LaunchOther => {
                if !self.session.open {
                    self.run("session");
                }
                let m = self.session.model(&mut self.mirror);
                let now = self.lesson_snapshot().scenes;
                let i = if step.show == Show::LaunchOther {
                    m.scenes
                        .iter()
                        .position(|s| !now.contains(&s.id))
                        .unwrap_or(0)
                } else {
                    0
                };
                self.session.sel.scene = i;
                self.session.sel.scene_col = true;
                self.run("launch-scene");
            }
            Show::Level => {
                let lane = self.lane_named("Chords");
                let gain = self.mirror.tracks().get(lane).map_or(1.0, |r| r.gain);
                let mut changes = Obj::new();
                changes.insert("gain", gain * 0.7);
                let mut c = Obj::new();
                c.insert("cmd", "setTrack");
                c.insert("lane", lane as f64);
                c.insert("changes", Value::Obj(changes));
                c.insert("label", "Volume");
                if let Err(e) = self.apply(Value::Obj(c)) {
                    self.status = e.to_string();
                }
            }
        }
    }

    /// The lane of the first track named `name` (else the first instrument track, else 0).
    fn lane_named(&mut self, name: &str) -> usize {
        let rows = self.mirror.tracks();
        rows.iter()
            .find(|r| r.name == name)
            .or_else(|| rows.iter().find(|r| r.instrument))
            .or(rows.first())
            .map_or(0, |r| r.lane)
    }

    /// The lane of the first Drum Rack track (else the selected track's).
    fn drum_lane(&self) -> usize {
        self.song
            .room()
            .get("tracks")
            .and_then(Value::as_arr)
            .and_then(|ts| {
                ts.iter().find_map(|t| {
                    (t.get("instrumentKind").and_then(Value::as_str) == Some("drums"))
                        .then(|| t.get("lane").and_then(Value::as_f64))
                        .flatten()
                })
            })
            .map_or(self.view.selected, |l| l as usize)
    }

    /// Watches for the step being done, draws the card and the ring.
    pub(crate) fn lessons_ui(&mut self, ctx: &egui::Context) {
        if self.shell.help.open && self.shell.help.page == PAGE {
            self.shell.help.finished = finished(&self.prefs);
        }
        if let Some(id) = self.lessons.waiting {
            if self.shell.files.asking.is_none() {
                self.lessons.waiting = None;
                if !self.dirty() {
                    self.begin_lesson(id);
                }
            }
        }
        let spots = ctx
            .data_mut(|d| d.remove_temp::<Spots>(spots_id()))
            .unwrap_or_default();
        let on = self.lessons.run.is_some();
        ctx.data_mut(|d| d.insert_temp(on_id(), on));
        if !on {
            return;
        }
        let now = ctx.input(|i| i.time);
        // The step done?
        let snap = self.lesson_snapshot();
        let mut advance = false;
        if let Some(r) = self.lessons.run.as_mut() {
            if !r.done() {
                let l = lesson_of(r.lesson).expect("lesson");
                match r.ticked {
                    Some(at) if now - at >= TICK_S => advance = true,
                    Some(_) => {}
                    None => {
                        if (l.steps[r.step].done)(&snap, &r.at, &r.first) {
                            r.ticked = Some(now);
                        }
                    }
                }
            }
        }
        if advance {
            self.next_step();
        }
        // The ring's place: the first of the step's places that shows.
        let r = self.lessons.run.as_ref().expect("running");
        let ring = if r.done() {
            None
        } else {
            let l = lesson_of(r.lesson).expect("lesson");
            l.steps[r.step].at.iter().find_map(|name| {
                spots
                    .0
                    .iter()
                    .find(|s| s.0 == *name)
                    .map(|s| s.1)
                    .or_else(|| self.tour_place(name))
            })
        };
        if let Some(r) = self.lessons.run.as_mut() {
            r.ring = ring;
        }
        let act = self.lesson_card(ctx, ring);
        match act {
            Some(CardAct::Close) => self.end_lesson(),
            Some(CardAct::Skip) => self.next_step(),
            Some(CardAct::ShowMe) => self.show_me(),
            Some(CardAct::Next(id)) => self.start_lesson(id),
            None => {}
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(150));
    }

    /// One of the tour's places (`heads`: the track heads at the arrangement's left).
    fn tour_place(&self, name: &str) -> Option<Rect> {
        let place = |n: &str| {
            self.shell
                .first
                .targets
                .iter()
                .find(|t| t.0 == n)
                .map(|t| t.1)
        };
        match name {
            "heads" => place("arrangement").map(|a| {
                Rect::from_min_size(a.min, egui::vec2(t::HEAD_W.min(a.width()), a.height()))
            }),
            "play" | "metronome" | "loop" | "record" | "session-btn" | "mixer-btn" | "export" => {
                None
            }
            "roll" | "session" | "mixer" | "export-box" => None,
            n => place(n),
        }
    }

    fn lesson_card(&mut self, ctx: &egui::Context, ring: Option<Rect>) -> Option<CardAct> {
        let r = self.lessons.run.as_ref()?;
        let l = lesson_of(r.lesson)?;
        let n = l.steps.len();
        let done = r.done();
        let screen = ctx.content_rect();
        let mut act = None;
        // The ring, pulsing.
        if let Some(ring) = ring {
            let pulse =
                ((ctx.input(|i| i.time) * std::f64::consts::TAU / 1.6).sin() * 0.5 + 0.5) as f32;
            let p = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                Id::unique("lesson-ring"),
            ));
            let rr = ring.expand(4.0).intersect(screen.shrink(2.0));
            p.rect_stroke(
                rr,
                9.0,
                Stroke::new(2.0 + pulse, t::ACCENT),
                egui::StrokeKind::Outside,
            );
        }
        let w = 300.0;
        let top = screen.top() + t::BAR_H + 10.0;
        let h = 190.0;
        let x0 = screen.right() - 12.0 - w;
        let covers = |y: f32| ring.is_some_and(|g| g.max.x > x0 && g.max.y > y && g.min.y < y + h);
        let mut y = top;
        if covers(y) {
            y = (screen.bottom() - h - 12.0).max(top);
        }
        if covers(y) {
            y = top;
        }
        let words = &r.words;
        let title = words.title.clone();
        let commands = &self.commands;
        let next = LESSONS
            .iter()
            .position(|x| x.id == l.id)
            .and_then(|i| LESSONS.get(i + 1));
        egui::Area::new(Id::unique("lesson-card"))
            .fixed_pos(egui::pos2(x0, y))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::LINE_HOVER))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(w - 28.0);
                        let region = ui.interact(
                            ui.max_rect(),
                            Id::unique("lesson-region"),
                            egui::Sense::hover(),
                        );
                        let label = format!("Lesson: {title}");
                        region.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, &label));
                        ui.horizontal(|ui| {
                            let count = if done {
                                format!("{title} \u{b7} done")
                            } else {
                                format!("{title} \u{b7} {} of {n}", r.step + 1)
                            };
                            let count = super::printable(ui.ctx(), &count);
                            ui.label(
                                egui::RichText::new(count)
                                    .font(t::small())
                                    .strong()
                                    .color(t::ACCENT),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let b = quiet(crate::widgets::button(
                                        ui,
                                        "End the lesson",
                                        "\u{d7}",
                                        true,
                                    ));
                                    if b.on_hover_text("End the lesson").clicked() {
                                        act = Some(CardAct::Close);
                                    }
                                },
                            );
                        });
                        let frac = if done { 1.0 } else { r.step as f32 / n as f32 };
                        ui.add(egui::ProgressBar::new(frac).desired_height(3.0));
                        if done {
                            ui.label(egui::RichText::new("Well done").strong().size(15.0));
                            ui.label(
                                "The song stays open: carry on with it, or save it with Ctrl+S.",
                            );
                        } else {
                            let sw = &words.steps[r.step];
                            ui.label(egui::RichText::new(&sw.title).strong().size(15.0));
                            let cmd = commands.get(l.steps[r.step].cmd);
                            let body = with_keys(&sw.text, cmd);
                            for p in body.split("\n\n").filter(|p| !p.is_empty()) {
                                paragraph(ui, p);
                            }
                        }
                        ui.horizontal(|ui| {
                            if done {
                                if quiet(crate::widgets::button(ui, "Close", "Close", true))
                                    .clicked()
                                {
                                    act = Some(CardAct::Close);
                                }
                                if let Some(nx) = next {
                                    let t = words_of(nx).title;
                                    if quiet(crate::widgets::button(
                                        ui,
                                        "Next lesson",
                                        "Next lesson",
                                        true,
                                    ))
                                    .on_hover_text(t)
                                    .clicked()
                                    {
                                        act = Some(CardAct::Next(nx.id));
                                    }
                                }
                            } else {
                                let ticked = r.ticked.is_some();
                                if ticked {
                                    let mark = super::printable(ui.ctx(), "\u{2713}");
                                    ui.label(egui::RichText::new(mark).color(t::ACCENT));
                                }
                                if quiet(crate::widgets::button(ui, "Skip", "Skip", !ticked))
                                    .clicked()
                                {
                                    act = Some(CardAct::Skip);
                                }
                                if l.steps[r.step].show != Show::No
                                    && quiet(crate::widgets::button(
                                        ui, "Show me", "Show me", !ticked,
                                    ))
                                    .clicked()
                                {
                                    act = Some(CardAct::ShowMe);
                                }
                            }
                        });
                    });
            });
        act
    }
}

/// The arrangement's MIDI clips (the room's `midi`).
fn midi_clips(room: &Obj) -> impl Iterator<Item = &Value> {
    room.get("midi")
        .and_then(Value::as_arr)
        .map(|a| a.iter())
        .into_iter()
        .flatten()
}

/// What the card asked.
enum CardAct {
    Close,
    Skip,
    ShowMe,
    Next(&'static str),
}

/// A card button never keeps the keyboard's focus: Space still plays the song.
fn quiet(r: egui::Response) -> egui::Response {
    if r.has_focus() {
        r.surrender_focus();
    }
    r
}

/// A paragraph with its bold keys and code (links stay text here).
fn paragraph(ui: &mut egui::Ui, p: &str) {
    let p = super::printable(ui.ctx(), p);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for r in manual::inline(&p) {
            match r {
                Run::Text(s) => {
                    ui.label(egui::RichText::new(s).color(t::MUTED));
                }
                Run::Bold(s) => {
                    ui.label(egui::RichText::new(s).strong().color(t::TEXT));
                }
                Run::Code(s) => {
                    ui.label(egui::RichText::new(s).monospace().color(t::TEXT));
                }
                Run::Link { text, .. } => {
                    ui.label(egui::RichText::new(text).color(t::MUTED));
                }
            }
        }
    });
}

/// The Lessons tab's list, in Help: the lesson to start, if one was picked.
pub fn list_ui(ui: &mut egui::Ui, finished: &[String]) -> Option<&'static str> {
    let mut picked = None;
    for l in &LESSONS {
        let w = words_of(l);
        let done = finished.iter().any(|f| f == l.id);
        egui::Frame::new()
            .fill(t::PANEL_2)
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 70.0).max(80.0));
                        let mark = if done { "\u{2713} " } else { "" };
                        ui.label(
                            egui::RichText::new(super::printable(
                                ui.ctx(),
                                &format!("{mark}{}", w.title),
                            ))
                            .strong(),
                        );
                        ui.label(
                            egui::RichText::new(format!("{} {} steps.", w.about, l.steps.len()))
                                .font(t::small())
                                .color(t::MUTED),
                        );
                    });
                    let text = if done { "Again" } else { "Start" };
                    let name = format!("{text}: {}", w.title);
                    if crate::widgets::button(ui, &name, text, true).clicked() {
                        picked = Some(l.id);
                    }
                });
            });
        ui.add_space(4.0);
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lesson_has_a_step_for_each_heading_in_its_words() {
        for l in &LESSONS {
            let w = words_of(l);
            assert!(!w.title.is_empty(), "{}", l.id);
            assert!(!w.about.is_empty(), "{}", l.id);
            let ids: Vec<&str> = w.steps.iter().map(|s| s.id.as_str()).collect();
            let mine: Vec<&str> = l.steps.iter().map(|s| s.id).collect();
            assert_eq!(ids, mine, "{}", l.id);
            assert!(w.steps.iter().all(|s| !s.text.is_empty()), "{}", l.id);
        }
    }

    #[test]
    fn every_command_a_lesson_runs_is_in_the_list() {
        let c = crate::commands::Commands::standard();
        for l in &LESSONS {
            assert!(c.get(&format!("template-{}", l.template)).is_some());
            for s in l.steps {
                assert!(c.get(s.cmd).is_some(), "{} {}", l.id, s.cmd);
            }
        }
        for id in USABLE {
            assert!(c.get(id).is_some(), "{id}");
        }
    }

    #[test]
    fn the_keys_in_the_words_follow_the_persons_own() {
        let mut c = crate::commands::Commands::standard();
        let text = "Press **Ctrl+L** to turn the loop off, or **Space**.";
        assert_eq!(with_keys(text, c.get("loop")), text);
        assert!(c.set_keys("loop", &["Ctrl+Shift+L".into()]));
        assert_eq!(
            with_keys(text, c.get("loop")),
            "Press **Ctrl+Shift+L** to turn the loop off, or **Space**."
        );
        assert!(c.set_keys("loop", &[]));
        assert_eq!(
            with_keys(text, c.get("loop")),
            "Press **its command in Ctrl+K** to turn the loop off, or **Space**."
        );
    }

    #[test]
    fn a_lesson_reads_as_markdown_again_for_the_search() {
        let w = parse_lesson("# T\n\nAbout it.\n\n## One\n\nDo **this**.\n\n## Two\n\nThen that.");
        assert_eq!(w.title, "T");
        assert_eq!(w.about, "About it.");
        assert_eq!(w.steps[1].id, "two");
        assert_eq!(
            lesson_markdown(&w),
            "# T\n\nAbout it.\n\n## One\n\nDo **this**.\n\n## Two\n\nThen that."
        );
        assert_eq!(pages().len(), 6);
        assert!(pages()[0].0.starts_with("lesson-"));
    }

    #[test]
    fn finished_lessons_are_kept() {
        let mut p = Prefs::memory();
        mark_finished(&mut p, "make-a-beat");
        mark_finished(&mut p, "make-a-beat");
        mark_finished(&mut p, "stop");
        assert_eq!(finished(&p), vec!["make-a-beat", "stop"]);
    }
}
