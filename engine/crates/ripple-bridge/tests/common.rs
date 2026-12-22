//! What the bridge's tests share: the demo song, a small engine, random edits.
#![allow(dead_code)]

use ripple_bridge::{Audio, EngineBridge, NativeBridge, SongChange};
use ripple_song::{json, Song, Value};

/// The sample song (core/samples/demo.briktion), logging its ops.
pub fn demo() -> Song {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../core/samples/demo.briktion"
    );
    let text = std::fs::read_to_string(path).expect("the demo song");
    ripple_bridge::registry::install();
    let mut song = Song::open(&text, 1_765_000_000_000.0, 7).expect("it opens");
    song.set_logging(true);
    song
}

/// An engine of the desktop's kind, smaller (tests make several).
pub fn config() -> ripple_engine::Config {
    ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    }
}

pub fn manual() -> NativeBridge {
    NativeBridge::manual_with(config())
}

/// Root mean square of a stretch.
pub fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64).sqrt()
}

/// A small xorshift (seeded, the same on every machine).
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn bits(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.bits() % n.max(1)
    }
    pub fn unit(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The ids of the song's audio clips and MIDI clips.
fn clip_ids(song: &Song) -> (Vec<String>, Vec<String>) {
    let audio = song
        .items()
        .iter()
        .filter(|i| i.get("at").is_some_and(|a| !a.is_null()))
        .filter_map(|i| i.get("id").and_then(Value::as_str).map(String::from))
        .collect();
    let midi = song
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map(|l| {
            l.iter()
                .filter_map(|c| c.get("id").and_then(Value::as_str).map(String::from))
                .collect()
        })
        .unwrap_or_default();
    (audio, midi)
}

/// One random edit as a ripple-song command (tracks inserted, moved, deleted and grouped
/// among mixer, clip, MIDI, tempo, loop, automation, return and master edits, tracks frozen
/// and switched off), or an undo or
/// redo. Its change for the bridge.
pub fn random_edit(song: &mut Song, rng: &mut Rng) -> SongChange {
    let lanes = ripple_song::lite::track_count(song) as u64;
    let lane = rng.below(lanes.min(12));
    let (audio, midi) = clip_ids(song);
    let pick = |rng: &mut Rng, l: &[String]| l.get(rng.below(l.len() as u64) as usize).cloned();
    let media = ["m-kick", "m-bass", "m-pad", "m-idea"][rng.below(4) as usize];
    let r = rng.unit();
    let k = rng.below(50);
    if k >= 46 {
        return session_edit(song, rng, k - 46, lane, r);
    }
    if k >= 32 {
        return device_edit(song, rng, k - 32, lane, r);
    }
    let cmd = match k {
        0 => format!(
            r#"{{"cmd":"setTrack","lane":{lane},"changes":{{"gain":{:.3}}}}}"#,
            r * 2.0
        ),
        1 => format!(
            r#"{{"cmd":"setTrack","lane":{lane},"changes":{{"pan":{:.3}}}}}"#,
            r * 2.0 - 1.0
        ),
        2 => format!(
            r#"{{"cmd":"setTrack","lane":{lane},"changes":{{"mute":{}}}}}"#,
            r < 0.5
        ),
        3 => format!(
            r#"{{"cmd":"setTrack","lane":{lane},"changes":{{"solo":{}}}}}"#,
            r < 0.3
        ),
        4 => format!(
            r#"{{"cmd":"setTrack","lane":{lane},"changes":{{"sends":[{:.2},{:.2}]}}}}"#,
            r,
            1.0 - r
        ),
        5 if r < 0.4 => format!(
            r#"{{"cmd":"setTrack","lane":{lane},"changes":{{"active":{}}}}}"#,
            r < 0.3
        ),
        // Frozen (its recording plays in place of its clips; a group's tracks rest) and
        // unfrozen. Unwarped: a warped one plays Complex, whose hop grid follows the clip's
        // number (history), so the oracle compares those (frozen-tempo).
        5 if r < 0.75 => format!(
            r#"{{"cmd":"setFrozen","lane":{lane},"frozen":{{"media":"{media}","at":{:.2},"len":2,"hits":[0,0.5]}}}}"#,
            r
        ),
        5 => format!(r#"{{"cmd":"setFrozen","lane":{lane},"frozen":null}}"#),
        6 => format!(
            r#"{{"cmd":"addClip","lane":{lane},"at":{:.2},"media":"{media}","seconds":2}}"#,
            r * 6.0
        ),
        7 | 8 => match pick(rng, &audio) {
            Some(id) => format!(
                r#"{{"cmd":"moveClip","id":"{id}","at":{:.2},"lane":{lane}}}"#,
                r * 6.0
            ),
            None => return SongChange::default(),
        },
        9 => match pick(rng, &audio) {
            Some(id) => format!(
                r#"{{"cmd":"trimClip","id":"{id}","start":{:.2},"end":{:.2}}}"#,
                r * 0.5,
                1.0 + r
            ),
            None => return SongChange::default(),
        },
        10 => match pick(rng, &audio) {
            Some(id) => format!(
                r#"{{"cmd":"fadeClip","id":"{id}","fadeIn":{:.2},"fadeOut":{:.2}}}"#,
                r * 0.3,
                0.2
            ),
            None => return SongChange::default(),
        },
        11 => match pick(rng, &audio) {
            Some(id) => format!(
                r#"{{"cmd":"setCrossfade","id":"{id}","seconds":{:.2}}}"#,
                r * 0.5
            ),
            None => return SongChange::default(),
        },
        12 => match pick(rng, &audio) {
            Some(id) => format!(r#"{{"cmd":"removeClip","id":"{id}"}}"#),
            None => return SongChange::default(),
        },
        13 => format!(
            r#"{{"cmd":"addMidiClip","lane":{lane},"at":{:.2},"len":2,"notes":[{{"p":{},"t":0,"d":1,"v":100}},{{"p":67,"t":1.5,"d":0.5,"v":80,"chance":0.5}}]}}"#,
            r * 5.0,
            48 + rng.below(24)
        ),
        14 => match pick(rng, &midi) {
            Some(id) => format!(
                r#"{{"cmd":"updateMidi","id":"{id}","changes":{{"notes":[{{"p":{},"t":0.5,"d":1,"v":90}}],"cc":{{"cc1":[[0,0],[2,127]]}}}}}}"#,
                40 + rng.below(40)
            ),
            None => return SongChange::default(),
        },
        15 => format!(
            r#"{{"cmd":"setTrackInstrument","lane":{lane},"changes":{{"instrument":{{"cutoff":{}}}}}}}"#,
            300 + rng.below(4000)
        ),
        16 => format!(
            r#"{{"cmd":"insertTrack","lane":{lane},"midi":{}}}"#,
            r < 0.5
        ),
        17 => format!(r#"{{"cmd":"deleteTracks","lanes":[{lane}]}}"#),
        18 => format!(
            r#"{{"cmd":"moveTracks","lanes":[{lane}],"to":{}}}"#,
            rng.below(lanes)
        ),
        19 => format!(
            r#"{{"cmd":"groupTracks","lanes":[{lane},{}]}}"#,
            (lane + 1).min(lanes - 1)
        ),
        20 => format!(r#"{{"cmd":"ungroup","lane":{lane}}}"#),
        21 => format!(
            r#"{{"cmd":"setTempo","changes":{{"bpm":{}}}}}"#,
            80 + rng.below(80)
        ),
        22 => format!(
            r#"{{"cmd":"setLoop","changes":{{"start":{:.2},"end":{:.2},"on":{}}}}}"#,
            r,
            2.0 + r * 4.0,
            r < 0.5
        ),
        23 => format!(
            r#"{{"cmd":"setAutomation","lane":{lane},"key":"gain","points":[[0,{:.2}],[2,{:.2}]]}}"#,
            r,
            1.0 - r
        ),
        24 => format!(
            r#"{{"cmd":"setMaster","changes":{{"gain":{:.2},"crossfader":{:.2}}}}}"#,
            0.5 + r,
            r * 2.0 - 1.0
        ),
        25 => format!(
            r#"{{"cmd":"setReturn","index":0,"changes":{{"gain":{:.2}}}}}"#,
            r
        ),
        26 => format!(
            r#"{{"cmd":"setTrack","lane":{lane},"changes":{{"xfade":"{}"}}}}"#,
            if r < 0.5 { "A" } else { "B" }
        ),
        27 | 28 => {
            if std::env::var("BRIDGE_PRINT").is_ok() {
                eprintln!("{}", if k == 27 { "undo" } else { "redo" });
            }
            if k == 27 {
                song.undo();
            } else {
                song.redo();
            }
            return SongChange::ops(song.take_log());
        }
        // A recording warped (Seg. BPM, transposed) or not, and a warp marker. Only the modes
        // whose sound doesn't depend on the clip's number: Complex, Complex Pro and Texture move
        // their hop grid by it (stretch.rs stagger), and an edited song numbers its clips by
        // its history, a fresh one in order (the oracle plays those modes against the page).
        30 => match pick(rng, &audio) {
            Some(id) => format!(
                r#"{{"cmd":"setWarp","id":"{id}","changes":{{"on":{},"mode":"{}","bpm":{},"transpose":{}}}}}"#,
                r < 0.8,
                ["beats", "tones", "repitch"][rng.below(3) as usize],
                90 + rng.below(60),
                rng.below(7) as i64 - 3
            ),
            None => return SongChange::default(),
        },
        31 => match pick(rng, &audio) {
            Some(id) => format!(
                r#"{{"cmd":"addWarpMarker","id":"{id}","s":{:.3}}}"#,
                0.2 + r
            ),
            None => return SongChange::default(),
        },
        _ => format!(
            r#"{{"cmd":"setTrackDelay","lane":{lane},"ms":{:.1}}}"#,
            r * 20.0 - 10.0
        ),
    };
    applied(song, &cmd)
}

fn applied(song: &mut Song, cmd: &str) -> SongChange {
    if std::env::var("BRIDGE_PRINT").is_ok() {
        eprintln!("{cmd}");
    }
    let mut change = SongChange::default();
    if let Ok(answer) = song.apply(&json::parse(cmd).expect(cmd)) {
        change.note_answer(&answer);
    }
    change.ops = song.take_log();
    change
}

/// One random Session view edit: a MIDI or audio slot set, its follow action changed, a slot
/// cleared or moved, a scene added.
fn session_edit(song: &mut Song, rng: &mut Rng, k: u64, lane: u64, r: f64) -> SongChange {
    let scene = format!("scene-{}", 1 + rng.below(4));
    let media = ["m-kick", "m-bass", "m-pad", "m-idea"][rng.below(4) as usize];
    let cmd = match k {
        0 => format!(
            r#"{{"cmd":"setSlot","lane":{lane},"scene":"{scene}","slot":{{"kind":"midi","loop":{},"notes":[{{"p":{},"t":0,"d":1,"v":100}},{{"p":64,"t":1.5,"d":0.5,"v":70,"chance":0.5}}]}}}}"#,
            2 + rng.below(3) * 2,
            48 + rng.below(24)
        ),
        1 => format!(
            r#"{{"cmd":"setSlot","lane":{lane},"scene":"{scene}","slot":{{"kind":"audio","media":"{media}","seconds":2,"offset":{:.2},"len":1,"loop":4,"gain":{:.2}}}}}"#,
            r * 0.5,
            0.5 + r
        ),
        2 => format!(
            r#"{{"cmd":"updateSlot","lane":{lane},"scene":"{scene}","changes":{{"follow":{{"on":true,"a":"next","times":{}}},"launch":{{"legato":{}}}}}}}"#,
            1 + rng.below(3),
            r < 0.5
        ),
        _ => format!(r#"{{"cmd":"clearSlot","lane":{lane},"scene":"{scene}"}}"#),
    };
    applied(song, &cmd)
}

/// Effects and racks the device edits insert: those whose sound depends only on what they were
/// told and heard. (Not the ones with a free-running LFO or noise, such as Chorus, Phaser,
/// Auto Filter, Redux, Erosion, the Vocoder's noise or MIDI Random, nor Gate, which a new one opens from where one that heard silence holds shut, nor Delay or Echo, whose time glides to a new tempo's as it plays: they run on while the engine is stopped, so an engine that
/// ran longer holds another phase and the two renders differ by it, as two page engines do.)
const EFFECTS: [&str; 14] = [
    "eq",
    "comp",
    "saturator",
    "reverb",
    "clipper",
    "eqThree",
    "channelEq",
    "rack",
    "eq8",
    "utility",
    "limiter",
    "overdrive",
    "glue",
    "cabinet",
];
/// Instruments `setInstrument` puts on a track.
const INSTRUMENTS: [&str; 9] = [
    "synth",
    "sampler",
    "drums",
    "wavetable",
    "drift",
    "fm",
    "analog",
    "mallet",
    "electric",
];

/// The devices (ids, kinds) of the owner on `lane` (a track, a return, the master).
fn devices_of(song: &Song, lane: f64) -> Vec<(String, String)> {
    ripple_bridge::registry::install();
    let Ok(o) = ripple_song::devices::song_owners(song) else {
        return vec![];
    };
    let owner = if lane == 65535.0 {
        Some(&o.master)
    } else if lane >= 4096.0 {
        o.returns.get(lane as usize - 4096)
    } else {
        o.tracks.iter().find(|t| t.lane == lane)
    };
    fn walk(list: &[Value], out: &mut Vec<(String, String)>) {
        for d in list {
            let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            out.push((s("id"), s("kind")));
            for c in d
                .get("chains")
                .and_then(Value::as_arr)
                .into_iter()
                .flatten()
            {
                walk(
                    c.get("devices").and_then(Value::as_arr).map_or(&[], |v| v),
                    out,
                );
            }
        }
    }
    let mut out = vec![];
    if let Some(o) = owner {
        walk(&o.devices, &mut out);
    }
    out
}

/// One random device edit (M29-M31's families): devices inserted, set, moved, removed and
/// grouped on tracks, returns and the master; racks with chains, macros mapped and turned;
/// instruments chosen and set; MIDI effects; device automation.
fn device_edit(song: &mut Song, rng: &mut Rng, k: u64, lane: u64, r: f64) -> SongChange {
    ripple_bridge::registry::install();
    let owner = match rng.below(6) {
        0 => 4096.0 + rng.below(2) as f64,
        1 => 65535.0,
        _ => lane as f64,
    };
    let have = devices_of(song, owner);
    let pick = |rng: &mut Rng| {
        have.get(rng.below(have.len().max(1) as u64) as usize)
            .cloned()
    };
    let rack = have
        .iter()
        .find(|(_, kind)| kind == "rack")
        .map(|(id, _)| id.clone());
    let effect = EFFECTS[rng.below(EFFECTS.len() as u64) as usize];
    // (Not Dry/Wet: a change of it ramps over the next block the device hears, and a device
    // nothing reaches isn't run, so it ramps when sound comes, where a fresh engine's device
    // starts at the value.)
    let field = ["drive", "size", "threshold", "time", "mid"][rng.below(5) as usize];
    let n = rng.below(4);
    let cmd = match k {
        0 | 1 => {
            format!(r#"{{"cmd":"insertDevice","lane":{owner},"kind":"{effect}","index":{n}}}"#)
        }
        2 => match pick(rng) {
            Some((id, _)) => format!(
                r#"{{"cmd":"setDevice","lane":{owner},"id":"{id}","changes":{{"on":{},"drive":{:.1},"mid":{:.1},"size":{:.2},"time":{:.2},"threshold":{:.1}}}}}"#,
                r > 0.2,
                r * 20.0,
                r * 12.0 - 6.0,
                r,
                r,
                -r * 30.0
            ),
            None => return SongChange::default(),
        },
        3 => match pick(rng) {
            Some((id, _)) => format!(r#"{{"cmd":"deleteDevice","lane":{owner},"id":"{id}"}}"#),
            None => return SongChange::default(),
        },
        4 => match pick(rng) {
            Some((id, _)) => {
                format!(r#"{{"cmd":"placeDevice","lane":{owner},"id":"{id}","index":{n}}}"#)
            }
            None => return SongChange::default(),
        },
        5 => match pick(rng) {
            Some((id, _)) => format!(r#"{{"cmd":"groupDevices","lane":{owner},"ids":["{id}"]}}"#),
            None => return SongChange::default(),
        },
        6 => match &rack {
            Some(rk) => format!(
                r#"{{"cmd":"insertDevice","lane":{owner},"kind":"{effect}","into":{{"rack":"{rk}","chain":0}}}}"#
            ),
            None => format!(r#"{{"cmd":"insertDevice","lane":{owner},"kind":"rack"}}"#),
        },
        7 => match (&rack, pick(rng)) {
            (Some(rk), Some((id, _))) if &id != rk => format!(
                r#"{{"cmd":"mapMacro","lane":{owner},"rack":"{rk}","macro":{n},"device":"{id}","field":"{field}"}}"#
            ),
            _ => return SongChange::default(),
        },
        8 => match &rack {
            Some(rk) => format!(
                r#"{{"cmd":"setMacro","lane":{owner},"rack":"{rk}","macro":{n},"changes":{{"value":{r:.2}}}}}"#
            ),
            None => return SongChange::default(),
        },
        9 => format!(
            r#"{{"cmd":"setInstrument","lane":{lane},"kind":"{}"}}"#,
            INSTRUMENTS[rng.below(INSTRUMENTS.len() as u64) as usize]
        ),
        10 => format!(
            r#"{{"cmd":"setTrackInstrument","lane":{lane},"changes":{{"instrument":{{"cutoff":{},"attack":{:.3},"gain":{:.2}}}}}}}"#,
            (200.0 + r * 8000.0).round(),
            r * 0.2,
            0.3 + r
        ),
        11 => format!(
            r#"{{"cmd":"addMidiFx","lane":{lane},"key":"{}"}}"#,
            [
                "midiArp",
                "midiChord",
                "midiScale",
                "midiLength",
                "midiPitch",
                "midiVelocity"
            ][rng.below(6) as usize]
        ),
        12 => match pick(rng) {
            Some((id, _)) => format!(
                r#"{{"cmd":"setAutomation","lane":{owner},"key":"dev:{id}:{field}","points":[[0,{:.2}],[2,{:.2}]]}}"#,
                r,
                1.0 - r
            ),
            None => return SongChange::default(),
        },
        _ => match pick(rng) {
            Some((id, _)) => format!(r#"{{"cmd":"duplicateDevice","lane":{owner},"id":"{id}"}}"#),
            None => return SongChange::default(),
        },
    };
    applied(song, &cmd)
}

/// Plays a bridge's engine from the start for `frames` (a manual one).
pub fn play_from_start(b: &mut NativeBridge, frames: usize) -> Audio {
    b.process(256); // what was sent goes in first, stopped
    b.locate(0);
    b.play();
    let out = b.process(frames);
    b.stop();
    b.process(128);
    out
}

/// The first frame where two renders differ, if any.
pub fn first_difference(a: &Audio, b: &Audio) -> Option<usize> {
    (0..a.frames().max(b.frames())).find(|&i| {
        a.left.get(i).map(|x| x.to_bits()) != b.left.get(i).map(|x| x.to_bits())
            || a.right.get(i).map(|x| x.to_bits()) != b.right.get(i).map(|x| x.to_bits())
    })
}
