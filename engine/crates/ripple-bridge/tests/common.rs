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
/// among mixer, clip, MIDI, tempo, loop, automation, return and master edits), or an undo or
/// redo. Its change for the bridge.
pub fn random_edit(song: &mut Song, rng: &mut Rng) -> SongChange {
    let lanes = ripple_song::lite::track_count(song) as u64;
    let lane = rng.below(lanes.min(12));
    let (audio, midi) = clip_ids(song);
    let pick = |rng: &mut Rng, l: &[String]| l.get(rng.below(l.len() as u64) as usize).cloned();
    let media = ["m-kick", "m-bass", "m-pad", "m-idea"][rng.below(4) as usize];
    let r = rng.unit();
    let k = rng.below(30);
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
        5 => format!(
            r#"{{"cmd":"setTrack","lane":{lane},"changes":{{"active":{}}}}}"#,
            r < 0.7
        ),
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
            if k == 27 {
                song.undo();
            } else {
                song.redo();
            }
            return SongChange::ops(song.take_log());
        }
        _ => format!(
            r#"{{"cmd":"setTrackDelay","lane":{lane},"ms":{:.1}}}"#,
            r * 20.0 - 10.0
        ),
    };
    let mut change = SongChange::default();
    if let Ok(answer) = song.apply(&json::parse(&cmd).expect(&cmd)) {
        change.note_answer(&answer);
    }
    change.ops = song.take_log();
    change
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
