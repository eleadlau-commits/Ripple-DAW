//! Loading a browser row somewhere (the page's browser.js `load`, `loadSample`, `loadClip`,
//! `loadPlugin`, `swapIn`): what each kind of row does on each kind of target, as ripple-song
//! commands: one command (or one `batch`) per load, so one undo step.
//!
//! A sample the song doesn't keep yet goes in with it (`setFile`: the project's WAV, 48 kHz
//! 32-bit float; a factory sound under its fixed media id, so it is kept once).

use ripple_song::devices::{song_owners, Owner};
use ripple_song::json::{Obj, Value};
use ripple_song::Song;

use super::content::{active_take, Item, Src};
use super::kit;
use crate::devices::spec;

/// Where a row goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A track (its head, its lane at `at` seconds; None: the playhead).
    Track { lane: usize, at: Option<f64> },
    /// The empty space under the tracks: a new track.
    NewTrack { at: Option<f64> },
    /// A track's (a return's, the master's) device chain, at `index` (None: the end), or into
    /// a rack's chain.
    Chain {
        lane: usize,
        index: Option<usize>,
        into: Option<(String, usize)>,
    },
    /// A Drum Rack's pad.
    Pad { lane: usize, rack: String, note: u8 },
    /// A Session View slot.
    Slot { lane: usize, scene: String },
    /// Hot-swap and Contextual Browsing: in the place of device `id` (None: the empty place
    /// at the chain's end; `inst`: the track's instrument).
    Replace {
        lane: usize,
        id: Option<String>,
        inst: bool,
    },
}

/// A sample ready to load: its media id, the file to keep with the song when it doesn't yet,
/// its length.
#[derive(Clone, Debug)]
pub struct Sample {
    pub media: String,
    pub name: String,
    pub wav: Option<Vec<u8>>,
    pub seconds: f64,
    /// A recording of the song not on the time scale (Recordings): it is placed, not copied.
    pub item: Option<String>,
}

/// What a load does: the command (one undo step) and what the status line says.
#[derive(Clone, Debug)]
pub struct Plan {
    pub cmd: Value,
    pub status: String,
}

/// What a load needs to know besides the row and the target.
pub struct Cx<'a> {
    pub song: &'a Song,
    /// The playhead, seconds.
    pub playhead: f64,
    /// The desktop (VST3 plug-ins play there).
    pub native: bool,
    /// A Drum Rack's selected pad on a lane: (rack id, note).
    pub pad: Option<(String, u8)>,
}

pub fn obj(fields: Vec<(&str, Value)>) -> Value {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.insert(k, v);
    }
    Value::Obj(o)
}

fn num(x: f64) -> Value {
    Value::Num(x)
}

fn s(x: &str) -> Value {
    Value::Str(x.to_string())
}

/// Commands as one step named `label`.
pub fn batch(label: &str, cmds: Vec<Value>) -> Value {
    obj(vec![
        ("cmd", s("batch")),
        ("label", s(label)),
        ("cmds", Value::Arr(cmds)),
    ])
}

/// A new media id the song doesn't use.
pub fn fresh_media(song: &Song, seed: &str) -> String {
    use std::hash::{Hash, Hasher};
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let files = song.files();
    loop {
        let k = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut h);
        k.hash(&mut h);
        let id = format!("m{:x}", h.finish() & 0xffff_ffff_ffff);
        if files.get(&id).is_none() {
            return id;
        }
    }
}

/// The song's file `media`, decoded (its seconds).
fn media_seconds(song: &Song, media: &str) -> f64 {
    let Some(f) = song.files().get(media) else {
        return 0.0;
    };
    let data = f.get("data").and_then(Value::as_str).unwrap_or("");
    ripple_bridge::media::base64(data)
        .and_then(|b| ripple_bridge::media::decode(&b, "audio/wav").ok())
        .map_or(0.0, |a| a.frames() as f64 / ripple_bridge::RATE)
}

/// A sample row's audio, as the song will keep it. `bytes`: a file's, read already (the
/// caller reads files: the desktop's disk, the browser's drops).
pub fn sample_of(
    song: &Song,
    src: &Src,
    name: &str,
    bytes: Option<&[u8]>,
) -> Result<Sample, String> {
    match src {
        Src::Factory(k) => {
            let media = kit::media_id(k);
            let have = song.files().get(&media).is_some();
            let snd = kit::sound(k).ok_or("no such factory sound")?;
            let seconds = snd.len() as f64 / ripple_bridge::RATE;
            Ok(Sample {
                wav: (!have)
                    .then(|| crate::clips::peaks::wav_f32(ripple_bridge::RATE as u32, &[&snd])),
                media,
                name: name.to_string(),
                seconds,
                item: None,
            })
        }
        Src::Media { media, item } => Ok(Sample {
            media: media.clone(),
            name: name.to_string(),
            wav: None,
            seconds: media_seconds(song, media),
            item: item.clone(),
        }),
        Src::File(_) | Src::Bytes(_) => {
            let b = match (src, bytes) {
                (_, Some(b)) => b,
                (Src::Bytes(b), None) => b.as_slice(),
                _ => return Err("the file wasn't read".into()),
            };
            // WAV, AIFF, FLAC or MP3, converted to the project's 48 kHz float WAV (N7a).
            let c = crate::import::convert(b, name)?;
            Ok(Sample {
                media: fresh_media(song, name),
                name: name.to_string(),
                seconds: c.seconds(),
                wav: Some(c.wav),
                item: None,
            })
        }
    }
}

/// `setFile` for a sample the song doesn't keep yet (none when it does).
pub(crate) fn keep_file(x: &Sample) -> Option<Value> {
    let wav = x.wav.as_ref()?;
    Some(obj(vec![
        ("cmd", s("setFile")),
        ("media", s(&x.media)),
        (
            "file",
            obj(vec![
                ("mime", s("audio/wav")),
                ("data", s(&crate::devices::plugin::base64(wav))),
            ]),
        ),
    ]))
}

/// The owner on `lane` (a track; a return, `RETURN_LANE + r`; the master).
fn owner(song: &Song, lane: usize) -> Option<Owner> {
    let all = song_owners(song).ok()?;
    if lane == crate::automation::MASTER_LANE {
        return Some(all.master);
    }
    if lane >= crate::automation::RETURN_LANE {
        return all
            .returns
            .into_iter()
            .nth(lane - crate::automation::RETURN_LANE);
    }
    all.tracks.into_iter().nth(lane)
}

fn kind_of(d: &Value) -> &str {
    d.get("kind").and_then(Value::as_str).unwrap_or("")
}
fn id_of(d: &Value) -> String {
    d.get("id")
        .map(super::content::value_text)
        .unwrap_or_default()
}

/// The track's own instrument device (the last instrument-side one at the chain's top level).
fn top_instrument(o: &Owner) -> Option<&Value> {
    o.devices
        .iter()
        .rev()
        .find(|d| super::content::side_of(kind_of(d)) == super::content::Side::Instrument)
}

/// A factory preset's settings: what it changes from the kind's defaults (whole top-level
/// keys, as `insertDevice` lays them over its defaults).
pub fn preset_settings(kind: &str, index: usize) -> Option<(String, Obj)> {
    let sp = spec::spec(kind);
    let pairs = sp.preset_pairs(index)?;
    let defaults = ripple_bridge::registry::data()
        .kinds
        .get(kind)
        .map(|k| k.defaults.clone())
        .unwrap_or(Value::Obj(Obj::new()));
    let refs: Vec<(&str, Value)> = pairs.iter().map(|(a, b)| (a.as_str(), b.clone())).collect();
    let mut base = defaults;
    if base.as_obj().is_none() {
        base = Value::Obj(Obj::new());
    }
    let mut ch = spec::changes(&base, &refs);
    // Keys a default lacks (set_path makes top-level ones only).
    for (k, v) in &pairs {
        if !k.contains('.') && ch.get(k).is_none() && base.get(k) != Some(v) {
            ch.insert(k.as_str(), v.clone());
        }
    }
    Some((sp.presets[index].0.clone(), ch))
}

fn is_return_or_master(lane: usize) -> bool {
    lane >= crate::automation::RETURN_LANE
}

/// The plan for loading `item` (row `name`) onto `target`. `sample`: the row's audio when it is
/// a sample (or an audio clip loaded as one), from [`sample_of`].
pub fn plan(
    item: &Item,
    name: &str,
    target: &Target,
    cx: &Cx<'_>,
    sample: Option<&Sample>,
) -> Result<Plan, String> {
    if let Item::UserPreset(p) = item {
        return user_preset(p, target, cx);
    }
    match target {
        Target::NewTrack { at } => {
            let lane = ripple_song::lite::track_count(cx.song);
            let midi = matches!(
                item,
                Item::Instrument(_)
                    | Item::MidiFx(_)
                    | Item::Clip { midi: true, .. }
                    | Item::UserClip(_)
            ) || matches!(item, Item::Plugin(p) if p.instrument);
            let insert = obj(vec![
                ("cmd", s("insertTrack")),
                ("lane", num(lane as f64)),
                ("name", s(name)),
                ("midi", Value::Bool(midi)),
            ]);
            // The rest as on an existing track, after it is made.
            let rest = on_track(item, name, lane, *at, cx, sample, true)?;
            let mut cmds = vec![insert];
            match rest.cmd.get("cmds").and_then(Value::as_arr) {
                Some(a) if rest.cmd.get("cmd").and_then(Value::as_str) == Some("batch") => {
                    cmds.extend(a.iter().cloned())
                }
                _ => cmds.push(rest.cmd),
            }
            Ok(Plan {
                cmd: batch(&format!("Add {name}"), cmds),
                status: format!("{name} on a new track"),
            })
        }
        Target::Track { lane, at } => on_track(item, name, *lane, *at, cx, sample, false),
        Target::Chain { lane, index, into } => {
            on_chain(item, name, *lane, *index, into.clone(), cx, sample)
        }
        Target::Pad { lane, rack, note } => {
            let Some(x) = sample else {
                return Err("A pad takes a sample".into());
            };
            let mut cmds: Vec<Value> = keep_file(x).into_iter().collect();
            cmds.push(obj(vec![
                ("cmd", s("setDrumPad")),
                ("lane", num(*lane as f64)),
                ("rack", s(rack)),
                ("note", num(*note as f64)),
                (
                    "changes",
                    obj(vec![
                        ("media", s(&x.media)),
                        ("name", s(&x.name)),
                        ("start", num(0.0)),
                        ("end", num(1.0)),
                    ]),
                ),
            ]));
            Ok(Plan {
                cmd: batch("Load pad", cmds),
                status: format!("{name} on pad {}", crate::devices::model::note_name(*note)),
            })
        }
        Target::Slot { lane, scene } => on_slot(item, name, *lane, scene, cx, sample),
        Target::Replace { lane, id, inst } => replace(item, name, *lane, id.as_deref(), *inst, cx),
    }
}

/// A preset of the person's own (N7b) loaded onto `target`: its samples and `applyPreset`
/// (into a rack's chain: `insertDevice` with its settings), one step.
fn user_preset(
    p: &crate::devices::presets::UserPreset,
    target: &Target,
    cx: &Cx<'_>,
) -> Result<Plan, String> {
    use crate::devices::presets::load_command;
    let status = format!("{} loaded", p.name);
    let cmd = match target {
        Target::NewTrack { .. } => {
            let lane = ripple_song::lite::track_count(cx.song);
            let midi = super::content::side_of(&p.kind) != super::content::Side::Audio;
            let mut cmds = vec![obj(vec![
                ("cmd", s("insertTrack")),
                ("lane", num(lane as f64)),
                ("name", s(&p.name)),
                ("midi", Value::Bool(midi)),
            ])];
            let rest = load_command(p, cx.song, lane, None);
            cmds.extend(
                rest.get("cmds")
                    .and_then(Value::as_arr)
                    .cloned()
                    .unwrap_or_default(),
            );
            batch(&format!("Load {}", p.name), cmds)
        }
        Target::Track { lane, .. } | Target::Replace { lane, .. } => {
            load_command(p, cx.song, *lane, None)
        }
        Target::Chain { lane, into, .. } => load_command(
            p,
            cx.song,
            *lane,
            into.as_ref().map(|(r, c)| (r.as_str(), *c)),
        ),
        Target::Pad { .. } | Target::Slot { .. } => {
            return Err("A preset goes on a track or into a device chain".into())
        }
    };
    Ok(Plan { cmd, status })
}

fn group_refused() -> String {
    "A group track plays no instrument or device of its own".into()
}

/// A row loaded onto a track (dropped on it, or Enter with it selected). `fresh`: the track is
/// made by the same step (it has nothing yet).
fn on_track(
    item: &Item,
    name: &str,
    lane: usize,
    at: Option<f64>,
    cx: &Cx<'_>,
    sample: Option<&Sample>,
    fresh: bool,
) -> Result<Plan, String> {
    let o = if fresh { None } else { owner(cx.song, lane) };
    let group = o.as_ref().is_some_and(|o| o.group);
    let inst_track = o.as_ref().is_some_and(|o| o.inst_track());
    let ln = num(lane as f64);
    let at = at.unwrap_or(cx.playhead).max(0.0);
    match item {
        Item::Instrument(kind) => {
            if group {
                return Err("Pick a track for the instrument".into());
            }
            if is_return_or_master(lane) {
                return Err("A return track plays no instrument".into());
            }
            let mut cmds = Vec::new();
            if o.as_ref().is_some_and(|o| {
                o.plugins
                    .iter()
                    .any(|p| p.get("slot").and_then(Value::as_f64) == Some(-1.0))
            }) {
                cmds.push(obj(vec![
                    ("cmd", s("setPlugin")),
                    ("lane", ln.clone()),
                    ("slot", num(-1.0)),
                    ("plugin", Value::Null),
                ]));
            }
            cmds.push(obj(vec![
                ("cmd", s("setInstrument")),
                ("lane", ln),
                ("kind", s(kind)),
            ]));
            Ok(Plan {
                cmd: batch(name, cmds),
                status: format!("{name} loaded"),
            })
        }
        Item::Device(_) | Item::Preset(..) | Item::MidiFx(_) | Item::Plugin(_) => {
            on_chain(item, name, lane, None, None, cx, sample)
        }
        Item::Sample(_) => {
            let x = sample.ok_or("the sample wasn't read")?;
            if group {
                return Err(group_refused());
            }
            // An instrument track loads it into what it plays: a Drum Rack's selected pad, else
            // a Sampler (as Live makes a Simpler).
            if inst_track && !fresh {
                let o = o.as_ref().unwrap();
                if let Some(d) = top_instrument(o).filter(|d| kind_of(d) == "drumRack") {
                    let (rack, note) = match &cx.pad {
                        Some((r, n)) if *r == id_of(d) => (r.clone(), *n),
                        _ => (id_of(d), crate::devices::model::FIRST_PAD),
                    };
                    return plan(item, name, &Target::Pad { lane, rack, note }, cx, sample);
                }
                let mut cmds: Vec<Value> = keep_file(x).into_iter().collect();
                let sampler = o.instrument.get("kind").and_then(Value::as_str) == Some("sampler")
                    || top_instrument(o).is_some_and(|d| kind_of(d) == "sampler");
                if !sampler {
                    cmds.push(obj(vec![
                        ("cmd", s("setInstrument")),
                        ("lane", ln.clone()),
                        ("kind", s("sampler")),
                    ]));
                }
                cmds.push(obj(vec![
                    ("cmd", s("setTrackInstrument")),
                    ("lane", ln),
                    (
                        "changes",
                        obj(vec![(
                            "sampler",
                            obj(vec![
                                ("media", s(&x.media)),
                                ("name", s(&x.name)),
                                ("start", num(0.0)),
                                ("end", num(1.0)),
                                ("loopStart", num(0.0)),
                                ("loopEnd", num(1.0)),
                            ]),
                        )]),
                    ),
                ]));
                return Ok(Plan {
                    cmd: batch("Load sample", cmds),
                    status: format!("{name} in the Sampler"),
                });
            }
            if let Some(item_id) = &x.item {
                return Ok(Plan {
                    cmd: obj(vec![
                        ("cmd", s("moveClip")),
                        ("label", s("Place recording")),
                        ("id", s(item_id)),
                        ("at", num(at)),
                        ("lane", ln),
                    ]),
                    status: format!("{name} placed"),
                });
            }
            let mut cmds: Vec<Value> = keep_file(x).into_iter().collect();
            cmds.push(obj(vec![
                ("cmd", s("addClip")),
                ("lane", ln),
                ("at", num(at)),
                ("media", s(&x.media)),
                ("mime", s("audio/wav")),
                ("seconds", num((x.seconds * 1000.0).round() / 1000.0)),
                ("takeName", s(&x.name)),
                ("text", s(&x.name)),
            ]));
            Ok(Plan {
                cmd: batch("Add audio", cmds),
                status: format!("{name} added"),
            })
        }
        Item::Clip { id, midi } => {
            if group {
                return Err(group_refused());
            }
            let mut cmds = Vec::new();
            if *midi && !inst_track && !fresh {
                cmds.push(obj(vec![
                    ("cmd", s("setInstrument")),
                    ("lane", ln.clone()),
                    ("kind", s("synth")),
                ]));
            }
            if !*midi && inst_track {
                return Err("An audio clip goes on an audio track".into());
            }
            cmds.push(obj(vec![
                ("cmd", s("copyClip")),
                ("id", s(id)),
                ("at", num(at)),
                ("lane", ln),
            ]));
            Ok(Plan {
                cmd: batch(if *midi { "Add MIDI clip" } else { "Copy clip" }, cmds),
                status: format!("{name} copied"),
            })
        }
        // A MIDI clip of the person's own (browser.js loadClip): a new clip at the playhead,
        // its loop long; a synth first on a track that plays none.
        Item::UserClip(c) => {
            if group {
                return Err(group_refused());
            }
            let mut cmds = Vec::new();
            if !inst_track && !fresh {
                cmds.push(obj(vec![
                    ("cmd", s("setInstrument")),
                    ("lane", ln.clone()),
                    ("kind", s("synth")),
                ]));
            }
            let bpm = ripple_song::time::tempo_of(cx.song.room().get("tempo"))
                .get("bpm")
                .and_then(Value::as_f64)
                .unwrap_or(120.0);
            cmds.push(obj(vec![
                ("cmd", s("addMidiClip")),
                ("lane", ln),
                ("at", num(at)),
                ("len", num(c.looped * 60.0 / bpm)),
                ("name", s(&c.name)),
                ("notes", Value::Arr(c.notes.clone())),
            ]));
            Ok(Plan {
                cmd: batch("Add MIDI clip", cmds),
                status: format!("{name} added"),
            })
        }
        _ => Err(format!("{name} doesn't load")),
    }
}

/// A row loaded into a device chain.
fn on_chain(
    item: &Item,
    name: &str,
    lane: usize,
    index: Option<usize>,
    into: Option<(String, usize)>,
    cx: &Cx<'_>,
    sample: Option<&Sample>,
) -> Result<Plan, String> {
    let o = owner(cx.song, lane);
    let fresh = o.is_none();
    let group = o.as_ref().is_some_and(|o| o.group);
    let inst_track = o.as_ref().is_some_and(|o| o.inst_track());
    let ln = num(lane as f64);
    let insert = |kind: &str, settings: Option<Obj>| {
        let mut f = vec![
            ("cmd", s("insertDevice")),
            ("lane", ln.clone()),
            ("kind", s(kind)),
        ];
        if let Some(i) = index {
            f.push(("index", num(i as f64)));
        }
        if let Some((rack, chain)) = &into {
            f.push((
                "into",
                obj(vec![("rack", s(rack)), ("chain", num(*chain as f64))]),
            ));
        }
        if let Some(st) = settings {
            f.push(("settings", Value::Obj(st)));
        }
        obj(f)
    };
    match item {
        Item::Device(kind) => {
            if group {
                return Err(group_refused());
            }
            Ok(Plan {
                cmd: batch(&format!("Add {name}"), vec![insert(kind, None)]),
                status: format!("{name} added"),
            })
        }
        Item::Preset(kind, i) => {
            if group {
                return Err(group_refused());
            }
            let (pname, settings) = preset_settings(kind, *i).ok_or("no such preset")?;
            if super::content::side_of(kind) == super::content::Side::Midi && !inst_track && !fresh
            {
                return Err("MIDI effects go on an instrument track".into());
            }
            Ok(Plan {
                cmd: batch(&format!("Load {pname}"), vec![insert(kind, Some(settings))]),
                status: format!("{pname} added"),
            })
        }
        Item::MidiFx(kind) => {
            if group || is_return_or_master(lane) {
                return Err("MIDI effects go on an instrument track".into());
            }
            let mut cmds = Vec::new();
            if !inst_track && into.is_none() {
                cmds.push(obj(vec![
                    ("cmd", s("setInstrument")),
                    ("lane", ln.clone()),
                    ("kind", s("synth")),
                ]));
            }
            if kind == "midiRack" || into.is_some() {
                cmds.push(insert(kind, None));
            } else {
                cmds.push(obj(vec![
                    ("cmd", s("addMidiFx")),
                    ("lane", ln.clone()),
                    ("key", s(kind)),
                ]));
            }
            Ok(Plan {
                cmd: batch(&format!("Add {name}"), cmds),
                status: format!("{name} added"),
            })
        }
        Item::Instrument(kind) if into.is_some() => Ok(Plan {
            cmd: batch(&format!("Add {name}"), vec![insert(kind, None)]),
            status: format!("{name} added"),
        }),
        Item::Plugin(p) => {
            if !cx.native {
                return Err("VST3 plug-ins play in Ripple Workspace for Windows".into());
            }
            if group {
                return Err(group_refused());
            }
            let plug = obj(vec![
                ("path", s(&p.path)),
                ("cid", s(&p.cid)),
                ("name", s(&p.name)),
                ("instrument", Value::Bool(p.instrument)),
            ]);
            let mut cmds = Vec::new();
            let slot = if p.instrument {
                if is_return_or_master(lane) {
                    return Err("A return track plays no instrument".into());
                }
                if !inst_track {
                    cmds.push(obj(vec![
                        ("cmd", s("setInstrument")),
                        ("lane", ln.clone()),
                        ("kind", s("synth")),
                    ]));
                }
                -1.0
            } else {
                let used: Vec<f64> = o
                    .as_ref()
                    .map(|o| {
                        o.plugins
                            .iter()
                            .filter_map(|x| x.get("slot").and_then(Value::as_f64))
                            .collect()
                    })
                    .unwrap_or_default();
                let free = (0..ripple_song::devices::INSERTS as usize)
                    .find(|i| !used.contains(&(*i as f64)));
                match free {
                    Some(f) => f as f64,
                    None => {
                        return Err(format!(
                            "The {} plug-in slots are full",
                            ripple_song::devices::INSERTS
                        ))
                    }
                }
            };
            cmds.push(obj(vec![
                ("cmd", s("setPlugin")),
                ("lane", ln),
                ("slot", num(slot)),
                ("plugin", plug),
            ]));
            Ok(Plan {
                cmd: batch("Add plug-in", cmds),
                status: format!("{name} added"),
            })
        }
        // A sample, a clip or an instrument dropped on the chain: as on the track.
        _ if !is_return_or_master(lane) => on_track(item, name, lane, None, cx, sample, fresh),
        _ => Err("Only audio effects go there".into()),
    }
}

/// A row loaded into a Session View slot.
fn on_slot(
    item: &Item,
    name: &str,
    lane: usize,
    scene: &str,
    cx: &Cx<'_>,
    sample: Option<&Sample>,
) -> Result<Plan, String> {
    let o = owner(cx.song, lane);
    if o.as_ref().is_some_and(|o| o.group) {
        return Err(group_refused());
    }
    let inst_track = o.as_ref().is_some_and(|o| o.inst_track());
    let ret = is_return_or_master(lane);
    let ret_refused = || "A return track holds envelope clips (double-click an empty slot)".into();
    let set_slot = |slot: Value| {
        obj(vec![
            ("cmd", s("setSlot")),
            ("lane", num(lane as f64)),
            ("scene", s(scene)),
            ("slot", slot),
        ])
    };
    match item {
        Item::Sample(_) => {
            if ret {
                return Err(ret_refused());
            }
            if inst_track {
                return Err("An audio track takes audio clips".into());
            }
            let x = sample.ok_or("the sample wasn't read")?;
            let empty = Obj::new();
            let map =
                ripple_song::tempo::TempoMap::of_room(cx.song.room().as_obj().unwrap_or(&empty));
            let lp = map.beat_at(x.seconds) - map.beat_at(0.0);
            let mut cmds: Vec<Value> = keep_file(x).into_iter().collect();
            cmds.push(set_slot(obj(vec![
                ("kind", s("audio")),
                ("media", s(&x.media)),
                ("name", s(&x.name)),
                ("seconds", num(x.seconds)),
                ("loop", num(lp)),
            ])));
            Ok(Plan {
                cmd: batch("Add clip to slot", cmds),
                status: format!("{name} in the slot"),
            })
        }
        // One of the song's clips: a copy goes in (session.js dropClip), if the track takes it.
        Item::Clip { id, midi } => {
            if ret {
                return Err(ret_refused());
            }
            if *midi != inst_track {
                return Err(if inst_track {
                    "An instrument track takes MIDI clips".into()
                } else {
                    "An audio track takes audio clips".into()
                });
            }
            Ok(Plan {
                cmd: obj(vec![
                    ("cmd", s("clipToSlot")),
                    ("label", s("Copy clip to slot")),
                    ("id", s(id)),
                    ("lane", num(lane as f64)),
                    ("scene", s(scene)),
                ]),
                status: format!("{name} in the slot"),
            })
        }
        Item::UserClip(c) => {
            if ret {
                return Err(ret_refused());
            }
            if !inst_track {
                return Err("An instrument track takes MIDI clips".into());
            }
            Ok(Plan {
                cmd: set_slot(obj(vec![
                    ("kind", s("midi")),
                    ("name", s(&c.name)),
                    ("notes", Value::Arr(c.notes.clone())),
                    ("loop", num(c.looped)),
                ])),
                status: format!("{name} in the slot"),
            })
        }
        _ => on_track(item, name, lane, None, cx, sample, false),
    }
}

/// Hot-swap and Contextual Browsing: `item` in the place of device `id` on `lane` (a preset
/// of the same kind sets its settings, keeping its automation; another kind takes its place in
/// the chain); None: the empty place at the chain's end.
fn replace(
    item: &Item,
    name: &str,
    lane: usize,
    id: Option<&str>,
    inst: bool,
    cx: &Cx<'_>,
) -> Result<Plan, String> {
    let ln = num(lane as f64);
    if inst {
        return match item {
            Item::Instrument(_) | Item::Plugin(_) => {
                on_track(item, name, lane, None, cx, None, false)
            }
            _ => Err("Hot-Swap: pick an instrument".into()),
        };
    }
    let (kind, settings) = match item {
        Item::Device(k) | Item::MidiFx(k) => (k.clone(), None),
        Item::Preset(k, i) => {
            let (_, st) = preset_settings(k, *i).ok_or("no such preset")?;
            (k.clone(), Some(st))
        }
        Item::Plugin(_) => return on_chain(item, name, lane, None, None, cx, None),
        _ => return Err("Hot-Swap: pick an audio effect or one of its presets".into()),
    };
    let Some(id) = id else {
        let mut f = vec![("cmd", s("insertDevice")), ("lane", ln), ("kind", s(&kind))];
        if let Some(st) = settings {
            f.push(("settings", Value::Obj(st)));
        }
        return Ok(Plan {
            cmd: batch(&format!("Add {name}"), vec![obj(f)]),
            status: format!("{name} added"),
        });
    };
    let o = owner(cx.song, lane).ok_or("That device is gone")?;
    let index = o.devices.iter().position(|d| id_of(d) == id);
    let d = ripple_song::devices::flat_devices(&o.devices)
        .into_iter()
        .find(|d| id_of(d) == id)
        .cloned()
        .ok_or("That device is gone: Hot-Swap ended")?;
    if kind_of(&d) == kind && !spec::is_rack(&kind) {
        let mut ch = settings.unwrap_or_default();
        if let Some(on) = d.get("on") {
            ch.insert("on", on.clone());
        }
        return Ok(Plan {
            cmd: obj(vec![
                ("cmd", s("setDevice")),
                ("label", s(&format!("Hot-Swap {name}"))),
                ("lane", ln),
                ("id", s(id)),
                ("changes", Value::Obj(ch)),
            ]),
            status: format!("{name} in place of {}", spec::kind_name(kind_of(&d))),
        });
    }
    let mut ins = vec![
        ("cmd", s("insertDevice")),
        ("lane", ln.clone()),
        ("kind", s(&kind)),
    ];
    if let Some(i) = index {
        ins.push(("index", num(i as f64)));
    }
    if let Some(st) = settings {
        ins.push(("settings", Value::Obj(st)));
    }
    Ok(Plan {
        cmd: batch(
            &format!("Hot-Swap {name}"),
            vec![
                obj(vec![
                    ("cmd", s("deleteDevice")),
                    ("lane", ln),
                    ("id", s(id)),
                ]),
                obj(ins),
            ],
        ),
        status: format!("{name} in place of {}", spec::kind_name(kind_of(&d))),
    })
}

/// A song's audio clip as a sample (its recording: Pad, Sampler, a slot).
pub fn clip_media(song: &Song, clip: &str) -> Option<(String, String)> {
    let item = song
        .items()
        .iter()
        .find(|i| i.get("id").map(super::content::value_text).as_deref() == Some(clip))?;
    let take = active_take(item)?;
    let media = take.get("media").and_then(Value::as_str)?.to_string();
    let name = item
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("Recording")
        .to_string();
    Some((media, name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::content::Item;
    use ripple_song::json::parse;

    fn song() -> Song {
        ripple_bridge::registry::install();
        crate::open::open_text(crate::open::DEMO).unwrap()
    }

    fn cx(s: &Song) -> Cx<'_> {
        Cx {
            song: s,
            playhead: 2.0,
            native: true,
            pad: None,
        }
    }

    fn cmds(p: &Plan) -> Vec<String> {
        match p.cmd.get("cmds").and_then(Value::as_arr) {
            Some(a) => a
                .iter()
                .map(|c| c.get("cmd").and_then(Value::as_str).unwrap().to_string())
                .collect(),
            None => vec![p
                .cmd
                .get("cmd")
                .and_then(Value::as_str)
                .unwrap()
                .to_string()],
        }
    }

    fn run(s: &mut Song, p: &Plan) {
        s.apply(&p.cmd).expect("the plan runs");
    }

    #[test]
    fn a_factory_sample_is_kept_once_under_its_fixed_id() {
        let mut s = song();
        let x = sample_of(&s, &Src::Factory("kick"), "Kick", None).unwrap();
        assert_eq!(x.media, "m-ripple-kick");
        assert!(x.wav.is_some());
        let p = plan(
            &Item::Sample(Src::Factory("kick")),
            "Kick",
            &Target::Track { lane: 1, at: None },
            &cx(&s),
            Some(&x),
        )
        .unwrap();
        assert_eq!(cmds(&p), ["setFile", "addClip"]);
        assert_eq!(
            p.cmd.get("cmds").unwrap().as_arr().unwrap()[1].get("at"),
            Some(&Value::Num(2.0)),
            "at the playhead"
        );
        run(&mut s, &p);
        let again = sample_of(&s, &Src::Factory("kick"), "Kick", None).unwrap();
        assert!(again.wav.is_none(), "the song has it");
        assert_eq!(
            cmds(
                &plan(
                    &Item::Sample(Src::Factory("kick")),
                    "Kick",
                    &Target::Track {
                        lane: 0,
                        at: Some(1.0)
                    },
                    &cx(&s),
                    Some(&again)
                )
                .unwrap()
            ),
            ["addClip"]
        );
    }

    #[test]
    fn a_new_track_is_made_in_the_same_step() {
        let mut s = song();
        let n = ripple_song::lite::track_count(&s);
        let x = sample_of(&s, &Src::Factory("snare"), "Snare", None).unwrap();
        let p = plan(
            &Item::Sample(Src::Factory("snare")),
            "Snare",
            &Target::NewTrack { at: Some(0.0) },
            &cx(&s),
            Some(&x),
        )
        .unwrap();
        assert_eq!(cmds(&p), ["insertTrack", "setFile", "addClip"]);
        run(&mut s, &p);
        assert_eq!(ripple_song::lite::track_count(&s), n + 1);
        let p = plan(
            &Item::Instrument("synth".into()),
            "Synth",
            &Target::NewTrack { at: None },
            &cx(&s),
            None,
        )
        .unwrap();
        assert_eq!(cmds(&p), ["insertTrack", "setInstrument"]);
        run(&mut s, &p);
        let o = song_owners(&s).unwrap();
        assert!(o.tracks[n + 1].inst_track());
    }

    #[test]
    fn devices_presets_and_midi_effects_go_in_the_chain() {
        let mut s = song();
        let p = plan(
            &Item::Device("eq".into()),
            "EQ",
            &Target::Chain {
                lane: 0,
                index: None,
                into: None,
            },
            &cx(&s),
            None,
        )
        .unwrap();
        run(&mut s, &p);
        assert!(owner(&s, 0)
            .unwrap()
            .devices
            .iter()
            .any(|d| kind_of(d) == "eq"));
        // A MIDI effect makes the track an instrument track first.
        let p = plan(
            &Item::MidiFx("midiArp".into()),
            "Arpeggiator",
            &Target::Track { lane: 1, at: None },
            &cx(&s),
            None,
        )
        .unwrap();
        assert_eq!(cmds(&p), ["setInstrument", "addMidiFx"]);
        run(&mut s, &p);
        assert!(owner(&s, 1)
            .unwrap()
            .devices
            .iter()
            .any(|d| kind_of(d) == "midiArp"));
        // A preset: its settings over the kind's defaults.
        let with = spec::kinds().into_iter().map(|k| k.0).find(|k| {
            !spec::spec(k).presets.is_empty()
                && super::super::content::side_of(k) == super::super::content::Side::Audio
        });
        if let Some(k) = with {
            let p = plan(
                &Item::Preset(k.clone(), 0),
                "P",
                &Target::Chain {
                    lane: 2,
                    index: None,
                    into: None,
                },
                &cx(&s),
                None,
            )
            .unwrap();
            let ins = &p.cmd.get("cmds").unwrap().as_arr().unwrap()[0];
            assert!(ins.get("settings").is_some(), "{}", ins.to_json());
            run(&mut s, &p);
            assert!(owner(&s, 2)
                .unwrap()
                .devices
                .iter()
                .any(|d| kind_of(d) == k));
        }
    }

    #[test]
    fn a_group_a_return_and_a_full_set_of_slots_say_why() {
        let mut s = song();
        s.apply(&parse(r#"{"cmd":"groupTracks","lanes":[2,3]}"#).unwrap())
            .unwrap();
        let e = plan(
            &Item::Device("eq".into()),
            "EQ",
            &Target::Chain {
                lane: 2,
                index: None,
                into: None,
            },
            &cx(&s),
            None,
        )
        .unwrap_err();
        assert!(e.contains("group"), "{e}");
        let ret = crate::automation::RETURN_LANE;
        let e = plan(
            &Item::Instrument("synth".into()),
            "Synth",
            &Target::Track {
                lane: ret,
                at: None,
            },
            &cx(&s),
            None,
        )
        .unwrap_err();
        assert!(e.contains("return"), "{e}");
        let plug = std::rc::Rc::new(ripple_bridge::PluginClass {
            path: "C:/a.vst3".into(),
            cid: "01".into(),
            name: "Verb".into(),
            vendor: "V".into(),
            categories: "Fx".into(),
            instrument: false,
            error: None,
        });
        for i in 0..4 {
            let p = plan(
                &Item::Plugin(plug.clone()),
                "Verb",
                &Target::Chain {
                    lane: 0,
                    index: None,
                    into: None,
                },
                &cx(&s),
                None,
            )
            .unwrap();
            let slot = p.cmd.get("cmds").unwrap().as_arr().unwrap()[0]
                .get("slot")
                .and_then(Value::as_f64);
            assert_eq!(slot, Some(i as f64));
            run(&mut s, &p);
        }
        let e = plan(
            &Item::Plugin(plug.clone()),
            "Verb",
            &Target::Chain {
                lane: 0,
                index: None,
                into: None,
            },
            &cx(&s),
            None,
        )
        .unwrap_err();
        assert!(e.contains("full"), "{e}");
        let web = Cx {
            native: false,
            ..cx(&s)
        };
        assert!(plan(
            &Item::Plugin(plug),
            "Verb",
            &Target::Chain {
                lane: 1,
                index: None,
                into: None
            },
            &web,
            None
        )
        .is_err());
    }

    #[test]
    fn hot_swap_sets_the_same_kind_and_replaces_another_in_its_place() {
        let mut s = song();
        s.apply(&parse(r#"{"cmd":"insertDevice","lane":0,"kind":"chorus"}"#).unwrap())
            .unwrap();
        s.apply(&parse(r#"{"cmd":"insertDevice","lane":0,"kind":"eq"}"#).unwrap())
            .unwrap();
        let o = owner(&s, 0).unwrap();
        let id = id_of(o.devices.iter().find(|d| kind_of(d) == "chorus").unwrap());
        let at = o
            .devices
            .iter()
            .position(|d| kind_of(d) == "chorus")
            .unwrap();
        let t = Target::Replace {
            lane: 0,
            id: Some(id.clone()),
            inst: false,
        };
        let p = plan(&Item::Device("chorus".into()), "Chorus", &t, &cx(&s), None).unwrap();
        assert_eq!(cmds(&p), ["setDevice"]);
        let p = plan(&Item::Device("phaser".into()), "Phaser", &t, &cx(&s), None).unwrap();
        assert_eq!(cmds(&p), ["deleteDevice", "insertDevice"]);
        run(&mut s, &p);
        let o = owner(&s, 0).unwrap();
        assert_eq!(kind_of(&o.devices[at]), "phaser", "in its place");
        assert!(!o.devices.iter().any(|d| kind_of(d) == "chorus"));
        let e = plan(
            &Item::Sample(Src::Factory("kick")),
            "Kick",
            &t,
            &cx(&s),
            None,
        )
        .unwrap_err();
        assert!(e.contains("Hot-Swap"));
    }

    #[test]
    fn a_sample_on_an_instrument_track_goes_in_its_sampler_and_into_a_slot() {
        let mut s = song();
        s.apply(&parse(r#"{"cmd":"setInstrument","lane":0,"kind":"synth"}"#).unwrap())
            .unwrap();
        let x = sample_of(&s, &Src::Factory("clap"), "Clap", None).unwrap();
        let p = plan(
            &Item::Sample(Src::Factory("clap")),
            "Clap",
            &Target::Track { lane: 0, at: None },
            &cx(&s),
            Some(&x),
        )
        .unwrap();
        assert_eq!(cmds(&p), ["setFile", "setInstrument", "setTrackInstrument"]);
        run(&mut s, &p);
        let x = sample_of(&s, &Src::Factory("clap"), "Clap", None).unwrap();
        let empty = ripple_song::Obj::new();
        let scene = ripple_song::session::session_of(s.room().as_obj().unwrap_or(&empty))
            .get("scenes")
            .and_then(Value::as_arr)
            .and_then(|a| a.first())
            .and_then(|sc| sc.get("id"))
            .map(super::super::content::value_text);
        if let Some(scene) = scene {
            let p = plan(
                &Item::Sample(Src::Factory("clap")),
                "Clap",
                &Target::Slot { lane: 1, scene },
                &cx(&s),
                Some(&x),
            )
            .unwrap();
            assert_eq!(cmds(&p), ["setSlot"]);
            run(&mut s, &p);
        }
        // A file that can't be read says so (here: no MP3 in it).
        let e = sample_of(
            &s,
            &Src::Bytes(std::rc::Rc::new(b"ID3 not a wav".to_vec())),
            "Song",
            None,
        )
        .unwrap_err();
        assert!(e.contains("MP3"), "{e}");
    }
}
