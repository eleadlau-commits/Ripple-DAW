//! What the song sync and the bridge tell the engine: the page's engine messages
//! (`app/web/lite/engine.js`, `app/web/engine-worklet.js`, `ripple_native::Msg`) as one typed
//! list. [`EngineMsg::to_json`] writes the message the AudioWorklet takes (the WebBridge posts
//! it); on the desktop [`EngineMsg::to_native`] makes the `ripple_native::Msg` the backend
//! handles, in process, with no text in between.

use crate::SampleId;
use serde_json::{json, Value};

/// A built-in synth's settings as core/lite.js synthOf makes them (the `instrument` message's
/// `synth`).
#[derive(Clone, Debug, PartialEq)]
pub struct Synth {
    pub osc1: String,
    pub osc2: String,
    pub semis: f64,
    pub cents: f64,
    pub mix: f64,
    pub sub: f64,
    pub cutoff: f64,
    pub resonance: f64,
    pub filter_env: f64,
    pub velocity_filter: f64,
    /// attack, decay, sustain, release.
    pub amp: [f64; 4],
    pub filter: [f64; 4],
    pub gain: f64,
}

/// A warped clip's warp as the engine takes it (song.js warpOf, engine.js addClip's `warp`):
/// warped by the engine as it plays, from the recording, placed by beats.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipWarp {
    /// 0 Beats, 1 Tones, 2 Complex, 3 Re-Pitch, 6 Complex Pro, 7 Texture.
    pub mode: u32,
    /// The song beat of the recording's first frame.
    pub beat0: f64,
    /// Where the clip plays, song beats.
    pub from: f64,
    pub to: f64,
    /// Its warp markers: (beat of the recording, frame of the recording).
    pub points: Vec<(f64, f64)>,
    /// The spectral modes' (all but Tones and Re-Pitch) hits and sound.
    pub sound: Option<WarpSound>,
}

/// song.js warpSound, and the hits (frames of the recording) Beats cuts and Complex starts
/// its phases afresh at.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpSound {
    pub marks: Vec<f64>,
    pub envelope: f64,
    pub transpose: f64,
    pub formants: f64,
}

impl ClipWarp {
    /// As engine.js addClip's `warp`.
    pub fn to_json(&self) -> Value {
        let mut m = json!({ "mode": self.mode, "beat0": self.beat0, "from": self.from, "to": self.to,
            "points": self.points.iter().map(|&(b, f)| json!([b, f])).collect::<Vec<_>>() });
        if let Some(s) = &self.sound {
            m["marks"] = json!(s.marks);
            m["envelope"] = json!(s.envelope);
            m["transpose"] = json!(s.transpose);
            m["formants"] = json!(s.formants);
        }
        m
    }

    /// song.js sameWarp: whether two warps play the same in the engine (the same markers,
    /// mode, hits and sound; places within a thousandth of a beat).
    pub fn same(&self, o: &ClipWarp) -> bool {
        if self.mode != o.mode || self.points != o.points {
            return false;
        }
        let sound = |w: &ClipWarp| {
            w.sound
                .as_ref()
                .map(|s| (s.envelope, s.transpose, s.formants))
        };
        if sound(self) != sound(o) {
            return false;
        }
        fn marks(w: &ClipWarp) -> &[f64] {
            w.sound.as_ref().map_or(&[], |s| &s.marks)
        }
        marks(self) == marks(o)
            && (self.beat0 - o.beat0).abs() < 1e-3
            && (self.from - o.from).abs() < 1e-3
            && (self.to - o.to).abs() < 1e-3
    }
}

/// One engine message. Frames are at 48 kHz; lanes as the page numbers them (a track, a return
/// at `RETURN_LANE + r`, the master at `MASTER_TRACK`).
#[derive(Clone, Debug, PartialEq)]
pub enum EngineMsg {
    /// An audio clip (`clip`): `sample` is the bridge's id for its audio.
    Clip {
        track: usize,
        clip: u32,
        sample: SampleId,
        start: u64,
        offset: u64,
        len: u64,
        gain: f32,
        fade_in: u64,
        fade_out: u64,
        power_in: bool,
        power_out: bool,
        /// Clip envelopes: (frame from where the engine's clip starts, value).
        gain_env: Vec<(u64, f32)>,
        pan_env: Vec<(u64, f32)>,
        /// A warped clip: how the engine warps it as it plays (song.js warpOf); None plays
        /// the sample as it is.
        warp: Option<ClipWarp>,
    },
    Remove {
        track: usize,
        clip: u32,
    },
    Move {
        track: usize,
        clip: u32,
        start: u64,
    },
    /// A MIDI clip: notes [start, len (frames from the clip's start), pitch code, velocity
    /// 0..1]; controls [frame, kind, number, value].
    Midi {
        track: usize,
        clip: u32,
        start: u64,
        len: u64,
        notes: Vec<[f64; 4]>,
        controls: Vec<[f64; 4]>,
    },
    MidiRemove {
        track: usize,
        clip: u32,
    },
    MidiMove {
        track: usize,
        clip: u32,
        start: u64,
    },
    /// The engine may let go of a sample nothing plays any more.
    Free {
        sample: SampleId,
    },
    /// Every clip off every track (another song opens).
    Clear,
    Play,
    Stop,
    Seek {
        frame: u64,
        seq: u64,
    },
    Master {
        gain: f32,
    },
    Gain {
        track: usize,
        gain: f32,
    },
    Pan {
        track: usize,
        pan: f32,
    },
    Mute {
        track: usize,
        on: bool,
    },
    Solo {
        track: usize,
        on: bool,
    },
    Active {
        track: usize,
        on: bool,
    },
    /// A frozen group's track heard only through its sends (lite.js sendsOnly).
    SendsOnly {
        track: usize,
        on: bool,
    },
    TrackDelay {
        track: usize,
        frames: i32,
    },
    /// A track's (or return's) sends (`fx` with sends only).
    Sends {
        track: usize,
        sends: Vec<f32>,
        sends_pre: Vec<bool>,
    },
    /// Where a track plays: a group's lane, or -1 the master (`fx` with output only).
    Output {
        track: usize,
        output: i64,
    },
    /// A track's routes (core/lite.js routeOf): Audio From (`from`, `tap`), MIDI From and To,
    /// crossfader side, sidechains' sources.
    Route {
        track: usize,
        from: i64,
        tap: u32,
        midi_from: i64,
        midi_to: i64,
        side: u32,
        keys: Vec<Vec<i64>>,
        key_taps: Vec<u32>,
    },
    /// A return's side of the crossfader only (0 none, 1 A, 2 B).
    Side {
        track: usize,
        side: u32,
    },
    Monitor {
        track: usize,
        mode: String,
    },
    /// Ext. Out (the desktop app): the interface's pair, 0 the master.
    ExtOut {
        track: usize,
        pair: u8,
    },
    /// A track's built-in instrument (none: an audio track), and which kind plays.
    Instrument {
        track: usize,
        synth: Option<Synth>,
        kind: String,
    },
    /// A lane's automation of `param` (0 fader, 1 pan, 2.. sends): (frame, value, curve);
    /// none takes it off.
    Automation {
        track: usize,
        param: usize,
        points: Vec<[f64; 3]>,
    },
    /// The song's tempo all at once (song.js timingMessage): points [beat, bpm, ramp],
    /// meters [bar, beats, unit]; `keep` keeps the playhead on its beat.
    Timing {
        bpm: f64,
        beats: u32,
        unit: u32,
        offset: u64,
        points: Vec<[f64; 3]>,
        meters: Vec<[f64; 3]>,
        keep: bool,
        seq: Option<u64>,
    },
    /// Loop playback between two frames; equal frames turn it off.
    Loop {
        start: u64,
        end: u64,
    },
    /// The punch locators (-1 off).
    Punch {
        start: i64,
        end: i64,
    },
    Crossfader {
        pos: f32,
    },
    Metronome {
        on: bool,
    },
    CountIn {
        frames: u64,
    },
    /// A track's audio input: an interface channel (none: no input), and whether a pair.
    Input {
        track: usize,
        channel: Option<i32>,
        stereo: bool,
    },
    Arm {
        track: usize,
        on: bool,
    },
    Record {
        on: bool,
    },
    /// A note played live on a track that listens (velocity 0 lets it go).
    Note {
        track: usize,
        pitch: u8,
        velocity: f32,
    },
    /// A note played at once, armed or not (a click on a pad).
    Audition {
        track: usize,
        pitch: u8,
        velocity: f32,
    },
    /// Every track renumbered at once (lane i becomes `to[i]`).
    Relane {
        to: Vec<u32>,
    },
    /// A VST3 plug-in in a track's slot (-1 the instrument), or none (no path). Desktop only.
    Plugin {
        track: usize,
        slot: i32,
        path: Option<String>,
        cid: Option<String>,
        state: Option<Vec<u8>>,
        in_app: bool,
    },
    /// A plug-in's parameter set now (normalised 0..1). Desktop only.
    Param {
        track: usize,
        slot: i32,
        id: u32,
        value: f64,
    },
    /// Any other of the page's messages, as the page writes it (devices, instruments, session
    /// slots...): `samples` are the bridge's ids it names (under a key `sample`, anywhere in it),
    /// which the WebBridge puts the worklet's own ids in place of.
    Json {
        msg: Value,
        samples: Vec<SampleId>,
    },
}

fn env_json(e: &[(u64, f32)]) -> Value {
    Value::Array(e.iter().map(|&(f, v)| json!([f, v])).collect())
}

impl Synth {
    /// As the `instrument` message's `synth`.
    pub fn to_json_value(&self) -> Value {
        self.to_json()
    }
    fn to_json(&self) -> Value {
        let adsr = |a: &[f64; 4]| json!({ "attack": a[0], "decay": a[1], "sustain": a[2], "release": a[3] });
        json!({
            "osc1": self.osc1, "osc2": self.osc2, "semis": self.semis, "cents": self.cents,
            "mix": self.mix, "sub": self.sub, "cutoff": self.cutoff, "resonance": self.resonance,
            "filterEnv": self.filter_env, "velocityFilter": self.velocity_filter,
            "amp": adsr(&self.amp), "filter": adsr(&self.filter), "gain": self.gain,
        })
    }
}

impl EngineMsg {
    /// The samples it names (so it waits for their engine ids on the web).
    pub fn samples(&self) -> Vec<SampleId> {
        match self {
            EngineMsg::Clip { sample, .. } | EngineMsg::Free { sample } => vec![*sample],
            EngineMsg::Json { samples, .. } => samples.clone(),
            _ => Vec::new(),
        }
    }

    /// A page message naming `samples` (the bridge's ids, under keys `sample`).
    pub fn json(msg: Value, samples: Vec<SampleId>) -> Self {
        EngineMsg::Json { msg, samples }
    }

    /// The message with each sample id (a key `sample` holding one of `samples`) mapped.
    pub fn with_samples(&self, map: &dyn Fn(SampleId) -> u32) -> Value {
        fn walk(v: &mut Value, ids: &[SampleId], map: &dyn Fn(SampleId) -> u32) {
            match v {
                Value::Object(o) => {
                    for (k, x) in o.iter_mut() {
                        if k == "sample" {
                            if let Some(s) = x.as_u64() {
                                if ids.contains(&(s as SampleId)) {
                                    *x = json!(map(s as SampleId));
                                    continue;
                                }
                            }
                        }
                        walk(x, ids, map);
                    }
                }
                Value::Array(a) => a.iter_mut().for_each(|x| walk(x, ids, map)),
                _ => {}
            }
        }
        let mut v = self.to_json();
        let ids = self.samples();
        if let EngineMsg::Json { .. } = self {
            walk(&mut v, &ids, map);
        } else if let Some(&s) = ids.first() {
            v["sample"] = json!(map(s));
        }
        v
    }

    /// The message as the AudioWorklet (and ripple_native::Msg's JSON) takes it. `sample` is
    /// written as given: the WebBridge puts the worklet's own id in first.
    pub fn to_json(&self) -> Value {
        use EngineMsg::*;
        match self {
            Clip {
                track,
                clip,
                sample,
                start,
                offset,
                len,
                gain,
                fade_in,
                fade_out,
                power_in,
                power_out,
                gain_env,
                pan_env,
                warp,
            } => {
                let mut m = json!({ "type": "clip", "track": track, "clip": clip, "sample": sample,
                    "start": start, "offset": offset, "len": len, "gain": gain, "fadeIn": fade_in, "fadeOut": fade_out });
                // Only what a clip's shape has (engine.js clipShapeOf).
                if *power_in {
                    m["powerIn"] = json!(true);
                }
                if *power_out {
                    m["powerOut"] = json!(true);
                }
                if !gain_env.is_empty() {
                    m["gainEnv"] = env_json(gain_env);
                }
                if !pan_env.is_empty() {
                    m["panEnv"] = env_json(pan_env);
                }
                if let Some(w) = warp {
                    m["warp"] = w.to_json();
                }
                m
            }
            Remove { track, clip } => json!({ "type": "remove", "track": track, "clip": clip }),
            Move { track, clip, start } => {
                json!({ "type": "move", "track": track, "clip": clip, "start": start })
            }
            Midi {
                track,
                clip,
                start,
                len,
                notes,
                controls,
            } => json!({ "type": "midi", "track": track, "clip": clip, "start": start, "len": len,
                "notes": notes, "controls": controls }),
            MidiRemove { track, clip } => {
                json!({ "type": "midiremove", "track": track, "clip": clip })
            }
            MidiMove { track, clip, start } => {
                json!({ "type": "midimove", "track": track, "clip": clip, "start": start })
            }
            Free { sample } => json!({ "type": "free", "sample": sample }),
            Clear => json!({ "type": "clear" }),
            Play => json!({ "type": "play" }),
            Stop => json!({ "type": "stop" }),
            Seek { frame, seq } => json!({ "type": "seek", "frame": frame, "seq": seq }),
            Master { gain } => json!({ "type": "master", "gain": gain }),
            Gain { track, gain } => json!({ "type": "gain", "track": track, "gain": gain }),
            Pan { track, pan } => json!({ "type": "pan", "track": track, "pan": pan }),
            Mute { track, on } => json!({ "type": "mute", "track": track, "on": on }),
            Solo { track, on } => json!({ "type": "solo", "track": track, "on": on }),
            Active { track, on } => json!({ "type": "active", "track": track, "on": on }),
            SendsOnly { track, on } => json!({ "type": "sendsOnly", "track": track, "on": on }),
            TrackDelay { track, frames } => {
                json!({ "type": "trackDelay", "track": track, "frames": frames })
            }
            Sends {
                track,
                sends,
                sends_pre,
            } => json!({ "type": "fx", "track": track, "sends": sends, "sendsPre": sends_pre }),
            Output { track, output } => json!({ "type": "fx", "track": track, "output": output }),
            Route {
                track,
                from,
                tap,
                midi_from,
                midi_to,
                side,
                keys,
                key_taps,
            } => json!({ "type": "route", "track": track, "from": from, "tap": tap, "out": -1,
                "midiFrom": midi_from, "midiTo": midi_to, "side": side, "keys": keys, "keyTaps": key_taps }),
            Side { track, side } => json!({ "type": "route", "track": track, "side": side }),
            Monitor { track, mode } => json!({ "type": "monitor", "track": track, "mode": mode }),
            ExtOut { track, pair } => json!({ "type": "extout", "track": track, "pair": pair }),
            Instrument { track, synth, kind } => json!({ "type": "instrument", "track": track,
                "synth": synth.as_ref().map(Synth::to_json), "kind": kind }),
            Automation {
                track,
                param,
                points,
            } => json!({ "type": "automation", "track": track, "param": param, "points": points }),
            Timing {
                bpm,
                beats,
                unit,
                offset,
                points,
                meters,
                keep,
                seq,
            } => {
                let mut m = json!({ "type": "timing", "bpm": bpm, "beats": beats, "unit": unit, "offset": offset,
                    "points": points, "meters": meters, "keep": keep, "at": null });
                if let Some(s) = seq {
                    m["seq"] = json!(s);
                }
                m
            }
            Loop { start, end } => json!({ "type": "loop", "start": start, "end": end }),
            Punch { start, end } => json!({ "type": "punch", "start": start, "end": end }),
            Crossfader { pos } => json!({ "type": "crossfader", "pos": pos }),
            Metronome { on } => json!({ "type": "metronome", "on": on }),
            CountIn { frames } => json!({ "type": "countin", "frames": frames }),
            Input {
                track,
                channel,
                stereo,
            } => json!({ "type": "input", "track": track, "channel": channel, "stereo": stereo }),
            Arm { track, on } => json!({ "type": "arm", "track": track, "on": on }),
            Record { on } => json!({ "type": "record", "on": on }),
            Note {
                track,
                pitch,
                velocity,
            } => json!({ "type": "note", "track": track, "pitch": pitch, "velocity": velocity }),
            Audition {
                track,
                pitch,
                velocity,
            } => {
                json!({ "type": "audition", "track": track, "pitch": pitch, "velocity": velocity })
            }
            Relane { to } => json!({ "type": "relane", "to": to }),
            Plugin {
                track,
                slot,
                path,
                cid,
                state,
                in_app,
            } => json!({ "type": "plugin", "track": track, "slot": slot, "path": path, "cid": cid,
                "state": state, "inApp": in_app }),
            Param {
                track,
                slot,
                id,
                value,
            } => json!({ "type": "param", "track": track, "slot": slot, "id": id, "value": value }),
            Json { msg, .. } => msg.clone(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use ripple_native::{routing, Env, Msg};

    impl Synth {
        fn to_native(&self) -> ripple_native::Synth {
            let env = |a: &[f64; 4]| Env {
                attack: a[0] as f32,
                decay: a[1] as f32,
                sustain: a[2] as f32,
                release: a[3] as f32,
            };
            ripple_native::Synth {
                osc1: self.osc1.clone(),
                osc2: self.osc2.clone(),
                semis: self.semis as f32,
                cents: self.cents as f32,
                mix: self.mix as f32,
                sub: self.sub as f32,
                cutoff: self.cutoff as f32,
                resonance: self.resonance as f32,
                filter_env: self.filter_env as f32,
                velocity_filter: self.velocity_filter as f32,
                amp: env(&self.amp),
                filter: env(&self.filter),
                gain: self.gain as f32,
            }
        }
    }

    fn env(e: &[(u64, f32)]) -> Vec<(f64, f32)> {
        e.iter().map(|&(f, v)| (f as f64, v)).collect()
    }

    /// An `fx` message with only sends or the output in it.
    fn fx(
        track: usize,
        sends: Option<Vec<f32>>,
        sends_pre: Option<Vec<bool>>,
        output: Option<i64>,
    ) -> Msg {
        Msg::Fx {
            track,
            sends,
            sends_pre,
            eq: None,
            comp: None,
            saturator: None,
            gate: None,
            utility: None,
            chain: None,
            effects: None,
            output,
            sidechain: None,
        }
    }

    impl EngineMsg {
        /// The backend's message for it. `sample` maps the bridge's sample ids to the
        /// backend's (the NativeBridge's are the backend's own). None for what the desktop
        /// engine has no message for (a renumbering: [`ripple_native::Backend::relane`]).
        pub fn to_native(&self) -> Option<Msg> {
            use EngineMsg::*;
            Some(match self.clone() {
                Clip {
                    track,
                    clip,
                    sample,
                    start,
                    offset,
                    len,
                    gain,
                    fade_in,
                    fade_out,
                    power_in,
                    power_out,
                    gain_env,
                    pan_env,
                    warp,
                } => Msg::Clip {
                    track,
                    clip,
                    sample,
                    start: start as f64,
                    offset: offset as f64,
                    len: len as f64,
                    gain,
                    fade_in: fade_in as f64,
                    fade_out: fade_out as f64,
                    power_in,
                    power_out,
                    gain_env: env(&gain_env),
                    pan_env: env(&pan_env),
                    // The backend's warp reads the page's message (one form for both).
                    warp: warp.and_then(|w| serde_json::from_value(w.to_json()).ok()),
                },
                Remove { track, clip } => Msg::Remove { track, clip },
                Move { track, clip, start } => Msg::Move {
                    track,
                    clip,
                    start: start as f64,
                },
                Midi {
                    track,
                    clip,
                    start,
                    len,
                    notes,
                    controls,
                } => Msg::Midi {
                    track,
                    clip,
                    start: start as f64,
                    len: len as f64,
                    notes,
                    controls,
                },
                MidiRemove { track, clip } => Msg::Midiremove { track, clip },
                MidiMove { track, clip, start } => Msg::Midimove {
                    track,
                    clip,
                    start: start as f64,
                },
                Free { sample } => Msg::Free { sample },
                Clear => Msg::Clear,
                Play => Msg::Play,
                Stop => Msg::Stop,
                Seek { frame, seq } => Msg::Seek {
                    frame: frame as f64,
                    seq,
                },
                Master { gain } => Msg::Master { gain },
                Gain { track, gain } => Msg::Gain { track, gain },
                Pan { track, pan } => Msg::Pan { track, pan },
                Mute { track, on } => Msg::Mute { track, on },
                Solo { track, on } => Msg::Solo { track, on },
                Active { track, on } => Msg::Active { track, on },
                SendsOnly { track, on } => Msg::SendsOnly { track, on },
                TrackDelay { track, frames } => Msg::TrackDelay { track, frames },
                Sends {
                    track,
                    sends,
                    sends_pre,
                } => fx(track, Some(sends), Some(sends_pre), None),
                Output { track, output } => fx(track, None, None, Some(output)),
                Route {
                    track,
                    from,
                    tap,
                    midi_from,
                    midi_to,
                    side,
                    keys,
                    key_taps,
                } => Msg::Route(routing::Route {
                    track,
                    from: Some(from),
                    tap: Some(tap),
                    out: Some(-1),
                    midi_from: Some(midi_from),
                    midi_to: Some(midi_to),
                    side: Some(side),
                    keys: Some(keys),
                    key_taps,
                }),
                Side { track, side } => Msg::Route(routing::Route {
                    track,
                    side: Some(side),
                    ..Default::default()
                }),
                Monitor { track, mode } => Msg::Monitor { track, mode },
                ExtOut { track, pair } => Msg::Extout { track, pair },
                Instrument { track, synth, kind } => Msg::Instrument {
                    track,
                    synth: synth.as_ref().map(Synth::to_native),
                    kind: Some(kind),
                },
                Automation {
                    track,
                    param,
                    points,
                } => Msg::Automation {
                    track,
                    param,
                    points: points.iter().map(|p| p.to_vec()).collect(),
                },
                Timing {
                    bpm,
                    beats,
                    unit,
                    offset,
                    points,
                    meters,
                    keep,
                    seq,
                } => Msg::Timing {
                    bpm: bpm as f32,
                    beats,
                    unit,
                    offset: offset as f64,
                    points,
                    meters: meters.iter().map(|m| m.to_vec()).collect(),
                    keep,
                    at: None,
                    seq,
                },
                Loop { start, end } => Msg::Loop {
                    start: start as f64,
                    end: end as f64,
                },
                Punch { start, end } => Msg::Punch {
                    start: start as f64,
                    end: end as f64,
                },
                Crossfader { pos } => Msg::Crossfader { pos },
                Metronome { on } => Msg::Metronome { on },
                CountIn { frames } => Msg::Countin {
                    frames: frames as f64,
                },
                Input {
                    track,
                    channel,
                    stereo,
                } => Msg::Input {
                    track,
                    channel,
                    stereo,
                },
                Arm { track, on } => Msg::Arm { track, on },
                Record { on } => Msg::Record { on },
                Note {
                    track,
                    pitch,
                    velocity,
                } => Msg::Note {
                    track,
                    pitch,
                    velocity,
                    channel: 0,
                },
                Audition {
                    track,
                    pitch,
                    velocity,
                } => Msg::Audition {
                    track,
                    pitch,
                    velocity,
                },
                Relane { .. } => return None,
                Json { msg, .. } => return serde_json::from_value(msg).ok(),
                Plugin {
                    track,
                    slot,
                    path,
                    cid,
                    state,
                    in_app,
                } => Msg::Plugin {
                    track,
                    slot,
                    path,
                    cid,
                    state,
                    in_app,
                },
                Param {
                    track,
                    slot,
                    id,
                    value,
                } => Msg::Param {
                    track,
                    slot,
                    id,
                    value,
                },
            })
        }
    }
}
