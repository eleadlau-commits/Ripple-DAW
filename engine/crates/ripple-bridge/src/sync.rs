//! The song brought to the engine: song.js `sync` (syncNow, syncClips, syncRest, sendTiming,
//! relaneNow) and engine.js's memory of what it sent (track, fx, instrument, returns, relane),
//! ported so every UI on ripple-song plays the song the same way. It reads the song only through
//! ripple-song (its readers are the page's readers) and tells the engine only what changed
//! since it last told it, through a [`Sink`] (the bridge).
//!
//! What it plays (docs/bridge.md "What the sync covers"): tracks' mixers, routing and
//! sidechains; device chains on tracks, returns and the master (racks, macros, modulators,
//! MIDI effects) and every instrument; mixer and device automation; audio clips
//! (warped too: every warp mode warped by the engine as it plays, with their clip envelopes
//! and grooves) and MIDI clips (with grooves); the tempo, loop and punch; VST3 plug-ins
//! (desktop: on tracks and as rack chains' instruments, with their parameters' envelopes);
//! frozen tracks; clip envelopes, linked and unlinked, MIDI clips' too (in place of their
//! track's automation while they play); per-note expression (MPE); Pd patches (desktop); the
//! Session view's slot tables. What it doesn't yet (ARA, the CV and External devices, slots'
//! envelopes...) is reported in [`SongSync::skipped`].

use crate::clipenv::{self as env, EnvClip, Point};
use crate::devices::{self as dev, DevCtx, DeviceSlots, Probes};
use crate::instruments::{self as inst, InstMemory, Target};
use crate::media::{self, Audio};
use crate::msg::{EngineMsg, Synth};
use crate::plugauto::plug_of;
use crate::{SampleId, RATE};
use ripple_song::cmd::clips::clip_of;
use ripple_song::js::{clamp, finite, round, to_number, truthy};
use ripple_song::json::{Obj, Value};
use ripple_song::lite::{self, track_count, Lanes, FROM_OTHER};
use ripple_song::song::{List, Op, Root};
use ripple_song::tempo::TempoMap;
use ripple_song::tracks::field_of;
use ripple_song::Song;
use std::collections::{HashMap, HashSet};

/// A return's lane (ripple_engine::RETURN_LANE).
pub const RETURN_LANE: usize = 0x1000;
/// The master as an owner (ripple_engine::MASTER_TRACK).
pub const MASTER_TRACK: usize = 0xffff;
/// The most returns (ripple_engine::RETURNS).
pub const RETURNS: usize = 8;

/// Where the sync's messages go: the bridge.
pub trait Sink {
    /// One message to the engine, in order.
    fn send(&mut self, m: EngineMsg);
    /// Audio for clips (48 kHz stereo); the id clip messages name.
    fn add_sample(&mut self, audio: Audio) -> SampleId;
    /// Renumbers the engine's tracks at once (lane i becomes `to[i]`); false where it can't
    /// (the sync then sends the renumbered tracks again).
    fn relane(&mut self, to: &[u32]) -> bool;
    /// Whether the engine is the desktop's (plug-ins, Ext. Out).
    fn native(&self) -> bool;
    /// One message to the engine, and its answer where the engine gives one at once (the
    /// desktop's: a plug-in loaded says whether it joined an ARA document). None: no answer
    /// here (an export's recorder, the browser's engine).
    fn ask(&mut self, m: EngineMsg) -> Option<serde_json::Value> {
        self.send(m);
        None
    }
}

/// What changed in the song since the last sync: the ops `Song::take_log` gave (undo and redo
/// included), and the renumberings the commands answered (`{ value, relanes }`), in order.
#[derive(Clone, Debug, Default)]
pub struct SongChange {
    pub ops: Vec<Op>,
    pub relanes: Vec<Value>,
    /// What made it, where the caller knows: an undo or a redo moves the tracks a step
    /// renumbered back or again. None: worked out from the song's history.
    pub step: Option<StepKind>,
}

/// What a change was, for the renumberings undo and redo make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// A command (a new step, or one joined to the last).
    Made,
    Undo,
    Redo,
}

impl SongChange {
    /// A change of ops alone (no command renumbered tracks).
    pub fn ops(ops: Vec<Op>) -> Self {
        SongChange {
            ops,
            relanes: Vec::new(),
            step: None,
        }
    }
    /// Gathers a command's answer's renumberings (`{ value, relanes }`; any other answer adds
    /// none).
    pub fn note_answer(&mut self, answer: &Value) {
        if let Some(Value::Arr(l)) = answer.get("relanes") {
            self.relanes.extend(l.iter().cloned());
        }
    }
}

/// A track's state as engine.js `track` remembers sending it.
#[derive(Clone, Debug, PartialEq)]
struct TrackSent {
    gain: f32,
    pan: f32,
    mute: bool,
    solo: bool,
    on: bool,
    delay: i32,
    /// Heard only through its sends (lite.js sendsOnly).
    only: bool,
}

/// An audio clip as the engine holds it (song.js `placed`).
#[derive(Clone, Debug, PartialEq)]
struct Placed {
    lane: usize,
    /// Everything but its lane and place: the same key moves it, another sends it again (a
    /// warped clip's: without its offset and length, which its warp has).
    key: ClipKey,
    at: u64,
    /// A warped clip's warp as the engine has it (song.js placed's `warp`).
    warp: Option<crate::msg::ClipWarp>,
}

#[derive(Clone, Debug, PartialEq)]
struct ClipKey {
    sample: SampleId,
    offset: u64,
    len: u64,
    gain: f32,
    fade_in: u64,
    fade_out: u64,
    power_in: bool,
    power_out: bool,
    gain_env: Vec<(u64, f32)>,
    pan_env: Vec<(u64, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
struct MidiPlaced {
    lane: usize,
    key: (u64, Vec<[f64; 4]>, Vec<[f64; 4]>),
    at: u64,
}

/// A route as sent (`Route` message fields and the output).
#[derive(Clone, Debug, PartialEq)]
struct RouteKey {
    output: i64,
    from: i64,
    tap: u32,
    midi_from: i64,
    midi_to: i64,
    side: u32,
    /// Its sidechains' sources and where each listens (core/lite.js routeOf keys, keyTaps).
    keys: Vec<Vec<i64>>,
    key_taps: Vec<u32>,
}

impl RouteKey {
    fn none() -> RouteKey {
        RouteKey {
            output: -1,
            from: -1,
            tap: 2,
            midi_from: -1,
            midi_to: -1,
            side: 0,
            keys: vec![vec![-1; dev::KEY_SOURCES]; dev::SIDECHAINS],
            key_taps: vec![2; dev::SIDECHAINS],
        }
    }
}

/// One track as the engine plays it (song.js engineTracks' fields the sync reads).
#[derive(Clone, Debug, PartialEq)]
struct TrackView {
    lane: usize,
    gain: f32,
    pan: f32,
    mute: bool,
    solo: bool,
    active: bool,
    delay: i32,
    sends: Vec<f32>,
    sends_pre: Vec<bool>,
    /// A frozen group's track heard only through its sends (lite.js sendsOnly).
    sends_only: bool,
    route: RouteKey,
    monitor: String,
    ext_out: u8,
    /// What plays its notes, lane by lane (instrumentTargets).
    targets: Vec<Target>,
    /// Its devices as tracksOf gives them, and what their numbers need.
    devices: Vec<Value>,
    ctx: DevCtx,
    /// Mixer automation: (param, points in frames).
    automation: Vec<(usize, Vec<[f64; 3]>)>,
    /// Its devices' parameters' automation: (key `dev:<id>:<field>`, points in frames).
    dev_automation: Vec<(String, Vec<[f64; 3]>)>,
    plugins: Vec<PluginRef>,
    /// Its plug-ins' parameters' automation: (key `plug:<slot>:<id>`, points in frames).
    plug_automation: Vec<(String, Vec<[f64; 3]>)>,
    /// Its Instrument or Drum Rack's chains' VST3 instruments: (the chain's lane, the plug-in;
    /// lite.js chainPlugins).
    chain_plugins: Vec<(usize, PluginRef)>,
    /// A group track (its slots are scene launchers, not clips).
    group: bool,
    /// An instrument track (MIDI slots fit it, audio ones don't).
    instrument_track: bool,
}

/// A VST3 plug-in in a track's slot as the song keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginRef {
    pub slot: i32,
    pub path: String,
    pub cid: Option<String>,
    pub state: Option<Vec<u8>>,
    pub in_app: bool,
}

/// A return as engine.js `returns` compares it.
#[derive(Clone, Debug, PartialEq)]
struct ReturnView {
    lane: usize,
    gain: f32,
    pan: f32,
    mute: bool,
    solo: bool,
    delay: i32,
    sends: Vec<f32>,
    sends_pre: Vec<bool>,
    side: u32,
    ext_out: u8,
    automation: Vec<(usize, Vec<[f64; 3]>)>,
}

/// The tempo as the engine takes it (song.js timingMessage), and what decides its beats.
#[derive(Clone, Debug, PartialEq)]
struct Timing {
    bpm: f64,
    beats: u32,
    unit: u32,
    offset: u64,
    points: Vec<[f64; 3]>,
    meters: Vec<[f64; 3]>,
}

/// What the sync knows of the engine: everything it sent, so the next sync sends only what
/// changed. One per engine.
#[derive(Default)]
pub struct SongSync {
    numbers: HashMap<String, u32>,
    next_number: u32,
    media: HashMap<String, Result<SampleId, String>>,
    placed: HashMap<String, Placed>,
    midi_placed: HashMap<String, MidiPlaced>,
    track_sent: HashMap<usize, TrackSent>,
    sends_sent: HashMap<usize, (Vec<f32>, Vec<bool>)>,
    route_placed: HashMap<usize, RouteKey>,
    monitor_placed: HashMap<usize, String>,
    ext_placed: HashMap<usize, u8>,
    /// The instruments' messages as sent (engine.js instrument, sampled, wavetables...).
    inst: InstMemory,
    /// Each owner's device slots and its devices message as sent (engine.js devicesKey).
    slots: HashMap<usize, DeviceSlots>,
    /// Per lane: the devices message as sent, and as a fresh engine's slots would number it
    /// (what [`SongSync::memory`] compares: slots are kept per device, so they depend on history).
    devices_sent: HashMap<usize, (String, String)>,
    /// Session view: each lane's table in the engine, row by row (the slot's id and what it
    /// was sent as; session.js putSlot's `table`).
    slot_table: HashMap<usize, Vec<Option<(String, String)>>>,
    /// The follow actions' dice seeded (once, as session.js does before its first slot).
    seeded: bool,
    /// The media a full sync asked for (what it didn't is let go of at its end).
    used_media: HashSet<String>,
    /// Media a client decoded and handed over (kept: the bridge can't decode it again).
    client_media: HashSet<String>,
    /// The hits found in each recording (frames; song.js transients), for warped clips: found
    /// once per recording, when a warped clip first needs them.
    hits: HashMap<String, std::sync::Arc<Vec<u32>>>,
    /// The song's undo steps' renumberings, so an undo or redo moves the tracks back.
    history: RelaneHistory,
    /// Per lane: the devices (and what their numbers need) the last devices message was made
    /// from, so a parameter moved live can be sent as the chain with it moved.
    devices_in: HashMap<usize, (Vec<Value>, DevCtx)>,
    probes: Probes,
    /// The master's fixed chain as sent (engine.js masterKey).
    master_fx: Option<String>,
    auto_placed: HashMap<(usize, usize), Vec<[f64; 3]>>,
    /// Plug-in parameters' envelopes as sent, (lane, `plug:<slot>:<id>`) (song.js
    /// plugAutoPlaced).
    plug_auto_placed: HashMap<(usize, String), Vec<[f64; 3]>>,
    /// Each lane's MIDI clips with envelopes, as the sync that is running read them
    /// (playedAutomation's clips; keys as saved).
    env_clips: HashMap<usize, Vec<EnvClip>>,
    /// The patches sent (by number: native.js pdSent).
    pd_sent: HashSet<u64>,
    /// Each owner's Hybrid Reverbs' own impulse responses as sent, device slot to sample
    /// (engine.js deviceIrs' `irs`).
    irs_sent: HashMap<usize, HashMap<usize, SampleId>>,
    plugins_placed: HashMap<(usize, i32), String>,
    /// ARA (desktop): the factory of each loaded plug-in that joined an ARA document, by
    /// (lane, slot) (song.js pluginAra); the `ara` message as last sent (araKey); the song's
    /// archives waiting to go before its plug-ins load (factory, archive ID, base64; loadAra);
    /// a sync running again because the ARA lanes changed.
    plugin_ara: HashMap<(usize, i32), String>,
    ara_key: Option<String>,
    ara_pending: Vec<(String, String, String)>,
    ara_again: bool,
    /// The plug-ins marked stable that run in the app (sandbox mode "stable"), by class id or
    /// path; None: only a plug-in's own "In app" does.
    pub stable_in_app: Option<HashSet<String>>,
    return_sent: Vec<ReturnView>,
    lanes_synced: usize,
    master_gain: Option<f32>,
    crossfader: Option<f32>,
    /// Mixer envelopes overridden by hand, (lane, engine param): not played until re-enabled
    /// (Live's override; the page's autorec.js silence).
    overridden: HashSet<(usize, usize)>,
    /// Plug-in and device parameters' envelopes overridden by hand or being written over,
    /// (lane, `plug:<slot>:<id>` or `dev:<id>:<field>`): taken off until re-enabled (song.js
    /// autoMuted).
    plug_overridden: HashSet<(usize, String)>,
    timing: Option<Timing>,
    timing_room: Option<Value>,
    loop_sent: Option<(u64, u64)>,
    punch_sent: Option<(i64, i64)>,
    /// A preview changed the engine's loop or tempo: both go again at the next sync.
    resend_transport: bool,
    /// What the song has that the sync doesn't play yet, as of the last sync (one line each).
    pub skipped: Vec<String>,
    /// A freeze's render (song.js `freezing`): this track at unity (no fader, pan, mute, solo,
    /// crossfader side, Track Delay or fader and pan envelopes), nothing soloed, and, a group,
    /// its tracks playing for it.
    pub freezing: Option<usize>,
}

// ---- Small readers (core/lite.js's) ----

fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
fn frames(seconds: f64) -> u64 {
    round(seconds.max(0.0) * RATE) as u64
}
fn f32s(v: &Value) -> Vec<f32> {
    v.as_arr()
        .map(|a| a.iter().map(|x| to_number(Some(x)) as f32).collect())
        .unwrap_or_default()
}
fn bools(v: &Value) -> Vec<bool> {
    v.as_arr()
        .map(|a| a.iter().map(|x| truthy(Some(x))).collect())
        .unwrap_or_default()
}

/// core/lite.js synthOf.
pub fn synth_of(x: Option<&Value>) -> Synth {
    let g = |k: &str| x.and_then(|x| x.get(k));
    let wave = |k: &str| match g(k).and_then(Value::as_str) {
        Some(w) if ["sine", "triangle", "saw", "square"].contains(&w) => w.to_string(),
        _ => "saw".to_string(),
    };
    let adsr = |k: &str, d: [f64; 4]| {
        let a = g(k);
        let f = |n: &str| a.and_then(|a| a.get(n));
        [
            clamp(num(f("attack"), d[0]), 0.1, 10000.0),
            clamp(num(f("decay"), d[1]), 1.0, 20000.0),
            clamp(num(f("sustain"), d[2]), 0.0, 1.0),
            clamp(num(f("release"), d[3]), 1.0, 20000.0),
        ]
    };
    Synth {
        osc1: wave("osc1"),
        osc2: wave("osc2"),
        semis: clamp(round(num(g("semis"), 0.0)), -24.0, 24.0),
        cents: clamp(num(g("cents"), 7.0), -100.0, 100.0),
        mix: clamp(num(g("mix"), 0.5), 0.0, 1.0),
        sub: clamp(num(g("sub"), 0.0), 0.0, 1.0),
        cutoff: clamp(num(g("cutoff"), 2400.0), 20.0, 20000.0),
        resonance: clamp(num(g("resonance"), 0.2), 0.0, 0.98),
        filter_env: clamp(num(g("filterEnv"), 2.0), -8.0, 8.0),
        velocity_filter: clamp(num(g("velocityFilter"), 1.0), 0.0, 4.0),
        amp: adsr("amp", [3.0, 300.0, 0.7, 250.0]),
        filter: adsr("filter", [2.0, 400.0, 0.2, 300.0]),
        gain: clamp(num(g("gain"), -12.0), -48.0, 12.0),
    }
}

/// The mixer's automation keys and their engine params (core/lite.js AUTOMATABLE without the
/// devices': gain 0, pan 1, sends A and B 2 and 3, C to H from MORE_SENDS_AT).
const MIXER_PARAMS: [(&str, usize); 10] = [
    ("gain", 0),
    ("pan", 1),
    ("sendA", 2),
    ("sendB", 3),
    ("sendC", 128),
    ("sendD", 129),
    ("sendE", 130),
    ("sendF", 131),
    ("sendG", 132),
    ("sendH", 133),
];

impl SongSync {
    /// A mixer envelope (`gain`, `pan`, `sendA`..`sendH`), a device parameter's
    /// (`dev:<id>:<field>`) or a plug-in parameter's (`plug:<slot>:<id>`) of a track, return
    /// or the master overridden by hand (`on`) or played again: whether that changed anything
    /// (the next [`SongSync::sync_all`] sends it). The page's autoMuted takes any key off.
    pub fn set_overridden(&mut self, lane: usize, key: &str, on: bool) -> bool {
        if plug_of(key).is_some() || dev::dev_of_key(key).is_some() {
            let k = (lane, key.to_string());
            return if on {
                self.plug_overridden.insert(k)
            } else {
                self.plug_overridden.remove(&k)
            };
        }
        let Some((_, param)) = MIXER_PARAMS.iter().find(|(k, _)| *k == key) else {
            return false;
        };
        if on {
            self.overridden.insert((lane, *param))
        } else {
            self.overridden.remove(&(lane, *param))
        }
    }

    /// Every overridden envelope played again (Re-enable Automation): whether any was.
    pub fn clear_overridden(&mut self) -> bool {
        let any = !self.overridden.is_empty() || !self.plug_overridden.is_empty();
        self.overridden.clear();
        self.plug_overridden.clear();
        any
    }
}

/// An owner's mixer automation as the engine takes it: (param, [frame, value, curve]).
fn mixer_automation(saved: Option<&Value>, master: bool) -> Vec<(usize, Vec<[f64; 3]>)> {
    let auto = ripple_song::automation::automation_of(saved);
    MIXER_PARAMS
        .iter()
        .filter(|(k, _)| !master || *k == "gain")
        .filter_map(|(k, param)| {
            let pts = auto.get(k)?.as_arr()?;
            let out: Vec<[f64; 3]> = pts
                .iter()
                .filter_map(|p| {
                    let a = p.as_arr()?;
                    Some([
                        round(to_number(a.first()) * RATE),
                        to_number(a.get(1)),
                        a.get(2).map(|c| to_number(Some(c))).unwrap_or(0.0),
                    ])
                })
                .collect();
            (!out.is_empty()).then_some((*param, out))
        })
        .collect()
}

/// core/lite.js trackDelayFrames.
fn delay_frames(saved: Option<&Value>) -> i32 {
    match saved.and_then(|s| s.get("trackDelay")) {
        Some(Value::Num(v)) if v.is_finite() && *v != 0.0 => {
            round(clamp(*v, -1000.0, 1000.0) * 48.0) as i32
        }
        _ => 0,
    }
}

fn side_of(v: &Value) -> u32 {
    match v.as_str() {
        Some("A") => 1,
        Some("B") => 2,
        _ => 0,
    }
}

/// The song's tempo as the engine takes it (song.js timingMessage, tempoMapMessage).
fn timing_of(room: &Value) -> Timing {
    let t = ripple_song::time::tempo_of(room.get("tempo"));
    let n = |k: &str, d: f64| num(t.get(k), d);
    let bpm = n("bpm", 120.0);
    let beats = n("beats", 4.0) as u32;
    let unit = n("unit", 4.0) as u32;
    let offset = frames(n("startOffset", 0.0));
    let pts = t
        .get("points")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let sigs = t
        .get("sigs")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    if pts.is_empty() && sigs.is_empty() {
        return Timing {
            bpm,
            beats,
            unit,
            offset,
            points: Vec::new(),
            meters: Vec::new(),
        };
    }
    let ramp = |v: Option<&Value>| if truthy(v) { 1.0 } else { 0.0 };
    let mut points = vec![[0.0, bpm, ramp(t.get("ramp"))]];
    points.extend(pts.iter().map(|p| {
        [
            num(p.get("b"), 0.0),
            num(p.get("bpm"), 120.0),
            ramp(p.get("ramp")),
        ]
    }));
    let mut meters = vec![[0.0, beats as f64, unit as f64]];
    meters.extend(sigs.iter().map(|m| {
        [
            num(m.get("bar"), 2.0) - 1.0,
            num(m.get("beats"), 4.0),
            num(m.get("unit"), 4.0),
        ]
    }));
    Timing {
        bpm,
        beats,
        unit,
        offset,
        points,
        meters,
    }
}

/// What decides where the beats fall (core/lite.js tempoKey): a change of it keeps the beat.
fn beats_key(t: &Timing) -> (u64, Vec<[u64; 3]>) {
    let bits = |p: &[f64; 3]| [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
    (t.bpm.to_bits(), t.points.iter().map(bits).collect())
}

/// core/lite.js laneInfo's kind and number for a controller lane key.
fn lane_info(key: &str) -> Option<(f64, f64)> {
    match key {
        "bend" => Some((1.0, 0.0)),
        "press" => Some((2.0, 0.0)),
        _ => {
            let n: f64 = key.strip_prefix("cc")?.parse().ok()?;
            (n <= 127.0).then_some((0.0, n))
        }
    }
}

/// core/lite.js laneValueAt.
fn lane_value_at(points: &[(f64, f64)], t: f64) -> f64 {
    if t < points[0].0 {
        return points[0].1;
    }
    let mut i = 0;
    while i + 1 < points.len() && points[i + 1].0 <= t {
        i += 1;
    }
    let (ta, va) = points[i];
    match points.get(i + 1) {
        None => va,
        Some(&(tb, vb)) => va + ((vb - va) * (t - ta)) / (tb - ta),
    }
}

/// core/lite.js controlSteps: a clip's controller lanes as steps [seconds from the clip's
/// start, kind, number, value] in time order (`offset`, `len` in beats; `beat` seconds a beat).
fn control_steps(cc: Option<&Value>, offset: f64, len: f64, beat: f64) -> Vec<[f64; 4]> {
    let mut out: Vec<[f64; 4]> = Vec::new();
    let Some(Value::Obj(cc)) = cc else {
        return out;
    };
    for (key, list) in cc.iter() {
        let Some((kind, number)) = lane_info(key) else {
            continue;
        };
        let points: Vec<(f64, f64)> = list
            .as_arr()
            .map(|a| {
                a.iter()
                    .filter_map(|p| {
                        Some((
                            to_number(p.as_arr()?.first()),
                            to_number(p.as_arr()?.get(1)),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if points.is_empty() {
            continue;
        }
        let norm = |v: f64| {
            if kind == 1.0 {
                clamp(v / 8192.0, -1.0, 1.0)
            } else {
                clamp(v / 127.0, 0.0, 1.0)
            }
        };
        let res = if kind == 1.0 { 32.0 } else { 1.0 };
        let mut push = |t: f64, v: f64| {
            if t >= 0.0 && t < len {
                out.push([t * beat, kind, number, norm(v)]);
            }
        };
        if points[0].0 < offset {
            push(0.0, lane_value_at(&points, offset));
        }
        for i in 0..points.len() {
            let (t, v) = points[i];
            if t - offset >= len {
                break;
            }
            push(t - offset, v);
            let Some(&(nt0, nv)) = points.get(i + 1) else {
                continue;
            };
            if nv == v || nt0 <= t {
                continue;
            }
            if nt0 - offset <= 0.0 {
                continue;
            }
            let span = (nt0 - t) * beat;
            let n = ((nv - v).abs() / res)
                .floor()
                .clamp(1.0, 256.0)
                .min((span / 0.005).round().max(1.0)) as usize;
            for k in 1..n {
                let tt = t + ((nt0 - t) * k as f64) / n as f64;
                if tt - offset < 0.0 {
                    continue;
                }
                push(tt - offset, round(v + ((nv - v) * k as f64) / n as f64));
            }
        }
    }
    out.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// core/lite.js notePitchCode.
fn pitch_code(n: &Value) -> f64 {
    let p = to_number(n.get("p"));
    let lost = match n.get("chance") {
        Some(c) if !c.is_null() => 100.0 - clamp(round(to_number(Some(c)) * 100.0), 0.0, 100.0),
        _ => 0.0,
    };
    let r = clamp(round(finite(n.get("velRange"), 0.0)), -127.0, 127.0);
    let zz = if r >= 0.0 { 2.0 * r } else { -2.0 * r - 1.0 };
    p + 128.0 * (lost + 101.0 * zz)
}

/// One MIDI clip as the engine plays it (core/lite.js midiView, its groove applied before;
/// song.js noteFrames, controlFrames): (lane, at, len frames, notes, controls).
type MidiClip = (String, usize, u64, u64, Vec<[f64; 4]>, Vec<[f64; 4]>);
fn midi_clip(c: &Obj, tm: &TempoMap, steady_bpm: Option<f64>) -> MidiClip {
    let g = |k: &str| c.get(k);
    let at = num(g("at"), 0.0);
    let len = num(g("len"), 2.0);
    let offset = num(g("offset"), 0.0);
    let lane = num(g("lane"), 0.0) as usize;
    let mut notes = Vec::new();
    let list = g("notes")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let note = |n: &Value, t: f64, d: f64| {
        [
            round(t * RATE),
            round(d * RATE).max(1.0),
            pitch_code(n),
            to_number(n.get("v")) / 127.0,
        ]
    };
    let controls = match steady_bpm {
        Some(bpm) => {
            let beat = 60.0 / bpm;
            for n in &list {
                let t = (to_number(n.get("t")) - offset) * beat;
                if t < 0.0 || t >= len {
                    continue;
                }
                let d = (to_number(n.get("d")) * beat).min(len - t);
                notes.push(note(n, t, d));
            }
            // With the notes' own expression (MPE: lite.js noteExprSteps).
            env::with_expr(
                control_steps(g("cc"), offset, len / beat, beat),
                env::note_expr_steps(&list, offset, len / beat, beat),
            )
        }
        None => {
            let b0 = tm.beat_at(at) - offset;
            for n in &list {
                let (nt, nd) = (to_number(n.get("t")), to_number(n.get("d")));
                let t = tm.time_at(b0 + nt) - at;
                if nt < offset || t >= len {
                    continue;
                }
                let d = tm.time_at(b0 + nt + nd) - at - t;
                notes.push(note(n, t.max(0.0), d.min(len - t)));
            }
            let a0 = tm.beat_at(at);
            let span = tm.beat_at(at + len) - a0;
            env::with_expr(
                control_steps(g("cc"), offset, span, 1.0),
                env::note_expr_steps(&list, offset, span, 1.0),
            )
            .into_iter()
            .map(|[b, k, n, v]| [(tm.time_at(a0 + b) - at).max(0.0), k, n, v])
            .collect()
        }
    };
    let controls = controls
        .into_iter()
        .map(|[t, k, n, v]| [round(t * RATE), k, n, v])
        .collect();
    (
        ripple_song::js::to_string(g("id")),
        lane,
        frames(at),
        frames(len),
        notes,
        controls,
    )
}

/// An audio clip read for the engine (lite.js clipOf's fields the sync needs), seconds.
#[derive(Clone, Debug)]
struct AudioClip {
    id: String,
    lane: usize,
    at: f64,
    offset: f64,
    len: f64,
    length: f64,
    gain: f32,
    fade_in: f64,
    fade_out: f64,
    xfade: f64,
    media: String,
    envelopes: Obj,
    /// Its envelopes' unlinked length (beats; 0 linked: lite.js envLoopOf).
    env_loop: f64,
    /// Its time map: (seconds into the clip's audio, seconds of the recording).
    map: Vec<[f64; 2]>,
    /// A warped clip's warp (lite.js clipOf's warp, beat0, raw and groove).
    warp: Option<WarpOf>,
    /// Its name and what of its recording it plays (lite.js clipOf's `name`, `src`: an ARA
    /// plug-in's view of it).
    name: String,
    src: Option<[f64; 2]>,
}

/// What song.js warpOf reads of a warped clip.
#[derive(Clone, Debug)]
struct WarpOf {
    /// lite.js warpOf, normalised.
    w: Obj,
    warp: ripple_song::cmd::clips::Warp,
    /// The song beat of the recording's first frame.
    beat0: f64,
    /// The recording's length, seconds.
    raw: f64,
    /// Its groove (a warped clip's: its transients move with it).
    groove: Option<String>,
}

/// song.js MODE_CODES.
fn mode_code(mode: &str) -> u32 {
    match mode {
        "beats" => 0,
        "complex" => 2,
        "repitch" => 3,
        "complexpro" => 6,
        "texture" => 7,
        _ => 1,
    }
}

/// lite.js warpMode.
fn warp_mode(w: &Obj) -> &str {
    match w.get("mode") {
        Some(Value::Str(m)) if !m.is_empty() => m.as_str(),
        _ => "tones",
    }
}

/// song.js warpSound (with transposeOf), without the hits.
fn warp_sound(w: &Obj) -> (f64, f64, f64) {
    let mode = warp_mode(w);
    let texture = mode == "texture";
    let get = |k: &str, d: f64| match w.get(k) {
        Some(Value::Null) | None => d,
        v => to_number(v),
    };
    let transpose = if matches!(mode, "beats" | "complex" | "complexpro" | "texture") {
        match w.get("transpose") {
            Some(v) if truthy(Some(v)) => to_number(Some(v)),
            _ => 0.0,
        }
    } else {
        0.0
    };
    let envelope = if texture {
        get("grain", 40.0)
    } else {
        get("envelope", 100.0)
    } / 100.0;
    let formants = if texture {
        get("flux", 0.0)
    } else {
        get("formants", 100.0)
    } / 100.0;
    (envelope, transpose, formants)
}

/// song.js warpMarks: the cuts a Beats clip slices at (frames): the hits and its warp markers;
/// with no hits at all, every sixteenth of the recording's own tempo (up to `frames`). Other
/// modes: the hits.
fn warp_marks(w: &WarpOf, hits: &[u32], frames: f64) -> Vec<f64> {
    let mut marks: Vec<f64> = hits.iter().map(|&h| h as f64).collect();
    if warp_mode(&w.w) != "beats" {
        return marks;
    }
    for &(sec, _) in &w.warp.markers {
        marks.push(round(sec * RATE));
    }
    if marks.is_empty() {
        let step = (15.0 / w.warp.bpm) * RATE;
        let mut f = 0.0;
        while f < frames {
            marks.push(round(f));
            f += step;
        }
    }
    marks.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    marks.dedup();
    marks
}

/// Rounded to 1e-5 (song.js warpOf's `r`).
fn r5(x: f64) -> f64 {
    round(x * 1e5) / 1e5
}

/// song.js warpOf (live, as the desktop plays every mode): the warp of a clip that plays from
/// `at` for `len` seconds (its crossfaded place), with the recording's hits (spectral modes'
/// marks) and its groove applied to its points.
fn warp_msg(
    w: &WarpOf,
    tm: &TempoMap,
    at: f64,
    len: f64,
    hits: Option<&[u32]>,
    groove: Option<(f64, &ripple_song::groove::Groove)>,
) -> crate::msg::ClipWarp {
    let mode = warp_mode(&w.w);
    let spectral = mode != "tones" && mode != "repitch";
    let end = w.warp.beat(w.raw);
    let mut beats: Vec<f64> = std::iter::once(0.0)
        .chain(w.warp.markers.iter().map(|m| m.1))
        .chain(std::iter::once(end))
        .filter(|b| b.is_finite())
        .map(|b| if b == 0.0 { 0.0 } else { b })
        .collect();
    beats.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    beats.dedup();
    let mut points: Vec<(f64, f64)> = beats
        .iter()
        .map(|&b| (r5(b), round(w.warp.second(b) * RATE * 100.0) / 100.0))
        .collect();
    if let (Some((amount, g)), Some(h)) = (groove, hits) {
        let hs: Vec<f64> = h.iter().map(|&x| x as f64).collect();
        points = ripple_song::groove::groove_points(&points, &hs, w.beat0, g, amount);
    }
    let sound = spectral.then(|| {
        let (envelope, transpose, formants) = warp_sound(&w.w);
        let marks = if matches!(mode, "beats" | "complex" | "complexpro") {
            warp_marks(w, hits.unwrap_or(&[]), round(w.raw * RATE))
        } else {
            Vec::new()
        };
        crate::msg::WarpSound {
            marks,
            envelope,
            transpose,
            formants,
        }
    });
    crate::msg::ClipWarp {
        mode: mode_code(mode),
        beat0: r5(w.beat0),
        from: r5(tm.beat_at(at)),
        to: r5(tm.beat_at(at + len)),
        points,
        sound,
    }
}

/// What the engine plays of a clip with its crossfades (core/arrange.js crossfaded's entry).
#[derive(Clone, Debug)]
struct Played {
    at: f64,
    offset: f64,
    len: f64,
    fade_in: f64,
    fade_out: f64,
    power_in: bool,
    power_out: bool,
}

/// core/arrange.js crossfadeNeighbours: for each clip, the clip it meets on its track (the one
/// starting before it that ends last).
fn crossfade_neighbours(clips: &[AudioClip]) -> HashMap<usize, usize> {
    let mut out = HashMap::new();
    let mut lanes: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, c) in clips.iter().enumerate() {
        lanes.entry(c.lane).or_default().push(i);
    }
    for list in lanes.values_mut() {
        if list.len() < 2 {
            continue;
        }
        list.sort_by(|&x, &y| {
            clips[x]
                .at
                .partial_cmp(&clips[y].at)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(x.cmp(&y))
        });
        let mut best: Option<usize> = None;
        let mut k = 0;
        for &ci in list.iter() {
            let c = &clips[ci];
            while k < list.len() && clips[list[k]].at < c.at - 0.0005 {
                let di = list[k];
                k += 1;
                let d = &clips[di];
                let e = d.at + d.len;
                let better = match best {
                    None => true,
                    Some(b) => {
                        let be = clips[b].at + clips[b].len;
                        e > be || (e == be && di < b)
                    }
                };
                if better {
                    best = Some(di);
                }
            }
            if let Some(b) = best {
                if clips[b].at + clips[b].len >= c.at - 0.0005 {
                    out.insert(ci, b);
                }
            }
        }
    }
    out
}

/// core/arrange.js crossfaded.
fn crossfaded(clips: &[AudioClip]) -> Vec<Played> {
    let mut out: Vec<Played> = clips
        .iter()
        .map(|c| Played {
            at: c.at,
            offset: c.offset,
            len: c.len,
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            power_in: false,
            power_out: false,
        })
        .collect();
    let n = crossfade_neighbours(clips);
    for (bi, b) in clips.iter().enumerate() {
        if b.xfade <= 0.0 {
            continue;
        }
        let Some(&ai) = n.get(&bi) else { continue };
        let a = &clips[ai];
        let p = b.at;
        let half = b.xfade / 2.0;
        let before = half.min(b.offset);
        let a_end = a.at + a.len;
        let after = if a_end > p {
            half
        } else {
            half.min(a.length - (a.offset + a.len))
        };
        let (s, e) = (p - before, p + after.max(0.0));
        if e <= s + 0.0005 {
            continue;
        }
        let gb = out[bi].clone();
        out[bi] = Played {
            at: s,
            offset: b.offset - before,
            len: b.len + before,
            fade_in: e - s,
            power_in: true,
            ..gb
        };
        let ga = out[ai].clone();
        let alen = e - a.at;
        out[ai] = Played {
            len: alen,
            fade_out: e - s,
            power_out: true,
            fade_in: ga.fade_in.min(alen - (e - s)),
            ..ga
        };
    }
    out
}

/// core/arrange.js clipEnvelopeFrames: [[frames from where the engine's clip starts, value]],
/// through its warp (the points are at seconds of the recording); unlinked (`loop_s` the
/// envelope's length in seconds, arrange.js envLoopSeconds) it loops from the clip's start.
fn envelope_frames(c: &AudioClip, key: &str, start: f64, loop_s: f64) -> Vec<(u64, f32)> {
    let Some(Value::Arr(pts)) = c.envelopes.get(key) else {
        return Vec::new();
    };
    if pts.is_empty() {
        return Vec::new();
    }
    if loop_s > 0.0 {
        let local: Vec<Point> = pts
            .iter()
            .filter_map(|p| {
                let a = p.as_arr()?;
                let at = ripple_song::cmd::clips::lerp_map(&c.map, to_number(a.first()), 1, 0);
                Some([at - c.offset, to_number(a.get(1)), 0.0])
            })
            .collect();
        return env::loop_points(&local, loop_s, 0.0, c.len)
            .into_iter()
            .map(|p| (round((p[0] + start) * RATE).max(0.0) as u64, p[1] as f32))
            .collect();
    }
    pts.iter()
        .filter_map(|p| {
            let a = p.as_arr()?;
            let at = ripple_song::cmd::clips::lerp_map(&c.map, to_number(a.first()), 1, 0);
            let t = at - c.offset + start;
            Some((round(t * RATE).max(0.0) as u64, to_number(a.get(1)) as f32))
        })
        .collect()
}

/// lite.js relaneTable: the renumberings (`{ n, map }`, in order) as one permutation of lanes
/// 0..D-1 (D the larger of the track counts before and after); None if it can't be made or
/// moves nothing.
pub fn relane_table(moves: &[Value], after: usize) -> Option<Vec<u32>> {
    let first = moves.first()?;
    let before = to_number(first.get("n")) as usize;
    let d = before.max(after);
    if d > lite::MAX_TRACKS as usize {
        return None;
    }
    let mut cur: Vec<i64> = (0..d)
        .map(|l| if l < before { l as i64 } else { -1 })
        .collect();
    for m in moves {
        let n = to_number(m.get("n")) as i64;
        let map = m.get("map").and_then(Value::as_arr)?;
        for c in cur.iter_mut() {
            if *c >= 0 {
                *c = if *c < n {
                    map.get(*c as usize)
                        .map(|v| to_number(Some(v)) as i64)
                        .unwrap_or(-1)
                } else {
                    -1
                };
            }
        }
    }
    let mut hit = vec![false; d];
    for &c in &cur {
        if c < 0 {
            continue;
        }
        if c as usize >= d || hit[c as usize] {
            return None;
        }
        hit[c as usize] = true;
    }
    let mut free = (0..d).filter(|&l| !hit[l]);
    let to: Vec<u32> = cur
        .iter()
        .map(|&c| {
            if c >= 0 {
                c as u32
            } else {
                free.next().unwrap_or(0) as u32
            }
        })
        .collect();
    (!to.iter().enumerate().all(|(l, &t)| t as usize == l)).then_some(to)
}

/// engine.js relaneLane: a lane after a renumbering (returns, the master and lanes past `to`
/// stay; a rack chain's lane follows its track).
pub fn relane_lane(to: &[u32], l: usize) -> usize {
    const CHAIN_LANE: usize = 0x2000;
    const CHAINS_PER_TRACK: usize = 16;
    if let Some(&t) = to.get(l) {
        return t as usize;
    }
    if l >= CHAIN_LANE {
        let x = l - CHAIN_LANE;
        let t = x / CHAINS_PER_TRACK;
        if t < to.len() && t < 512 {
            return CHAIN_LANE + to[t] as usize * CHAINS_PER_TRACK + x % CHAINS_PER_TRACK;
        }
    }
    l
}

/// How many rows the engine's slot tables hold (session.rs SCENES; session.js SLOT_ROWS).
pub const SLOT_ROWS: usize = 256;

/// The engine's numbers for the follow actions (session.js FOLLOW_CODES).
const FOLLOW_CODES: [&str; 10] = [
    "none", "stop", "again", "previous", "next", "first", "last", "any", "other", "jump",
];

/// A slot's settings as the engine's table takes them (session.js slotInfo).
fn slot_info(slot: &Obj, scenes: &[String]) -> serde_json::Value {
    let f = slot.get("follow");
    let g = |k: &str| f.and_then(|f| f.get(k));
    let code = |k: &str| {
        let a = g(k).and_then(Value::as_str).unwrap_or("");
        FOLLOW_CODES.iter().position(|c| *c == a).unwrap_or(0)
    };
    let row = |k: &str| {
        g(k).and_then(Value::as_str)
            .and_then(|id| scenes.iter().position(|s| s == id))
    };
    let times = match num(g("times"), 1.0) {
        t if t < 1.0 => 1u32,
        t => t as u32,
    };
    serde_json::json!({
        "on": truthy(g("on")), "linked": truthy(g("linked")),
        "times": times,
        "time": num(g("time"), 0.0),
        "a": code("a"), "b": code("b"),
        "chanceA": num(g("chanceA"), 0.0), "chanceB": num(g("chanceB"), 0.0),
        "jumpA": row("jumpA"), "jumpB": row("jumpB"),
        "legato": truthy(slot.get("launch").and_then(|l| l.get("legato"))),
        "beats": num(slot.get("loop"), 0.0),
    })
}

/// The renumbering each of the song's undo steps made (song.js keeps `relane` on its steps),
/// kept in step with the song's history by its depths: an undo moves the tracks back by the
/// inverse (relaneInverse), a redo moves them again.
#[derive(Clone, Debug, Default)]
struct RelaneHistory {
    undos: Vec<Option<Vec<u32>>>,
    redos: Vec<Option<Vec<u32>>>,
    /// (undo steps, redo steps) the song had at the last sync.
    depth: (usize, usize),
    /// The label of the step a redo would make again, at the last sync.
    redo_top: Option<String>,
}

impl RelaneHistory {
    /// A command made a step (or joined the last one: then nothing changes).
    fn made(&mut self, to: Option<Vec<u32>>) {
        self.undos.push(to);
        self.redos.clear();
    }

    /// Whether the song has a new step since the last sync (not one joined to the last).
    fn stepped(&self, song: &Song) -> bool {
        // (A step joined to the last one leaves the depths as they were.)
        let (u, r) = (song.undo_labels().len(), song.redo_labels().len());
        r == 0 && (u > self.depth.0 || self.depth.1 > 0)
    }

    /// An undo or redo since the last sync: the renumbering it makes, if any.
    fn moved(&mut self, song: &Song, said: Option<StepKind>) -> Option<Option<Vec<u32>>> {
        let undos = song.undo_labels();
        let (u, r) = (undos.len(), song.redo_labels().len());
        let (u0, r0) = self.depth;
        let undo = said.map_or(r == r0 + 1 && u + 1 == u0, |k| k == StepKind::Undo);
        // A new step after an undo also leaves one fewer step to redo: with one there was, it
        // was a redo if the step made is the one that was undone.
        let redo = said.map_or(
            r + 1 == r0
                && (u == u0 + 1 || u == u0)
                && (r0 > 1 || undos.last() == self.redo_top.as_ref()),
            |k| k == StepKind::Redo,
        );
        if undo {
            let s = self.undos.pop().flatten();
            self.redos.push(s.clone());
            return Some(s.map(|to| {
                let mut back = vec![0u32; to.len()];
                for (l, &t) in to.iter().enumerate() {
                    back[t as usize] = l as u32;
                }
                back
            }));
        }
        if redo {
            let s = self.redos.pop().flatten();
            self.undos.push(s.clone());
            return Some(s);
        }
        None
    }

    /// Kept to the song's depths (a step joined to the last, the oldest let go of at the
    /// limit, a history cleared).
    fn seen(&mut self, song: &Song) {
        let (u, r) = (song.undo_labels().len(), song.redo_labels().len());
        if self.undos.len() > u {
            self.undos.drain(..self.undos.len() - u);
        }
        while self.undos.len() < u {
            self.undos.insert(0, None);
        }
        if self.redos.len() > r {
            self.redos.drain(..self.redos.len() - r);
        }
        while self.redos.len() < r {
            self.redos.insert(0, None);
        }
        self.depth = (u, r);
        self.redo_top = song.redo_labels().last().cloned();
    }
}

fn by_lane<V>(m: &mut HashMap<usize, V>, to: &[u32]) {
    *m = m.drain().map(|(l, v)| (relane_lane(to, l), v)).collect();
}

impl SongSync {
    pub fn new() -> Self {
        Self::default()
    }

    /// The engine's number for a clip (song.js `number`).
    fn number(&mut self, id: &str) -> u32 {
        if let Some(&n) = self.numbers.get(id) {
            return n;
        }
        self.next_number += 1;
        self.numbers.insert(id.to_string(), self.next_number);
        self.next_number
    }

    /// Audio a client decoded itself (a format the bridge doesn't read), for media `id`.
    pub fn add_media(&mut self, sink: &mut dyn Sink, id: &str, audio: Audio) -> SampleId {
        // Its hits now (it can't be read again here), for when a warped clip plays it.
        let hits = ripple_engine::stretch::transients(&audio.left, &audio.right);
        self.hits.insert(id.to_string(), std::sync::Arc::new(hits));
        let s = sink.add_sample(audio);
        self.media.insert(id.to_string(), Ok(s));
        self.client_media.insert(id.to_string());
        s
    }

    /// Session view (session.js syncSlots): each track's table in the engine brought in line
    /// with the song's slots, made at the song's tempo (at its start, under a tempo map), so
    /// the engine launches them, runs their follow actions and Repeat on its own clock. Audio
    /// slots play unwarped, or stretched to the song's tempo (warped to another); MIDI slots
    /// their notes and controllers (with their notes' expression); every slot its clip
    /// envelopes, a return's envelope clips only those. A slot whose recording can't be read is
    /// listed as skipped and left empty.
    fn sync_slots(&mut self, song: &Song, tracks: &[TrackView], sink: &mut dyn Sink) {
        let empty = Obj::new();
        let room = song.room().as_obj().unwrap_or(&empty);
        let ses = ripple_song::session::session_of(room);
        let scenes: Vec<String> = ses
            .get("scenes")
            .and_then(Value::as_arr)
            .map(|l| {
                l.iter()
                    .filter_map(|x| x.get("id").and_then(Value::as_str).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let tempo = ripple_song::time::tempo_of(room.get("tempo"));
        let bpm = (num(tempo.get("bpm"), 120.0) * 1000.0).round() / 1000.0;
        let beat = 60.0 / bpm;
        let mut lanes: Vec<(usize, bool, bool)> = tracks
            .iter()
            .filter(|t| !t.group && t.lane < self.lanes_synced)
            .map(|t| (t.lane, t.instrument_track, false))
            .collect();
        lanes.extend((0..self.return_sent.len()).map(|r| (RETURN_LANE + r, false, true)));
        let frozen = ripple_song::frozen::frozen_lanes_of(song.room());
        for (lane, inst_track, ret) in lanes {
            let had = self.slot_table.get(&lane).map_or(0, Vec::len);
            let n = SLOT_ROWS.min(had.max(scenes.len()));
            for row in 0..n {
                let id = scenes.get(row);
                let slot = id.and_then(|id| {
                    ripple_song::session::session_slot(
                        room,
                        &Value::Num(lane as f64),
                        &Value::from(id.as_str()),
                    )
                });
                let slot = slot.and_then(|x| ripple_song::session::slot_of(Some(&Value::Obj(x))));
                let kind = slot
                    .as_ref()
                    .and_then(|x| x.get("kind"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                // lite.js fitsTrack.
                let fits = if ret {
                    kind == "env"
                } else {
                    kind != "env" && (kind == "midi") == inst_track
                };
                // A frozen track plays its slots' frozen recordings in their place (song.js
                // sessionClip, lite.js frozenSlotOf).
                // (Its envelopes then move no device: song.js sessionClip without its lane.)
                let (slot, env_lane) = match (slot, frozen.get(&lane)) {
                    (Some(x), Some(f)) => match ripple_song::cmd::freeze::frozen_slot_of(f, &x) {
                        Some(y) => (Some(y), None),
                        None => (Some(x), Some(lane)),
                    },
                    (x, _) => (x, Some(lane)),
                };
                let made = match (&slot, fits) {
                    (Some(x), true) => match self.slot_clip(song, sink, x, bpm, beat, env_lane) {
                        Ok(c) => Some((c, slot_info(x, &scenes))),
                        Err(why) => {
                            self.skipped.push(why);
                            None
                        }
                    },
                    _ => None,
                };
                let want = made
                    .as_ref()
                    .map(|(c, i)| (id.cloned().unwrap_or_default(), format!("{c}|{i}")));
                let rows = self.slot_table.entry(lane).or_default();
                if rows.len() <= row {
                    rows.resize(row + 1, None);
                }
                if rows[row] == want {
                    continue;
                }
                rows[row] = want;
                if !self.seeded && made.is_some() {
                    self.seeded = true;
                    sink.send(EngineMsg::json(
                        serde_json::json!({ "type": "sessionseed", "seed": 1 }),
                        vec![],
                    ));
                }
                let (clip, info, samples) = match made {
                    Some((c, i)) => {
                        let samples = c
                            .get("audio")
                            .and_then(|a| a.get("sample"))
                            .and_then(serde_json::Value::as_u64)
                            .map(|s| vec![s as SampleId])
                            .unwrap_or_default();
                        (c, i, samples)
                    }
                    None => (serde_json::Value::Null, serde_json::json!({}), vec![]),
                };
                sink.send(EngineMsg::json(
                    serde_json::json!({ "type": "slot", "track": lane, "scene": row, "clip": clip, "info": info }),
                    samples,
                ));
            }
        }
    }

    /// What the engine plays for a slot (song.js sessionClip), at `bpm`, on `lane` (whose
    /// devices its envelopes move).
    fn slot_clip(
        &mut self,
        song: &Song,
        sink: &mut dyn Sink,
        x: &Obj,
        bpm: f64,
        beat: f64,
        lane: Option<usize>,
    ) -> Result<serde_json::Value, String> {
        let lp = num(x.get("loop"), 4.0);
        let len = (lp * beat * RATE).round().max(1.0);
        let mut c = self.slot_clip_body(song, sink, x, bpm, beat, len)?;
        if let (Some(env), Some(o)) = (self.slot_envelopes(x, bpm, lane), c.as_object_mut()) {
            o.insert("env".into(), env);
        }
        Ok(c)
    }

    /// song.js slotEnvelopes: a slot's clip envelopes as the engine's slot takes them, `{ loop
    /// (frames, 0: with the clip's), params: [[param, points]] }` (track parameters by engine
    /// number, an audio slot's clip volume and pan as `clipGain` and `clipPan`, the devices of
    /// the owner on `lane` by their engine slots, a key saved under a device's old name on the
    /// first device of its kind), or None.
    fn slot_envelopes(&self, x: &Obj, bpm: f64, lane: Option<usize>) -> Option<serde_json::Value> {
        let env = x.get("envelopes")?.as_obj()?;
        let kind = x.get("kind").and_then(Value::as_str).unwrap_or("");
        let devices = lane.map(|l| self.devices_in.get(&l).map_or(&[][..], |(d, _)| &d[..]));
        let mut params = Vec::new();
        for (key, points) in env_frames(x, env, bpm) {
            if kind == "audio" && (key == "gain" || key == "pan") {
                let p = if key == "gain" { "clipGain" } else { "clipPan" };
                params.push(serde_json::json!([p, points]));
                continue;
            }
            let k = devices.map_or_else(|| key.clone(), |d| resolve_key(d, &key));
            if let Some((id, field)) = dev::dev_of_key(&k) {
                let slot = lane
                    .and_then(|l| self.slots.get(&l))
                    .and_then(|s| s.slot(&id));
                if let Some(p) = devices.and(dev::unit_param(slot, dev::kind_of_id(&id), &field)) {
                    params.push(serde_json::json!([p, points]));
                }
                continue;
            }
            if let Some((_, p)) = MIXER_PARAMS.iter().find(|(m, _)| *m == k) {
                params.push(serde_json::json!([p, points]));
            }
        }
        let lp = num(x.get("envLoop"), 0.0);
        let beat = 60.0 / bpm;
        let lp = if lp > 0.0 {
            round(lp * beat * RATE)
        } else {
            0.0
        };
        (!params.is_empty()).then(|| serde_json::json!({ "loop": lp, "params": params }))
    }

    /// What a slot plays (song.js sessionClip without its envelopes).
    fn slot_clip_body(
        &mut self,
        song: &Song,
        sink: &mut dyn Sink,
        x: &Obj,
        bpm: f64,
        beat: f64,
        len: f64,
    ) -> Result<serde_json::Value, String> {
        let lp = num(x.get("loop"), 4.0);
        match x.get("kind").and_then(Value::as_str) {
            Some("midi") => {
                let mut notes: Vec<Value> = x
                    .get("notes")
                    .and_then(Value::as_arr)
                    .cloned()
                    .unwrap_or_default();
                // Their own expression (MPE) as the slot has it, before any groove (lite.js
                // slotTiming of the slot itself: song.js sessionClip's `t.controls`).
                let expr = env::note_expr_steps(&notes, 0.0, lp, beat);
                // Its groove moves its notes from the loop's start (song.js sessionClip).
                if let Some(Value::Str(gid)) = x.get("groove") {
                    if let Some((amount, gr)) =
                        ripple_song::groove::find(song.room().get("groove"), gid)
                    {
                        notes = ripple_song::groove::apply_notes(&notes, &gr, amount, 0.0);
                    }
                }
                let mut out = Vec::new();
                for n in notes.iter().filter(|n| to_number(n.get("t")) < lp) {
                    let (t, d) = (to_number(n.get("t")), to_number(n.get("d")));
                    out.push([
                        round(t * beat * RATE),
                        round(d.min(lp - t) * beat * RATE).max(1.0),
                        pitch_code(n),
                        to_number(n.get("v")) / 127.0,
                    ]);
                }
                // In frames from the loop's start (song.js controlFrames).
                let controls: Vec<[f64; 4]> =
                    env::with_expr(control_steps(x.get("cc"), 0.0, lp, beat), expr)
                        .into_iter()
                        .map(|[t, k, n, v]| [round(t * RATE), k, n, v])
                        .collect();
                Ok(
                    serde_json::json!({ "len": len, "midi": { "len": len, "notes": out, "controls": controls } }),
                )
            }
            Some("audio") => {
                let w = x.get("warp");
                let f = if w.is_some_and(|w| truthy(w.get("on"))) {
                    num(w.and_then(|w| w.get("bpm")), bpm) / bpm
                } else {
                    1.0
                };
                let media = x.get("media").and_then(Value::as_str).unwrap_or("");
                let sample = if (f - 1.0).abs() >= 1e-4 {
                    self.stretched(song, sink, media, f)?
                } else {
                    self.media(song, sink, media)?
                };
                let fr = |k: &str| (num(x.get(k), 0.0) * f * RATE).round();
                Ok(serde_json::json!({ "len": len, "audio": {
                    "sample": sample, "offset": fr("offset"), "len": fr("len"),
                    "gain": num(x.get("gain"), 1.0), "fadeIn": fr("fadeIn"), "fadeOut": fr("fadeOut") } }))
            }
            // A return's envelope clip: its loop and its envelopes, nothing to play.
            _ => Ok(serde_json::json!({ "len": len })),
        }
    }

    /// song.js stretched: an audio slot's recording stretched by `f` (the engine's offline
    /// stretch, as the page's warp worker runs it), made once per recording and factor.
    fn stretched(
        &mut self,
        song: &Song,
        sink: &mut dyn Sink,
        id: &str,
        f: f64,
    ) -> Result<SampleId, String> {
        let key = format!("{id}@{f:.4}");
        if !self.used_media.contains(&key) {
            self.used_media.insert(key.clone());
        }
        if let Some(m) = self.media.get(&key) {
            return m.clone();
        }
        // Its recording is read as for any clip (a file that isn't read says why).
        self.media(song, sink, id)?;
        let got = self
            .decoded(song, id)
            .map(|a| {
                let (left, right) = ripple_engine::stretch::stretch(&a.left, &a.right, f);
                sink.add_sample(Audio { left, right })
            })
            .ok_or_else(|| format!("the recording {id} isn't in the song's files"));
        self.media.insert(key, got.clone());
        got
    }

    /// A recording of the song's files decoded (48 kHz stereo), or None.
    fn decoded(&self, song: &Song, id: &str) -> Option<Audio> {
        let f = song.files().get(id)?;
        let mime = f.get("mime").and_then(Value::as_str).unwrap_or("");
        let b = media::base64(f.get("data")?.as_str()?)?;
        media::decode(&b, mime).ok()
    }

    /// Session view: plays row `scene` of the track on `lane` (its table's, as the song's
    /// slots are synced) from frame `at` (session.js launchSlot; `origin`: where its loop is
    /// counted from, for legato).
    pub fn launch_slot(lane: usize, scene: usize, at: u64, origin: Option<u64>) -> EngineMsg {
        EngineMsg::json(
            serde_json::json!({ "type": "launchslot", "track": lane, "scene": scene, "at": at, "origin": origin }),
            vec![],
        )
    }

    /// Session view (N7f; session.js clipFor with a launch's velocity, auditionTake): row
    /// `row` of the track on `lane` launched from frame `at` as a clip of its own, its level
    /// scaled by `gain` (the launch's velocity on the slot's Velocity amount: MIDI notes'
    /// velocities, an audio clip's gain), or take `take` of it playing in its place; its loop
    /// counted from `origin`. Sent to `sink`; false when the slot holds nothing to play.
    #[allow(clippy::too_many_arguments)]
    pub fn launch_slot_as(
        &mut self,
        song: &Song,
        sink: &mut dyn Sink,
        lane: usize,
        row: usize,
        at: u64,
        origin: Option<u64>,
        gain: f64,
        take: Option<&str>,
    ) -> bool {
        let empty = Obj::new();
        let room = song.room().as_obj().unwrap_or(&empty);
        let Some(id) = Self::scene_rows(song).get(row).cloned() else {
            return false;
        };
        let Some(mut x) =
            ripple_song::session::session_slot(room, &Value::Num(lane as f64), &id.as_str().into())
        else {
            return false;
        };
        let audio = x.get("kind").and_then(Value::as_str) == Some("audio");
        if let Some(t) = take.and_then(|t| {
            x.get("takes")
                .and_then(Value::as_arr)
                .and_then(|ts| {
                    ts.iter()
                        .find(|y| y.get("id").and_then(Value::as_str) == Some(t))
                })
                .cloned()
        }) {
            if audio {
                let secs = t.get("seconds").cloned().unwrap_or(Value::Num(0.0));
                x.insert("media", t.get("media").cloned().unwrap_or_default());
                x.insert("seconds", secs.clone());
                x.insert("offset", 0.0);
                x.insert("len", secs);
            } else {
                x.insert(
                    "notes",
                    t.get("notes").cloned().unwrap_or(Value::Arr(vec![])),
                );
            }
        }
        let tempo = ripple_song::time::tempo_of(room.get("tempo"));
        let bpm = (num(tempo.get("bpm"), 120.0) * 1000.0).round() / 1000.0;
        let beat = 60.0 / bpm;
        let Ok(mut clip) = self.slot_clip(song, sink, &x, bpm, beat, Some(lane)) else {
            return false;
        };
        if (gain - 1.0).abs() > 1e-9 {
            scale_clip(&mut clip, gain);
        }
        if let (Some(o), Some(c)) = (origin, clip.as_object_mut()) {
            c.insert("origin".into(), o.into());
        }
        let samples = clip
            .get("audio")
            .and_then(|a| a.get("sample"))
            .and_then(serde_json::Value::as_u64)
            .map(|s| vec![s as SampleId])
            .unwrap_or_default();
        sink.send(EngineMsg::json(
            serde_json::json!({ "type": "launch", "track": lane, "at": at, "clip": clip }),
            samples,
        ));
        true
    }

    /// Session view: the track on `lane` stops at frame `at` (a stop button).
    pub fn stop_slot(lane: usize, at: u64) -> EngineMsg {
        EngineMsg::json(
            serde_json::json!({ "type": "launch", "track": lane, "at": at, "clip": null }),
            vec![],
        )
    }

    /// Session view: Repeat held on row `scene` of the track on `lane` (none: let go), on lines
    /// of `quant` (session.js repeatQuant: [kind, value]).
    pub fn repeat_slot(lane: usize, scene: Option<usize>, quant: [f64; 2]) -> EngineMsg {
        EngineMsg::json(
            serde_json::json!({ "type": "repeat", "track": lane, "scene": scene, "quant": quant }),
            vec![],
        )
    }

    /// Session view: every track back to the arrangement.
    pub fn back_to_arrangement() -> EngineMsg {
        EngineMsg::json(serde_json::json!({ "type": "arrangement" }), vec![])
    }

    /// The rows (scenes) of the song's session, top to bottom, by id.
    pub fn scene_rows(song: &Song) -> Vec<String> {
        let empty = Obj::new();
        let ses = ripple_song::session::session_of(song.room().as_obj().unwrap_or(&empty));
        ses.get("scenes")
            .and_then(Value::as_arr)
            .map(|l| {
                l.iter()
                    .filter_map(|x| x.get("id").and_then(Value::as_str).map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The samples of media nothing played at the last full sync let go of (engine.js free):
    /// the engine drops its own reference on the control side and the audio goes when the
    /// last clip that held it has (the engine's garbage path; nothing is freed on the audio
    /// thread). Decoded again from the song's files if it comes back (an undo).
    fn free_unused(&mut self, sink: &mut dyn Sink) {
        let mut gone: Vec<(String, SampleId)> = self
            .media
            .iter()
            .filter(|(id, _)| !self.used_media.contains(*id) && !self.client_media.contains(*id))
            .filter_map(|(id, m)| m.as_ref().ok().map(|s| (id.clone(), *s)))
            .collect();
        gone.sort_unstable();
        for (id, sample) in gone {
            self.media.remove(&id);
            sink.send(EngineMsg::Free { sample });
        }
    }

    /// The engine's sample for a recording: decoded from the song's files the first time.
    fn media(&mut self, song: &Song, sink: &mut dyn Sink, id: &str) -> Result<SampleId, String> {
        if !self.used_media.contains(id) {
            self.used_media.insert(id.to_string());
        }
        if let Some(m) = self.media.get(id) {
            return m.clone();
        }
        let Some(f) = song.files().get(id) else {
            // Not there yet (the client keeps the files, or they come later): asked again.
            return Err(format!("the recording {id} isn't in the song's files"));
        };
        let mime = f.get("mime").and_then(Value::as_str).unwrap_or("");
        let got = f
            .get("data")
            .and_then(Value::as_str)
            .and_then(media::base64)
            .ok_or_else(|| format!("the recording {id} isn't base64"))
            .and_then(|b| media::decode(&b, mime))
            .map(|a| sink.add_sample(a));
        self.media.insert(id.to_string(), got.clone());
        got
    }

    /// The hits in recording `id` (frames; song.js transients: the engine's detector on the
    /// recording as decoded), found once. None for nothing (it isn't there or isn't read).
    fn hits(&mut self, song: &Song, id: &str) -> std::sync::Arc<Vec<u32>> {
        if let Some(h) = self.hits.get(id) {
            return h.clone();
        }
        // A frozen recording's are known exactly (lite.js freezeHits).
        if let Some(h) = ripple_song::frozen::frozen_hits(song.room(), id) {
            let h = std::sync::Arc::new(h.iter().map(|x| round(x * RATE) as u32).collect());
            self.hits.insert(id.to_string(), std::sync::Arc::clone(&h));
            return h;
        }
        let found = song
            .files()
            .get(id)
            .and_then(|f| {
                let mime = f.get("mime").and_then(Value::as_str).unwrap_or("");
                let b = media::base64(f.get("data")?.as_str()?)?;
                media::decode(&b, mime).ok()
            })
            .map(|a| ripple_engine::stretch::transients(&a.left, &a.right))
            .unwrap_or_default();
        let h = std::sync::Arc::new(found);
        self.hits.insert(id.to_string(), h.clone());
        h
    }

    /// A new song: every clip off, and everything else compared afresh (song.js openRoom then
    /// sync). The engine keeps its lanes' settings; only what differs is sent.
    pub fn open(&mut self, song: &Song, sink: &mut dyn Sink) {
        sink.send(EngineMsg::Clear);
        if sink.native() {
            // song.js openRoom: the plug-ins let go of (the new song's load afresh), and the
            // ARA documents go with them.
            let mut placed: Vec<(usize, i32)> = self.plugins_placed.keys().copied().collect();
            placed.sort_unstable();
            for (track, slot) in placed {
                sink.send(EngineMsg::Plugin {
                    track,
                    slot,
                    path: None,
                    cid: None,
                    state: None,
                    in_app: false,
                });
            }
            self.plugins_placed.clear();
            self.plug_auto_placed.clear();
            self.plugin_ara.clear();
            self.ara_key = None;
            sink.send(EngineMsg::json(
                serde_json::json!({ "type": "araclear" }),
                vec![],
            ));
        }
        self.placed.clear();
        self.midi_placed.clear();
        self.numbers.clear();
        self.timing_room = None;
        self.history = RelaneHistory::default();
        self.history.seen(song);
        self.sync_all(song, sink);
    }

    /// Brings the engine in line with the song after a change (song.js sync with the scope the
    /// ops touched): renumberings first (the engine moves its tracks at once where it can),
    /// then only the changed items' clips when only items changed, else everything compared.
    pub fn sync(&mut self, song: &Song, change: &SongChange, sink: &mut dyn Sink) {
        let mut moved = false;
        if !change.relanes.is_empty() {
            let to = relane_table(&change.relanes, track_count(song));
            if let Some(to) = &to {
                moved = self.relane(to, sink);
            }
            self.history.made(to);
        } else if let Some(went) = self.history.moved(song, change.step) {
            // An undo or redo of a step that renumbered the tracks: they move back (or again).
            if let Some(to) = went {
                moved = self.relane(&to, sink);
            }
        } else if self.history.stepped(song) {
            self.history.made(None);
        }
        self.history.seen(song);
        match items_only(song, &change.ops) {
            // (A clip on a lane past the tracks makes a track: everything is compared then.)
            Some(ids)
                if change.relanes.is_empty()
                    && !moved
                    && self.freezing.is_none()
                    && ripple_song::frozen::frozen_lanes_of(song.room()).is_empty()
                    && track_count(song) == self.lanes_synced
                    && self.ara_now(song, sink.native()).is_empty() =>
            {
                self.sync_clips(song, &ids, sink)
            }
            _ => self.sync_all(song, sink),
        }
    }

    /// song.js relaneNow: the engine renumbers its tracks, and what this side remembers
    /// sending each lane moves with them, so the sync after sends only what really changed.
    /// False where the engine can't (everything renumbered is then sent again).
    pub fn relane(&mut self, to: &[u32], sink: &mut dyn Sink) -> bool {
        if !sink.relane(to) {
            return false;
        }
        for p in self.placed.values_mut() {
            p.lane = relane_lane(to, p.lane);
        }
        for p in self.midi_placed.values_mut() {
            p.lane = relane_lane(to, p.lane);
        }
        by_lane(&mut self.track_sent, to);
        by_lane(&mut self.sends_sent, to);
        by_lane(&mut self.route_placed, to);
        by_lane(&mut self.monitor_placed, to);
        by_lane(&mut self.ext_placed, to);
        self.inst.relane(&|l| relane_lane(to, l));
        by_lane(&mut self.slots, to);
        by_lane(&mut self.devices_sent, to);
        by_lane(&mut self.devices_in, to);
        by_lane(&mut self.slot_table, to);
        self.auto_placed = self
            .auto_placed
            .drain()
            .map(|((l, p), v)| ((relane_lane(to, l), p), v))
            .collect();
        self.plugins_placed = self
            .plugins_placed
            .drain()
            .map(|((l, s), v)| ((relane_lane(to, l), s), v))
            .collect();
        self.plug_auto_placed = self
            .plug_auto_placed
            .drain()
            .map(|((l, k), v)| ((relane_lane(to, l), k), v))
            .collect();
        true
    }

    /// The audio clips of the room as clipOf reads them.
    fn audio_clips(&mut self, song: &Song, only: Option<&HashSet<String>>) -> Vec<AudioClip> {
        let room = song.room();
        let empty = Obj::new();
        let room_obj = room.as_obj().unwrap_or(&empty);
        let rid = song.room_id();
        let mut out = Vec::new();
        for it in song.items() {
            if it.get("room") != Some(&rid) || truthy(it.get("binned")) {
                continue;
            }
            let id = ripple_song::js::to_string(it.get("id"));
            if only.is_some_and(|o| !o.contains(&id)) {
                continue;
            }
            let Some(c) = clip_of(it, room_obj) else {
                continue;
            };
            let warp = c.warp.on.then(|| {
                let raw = c.raw;
                let trim_start = clamp(
                    num(it.get("trim").and_then(|t| t.get("start")), 0.0),
                    0.0,
                    raw,
                );
                let tm = TempoMap::of_room(room_obj);
                let gid = it.get("groove");
                WarpOf {
                    w: lite::warp_of(Some(it)),
                    beat0: tm.beat_at(c.at) - c.warp.beat(trim_start),
                    warp: c.warp.clone(),
                    raw,
                    groove: ripple_song::groove::is_groove_id(gid)
                        .then(|| ripple_song::js::to_string(gid)),
                }
            });
            let take = ripple_song::cmd::clips::active_take(it);
            let media = take
                .and_then(|t| t.get("media"))
                .map(|m| ripple_song::js::to_string(Some(m)))
                .unwrap_or_default();
            // lite.js clipOf: `String(item.text || take.name || 'Recording').slice(0, 80)`.
            let name = [it.get("text"), take.and_then(|t| t.get("name"))]
                .into_iter()
                .flatten()
                .find(|v| truthy(Some(v)))
                .map_or_else(
                    || "Recording".to_string(),
                    |v| ripple_song::js::to_string(Some(v)),
                )
                .chars()
                .take(80)
                .collect();
            let trim = it.get("trim");
            let tg = |k: &str| trim.and_then(|t| t.get(k));
            let src_from = clamp(num(tg("start"), 0.0), 0.0, c.raw);
            let src = [src_from, clamp(num(tg("end"), c.raw), src_from, c.raw)];
            out.push(AudioClip {
                id,
                lane: c.lane as usize,
                at: c.at,
                offset: c.offset,
                len: c.len,
                length: c.length,
                gain: clamp(num(it.get("gain"), 1.0), 0.0, 4.0) as f32,
                fade_in: c.fade_in,
                fade_out: c.fade_out,
                xfade: clamp(num(it.get("xfade"), 0.0), 0.0, 60.0),
                media,
                envelopes: lite::clip_envelopes_of(it.get("envelopes")),
                env_loop: lite::env_loop(it.get("envLoop")).unwrap_or(0.0),
                map: c.map,
                warp,
                name,
                src: Some(src),
            });
        }
        if only.is_none() {
            // A frozen track's (or group's) recording in place of its own clips and its
            // tracks' (song.js playedAudioClips).
            let frozen = ripple_song::frozen::frozen_clips(room);
            if !frozen.is_empty() {
                let away = ripple_song::frozen::frozen_away(room);
                out.retain(|c| !away.contains(&c.lane));
                out.extend(frozen.into_iter().map(|f| AudioClip {
                    id: f.id,
                    lane: f.lane,
                    at: f.at,
                    offset: 0.0,
                    len: f.len,
                    length: f.len,
                    gain: 1.0,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    xfade: 0.0,
                    media: f.media,
                    envelopes: Obj::new(),
                    env_loop: 0.0,
                    map: f.warp.as_ref().map(|w| w.map.clone()).unwrap_or_default(),
                    warp: f.warp.map(|w| WarpOf {
                        warp: ripple_song::cmd::clips::Warp::of(&w.w),
                        w: w.w,
                        beat0: w.beat0,
                        raw: w.raw,
                        groove: None,
                    }),
                    name: String::new(),
                    src: None,
                }));
            }
        }
        out
    }

    /// Places clips (song.js placeClips): sent where the engine doesn't hold them as they are,
    /// moved where only their place changed. A warped clip is warped by the engine as it plays
    /// (every mode, from the recording, placed by beats): sent again only when it changes there,
    /// not for a tempo change, which moves nothing in beats.
    fn place_clips(
        &mut self,
        song: &Song,
        clips: &[AudioClip],
        seen: &mut HashSet<String>,
        sink: &mut dyn Sink,
    ) {
        let played = crossfaded(clips);
        let room = song.room();
        let empty = Obj::new();
        let room_obj = room.as_obj().unwrap_or(&empty);
        let tm = clips
            .iter()
            .any(|c| c.warp.is_some())
            .then(|| TempoMap::of_room(room_obj));
        for (c, e) in clips.iter().zip(played) {
            seen.insert(c.id.clone());
            let sample = match self.media(song, sink, &c.media) {
                Ok(s) => s,
                Err(why) => {
                    self.skipped.push(why);
                    continue;
                }
            };
            let start = c.at - e.at;
            // Unlinked: its envelopes loop on their own (song.js engineClips, at the song's
            // tempo where the clip starts).
            let loop_s = if c.env_loop > 0.0 {
                env::env_loop_seconds(c.at, c.env_loop, &TempoMap::of_room(room_obj))
            } else {
                0.0
            };
            if let (Some(w), Some(tm)) = (&c.warp, &tm) {
                // Beats and Complex play with the recording's hits; a groove moves them.
                let mode = warp_mode(&w.w);
                let spectral = matches!(mode, "beats" | "complex" | "complexpro");
                let groove = w
                    .groove
                    .as_deref()
                    .and_then(|g| ripple_song::groove::find(room.get("groove"), g));
                let hits = (spectral || groove.is_some()).then(|| self.hits(song, &c.media));
                let warp = warp_msg(
                    w,
                    tm,
                    e.at,
                    e.len,
                    hits.as_deref().map(|h| &h[..]),
                    groove.as_ref().map(|(a, g)| (*a, g)),
                );
                let len = frames(e.len).max(1);
                let key = ClipKey {
                    sample,
                    offset: 0,
                    len: 0,
                    gain: c.gain,
                    fade_in: frames(e.fade_in),
                    fade_out: frames(e.fade_out),
                    power_in: e.power_in,
                    power_out: e.power_out,
                    gain_env: envelope_frames(c, "gain", start, loop_s),
                    pan_env: envelope_frames(c, "pan", start, loop_s),
                };
                let at = frames(e.at);
                let n = self.number(&c.id);
                let was = self.placed.get(&c.id).cloned();
                let send = match &was {
                    Some(p) => {
                        p.lane != c.lane
                            || p.key != key
                            || !p.warp.as_ref().is_some_and(|x| x.same(&warp))
                    }
                    None => true,
                };
                if send {
                    if let Some(p) = &was {
                        sink.send(EngineMsg::Remove {
                            track: p.lane,
                            clip: n,
                        });
                    }
                    sink.send(EngineMsg::Clip {
                        track: c.lane,
                        clip: n,
                        sample,
                        start: at,
                        offset: 0,
                        len,
                        gain: key.gain,
                        fade_in: key.fade_in,
                        fade_out: key.fade_out,
                        power_in: key.power_in,
                        power_out: key.power_out,
                        gain_env: key.gain_env.clone(),
                        pan_env: key.pan_env.clone(),
                        warp: Some(warp.clone()),
                    });
                }
                let warp = if send {
                    Some(warp)
                } else {
                    was.and_then(|p| p.warp)
                };
                self.placed.insert(
                    c.id.clone(),
                    Placed {
                        lane: c.lane,
                        key,
                        at,
                        warp,
                    },
                );
                continue;
            }
            let key = ClipKey {
                sample,
                offset: frames(e.offset),
                len: frames(e.len),
                gain: c.gain,
                fade_in: frames(e.fade_in),
                fade_out: frames(e.fade_out),
                power_in: e.power_in,
                power_out: e.power_out,
                gain_env: envelope_frames(c, "gain", start, loop_s),
                pan_env: envelope_frames(c, "pan", start, loop_s),
            };
            let at = frames(e.at);
            let n = self.number(&c.id);
            let was = self.placed.get(&c.id).cloned();
            match was {
                Some(w) if w.key == key && w.lane == c.lane && w.warp.is_none() => {
                    if w.at != at {
                        sink.send(EngineMsg::Move {
                            track: c.lane,
                            clip: n,
                            start: at,
                        });
                    }
                }
                _ => {
                    if let Some(w) = &was {
                        sink.send(EngineMsg::Remove {
                            track: w.lane,
                            clip: n,
                        });
                    }
                    sink.send(EngineMsg::Clip {
                        track: c.lane,
                        clip: n,
                        sample,
                        start: at,
                        offset: key.offset,
                        len: key.len,
                        gain: key.gain,
                        fade_in: key.fade_in,
                        fade_out: key.fade_out,
                        power_in: key.power_in,
                        power_out: key.power_out,
                        gain_env: key.gain_env.clone(),
                        pan_env: key.pan_env.clone(),
                        warp: None,
                    });
                }
            }
            self.placed.insert(
                c.id.clone(),
                Placed {
                    lane: c.lane,
                    key,
                    at,
                    warp: None,
                },
            );
        }
    }

    fn remove_clip(&mut self, id: &str, sink: &mut dyn Sink) {
        if let Some(w) = self.placed.remove(id) {
            let n = self.number(id);
            sink.send(EngineMsg::Remove {
                track: w.lane,
                clip: n,
            });
        }
    }

    /// song.js syncClips: only the items `ids` changed; their tracks' clips brought in line (a
    /// track with a crossfade compared whole).
    pub fn sync_clips(&mut self, song: &Song, ids: &HashSet<String>, sink: &mut dyn Sink) {
        self.skipped.clear();
        let all = self.audio_clips(song, None);
        let mut lanes: HashSet<usize> = all
            .iter()
            .filter(|c| ids.contains(&c.id))
            .map(|c| c.lane)
            .collect();
        lanes.extend(
            ids.iter()
                .filter_map(|id| self.placed.get(id).map(|p| p.lane)),
        );
        // A crossfade changes its neighbour: such tracks are compared whole (those with one
        // now, and those the engine plays one on: its clip may have gone).
        let mut faded: HashSet<usize> = all
            .iter()
            .filter(|c| c.xfade > 0.0)
            .map(|c| c.lane)
            .collect();
        faded.extend(
            self.placed
                .values()
                .filter(|p| p.key.power_in || p.key.power_out)
                .map(|p| p.lane),
        );
        let whole: HashSet<usize> = lanes.intersection(&faded).copied().collect();
        // Crossfades are worked out per track, so each track's clips go together.
        let clips: Vec<AudioClip> = all
            .into_iter()
            .filter(|c| ids.contains(&c.id) || whole.contains(&c.lane))
            .collect();
        let mut seen = HashSet::new();
        self.place_clips(song, &clips, &mut seen, sink);
        let gone: Vec<String> = self
            .placed
            .iter()
            .filter(|(id, p)| !seen.contains(*id) && (ids.contains(*id) || whole.contains(&p.lane)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            self.remove_clip(&id, sink);
        }
        // MIDI clips live in the room: an items-only change has none to compare.
    }

    /// The tracks as the engine plays them (song.js engineTracks), with their devices and
    /// instruments as ripple-song reads them (`owners`).
    fn tracks(&mut self, song: &Song, owners: &[ripple_song::devices::Owner]) -> Vec<TrackView> {
        let room = song.room();
        let n = track_count(song);
        let lanes = Lanes::of_song(song);
        let saved = lite::saved_tracks(room);
        let scales = clip_scales(room);
        let mut out = Vec::with_capacity(n);
        // lite.js restingLanes (a group being frozen: its tracks play for it).
        let rest = ripple_song::frozen::resting_lanes(room, &lanes, self.freezing);
        let tm = (!self.env_clips.is_empty())
            .then(|| TempoMap::of_room(room.as_obj().unwrap_or(&Obj::new())));
        for lane in 0..n {
            let s = saved.get(&lane).copied();
            let f = |k: &str| field_of(s, lane, k);
            // lite.js frozenTrack: its recording plays; its instrument, MIDI effects, devices
            // and plug-ins are bypassed. A freeze's render plays its track at unity.
            let frozen = ripple_song::frozen::is_frozen(s);
            let freezing = self.freezing == Some(lane);
            let r = lanes.t.get(lane).cloned().unwrap_or_default();
            let resting = rest.get(lane).copied().unwrap_or(false);
            // Audio From (lite.js audioFromLane): the master, Link Audio (none here), a lane.
            let input = f("input");
            let (from, tap) = match r.input {
                -1 => (-1, 2),
                x if x == FROM_OTHER => match input.get("from").and_then(Value::as_str) {
                    Some("master") => (MASTER_TRACK as i64, tap_of(&input)),
                    _ => (-1, 2),
                },
                l => (l, tap_of(&input)),
            };
            let o = owners.get(lane);
            let devices = if frozen {
                Vec::new()
            } else {
                o.map(|o| o.devices.clone()).unwrap_or_default()
            };
            let instrument = if frozen {
                Value::Null
            } else {
                o.map(|o| o.instrument.clone()).unwrap_or(Value::Null)
            };
            let automation = o.map(|o| o.automation.clone()).unwrap_or_default();
            let group_track = o.is_some_and(|o| o.group);
            let env_saved: &[EnvClip] = self.env_clips.get(&lane).map_or(&[], |c| &c[..]);
            let env_resolved = resolved_clips(env_saved, &devices);
            let chain_plugins = chain_plugins(lane, &devices, &instrument, group_track);
            let group = r.group;
            let targets = inst::targets(lane, &devices, &instrument, group);
            for k in dev::skipped_kinds(&devices) {
                self.skipped.push(format!("the {k} on track {}", lane + 1));
            }
            let clip_scale = truthy(Some(&instrument))
                .then(|| scales.get(&lane).cloned())
                .flatten();
            let ctx = DevCtx::of(&automation, clip_scale);
            let (keys, key_taps) = dev::route_keys(&devices);
            let mixer_auto = if freezing {
                // Its fader and pan envelopes stay out of the recording.
                s.and_then(|s| s.get("automation"))
                    .and_then(Value::as_obj)
                    .map(|a| {
                        let mut a = a.clone();
                        a.remove("gain");
                        a.remove("pan");
                        Value::Obj(a)
                    })
            } else {
                s.and_then(|s| s.get("automation")).cloned()
            };
            out.push(TrackView {
                lane,
                gain: if freezing {
                    std::f32::consts::SQRT_2
                } else {
                    to_number(Some(&f("gain"))) as f32
                },
                pan: if freezing {
                    0.0
                } else {
                    to_number(Some(&f("pan"))) as f32
                },
                mute: !freezing && truthy(Some(&f("mute"))),
                solo: self.freezing.is_none() && truthy(Some(&f("solo"))),
                active: !resting,
                delay: if freezing { 0 } else { delay_frames(s) },
                sends: f32s(&f("sends")),
                sends_pre: bools(&f("sendsPre")),
                sends_only: ripple_song::frozen::sends_only(s),
                route: RouteKey {
                    output: r.output.map_or(-1, |o| o as i64),
                    from,
                    tap,
                    midi_from: r.midi_from.map_or(-1, |o| o as i64),
                    midi_to: r.midi_to.map_or(-1, |o| o as i64),
                    side: if freezing {
                        side_of(&Value::Null)
                    } else {
                        side_of(&f("xfade"))
                    },
                    keys,
                    key_taps,
                },
                monitor: f("monitor").as_str().unwrap_or("auto").to_string(),
                ext_out: to_number(Some(&f("extOut"))) as u8,
                targets,
                devices,
                ctx,
                // Its MIDI clips' envelopes in place of its own while they play (keys as the
                // track names its devices now; plug-ins' as saved: song.js envMidi, laneMidi).
                automation: played_mixer(mixer_auto.as_ref(), &env_resolved, tm.as_ref()),
                dev_automation: if frozen {
                    Vec::new()
                } else {
                    played_keys(&automation, &env_resolved, tm.as_ref(), |k| {
                        dev::dev_of_key(k).is_some()
                    })
                },
                plug_automation: played_keys(&automation, env_saved, tm.as_ref(), |k| {
                    plug_of(k).is_some()
                }),
                chain_plugins,
                plugins: if frozen { Vec::new() } else { plugins_of(s) },
                group: o.is_some_and(|o| o.group),
                instrument_track: o.is_some_and(|o| o.inst_track()),
            });
        }
        out
    }

    /// A lane past the song's tracks the last sync still sent a track to: back to a new
    /// track's settings (song.js goneLanes).
    fn plain(lane: usize) -> TrackView {
        TrackView {
            lane,
            gain: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            active: true,
            delay: 0,
            sends: vec![0.0; RETURNS],
            sends_pre: vec![false; RETURNS],
            sends_only: false,
            route: RouteKey::none(),
            monitor: "auto".into(),
            ext_out: 0,
            targets: Vec::new(),
            devices: base_devices(),
            ctx: DevCtx::default(),
            automation: Vec::new(),
            dev_automation: Vec::new(),
            plugins: Vec::new(),
            plug_automation: Vec::new(),
            chain_plugins: Vec::new(),
            group: false,
            instrument_track: false,
        }
    }

    /// engine.js track: fader, pan, mute, solo, activation and Track Delay, only what changed.
    fn send_track(&mut self, sink: &mut dyn Sink, lane: usize, t: &TrackSent) {
        let was = self.track_sent.get(&lane);
        if was.map(|w| w.gain) != Some(t.gain) {
            sink.send(EngineMsg::Gain {
                track: lane,
                gain: t.gain,
            });
        }
        if was.map(|w| w.pan) != Some(t.pan) {
            sink.send(EngineMsg::Pan {
                track: lane,
                pan: t.pan,
            });
        }
        if was.map(|w| w.mute) != Some(t.mute) {
            sink.send(EngineMsg::Mute {
                track: lane,
                on: t.mute,
            });
        }
        if was.map(|w| w.solo) != Some(t.solo) {
            sink.send(EngineMsg::Solo {
                track: lane,
                on: t.solo,
            });
        }
        if was.is_none_or(|w| w.on) != t.on {
            sink.send(EngineMsg::Active {
                track: lane,
                on: t.on,
            });
        }
        if was.is_some_and(|w| w.only) != t.only {
            sink.send(EngineMsg::SendsOnly {
                track: lane,
                on: t.only,
            });
        }
        if was.map_or(0, |w| w.delay) != t.delay {
            sink.send(EngineMsg::TrackDelay {
                track: lane,
                frames: t.delay,
            });
        }
        self.track_sent.insert(lane, t.clone());
    }

    fn send_sends(&mut self, sink: &mut dyn Sink, lane: usize, sends: &[f32], pre: &[bool]) {
        let now = (sends.to_vec(), pre.to_vec());
        if self.sends_sent.get(&lane) != Some(&now) {
            sink.send(EngineMsg::Sends {
                track: lane,
                sends: now.0.clone(),
                sends_pre: now.1.clone(),
            });
            self.sends_sent.insert(lane, now);
        }
    }

    /// One owner's automation brought in line (song.js syncRest's loop over targets): an
    /// envelope sent when it changed, taken off when it went. Sending one makes the lane's own
    /// settings go again at the next sync (engine.js automation).
    fn send_automation(
        &mut self,
        sink: &mut dyn Sink,
        lane: usize,
        auto: &[(usize, Vec<[f64; 3]>)],
    ) {
        // An envelope overridden by hand isn't played (taken off, its fader's own value back).
        let kept: Vec<(usize, Vec<[f64; 3]>)>;
        let auto = if self.overridden.iter().any(|(l, _)| *l == lane) {
            kept = auto
                .iter()
                .filter(|(p, _)| !self.overridden.contains(&(lane, *p)))
                .cloned()
                .collect();
            &kept[..]
        } else {
            auto
        };
        // Mixer envelopes and devices' are brought in line apart (devices' after the devices).
        let _ = self.send_envelopes(sink, lane, auto, false);
    }

    /// The envelopes of one owner's mixer (`units` false) or devices (true) brought in line.
    fn send_envelopes(
        &mut self,
        sink: &mut dyn Sink,
        lane: usize,
        auto: &[(usize, Vec<[f64; 3]>)],
        units: bool,
    ) -> bool {
        let mut changed = false;
        let mut params: Vec<usize> = self
            .auto_placed
            .keys()
            .filter(|(l, p)| *l == lane && (*p >= dev::UNIT_PARAMS_AT) == units)
            .map(|(_, p)| *p)
            .collect();
        params.extend(auto.iter().map(|(p, _)| *p));
        params.sort_unstable();
        params.dedup();
        for param in params {
            let points = auto
                .iter()
                .find(|(p, _)| *p == param)
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            let was = self.auto_placed.get(&(lane, param));
            if was.map_or(points.is_empty(), |w| *w == points) {
                continue;
            }
            if points.is_empty() {
                self.auto_placed.remove(&(lane, param));
            } else {
                self.auto_placed.insert((lane, param), points.clone());
            }
            changed = true;
            if units {
                // The devices' numbers go again (the caller sends them after).
                self.devices_sent.remove(&lane);
                sink.send(EngineMsg::Automation {
                    track: lane,
                    param,
                    points,
                });
                continue;
            }
            self.track_sent.remove(&lane);
            self.sends_sent.remove(&lane);
            if lane == MASTER_TRACK {
                self.master_gain = None;
            }
            // A return's own settings go again too.
            if let Some(r) = lane
                .checked_sub(RETURN_LANE)
                .and_then(|i| self.return_sent.get_mut(i))
            {
                r.gain = f32::NAN;
            }
            sink.send(EngineMsg::Automation {
                track: lane,
                param,
                points,
            });
        }
        changed
    }

    /// engine.js devices: an owner's device chain, sent when its message changed.
    fn send_devices(&mut self, sink: &mut dyn Sink, lane: usize, devices: &[Value], ctx: &DevCtx) {
        let slots = self.slots.entry(lane).or_default();
        let body = dev::devices_message(devices, slots, &mut self.probes, ctx);
        let key = body.to_string();
        if self.devices_sent.get(&lane).map(|k| &k.0) == Some(&key) {
            return;
        }
        let fresh = dev::devices_message(
            devices,
            &mut DeviceSlots::default(),
            &mut Probes::default(),
            ctx,
        );
        self.devices_sent.insert(lane, (key, fresh.to_string()));
        self.devices_in
            .insert(lane, (devices.to_vec(), ctx.clone()));
        self.send_patches(sink, crate::pd::patch_texts(devices));
        let mut m = serde_json::json!({ "type": "devices", "track": lane });
        if let (Some(o), serde_json::Value::Object(b)) = (m.as_object_mut(), body) {
            o.extend(b);
        }
        sink.send(EngineMsg::json(m, Vec::new()));
    }

    /// The devices' parameters' envelopes of an owner (song.js autoTargets' device keys, by
    /// their engine slots): after its devices are in the engine; those whose device or slot
    /// went are taken off (dropStaleUnits). One that changed leaves its parameter where the
    /// envelope had it, so the devices' numbers go again right after.
    fn send_unit_automation(
        &mut self,
        sink: &mut dyn Sink,
        lane: usize,
        auto: &[(String, Vec<[f64; 3]>)],
        devices: &[Value],
        ctx: &DevCtx,
    ) {
        let slots = self.slots.get(&lane);
        let muted = &self.plug_overridden;
        let list: Vec<(usize, Vec<[f64; 3]>)> = auto
            .iter()
            // Overridden by hand or being written over: taken off (song.js autoMuted).
            .filter(|(k, _)| !muted.contains(&(lane, k.clone())))
            .filter_map(|(k, pts)| {
                let (id, field) = dev::dev_of_key(k)?;
                let slot = slots.and_then(|s| s.slot(&id));
                let p = dev::unit_param(slot, dev::kind_of_id(&id), &field)?;
                Some((p, pts.clone()))
            })
            .collect();
        if self.send_envelopes(sink, lane, &list, true) {
            self.send_devices(sink, lane, devices, ctx);
        }
    }

    /// song.js syncRest's plug-in parameters (the desktop): each envelope sent when it changed,
    /// taken off when it went.
    fn send_plugin_automation(
        &mut self,
        sink: &mut dyn Sink,
        lane: usize,
        auto: &[(String, Vec<[f64; 3]>)],
    ) {
        let mut keys: Vec<String> = self
            .plug_auto_placed
            .keys()
            .filter(|(l, _)| *l == lane)
            .map(|(_, k)| k.clone())
            .collect();
        for (k, _) in auto {
            if !keys.contains(k) {
                keys.push(k.clone());
            }
        }
        keys.sort();
        for k in keys {
            let Some((slot, id)) = plug_of(&k) else {
                continue;
            };
            // Overridden by hand or being written over: taken off (song.js autoMuted).
            let muted = self.plug_overridden.contains(&(lane, k.clone()));
            let points = auto
                .iter()
                .find(|(x, _)| *x == k && !muted)
                .map(|(_, p)| p.clone())
                .unwrap_or_default();
            let placed = (lane, k);
            if self
                .plug_auto_placed
                .get(&placed)
                .map_or(points.is_empty(), |w| *w == points)
            {
                continue;
            }
            if points.is_empty() {
                self.plug_auto_placed.remove(&placed);
            } else {
                self.plug_auto_placed.insert(placed, points.clone());
            }
            sink.send(EngineMsg::json(
                serde_json::json!({ "type": "pluginauto", "track": lane, "slot": slot, "id": id, "points": points }),
                vec![],
            ));
        }
    }

    /// song.js syncIrs: each Hybrid Reverb of an owner that plays an impulse response of the
    /// song's own (`space` "user", its `ir` a recording of the song) given it by its engine
    /// slot (engine.js deviceIrs: sent when it changed).
    fn sync_irs(&mut self, song: &Song, sink: &mut dyn Sink, lane: usize, devices: &[Value]) {
        let mut irs = HashMap::new();
        for d in dev::flat_devices(devices) {
            if d.get("kind").and_then(Value::as_str) != Some("hybrid")
                || d.get("space").and_then(Value::as_str) != Some("user")
            {
                continue;
            }
            let Some(ir) = d
                .get("ir")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let id = d.get("id").and_then(Value::as_str).unwrap_or("");
            let Some(slot) = self.slots.get(&lane).and_then(|s| s.slot(id)) else {
                continue;
            };
            match self.media(song, sink, ir) {
                Ok(sample) => {
                    irs.insert(slot, sample);
                }
                Err(why) => self
                    .skipped
                    .push(format!("a Hybrid Reverb's impulse response: {why}")),
            }
        }
        let was = self.irs_sent.get(&lane);
        let mut list: Vec<(usize, SampleId)> = irs
            .iter()
            .filter(|(k, v)| was.and_then(|w| w.get(k)) != Some(v))
            .map(|(k, v)| (*k, *v))
            .collect();
        list.sort_unstable();
        for (slot, sample) in list {
            sink.send(EngineMsg::json(
                serde_json::json!({ "type": "deviceir", "track": lane, "slot": slot, "sample": sample }),
                vec![sample],
            ));
        }
        if irs.is_empty() {
            self.irs_sent.remove(&lane);
        } else {
            self.irs_sent.insert(lane, irs);
        }
    }

    /// native.js sendPatches: the patches `texts` that the engine doesn't have yet, ahead of the
    /// devices and instruments that name them (the desktop; the browser's Pd is the page's own,
    /// so there they are listed as skipped).
    fn send_patches(&mut self, sink: &mut dyn Sink, texts: Vec<String>) {
        if texts.is_empty() {
            return;
        }
        if !sink.native() {
            self.skipped.push("Pd patches (desktop only)".into());
            return;
        }
        for text in texts {
            if self.pd_sent.insert(crate::pd::pd_hash(&text)) {
                sink.send(EngineMsg::json(
                    serde_json::json!({ "type": "pdpatch", "text": text }),
                    vec![],
                ));
            }
        }
    }

    /// song.js syncInstruments and syncTarget: a track's instruments, each on its lane, with
    /// their settings and samples; chain lanes it no longer plays let go of theirs.
    fn sync_instruments(&mut self, song: &Song, sink: &mut dyn Sink, t: &TrackView) {
        let mut out: Vec<EngineMsg> = Vec::new();
        if t.targets.is_empty() {
            out.extend(
                self.inst
                    .instrument(t.lane, None, "synth")
                    .map(|m| EngineMsg::json(m, vec![])),
            );
        }
        let mut lanes = Vec::new();
        let bpm = num(
            ripple_song::time::tempo_of(song.room().get("tempo")).get("bpm"),
            120.0,
        );
        for x in &t.targets {
            lanes.push(x.lane);
            if x.off {
                out.extend(
                    self.inst
                        .instrument(x.lane, None, "synth")
                        .map(|m| EngineMsg::json(m, vec![])),
                );
                continue;
            }
            out.extend(
                self.inst
                    .instrument(x.lane, Some(&x.synth), &x.kind)
                    .map(|m| EngineMsg::json(m, vec![])),
            );
            self.sync_target(song, sink, x, bpm, &mut out);
        }
        let was = self
            .inst
            .chain_lanes
            .get(&t.lane)
            .cloned()
            .unwrap_or_default();
        for l in was {
            if !lanes.contains(&l) {
                out.extend(
                    self.inst
                        .instrument(l, None, "synth")
                        .map(|m| EngineMsg::json(m, vec![])),
                );
            }
        }
        self.inst
            .chain_lanes
            .insert(t.lane, lanes.into_iter().filter(|&l| l != t.lane).collect());
        for m in out {
            sink.send(m);
        }
    }

    /// The engine's sample for a media id of the song (none: no such file, or none named).
    fn media_of(
        &mut self,
        song: &Song,
        sink: &mut dyn Sink,
        id: Option<&Value>,
    ) -> Option<SampleId> {
        let id = id.and_then(Value::as_str).filter(|s| !s.is_empty())?;
        match self.media(song, sink, id) {
            Ok(s) => Some(s),
            Err(why) => {
                self.skipped.push(why);
                None
            }
        }
    }

    /// A wavetable WAV's cycles as written (its first channel), handed over once.
    fn wavetable_media(&mut self, song: &Song, sink: &mut dyn Sink, id: &str) -> Option<SampleId> {
        let key = format!("wt:{id}");
        self.used_media.insert(key.clone());
        if let Some(m) = self.media.get(&key) {
            return m.clone().ok();
        }
        let f = song.files().get(id)?;
        let got = f
            .get("data")
            .and_then(Value::as_str)
            .and_then(media::base64)
            .and_then(|b| media::decode(&b, "audio/wav").ok())
            .map(|a| {
                sink.add_sample(Audio {
                    right: a.left.clone(),
                    left: a.left,
                })
            })
            .ok_or_else(|| format!("the wavetable {id} can't be read"));
        self.media.insert(key, got.clone());
        got.ok()
    }

    fn sync_target(
        &mut self,
        song: &Song,
        sink: &mut dyn Sink,
        x: &Target,
        bpm: f64,
        out: &mut Vec<EngineMsg>,
    ) {
        let lane = x.lane;
        let s = &x.settings;
        let one = |m: Option<serde_json::Value>, samples: Vec<SampleId>| {
            m.map(|m| EngineMsg::json(m, samples))
        };
        match x.kind.as_str() {
            "sampler" => {
                let a = self.media_of(song, sink, s.get("media"));
                out.extend(one(
                    self.inst.sampled("sampler", lane, None, a, s),
                    a.into_iter().collect(),
                ));
                let zones = s
                    .get("zones")
                    .and_then(Value::as_arr)
                    .cloned()
                    .unwrap_or_default();
                for i in 0..inst::ZONES {
                    let z = zones.get(i);
                    let za = z.and_then(|z| self.media_of(song, sink, z.get("media")));
                    let settings = z.cloned().unwrap_or(Value::Null);
                    out.extend(one(
                        self.inst.sampled("zone", lane, Some(i), za, &settings),
                        za.into_iter().collect(),
                    ));
                }
                let floats = inst::simpler_floats(s, bpm);
                out.extend(one(self.inst.synth3(lane, "simpler", 1, floats), vec![]));
            }
            "drums" => {
                for (i, p) in x.pads.iter().enumerate() {
                    let a = self.media_of(song, sink, p.get("media"));
                    out.extend(one(
                        self.inst.sampled("pad", lane, Some(i), a, p),
                        a.into_iter().collect(),
                    ));
                }
            }
            "wavetable" => {
                let mut ids = Vec::new();
                for o in s
                    .get("osc")
                    .and_then(Value::as_arr)
                    .cloned()
                    .unwrap_or_default()
                {
                    let user = o.get("table").and_then(Value::as_str) == Some("user");
                    let m = o
                        .get("media")
                        .and_then(Value::as_str)
                        .filter(|m| !m.is_empty());
                    ids.push(match (user, m) {
                        (true, Some(m)) => self.wavetable_media(song, sink, m),
                        _ => None,
                    });
                }
                let tables = inst::wavetable_tables(s, &ids);
                let samples = ids.iter().flatten().copied().collect();
                out.extend(one(
                    self.inst.wavetable(lane, inst::wavetable_floats(s), tables),
                    samples,
                ));
            }
            "drift" => out.extend(one(
                self.inst.synth2(lane, "drift", inst::drift_floats(s)),
                vec![],
            )),
            "fm" => out.extend(one(
                self.inst.synth2(lane, "fm", inst::fm_floats(s)),
                vec![],
            )),
            "synth" => {}
            // engine.js synth3: its patch first, then its numbers (the patch's, its parameters').
            "pdInstrument" => {
                self.send_patches(
                    sink,
                    vec![crate::pd::patch_source(s.get("patch"))]
                        .into_iter()
                        .filter(|t| !t.is_empty())
                        .collect(),
                );
                let mut f = crate::pd::hash_floats(s.get("patch")).to_vec();
                f.extend((1..=16).map(|i| num(s.get(&format!("p{i}")), 0.0)));
                let code = crate::registry::data()
                    .instrument("pdInstrument")
                    .map_or(15, |i| i.code);
                out.extend(one(self.inst.synth3(lane, "pdInstrument", code, f), vec![]));
            }
            k => {
                let Some(i) = crate::registry::data().instrument(k).cloned() else {
                    self.skipped.push(format!("the instrument {k}"));
                    return;
                };
                if !i.synth3 {
                    return;
                }
                // External Instrument's numbers: its MIDI output's and channels' (its holder
                // device adds its key, devices.rs).
                if k == "externalInstrument" {
                    let f = crate::external::external_instrument_floats(s, None);
                    out.extend(one(self.inst.synth3(lane, k, i.code, f), vec![]));
                    return;
                }
                if i.custom {
                    self.skipped.push(format!("the {k} instrument"));
                }
                if i.media {
                    let a = self.media_of(song, sink, s.get("media"));
                    out.extend(one(
                        self.inst.inst_sample(lane, i.code, a),
                        a.into_iter().collect(),
                    ));
                }
                if let Some(f) = inst::synth3_floats(k, s) {
                    out.extend(one(self.inst.synth3(lane, k, i.code, f), vec![]));
                }
            }
        }
    }

    /// engine.js masterFx: the master's fixed chain (sent when it changed), then its devices
    /// (masterDevices) and their envelopes.
    fn sync_master_fx(&mut self, o: &ripple_song::devices::SongOwners, sink: &mut dyn Sink) {
        let devices = &o.master.devices;
        let first = |k: &str| {
            devices
                .iter()
                .find(|d| d.get("kind").and_then(Value::as_str) == Some(k))
        };
        let reg = crate::registry::data();
        let settings = |k: &str, v: Option<&Value>| {
            crate::registry::merged(
                &reg.kind(k)
                    .map(|k| k.defaults.clone())
                    .unwrap_or(Value::Null),
                v,
            )
        };
        let off = |mut v: Value| {
            if let Value::Obj(o) = &mut v {
                o.insert("on", false);
            }
            v
        };
        let saved = &o.master_saved;
        let eq = match first("eq") {
            Some(d) => settings("eq", Some(d)),
            None => off(settings("eq", saved.get("eq"))),
        };
        let mut glue = settings("comp", None);
        for (k, v) in [
            ("threshold", -12.0),
            ("ratio", 2.0),
            ("attack", 10.0),
            ("release", 200.0),
            ("knee", 6.0),
            ("makeup", 0.0),
        ] {
            if let Value::Obj(g) = &mut glue {
                g.insert(k, v);
            }
        }
        let comp = match first("comp") {
            Some(d) => settings("comp", Some(d)),
            None => off(crate::registry::merged(&glue, saved.get("comp"))),
        };
        let limiter = match first("limiter") {
            Some(d) => limiter_of(Some(d)),
            None => off(limiter_of(saved.get("limiter"))),
        };
        let parse =
            |v: &Value| serde_json::from_str::<serde_json::Value>(&v.to_json()).unwrap_or_default();
        let m = serde_json::json!({ "type": "masterfx", "eq": parse(&eq), "comp": parse(&comp), "limiter": parse(&limiter) });
        let key = m.to_string();
        if self.master_fx.as_ref() != Some(&key) {
            self.master_fx = Some(key);
            sink.send(EngineMsg::json(m, vec![]));
        }
        let auto = ripple_song::automation::automation_of(saved.get("automation"));
        let ctx = DevCtx::of(&auto, None);
        self.send_devices(sink, MASTER_TRACK, devices, &ctx);
        self.send_unit_automation(sink, MASTER_TRACK, &device_automation(&auto), devices, &ctx);
    }

    fn send_route(sink: &mut dyn Sink, lane: usize, r: Option<&RouteKey>) {
        let none = RouteKey::none();
        let r = r.unwrap_or(&none);
        sink.send(EngineMsg::Output {
            track: lane,
            output: r.output,
        });
        sink.send(EngineMsg::Route {
            track: lane,
            from: r.from,
            tap: r.tap,
            midi_from: r.midi_from,
            midi_to: r.midi_to,
            side: r.side,
            keys: r.keys.clone(),
            key_taps: r.key_taps.clone(),
        });
    }

    /// Everything compared (song.js syncNow + syncRest).
    pub fn sync_all(&mut self, song: &Song, sink: &mut dyn Sink) {
        self.skipped.clear();
        self.used_media.clear();
        let room = song.room();
        // The tempo first: a keep-beat change moves the playhead before anything else.
        self.send_timing(song, sink);
        // Audio clips (those of the tracks an ARA plug-in plays go to it instead: syncNow).
        let ara_before = self.ara_now(song, sink.native());
        let mut clips = self.audio_clips(song, None);
        if !ara_before.is_empty() {
            clips.retain(|c| !ara_before.contains_key(&c.lane));
        }
        let mut seen = HashSet::new();
        self.place_clips(song, &clips, &mut seen, sink);
        let gone: Vec<String> = self
            .placed
            .keys()
            .filter(|id| !seen.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            self.remove_clip(&id, sink);
        }
        // MIDI clips.
        let tempo = ripple_song::time::tempo_of(room.get("tempo"));
        let steady = !tempo.has("points") && !tempo.has("sigs");
        let bpm = num(tempo.get("bpm"), 120.0);
        let tm = TempoMap::of_room(room.as_obj().unwrap_or(&Obj::new()));
        let mut seen_midi = HashSet::new();
        self.env_clips.clear();
        let raw = room
            .get("midi")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        // None of a frozen track's, or a frozen group's tracks' (song.js playedMidiClips).
        let away = ripple_song::frozen::frozen_away(room);
        for c in raw.iter().filter(|c| truthy(c.get("id"))) {
            let mut c = lite::norm_midi(c);
            if away.contains(&(num(c.get("lane"), 0.0).max(0.0) as usize)) {
                continue;
            }
            // Its envelopes play in place of its track's automation while it plays (song.js
            // syncRest: arrange.js playedAutomation, worked out with the track's devices).
            if let Some(e) = c
                .get("envelopes")
                .and_then(Value::as_obj)
                .filter(|e| !e.is_empty())
            {
                let lane = num(c.get("lane"), 0.0).max(0.0) as usize;
                self.env_clips.entry(lane).or_default().push(EnvClip {
                    at: num(c.get("at"), 0.0),
                    len: num(c.get("len"), 2.0),
                    beat_offset: num(c.get("offset"), 0.0),
                    env_loop: num(c.get("envLoop"), 0.0),
                    envelopes: e.clone(),
                });
            }
            // A groove moves the notes (in beats) as the clip plays (lite.js midiView,
            // groove.js playedNotes: ripple-song's groove arithmetic).
            if let Some(Value::Str(gid)) = c.get("groove").cloned() {
                if let Some((amount, gr)) = ripple_song::groove::find(room.get("groove"), &gid) {
                    let notes: Vec<Value> = c
                        .get("notes")
                        .and_then(Value::as_arr)
                        .cloned()
                        .unwrap_or_default();
                    let b0 = tm.beat_at(num(c.get("at"), 0.0)) - num(c.get("offset"), 0.0);
                    c.insert(
                        "notes",
                        Value::Arr(ripple_song::groove::apply_notes(&notes, &gr, amount, b0)),
                    );
                }
            }
            let (id, lane, at, len, notes, controls) = midi_clip(&c, &tm, steady.then_some(bpm));
            seen_midi.insert(id.clone());
            let n = self.number(&id);
            let key = (len, notes, controls);
            match self.midi_placed.get(&id) {
                Some(w) if w.key == key && w.lane == lane => {
                    if w.at != at {
                        sink.send(EngineMsg::MidiMove {
                            track: lane,
                            clip: n,
                            start: at,
                        });
                    }
                }
                was => {
                    if let Some(w) = was {
                        sink.send(EngineMsg::MidiRemove {
                            track: w.lane,
                            clip: n,
                        });
                    }
                    sink.send(EngineMsg::Midi {
                        track: lane,
                        clip: n,
                        start: at,
                        len,
                        notes: key.1.clone(),
                        controls: key.2.clone(),
                    });
                }
            }
            self.midi_placed.insert(id, MidiPlaced { lane, key, at });
        }
        let gone: Vec<String> = self
            .midi_placed
            .keys()
            .filter(|id| !seen_midi.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            let w = self.midi_placed.remove(&id).unwrap();
            let n = self.number(&id);
            sink.send(EngineMsg::MidiRemove {
                track: w.lane,
                clip: n,
            });
        }
        // Tracks, and the lanes past them a sync still sent a track to.
        crate::registry::install();
        let owners = match ripple_song::devices::song_owners(song) {
            Ok(o) => Some(o),
            Err(e) => {
                self.skipped.push(format!("the devices: {}", e.0));
                None
            }
        };
        let mut tracks = self.tracks(song, owners.as_ref().map_or(&[], |o| &o.tracks[..]));
        let count = tracks.len();
        let was = std::mem::replace(&mut self.lanes_synced, count);
        tracks.extend((count..was).map(Self::plain));
        // Routes: those that changed are first cleared, then all set, so a swap of two groups
        // never looks like a loop to the engine half way.
        let changed: Vec<usize> = tracks
            .iter()
            .filter(|t| self.route_placed.get(&t.lane) != Some(&t.route))
            .map(|t| t.lane)
            .collect();
        for &l in &changed {
            Self::send_route(sink, l, None);
        }
        for &l in &changed {
            let r = tracks.iter().find(|t| t.lane == l).unwrap().route.clone();
            Self::send_route(sink, l, Some(&r));
            self.route_placed.insert(l, r);
        }
        let native = sink.native();
        for t in &tracks {
            if native && self.ext_placed.get(&t.lane).copied().unwrap_or(0) != t.ext_out {
                sink.send(EngineMsg::ExtOut {
                    track: t.lane,
                    pair: t.ext_out,
                });
                self.ext_placed.insert(t.lane, t.ext_out);
            }
            if self.monitor_placed.get(&t.lane) != Some(&t.monitor) {
                sink.send(EngineMsg::Monitor {
                    track: t.lane,
                    mode: t.monitor.clone(),
                });
                self.monitor_placed.insert(t.lane, t.monitor.clone());
            }
        }
        for t in &tracks {
            let sent = TrackSent {
                gain: t.gain,
                pan: t.pan,
                mute: t.mute,
                solo: t.solo,
                on: t.active,
                delay: t.delay,
                only: t.sends_only,
            };
            // Automation first: an envelope sent (or taken off) leaves the engine's fader
            // where the envelope had it, so the track's own settings go again right after.
            self.send_automation(sink, t.lane, &t.automation);
            self.send_track(sink, t.lane, &sent);
            self.send_sends(sink, t.lane, &t.sends, &t.sends_pre);
            self.send_devices(sink, t.lane, &t.devices, &t.ctx);
            self.sync_irs(song, sink, t.lane, &t.devices);
            self.sync_instruments(song, sink, t);
            self.send_unit_automation(sink, t.lane, &t.dev_automation, &t.devices, &t.ctx);
            if native {
                self.send_plugin_automation(sink, t.lane, &t.plug_automation);
            }
        }
        // The lanes past the song are as a new track's now: forgotten, as a fresh engine's.
        if was > count {
            let gone = |l: &usize| *l >= count && *l < RETURN_LANE;
            self.track_sent.retain(|l, _| !gone(l));
            self.sends_sent.retain(|l, _| !gone(l));
            self.route_placed.retain(|l, _| !gone(l));
            self.monitor_placed.retain(|l, _| !gone(l));
            self.ext_placed.retain(|l, _| !gone(l));
            self.inst.forget_from(count);
            self.slots.retain(|l, _| !gone(l));
            self.devices_sent.retain(|l, _| !gone(l));
            self.devices_in.retain(|l, _| !gone(l));
            self.slot_table.retain(|l, _| !gone(l));
            self.auto_placed.retain(|(l, _), _| !gone(l));
            self.plug_auto_placed.retain(|(l, _), _| !gone(l));
            self.irs_sent.retain(|l, _| !gone(l));
        }
        if native {
            self.send_ara_archives(sink);
            self.sync_plugins(&tracks, sink);
        } else if tracks
            .iter()
            .any(|t| !t.plugins.is_empty() || !t.chain_plugins.is_empty())
        {
            self.skipped.push("VST3 plug-ins (desktop only)".into());
        }
        // Returns.
        self.sync_returns(room, owners.as_ref().map_or(&[], |o| &o.returns[..]), sink);
        // The master.
        let m = room.get("master");
        let gain = clamp(num(m.and_then(|m| m.get("gain")), 1.0), 0.0, 4.0) as f32;
        let auto = mixer_automation(m.and_then(|m| m.get("automation")), true);
        self.send_automation(sink, MASTER_TRACK, &auto);
        if self.master_gain != Some(gain) {
            sink.send(EngineMsg::Master { gain });
            self.master_gain = Some(gain);
        }
        if let Some(o) = &owners {
            self.sync_master_fx(o, sink);
            // The returns' and the master's Hybrid Reverbs' impulse responses (song.js syncRest).
            for (i, r) in o.returns.iter().enumerate().take(self.return_sent.len()) {
                self.sync_irs(song, sink, RETURN_LANE + i, &r.devices);
            }
            self.sync_irs(song, sink, MASTER_TRACK, &o.master.devices);
        }
        // (+ 0.0: a -0 is the 0 a fresh sync remembers.)
        let xf = clamp(num(m.and_then(|m| m.get("crossfader")), 0.0), -1.0, 1.0) as f32 + 0.0;
        if self.crossfader != Some(xf) {
            sink.send(EngineMsg::Crossfader { pos: xf });
            self.crossfader = Some(xf);
        }
        // The loop and the punch.
        let l = ripple_song::time::loop_of(room.as_obj().unwrap_or(&Obj::new()));
        let (start, end) = (num(l.get("start"), 0.0), num(l.get("end"), 0.0));
        let lp = if truthy(l.get("on")) {
            (frames(start), frames(end))
        } else {
            (0, 0)
        };
        if self.loop_sent != Some(lp) || std::mem::take(&mut self.resend_transport) {
            sink.send(EngineMsg::Loop {
                start: lp.0,
                end: lp.1,
            });
            self.loop_sent = Some(lp);
        }
        let punch = (
            if truthy(l.get("punchIn")) {
                frames(start) as i64
            } else {
                -1
            },
            if truthy(l.get("punchOut")) && end > start {
                frames(end) as i64
            } else {
                -1
            },
        );
        if self.punch_sent != Some(punch) {
            sink.send(EngineMsg::Punch {
                start: punch.0,
                end: punch.1,
            });
            self.punch_sent = Some(punch);
        }
        self.sync_slots(song, &tracks, sink);
        // ARA (desktop): the clips of the tracks its plug-ins play, to them; when those tracks
        // changed, the clips go again (song.js syncAra's sync).
        let ara_moved = native && self.sync_ara(song, sink, &ara_before);
        self.free_unused(sink);
        self.skipped.sort();
        self.skipped.dedup();
        if ara_moved && !self.ara_again {
            self.ara_again = true;
            self.sync_all(song, sink);
            self.ara_again = false;
        }
    }

    /// The tracks whose clips an ARA plug-in plays now (ara.js araLanes; none off the desktop).
    fn ara_now(
        &self,
        song: &Song,
        native: bool,
    ) -> std::collections::BTreeMap<usize, (i32, String)> {
        if !native || self.plugin_ara.is_empty() {
            return Default::default();
        }
        let room = song.room();
        let saved = lite::saved_tracks(room);
        let tracks: Vec<(usize, bool, Vec<i32>)> = (0..track_count(song))
            .map(|lane| {
                let s = saved.get(&lane).copied();
                let slots = plugins_of(s).iter().map(|p| p.slot).collect();
                (lane, ripple_song::frozen::is_frozen(s), slots)
            })
            .collect();
        crate::ara::ara_lanes(&tracks, &self.plugin_ara)
    }

    /// The song's ARA archives (room.ara, read from its project's ARA folder by the client:
    /// [`SongSync::load_ara`]) to the engine, before its plug-ins load (song.js loadAra).
    fn send_ara_archives(&mut self, sink: &mut dyn Sink) {
        for (factory, archive, data) in std::mem::take(&mut self.ara_pending) {
            sink.send(EngineMsg::json(
                serde_json::json!({ "type": "araload", "factory": factory, "archive": archive, "data": data }),
                vec![],
            ));
        }
    }

    /// An archive of the song's for factory `factory`'s ARA document, restored when its
    /// plug-in's clips are there: sent before the plug-ins at the next sync (desktop).
    pub fn load_ara(&mut self, factory: &str, archive: &str, bytes: &[u8]) {
        self.ara_pending.push((
            factory.to_string(),
            archive.to_string(),
            crate::ara::base64(bytes),
        ));
    }

    /// The tracks an ARA plug-in plays and the plug-in in each (lane → slot): a UI marks them.
    pub fn ara_lanes(&self, song: &Song) -> Vec<(usize, i32)> {
        self.ara_now(song, true)
            .into_iter()
            .map(|(l, (s, _))| (l, s))
            .collect()
    }

    /// song.js syncAra: the `ara` message (the ARA lanes' clips, each with its recording's
    /// audio, and the tempo) when it changed. Whether the ARA lanes differ from `before`.
    fn sync_ara(
        &mut self,
        song: &Song,
        sink: &mut dyn Sink,
        before: &std::collections::BTreeMap<usize, (i32, String)>,
    ) -> bool {
        let lanes = self.ara_now(song, true);
        let clips: Vec<AudioClip> = if lanes.is_empty() {
            Vec::new()
        } else {
            self.audio_clips(song, None)
                .into_iter()
                .filter(|c| lanes.contains_key(&c.lane))
                .collect()
        };
        let mut samples = HashMap::new();
        let mut names = HashMap::new();
        for c in &clips {
            if samples.contains_key(&c.media) {
                continue;
            }
            if let Ok(s) = self.media(song, sink, &c.media) {
                samples.insert(c.media.clone(), s);
            }
            names.insert(c.media.clone(), c.name.clone());
        }
        let list: Vec<crate::ara::AraClip> = clips
            .iter()
            .map(|c| crate::ara::AraClip {
                id: c.id.clone(),
                name: c.name.clone(),
                media: c.media.clone(),
                lane: c.lane,
                at: c.at,
                len: c.len,
                src: c.src.unwrap_or([c.offset, c.offset + c.len]),
            })
            .collect();
        let saved = lite::saved_tracks(song.room());
        let tracks: Vec<(usize, String, String)> = lanes
            .keys()
            .map(|&l| {
                let s = saved.get(&l).copied();
                let text = |k: &str| match field_of(s, l, k) {
                    Value::Str(x) => x,
                    _ => String::new(),
                };
                (l, text("name"), text("color"))
            })
            .collect();
        let tempo = ripple_song::time::tempo_of(song.room().get("tempo"));
        let m = serde_json::json!({
            "type": "ara",
            "tracks": crate::ara::ara_tracks(&tracks, &list, &lanes, &samples, &names),
            "bpm": num(tempo.get("bpm"), 120.0),
            "beats": num(tempo.get("beats"), 4.0).max(1.0) as u32,
            "unit": crate::ara::meter_unit(num(tempo.get("unit"), 4.0)) as u32,
        });
        let key = m.to_string();
        if self.ara_key.as_ref() != Some(&key) {
            self.ara_key = Some(key);
            let used: Vec<SampleId> = samples.values().copied().collect();
            sink.send(EngineMsg::json(m, used));
        }
        lanes.keys().ne(before.keys())
    }

    /// engine.js returns: each return that changed sent as the track it is (lane
    /// `RETURN_LANE + r`); one taken away muted.
    fn sync_returns(
        &mut self,
        room: &Value,
        owners: &[ripple_song::devices::Owner],
        sink: &mut dyn Sink,
    ) {
        let saved: Vec<Value> = match room.get("returns") {
            Some(Value::Arr(a)) => a.iter().take(RETURNS).cloned().collect(),
            _ => vec![Value::Obj(Obj::new()), Value::Obj(Obj::new())],
        };
        let list: Vec<ReturnView> = saved
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let f = |k: &str| field_of(Some(x), 0, k);
                let mut sends = f32s(&f("sends"));
                for (j, v) in sends.iter_mut().enumerate() {
                    if j <= i {
                        *v = 0.0;
                    }
                }
                ReturnView {
                    lane: RETURN_LANE + i,
                    gain: to_number(Some(&f("gain"))) as f32,
                    pan: to_number(Some(&f("pan"))) as f32,
                    mute: truthy(x.get("mute")),
                    solo: truthy(x.get("solo")),
                    delay: delay_frames(Some(x)),
                    sends,
                    sends_pre: bools(&f("sendsPre")),
                    side: side_of(&f("xfade")),
                    ext_out: to_number(Some(&f("extOut"))) as u8,
                    automation: mixer_automation(x.get("automation"), false),
                }
            })
            .collect();
        let native = sink.native();
        for (i, r) in list.iter().enumerate() {
            self.send_automation(sink, r.lane, &r.automation);
            if self.return_sent.get(i) != Some(r) {
                let t = TrackSent {
                    gain: r.gain,
                    pan: r.pan,
                    mute: r.mute,
                    solo: r.solo,
                    on: true,
                    delay: r.delay,
                    only: false,
                };
                self.send_track(sink, r.lane, &t);
                self.send_sends(sink, r.lane, &r.sends, &r.sends_pre);
                sink.send(EngineMsg::Side {
                    track: r.lane,
                    side: r.side,
                });
                if native && self.ext_placed.get(&r.lane).copied().unwrap_or(0) != r.ext_out {
                    sink.send(EngineMsg::ExtOut {
                        track: r.lane,
                        pair: r.ext_out,
                    });
                    self.ext_placed.insert(r.lane, r.ext_out);
                }
            }
            // Its devices (engine.js fx), then their envelopes.
            if let Some(o) = owners.get(i) {
                let ctx = DevCtx::of(&o.automation, None);
                self.send_devices(sink, r.lane, &o.devices, &ctx);
                self.send_unit_automation(
                    sink,
                    r.lane,
                    &device_automation(&o.automation),
                    &o.devices,
                    &ctx,
                );
                for k in dev::skipped_kinds(&o.devices) {
                    self.skipped.push(format!("the {k} on return {}", i + 1));
                }
            }
        }
        for i in list.len()..self.return_sent.len() {
            let lane = RETURN_LANE + i;
            let t = TrackSent {
                gain: 1.0,
                pan: 0.0,
                mute: true,
                solo: false,
                on: true,
                delay: 0,
                only: false,
            };
            self.send_track(sink, lane, &t);
            self.send_automation(sink, lane, &[]);
        }
        self.return_sent = list;
    }

    /// song.js syncPlugins (the desktop): each slot's plug-in loaded when it changed, let go
    /// of when it went.
    fn sync_plugins(&mut self, tracks: &[TrackView], sink: &mut dyn Sink) {
        let mut want: HashMap<(usize, i32), &PluginRef> = HashMap::new();
        for t in tracks {
            for p in &t.plugins {
                want.insert((t.lane, p.slot), p);
            }
        }
        // Racks' chains' VST3 instruments, on their chains' lanes (slot -1).
        for t in tracks {
            for (lane, p) in &t.chain_plugins {
                want.insert((*lane, -1), p);
            }
        }
        let mut keys: Vec<_> = want.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let p = want[&key];
            let in_app = p.in_app
                || self
                    .stable_in_app
                    .as_ref()
                    .is_some_and(|s| s.contains(p.cid.as_deref().unwrap_or(&p.path)));
            let id = format!(
                "{}|{}{}",
                p.path,
                p.cid.as_deref().unwrap_or(""),
                if in_app { "|app" } else { "" }
            );
            if self.plugins_placed.get(&key) == Some(&id) {
                continue;
            }
            self.plugins_placed.insert(key, id);
            let answer = sink.ask(EngineMsg::Plugin {
                track: key.0,
                slot: key.1,
                path: Some(p.path.clone()),
                cid: p.cid.clone(),
                state: p.state.clone(),
                in_app,
            });
            // Whether it joined an ARA document (an export's recorder answers nothing: it
            // keeps the live engine's).
            if let Some(a) = answer {
                match a.get("ara").and_then(serde_json::Value::as_str) {
                    Some(f) => {
                        self.plugin_ara.insert(key, f.to_string());
                    }
                    None => {
                        self.plugin_ara.remove(&key);
                    }
                }
            }
        }
        let gone: Vec<_> = self
            .plugins_placed
            .keys()
            .filter(|k| !want.contains_key(k))
            .copied()
            .collect();
        for k in gone {
            self.plugins_placed.remove(&k);
            if sink.native() {
                self.plugin_ara.remove(&k);
            }
            sink.send(EngineMsg::Plugin {
                track: k.0,
                slot: k.1,
                path: None,
                cid: None,
                state: None,
                in_app: false,
            });
        }
    }

    /// song.js sendTiming: the tempo when it changed; a change that moves the beats keeps the
    /// playhead on its beat (not across songs).
    fn send_timing(&mut self, song: &Song, sink: &mut dyn Sink) {
        let t = timing_of(song.room());
        if self.timing.as_ref() == Some(&t) && !self.resend_transport {
            return;
        }
        let rid = song.room_id();
        let keep = self.timing_room.as_ref() == Some(&rid)
            && self
                .timing
                .as_ref()
                .is_some_and(|w| beats_key(w) != beats_key(&t));
        sink.send(EngineMsg::Timing {
            bpm: t.bpm,
            beats: t.beats,
            unit: t.unit,
            offset: t.offset,
            points: t.points.clone(),
            meters: t.meters.clone(),
            keep,
            seq: None,
        });
        self.timing = Some(t);
        self.timing_room = Some(rid);
    }

    /// The probe (1..=16) the engine gave Spectrum or Tuner device `id`, on any owner.
    pub fn probe(&self, id: &str) -> Option<u32> {
        self.slots.values().find_map(|s| s.probe(id))
    }

    /// The tracks the last full sync sent (the song's, or more while lanes past it were reset).
    pub fn lanes(&self) -> usize {
        self.lanes_synced
    }

    /// What the sync remembers sending each lane is forgotten (the engine was replaced, or a
    /// live change put something else there): the next sync sends it again.
    pub fn forget_lane(&mut self, lane: usize) {
        self.track_sent.remove(&lane);
        self.sends_sent.remove(&lane);
    }

    /// The master's fader and the crossfader are sent again at the next sync.
    pub fn forget_master(&mut self) {
        self.master_gain = None;
        self.crossfader = None;
    }

    /// The loop and the tempo are sent again at the next sync (after a live preview).
    /// The plug-in in `which` (or every one) counts as not loaded: the next sync loads it
    /// again (a crashed plug-in's Restart, a sandbox setting changed).
    pub fn forget_plugins(&mut self, which: Option<(usize, i32)>) {
        match which {
            Some(k) => {
                self.plugins_placed.remove(&k);
                // Loaded again, it plays its automation again.
                self.plug_auto_placed
                    .retain(|(l, key), _| *l != k.0 || plug_of(key).map(|p| p.0) != Some(k.1));
            }
            None => {
                self.plugins_placed.clear();
                self.plug_auto_placed.clear();
            }
        }
    }

    pub fn forget_transport(&mut self) {
        self.resend_transport = true;
    }

    /// The audio the other sync handed its engine (the same engine's samples, or an offline
    /// copy sharing them): not decoded or sent again.
    pub fn share_media(&mut self, other: &SongSync) {
        self.media = other.media.clone();
        // (An export's recorder hears no answers: it keeps the live engine's ARA tracks.)
        self.plugin_ara = other.plugin_ara.clone();
        // (Not this sync's to let go of.)
        self.client_media = self.media.keys().cloned().collect();
    }

    /// A send moved live: the lane's sends as last sent with send `send` at `value` (none if
    /// the lane's sends were never sent). The sync sends the song's again next time.
    pub fn live_send(&mut self, lane: usize, send: usize, value: f32) -> Option<EngineMsg> {
        let (mut sends, pre) = self.sends_sent.get(&lane)?.clone();
        *sends.get_mut(send)? = value;
        Some(EngineMsg::Sends {
            track: lane,
            sends,
            sends_pre: pre,
        })
    }

    /// A device's parameter moved live (a knob dragged, before the song has it): the lane's
    /// chain as last sent with the device's `field` at `value` (none if the lane's devices
    /// were never sent or have no such device). The sync sends the song's again next time.
    pub fn live_device(
        &mut self,
        lane: usize,
        device: &str,
        field: &str,
        value: f64,
    ) -> Option<EngineMsg> {
        // A dotted field is set where it is: an instrument's `amp.attack`, `osc.0.detune`; a
        // rack's `macros.2.value`, `chains.0.volume`, `chains.3.sends.1`, `returns.0.pan`.
        fn set_path(o: &mut ripple_song::json::Obj, field: &str, value: f64) -> bool {
            let Some((head, rest)) = field.split_once('.') else {
                o.insert(field, Value::Num(value));
                return true;
            };
            let mut v = match o.get_mut(head) {
                Some(v) => v,
                None => return false,
            };
            let parts: Vec<&str> = rest.split('.').collect();
            for (i, part) in parts.iter().enumerate() {
                let last = i + 1 == parts.len();
                v = match v {
                    Value::Arr(a) => match part.parse::<usize>().ok().and_then(|k| a.get_mut(k)) {
                        Some(x) => x,
                        None => return false,
                    },
                    Value::Obj(inner) if last => {
                        inner.insert(*part, Value::Num(value));
                        return true;
                    }
                    Value::Obj(inner) => match inner.get_mut(part) {
                        Some(x) => x,
                        None => return false,
                    },
                    _ => return false,
                };
                if last {
                    *v = Value::Num(value);
                    return true;
                }
            }
            false
        }
        fn set(list: &mut [Value], id: &str, field: &str, value: f64) -> bool {
            for d in list.iter_mut() {
                let Some(o) = d.as_obj_mut() else { continue };
                if o.get("id").and_then(Value::as_str) == Some(id) {
                    return set_path(o, field, value);
                }
                for sub in ["chains", "returns"] {
                    if let Some(chains) = o.get_mut(sub).and_then(Value::as_arr_mut) {
                        for c in chains.iter_mut() {
                            let inner = c
                                .as_obj_mut()
                                .and_then(|c| c.get_mut("devices"))
                                .and_then(Value::as_arr_mut);
                            if inner.is_some_and(|l| set(l, id, field, value)) {
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
        let (mut devices, ctx) = self.devices_in.get(&lane)?.clone();
        if !set(&mut devices, device, field, value) {
            return None;
        }
        let slots = self.slots.entry(lane).or_default();
        let body = dev::devices_message(&devices, slots, &mut self.probes, &ctx);
        // Kept, so two fields moved together (an EQ band's dot: its frequency and its gain)
        // are both heard; the next sync after the live change ends sends the song's again.
        self.devices_in.insert(lane, (devices, ctx));
        let mut m = serde_json::json!({ "type": "devices", "track": lane });
        if let (Some(o), serde_json::Value::Object(b)) = (m.as_object_mut(), body) {
            o.extend(b);
        }
        Some(EngineMsg::json(m, Vec::new()))
    }

    /// What a live change moved is sent again at the next sync.
    pub fn forget_live(&mut self, target: &crate::LiveTarget) {
        use crate::LiveTarget::*;
        match target {
            Gain(l) | Pan(l) | Send { lane: l, .. } => self.forget_lane(*l),
            MasterGain | Crossfader => self.forget_master(),
            Plugin { lane, slot, .. } => {
                // Its plug-in loaded again from the song's state would lose the window's edits:
                // the song's automation (if any) moves it back instead.
                let _ = (lane, slot);
            }
            Device { lane, .. } => {
                self.devices_sent.remove(lane);
            }
        }
    }

    /// The song's tempo with `bpm` in place of its own (a tempo dragged), keeping its meter,
    /// bar one and the rest of its map.
    pub fn preview_timing(&self, bpm: f64) -> EngineMsg {
        let t = self.timing.clone().unwrap_or(Timing {
            bpm: 120.0,
            beats: 4,
            unit: 4,
            offset: 0,
            points: Vec::new(),
            meters: Vec::new(),
        });
        let mut points = t.points;
        if let Some(p) = points.first_mut() {
            p[1] = bpm;
        }
        EngineMsg::Timing {
            bpm,
            beats: t.beats,
            unit: t.unit,
            offset: t.offset,
            points,
            meters: t.meters,
            keep: true,
            seq: None,
        }
    }

    /// Everything the sync remembers, as text (tests: an incremental sync's memory must equal a
    /// fresh sync's).
    /// An envelope's parameter as memory() writes it: a device's by its id (its slot depends on
    /// history), the mixer's by number.
    fn param_name(&self, lane: usize, p: usize) -> String {
        if p < dev::UNIT_PARAMS_AT {
            return p.to_string();
        }
        let (slot, i) = (
            (p - dev::UNIT_PARAMS_AT) / dev::DEVICE_FLOATS,
            (p - dev::UNIT_PARAMS_AT) % dev::DEVICE_FLOATS,
        );
        let id = self
            .slots
            .get(&lane)
            .and_then(|s| s.sorted().into_iter().find(|x| x.1 == slot))
            .map_or_else(|| format!("slot {slot}"), |x| x.0);
        format!("{id}.{i}")
    }

    pub fn memory(&self) -> String {
        let mut placed: Vec<_> = self
            .placed
            .iter()
            .map(|(id, p)| {
                // (Not the sample's id: two engines number their samples as they come.)
                let k = ClipKey {
                    sample: 0,
                    ..p.key.clone()
                };
                format!("{id}:{}@{}:{k:?}", p.lane, p.at)
            })
            .collect();
        placed.sort();
        let mut midi: Vec<_> = self
            .midi_placed
            .iter()
            .map(|(id, p)| format!("{id}:{}@{}:{:?}", p.lane, p.at, p.key))
            .collect();
        midi.sort();
        let sorted = |m: Vec<String>| {
            let mut m = m;
            m.sort();
            m
        };
        format!(
            "{placed:?}\n{midi:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?} {:?} {:?} {:?} {:?}",
            sorted(self.track_sent.iter().map(|(l, t)| format!("{l}:{t:?}")).collect()),
            sorted(self.sends_sent.iter().map(|(l, t)| format!("{l}:{t:?}")).collect()),
            sorted(self.route_placed.iter().map(|(l, t)| format!("{l}:{t:?}")).collect()),
            sorted(self.monitor_placed.iter().map(|(l, t)| format!("{l}:{t:?}")).collect()),
            [
                self.inst.memory(),
                sorted(self.slots.iter().filter(|(_, v)| !v.sorted().is_empty()).map(|(l, t)| format!("{l}:{:?}", t.sorted().into_iter().map(|x| x.0).collect::<Vec<_>>())).collect()),
                sorted(self.devices_sent.iter().map(|(l, t)| format!("{l}:{}", t.1)).collect()),
                vec![format!("{:?}", self.master_fx)],
                sorted(self.slot_table.iter().filter(|(_, r)| r.iter().any(Option::is_some)).map(|(l, r)| {
                    // (Not the samples' ids: two engines number their samples as they come.)
                    let rows: Vec<Option<(String, String)>> = r.iter().map(|x| x.as_ref().map(|(id, k)| {
                        let mut v: serde_json::Value = serde_json::from_str(k.split_once('|').map_or(k.as_str(), |p| p.0)).unwrap_or_default();
                        if let Some(a) = v.get_mut("audio") { a["sample"] = 0.into(); }
                        (id.clone(), format!("{v}|{}", k.split_once('|').map_or("", |p| p.1)))
                    })).collect();
                    format!("{l}:{rows:?}")
                }).collect()),
            ],
            sorted(self.auto_placed.iter().map(|((l, p), t)| format!("{l}:{}:{t:?}", self.param_name(*l, *p))).collect()),
            self.return_sent,
            self.lanes_synced,
            self.timing,
            self.master_gain,
            self.crossfader,
            self.loop_sent,
            self.punch_sent,
        )
    }
}

/// The master's limiter (lite.js limiterOf).
fn limiter_of(l: Option<&Value>) -> Value {
    let g = |k: &str| l.and_then(|l| l.get(k));
    let mut o = Obj::new();
    o.insert("on", truthy(g("on")));
    o.insert("gain", clamp(num(g("gain"), 0.0), 0.0, 24.0));
    o.insert("ceiling", clamp(num(g("ceiling"), -1.0), -12.0, 0.0));
    o.insert("release", clamp(num(g("release"), 100.0), 1.0, 1000.0));
    Value::Obj(o)
}

/// Each lane's clip scale (core/lite.js clipScalesOf): its first MIDI clip with a scale on.
fn clip_scales(room: &Value) -> HashMap<usize, (f64, String)> {
    let mut out = HashMap::new();
    for m in room
        .get("midi")
        .and_then(Value::as_arr)
        .into_iter()
        .flatten()
    {
        let Some(sc) = m.get("scale") else { continue };
        if !truthy(m.get("id")) || !truthy(sc.get("on")) {
            continue;
        }
        let lane = num(m.get("lane"), 0.0).max(0.0) as usize;
        let root = clamp(round(num(sc.get("root"), 0.0)), 0.0, 11.0);
        out.entry(lane)
            .or_insert((root, dev::scale_mode(sc.get("mode"))));
    }
    out
}

/// An owner's device envelopes (`dev:<id>:<field>` keys) in frames.
fn device_automation(auto: &Obj) -> Vec<(String, Vec<[f64; 3]>)> {
    auto.iter()
        .filter(|(k, _)| dev::dev_of_key(k).is_some())
        .filter_map(|(k, v)| {
            let pts: Vec<[f64; 3]> = v
                .as_arr()?
                .iter()
                .filter_map(|p| {
                    let a = p.as_arr()?;
                    Some([
                        round(to_number(a.first()) * RATE),
                        to_number(a.get(1)),
                        a.get(2).map(|c| to_number(Some(c))).unwrap_or(0.0),
                    ])
                })
                .collect();
            (!pts.is_empty()).then(|| (k.clone(), pts))
        })
        .collect()
}

/// arrange.js slotEnvelopeFrames: a slot's envelopes as (key, points [frame from the loop's
/// start, value, curve]), for a slot made at `bpm`. An audio slot's points are at seconds of
/// its recording (through its warp, from its trim start), a MIDI or envelope slot's at beats.
fn env_frames(x: &Obj, env: &Obj, bpm: f64) -> Vec<(String, Vec<[f64; 3]>)> {
    let beat = 60.0 / bpm;
    let audio = x.get("kind").and_then(Value::as_str) == Some("audio");
    let w = x.get("warp");
    let f = if audio && w.is_some_and(|w| truthy(w.get("on"))) {
        num(w.and_then(|w| w.get("bpm")), bpm) / bpm
    } else {
        1.0
    };
    let offset = num(x.get("offset"), 0.0);
    let sec = |t: f64| if audio { (t - offset) * f } else { t * beat };
    env.iter()
        .filter_map(|(k, ps)| {
            let ps = ps.as_arr().filter(|a| !a.is_empty())?;
            let pts = ps
                .iter()
                .filter_map(|p| {
                    let a = p.as_arr()?;
                    let c = a.get(2).map(|c| to_number(Some(c))).unwrap_or(0.0);
                    Some([
                        round(sec(to_number(a.first())) * RATE).max(0.0),
                        to_number(a.get(1)),
                        if c.is_finite() && c != 0.0 { c } else { 0.0 },
                    ])
                })
                .collect();
            Some((k.clone(), pts))
        })
        .collect()
}

/// lite.js resolveKey: a key saved under a device's old name (`eqCut`) as the track names the
/// device now (`dev:<id>:cut`, its first device of that kind), else as it is.
fn resolve_key(devices: &[Value], key: &str) -> String {
    let Some((_, _, _, kind, field)) = ripple_song::autoparams::AUTOMATABLE
        .iter()
        .find(|a| a.0 == key && !a.3.is_empty())
    else {
        return key.to_string();
    };
    devices
        .iter()
        .find(|d| d.get("kind").and_then(Value::as_str) == Some(kind))
        .and_then(|d| d.get("id").and_then(Value::as_str))
        .map_or_else(|| key.to_string(), |id| format!("dev:{id}:{field}"))
}

/// A lane's MIDI clips with their envelopes' keys resolved (song.js envMidi).
fn resolved_clips(clips: &[EnvClip], devices: &[Value]) -> Vec<EnvClip> {
    clips
        .iter()
        .map(|c| {
            let mut e = Obj::new();
            for (k, v) in c.envelopes.iter() {
                e.insert(resolve_key(devices, k), v.clone());
            }
            EnvClip {
                envelopes: e,
                ..c.clone()
            }
        })
        .collect()
}

/// Points in seconds to the engine's frames (song.js `[Math.round(s * RATE), v, c || 0]`).
fn to_frames(points: Vec<Point>) -> Vec<[f64; 3]> {
    points
        .into_iter()
        .map(|[t, v, c]| [round(t * RATE), v, c])
        .collect()
}

/// A track's mixer automation as it plays: its own, and its MIDI clips' envelopes for the same
/// keys while they play (arrange.js playedAutomation).
fn played_mixer(
    saved: Option<&Value>,
    clips: &[EnvClip],
    tm: Option<&TempoMap>,
) -> Vec<(usize, Vec<[f64; 3]>)> {
    let Some(tm) = tm.filter(|_| !clips.is_empty()) else {
        return mixer_automation(saved, false);
    };
    let auto = ripple_song::automation::automation_of(saved);
    MIXER_PARAMS
        .iter()
        .filter_map(|(k, param)| {
            let own = env::points_of(auto.get(k));
            let pts = env::played_automation(&own, k, clips, tm);
            (!pts.is_empty()).then(|| (*param, to_frames(pts)))
        })
        .collect()
}

/// An owner's envelopes of the keys `pick` takes (devices', plug-ins'), its own and its MIDI
/// clips' for the same keys while they play: (key, points in frames).
fn played_keys(
    auto: &Obj,
    clips: &[EnvClip],
    tm: Option<&TempoMap>,
    pick: impl Fn(&str) -> bool,
) -> Vec<(String, Vec<[f64; 3]>)> {
    let mut keys: Vec<String> = auto.keys().filter(|k| pick(k)).cloned().collect();
    for c in clips {
        for k in c.envelopes.keys() {
            if pick(k) && !keys.contains(k) {
                keys.push(k.clone());
            }
        }
    }
    keys.into_iter()
        .filter_map(|k| {
            let own = env::points_of(auto.get(&k));
            let pts = match tm {
                Some(tm) => env::played_automation(&own, &k, clips, tm),
                None => own,
            };
            (!pts.is_empty()).then(|| (k, to_frames(pts)))
        })
        .collect()
}

/// lite.js chainPlugins: the VST3 instruments an Instrument or Drum Rack's chains play, on
/// the chains' lanes.
fn chain_plugins(
    lane: usize,
    devices: &[Value],
    instrument: &Value,
    group: bool,
) -> Vec<(usize, PluginRef)> {
    if !truthy(Some(instrument)) || group {
        return Vec::new();
    }
    let Some(top) = dev::top_instrument(devices).filter(|t| {
        matches!(
            t.get("kind").and_then(Value::as_str),
            Some("instrumentRack" | "drumRack")
        )
    }) else {
        return Vec::new();
    };
    top.get("chains")
        .and_then(Value::as_arr)
        .map(|chains| {
            chains
                .iter()
                .enumerate()
                .filter_map(|(i, c)| {
                    let p = c.get("plugin").filter(|p| truthy(Some(p)))?;
                    Some((
                        dev::chain_lane(lane, i),
                        PluginRef {
                            slot: -1,
                            ..plugin_ref(p)?
                        },
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

thread_local! {
    static BASE_DEVICES: Vec<Value> = {
        crate::registry::install();
        Some(Song::new_song("", 0.0, 1))
            .and_then(|s| ripple_song::devices::song_owners(&s).ok())
            .and_then(|o| o.tracks.into_iter().next())
            .map(|t| t.devices)
            .unwrap_or_default()
    };
}
/// A new track's devices (what a lane past the song is reset to).
fn base_devices() -> Vec<Value> {
    BASE_DEVICES.with(|d| d.clone())
}

fn tap_of(input: &Value) -> u32 {
    match input.get("tap").and_then(Value::as_str) {
        Some("pre") => 0,
        Some("post") => 1,
        _ => 2,
    }
}

/// A saved track's VST3 plug-ins (lite.js pluginsOf: slot -1 the instrument, 0.. effects).
fn plugins_of(s: Option<&Value>) -> Vec<PluginRef> {
    let Some(Value::Arr(list)) = s.and_then(|s| s.get("plugins")) else {
        return Vec::new();
    };
    list.iter().filter_map(plugin_ref).collect()
}

/// One saved plug-in (lite.js pluginOf's fields the engine needs).
fn plugin_ref(p: &Value) -> Option<PluginRef> {
    let path = p.get("path")?.as_str()?.to_string();
    Some(PluginRef {
        slot: num(p.get("slot"), 0.0) as i32,
        path,
        cid: p.get("cid").and_then(Value::as_str).map(String::from),
        state: p
            .get("state")
            .and_then(Value::as_str)
            .and_then(media::base64),
        in_app: truthy(p.get("inApp")),
    })
}

/// The ids of the items the ops changed, when they touched only items (in place); None when
/// they touched anything else (the room, the list of items, the files).
fn items_only(song: &Song, ops: &[Op]) -> Option<HashSet<String>> {
    // Item positions as the ops name them, moved along by later inserts so each names the
    // item where it is now.
    let mut at: Vec<usize> = Vec::new();
    for op in ops {
        let root = match op {
            Op::Put { root, .. }
            | Op::Del { root, .. }
            | Op::PutAt { root, .. }
            | Op::ArrSet { root, .. }
            | Op::ArrIns { root, .. }
            | Op::ArrDel { root, .. }
            | Op::SetRoot { root, .. } => *root,
            Op::ListIns {
                list: List::Items,
                idx,
                ..
            } => {
                for a in at.iter_mut() {
                    if *a >= *idx {
                        *a += 1;
                    }
                }
                at.push(*idx);
                continue;
            }
            Op::ListIns { .. }
            | Op::ListDel {
                list: List::Links | List::Comments,
                ..
            } => continue,
            Op::ListDel {
                list: List::Items, ..
            } => return None,
        };
        // Every edit stamps the room's `updated`: nothing the engine plays.
        if let Op::Put {
            root: Root::Room,
            path,
            key,
            ..
        } = op
        {
            if path.is_empty() && key == "updated" {
                continue;
            }
        }
        match root {
            Root::Item(i) => at.push(i),
            Root::Link(_) | Root::Comment(_) => {}
            Root::Room | Root::Files | Root::Head => return None,
        }
    }
    at.iter()
        .map(|&i| {
            song.items()
                .get(i)
                .map(|it| ripple_song::js::to_string(it.get("id")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    /// Collects what a sync sends.
    #[derive(Default)]
    struct Collect(Vec<EngineMsg>);
    impl Sink for Collect {
        fn send(&mut self, m: EngineMsg) {
            self.0.push(m);
        }
        fn add_sample(&mut self, _: Audio) -> SampleId {
            0
        }
        fn relane(&mut self, _: &[u32]) -> bool {
            false
        }
        fn native(&self) -> bool {
            false
        }
    }

    /// The gain envelopes of lane 0 a sync sent: their point counts.
    fn gain_sent(c: &Collect) -> Vec<usize> {
        c.0.iter()
            .filter_map(|m| match m {
                EngineMsg::Automation {
                    track: 0,
                    param: 0,
                    points,
                } => Some(points.len()),
                _ => None,
            })
            .collect()
    }

    /// The last `launch` message a sync sent.
    fn last_launch(c: &Collect) -> Option<serde_json::Value> {
        c.0.iter().rev().find_map(|m| match m {
            EngineMsg::Json { msg, .. } if msg["type"] == "launch" => Some(msg.clone()),
            _ => None,
        })
    }

    #[test]
    fn a_slot_launched_at_a_velocity_or_as_a_take_plays_as_a_clip_of_its_own() {
        crate::registry::install();
        let mut song = Song::new_song("Velocity", 1.0, 2);
        for c in [r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#] {
            song.apply(&parse(c).unwrap()).unwrap();
        }
        let scene = SongSync::scene_rows(&song)[0].clone();
        let slot = format!(
            r#"{{"cmd":"setSlot","lane":0,"scene":"{scene}","slot":{{"kind":"midi","name":"Loop","loop":4,
                "notes":[{{"t":0,"d":1,"p":60,"v":100}}],
                "takes":[{{"id":"t1","name":"Take 1","notes":[{{"t":1,"d":1,"p":64,"v":127}}]}},{{"id":"t2","name":"Take 2","notes":[{{"t":0,"d":1,"p":60,"v":100}}]}}],
                "comp":[{{"from":0,"to":4,"take":"t2"}}]}}}}"#
        );
        song.apply(&parse(&slot).unwrap()).unwrap();
        let mut sync = SongSync::default();
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert!(sync.launch_slot_as(&song, &mut c, 0, 0, 96_000, Some(48_000), 0.5, None));
        let m = last_launch(&c).expect("a launch");
        assert_eq!(m["track"], 0);
        assert_eq!(m["at"], 96_000);
        assert_eq!(m["clip"]["origin"], 48_000);
        let v = m["clip"]["midi"]["notes"][0][3].as_f64().unwrap();
        assert!((v - 0.5 * 100.0 / 127.0).abs() < 1e-9, "{v}");
        // Take 1 auditioned: its notes in the slot's place, at full level.
        assert!(sync.launch_slot_as(&song, &mut c, 0, 0, 0, None, 1.0, Some("t1")));
        let m = last_launch(&c).unwrap();
        assert_eq!(m["clip"]["midi"]["notes"][0][2].as_f64(), Some(64.0));
        assert!(m["clip"].get("origin").is_none());
        // An empty slot launches nothing.
        assert!(!sync.launch_slot_as(&song, &mut c, 0, 1, 0, None, 1.0, None));
        let mut a = serde_json::json!({ "audio": { "gain": 0.8 } });
        scale_clip(&mut a, 0.5);
        assert_eq!(a["audio"]["gain"].as_f64(), Some(0.4));
    }

    #[test]
    fn an_overridden_envelope_is_taken_off_until_re_enabled() {
        crate::registry::install();
        let mut song = Song::new_song("Override", 1.0, 3);
        song.apply(
            &parse(r#"{"cmd":"setAutomation","lane":0,"key":"gain","points":[[0,1],[2,0.5]]}"#)
                .unwrap(),
        )
        .unwrap();
        let mut sync = SongSync::default();
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(gain_sent(&c), vec![2]);
        assert!(sync.set_overridden(0, "gain", true));
        assert!(!sync.set_overridden(0, "gain", true), "already");
        assert!(!sync.set_overridden(0, "nope", true));
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(gain_sent(&c), vec![0], "taken off");
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert!(gain_sent(&c).is_empty(), "and left off");
        assert!(sync.clear_overridden());
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(gain_sent(&c), vec![2], "played again");
    }

    #[test]
    fn an_overridden_device_envelope_is_taken_off_until_re_enabled() {
        crate::registry::install();
        let mut song = Song::new_song("Override", 1.0, 1);
        for c in [
            r#"{"cmd":"insertDevice","lane":0,"kind":"saturator"}"#,
            r#"{"cmd":"setAutomation","lane":0,"key":"dev:saturator:drive","points":[[0,0],[2,20]]}"#,
        ] {
            song.apply(&parse(c).unwrap()).unwrap();
        }
        let units = |c: &Collect| -> Vec<usize> {
            c.0.iter()
                .filter_map(|m| match m {
                    EngineMsg::Automation {
                        track: 0,
                        param,
                        points,
                    } if *param >= dev::UNIT_PARAMS_AT => Some(points.len()),
                    _ => None,
                })
                .collect()
        };
        let mut sync = SongSync::default();
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(units(&c), vec![2]);
        assert!(sync.set_overridden(0, "dev:saturator:drive", true));
        assert!(
            !sync.set_overridden(0, "dev:saturator:drive", true),
            "already"
        );
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(units(&c), vec![0], "taken off");
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert!(units(&c).is_empty(), "and left off");
        assert!(sync.clear_overridden());
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(units(&c), vec![2], "played again");
    }

    /// A sink that is the desktop's (plug-ins play).
    #[derive(Default)]
    struct Desktop(Collect);
    impl Sink for Desktop {
        fn send(&mut self, m: EngineMsg) {
            self.0.send(m);
        }
        fn add_sample(&mut self, a: Audio) -> SampleId {
            self.0.add_sample(a)
        }
        fn relane(&mut self, _: &[u32]) -> bool {
            false
        }
        fn native(&self) -> bool {
            true
        }
    }

    /// The `pluginauto` messages a sync sent: (track, slot, id, points).
    fn plug_sent(c: &Desktop) -> Vec<(u64, i64, u64, Vec<[f64; 3]>)> {
        c.0 .0
            .iter()
            .filter_map(|m| match m {
                EngineMsg::Json { msg, .. } if msg["type"] == "pluginauto" => Some((
                    msg["track"].as_u64()?,
                    msg["slot"].as_i64()?,
                    msg["id"].as_u64()?,
                    serde_json::from_value(msg["points"].clone()).ok()?,
                )),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_plug_in_envelope_is_sent_once_then_taken_off_when_overridden() {
        crate::registry::install();
        let mut song = Song::new_song("Plug", 1.0, 1);
        song.apply(
            &parse(
                r#"{"cmd":"setAutomation","lane":0,"key":"plug:0:7","points":[[0,0.25],[1,0.75]]}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let mut sync = SongSync::default();
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        let curve = vec![[0.0, 0.25, 0.0], [RATE, 0.75, 0.0]];
        assert_eq!(plug_sent(&c), vec![(0, 0, 7, curve.clone())]);
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        assert!(plug_sent(&c).is_empty(), "unchanged: nothing sent");
        // Overridden by hand (or being written over): taken off, and left off.
        assert!(sync.set_overridden(0, "plug:0:7", true));
        assert!(!sync.set_overridden(0, "plug:0:7", true), "already");
        assert!(!sync.set_overridden(0, "plug:0:x", true), "not a key");
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(plug_sent(&c), vec![(0, 0, 7, vec![])], "silenced");
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        assert!(plug_sent(&c).is_empty(), "and left off");
        // One lane's override let go of plays it again; so does Re-enable Automation.
        assert!(sync.set_overridden(0, "plug:0:7", false));
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(plug_sent(&c), vec![(0, 0, 7, curve.clone())]);
        assert!(sync.set_overridden(0, "plug:0:7", true));
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(plug_sent(&c), vec![(0, 0, 7, vec![])], "silenced again");
        assert!(sync.clear_overridden());
        assert!(!sync.clear_overridden(), "nothing left");
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        sync.sync_all(&song, &mut c);
        assert_eq!(
            plug_sent(&c),
            vec![(0, 0, 7, curve.clone())],
            "played again"
        );
        // Its plug-in loaded again (Restart, a sandbox change): sent again.
        sync.forget_plugins(Some((0, 0)));
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(plug_sent(&c), vec![(0, 0, 7, curve.clone())]);
        // The envelope gone: taken off.
        song.apply(
            &parse(r#"{"cmd":"setAutomation","lane":0,"key":"plug:0:7","points":[]}"#).unwrap(),
        )
        .unwrap();
        let mut c = Desktop::default();
        sync.sync_all(&song, &mut c);
        assert_eq!(plug_sent(&c), vec![(0, 0, 7, vec![])]);
        // The browser's engine has no plug-ins: nothing sent there.
        let mut c = Collect::default();
        SongSync::default().sync_all(&song, &mut c);
        assert!(c
            .0
            .iter()
            .all(|m| !matches!(m, EngineMsg::Json { msg, .. } if msg["type"] == "pluginauto")));
    }

    #[test]
    fn renumberings_make_one_table() {
        // A track inserted at 0 (4 tracks → 5): every track one down, the new one at 0.
        let a = parse(r#"{"n":4,"map":[1,2,3,4]}"#).unwrap();
        assert_eq!(
            relane_table(std::slice::from_ref(&a), 5),
            Some(vec![1, 2, 3, 4, 0])
        );
        let b = parse(r#"{"n":5,"map":[0,1,2,3,-1]}"#).unwrap();
        // Then the last track deleted: the lanes no track stays on fill the free ones in order.
        assert_eq!(relane_table(&[a.clone(), b], 5), Some(vec![1, 2, 3, 0, 4]));
        let same = parse(r#"{"n":3,"map":[0,1,2]}"#).unwrap();
        assert_eq!(relane_table(&[same], 3), None);
        let clash = parse(r#"{"n":2,"map":[1,1]}"#).unwrap();
        assert_eq!(relane_table(&[clash], 2), None);
    }

    #[test]
    fn lanes_follow_a_renumbering() {
        let to = [2, 0, 1];
        assert_eq!(relane_lane(&to, 0), 2);
        assert_eq!(relane_lane(&to, 5), 5);
        assert_eq!(relane_lane(&to, RETURN_LANE), RETURN_LANE);
        assert_eq!(relane_lane(&to, MASTER_TRACK), MASTER_TRACK);
        assert_eq!(relane_lane(&to, 0x2000 + 16 + 3), 0x2000 + 3);
    }

    #[test]
    fn a_synth_reads_as_lite_reads_it() {
        let s = synth_of(Some(
            &parse(r#"{"osc1":"sine","cutoff":99999,"amp":{"attack":0}}"#).unwrap(),
        ));
        assert_eq!(s.osc1, "sine");
        assert_eq!(s.osc2, "saw");
        assert_eq!(s.cutoff, 20000.0);
        assert_eq!(s.amp, [0.1, 300.0, 0.7, 250.0]);
        assert_eq!(s.gain, -12.0);
    }

    #[test]
    fn a_midi_slot_plays_its_controllers_and_expression_in_frames() {
        crate::registry::install();
        let mut song = Song::new_song("Slots", 1.0, 3);
        let scene = ripple_song::session::session_of(song.room().as_obj().unwrap())
            .get("scenes")
            .and_then(Value::as_arr)
            .and_then(|l| l.first())
            .and_then(|x| x.get("id"))
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        // An instrument track (MIDI slots fit it).
        song.apply(&parse(r#"{"cmd":"setInstrument","lane":0,"kind":"synth"}"#).unwrap())
            .unwrap();
        let lanes = track_count(&song);
        for lane in 0..lanes {
            let cmd = format!(
                r#"{{"cmd":"setSlot","lane":{lane},"scene":"{scene}","slot":{{"kind":"midi","name":"M","loop":4,"notes":[{{"p":60,"t":0,"d":1,"v":100,"bend":[[0,0],[0.5,2]]}}],"cc":{{"cc1":[[0,0],[2,127]]}}}}}}"#
            );
            let _ = song.apply(&parse(&cmd).unwrap());
        }
        let mut sync = SongSync::default();
        let mut c = Collect::default();
        sync.sync_all(&song, &mut c);
        let controls: Vec<Vec<f64>> = c
            .0
            .iter()
            .find_map(|m| match m {
                EngineMsg::Json { msg, .. } if msg["type"] == "slot" && !msg["clip"].is_null() => {
                    serde_json::from_value(msg["clip"]["midi"]["controls"].clone()).ok()
                }
                _ => None,
            })
            .expect("a MIDI slot sent");
        // In frames (song.js controlFrames): CC 1 reaches its top at beat 2 (1 s at 120).
        let last_cc = controls.iter().rfind(|s| s[1] == 0.0).unwrap();
        assert_eq!(last_cc[0], 48_000.0);
        // The note's bend (kind 3) ramps over its first half beat (0.25 s).
        let bend: Vec<_> = controls.iter().filter(|s| s[1] == 3.0).collect();
        assert!(bend.len() > 10, "{}", bend.len());
        assert_eq!(bend.last().unwrap()[0], 12_000.0);
        assert!(controls.windows(2).all(|w| w[0][0] <= w[1][0]));
        assert!(
            sync.skipped.iter().all(|s| !s.contains("expression")),
            "{:?}",
            sync.skipped
        );
    }

    #[test]
    fn controller_lanes_step_through_their_lines() {
        let cc = parse(r#"{"cc1":[[0,0],[1,127]],"bend":[[2,8191]]}"#).unwrap();
        let steps = control_steps(Some(&cc), 0.0, 4.0, 0.5);
        // CC 1 rises in steps of one value (127), every 5 ms at most: 100 of them over 0.5 s.
        let cc1: Vec<_> = steps.iter().filter(|s| s[1] == 0.0).collect();
        assert_eq!(cc1.len(), 101);
        assert_eq!(cc1[0][3], 0.0);
        assert_eq!(cc1[100], &[0.5, 0.0, 1.0, 1.0]);
        let bend: Vec<_> = steps.iter().filter(|s| s[1] == 1.0).collect();
        assert_eq!(bend.len(), 1);
        assert_eq!(bend[0][0], 1.0);
        assert!((bend[0][3] - 8191.0 / 8192.0).abs() < 1e-12);
        assert!(steps.windows(2).all(|w| w[0][0] <= w[1][0]));
    }
}

/// A launch's velocity on a slot's clip (session.js clipFor): MIDI notes' velocities and an
/// audio clip's gain scaled by `k`.
pub fn scale_clip(clip: &mut serde_json::Value, k: f64) {
    if let Some(notes) = clip
        .get_mut("midi")
        .and_then(|m| m.get_mut("notes"))
        .and_then(serde_json::Value::as_array_mut)
    {
        for n in notes {
            if let Some(v) = n.get_mut(3) {
                *v = (v.as_f64().unwrap_or(0.0) * k).into();
            }
        }
    }
    if let Some(g) = clip.get_mut("audio").and_then(|a| a.get_mut("gain")) {
        *g = (g.as_f64().unwrap_or(1.0) * k).into();
    }
}
