//! The benchmark project: many tracks of clips all sounding at once. Shared by the benchmark
//! test (the CI gate) and the `bench` example (a readable report).

use crate::fx::{CompSettings, EqSettings};
use crate::{new, Clip, Command, Config, Engine, MidiClip, Note, Notes, Sample, SAMPLE_RATE};
use std::sync::Arc;
use std::time::Instant;

thread_local! {
    /// The worker threads the benchmark engines made on this thread get ([`with_workers`]).
    static WORKERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Whether [`time`] waits out each block's length after making it, as an audio callback
    /// does ([`paced`]).
    static PACED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the benchmark engines render tracks ahead ([`with_ahead`]).
    static AHEAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many blocks ahead ([`with_ahead_depth`]).
    static AHEAD_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
}

/// [`with_ahead`], `depth` blocks deep ([`crate::Engine::set_anticipative_depth`], M23).
pub fn with_ahead_depth<R>(depth: usize, f: impl FnOnce() -> R) -> R {
    let was = AHEAD_DEPTH.with(|a| a.replace(depth));
    let r = with_ahead(f);
    AHEAD_DEPTH.with(|a| a.set(was));
    r
}

/// The deep anticipative row (M23): 64 heavy tracks (an Instrument Rack of 8 synth chains, each
/// with an EQ) at `block` frames; takes the number of blocks to time. Run paced, with
/// [`with_ahead_depth`] 1 and deeper.
pub fn run_heavy(block: usize, blocks: usize) -> Report {
    run_instrument_rack(64, block, blocks, 8, true)
}

/// Runs `f` with every benchmark engine rendering the tracks nothing live reaches a block ahead
/// ([`crate::Engine::set_anticipative`]): the timing starts once the setup's commands no longer
/// keep the tracks live ([`crate::ahead::HOLD`]).
pub fn with_ahead<R>(f: impl FnOnce() -> R) -> R {
    let was = AHEAD.with(|a| a.replace(true));
    let r = f();
    AHEAD.with(|a| a.set(was));
    r
}

/// The scheduling rows (M21): 64 tracks at `block` frames, by name; each takes the number of
/// blocks to time. Run paced, with and without [`with_ahead`].
#[allow(clippy::type_complexity)]
pub const AHEAD_ROWS: [(&str, fn(usize, usize) -> Report); 3] = [
    ("FM, 8 voices", |block, b| run_synth2(64, 8, block, b, true)),
    (
        "Drum Rack, 16 pads with an EQ each, sending to a return",
        |block, b| run_drum_rack(64, block, b, true),
    ),
    ("the whole mix (groups, sidechains, sends)", |block, b| {
        run_mix(64, block, b)
    }),
];

/// Runs `f` with every timed block followed by a wait until the block's length has passed, as
/// a real audio callback comes once a block: the worker pool's threads then go idle between
/// blocks, as they do when the song plays, so their wake-up is in the time measured.
pub fn paced<R>(f: impl FnOnce() -> R) -> R {
    let was = PACED.with(|p| p.replace(true));
    let r = f();
    PACED.with(|p| p.set(was));
    r
}

fn workers() -> usize {
    WORKERS.with(|w| w.get())
}

/// Runs `f` with every benchmark engine it makes using `workers` worker threads
/// ([`Config::workers`]), then puts the count back.
pub fn with_workers<R>(workers: usize, f: impl FnOnce() -> R) -> R {
    let was = WORKERS.with(|w| w.replace(workers));
    let r = f();
    WORKERS.with(|w| w.set(was));
    r
}

/// The multicore rows: 64 tracks at 128 frames of FM, Hybrid Reverb, Wavetable in unison
/// and the whole mix, by name; each takes the number of blocks to time.
#[allow(clippy::type_complexity)]
pub const MULTICORE_ROWS: [(&str, fn(usize) -> Report); 6] = [
    ("FM, 8 voices", |b| run_synth2(64, 8, 128, b, true)),
    ("Instrument Rack, 8 synth chains with an EQ each", |b| {
        run_instrument_rack(64, 128, b, 8, true)
    }),
    (
        "Drum Rack, 16 pads with an EQ each, sending to a return",
        |b| run_drum_rack(64, 128, b, true),
    ),
    ("Hybrid Reverb (convolution)", |b| run_fx2(64, 128, b, 7)),
    ("Wavetable, 8 voices, unison 4", |b| {
        run_wavetable(64, 8, 4, 128, b)
    }),
    ("the whole mix (groups, sidechains, sends)", |b| {
        run_mix(64, 128, b)
    }),
];

/// The result of one run.
#[derive(Debug, Clone, Copy)]
pub struct Report {
    pub tracks: usize,
    pub block: usize,
    /// Average time to make one block, in microseconds.
    pub mean_us: f64,
    /// The slowest block, in microseconds.
    pub worst_us: f64,
    /// The time one block lasts when it plays, in microseconds.
    pub budget_us: f64,
}

impl Report {
    /// Average share of the audio thread's time used, 0..1.
    pub fn load(&self) -> f64 {
        self.mean_us / self.budget_us
    }
    pub fn worst_load(&self) -> f64 {
        self.worst_us / self.budget_us
    }
}

/// Builds `tracks` tracks with `clips` overlapping ten-second clips each (so every track is
/// always sounding), plays `blocks` blocks of `block` frames, and times them.
pub fn run(tracks: usize, clips: usize, block: usize, blocks: usize) -> Report {
    run_with(tracks, clips, block, blocks, false)
}

/// As [`run`]; with `effects`, every track also has its EQ (all four bands) and compressor on
/// and sends to both returns, so the reverb and the delay run too.
pub fn run_with(tracks: usize, clips: usize, block: usize, blocks: usize, effects: bool) -> Report {
    run_chain(tracks, clips, block, blocks, effects, false)
}

/// The same with the EQ and compressor as devices of each track's free chain
/// ([`crate::chain`]), the way the page sends every chain: what the free chains cost against
/// the fixed devices.
pub fn run_free(tracks: usize, clips: usize, block: usize, blocks: usize) -> Report {
    run_chain(tracks, clips, block, blocks, true, true)
}

fn run_chain(
    tracks: usize,
    clips: usize,
    block: usize,
    blocks: usize,
    effects: bool,
    free: bool,
) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: clips,
        queue: tracks * (clips + 8) + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let frames = SAMPLE_RATE as usize * 10;
    // A cheap deterministic noise so nothing can be optimised away.
    let mut x: u32 = 0x1234_5678;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32) * 0.2 - 0.1
    };
    let sample = Arc::new(Sample::new(
        (0..frames).map(|_| noise()).collect(),
        (0..frames).map(|_| noise()).collect(),
    ));
    for t in 0..tracks {
        for c in 0..clips {
            let mut clip = Clip::whole(c as u32, (c * 64) as u64, sample.clone());
            clip.fade_in = 480;
            clip.fade_out = 480;
            ctl.send(Command::AddClip { track: t, clip }).unwrap();
        }
        ctl.send(Command::SetTrackPan {
            track: t,
            pan: (t as f32 / tracks as f32) * 2.0 - 1.0,
        })
        .unwrap();
        if effects {
            let eq = EqSettings {
                on: true,
                cut: 40.0,
                low_db: 2.0,
                mid_db: -3.0,
                high_db: 1.5,
                ..Default::default()
            };
            let comp = CompSettings {
                on: true,
                threshold_db: -30.0,
                ..Default::default()
            };
            if free {
                // The same settings as the kinds' numbers (core/lite.js DEVICE_KINDS layouts).
                let eq = [1.0, 40.0, 120.0, 2.0, 1000.0, -3.0, 0.9, 8000.0, 1.5];
                let comp = [
                    1.0,
                    comp.threshold_db,
                    comp.ratio,
                    comp.attack_ms,
                    comp.release_ms,
                    comp.knee_db,
                    comp.makeup_db,
                ];
                for (slot, code, floats) in [(0, 1, &eq[..]), (1, 2, &comp[..])] {
                    let device = ctl.device(code, true, floats);
                    ctl.send(Command::SetDevice {
                        track: t,
                        slot,
                        device,
                    })
                    .unwrap();
                }
                ctl.send(Command::SetDeviceOrder {
                    track: t,
                    order: crate::chain::Order::new(&[0, 1]),
                })
                .unwrap();
            } else {
                ctl.send(Command::SetTrackEq { track: t, eq }).unwrap();
                ctl.send(Command::SetTrackComp { track: t, comp }).unwrap();
            }
            for send in 0..2 {
                let amount = 0.3;
                ctl.send(Command::SetTrackSend {
                    track: t,
                    send,
                    amount,
                })
                .unwrap();
            }
        }
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);

    let mut total = 0.0;
    let mut worst = 0.0f64;
    let mut sink = 0.0f32;
    for _ in 0..blocks {
        let t0 = Instant::now();
        engine.process(&mut left, &mut right);
        let us = t0.elapsed().as_secs_f64() * 1e6;
        total += us;
        worst = worst.max(us);
        sink += left[block / 2];
    }
    std::hint::black_box(sink);
    Report {
        tracks,
        block,
        mean_us: total / blocks as f64,
        worst_us: worst,
        budget_us: block as f64 / SAMPLE_RATE as f64 * 1e6,
    }
}

/// A whole mix, the way a dense song uses the engine: `tracks` tracks of clips in groups of
/// eight (each group a track of its own), every track with a gate (closed, on quiet noise), a
/// warm saturator, EQ, a compressor keyed by track 0 (before its fader on every other track),
/// a utility with bass mono, both sends; the master glue compressor and limiter on.
pub fn run_mix(tracks: usize, block: usize, blocks: usize) -> Report {
    run_mix_auto(tracks, block, blocks, &[], false)
}

/// A plug-in for the benchmark: a gain whose parameter 0 automation sets (it ramps across
/// each block when it is given a start and an end point), standing in for a VST3.
#[derive(Debug, Default)]
pub struct BenchGain {
    gain: f32,
    target: f32,
    at: u32,
}

impl crate::Plugin for BenchGain {
    fn process(
        &mut self,
        _transport: &crate::Transport,
        _events: &[crate::NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let n = left.len();
        let end = (self.at as usize).min(n.saturating_sub(1));
        let step = (self.target - self.gain) / (end + 1) as f32;
        for i in 0..n {
            if i <= end {
                self.gain += step;
            }
            left[i] *= self.gain;
            right[i] *= self.gain;
        }
        self.gain = self.target;
        self.at = 0;
    }

    fn set_param(&mut self, _id: u32, value: f64) {
        self.target = value as f32;
    }

    fn set_param_at(&mut self, _id: u32, offset: u32, value: f64) {
        if offset == 0 {
            self.gain = value as f32;
        }
        self.target = value as f32;
        self.at = offset;
    }
}

/// The whole mix of [`run_mix`] with every track automating `autos` device parameters (slow
/// ramps, so the value moves every block) and, with `plugin`, a [`BenchGain`] insert on every
/// track with its gain automated the same way.
pub fn run_mix_auto(
    tracks: usize,
    block: usize,
    blocks: usize,
    autos: &[crate::params::DeviceParam],
    plugin: bool,
) -> Report {
    mix(tracks, block, blocks, autos, plugin, false)
}

/// The whole mix of [`run_mix`] under a tempo map (64 changes, every other one a ramp, and a
/// time signature change every 8 bars), with the metronome on: what follows the tempo (the
/// delays, the click) looks it up every block.
pub fn run_mix_tempo(tracks: usize, block: usize, blocks: usize) -> Report {
    mix(tracks, block, blocks, &[], false, true)
}

fn mix(
    tracks: usize,
    block: usize,
    blocks: usize,
    autos: &[crate::params::DeviceParam],
    plugin: bool,
    tempo_map: bool,
) -> Report {
    use crate::devices::{Device, GateSettings, SaturatorSettings, UtilitySettings};
    let groups = tracks.div_ceil(8);
    let all = tracks + groups;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks: all,
        clips_per_track: 2,
        queue: all * (16 + autos.len() + 2) + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let frames = SAMPLE_RATE as usize * 40; // still sounding after the 12 s warm-up
    let mut x: u32 = 0x9e37_79b9;
    let mut noise = |amp: f32| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32 - 0.5) * amp
    };
    let loud = Arc::new(Sample::new(
        (0..frames).map(|_| noise(0.4)).collect(),
        (0..frames).map(|_| noise(0.4)).collect(),
    ));
    let quiet = Arc::new(Sample::new(
        (0..frames).map(|_| noise(0.002)).collect(),
        (0..frames).map(|_| noise(0.002)).collect(),
    ));
    for t in 0..tracks {
        // Every fourth track is quiet, so its gate closes and stays closed.
        let sample = if t % 4 == 3 { &quiet } else { &loud };
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(0, 0, sample.clone()),
        })
        .unwrap();
        ctl.send(Command::SetTrackOutput {
            track: t,
            output: Some(tracks + t / 8),
        })
        .unwrap();
        ctl.send(Command::SetTrackGate {
            track: t,
            gate: GateSettings {
                on: true,
                threshold_db: -40.0,
                ..Default::default()
            },
        })
        .unwrap();
        ctl.send(Command::SetTrackSaturator {
            track: t,
            saturator: SaturatorSettings {
                on: true,
                drive_db: 6.0,
                ..Default::default()
            },
        })
        .unwrap();
        ctl.send(Command::SetTrackUtility {
            track: t,
            utility: UtilitySettings {
                on: true,
                width: 1.2,
                bass_mono_hz: 120.0,
                ..Default::default()
            },
        })
        .unwrap();
        let eq = EqSettings {
            on: true,
            cut: 40.0,
            mid_db: -3.0,
            ..Default::default()
        };
        let comp = CompSettings {
            on: true,
            threshold_db: -30.0,
            ..Default::default()
        };
        ctl.send(Command::SetTrackEq { track: t, eq }).unwrap();
        ctl.send(Command::SetTrackComp { track: t, comp }).unwrap();
        if t > 0 {
            ctl.send(Command::SetSidechain {
                track: t,
                device: Device::Comp,
                source: Some(0),
                pre: t % 2 == 0,
            })
            .unwrap();
        }
        for send in 0..2 {
            ctl.send(Command::SetTrackSend {
                track: t,
                send,
                amount: 0.2,
            })
            .unwrap();
        }
    }
    let ramp = |a: f32, b: f32| {
        Some(Arc::new(crate::Envelope::new(vec![
            (0, a),
            (SAMPLE_RATE as u64 * 120, b),
        ])))
    };
    for t in 0..tracks {
        for &p in autos {
            let (lo, hi) = p.range();
            ctl.send(Command::SetAutomation {
                track: t,
                param: crate::Param::Device(p),
                envelope: ramp(lo + (hi - lo) * 0.3, lo + (hi - lo) * 0.6),
            })
            .unwrap();
        }
        if plugin {
            ctl.send(Command::SetPlugin {
                track: t,
                slot: crate::Slot::Insert(0),
                plugin: Some(Box::new(BenchGain::default())),
            })
            .unwrap();
            ctl.send(Command::SetPluginAutomation {
                track: t,
                slot: crate::Slot::Insert(0),
                id: 0,
                envelope: ramp(0.5, 1.0),
            })
            .unwrap();
        }
    }
    ctl.send(Command::SetMasterComp(CompSettings {
        on: true,
        threshold_db: -20.0,
        ..Default::default()
    }))
    .unwrap();
    ctl.send(Command::SetLimiter(crate::master::LimiterSettings {
        on: true,
        gain_db: 6.0,
        ..Default::default()
    }))
    .unwrap();
    if tempo_map {
        let points: Vec<(f64, f64, bool)> = (0..64)
            .map(|i| (i as f64 * 4.0, 90.0 + (i % 7) as f64 * 10.0, i % 2 == 1))
            .collect();
        let meters: Vec<(u32, u32)> = (0..32).map(|i| (i * 8, 3 + i % 3)).collect();
        let map = crate::TempoMap::new(0, &points, &meters);
        ctl.send(Command::SetTempoMap(Some(Arc::new(map)))).unwrap();
        ctl.send(Command::SetMetronome(true)).unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    // Long enough for the quiet tracks' gates to close and settle (about 12 s).
    for _ in 0..(SAMPLE_RATE as usize * 12 / block) {
        engine.process(&mut left, &mut right);
    }
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Instrument tracks with long MIDI clips (`notes` short notes each, one every eighth of a
/// second), timed from `at_s` seconds into the song: the note lookup must not grow with it.
pub fn run_long_midi(
    tracks: usize,
    notes: usize,
    block: usize,
    blocks: usize,
    at_s: f64,
) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 4 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let step = SAMPLE_RATE as u64 / 8;
    for t in 0..tracks {
        let list = (0..notes)
            .map(|i| Note {
                start: i as u64 * step,
                len: step / 2,
                pitch: 48 + (i % 24) as u8,
                velocity: 0.7,
            })
            .collect();
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: notes as u64 * step,
                notes: Arc::new(Notes::new(list)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::Seek((at_s * SAMPLE_RATE as f64) as u64))
        .unwrap();
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Instrument tracks: each plays the built-in synth with `voices` notes held at once (a long
/// chord, so every voice sounds the whole time), then times `blocks` blocks of `block` frames.
pub fn run_synth(tracks: usize, voices: usize, block: usize, blocks: usize) -> Report {
    run_synth_off(tracks, voices, block, blocks, 0)
}

/// [`run_synth`] with the first `off` tracks switched off ([`Command::SetTrackActive`]) once
/// they sound: what deactivated tracks still cost (nothing, past their voices' ring-out).
pub fn run_synth_off(
    tracks: usize,
    voices: usize,
    block: usize,
    blocks: usize,
    off: usize,
) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 4 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    for t in 0..tracks {
        let notes = (0..voices)
            .map(|i| Note {
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                pitch: 36 + (i * 5 % 48) as u8,
                velocity: 0.8,
            })
            .collect();
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    if off > 0 {
        for track in 0..off.min(tracks) {
            ctl.send(Command::SetTrackActive {
                track,
                active: false,
                rings: None,
            })
            .unwrap();
        }
        // Past their voices' ring-out.
        let frames = crate::rings::WIND_OUT as usize + SAMPLE_RATE as usize / 10;
        for _ in 0..frames.div_ceil(block) {
            engine.process(&mut left, &mut right);
        }
    }
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Instrument tracks playing the Wavetable synth: `voices` held notes each, both oscillators
/// on (`unison` voices each, spread), sub, a ladder into a band-pass in series, and LFO and
/// envelope modulation of the positions and the cutoff.
pub fn run_wavetable(
    tracks: usize,
    voices: usize,
    unison: u32,
    block: usize,
    blocks: usize,
) -> Report {
    use crate::wavetable::*;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 6 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let mut s = WavetableSettings::default();
    s.osc[1].on = true;
    s.osc[1].semis = 7.0;
    for o in s.osc.iter_mut() {
        o.unison = unison;
        o.spread = 0.6;
    }
    s.sub = 0.3;
    s.filter[0].kind = FilterType::Ladder;
    s.filter[0].resonance = 0.5;
    s.filter[1].kind = FilterType::BandPass;
    s.mods[0] = ModSlot {
        source: ModSource::Lfo1,
        dest: ModDest::PosA,
        amount: 0.4,
    };
    s.mods[1] = ModSlot {
        source: ModSource::Env3,
        dest: ModDest::PosB,
        amount: 0.5,
    };
    s.mods[2] = ModSlot {
        source: ModSource::Lfo2,
        dest: ModDest::Cutoff1,
        amount: 0.2,
    };
    for t in 0..tracks {
        let notes = (0..voices)
            .map(|i| Note {
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                pitch: 36 + (i * 5 % 48) as u8,
                velocity: 0.8,
            })
            .collect();
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentKind {
            track: t,
            kind: crate::sampler::Kind::Wavetable,
        })
        .unwrap();
        ctl.send(Command::SetWavetable {
            track: t,
            settings: Box::new(s),
        })
        .unwrap();
        ctl.send(Command::SetWavetableTable {
            track: t,
            osc: 1,
            table: Wavetable::shared(2),
        })
        .unwrap();
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Tracks of clips, each through an Auto Filter (its LFO sweeping, the envelope follower on), a
/// Chorus (ensemble, with feedback) and Multiband Dynamics (all three bands compressing above
/// and lifting below); with `space`, a Reverb and a Delay insert on every track too.
pub fn run_modulation(tracks: usize, block: usize, blocks: usize, space: bool) -> Report {
    use crate::devices::{Chain, Device};
    use crate::effects::*;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 16 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let frames = SAMPLE_RATE as usize * 10;
    let mut x: u32 = 0x9e37_79b9;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32) * 0.4 - 0.2
    };
    let sample = Arc::new(Sample::new(
        (0..frames).map(|_| noise()).collect(),
        (0..frames).map(|_| noise()).collect(),
    ));
    let mut band = MultibandSettings::default().bands;
    for b in &mut band {
        b.above = -24.0;
        b.below = -36.0;
        b.below_ratio = 2.0;
    }
    for t in 0..tracks {
        let clip = Clip::whole(1, 0, sample.clone());
        ctl.send(Command::AddClip { track: t, clip }).unwrap();
        let mut list = vec![Device::AutoFilter, Device::Chorus, Device::Multiband];
        if space {
            list.extend([Device::Delay, Device::Reverb]);
        }
        ctl.send(Command::SetTrackChain {
            track: t,
            chain: Chain::new(&list).unwrap(),
        })
        .unwrap();
        let effects = [
            Effect::AutoFilter(AutoFilterSettings {
                on: true,
                kind: FilterKind::BandPass,
                resonance: 0.6,
                drive_db: 3.0,
                lfo_amount: 0.5,
                lfo_rate: 0.3 + t as f32 * 0.01,
                lfo_stereo: 90.0,
                env_amount: 0.3,
                ..Default::default()
            }),
            Effect::Chorus(ChorusSettings {
                on: true,
                ensemble: true,
                feedback: 0.3,
                ..Default::default()
            }),
            Effect::Multiband(MultibandSettings {
                on: true,
                bands: band,
                ..Default::default()
            }),
            Effect::Reverb(ReverbFxSettings {
                on: space,
                ..Default::default()
            }),
            Effect::Delay(DelayFxSettings {
                on: space,
                ..Default::default()
            }),
        ];
        for effect in effects {
            ctl.send(Command::SetTrackEffect { track: t, effect })
                .unwrap();
        }
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// The inserts added with the Wavetable synth, one kind on every track over noise: `which` 0
/// the Saturator at 2x, 1 at 4x, 2 Glue Compressor (auto release, soft clip, parallel), 3 the
/// Limiter (looking ahead), 4 EQ Eight (all eight bands on, the cuts 48 dB), 5 Redux, 6 Utility
/// with its DC blocker.
pub fn run_inserts(tracks: usize, block: usize, blocks: usize, which: u32) -> Report {
    use crate::devices::{Chain, Curve, Device, SaturatorSettings, UtilitySettings};
    use crate::effects::Effect;
    use crate::inserts::*;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 256,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let frames = SAMPLE_RATE as usize * 10;
    let mut x: u32 = 0x9e37_79b9;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32) * 0.8 - 0.4
    };
    let sample = Arc::new(Sample::new(
        (0..frames).map(|_| noise()).collect(),
        (0..frames).map(|_| noise()).collect(),
    ));
    let device = [
        Device::Saturator,
        Device::Saturator,
        Device::Glue,
        Device::Limiter,
        Device::Eq8,
        Device::Redux,
        Device::Utility,
    ][which as usize];
    for t in 0..tracks {
        let clip = Clip::whole(1, 0, sample.clone());
        ctl.send(Command::AddClip { track: t, clip }).unwrap();
        ctl.send(Command::SetTrackChain {
            track: t,
            chain: Chain::new(&[device]).unwrap(),
        })
        .unwrap();
        let effect = match which {
            0 | 1 => {
                ctl.send(Command::SetTrackSaturator {
                    track: t,
                    saturator: SaturatorSettings {
                        on: true,
                        curve: Curve::Warm,
                        drive_db: 12.0,
                        mix: 0.8,
                        oversample: if which == 0 { 2 } else { 4 },
                        ..Default::default()
                    },
                })
                .unwrap();
                None
            }
            2 => Some(Effect::Glue(GlueSettings {
                on: true,
                threshold_db: -20.0,
                soft_clip: true,
                mix: 0.7,
                ..Default::default()
            })),
            3 => Some(Effect::Limiter(crate::master::LimiterSettings {
                on: true,
                gain_db: 6.0,
                ..Default::default()
            })),
            4 => {
                let mut s = Eq8Settings {
                    on: true,
                    ..Default::default()
                };
                for (i, b) in s.bands.iter_mut().enumerate() {
                    *b = Eq8Band {
                        on: true,
                        kind: BandKind::ALL[i],
                        freq: 40.0 * 2f32.powi(i as i32),
                        gain_db: 3.0,
                        q: 1.0,
                    };
                }
                Some(Effect::Eq8(s))
            }
            5 => Some(Effect::Redux(ReduxSettings {
                on: true,
                mix: 0.5,
                ..Default::default()
            })),
            _ => {
                ctl.send(Command::SetTrackUtility {
                    track: t,
                    utility: UtilitySettings {
                        on: true,
                        width: 1.2,
                        dc: true,
                        ..Default::default()
                    },
                })
                .unwrap();
                None
            }
        };
        if let Some(effect) = effect {
            ctl.send(Command::SetTrackEffect { track: t, effect })
                .unwrap();
        }
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Drum Rack tracks with busy MIDI: every pad holds its own half-second sample, and three pads
/// are hit every 1/16 s (a 32nd note at 120 bpm), so all sixteen voices sound and the oldest is
/// stolen all the time; every fourth pad is in a choke group.
pub fn run_drums(tracks: usize, block: usize, blocks: usize) -> Report {
    run_drums_tuned(tracks, block, blocks, true)
}

/// The same, with the pads tuned in half-semitone steps (`tuned`) or all at their own pitch,
/// as most drum kits are.
pub fn run_drums_tuned(tracks: usize, block: usize, blocks: usize, tuned: bool) -> Report {
    use crate::sampler::{Kind, PadSettings, FIRST_PAD, PADS};
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * (4 + 2 * PADS) + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let mut x: u32 = 0x2545_f491;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32) * 0.2 - 0.1
    };
    let samples: Vec<Arc<Sample>> = (0..PADS)
        .map(|_| {
            let n = SAMPLE_RATE as usize / 2;
            Arc::new(Sample::new(
                (0..n).map(|_| noise()).collect(),
                (0..n).map(|_| noise()).collect(),
            ))
        })
        .collect();
    let step = SAMPLE_RATE as u64 / 16;
    let steps = 16 * 600; // ten minutes
    for t in 0..tracks {
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentKind {
            track: t,
            kind: Kind::Drums,
        })
        .unwrap();
        for (pad, s) in samples.iter().enumerate() {
            ctl.send(Command::SetDrumPadSample {
                track: t,
                pad,
                sample: Some(s.clone()),
            })
            .unwrap();
            ctl.send(Command::SetDrumPad {
                track: t,
                pad,
                settings: PadSettings {
                    tune: if tuned { (pad as f32 - 8.0) * 0.5 } else { 0.0 },
                    pan: pad as f32 / 8.0 - 1.0,
                    choke: (pad % 4 == 3) as u8,
                    ..Default::default()
                },
            })
            .unwrap();
        }
        let notes = (0..steps)
            .flat_map(|i| {
                (0..3).map(move |k| Note {
                    start: i as u64 * step,
                    len: step / 2,
                    pitch: FIRST_PAD + ((i * 5 + k * 7 + t) % PADS) as u8,
                    velocity: 0.5 + 0.1 * k as f32,
                })
            })
            .collect();
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: steps as u64 * step,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

fn time(
    engine: &mut Engine,
    tracks: usize,
    block: usize,
    blocks: usize,
    left: &mut [f32],
    right: &mut [f32],
) -> Report {
    let mut total = 0.0;
    let mut worst = 0.0f64;
    let mut sink = 0.0f32;
    let paced = PACED.with(|p| p.get());
    let period = std::time::Duration::from_secs_f64(block as f64 / SAMPLE_RATE as f64);
    if AHEAD.with(|a| a.get()) {
        engine.set_anticipative(true);
        engine.set_anticipative_depth(AHEAD_DEPTH.with(|d| d.get()));
        // Until the setup's commands stop holding the tracks live.
        for _ in 0..crate::ahead::HOLD as usize / block + 2 {
            engine.process(left, right);
        }
    }
    for _ in 0..blocks {
        let t0 = Instant::now();
        engine.process(left, right);
        let us = t0.elapsed().as_secs_f64() * 1e6;
        total += us;
        worst = worst.max(us);
        sink += left[block / 2];
        if paced {
            if let Some(rest) = period.checked_sub(t0.elapsed()) {
                std::thread::sleep(rest);
            }
        }
    }
    std::hint::black_box(sink);
    Report {
        tracks,
        block,
        mean_us: total / blocks as f64,
        worst_us: worst,
        budget_us: block as f64 / SAMPLE_RATE as f64 * 1e6,
    }
}

/// Tracks of clips, each sending to every one of the eight returns (half of them before the
/// fader), and every return running an Auto Filter, Chorus, Phaser, Multiband, Delay and Reverb.
pub fn run_returns(tracks: usize, block: usize, blocks: usize) -> Report {
    use crate::devices::{Chain, Device};
    use crate::effects::*;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 24 + crate::RETURNS * 16 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let sample = noise_sample(0x51ed_270b, 0.2);
    for t in 0..tracks {
        let clip = Clip::whole(1, 0, sample.clone());
        ctl.send(Command::AddClip { track: t, clip }).unwrap();
        for send in 0..crate::RETURNS {
            ctl.send(Command::SetTrackSend {
                track: t,
                send,
                amount: 0.2,
            })
            .unwrap();
            ctl.send(Command::SetSendPre {
                track: t,
                send,
                pre: send % 2 == 1,
            })
            .unwrap();
        }
    }
    for r in 0..crate::RETURNS {
        let track = crate::RETURN_LANE + r;
        let list = [
            Device::AutoFilter,
            Device::Chorus,
            Device::Phaser,
            Device::Multiband,
            Device::Delay,
            Device::Reverb,
        ];
        ctl.send(Command::SetTrackChain {
            track,
            chain: Chain::new(&list).unwrap(),
        })
        .unwrap();
        let effects = [
            Effect::AutoFilter(AutoFilterSettings {
                on: true,
                lfo_amount: 0.4,
                lfo_rate: 0.5 + r as f32 * 0.1,
                ..Default::default()
            }),
            Effect::Chorus(ChorusSettings {
                on: true,
                ..Default::default()
            }),
            Effect::Phaser(PhaserSettings {
                on: true,
                ..Default::default()
            }),
            Effect::Multiband(MultibandSettings {
                on: true,
                ..Default::default()
            }),
            Effect::Delay(DelayFxSettings {
                on: true,
                ..Default::default()
            }),
            Effect::Reverb(ReverbFxSettings {
                on: true,
                ..Default::default()
            }),
        ];
        for effect in effects {
            ctl.send(Command::SetTrackEffect { track, effect }).unwrap();
        }
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Ten seconds of quiet noise, the same every run.
fn noise_sample(seed: u32, amp: f32) -> Arc<Sample> {
    let frames = SAMPLE_RATE as usize * 10;
    let mut x = seed;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32) * 2.0 * amp - amp
    };
    Arc::new(Sample::new(
        (0..frames).map(|_| noise()).collect(),
        (0..frames).map(|_| noise()).collect(),
    ))
}

/// Synth tracks playing 8-note chords every half second under busy controller lanes: pitch
/// bend, the mod wheel (vibrato), expression and CC 74, each drawn as a line (a step every
/// 5 ms, as `core/lite.js` controlSteps sends a drawn lane); without `lanes`, the same notes
/// alone.
pub fn run_cc_midi(tracks: usize, block: usize, blocks: usize, lanes: bool) -> Report {
    use crate::{Control, EventKind};
    let len = SAMPLE_RATE as u64 * 600;
    let step = SAMPLE_RATE as u64 / 200;
    let notes: Vec<Note> = (0..1200u64)
        .flat_map(|k| {
            (0..8).map(move |i| Note {
                start: k * SAMPLE_RATE as u64 / 2,
                len: SAMPLE_RATE as u64 / 2 - 100,
                pitch: 40 + (i * 5 + k as usize) as u8 % 48,
                velocity: 0.8,
            })
        })
        .collect();
    let mut controls = Vec::new();
    for i in 0..(len / step) * lanes as u64 {
        let ph = i as f32 / 200.0;
        let tri = |f: f32| 1.0 - 2.0 * ((ph * f).fract() - 0.5).abs();
        controls.push(Control {
            at: i * step,
            kind: EventKind::Bend,
            number: 0,
            value: tri(0.5) * 2.0 - 1.0,
        });
        for (number, f) in [(1u8, 0.25f32), (11, 1.0), (74, 0.7)] {
            controls.push(Control {
                at: i * step,
                kind: EventKind::Cc,
                number,
                value: tri(f),
            });
        }
    }
    let notes = Arc::new(Notes::with_controls(notes, controls));
    synth_tracks(tracks, block, blocks, notes, len)
}

/// Synth tracks with the sustain pedal held down the whole time and a note every 1/16 s, each
/// let go at once: the pedal keeps every voice sounding, so all 16 ring and the oldest is
/// stolen all the time.
pub fn run_sustain(tracks: usize, block: usize, blocks: usize) -> Report {
    use crate::{Control, EventKind};
    let len = SAMPLE_RATE as u64 * 600;
    let notes: Vec<Note> = (0..9600u64)
        .map(|k| Note {
            start: k * SAMPLE_RATE as u64 / 16,
            len: 600,
            pitch: 36 + (k * 7 % 48) as u8,
            velocity: 0.8,
        })
        .collect();
    let controls = vec![Control {
        at: 0,
        kind: EventKind::Cc,
        number: 64,
        value: 1.0,
    }];
    let notes = Arc::new(Notes::with_controls(notes, controls));
    synth_tracks(tracks, block, blocks, notes, len)
}

/// Instrument tracks each holding a four-note chord; with `fx`, every track runs it through the
/// MIDI effects (an arpeggiator up two octaves in sixteenths, then Chord, Scale and Velocity),
/// so the synth plays a fresh chord every sixteenth.
pub fn run_arp(tracks: usize, block: usize, blocks: usize, fx: bool) -> Report {
    use crate::midifx::*;
    let len = SAMPLE_RATE as u64 * 600;
    let notes = [48, 55, 60, 64]
        .map(|pitch| Note {
            start: 0,
            len,
            pitch,
            velocity: 0.8,
        })
        .to_vec();
    let mut s = MidiFxSettings::default().with_order(&[
        Kind::Arp,
        Kind::Chord,
        Kind::Scale,
        Kind::Velocity,
    ]);
    s.arp = ArpSettings {
        on: fx,
        style: Style::UpDown,
        rate: 0.25,
        gate: 0.8,
        octaves: 2,
        hold: false,
    };
    s.chord = ChordSettings {
        on: fx,
        shifts: [7, 12, 0, 0, 0, 0],
    };
    s.scale.on = fx;
    s.velocity = VelocitySettings {
        on: fx,
        drive: 0.3,
        low: 0.3,
        high: 1.0,
        random: 0.2,
    };
    synth_tracks_with(
        tracks,
        block,
        blocks,
        Arc::new(Notes::new(notes)),
        len,
        Some(s),
    )
}

fn synth_tracks(tracks: usize, block: usize, blocks: usize, notes: Arc<Notes>, len: u64) -> Report {
    synth_tracks_with(tracks, block, blocks, notes, len, None)
}

fn synth_tracks_with(
    tracks: usize,
    block: usize,
    blocks: usize,
    notes: Arc<Notes>,
    len: u64,
    midi: Option<crate::midifx::MidiFxSettings>,
) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 4 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    for t in 0..tracks {
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len,
                notes: notes.clone(),
            },
        })
        .unwrap();
        if let Some(settings) = midi {
            ctl.send(Command::SetMidiFx { track: t, settings }).unwrap();
        }
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    // Two seconds in, so every voice is busy.
    for _ in 0..2 * SAMPLE_RATE as usize / block {
        engine.process(&mut left, &mut right);
    }
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// The session view running a follow-action chain on every track: half the tracks play
/// one-bar audio loops, half one-bar MIDI loops on the synth, and each track's next clip is
/// always waiting for the next bar (as the page sends a follow action as soon as a clip takes
/// over), so every bar every track switches. Times every block, the switching ones included.
pub fn run_follow_chain(tracks: usize, block: usize, blocks: usize) -> Report {
    use crate::session::SessionClip;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let bar = SAMPLE_RATE as u64 * 2; // 4/4 at 120 bpm
    let sample = noise_sample(0x2f6b_1d3c, 0.2);
    let notes = Arc::new(Notes::new(
        (0..16u64)
            .map(|k| Note {
                start: k * bar / 16,
                len: bar / 32,
                pitch: 48 + (k * 5 % 24) as u8,
                velocity: 0.8,
            })
            .collect(),
    ));
    let midi_track = |t: usize| t % 2 == 1;
    for t in 0..tracks {
        if midi_track(t) {
            ctl.send(Command::SetInstrument {
                track: t,
                synth: Some(crate::synth::SynthSettings::default()),
            })
            .unwrap();
        }
    }
    let clip_for = |t: usize, k: u64| -> Box<SessionClip> {
        Box::new(if midi_track(t) {
            SessionClip {
                audio: None,
                midi: Some(MidiClip {
                    id: 1,
                    start: 0,
                    len: bar,
                    notes: notes.clone(),
                }),
                len: bar,
                origin: None,
            }
        } else {
            let mut clip = Clip::whole(1, 0, sample.clone());
            clip.offset = (k % 4) * bar;
            clip.len = bar;
            SessionClip {
                audio: Some(clip),
                midi: None,
                len: bar,
                origin: None,
            }
        })
    };
    let mut next = 0u64; // the bar the waiting launches are for
    let send_next = |ctl: &mut crate::Controller, k: u64| {
        for t in 0..tracks {
            ctl.send(Command::Launch {
                track: t,
                clip: Some(clip_for(t, k)),
                at: k * bar,
            })
            .unwrap();
        }
    };
    send_next(&mut ctl, next);
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    let mut total = 0.0;
    let mut worst = 0.0f64;
    let mut sink = 0.0f32;
    let mut pos = 0u64;
    for i in 0..blocks + 50 {
        // The page sends the next follow action once the last one has taken over.
        if pos > next * bar {
            next += 1;
            send_next(&mut ctl, next);
        }
        let t0 = Instant::now();
        engine.process(&mut left, &mut right);
        let us = t0.elapsed().as_secs_f64() * 1e6;
        pos += block as u64;
        ctl.collect();
        if i >= 50 {
            total += us;
            worst = worst.max(us);
        }
        sink += left[block / 2];
    }
    std::hint::black_box(sink);
    Report {
        tracks,
        block,
        mean_us: total / blocks as f64,
        worst_us: worst,
        budget_us: block as f64 / SAMPLE_RATE as f64 * 1e6,
    }
}

/// The same chain run by the engine's own session clock: each track's four slots (half
/// audio, half MIDI, loops of a bar counted in beats) follow on with "Next" every bar, under a
/// tempo map with a ramp, and nobody sends anything after the first launch.
pub fn run_engine_follow_chain(tracks: usize, block: usize, blocks: usize) -> Report {
    use crate::clock::{Follow, FollowAction};
    use crate::session::{SessionClip, SlotEntry, SlotInfo};
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 0,
        voices: 16,
        workers: workers(),
        returns: crate::RETURNS,
    });
    let bar = SAMPLE_RATE as u64 * 2;
    let sample = noise_sample(0x5a1d_77e3, 0.2);
    let notes = Arc::new(Notes::new(
        (0..16u64)
            .map(|k| Note {
                start: k * bar / 16,
                len: bar / 32,
                pitch: 48 + (k * 7 % 24) as u8,
                velocity: 0.8,
            })
            .collect(),
    ));
    ctl.send(Command::Retime {
        bpm: 120.0,
        beats: 4,
        unit: 4,
        offset: 0,
        map: Some(Arc::new(crate::TempoMap::new(
            0,
            &[
                (0.0, 120.0, true),
                (64.0, 100.0, false),
                (128.0, 126.0, false),
            ],
            &[],
        ))),
        keep: false,
        at: None,
    })
    .unwrap();
    let follow = Follow {
        on: true,
        linked: true,
        times: 1,
        actions: [FollowAction::Next, FollowAction::None],
        chances: [1.0, 0.0],
        ..Default::default()
    };
    for t in 0..tracks {
        let midi = t % 2 == 1;
        if midi {
            ctl.send(Command::SetInstrument {
                track: t,
                synth: Some(crate::synth::SynthSettings::default()),
            })
            .unwrap();
        }
        for scene in 0..4 {
            let clip = if midi {
                SessionClip {
                    audio: None,
                    midi: Some(MidiClip {
                        id: 1,
                        start: 0,
                        len: bar,
                        notes: notes.clone(),
                    }),
                    len: bar,
                    origin: None,
                }
            } else {
                let mut c = Clip::whole(1, 0, sample.clone());
                c.offset = scene as u64 * bar;
                c.len = bar;
                SessionClip {
                    audio: Some(c),
                    midi: None,
                    len: bar,
                    origin: None,
                }
            };
            ctl.send(Command::SetSlot {
                track: t,
                scene,
                slot: Some(Box::new(SlotEntry {
                    env: None,
                    clip,
                    info: SlotInfo {
                        follow,
                        legato: false,
                        beats: 4.0,
                    },
                })),
            })
            .unwrap();
        }
        ctl.send(Command::LaunchSlot {
            track: t,
            scene: 0,
            at: 0,
            origin: None,
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    let (mut total, mut worst, mut sink) = (0.0, 0.0f64, 0.0f32);
    for i in 0..blocks + 50 {
        let t0 = Instant::now();
        engine.process(&mut left, &mut right);
        let us = t0.elapsed().as_secs_f64() * 1e6;
        ctl.collect();
        if i >= 50 {
            total += us;
            worst = worst.max(us);
        }
        sink += left[block / 2];
    }
    std::hint::black_box(sink);
    Report {
        tracks,
        block,
        mean_us: total / blocks as f64,
        worst_us: worst,
        budget_us: block as f64 / SAMPLE_RATE as f64 * 1e6,
    }
}

fn warm_up(engine: &mut Engine, left: &mut [f32], right: &mut [f32]) {
    for _ in 0..50 {
        engine.process(left, right);
    }
}

/// The worst block for routing: every track routed into a group of 8 and every other track's
/// compressor keyed by track 0, all arriving in one block (opening a big song). Returns the
/// best of `tries` such blocks, µs, at 32 frames.
pub fn run_routing_burst(tracks: usize, tries: usize) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..tries {
        let (mut e, mut c) = new(Config {
            max_block: 32,
            tracks,
            clips_per_track: 1,
            queue: 4096,
            record_buffer: 1024,
            max_latency: 0,
            returns: crate::RETURNS,
            voices: 16,
            workers: workers(),
        });
        let (mut l, mut r) = (vec![0.0; 32], vec![0.0; 32]);
        e.process(&mut l, &mut r);
        let groups = tracks / 8;
        for t in 0..tracks - groups {
            c.send(Command::SetTrackOutput {
                track: t,
                output: Some(tracks - groups + t / 8),
            })
            .unwrap();
        }
        for t in 1..tracks {
            c.send(Command::SetSidechain {
                track: t,
                device: crate::devices::Device::Comp,
                source: Some(0),
                pre: false,
            })
            .unwrap();
        }
        let t0 = Instant::now();
        e.process(&mut l, &mut r);
        best = best.min(t0.elapsed().as_secs_f64() * 1e6);
    }
    best
}

/// `tracks` tracks of two overlapping clips each (128 clips at 64 tracks), every clip with a
/// clip envelope when `shaped`: equal-power fades in and out, and gain and pan envelopes with
/// a point every 100 ms (Live's clip envelopes, [`crate::ClipShape`]); else plain clips.
pub fn run_shaped_clips(tracks: usize, block: usize, blocks: usize, shaped: bool) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 2,
        queue: tracks * 4 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let frames = SAMPLE_RATE as usize * 10;
    let sample = noise_sample(0x2545_f491, 0.2);
    for t in 0..tracks {
        for c in 0..2u32 {
            let mut clip = Clip::whole(c, c as u64 * 64, sample.clone());
            clip.fade_in = 4800;
            clip.fade_out = 4800;
            if shaped {
                let step = SAMPLE_RATE as usize / 10;
                let pts = |f: fn(usize) -> f32| {
                    (0..frames / step)
                        .map(|i| ((i * step) as u64, f(i)))
                        .collect()
                };
                clip.shape = crate::ClipShape::make(
                    true,
                    true,
                    pts(|i| 0.5 + 0.4 * ((i % 7) as f32 / 7.0)),
                    pts(|i| ((i % 5) as f32 / 2.5) - 1.0),
                );
            }
            ctl.send(Command::AddClip { track: t, clip }).unwrap();
        }
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Warped clips: one a track, 10 s of a recording at 100 bpm in a song at 120, warped as they
/// play (`mode`: Tones or Re-Pitch), or (`None`) a render of the same played as a plain clip.
/// The song's tempo moves a little every 50 blocks, which a warp in the engine follows at once.
pub fn run_warped(
    tracks: usize,
    block: usize,
    blocks: usize,
    mode: Option<crate::stretch::Mode>,
) -> Report {
    use crate::stretch::ClipWarp;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 4 + 64,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let sample = noise_sample(0x3c6e_f372, 0.2);
    let beats = 16.0;
    for t in 0..tracks {
        let clip = Clip::whole(1, 0, sample.clone());
        match mode {
            Some(m) => {
                // Each track's recording starts a little later, so their windows don't all
                // fall on the same block.
                let b0 = t as f64 * 0.013;
                let pts = [(0.0, 0.0), (beats, beats * 28_800.0)];
                let warp = Box::new(ClipWarp::live(m, b0, &pts, b0, b0 + beats));
                ctl.send(Command::AddWarpedClip {
                    track: t,
                    clip,
                    warp,
                })
                .unwrap();
            }
            None => ctl.send(Command::AddClip { track: t, clip }).unwrap(),
        }
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    let (mut sum, mut worst) = (0.0, 0.0f64);
    let rounds = (blocks / 50).max(1);
    for i in 0..rounds {
        if mode.is_some() {
            ctl.send(Command::Retime {
                bpm: 118.0 + (i % 5) as f32,
                beats: 4,
                unit: 4,
                offset: 0,
                map: None,
                keep: true,
                at: None,
            })
            .unwrap();
        }
        let r = time(&mut engine, tracks, block, 50, &mut left, &mut right);
        sum += r.mean_us;
        worst = worst.max(r.worst_us);
    }
    Report {
        tracks,
        block,
        mean_us: sum / rounds as f64,
        worst_us: worst,
        budget_us: block as f64 / SAMPLE_RATE as f64 * 1e6,
    }
}

/// The mix of [`run_with`] (EQ, compressor and both sends on every track), with a stem tap on
/// every track and every return when `tapped` (an export of stems in one pass).
pub fn run_taps(tracks: usize, block: usize, blocks: usize, tapped: bool) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 6 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let sample = noise_sample(0x1357_9bdf, 0.2);
    for t in 0..tracks {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1, 0, sample.clone()),
        })
        .unwrap();
        let eq = EqSettings {
            on: true,
            cut: 40.0,
            low_db: 2.0,
            ..Default::default()
        };
        ctl.send(Command::SetTrackEq { track: t, eq }).unwrap();
        ctl.send(Command::SetTrackSend {
            track: t,
            send: 0,
            amount: 0.3,
        })
        .unwrap();
    }
    if tapped {
        let lanes: Vec<usize> = (0..tracks)
            .chain((0..crate::RETURNS).map(|r| crate::RETURN_LANE + r))
            .collect();
        ctl.send(Command::SetTaps(Some(Box::new(crate::Taps::new(
            &lanes, block,
        )))))
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

// ---- Effects round two and instruments round three (crate::kinds, drift.rs, fm.rs) ----

/// What [`run_fx2`] puts on every track, by `which`.
pub const FX2_ROWS: [&str; 9] = [
    "Echo (wow, flutter, reverb in the loop, ducking)",
    "Drum Buss (comp, hard drive, crunch, transients, boom, damp)",
    "Roar (3 stages in series, 2x)",
    "Roar (multiband, 4x, feedback)",
    "Shifter (pitch, +7 semitones)",
    "Shifter (frequency, wide, feedback)",
    "Vocoder (40 bands, noise carrier, unvoiced)",
    "Hybrid Reverb (2.5 s hall, convolution)",
    "Hybrid Reverb (2.5 s hall, half convolution, half algorithmic)",
];

/// One round-two effect on every track over noise, in its free chain (`which` indexes
/// [`FX2_ROWS`]).
pub fn run_fx2(tracks: usize, block: usize, blocks: usize, which: u32) -> Report {
    use crate::kinds::{drum_buss, echo, hybrid, roar, shifter, vocoder};
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 256,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let frames = SAMPLE_RATE as usize * 10;
    let mut x: u32 = 0x9e37_79b9;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32) * 0.8 - 0.4
    };
    let sample = Arc::new(Sample::new(
        (0..frames).map(|_| noise()).collect(),
        (0..frames).map(|_| noise()).collect(),
    ));
    let effect = match which {
        0 => echo::echo_floats(&crate::echo::EchoSettings {
            on: true,
            wow: 0.5,
            flutter: 0.5,
            reverb: 0.5,
            reverb_loop: true,
            duck: 0.5,
            feedback: 0.7,
            ..Default::default()
        })
        .to_vec(),
        1 => drum_buss::drum_buss_floats(&crate::drumbuss::DrumBussSettings {
            on: true,
            drive: 0.6,
            drive_type: 2,
            crunch: 0.5,
            transients: 0.5,
            boom: 0.6,
            damp: 9000.0,
            ..Default::default()
        })
        .to_vec(),
        2 | 3 => roar::roar_floats(&crate::roar::RoarSettings {
            on: true,
            routing: if which == 2 {
                crate::roar::Routing::Serial
            } else {
                crate::roar::Routing::Multiband
            },
            oversample: if which == 2 { 2 } else { 4 },
            fb_amount: if which == 3 { 0.5 } else { 0.0 },
            ..Default::default()
        })
        .to_vec(),
        4 | 5 => shifter::shifter_floats(&crate::shifter::ShifterSettings {
            on: true,
            mode: if which == 4 {
                crate::shifter::ShiftMode::Pitch
            } else {
                crate::shifter::ShiftMode::Frequency
            },
            wide: true,
            feedback: 0.3,
            ..Default::default()
        })
        .to_vec(),
        6 => vocoder::vocoder_floats(
            &crate::vocoder::VocoderSettings {
                on: true,
                bands: 40,
                unvoiced: 0.5,
                ..Default::default()
            },
            None,
        )
        .to_vec(),
        _ => hybrid::hybrid_floats(&crate::hybrid::HybridSettings {
            on: true,
            decay: 2.5,
            blend: if which == 8 { 0.5 } else { 0.0 },
            mix: 0.5,
            ..Default::default()
        })
        .to_vec(),
    };
    let code = [
        echo::CODE,
        drum_buss::CODE,
        roar::CODE,
        roar::CODE,
        shifter::CODE,
        shifter::CODE,
        vocoder::CODE,
        hybrid::CODE,
        hybrid::CODE,
    ][(which as usize).min(8)];
    for t in 0..tracks {
        let clip = Clip::whole(1, 0, sample.clone());
        ctl.send(Command::AddClip { track: t, clip }).unwrap();
        let device = ctl.device(code, true, &effect);
        ctl.send(Command::SetDevice {
            track: t,
            slot: 0,
            device,
        })
        .unwrap();
        ctl.send(Command::SetDeviceOrder {
            track: t,
            order: crate::chain::Order::new(&[0]),
        })
        .unwrap();
        // Let the queue drain now and then (what it lets go of goes back).
        let mut l = vec![0.0; block];
        let mut r = vec![0.0; block];
        engine.process(&mut l, &mut r);
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Drift (`fm` false: saw and pulse, the ladder, drift, the LFO on the cutoff) or FM (`fm`
/// true: algorithm 1, feedback, the filter on) tracks each holding `voices` notes.
pub fn run_synth2(tracks: usize, voices: usize, block: usize, blocks: usize, fm: bool) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 6 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    for t in 0..tracks {
        let notes = (0..voices)
            .map(|i| Note {
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                pitch: 36 + (i * 5 % 48) as u8,
                velocity: 0.8,
            })
            .collect();
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        let kind = if fm {
            crate::sampler::Kind::Fm
        } else {
            crate::sampler::Kind::Drift
        };
        ctl.send(Command::SetInstrumentKind { track: t, kind })
            .unwrap();
        if fm {
            let mut s = crate::fm::FmSettings {
                feedback: 0.4,
                filter: 1,
                ..Default::default()
            };
            s.ops[2].level = 0.4;
            s.ops[3].level = 0.3;
            ctl.send(Command::SetFm {
                track: t,
                settings: Box::new(s),
            })
            .unwrap();
        } else {
            ctl.send(Command::SetDrift {
                track: t,
                settings: Box::new(crate::drift::DriftSettings {
                    osc1: 4,
                    shape: 0.4,
                    ladder: true,
                    drift: 0.5,
                    lfo_amount: 0.3,
                    ..Default::default()
                }),
            })
            .unwrap();
        }
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

// ---- Rows the M17 referee added: racks, the cue bus, Audio From at 128 tracks ----

/// Tracks each with one Audio Effect Rack of `chains` parallel chains, an EQ in each, and two
/// macros mapped to the first chain's EQ (so the rack's settings are worked out every block,
/// as automation or a moving macro makes them).
pub fn run_rack(tracks: usize, block: usize, blocks: usize, chains: usize) -> Report {
    run_split_rack(tracks, block, blocks, chains, [0.0; 5])
}

/// As [`run_rack`], the rack split by `split` (its numbers at [`crate::chain::SPLIT_AT`]: kind
/// 1 bands or 2 mid and side, bands, three crossovers): a Multiband or Mid-Side Rack.
pub fn run_split_rack(
    tracks: usize,
    block: usize,
    blocks: usize,
    chains: usize,
    split: [f32; 5],
) -> Report {
    run_split_rack_with(tracks, block, blocks, chains, split, false)
}

/// [`run_split_rack`], its bands cut by linear-phase crossovers when `linear`
/// ([`crate::linphase`]).
pub fn run_split_rack_with(
    tracks: usize,
    block: usize,
    blocks: usize,
    chains: usize,
    split: [f32; 5],
    linear: bool,
) -> Report {
    use crate::chain::{rack_defaults, MacroMap, Order, RackLayout, FLOATS, RACK, SPLIT_AT};
    let chains = chains.clamp(1, crate::chain::RACK_CHAINS);
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * (chains + 6) + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let sample = noise_sample(0x2468_ace1, 0.2);
    let eq = [1.0, 40.0, 120.0, 2.0, 1000.0, -3.0, 0.9, 8000.0, 1.5];
    let mut rack = [0.0f32; FLOATS];
    rack_defaults(&mut rack);
    rack[0] = 0.4;
    rack[1] = 0.7;
    rack[SPLIT_AT..SPLIT_AT + 5].copy_from_slice(&split);
    rack[SPLIT_AT + crate::splitter::LINEAR_AT] = if linear { 1.0 } else { 0.0 };
    for t in 0..tracks {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1, 0, sample.clone()),
        })
        .unwrap();
        let device = ctl.device(RACK, true, &rack);
        ctl.send(Command::SetDevice {
            track: t,
            slot: 0,
            device,
        })
        .unwrap();
        for c in 0..chains {
            let device = ctl.device(1, true, &eq);
            ctl.send(Command::SetDevice {
                track: t,
                slot: 1 + c,
                device,
            })
            .unwrap();
        }
        let mut layout = RackLayout {
            count: chains as u8,
            map_count: 2,
            ..Default::default()
        };
        for (c, chain) in layout.chains.iter_mut().take(chains).enumerate() {
            *chain = Order::new(&[1 + c as u16]);
        }
        for (k, param) in [(0u8, 3u32), (1, 5)] {
            layout.maps[k as usize] = MacroMap {
                macro_index: k,
                target: 1,
                param,
                min: -12.0,
                max: 6.0,
                log: false,
                ..Default::default()
            };
        }
        ctl.send(Command::SetRackLayout {
            track: t,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        ctl.send(Command::SetDeviceOrder {
            track: t,
            order: Order::new(&[0]),
        })
        .unwrap();
        let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
        engine.process(&mut l, &mut r);
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

// ---- Racks of chains (M18): Instrument Racks and Drum Racks ----

/// Instrument tracks each playing an 8-note chord through an Instrument Rack of `chains`
/// chains, each a built-in synth (with an EQ after it when `fx`), split by key so each chain
/// plays one note of the chord (the same voices as [`run_synth`] with 8, through the rack).
pub fn run_instrument_rack(
    tracks: usize,
    block: usize,
    blocks: usize,
    chains: usize,
    fx: bool,
) -> Report {
    use crate::chain::{Order, INSTRUMENT_RACK};
    use crate::racks::{chain_lane, ChainLayout, Zone};
    let chains = chains.clamp(1, 16);
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: 16 * chains + 64,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let eq = [1.0, 40.0, 120.0, 2.0, 1000.0, -3.0, 0.9, 8000.0, 1.5];
    for t in 0..tracks {
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        let device = ctl.device(INSTRUMENT_RACK, true, &[]);
        ctl.send(Command::SetDevice {
            track: t,
            slot: 0,
            device,
        })
        .unwrap();
        let mut layout = ChainLayout {
            count: chains,
            ..Default::default()
        };
        for (c, spec) in layout.chains.iter_mut().take(chains).enumerate() {
            ctl.send(Command::SetInstrument {
                track: chain_lane(t, c),
                synth: Some(crate::synth::SynthSettings::default()),
            })
            .unwrap();
            let device = ctl.device(1, true, &eq);
            ctl.send(Command::SetDevice {
                track: t,
                slot: 1 + c,
                device,
            })
            .unwrap();
            let lo = (36 + c * 6) as f32;
            spec.key = Zone::new(lo, lo + 5.0, 0.0, 0.0);
            if fx {
                spec.order = Order::new(&[1 + c as u16]);
            }
            spec.pan = c as f32 / chains as f32 - 0.5;
        }
        ctl.send(Command::SetChainLayout {
            track: t,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        ctl.send(Command::SetDeviceOrder {
            track: t,
            order: Order::new(&[0]),
        })
        .unwrap();
        let notes = (0..8)
            .map(|i| Note {
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                pitch: 36 + (i * 6 % 48) as u8,
                velocity: 0.8,
            })
            .collect();
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
        let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
        engine.process(&mut l, &mut r);
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// [`run_drums`]'s pattern on a Drum Rack of 16 pad chains: each pad its own Drum Sampler,
/// choke groups as there; with `fx`, an EQ on every pad and every pad sending to a return chain
/// with an EQ of its own.
pub fn run_drum_rack(tracks: usize, block: usize, blocks: usize, fx: bool) -> Report {
    use crate::chain::{Order, DRUM_RACK};
    use crate::racks::{chain_lane, ChainLayout, Zone};
    use crate::sampler::{Kind, PadSettings, FIRST_PAD, PADS};
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: 8 * PADS + 64,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let samples: Vec<Arc<Sample>> = (0..PADS as u32)
        .map(|i| noise_sample(0x2545_f491 ^ (i * 77_777), 0.2))
        .collect();
    let eq = [1.0, 40.0, 120.0, 2.0, 1000.0, -3.0, 0.9, 8000.0, 1.5];
    let step = SAMPLE_RATE as u64 / 16;
    let steps = 16 * 600;
    for t in 0..tracks {
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        let device = ctl.device(DRUM_RACK, true, &[]);
        ctl.send(Command::SetDevice {
            track: t,
            slot: 0,
            device,
        })
        .unwrap();
        let mut layout = ChainLayout {
            count: PADS,
            return_count: fx as usize,
            ..Default::default()
        };
        for (pad, s) in samples.iter().enumerate() {
            let lane = chain_lane(t, pad);
            ctl.send(Command::SetInstrument {
                track: lane,
                synth: Some(crate::synth::SynthSettings::default()),
            })
            .unwrap();
            ctl.send(Command::SetInstrumentKind {
                track: lane,
                kind: Kind::Drums,
            })
            .unwrap();
            ctl.send(Command::SetDrumPadSample {
                track: lane,
                pad: 0,
                sample: Some(s.clone()),
            })
            .unwrap();
            ctl.send(Command::SetDrumPad {
                track: lane,
                pad: 0,
                settings: PadSettings {
                    tune: (pad as f32 - 8.0) * 0.5,
                    ..Default::default()
                },
            })
            .unwrap();
            let device = ctl.device(1, true, &eq);
            ctl.send(Command::SetDevice {
                track: t,
                slot: 1 + pad,
                device,
            })
            .unwrap();
            let spec = &mut layout.chains[pad];
            let note = (FIRST_PAD as usize + pad) as f32;
            spec.key = Zone::new(note, note, 0.0, 0.0);
            spec.play = FIRST_PAD;
            spec.pan = pad as f32 / 8.0 - 1.0;
            spec.choke = (pad % 4 == 3) as u8;
            if fx {
                spec.sends[0] = 0.3;
                spec.order = Order::new(&[1 + pad as u16]);
            }
            if pad % 4 == 3 {
                let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
                engine.process(&mut l, &mut r);
            }
        }
        let device = ctl.device(1, true, &eq);
        ctl.send(Command::SetDevice {
            track: t,
            slot: 1 + PADS,
            device,
        })
        .unwrap();
        layout.returns[0].order = Order::new(&[1 + PADS as u16]);
        ctl.send(Command::SetChainLayout {
            track: t,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        ctl.send(Command::SetDeviceOrder {
            track: t,
            order: Order::new(&[0]),
        })
        .unwrap();
        let notes = (0..steps)
            .flat_map(|i| {
                (0..3).map(move |k| Note {
                    start: i as u64 * step,
                    len: step / 2,
                    pitch: FIRST_PAD + ((i * 5 + k * 7 + t) % PADS) as u8,
                    velocity: 0.5 + 0.1 * k as f32,
                })
            })
            .collect();
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: steps as u64 * step,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
        let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
        engine.process(&mut l, &mut r);
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// The mix of [`run_taps`] (EQ and a send on every track) with the cue bus playing a preview
/// when `cue` (a browser preview while the song plays).
pub fn run_cue(tracks: usize, block: usize, blocks: usize, cue: bool) -> Report {
    let (mut engine, mut ctl) = mix_with_sends(tracks, block, 0x0bad_cafe);
    if cue {
        let preview = noise_sample(0x5eed_1234, 0.3);
        ctl.send(Command::SetCue {
            sample: Some(preview),
            gain: 0.5,
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// The mix of [`run_taps`] where, when `routed`, every odd track takes Audio From the track
/// before it (after its devices) and is armed, so it monitors that track (resampling a
/// track); and every fourth track's compressor is keyed by track 0 before its fader.
pub fn run_audio_from(tracks: usize, block: usize, blocks: usize, routed: bool) -> Report {
    use crate::routing::Tap;
    let (mut engine, mut ctl) = mix_with_sends(tracks, block, 0x7777_1111);
    if routed {
        for t in (1..tracks).step_by(2) {
            ctl.send(Command::SetAudioFrom {
                track: t,
                from: Some((t - 1, Tap::PostFx)),
            })
            .unwrap();
            ctl.send(Command::SetTrackArm {
                track: t,
                arm: true,
            })
            .unwrap();
        }
        for t in (4..tracks).step_by(4) {
            ctl.send(Command::SetTrackComp {
                track: t,
                comp: CompSettings {
                    on: true,
                    threshold_db: -30.0,
                    ..Default::default()
                },
            })
            .unwrap();
            ctl.send(Command::SetSidechainSource {
                track: t,
                key: 0,
                index: 0,
                source: Some(0),
                tap: Tap::PreFx,
            })
            .unwrap();
        }
        let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
        engine.process(&mut l, &mut r);
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// An engine with a clip, an EQ and a send on each of `tracks` tracks (not yet playing).
fn mix_with_sends(tracks: usize, block: usize, seed: u32) -> (Engine, crate::Controller) {
    let (engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let sample = noise_sample(seed, 0.2);
    for t in 0..tracks {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1, 0, sample.clone()),
        })
        .unwrap();
        let eq = EqSettings {
            on: true,
            cut: 40.0,
            low_db: 2.0,
            ..Default::default()
        };
        ctl.send(Command::SetTrackEq { track: t, eq }).unwrap();
        ctl.send(Command::SetTrackSend {
            track: t,
            send: 0,
            amount: 0.3,
        })
        .unwrap();
    }
    (engine, ctl)
}

// ---- Effects round three (crate::kinds) ----

/// What [`run_fx3`] puts on every track, by `which`, with its kind and numbers.
/// Every registered kind that has a bench row ([`crate::chain::KindInfo::bench`]): what it is
/// doing, its code and its numbers. Auto Pan's and every device's in a file of its own are
/// here (the others are in the rounds' rows below).
pub fn device_rows() -> Vec<(&'static str, u16, Vec<f32>)> {
    crate::chain::kinds()
        .filter(|k| k.params_for.is_none())
        .filter_map(|k| k.bench.map(|(what, floats)| (what, k.code, floats())))
        .collect()
}

/// The registered instruments' rows in the registry: a `.bench(..)` on an instrument's
/// parameters' holder ([`crate::chain::KindInfo::instrument_params`]), as (what, the
/// instrument's code, its settings' numbers), run by [`run_instrument`].
pub fn instrument_rows() -> Vec<(&'static str, u8, Vec<f32>)> {
    crate::chain::kinds()
        .filter_map(|k| {
            let code = k.params_for?;
            k.bench.map(|(what, floats)| (what, code, floats()))
        })
        .collect()
}

/// `tracks` instrument tracks each playing the registered instrument `code` with these
/// settings: a hit every 1/16 at 120 bpm (3,000 frames, held half of it), up and down two
/// octaves around C3, with its parameters' holder in place as the page puts it.
pub fn run_instrument(
    tracks: usize,
    block: usize,
    blocks: usize,
    code: u8,
    floats: &[f32],
) -> Report {
    use crate::instrument::SYNTH3_FLOATS;
    use crate::sampler::Kind;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let holder = crate::chain::kinds().find(|k| k.params_for == Some(code));
    for t in 0..tracks {
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        let index = crate::instrument::instrument_index(code).expect("registered");
        ctl.send(Command::SetInstrumentKind {
            track: t,
            kind: Kind::Unit(index),
        })
        .unwrap();
        let mut v = Box::new([0.0f32; SYNTH3_FLOATS]);
        v[..floats.len()].copy_from_slice(floats);
        ctl.send(Command::SetSynth3 {
            track: t,
            kind: code,
            floats: v,
        })
        .unwrap();
        if let Some(h) = holder {
            let slot = crate::chain::SLOTS;
            let device = ctl.device(h.code, true, floats);
            ctl.send(Command::SetDevice {
                track: t,
                slot,
                device,
            })
            .unwrap();
        }
        let notes: Vec<Note> = (0..600 * 16)
            .map(|i| Note {
                start: i as u64 * 3000,
                len: 1500,
                pitch: 48 + (i * 7 % 25) as u8,
                velocity: 0.6 + 0.4 * ((i % 4) as f32 / 3.0),
            })
            .collect();
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

pub fn fx3_rows() -> Vec<(&'static str, u16, Vec<f32>)> {
    use crate::kinds;
    vec![
        (
            "Beat Repeat (every beat, 1/16 grid, variation, pitch decay, filter)",
            kinds::beat_repeat::CODE,
            crate::beatrepeat::BeatRepeatSettings {
                on: true,
                interval: 1.0,
                offset: 0.0,
                gate: 4.0,
                variation: 5.0,
                auto: true,
                pitch: -5.0,
                pitch_decay: 0.5,
                filter: true,
                decay: 0.2,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Grain Delay (60 Hz grains, spray, random pitch, feedback)",
            kinds::grain_delay::CODE,
            crate::graindelay::GrainDelaySettings {
                on: true,
                pitch: 7.0,
                random: 0.3,
                spray: 50.0,
                feedback: 0.5,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Amp (Heavy: three stages, tone stack, power stage)",
            kinds::amp::CODE,
            crate::amp::AmpSettings {
                on: true,
                model: crate::amp::AmpModel::Heavy,
                gain: 0.8,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Cabinet (4x12, far: nine sections and the room)",
            kinds::cabinet::CODE,
            crate::kinds::cabinet::CabinetSettings {
                on: true,
                speaker: crate::kinds::cabinet::Speaker::FourByTwelve,
                position: crate::kinds::cabinet::MicPosition::Far,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Corpus (plate, 24 modes, filtered input)",
            kinds::corpus::CODE,
            crate::corpus::CorpusSettings {
                on: true,
                body: crate::corpus::Body::Plate,
                freq: 110.0,
                filter_width: 3.0,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Spectral Resonator (24 partials, unison 4)",
            kinds::spectral_resonator::CODE,
            crate::spectral::SpectralResonatorSettings {
                on: true,
                unison: 4.0,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Spectral Time (frozen, delay with feedback, tilt, spray, shift)",
            kinds::spectral_time::CODE,
            crate::spectral::SpectralTimeSettings {
                on: true,
                freeze: true,
                retrigger: true,
                tilt: 0.5,
                spray: 0.5,
                shift: 50.0,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
    ]
}

/// One round-three effect (`which` indexes [`fx3_rows`]) on every track over noise, in its
/// free chain.
pub fn run_fx3(tracks: usize, block: usize, blocks: usize, which: usize) -> Report {
    let (_, code, effect) = fx3_rows().swap_remove(which);
    run_device(tracks, block, blocks, code, &effect)
}

/// A device of kind `code` with numbers `effect` on every track over noise, in its free chain.
pub fn run_device(tracks: usize, block: usize, blocks: usize, code: u16, effect: &[f32]) -> Report {
    run_device_auto(tracks, block, blocks, code, effect, None)
}

/// [`run_device`] with, given `auto` (a float's index, from, to), that float automated on every
/// track: a slow ramp over two minutes, so it moves every block (as automation, a macro or a
/// MIDI-mapped knob turning does).
pub fn run_device_auto(
    tracks: usize,
    block: usize,
    blocks: usize,
    code: u16,
    effect: &[f32],
    auto: Option<(u16, f32, f32)>,
) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 4096,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let frames = SAMPLE_RATE as usize * 10;
    let mut x: u32 = 0x9e37_79b9;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32) * 0.8 - 0.4
    };
    let sample = Arc::new(Sample::new(
        (0..frames).map(|_| noise()).collect(),
        (0..frames).map(|_| noise()).collect(),
    ));
    for t in 0..tracks {
        let clip = Clip::whole(1, 0, sample.clone());
        ctl.send(Command::AddClip { track: t, clip }).unwrap();
        let device = ctl.device(code, true, effect);
        ctl.send(Command::SetDevice {
            track: t,
            slot: 0,
            device,
        })
        .unwrap();
        ctl.send(Command::SetDeviceOrder {
            track: t,
            order: crate::chain::Order::new(&[0]),
        })
        .unwrap();
        if let Some((index, from, to)) = auto {
            ctl.send(Command::SetAutomation {
                track: t,
                param: crate::Param::Unit { slot: 0, index },
                envelope: Some(Arc::new(crate::Envelope::new(vec![
                    (0, from),
                    (SAMPLE_RATE as u64 * 120, to),
                ]))),
            })
            .unwrap();
        }
        let mut l = vec![0.0; block];
        let mut r = vec![0.0; block];
        engine.process(&mut l, &mut r);
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

// ---- Round four (crate::kinds, crate::modulators, analog.rs, electric.rs, Simpler modes) ----

/// What [`run_fx4`] puts on every track, by `which`, with its kind and numbers: the round-four
/// effects, then the modulators (each mapped to a device after it: see [`run_modulator`]).
pub fn fx4_rows() -> Vec<(&'static str, u16, Vec<f32>)> {
    use crate::kinds::erosion::*;
    use crate::kinds::pedal::*;
    use crate::kinds::resonators::*;
    use crate::kinds::vinyl::*;
    use crate::kinds::{erosion, pedal, resonators, spectrum, vinyl};
    vec![
        (
            "Pedal (fuzz, full gain, tone stack, sub)",
            pedal::CODE,
            PedalSettings {
                on: true,
                kind: PedalKind::Fuzz,
                gain: 1.0,
                bass: 0.5,
                mid: -0.3,
                treble: 0.4,
                sub: true,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Erosion (wide noise)",
            erosion::CODE,
            ErosionSettings {
                on: true,
                mode: ErosionMode::WideNoise,
                amount: 0.8,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Vinyl Distortion (tracing, pinch, crackle)",
            vinyl::CODE,
            VinylSettings {
                on: true,
                pinch_drive: 0.6,
                crackle: 0.5,
                density: 0.6,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Resonators (five, filtered input)",
            resonators::CODE,
            ResonatorsSettings {
                on: true,
                filter: 2,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        ("Spectrum (probe)", spectrum::CODE, vec![1.0, 1.0]),
    ]
}

/// One round-four effect (`which` indexes [`fx4_rows`]) on every track over noise.
pub fn run_fx4(tracks: usize, block: usize, blocks: usize, which: usize) -> Report {
    let (_, code, effect) = fx4_rows().swap_remove(which);
    run_device(tracks, block, blocks, code, &effect)
}

/// The modulators: what [`run_modulator`] puts on every track.
pub fn modulator_rows() -> Vec<(&'static str, u16, Vec<f32>)> {
    use crate::modulators::*;
    vec![
        (
            "LFO (smooth random, jitter) moving an Auto Filter's cutoff",
            LFO,
            LfoSettings {
                on: true,
                wave: 6,
                hz: 4.0,
                jitter: 0.5,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Envelope Follower moving an Auto Filter's cutoff",
            FOLLOWER,
            FollowerSettings {
                on: true,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
        (
            "Shaper (synced) moving an Auto Filter's cutoff",
            SHAPER,
            ShaperSettings {
                on: true,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
        ),
    ]
}

/// A modulator (`which` indexes [`modulator_rows`]) on every track over noise, mapped to an
/// Auto Filter's cutoff after it: the filter's settings are worked out every block.
pub fn run_modulator(tracks: usize, block: usize, blocks: usize, which: usize) -> Report {
    use crate::chain::{MacroMap, Order, RackLayout};
    let (_, code, floats) = modulator_rows().swap_remove(which);
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let sample = noise_sample(7, 0.3);
    let filter = crate::effects::AutoFilterSettings {
        on: true,
        ..Default::default()
    };
    let mut fv = [0.0f32; 15];
    fv[0] = 1.0;
    fv[2] = filter.cutoff;
    fv[3] = 0.3;
    fv[14] = 1.0;
    for t in 0..tracks {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1, 0, sample.clone()),
        })
        .unwrap();
        for (slot, code, v) in [(0, code, &floats[..]), (1, 8, &fv[..])] {
            let device = ctl.device(code, true, v);
            ctl.send(Command::SetDevice {
                track: t,
                slot,
                device,
            })
            .unwrap();
        }
        ctl.send(Command::SetDeviceOrder {
            track: t,
            order: Order::new(&[0, 1]),
        })
        .unwrap();
        let mut layout = RackLayout::default();
        layout.maps[0] = MacroMap {
            macro_index: 0,
            target: 1,
            param: 2,
            min: 200.0,
            max: 8000.0,
            log: true,
            ..Default::default()
        };
        layout.map_count = 1;
        ctl.send(Command::SetRackLayout {
            track: t,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
        engine.process(&mut l, &mut r);
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}

/// Round four's instruments: Analog (`kind` 6: both filters in series, both LFOs), Electric
/// (7), Tension (8: bowed, a cello body and sympathetic strings), the Granulator (its code: a
/// cloud of 120 ms grains, 30 a second, from a noise sample, scanning), Looplet (its code: four
/// heads on a noise sample, two tape, two grains), or the Sampler in Slice
/// mode (1: 16 slices of a noise sample, poly), each track
/// holding `voices` notes (Slice: retriggered every 1/16 at 120 bpm).
pub fn run_synth3(tracks: usize, voices: usize, block: usize, blocks: usize, kind: u8) -> Report {
    use crate::instrument::SYNTH3_FLOATS;
    use crate::sampler::Kind;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 8 + 16,
        record_buffer: 4096,
        max_latency: 0,
        returns: crate::RETURNS,
        voices: 16,
        workers: workers(),
    });
    let sample = noise_sample(11, 0.3);
    let floats: Vec<f32> = match kind {
        6 => {
            let mut s = crate::analog::AnalogSettings {
                filter2_on: true,
                ..Default::default()
            };
            s.lfo[0].amount = 0.05;
            s.lfo[1].amount = 0.4;
            s.filter[0].drive = 0.3;
            s.to_floats().to_vec()
        }
        7 => crate::electric::ElectricSettings::default()
            .to_floats()
            .to_vec(),
        // Tension: bowed, a cello body, sympathetic strings, vibrato.
        8 => crate::kinds::tension::TensionSettings {
            sympathetic: 0.5,
            vib_depth: 20.0,
            body: crate::kinds::tension::BodyKind::Cello,
            ..Default::default()
        }
        .to_floats()
        .to_vec(),
        crate::kinds::granulator::CODE => crate::kinds::granulator::GranulatorSettings {
            mode: 1,
            density: 30.0,
            size_ms: 120.0,
            spray_ms: 200.0,
            spread: 0.6,
            scan: 0.25,
            ..Default::default()
        }
        .to_floats()
        .to_vec(),
        // Looplet: all four heads, two as tape, two as grains.
        crate::kinds::looplet::CODE => {
            let mut s = crate::kinds::looplet::LoopletSettings::default();
            for h in s.heads.iter_mut() {
                h.on = true;
            }
            s.to_floats().to_vec()
        }
        _ => {
            let mut s = crate::sampler::SimplerSettings {
                mode: crate::sampler::SimplerMode::Slice,
                poly: true,
                count: 16,
                warp: 0.8,
                ..Default::default()
            };
            for (k, st) in s.starts.iter_mut().enumerate().take(16) {
                *st = k as f32 / 16.0;
            }
            s.to_floats().to_vec()
        }
    };
    for t in 0..tracks {
        ctl.send(Command::SetInstrument {
            track: t,
            synth: Some(crate::synth::SynthSettings::default()),
        })
        .unwrap();
        let granular =
            kind == crate::kinds::granulator::CODE || kind == crate::kinds::looplet::CODE;
        let k = match kind {
            1 => Kind::Sampler,
            _ => Kind::from_index(kind as u32),
        };
        ctl.send(Command::SetInstrumentKind { track: t, kind: k })
            .unwrap();
        if granular {
            ctl.send(Command::SetInstrumentSample {
                track: t,
                code: kind,
                sample: Some(sample.clone()),
            })
            .unwrap();
        }
        if kind == 1 {
            ctl.send(Command::SetSamplerSample {
                track: t,
                sample: Some(sample.clone()),
            })
            .unwrap();
        }
        let mut v = Box::new([0.0f32; SYNTH3_FLOATS]);
        v[..floats.len()].copy_from_slice(&floats);
        ctl.send(Command::SetSynth3 {
            track: t,
            kind,
            floats: v,
        })
        .unwrap();
        let notes: Vec<Note> = if kind == 1 {
            (0..600 * 8)
                .map(|i| Note {
                    start: i as u64 * 6000,
                    len: 3000,
                    pitch: 36 + (i % 16) as u8,
                    velocity: 0.8,
                })
                .collect()
        } else {
            (0..voices)
                .map(|i| Note {
                    start: 0,
                    len: SAMPLE_RATE as u64 * 600,
                    pitch: 36 + (i * 5 % 48) as u8,
                    velocity: 0.8,
                })
                .collect()
        };
        ctl.send(Command::AddMidiClip {
            track: t,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: SAMPLE_RATE as u64 * 600,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0; block];
    let mut right = vec![0.0; block];
    warm_up(&mut engine, &mut left, &mut right);
    time(&mut engine, tracks, block, blocks, &mut left, &mut right)
}
