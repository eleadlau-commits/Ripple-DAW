//! What the mixer's strips show, read from the mirror through ripple-song's own rules (the
//! page's tracksOf, returnsOf and masterOf): each track's, group's and return's mixer and
//! routing fields as normTrackFields makes them (`ripple_song::tracks::track_field`), the
//! groups and what a folded group hides (`lite::Lanes`), the returns (`devices::song_returns`)
//! and the master. Read again only when the mirror's version moves.
//!
//! The route menus' choices (the page's trackStrip: Audio From, its tap, Audio To, MIDI From,
//! MIDI To) are made here too, filtered by ripple-song's `Lanes::fits` (lite.js routeReach), so
//! no menu offers a route that would loop. Each choice carries the `setTrack` changes it makes.

use egui::Color32;
use ripple_song::cmd::trackdelay::delay_of;
use ripple_song::js::truthy;
use ripple_song::lite::{saved_tracks, Lanes, TRACK_COLORS};
use ripple_song::tracks::{input_of, track_field};
use ripple_song::{Obj, Song, Value};

use crate::automation::{MASTER_LANE, RETURN_LANE};
use crate::tokens as t;

/// How many sends a strip has (the engine's returns, A to H).
pub const SENDS: usize = 8;
/// The send letters.
pub const LETTERS: [&str; SENDS] = ["A", "B", "C", "D", "E", "F", "G", "H"];
/// Each send's automation key.
pub const SEND_KEYS: [&str; SENDS] = [
    "sendA", "sendB", "sendC", "sendD", "sendE", "sendF", "sendG", "sendH",
];
/// The most return tracks (lite.js MAX_RETURNS).
pub const MAX_RETURNS: usize = 8;
/// The pairs of outputs past 1/2 a track can play to (lite.js EXT_PAIRS).
pub const EXT_PAIRS: u32 = 8;

/// What kind of strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Track,
    Group,
    /// Return `r` (0 = A).
    Return(usize),
    Master,
}

/// Where a track's audio comes from (lite.js inputOf's `from`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// The audio interface: a channel (0-based), or the pair from it.
    Interface(u16, bool),
    /// Another track.
    Lane(usize),
    /// A return's lane (`RETURN_LANE + r`).
    Return(usize),
    /// The master (Resampling).
    Master,
    /// Link Audio.
    Link,
}

/// One channel strip.
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub kind: Kind,
    /// A track's lane, `RETURN_LANE + r`, or `MASTER_LANE`.
    pub lane: usize,
    pub name: String,
    pub color: Color32,
    /// The colour of the group it plays into (drawn along its top), if any.
    pub group_color: Option<Color32>,
    /// Inside a folded group: not shown.
    pub hidden: bool,
    pub instrument: bool,
    pub frozen: bool,
    pub gain: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    pub sends: [f64; SENDS],
    pub sends_pre: [bool; SENDS],
    /// The group it plays into (None: the master).
    pub output: Option<usize>,
    /// An interface pair past 1/2 it plays to instead (0: none).
    pub ext_out: u32,
    pub from: From,
    /// Where on the source it listens: "pre", "post" or "mixer".
    pub tap: String,
    /// One of the source's instrument plug-in's other outputs.
    pub plugin_out: Option<u32>,
    pub midi_from: Option<usize>,
    pub midi_to: Option<usize>,
    /// The crossfader side: "A", "B" or none.
    pub xfade: Option<String>,
    pub monitor: String,
    /// Track Delay, ms.
    pub delay: f64,
    /// N7f: Device Slots: its chain's devices, a row each (mixslots.js slotEntries).
    pub slots: Vec<Slot>,
}

/// N7f: one of a strip's Device Slots (mixslots.js slotEntries).
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub on: bool,
    /// A plug-in's slot (-1: the instrument's place).
    pub plugin: Option<i32>,
    /// MIDI effects and the instrument stay where they are (they play first); the audio
    /// effects, racks and plug-ins move among themselves.
    pub fixed: bool,
}

/// The rows a chain shows, in its order (mixslots.js slotEntries).
pub fn slot_entries(devices: &[Value], plugins: &[Value]) -> Vec<Slot> {
    devices
        .iter()
        .filter_map(|d| {
            let id = d.get("id").and_then(Value::as_str)?.to_string();
            let kind = ripple_song::devices::kind_of(d).to_string();
            let plugin = (kind == "plugin")
                .then(|| d.get("slot").and_then(Value::as_f64).unwrap_or(0.0) as i32);
            let name = if plugin.is_some() {
                crate::devices::plugin::entry_title(plugins, d)
            } else {
                crate::automation::device_name(d)
            };
            let role = crate::devices::role(&kind);
            Some(Slot {
                id,
                fixed: matches!(role, "midi" | "midiRack" | "instrument" | "instrumentRack")
                    || kind == "drums"
                    || plugin == Some(-1),
                on: !matches!(d.get("on"), Some(Value::Bool(false))),
                kind,
                name,
                plugin,
            })
        })
        .collect()
}

/// Where a row dragged to before row `to` (0..=rows; rows: the end) lands as `placeDevice`
/// takes it, or None when it can't go there or doesn't move (mixslots.js slotMove).
pub fn slot_move(entries: &[Slot], id: &str, to: usize) -> Option<usize> {
    let from = entries.iter().position(|e| e.id == id)?;
    if entries[from].fixed {
        return None;
    }
    let first_free = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.fixed)
        .map(|(i, _)| i + 1)
        .max()
        .unwrap_or(0);
    let at = to.min(entries.len()).max(first_free);
    let index = if from < at { at - 1 } else { at };
    (index != from).then_some(index)
}

impl Strip {
    fn blank(kind: Kind, lane: usize) -> Strip {
        Strip {
            kind,
            lane,
            name: String::new(),
            color: t::ACCENT,
            group_color: None,
            hidden: false,
            instrument: false,
            frozen: false,
            gain: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            sends: [0.0; SENDS],
            sends_pre: [false; SENDS],
            output: None,
            ext_out: 0,
            from: From::Interface(0, false),
            tap: "mixer".into(),
            plugin_out: None,
            midi_from: None,
            midi_to: None,
            xfade: None,
            monitor: "auto".into(),
            delay: 0.0,
            slots: Vec::new(),
        }
    }

    /// The strip's name as its head shows it ("A Reverb" for a return).
    pub fn title(&self) -> String {
        match self.kind {
            Kind::Return(r) => format!("{} {}", LETTERS[r], self.name),
            _ => self.name.clone(),
        }
    }

    /// Its name for AccessKit ("Mixer strip 3 Bass", "Mixer strip A Reverb", "Mixer strip Master").
    pub fn label(&self) -> String {
        match self.kind {
            Kind::Track | Kind::Group => format!("Mixer strip {} {}", self.lane + 1, self.name),
            _ => format!("Mixer strip {}", self.title()),
        }
    }

    /// Whether it has sends to return `r` (a return sends only to later ones; the master none).
    pub fn sends_to(&self, r: usize) -> bool {
        match self.kind {
            Kind::Track | Kind::Group => true,
            Kind::Return(me) => r > me,
            Kind::Master => false,
        }
    }

    /// Whether Live's monitor switch is on it (a track that isn't a group).
    pub fn can_monitor(&self) -> bool {
        self.kind == Kind::Track
    }

    /// Whether it can be armed.
    pub fn can_arm(&self) -> bool {
        self.kind == Kind::Track
    }
}

/// Every strip of a song.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub tracks: Vec<Strip>,
    pub returns: Vec<Strip>,
    pub master: Option<Strip>,
    pub crossfader: f64,
    /// The returns are hidden (with the song: `setReturnsHidden`).
    pub returns_hidden: bool,
    /// The routes, for the menus.
    pub lanes: Lanes,
    /// Whether anything is soloed (the master's Unsolo lights).
    pub soloed: bool,
}

fn num(v: &Value, d: f64) -> f64 {
    v.as_f64().filter(|x| x.is_finite()).unwrap_or(d)
}

fn sends_of(v: &Value) -> [f64; SENDS] {
    let mut out = [0.0; SENDS];
    if let Some(a) = v.as_arr() {
        for (i, x) in a.iter().take(SENDS).enumerate() {
            out[i] = num(x, 0.0).clamp(0.0, 1.0);
        }
    }
    out
}

fn pre_of(v: &Value) -> [bool; SENDS] {
    let mut out = [false; SENDS];
    if let Some(a) = v.as_arr() {
        for (i, x) in a.iter().take(SENDS).enumerate() {
            out[i] = truthy(Some(x));
        }
    }
    out
}

fn xfade_of(v: &Value) -> Option<String> {
    match v.as_str() {
        Some(s) if s == "A" || s == "B" => Some(s.to_string()),
        _ => None,
    }
}

fn ext_of(v: &Value) -> u32 {
    match v.as_f64() {
        Some(x) if x.fract() == 0.0 && (1.0..=EXT_PAIRS as f64).contains(&x) => x as u32,
        _ => 0,
    }
}

/// A track's Audio From, its tap and plug-in output (lite.js inputOf).
fn from_of(input: Option<&Value>) -> (From, String, Option<u32>) {
    let i = input_of(input);
    let tap = i
        .get("tap")
        .and_then(Value::as_str)
        .unwrap_or("mixer")
        .to_string();
    let out = i.get("out").and_then(Value::as_f64).map(|o| o as u32);
    let from = match i.get("from") {
        Some(Value::Str(s)) if s == "master" => From::Master,
        Some(Value::Str(s)) if s == "link" => From::Link,
        Some(Value::Num(l)) if *l >= RETURN_LANE as f64 => From::Return(*l as usize),
        Some(Value::Num(l)) => From::Lane(*l as usize),
        _ => {
            let ch = i.get("channel").and_then(Value::as_f64).unwrap_or(0.0) as u16;
            From::Interface(ch, i.get("stereo") == Some(&Value::Bool(true)))
        }
    };
    (from, tap, out)
}

impl Model {
    /// The strips of `song`.
    pub fn of(song: &Song) -> Model {
        let room = song.room();
        let lanes = Lanes::of_song(song);
        let hidden = lanes.hidden();
        let saved = saved_tracks(room);
        let mut tracks = Vec::with_capacity(lanes.len());
        for lane in 0..lanes.len() {
            let s = saved.get(&lane).copied();
            let f = |k: &str| track_field(s, lane, k);
            let route = &lanes.t[lane];
            let mut x = Strip::blank(
                if route.group {
                    Kind::Group
                } else {
                    Kind::Track
                },
                lane,
            );
            x.name = match f("name") {
                Value::Str(n) => n,
                _ => format!("Track {}", lane + 1),
            };
            x.color = color_of(&f("color"), lane);
            x.hidden = hidden[lane];
            x.instrument = truthy(s.and_then(|t| t.get("instrument")));
            x.frozen = route.frozen || truthy(s.and_then(|t| t.get("frozen")));
            x.gain = num(&f("gain"), 1.0);
            x.pan = num(&f("pan"), 0.0);
            x.mute = f("mute") == Value::Bool(true);
            x.solo = f("solo") == Value::Bool(true);
            x.sends = sends_of(&f("sends"));
            x.sends_pre = pre_of(&f("sendsPre"));
            x.output = route.output;
            x.ext_out = ext_of(&f("extOut"));
            let (from, tap, out) = from_of(s.and_then(|t| t.get("input")));
            x.from = from;
            x.tap = tap;
            x.plugin_out = out;
            x.midi_from = route.midi_from;
            x.midi_to = route.midi_to;
            x.xfade = xfade_of(&f("xfade"));
            x.monitor = f("monitor").as_str().unwrap_or("auto").to_string();
            x.delay = delay_of(s.and_then(|t| t.get("trackDelay")));
            tracks.push(x);
        }
        for i in 0..tracks.len() {
            if let Some(g) = tracks[i].output {
                tracks[i].group_color = tracks.get(g).map(|g| g.color);
            }
        }
        let returns: Vec<Strip> = ripple_song::devices::song_returns(song)
            .unwrap_or_default()
            .iter()
            .enumerate()
            .take(MAX_RETURNS)
            .map(|(i, r)| {
                let fl = &r.fields;
                let g = |k: &str| fl.get(k).cloned().unwrap_or(Value::Null);
                let mut x = Strip::blank(Kind::Return(i), RETURN_LANE + i);
                x.name = g("name").as_str().unwrap_or("Return").to_string();
                x.color = g("color")
                    .as_str()
                    .and_then(t::parse_hex)
                    .unwrap_or(t::ACCENT);
                x.gain = num(&g("gain"), 1.0);
                x.pan = num(&g("pan"), 0.0);
                x.mute = truthy(fl.get("mute"));
                x.solo = truthy(fl.get("solo"));
                x.sends = sends_of(&g("sends"));
                x.sends_pre = pre_of(&g("sendsPre"));
                x.xfade = xfade_of(&g("xfade"));
                x.ext_out = ext_of(&g("extOut"));
                x.delay = delay_of(fl.get("trackDelay"));
                x
            })
            .collect();
        let m = room.get("master");
        let mut master = Strip::blank(Kind::Master, MASTER_LANE);
        master.name = "Master".into();
        master.color = t::ACCENT;
        master.gain = m.and_then(|m| m.get("gain")).map_or(1.0, |g| num(g, 1.0));
        let crossfader = m
            .and_then(|m| m.get("crossfader"))
            .map_or(0.0, |x| num(x, 0.0))
            .clamp(-1.0, 1.0);
        // N7f: the Device Slots, from the owners as ripple-song reads them (one read).
        let mut returns = returns;
        if let Ok(o) = ripple_song::devices::song_owners(song) {
            for (x, ow) in tracks.iter_mut().zip(o.tracks.iter()) {
                x.slots = slot_entries(&ow.devices, &ow.plugins);
            }
            for (x, ow) in returns.iter_mut().zip(o.returns.iter()) {
                x.slots = slot_entries(&ow.devices, &ow.plugins);
            }
            master.slots = slot_entries(&o.master.devices, &o.master.plugins);
        }
        let soloed = tracks.iter().any(|x| x.solo) || returns.iter().any(|x| x.solo);
        Model {
            tracks,
            returns_hidden: ripple_song::cmd::view::returns_hidden(room) && !returns.is_empty(),
            returns,
            master: Some(master),
            crossfader,
            lanes,
            soloed,
        }
    }

    /// The strip on `lane` (a track, a return's lane or the master's).
    pub fn strip(&self, lane: usize) -> Option<&Strip> {
        if lane == MASTER_LANE {
            self.master.as_ref()
        } else if lane >= RETURN_LANE {
            self.returns.get(lane - RETURN_LANE)
        } else {
            self.tracks.get(lane)
        }
    }

    /// Whether `lane` may take a route to or from track `x` (`into`: Audio To, MIDI To).
    fn fits(&self, lane: usize, into: bool, x: usize) -> bool {
        self.lanes.fits(lane as i64, into, Some(x as i64), None)
    }
}

fn color_of(v: &Value, lane: usize) -> Color32 {
    v.as_str()
        .and_then(t::parse_hex)
        .or_else(|| t::parse_hex(TRACK_COLORS[lane % TRACK_COLORS.len()]))
        .unwrap_or(t::ACCENT)
}

// ---- The route menus ----

/// One choice of a route menu: what it shows, whether it is the one set, and the changes it
/// makes (`setTrack`'s, or a return's `setReturn`'s) under its undo step's name.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub text: String,
    pub on: bool,
    pub label: &'static str,
    pub changes: Obj,
}

fn choice(text: impl Into<String>, on: bool, label: &'static str, changes: Obj) -> Choice {
    Choice {
        text: text.into(),
        on,
        label,
        changes,
    }
}

fn one(k: &str, v: Value) -> Obj {
    let mut o = Obj::new();
    o.insert(k, v);
    o
}

/// An interface input a track can record, by name ("Focusrite In 1", "In 1+2"): the
/// arrangement's list, read from the engine.
pub use crate::arrange::InputChoice as Input;

/// An input's name with nothing named ("In 1", "In 1+2").
pub fn input_name(ch: u16, stereo: bool) -> String {
    if stereo {
        format!("In {}+{}", ch + 1, ch + 2)
    } else {
        format!("In {}", ch + 1)
    }
}

/// An interface pair's name, as Live's Audio To shows it ("Ext. Out 3/4"; 0: the master).
pub fn ext_out_name(k: u32) -> String {
    if k == 0 {
        "Master".into()
    } else {
        format!("Ext. Out {}/{}", 2 * k + 1, 2 * k + 2)
    }
}

/// N7f: Cue Out as its chip shows it ("1/2", "3/4").
pub fn cue_text(k: u8) -> String {
    let k = k as u32;
    format!("{}/{}", 2 * k + 1, 2 * k + 2)
}

/// N7f: Cue Out's choices (mixer.js masterStrip `cues`): 1/2, then the interface's other pairs.
pub fn cue_choices(ext: u32, cue: u8) -> Vec<Choice> {
    (0..=ext.min(crate::mixer::view::CUE_MAX as u32))
        .map(|k| {
            choice(
                cue_text(k as u8),
                k == cue as u32,
                "Cue Out",
                one("cue", Value::Num(k as f64)),
            )
        })
        .collect()
}

/// The pairs past 1/2 an interface of `outputs` channels has (lite.js extPairsOf).
pub fn ext_pairs(outputs: u32) -> u32 {
    (outputs.max(2) / 2).saturating_sub(1).min(EXT_PAIRS)
}

/// The Audio From menu of an audio track (the page's audioFroms): the interface's inputs by
/// name, the tracks that fit, the returns, Resampling, and Link Audio (`link`: the desktop).
pub fn audio_from(m: &Model, s: &Strip, inputs: &[Input], link: bool) -> Vec<Choice> {
    let mut out = Vec::new();
    let input = |from: Value, extra: &[(&str, Value)]| {
        let mut o = Obj::new();
        o.insert("from", from);
        o.insert("out", Value::Null);
        for (k, v) in extra {
            o.insert(*k, v.clone());
        }
        one("input", Value::Obj(o))
    };
    let mut ins: Vec<Input> = if inputs.is_empty() {
        vec![
            Input {
                channel: 0,
                stereo: false,
                name: input_name(0, false),
            },
            Input {
                channel: 1,
                stereo: false,
                name: input_name(1, false),
            },
            Input {
                channel: 0,
                stereo: true,
                name: input_name(0, true),
            },
        ]
    } else {
        inputs.to_vec()
    };
    if let From::Interface(ch, st) = s.from {
        if !ins.iter().any(|i| i.channel == ch && i.stereo == st) {
            let name = if inputs.is_empty() {
                input_name(ch, st)
            } else {
                format!("{} (not on the interface)", input_name(ch, st))
            };
            ins.insert(
                0,
                Input {
                    channel: ch,
                    stereo: st,
                    name,
                },
            );
        }
    }
    for i in &ins {
        out.push(choice(
            &i.name,
            s.from == From::Interface(i.channel, i.stereo),
            "Audio From",
            input(
                Value::Null,
                &[
                    ("channel", Value::Num(i.channel as f64)),
                    ("stereo", Value::Bool(i.stereo)),
                ],
            ),
        ));
    }
    for x in &m.tracks {
        if x.lane != s.lane && m.fits(s.lane, false, x.lane) {
            out.push(choice(
                format!("{} {}", x.lane + 1, x.name),
                s.from == From::Lane(x.lane),
                "Audio From",
                input(Value::Num(x.lane as f64), &[]),
            ));
        }
    }
    for r in &m.returns {
        out.push(choice(
            r.title(),
            s.from == From::Return(r.lane),
            "Audio From",
            input(Value::Num(r.lane as f64), &[]),
        ));
    }
    out.push(choice(
        "Resampling",
        s.from == From::Master,
        "Audio From",
        input("master".into(), &[]),
    ));
    if link || s.from == From::Link {
        out.push(choice(
            "Link Audio",
            s.from == From::Link,
            "Audio From",
            input("link".into(), &[]),
        ));
    }
    out
}

/// Where on its source an audio track listens (lite.js TAPS), when the source is a track or
/// a return.
pub fn taps(s: &Strip) -> Vec<Choice> {
    if !matches!(s.from, From::Lane(_) | From::Return(_)) || s.instrument {
        return Vec::new();
    }
    [
        ("pre", "Pre FX"),
        ("post", "Post FX"),
        ("mixer", "Post Mixer"),
    ]
    .into_iter()
    .map(|(k, name)| {
        let mut o = Obj::new();
        o.insert("tap", k);
        o.insert("out", Value::Null);
        choice(
            name,
            s.plugin_out.is_none() && s.tap == k,
            "Audio From tap",
            one("input", Value::Obj(o)),
        )
    })
    .collect()
}

/// The Audio To menu (the page's outputs): the master, the groups it may play into, and the
/// interface's other pairs (`ext`: how many past 1/2). A return's: the master and the pairs.
pub fn audio_to(m: &Model, s: &Strip, ext: u32) -> Vec<Choice> {
    let mut out = Vec::new();
    let to = |output: Option<usize>, ext_out: u32| {
        let mut o = Obj::new();
        if !matches!(s.kind, Kind::Return(_)) {
            o.insert(
                "output",
                output.map_or(Value::Null, |g| Value::Num(g as f64)),
            );
        }
        o.insert("extOut", Value::Num(ext_out as f64));
        o
    };
    out.push(choice(
        "Master",
        s.output.is_none() && s.ext_out == 0,
        "Audio to",
        to(None, 0),
    ));
    if matches!(s.kind, Kind::Track | Kind::Group) {
        for g in m.tracks.iter().filter(|g| g.kind == Kind::Group) {
            if g.lane != s.lane && m.fits(s.lane, true, g.lane) {
                out.push(choice(
                    &g.name,
                    s.output == Some(g.lane),
                    "Audio to",
                    to(Some(g.lane), 0),
                ));
            }
        }
    }
    for k in 1..=ext.max(if s.ext_out > 0 { s.ext_out } else { 0 }) {
        out.push(choice(
            ext_out_name(k),
            s.output.is_none() && s.ext_out == k,
            "Audio to",
            to(None, k),
        ));
    }
    out
}

/// MIDI From of an instrument track: every input, or another instrument track's notes.
pub fn midi_from(m: &Model, s: &Strip) -> Vec<Choice> {
    let mut out = vec![choice(
        "All ins",
        s.midi_from.is_none(),
        "MIDI From",
        one("midiFrom", Value::Null),
    )];
    for x in &m.tracks {
        if x.instrument && x.lane != s.lane && m.fits(s.lane, false, x.lane) {
            out.push(choice(
                format!("{} {}", x.lane + 1, x.name),
                s.midi_from == Some(x.lane),
                "MIDI From",
                one("midiFrom", Value::Num(x.lane as f64)),
            ));
        }
    }
    out
}

/// MIDI To of an instrument track: its own instrument, or another instrument track's.
pub fn midi_to(m: &Model, s: &Strip) -> Vec<Choice> {
    let mut out = vec![choice(
        "Own instrument",
        s.midi_to.is_none(),
        "MIDI To",
        one("midiTo", Value::Null),
    )];
    for x in &m.tracks {
        if x.instrument && x.lane != s.lane && m.fits(s.lane, true, x.lane) {
            out.push(choice(
                format!("{} {}", x.lane + 1, x.name),
                s.midi_to == Some(x.lane),
                "MIDI To",
                one("midiTo", Value::Num(x.lane as f64)),
            ));
        }
    }
    out
}

/// What the In row shows.
pub fn input_text(m: &Model, s: &Strip, inputs: &[Input]) -> String {
    match s.kind {
        Kind::Group => return "Its tracks".into(),
        Kind::Return(_) => return "Sends".into(),
        Kind::Master => return "Mix".into(),
        Kind::Track => {}
    }
    if s.instrument {
        return match s.midi_from.and_then(|l| m.tracks.get(l)) {
            Some(x) => format!("{} {}", x.lane + 1, x.name),
            None => "All ins".into(),
        };
    }
    match s.from {
        From::Interface(ch, st) => inputs
            .iter()
            .find(|i| i.channel == ch && i.stereo == st)
            .map_or_else(|| input_name(ch, st), |i| i.name.clone()),
        From::Lane(l) => m.tracks.get(l).map_or_else(
            || format!("Track {}", l + 1),
            |x| format!("{} {}", l + 1, x.name),
        ),
        From::Return(l) => m
            .returns
            .get(l - RETURN_LANE)
            .map_or_else(|| "Return".into(), Strip::title),
        From::Master => "Resampling".into(),
        From::Link => "Link Audio".into(),
    }
}

/// What the Out row shows.
pub fn output_text(m: &Model, s: &Strip) -> String {
    if s.kind == Kind::Master {
        return "Out 1/2".into();
    }
    if s.ext_out > 0 && s.output.is_none() {
        return ext_out_name(s.ext_out);
    }
    match s.output.and_then(|g| m.tracks.get(g)) {
        Some(g) => g.name.clone(),
        None => "Master".into(),
    }
}

/// The tap's name.
pub fn tap_text(s: &Strip) -> &'static str {
    match s.tap.as_str() {
        "pre" => "Pre FX",
        "post" => "Post FX",
        _ => "Post Mixer",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn song() -> Song {
        ripple_bridge::registry::install();
        let mut s = Song::new_song("Mix", 1.0, 7);
        for c in [
            r#"{"cmd":"groupTracks","lanes":[2,3]}"#,
            r#"{"cmd":"setTrack","lane":1,"changes":{"gain":0.5,"pan":-0.5,"sends":[0.25],"sendsPre":[true],"xfade":"B","monitor":"in"}}"#,
            r#"{"cmd":"setTrackDelay","lane":1,"ms":12.5}"#,
            r#"{"cmd":"setTrack","lane":0,"changes":{"input":{"from":1,"tap":"pre"}}}"#,
        ] {
            s.apply(&parse(c).unwrap()).unwrap();
        }
        s
    }

    #[test]
    fn reads_every_strip_as_the_page_does() {
        let s = song();
        let m = Model::of(&s);
        assert_eq!(m.tracks.len(), 9, "the group takes a lane");
        let g = m.tracks.iter().find(|x| x.kind == Kind::Group).unwrap();
        let inside: Vec<_> = m
            .tracks
            .iter()
            .filter(|x| x.output == Some(g.lane))
            .collect();
        assert_eq!(inside.len(), 2);
        assert!(inside.iter().all(|x| x.group_color == Some(g.color)));
        let t1 = &m.tracks[1];
        assert_eq!((t1.gain, t1.pan), (0.5, -0.5));
        assert_eq!(t1.sends[0], 0.25);
        assert!(t1.sends_pre[0]);
        assert_eq!(t1.xfade.as_deref(), Some("B"));
        assert_eq!(t1.monitor, "in");
        assert_eq!(t1.delay, 12.5);
        assert_eq!(m.tracks[0].from, From::Lane(1));
        assert_eq!(m.tracks[0].tap, "pre");
        assert_eq!(m.returns.len(), 2, "a new song's two returns");
        assert_eq!(m.returns[0].title(), "A Reverb");
        assert!(!m.returns[1].sends_to(0) && m.returns[0].sends_to(1));
        assert_eq!(m.master.as_ref().unwrap().label(), "Mixer strip Master");
        assert!(!m.soloed);
    }

    #[test]
    fn route_menus_offer_no_loops() {
        let s = song();
        let m = Model::of(&s);
        // Track 0 listens to track 1: track 1 can't listen to track 0.
        let from1 = audio_from(&m, &m.tracks[1], &[], false);
        assert!(!from1.iter().any(|c| c.text.starts_with("1 ")));
        assert!(from1.iter().any(|c| c.text == "In 1+2"));
        assert!(from1.iter().any(|c| c.text == "A Reverb"));
        assert!(from1.iter().any(|c| c.text == "Resampling"));
        assert!(!from1.iter().any(|c| c.text == "Link Audio"));
        assert!(audio_from(&m, &m.tracks[1], &[], true)
            .iter()
            .any(|c| c.text == "Link Audio"));
        // The group can't play into a track inside it, nor into itself.
        let g = m.tracks.iter().find(|x| x.kind == Kind::Group).unwrap();
        let to = audio_to(&m, g, 0);
        assert_eq!(to.len(), 1, "only the master: {to:?}");
        let to = audio_to(&m, &m.tracks[0], 2);
        assert!(to.iter().any(|c| c.text == g.name));
        assert!(to.iter().any(|c| c.text == "Ext. Out 5/6"));
        assert!(to[0].on);
        let taps = taps(&m.tracks[0]);
        assert_eq!(taps.len(), 3);
        assert!(taps[0].on && taps[0].text == "Pre FX");
        assert!(super::taps(&m.tracks[1]).is_empty());
        assert_eq!(input_text(&m, &m.tracks[0], &[]), "2 Track 2");
        assert_eq!(output_text(&m, &m.tracks[0]), "Master");
    }

    #[test]
    fn names_and_pairs() {
        assert_eq!(ext_out_name(1), "Ext. Out 3/4");
        assert_eq!(ext_pairs(2), 0);
        assert_eq!(ext_pairs(8), 3);
        assert_eq!(ext_pairs(64), EXT_PAIRS);
        assert_eq!(input_name(2, true), "In 3+4");
    }
}
