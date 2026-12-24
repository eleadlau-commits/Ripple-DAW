//! The audio thread must never touch the allocator. This test counts every allocation and free
//! made while `process` runs, with commands of every kind arriving between blocks.

use ripple_engine::devices::{
    Chain, Curve, Device, GateSettings, SaturatorSettings, UtilitySettings,
};
use ripple_engine::drumbuss::DrumBussSettings;
use ripple_engine::echo::EchoSettings;
use ripple_engine::effects::{DelayFxSettings, Effect, ReverbFxSettings};
use ripple_engine::fx::{CompSettings, EqSettings};
use ripple_engine::hybrid::{HybridSettings, IrKind};
use ripple_engine::kinds::{drum_buss, echo, hybrid, roar, shifter, vocoder};
use ripple_engine::master::LimiterSettings;
use ripple_engine::roar::{RoarSettings, Routing};
use ripple_engine::sampler::{FilterKind, PadSettings, SamplerSettings, ZoneSettings};
use ripple_engine::shifter::{ShiftMode, ShifterSettings};
use ripple_engine::synth::SynthSettings;
use ripple_engine::vocoder::{Carrier, VocoderSettings};
use ripple_engine::wavetable::{
    FilterType as WtFilter, LfoShape, ModDest, ModSlot, ModSource, Wavetable, WavetableSettings,
};
use ripple_engine::{
    new, Clip, ClipShape, Command, Config, Control, Envelope, EventKind, Follow, FollowAction,
    Input, LiveNote, MidiClip, Monitor, Note, NoteEvent, Notes, Param, Plugin, Quant, Sample,
    SessionClip, Side, Slot, SlotEntry, SlotInfo, Tap, Taps, TempoMap, TrackInput, Transport,
    RETURNS, RETURN_LANE,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

struct Counting;

/// A plug-in that changes the sound and counts notes, without allocating, and says it adds a
/// delay (for compensation).
struct Plug(u64, u32);

impl Plugin for Plug {
    fn process(
        &mut self,
        _: &Transport,
        events: &[NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        self.0 += events.len() as u64;
        for x in left.iter_mut().chain(right.iter_mut()) {
            *x = 0.5 * *x + 0.01;
        }
    }
    fn latency(&self) -> u32 {
        self.1
    }
    // Automation reaches it: counted, without allocating.
    fn set_param_at(&mut self, id: u32, offset: u32, value: f64) {
        self.0 += (id + offset) as u64 + value as u64;
    }
}

/// A plug-in that runs with its neighbours as one (M25: `Plugin::process_run`, as sandboxed
/// plug-ins do), without allocating.
struct RunPlug(f32);

impl Plugin for RunPlug {
    fn process(&mut self, _: &Transport, _: &[NoteEvent], left: &mut [f32], right: &mut [f32]) {
        for x in left.iter_mut().chain(right.iter_mut()) {
            *x *= self.0;
        }
    }
    fn run_member(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
    fn process_run(
        &mut self,
        rest: &mut [Option<&mut (dyn Plugin + 'static)>],
        t: &Transport,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        self.process(t, &[], left, right);
        for p in rest.iter_mut().flatten() {
            p.process(t, &[], left, right);
        }
        true
    }
}

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static CALLS: Cell<u64> = const { Cell::new(0) };
    /// An engine worker thread (marked as it starts): everything it does is watched.
    static WORKER: Cell<bool> = const { Cell::new(false) };
}

/// Allocator calls made on worker threads, after they started.
static WORKER_CALLS: AtomicU64 = AtomicU64::new(0);

fn note() {
    // try_with: the thread-locals may be gone while a thread shuts down.
    let _ = WATCHING.try_with(|w| {
        if w.get() {
            let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        }
    });
    if WORKER.try_with(|w| w.get()).unwrap_or(false) {
        WORKER_CALLS.fetch_add(1, Ordering::Relaxed);
    }
}

fn mark_worker(_: usize) {
    WORKER.with(|w| w.set(true));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static A: Counting = Counting;

fn watched<R>(f: impl FnOnce() -> R) -> (R, u64) {
    CALLS.with(|c| c.set(0));
    WATCHING.with(|w| w.set(true));
    let r = f();
    WATCHING.with(|w| w.set(false));
    (r, CALLS.with(|c| c.get()))
}

#[test]
fn process_never_allocates_or_frees() {
    check(0);
}

/// The same with worker threads running the tracks: neither the audio thread nor a worker
/// touches the allocator (a worker never, once started: it only ever runs tracks). Then the
/// racks, their chains' instruments and pads running inside each track's render on whichever
/// thread has it. (One test: workers that end free their own things as their engine drops, so
/// the count starts again after each.)
#[test]
fn process_with_workers_never_allocates_or_frees() {
    ripple_engine::pool::set_thread_init(mark_worker);
    check(3);
    WORKER_CALLS.store(0, Ordering::Relaxed);
    racks_check(3);
    WORKER_CALLS.store(0, Ordering::Relaxed);
    ahead_check(3, 1);
    WORKER_CALLS.store(0, Ordering::Relaxed);
    ahead_check(3, 4);
    WORKER_CALLS.store(0, Ordering::Relaxed);
    ahead_check(3, 8);
}

/// Anticipative processing ([`ripple_engine::ahead`]): tracks rendered a block ahead on the
/// workers between callbacks, finished at the next callback, commands touching them (a fader,
/// an arm, a device), a seek and a loop waiting a block, a callback of another length: no
/// allocation on the audio thread or a worker. With `depth` over one (M23), the tracks go
/// several blocks ahead (the callbacks come with gaps for the workers to fill), and are paused
/// at each callback.
fn ahead_check(workers: usize, depth: usize) {
    let block = 256;
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks: 8,
        clips_per_track: 8,
        queue: 512,
        record_buffer: 8192,
        max_latency: 2048,
        returns: ripple_engine::RETURNS,
        voices: 16,
        workers,
    });
    engine.set_anticipative(true);
    if depth > 1 {
        // Rings sized for the block and the depth (M25).
        engine.size_ahead(depth, block);
    } else {
        engine.set_anticipative_depth(depth);
    }
    let sample = Arc::new(Sample::new(vec![0.25; 480_000], vec![0.25; 480_000]));
    // Two plug-ins that run as one on track 0 (M25), rendered ahead.
    for slot in 0..2 {
        ctl.send(Command::SetPlugin {
            track: 0,
            slot: ripple_engine::Slot::Insert(slot),
            plugin: Some(Box::new(RunPlug(0.9))),
        })
        .unwrap();
    }
    for track in 0..8 {
        if track % 2 == 0 {
            ctl.send(Command::AddClip {
                track,
                clip: Clip::whole(1, 0, sample.clone()),
            })
            .unwrap();
        } else {
            ctl.send(Command::SetInstrument {
                track,
                synth: Some(ripple_engine::synth::SynthSettings::default()),
            })
            .unwrap();
            let notes = (0..40)
                .map(|i| Note {
                    start: i * 6_000,
                    len: 5_000,
                    pitch: 48 + (i % 12) as u8,
                    velocity: 0.7,
                })
                .collect();
            ctl.send(Command::AddMidiClip {
                track,
                clip: MidiClip {
                    id: 1,
                    start: 0,
                    len: 480_000,
                    notes: Arc::new(Notes::new(notes)),
                },
            })
            .unwrap();
        }
        ctl.send(Command::SetTrackSend {
            track,
            send: 0,
            amount: 0.3,
        })
        .unwrap();
    }
    ctl.send(Command::SetLoop(Some((0, 200_000)))).unwrap();
    ctl.send(Command::Play).unwrap();
    let (mut left, mut right) = (vec![0.0f32; block], vec![0.0f32; block]);
    let mut total = 0;
    for round in 0..600 {
        let cmd = match round {
            300 => Some(Command::SetTrackGain {
                track: 2,
                gain: 0.5,
            }),
            320 => Some(Command::SetTrackArm {
                track: 3,
                arm: true,
            }),
            340 => Some(Command::Seek(10_000)),
            360 => Some(Command::SetLoop(Some((0, 100_000)))),
            380 => Some(Command::SetTrackEq {
                track: 4,
                eq: Default::default(),
            }),
            _ => None,
        };
        if let Some(c) = cmd {
            ctl.send(c).unwrap();
        }
        // The tracks renumbered while they are ahead (M25 referee): a track inserted at 2,
        // then moved back; the command waits for a callback with nothing ahead.
        if round % 60 == 30 {
            let to: Vec<u32> = if round % 120 == 30 {
                vec![0, 1, 3, 4, 5, 6, 7, 2]
            } else {
                vec![0, 1, 7, 2, 3, 4, 5, 6]
            };
            assert!(ctl.relane(&to).unwrap());
        }
        // Now and then a shorter callback than predicted; now and then a plug-in rendered
        // ahead misses a block, and the depth grows (M25).
        let n = if round % 97 == 50 { block / 2 } else { block };
        if round % 150 == 7 {
            ripple_engine::ahead::note_late();
        }
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        ctl.collect();
        if depth > 1 {
            std::thread::sleep(std::time::Duration::from_micros(300));
        }
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    let s = engine.ahead_stats();
    assert!(s.tracks > 500, "tracks went ahead: {s:?}");
    if depth > 1 {
        assert!(s.deepest > 1, "tracks went more than a block ahead: {s:?}");
    }
    assert!(s.missed > 0, "a callback of another length was met");
    assert_eq!(
        WORKER_CALLS.load(Ordering::Relaxed),
        0,
        "a worker touched the allocator"
    );
    drop(engine);
}

fn check(workers: usize) {
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 8,
        clips_per_track: 8,
        queue: 512,
        record_buffer: 8192,
        max_latency: 2048,
        returns: ripple_engine::RETURNS,
        voices: 16,
        workers,
    });
    let sample = Arc::new(Sample::new(vec![0.25; 48_000], vec![0.25; 48_000]));
    // Two input channels; tracks record and monitor them.
    let input = vec![0.1f32; 2 * 512];
    for track in 0..4 {
        ctl.send(Command::SetTrackInput {
            track,
            input: Some(TrackInput {
                channel: (track % 2) as u16,
                stereo: track == 0,
            }),
        })
        .unwrap();
        ctl.send(Command::SetTrackArm { track, arm: true }).unwrap();
    }
    ctl.send(Command::SetTrackInput {
        track: 5,
        input: Some(TrackInput {
            channel: 9,
            stereo: true,
        }),
    })
    .unwrap();
    ctl.send(Command::SetRecording(true)).unwrap();
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut ext = [vec![0.0f32; 512], vec![0.0f32; 512]];
    let mut total = 0;
    let mut live = ctl.live_input().unwrap();

    for round in 0..200u32 {
        let track = (round % 8) as usize;
        // Commands of every kind, including ones the engine must refuse.
        ctl.send(Command::AddClip {
            track,
            clip: Clip::whole(round, (round as u64) * 100, sample.clone()),
        })
        .unwrap();
        ctl.send(Command::MoveClip {
            track,
            id: round,
            start: 50,
        })
        .unwrap();
        ctl.send(Command::SetTrackGain {
            track,
            gain: 0.5 + (round % 3) as f32 * 0.25,
        })
        .unwrap();
        ctl.send(Command::SetTrackPan { track, pan: -0.5 }).unwrap();
        ctl.send(Command::SetTrackMute {
            track,
            mute: round % 5 == 0,
        })
        .unwrap();
        // A frozen group's track heard only through its sends.
        ctl.send(Command::SetTrackSendsOnly {
            track,
            on: round % 3 == 1,
        })
        .unwrap();
        ctl.send(Command::SetTrackSolo {
            track,
            solo: round % 7 == 0,
        })
        .unwrap();
        // Track Delay: later (a longer line now and then, the old one handed back), earlier
        // (delay compensation), on a return, and on no such track (its line handed back).
        ctl.send(Command::SetTrackDelay {
            track,
            frames: [480, -240, 0, 9_000, 30][(round % 5) as usize],
            line: None,
        })
        .unwrap();
        if round % 17 == 0 {
            ctl.send(Command::SetTrackDelay {
                track: RETURN_LANE,
                frames: if round % 34 == 0 { 100 } else { -100 },
                line: None,
            })
            .unwrap();
            ctl.send(Command::SetTrackDelay {
                track: 99,
                frames: 10,
                line: Some(Box::new(ripple_engine::trackdelay::Line::new(64))),
            })
            .unwrap();
        }
        // Tracks go off and come back (their rings swapped and handed back), one to no such
        // track (refused, its rings handed back), and a return.
        ctl.send(Command::SetTrackActive {
            track,
            active: round % 11 > 3,
            rings: None,
        })
        .unwrap();
        if round % 13 == 0 {
            ctl.send(Command::SetTrackActive {
                track: 99,
                active: false,
                rings: Some(Box::new(ripple_engine::rings::Rings::new(64))),
            })
            .unwrap();
            ctl.send(Command::SetTrackActive {
                track: RETURN_LANE + 1,
                active: round % 26 != 0,
                rings: None,
            })
            .unwrap();
        }
        ctl.send(Command::AddClip {
            track: 1000,
            clip: Clip::whole(0, 0, sample.clone()),
        })
        .unwrap();
        // A clip with envelopes and equal-power fades (a crossfade), refused too on a full
        // track: its shape goes back with it.
        let mut shaped = Clip::whole(10_000 + round, (round as u64) * 64, sample.clone());
        shaped.fade_in = 256;
        shaped.fade_out = 256;
        shaped.shape = ClipShape::make(
            true,
            round % 2 == 0,
            vec![(0, 0.0), (4000, 1.0)],
            vec![(0, -1.0), (8000, 1.0)],
        );
        ctl.send(Command::AddClip {
            track,
            clip: shaped,
        })
        .unwrap();
        if round % 4 == 0 {
            ctl.send(Command::RemoveClip {
                track,
                id: 10_000 + round,
            })
            .unwrap();
        }
        // Warped clips: warped as they play (Tones, Re-Pitch with a shape, Complex, Complex
        // Pro transposed, Beats with an envelope and transposed, Texture), and a render that moves with
        // its beat; some refused on a full track, their warps going back.
        {
            use ripple_engine::stretch::{ClipWarp, Mode, Sound};
            let pick = round as usize % 3;
            let mode = [Mode::Tones, Mode::Repitch, Mode::Beats][pick];
            let spectral = [Mode::Complex, Mode::ComplexPro, Mode::Beats, Mode::Texture]
                [(round as usize / 3) % 4];
            let b0 = (round % 4) as f64;
            let pts = [(0.0, 0.0), (8.0, 40_000.0)];
            let warp = if mode == Mode::Beats && round % 2 == 0 {
                ClipWarp::rendered()
            } else if mode == Mode::Beats {
                let marks = [3_000.0, 9_000.0, 15_500.0, 30_000.0];
                // From beat 0, so they sound before the next seek back.
                ClipWarp::live(spectral, 0.0, &pts, 0.0, 6.0)
                    .with_marks(&marks)
                    .with_sound(Sound::transposed(0.6, (round % 7) as f32 - 3.0, 0.8))
            } else {
                ClipWarp::live(mode, b0, &pts, b0, b0 + 6.0)
            };
            let mut clip = Clip::whole(20_000 + round, (round as u64) * 32, sample.clone());
            if mode == Mode::Repitch {
                clip.fade_in = 128;
                clip.shape = ClipShape::make(true, false, vec![(0, 0.5), (9000, 1.0)], vec![]);
            }
            ctl.send(Command::AddWarpedClip {
                track: (track + 1) % 8,
                clip,
                warp: Box::new(warp),
            })
            .unwrap();
            if round % 3 == 1 {
                ctl.send(Command::RemoveClip {
                    track: (track + 1) % 8,
                    id: 20_000 + round - 1,
                })
                .unwrap();
            }
            // A new render of a rendered one swaps in on the next bar (the old goes back once
            // the crossfade is over, in a later block).
            if round % 3 == 2 && round >= 3 {
                ctl.send(Command::AddWarpedClip {
                    track: (track + 1) % 8,
                    clip: Clip::whole(20_000 + round, 0, sample.clone()),
                    warp: Box::new(ClipWarp::rendered().swapping()),
                })
                .unwrap();
            }
        }
        // Stems tapped after the faders (an export's), and taken off again.
        if round % 10 == 3 {
            let lanes = [0, 1, 2, 3, 4, 5, 6, 7, RETURN_LANE];
            ctl.send(Command::SetTaps(Some(Box::new(Taps::new(&lanes, 512)))))
                .unwrap();
        }
        if round % 10 == 8 {
            ctl.send(Command::SetTaps(None)).unwrap();
        }
        if round % 3 == 0 {
            ctl.send(Command::RemoveClip { track, id: round }).unwrap();
        }
        if round % 50 == 49 {
            ctl.send(Command::RemoveAllClips).unwrap();
        }
        if round == 1 {
            ctl.send(Command::Play).unwrap();
        }
        if round % 40 == 0 {
            ctl.send(Command::Seek(0)).unwrap();
        }
        // Phase nudges (MIDI clock in, Link): small ones a step a block, large ones at once.
        if round % 6 == 3 {
            let n = [30, -20, 5000, -3000][(round / 6) as usize % 4];
            ctl.send(Command::NudgePhase(n)).unwrap();
        }
        ctl.send(Command::SetTrackMonitor {
            track,
            monitor: [Monitor::Auto, Monitor::In, Monitor::Off][round as usize % 3],
        })
        .unwrap();
        if round % 25 == 0 {
            ctl.send(Command::SetLoop(if round % 50 == 0 {
                Some((0, 700))
            } else {
                None
            }))
            .unwrap();
            ctl.send(Command::SetTempo {
                bpm: 90.0 + round as f32,
                beats: 3 + round % 5,
                // Quarter-note and eighth-note meters (7/8 and the like) in turn.
                unit: 4 << (round % 2),
                offset: 10,
            })
            .unwrap();
            // A tempo map with a step, a ramp and changes of time signature (7/8 and 5/16
            // among them: the metronome clicks eighths and sixteenths), on and off.
            let map = (round % 50 != 25).then(|| {
                Arc::new(TempoMap::with_units(
                    10,
                    &[(0.0, 140.0, false), (2.0, 90.0, true), (6.0, 170.0, false)],
                    &[(1, 3, 4), (2, 7, 8), (3, 5, 16)],
                ))
            });
            ctl.send(Command::SetTempoMap(map)).unwrap();
            ctl.send(Command::SetMetronome(round % 75 != 0)).unwrap();
            ctl.send(Command::SetCountIn(if round % 100 == 0 { 900 } else { 0 }))
                .unwrap();
            // Sends, returns and effects, switched on and off and moved.
            let t = (round % 4) as usize;
            let on = round % 7 != 0;
            ctl.send(Command::SetTrackSend {
                track: t,
                send: (round % 2) as usize,
                amount: if on { 0.5 } else { 0.0 },
            })
            .unwrap();
            ctl.send(Command::SetTrackSend {
                track: t,
                send: 9,
                amount: 1.0,
            })
            .unwrap(); // refused
            ctl.send(Command::SetTrackEq {
                track: t,
                eq: EqSettings {
                    on,
                    cut: 40.0,
                    mid_db: round as f32 % 12.0 - 6.0,
                    ..Default::default()
                },
            })
            .unwrap();
            ctl.send(Command::SetTrackComp {
                track: t,
                comp: CompSettings {
                    on,
                    threshold_db: -30.0,
                    ..Default::default()
                },
            })
            .unwrap();
            ctl.send(Command::SetTrackSaturator {
                track: t,
                saturator: SaturatorSettings {
                    on,
                    curve: Curve::from_index(round % 5),
                    drive_db: 12.0,
                    tone_db: -3.0,
                    mix: 0.7,
                    // 1x, 2x and 4x (a change of factor resets its filters and the latency).
                    oversample: [1, 2, 4][(round % 3) as usize],
                    ..Default::default()
                },
            })
            .unwrap();
            ctl.send(Command::SetTrackGate {
                track: t,
                gate: GateSettings {
                    on,
                    threshold_db: -20.0,
                    ..Default::default()
                },
            })
            .unwrap();
            ctl.send(Command::SetTrackUtility {
                track: t,
                utility: UtilitySettings {
                    on,
                    width: 1.5,
                    bass_mono_hz: if round % 3 == 0 { 0.0 } else { 120.0 },
                    invert_left: round % 5 == 0,
                    dc: round % 2 == 1,
                    ..Default::default()
                },
            })
            .unwrap();
            // The modulation, space and band devices: every setting moves; the Reverb's and
            // Delay's buffers arrive (made by the controller) the first time each is on, and
            // fresh ones now and then replace them (the old go back to be freed).
            {
                use ripple_engine::effects::*;
                let x = (round % 10) as f32 / 10.0;
                let effects = [
                    Effect::AutoFilter(AutoFilterSettings {
                        on,
                        kind: FilterKind::from_index(round % 4),
                        cutoff: 200.0 + 4000.0 * x,
                        resonance: x,
                        drive_db: 6.0 * x,
                        lfo_amount: x,
                        lfo_shape: Shape::from_index(round % 6),
                        lfo_sync: round % 2 == 0,
                        env_amount: x - 0.5,
                        lfo_stereo: 90.0,
                        ..Default::default()
                    }),
                    Effect::Chorus(ChorusSettings {
                        on,
                        ensemble: round % 2 == 0,
                        feedback: x - 0.5,
                        ..Default::default()
                    }),
                    Effect::Phaser(PhaserSettings {
                        on,
                        poles: 2 + 2 * (round % 6),
                        sync: round % 3 == 0,
                        ..Default::default()
                    }),
                    Effect::Reverb(ReverbFxSettings {
                        on,
                        size: x,
                        ..Default::default()
                    }),
                    Effect::Delay(DelayFxSettings {
                        on,
                        sync: round % 2 == 0,
                        ping_pong: round % 3 == 0,
                        ..Default::default()
                    }),
                    Effect::Multiband(MultibandSettings {
                        on,
                        low_freq: 100.0 + 300.0 * x,
                        amount: x,
                        ..Default::default()
                    }),
                    Effect::Glue(ripple_engine::inserts::GlueSettings {
                        on,
                        threshold_db: -30.0 * x,
                        release_ms: if round % 2 == 0 { 0.0 } else { 300.0 },
                        soft_clip: round % 3 == 0,
                        mix: 1.0 - 0.5 * x,
                        ..Default::default()
                    }),
                    // The Limiter switching on and off changes the latency (compensated again).
                    Effect::Limiter(LimiterSettings {
                        on: on && round % 4 != 1,
                        gain_db: 6.0 * x,
                        ..Default::default()
                    }),
                    Effect::Eq8({
                        use ripple_engine::inserts::*;
                        let mut s = Eq8Settings {
                            on,
                            output_db: -2.0,
                            ..Default::default()
                        };
                        for (i, b) in s.bands.iter_mut().enumerate() {
                            *b = Eq8Band {
                                on: !(round as usize + i).is_multiple_of(3),
                                kind: BandKind::from_index(i as u32 + round),
                                freq: 40.0 * (2.0f32).powi(i as i32) * (1.0 + x),
                                gain_db: 12.0 * (x - 0.5),
                                q: 0.3 + 4.0 * x,
                            };
                        }
                        s
                    }),
                    Effect::Redux(ripple_engine::inserts::ReduxSettings {
                        on,
                        bits: 2.0 + 14.0 * x,
                        rate: 1000.0 + 40_000.0 * x,
                        mix: x,
                    }),
                ];
                for effect in effects {
                    ctl.send(Command::SetTrackEffect { track: t, effect })
                        .unwrap();
                }
                if round % 33 == 0 {
                    ctl.send(Command::SetTrackEffectMemory {
                        track: t,
                        memory: if round % 2 == 0 {
                            Memory::reverb()
                        } else {
                            Memory::delay()
                        },
                    })
                    .unwrap();
                }
            }
            // Groups and sidechains come and go; some are loops, refused.
            ctl.send(Command::SetTrackOutput {
                track: t,
                output: if round % 3 == 0 { None } else { Some(5) },
            })
            .unwrap();
            ctl.send(Command::SetTrackOutput {
                track: 5,
                output: if round % 11 == 0 { Some(t) } else { None },
            })
            .unwrap();
            ctl.send(Command::SetSidechain {
                track: 4,
                device: [Device::Comp, Device::Gate][(round % 2) as usize],
                source: if round % 5 == 0 { None } else { Some(t) },
                pre: round % 3 == 0,
            })
            .unwrap();
            // The sidechains past the fixed chain's (a free chain's Vocoders hear them as
            // carriers): one source each, coming and going.
            ctl.send(Command::SetSidechainSource {
                track: 4,
                key: 2 + (round % 2) as usize,
                index: 0,
                source: if round % 5 == 1 { None } else { Some(t) },
                tap: if round % 2 == 0 {
                    Tap::PostFx
                } else {
                    Tap::PostMixer
                },
            })
            .unwrap();
            let order = [
                Device::Redux,
                Device::Eq8,
                Device::Limiter,
                Device::Glue,
                Device::Multiband,
                Device::Delay,
                Device::Reverb,
                Device::Phaser,
                Device::Chorus,
                Device::AutoFilter,
                Device::Utility,
                Device::Comp,
                Device::Saturator,
                Device::Gate,
                Device::Eq,
                Device::Plugins,
            ];
            let k = (round as usize) % order.len();
            ctl.send(Command::SetTrackChain {
                track: t,
                chain: Chain::new(&order[k..]).unwrap(),
            })
            .unwrap();
            ctl.send(Command::SetReturnGain {
                ret: (round % 2) as usize,
                gain: 0.8,
            })
            .unwrap();
            ctl.send(Command::SetReturnPan { ret: 1, pan: -0.3 })
                .unwrap();
            ctl.send(Command::SetReturnMute {
                ret: 0,
                mute: round % 90 == 0,
            })
            .unwrap();
            ctl.send(Command::SetTrackEffect {
                track: RETURN_LANE,
                effect: Effect::Reverb(ReverbFxSettings {
                    size: (round % 10) as f32 / 10.0,
                    ..ReverbFxSettings::send()
                }),
            })
            .unwrap();
            ctl.send(Command::SetTrackEffect {
                track: RETURN_LANE + 1,
                effect: Effect::Delay(DelayFxSettings {
                    beats: 0.25 + (round % 4) as f32 * 0.25,
                    ..DelayFxSettings::send()
                }),
            })
            .unwrap();
        }
        // MIDI: tracks 6 and 7 are instruments; clips come and go, live notes play.
        if round % 10 == 0 {
            let notes: Vec<Note> = (0..40)
                .map(|i| Note {
                    start: i * 300,
                    len: 900,
                    pitch: 40 + (i % 30) as u8,
                    velocity: 0.8,
                })
                .collect();
            // Controller lanes: pitch bend, the mod wheel and the sustain pedal, stepping along;
            // and notes' own bend, slide and pressure (MPE) on the pitches playing.
            let controls: Vec<Control> = (0..84)
                .map(|i| Control {
                    at: i * 140,
                    kind: [
                        EventKind::Bend,
                        EventKind::Cc,
                        EventKind::Cc,
                        EventKind::Pressure,
                        EventKind::NoteBend,
                        EventKind::NoteSlide,
                        EventKind::NotePressure,
                    ][i as usize % 7],
                    number: [0, 1, 64, 0, 40 + (i % 30) as u8, 41, 42][i as usize % 7],
                    value: (i % 3) as f32 * 0.5 - 0.25,
                })
                .collect();
            for track in [6, 7] {
                ctl.send(Command::SetInstrument {
                    track,
                    synth: Some(SynthSettings {
                        cutoff: 500.0 + round as f32 * 10.0,
                        ..Default::default()
                    }),
                })
                .unwrap();
                ctl.send(Command::SetTrackArm { track, arm: true }).unwrap();
                ctl.send(Command::RemoveMidiClip { track, id: 1 }).unwrap();
                ctl.send(Command::AddMidiClip {
                    track,
                    clip: MidiClip {
                        id: 1,
                        start: (round as u64 % 3) * 200,
                        len: 12_000,
                        // Track 7's notes have chances and velocity ranges.
                        notes: Arc::new(if track == 7 {
                            let odds = (0..notes.len())
                                .map(|i| ripple_engine::odds::Odds {
                                    chance: (i % 4) as f32 * 0.3,
                                    range: (i % 3) as f32 * 0.2 - 0.2,
                                })
                                .collect();
                            Notes::with_odds(notes.clone(), odds, controls.clone())
                        } else {
                            Notes::with_controls(notes.clone(), controls.clone())
                        }),
                    },
                })
                .unwrap();
            }
            ctl.send(Command::MoveMidiClip {
                track: 6,
                id: 1,
                start: 50,
            })
            .unwrap();
        }
        // The Sampler and the Drum Rack: track 6 cycles synth, sampler, drums; samples and
        // settings come and go (the old samples go back to be freed), pads choke, auditions.
        if round % 10 == 5 {
            let kind = ripple_engine::sampler::Kind::from_index((round / 10) % 6);
            ctl.send(Command::SetInstrumentKind { track: 6, kind })
                .unwrap();
            // Drift and FM settings come and go (their boxes go back to be freed).
            let x = (round % 10) as f32 / 10.0;
            ctl.send(Command::SetDrift {
                track: 6,
                settings: Box::new(ripple_engine::drift::DriftSettings {
                    osc1: round % 6,
                    mode: (round / 10) % 3,
                    ladder: round % 20 == 5,
                    glide_ms: 50.0 * x,
                    lfo_amount: x,
                    noise: x,
                    ..Default::default()
                }),
            })
            .unwrap();
            ctl.send(Command::SetFm {
                track: 6,
                settings: Box::new(ripple_engine::fm::FmSettings {
                    algorithm: (round / 10) as usize % 11,
                    feedback: x,
                    filter: round % 4,
                    ..Default::default()
                }),
            })
            .unwrap();
            ctl.send(Command::SetSamplerSample {
                track: 6,
                sample: Some(sample.clone()),
            })
            .unwrap();
            ctl.send(Command::SetSampler {
                track: 6,
                settings: SamplerSettings {
                    loop_on: round % 20 == 5,
                    loop_start: 0.25,
                    filter: FilterKind::from_index(round % 3),
                    transpose: (round % 7) as f32,
                    ..Default::default()
                },
            })
            .unwrap();
            for pad in 0..16 {
                ctl.send(Command::SetDrumPadSample {
                    track: 6,
                    pad,
                    sample: (!(pad + round as usize).is_multiple_of(3)).then(|| sample.clone()),
                })
                .unwrap();
                ctl.send(Command::SetDrumPad {
                    track: 6,
                    pad,
                    settings: PadSettings {
                        choke: (pad % 4 == 0) as u8,
                        one_shot: pad % 5 != 0,
                        tune: pad as f32 - 8.0,
                        ..Default::default()
                    },
                })
                .unwrap();
            }
            // Sampler zones: a few keyed and layered, with slices of the sample, a looped
            // crossfade; samples come and go, and a zone that doesn't exist is refused.
            for zone in 0..6 {
                ctl.send(Command::SetSamplerZone {
                    track: 6,
                    zone,
                    settings: ZoneSettings {
                        lo: 40 + zone as u8 * 6,
                        hi: 52 + zone as u8 * 6,
                        vlo: if zone % 2 == 0 { 1 } else { 64 },
                        root: 48 + zone as u8 * 6,
                        start: zone as f32 / 6.0,
                        end: (zone + 1) as f32 / 6.0,
                        ..Default::default()
                    },
                })
                .unwrap();
                ctl.send(Command::SetSamplerZoneSample {
                    track: 6,
                    zone,
                    sample: (!(zone + round as usize).is_multiple_of(4)).then(|| sample.clone()),
                })
                .unwrap();
            }
            ctl.send(Command::SetSamplerZoneSample {
                track: 6,
                zone: 999,
                sample: Some(sample.clone()),
            })
            .unwrap();
            ctl.send(Command::SetSampler {
                track: 6,
                settings: SamplerSettings {
                    loop_on: true,
                    loop_start: 0.3,
                    loop_end: 0.8,
                    loop_xfade: 0.4,
                    ..Default::default()
                },
            })
            .unwrap();
            // The Wavetable synth: settings with every matrix slot busy, unison, both filter
            // kinds and parallel routing; tables come and go (the old ones go back).
            let mut wt = WavetableSettings::default();
            wt.osc[1].on = true;
            wt.osc[0].unison = 1 + round % 8;
            wt.osc[1].unison = 8 - round % 8;
            wt.osc[0].spread = (round % 3) as f32 * 0.5;
            wt.sub = 0.5;
            wt.noise = 0.1;
            wt.parallel = round % 20 == 5;
            wt.filter[0].kind = WtFilter::from_index(round % 6);
            wt.filter[1].kind = WtFilter::from_index((round + 3) % 6);
            for (i, m) in wt.mods.iter_mut().enumerate() {
                *m = ModSlot {
                    source: ModSource::from_index(1 + i as u32),
                    dest: ModDest::from_index(1 + (i as u32 + round) % 13),
                    amount: 0.3,
                };
            }
            wt.lfo[1].shape = LfoShape::Random;
            wt.lfo[1].rate = 30.0;
            ctl.send(Command::SetWavetable {
                track: 6,
                settings: Box::new(wt),
            })
            .unwrap();
            ctl.send(Command::SetWavetableTable {
                track: 6,
                osc: (round / 10 % 2) as usize,
                table: if round % 20 == 5 {
                    Some(Arc::new(Wavetable::from_samples(&sample.left[..4096])))
                } else {
                    Wavetable::shared((round / 10) as usize % 6)
                },
            })
            .unwrap();
            ctl.send(Command::SetWavetableTable {
                track: 6,
                osc: 7, // no such oscillator: refused, and handed back
                table: Wavetable::shared(1),
            })
            .unwrap();
            for p in [48u8, 55, 60, 64, 67, 72] {
                ctl.send(Command::Control {
                    track: 6,
                    kind: EventKind::Pressure,
                    number: 0,
                    value: 0.5,
                })
                .unwrap();
                ctl.send(Command::Audition {
                    track: 6,
                    pitch: p + (round % 5) as u8,
                    velocity: 0.8,
                })
                .unwrap();
            }
            ctl.send(Command::SetDrumPadSample {
                track: 6,
                pad: 99, // no such pad: refused, and handed back
                sample: Some(sample.clone()),
            })
            .unwrap();
        }
        ctl.send(Command::Audition {
            track: 6,
            pitch: 36 + (round % 20) as u8,
            velocity: if round % 4 == 3 { 0.0 } else { 0.9 },
        })
        .unwrap();
        let _ = ctl.status().take_track_pads(6);
        ctl.send(Command::NoteOn {
            track: 7,
            pitch: (round % 100) as u8,
            velocity: 0.7,
        })
        .unwrap();
        if round % 3 == 0 {
            ctl.send(Command::NoteOff {
                track: 7,
                pitch: ((round + 97) % 100) as u8,
            })
            .unwrap();
        }
        // MPE: two fingers on one pitch (channels 4 and 5), bent and ended apart.
        let p = 40 + (round % 30) as u8;
        for (ch, e) in [
            (5, ripple_engine::NoteEvent::note(0, true, p, 0.6)),
            (6, ripple_engine::NoteEvent::note(0, true, p, 0.6)),
            (
                5,
                ripple_engine::NoteEvent::control(0, EventKind::NoteBend, p, 2.0),
            ),
            (
                6,
                ripple_engine::NoteEvent::control(0, EventKind::NotePressure, p, 0.5),
            ),
            (6, ripple_engine::NoteEvent::note(0, false, p, 0.0)),
        ] {
            let event = e.on_channel(ch);
            ctl.send(Command::Played { track: 7, event }).unwrap();
            ctl.send(Command::Played { track: 6, event }).unwrap();
        }
        if round % 2 == 0 {
            let event = ripple_engine::NoteEvent::note(0, false, p, 0.0).on_channel(5);
            ctl.send(Command::Played { track: 7, event }).unwrap();
        }
        // MIDI effects on the synth / sampler track, the player track and the automated track:
        // every kind, in changing orders, switched on and off (what they leave sounding ends),
        // with the arpeggiator holding and played live and by the clips.
        if round % 4 == 1 {
            use ripple_engine::midifx::*;
            let kinds = Kind::ALL;
            let k = round as usize % KINDS;
            let mut s = MidiFxSettings::default().with_order(&[&kinds[k..], &kinds[..k]].concat());
            s.arp = ArpSettings {
                on: round % 8 != 1,
                style: [
                    Style::Up,
                    Style::Down,
                    Style::UpDown,
                    Style::Random,
                    Style::Played,
                ][k % 5],
                rate: [0.125, 0.25, 1.0 / 3.0, 0.5][k % 4],
                gate: 0.6,
                octaves: 1 + (k % 4) as u8,
                hold: round % 12 == 5,
            };
            s.chord = ChordSettings {
                on: true,
                shifts: [4, 7, 12, -12, 0, 19],
            };
            s.scale = ScaleSettings {
                on: round % 3 == 0,
                root: (round % 12) as u8,
                mask: 0b1010_1011_0101,
            };
            s.length = LengthSettings {
                on: round % 5 < 3,
                beats: 0.5,
            };
            s.random = RandomSettings {
                on: true,
                chance: 0.5,
                choices: 3,
                interval: 7,
                direction: 2,
            };
            s.velocity = VelocitySettings {
                on: true,
                drive: 0.3,
                low: 0.2,
                high: 0.9,
                random: 0.3,
            };
            for track in [1, 6, 7, 99] {
                ctl.send(Command::SetMidiFx { track, settings: s }).unwrap();
            }
        }
        // Live controllers on the synth / sampler track and the player track, and refused ones.
        for (track, kind, number) in [
            (6, EventKind::Bend, 0),
            (6, EventKind::Cc, 1),
            (6, EventKind::Cc, 64),
            (7, EventKind::Cc, 64),
            (7, EventKind::Bend, 0),
            (99, EventKind::Cc, 7),
            (6, EventKind::Note, 0),
        ] {
            ctl.send(Command::Control {
                track,
                kind,
                number,
                value: (round % 5) as f32 * 0.4 - 0.8,
            })
            .unwrap();
        }
        // Plug-ins: track 7 plays through one, tracks 0 and 7 have effects; they come and go
        // (what the engine lets go of is freed by collect()).
        if round % 25 == 0 {
            ctl.send(Command::SetPlugin {
                track: 7,
                slot: Slot::Instrument,
                plugin: (round % 50 == 0).then(|| Box::new(Plug(0, 64)) as Box<dyn Plugin>),
            })
            .unwrap();
            for (track, slot) in [(0, 0), (7, 3)] {
                ctl.send(Command::SetPlugin {
                    track,
                    slot: Slot::Insert(slot),
                    plugin: Some(Box::new(Plug(0, 300 * (round % 4)))),
                })
                .unwrap();
            }
            ctl.send(Command::SetPlugin {
                track: 0,
                slot: Slot::Insert(9), // no such slot: refused, and handed back
                plugin: Some(Box::new(Plug(0, 0))),
            })
            .unwrap();
        }
        // Return tracks: chains of every device, plug-ins with delays, sends of every kind
        // (pre and post, automated, from returns to later returns and refused backwards),
        // solos and mutes, the reverb and delay, and latency changes.
        if round % 15 == 3 {
            let devs = [
                Device::Reverb,
                Device::Plugins,
                Device::Eq,
                Device::Delay,
                Device::Comp,
                Device::Gate,
                Device::Saturator,
                Device::Utility,
            ];
            for r in 0..RETURNS {
                let k = (round as usize + r) % devs.len();
                ctl.send(Command::SetTrackChain {
                    track: RETURN_LANE + r,
                    chain: Chain::new(&devs[k..]).unwrap(),
                })
                .unwrap();
                ctl.send(Command::SetTrackEffect {
                    track: RETURN_LANE + r,
                    effect: Effect::Reverb(ReverbFxSettings {
                        size: (round % 7) as f32 / 7.0,
                        mix: (round % 3) as f32 / 2.0,
                        ..ReverbFxSettings::send()
                    }),
                })
                .unwrap();
                ctl.send(Command::SetTrackEffect {
                    track: RETURN_LANE + r,
                    effect: Effect::Delay(DelayFxSettings {
                        beats: 0.25,
                        on: round % 5 != 0,
                        ..DelayFxSettings::send()
                    }),
                })
                .unwrap();
                for t in 0..4 {
                    ctl.send(Command::SetTrackSend {
                        track: t,
                        send: r,
                        amount: if (round as usize + t).is_multiple_of(3) {
                            0.0
                        } else {
                            0.3
                        },
                    })
                    .unwrap();
                    ctl.send(Command::SetSendPre {
                        track: t,
                        send: r,
                        pre: (round as usize + t + r).is_multiple_of(2),
                    })
                    .unwrap();
                }
            }
            // Return C feeds F (before its fader) and G; F feeding C is refused.
            for (from, to, pre) in [(2, 5, true), (2, 6, false), (5, 2, false)] {
                ctl.send(Command::SetTrackSend {
                    track: RETURN_LANE + from,
                    send: to,
                    amount: if round % 30 == 3 { 0.5 } else { 0.0 },
                })
                .unwrap();
                ctl.send(Command::SetSendPre {
                    track: RETURN_LANE + from,
                    send: to,
                    pre,
                })
                .unwrap();
            }
            ctl.send(Command::SetPlugin {
                track: RETURN_LANE + 2,
                slot: Slot::Insert(1),
                plugin: Some(Box::new(Plug(0, 100 * (round % 3)))),
            })
            .unwrap();
            ctl.send(Command::SetTrackSolo {
                track: RETURN_LANE + 1,
                solo: round % 45 == 3,
            })
            .unwrap();
            ctl.send(Command::SetTrackMute {
                track: RETURN_LANE + 4,
                mute: round % 60 == 3,
            })
            .unwrap();
            ctl.send(Command::SetTrackGain {
                track: RETURN_LANE + 6,
                gain: 0.7,
            })
            .unwrap();
            for (track, param) in [(2, Param::Send(6)), (RETURN_LANE + 1, Param::Send(7))] {
                ctl.send(Command::SetAutomation {
                    track,
                    param,
                    envelope: (round % 30 == 3)
                        .then(|| Arc::new(Envelope::new(vec![(0, 0.0), (5000, 1.0)]))),
                })
                .unwrap();
            }
            ctl.send(Command::LatencyChanged).unwrap();
        }
        // Session clips: audio on track 1, notes on track 7 (legato), launched, stopped and left.
        if round % 20 == 5 {
            let mut audio = Clip::whole(round, 0, sample.clone());
            audio.len = 3000;
            let clip = SessionClip {
                audio: Some(audio),
                midi: None,
                len: 4800,
                origin: None,
            };
            ctl.send(Command::Launch {
                track: 1,
                clip: Some(Box::new(clip)),
                at: 0,
            })
            .unwrap();
            let notes = (0..8)
                .map(|i| Note {
                    start: i * 500,
                    len: 900,
                    pitch: 60 + i as u8,
                    velocity: 0.8,
                })
                .collect();
            let clip = SessionClip {
                audio: None,
                midi: Some(MidiClip {
                    id: round,
                    start: 0,
                    len: 4000,
                    notes: Arc::new(Notes::with_controls(
                        notes,
                        vec![
                            Control {
                                at: 100,
                                kind: EventKind::Bend,
                                number: 0,
                                value: 0.5,
                            },
                            Control {
                                at: 1200,
                                kind: EventKind::Cc,
                                number: 64,
                                value: 1.0,
                            },
                        ],
                    )),
                }),
                len: 2400,
                // Legato: counted from a frame before it starts.
                origin: Some((round as u64 * 512).saturating_sub(3000)),
            };
            ctl.send(Command::Launch {
                track: 7,
                clip: Some(Box::new(clip)),
                at: round as u64 * 512 + 700,
            })
            .unwrap();
        }
        // A seek with the launches still waiting (they move with it), and one late launch
        // (its frame long past: it catches up on its notes).
        if round % 20 == 6 {
            ctl.send(Command::Seek(round as u64 * 300)).unwrap();
            let notes = (0..4)
                .map(|i| Note {
                    start: i * 100,
                    len: 2000,
                    pitch: 50 + i as u8,
                    velocity: 0.8,
                })
                .collect();
            ctl.send(Command::Launch {
                track: 6,
                clip: Some(Box::new(SessionClip {
                    audio: None,
                    midi: Some(MidiClip {
                        id: round,
                        start: 0,
                        len: 2400,
                        notes: Arc::new(Notes::with_odds(
                            notes,
                            vec![
                                ripple_engine::odds::Odds {
                                    chance: 0.5,
                                    range: 0.25
                                };
                                3
                            ],
                            Vec::new(),
                        )),
                    }),
                    len: 2400,
                    origin: None,
                })),
                at: 1,
            })
            .unwrap();
        }
        if round % 20 == 13 {
            ctl.send(Command::Launch {
                track: 1,
                clip: None,
                at: 0,
            })
            .unwrap();
        }
        // More notes than voices on track 6 (the Sampler steals, with a fade; the Drum Rack
        // cuts each pad's last hit).
        if round % 7 == 2 {
            for i in 0..24u8 {
                ctl.send(Command::Audition {
                    track: 6,
                    pitch: 36 + i % 16 + (round % 2) as u8 * 20,
                    velocity: 0.9,
                })
                .unwrap();
            }
        }
        // The session clock: a slot table with follow actions (linked, unlinked, random,
        // jumps, legato), Repeat, an edited slot that plays, the status read back, and tempo
        // changes that keep the beat, now and on a frame.
        if round % 20 == 8 {
            ctl.send(Command::SeedSession(round as u64 + 1)).unwrap();
            for scene in 0..4usize {
                let mut audio = Clip::whole(round, 0, sample.clone());
                audio.len = 1500 + scene as u64 * 300;
                let notes = (0..4)
                    .map(|i| Note {
                        start: i * 400,
                        len: 700,
                        pitch: 60 + i as u8,
                        velocity: 0.7,
                    })
                    .collect();
                let clip = SessionClip {
                    audio: (scene % 2 == 0).then_some(audio),
                    midi: (scene % 2 == 1).then(|| MidiClip {
                        id: round,
                        start: 0,
                        len: 2000,
                        notes: Arc::new(Notes::new(notes)),
                    }),
                    len: 2400,
                    origin: None,
                };
                let actions = [
                    FollowAction::Next,
                    FollowAction::Any,
                    FollowAction::Other,
                    FollowAction::Jump,
                ];
                ctl.send(Command::SetSlot {
                    track: 2,
                    scene,
                    slot: Some(Box::new(SlotEntry {
                        env: None,
                        clip,
                        info: SlotInfo {
                            follow: Follow {
                                on: true,
                                linked: scene != 2,
                                times: 1,
                                time: 1.5,
                                actions: [actions[scene], FollowAction::Previous],
                                chances: [3.0, 1.0],
                                jumps: [Some(0), None],
                            },
                            legato: scene == 3,
                            beats: if scene == 1 {
                                0.0
                            } else {
                                0.75 + scene as f64 * 0.25
                            },
                        },
                    })),
                })
                .unwrap();
            }
            ctl.send(Command::LaunchSlot {
                track: 2,
                scene: 0,
                at: round as u64 * 512 + 100,
                origin: None,
            })
            .unwrap();
            ctl.send(Command::LaunchSlot {
                track: 2,
                scene: 99,
                at: 0,
                origin: None,
            })
            .unwrap();
            ctl.send(Command::Repeat {
                track: 2,
                repeat: (round % 40 == 8).then_some((1, Quant::Beats(0.25))),
            })
            .unwrap();
            ctl.send(Command::Retime {
                bpm: 100.0 + (round % 3) as f32 * 20.0,
                beats: 4,
                unit: 4,
                offset: 0,
                map: (round % 40 == 28).then(|| {
                    Arc::new(TempoMap::new(
                        0,
                        &[(0.0, 130.0, true), (8.0, 80.0, false)],
                        &[],
                    ))
                }),
                keep: true,
                at: (round % 40 == 8).then_some(round as u64 * 512 + 3000),
            })
            .unwrap();
        }
        if round % 20 == 11 {
            // The playing slot edited (it takes over at its next loop) and one emptied.
            let mut audio = Clip::whole(round, 0, sample.clone());
            audio.len = 1000;
            // With clip envelopes (volume, pan, the fader, a send and device parameters), linked
            // and unlinked: read each block while they play.
            use ripple_engine::params::DeviceParam;
            use ripple_engine::session::SlotEnv;
            for scene in [0usize, 1] {
                let env = |pts: &[(u64, f32)]| Envelope::new(pts.to_vec());
                let slot_env = SlotEnv::new(
                    if scene == 0 { 0 } else { 3000 },
                    Some(env(&[(0, 0.2), (1200, 1.0)])),
                    Some(env(&[(0, -1.0), (2000, 1.0)])),
                    vec![
                        (Param::Gain, env(&[(0, 0.5), (2400, 1.2)])),
                        (Param::Send(0), env(&[(0, 0.0), (900, 0.8)])),
                        (
                            Param::Device(DeviceParam::EqLow),
                            env(&[(0, -6.0), (1800, 6.0)]),
                        ),
                        (
                            Param::Device(DeviceParam::SatDrive),
                            env(&[(0, 0.0), (1800, 12.0)]),
                        ),
                        // A free-chain device's parameter (track 2's utility, slot 0).
                        (
                            Param::Unit { slot: 0, index: 1 },
                            env(&[(0, -12.0), (1500, 0.0)]),
                        ),
                    ],
                );
                ctl.send(Command::SetSlot {
                    track: 2,
                    scene,
                    slot: Some(Box::new(SlotEntry {
                        env: Some(Arc::new(slot_env)),
                        clip: SessionClip {
                            audio: Some(audio.clone()),
                            midi: None,
                            len: 2400,
                            origin: None,
                        },
                        info: SlotInfo::default(),
                    })),
                })
                .unwrap();
            }
            ctl.send(Command::SetSlot {
                track: 2,
                scene: 2,
                slot: None,
            })
            .unwrap();
            let _ = ctl.status().session(2);
            // M22: an envelope clip on return A (Live 13's): its fader and a send, launched
            // and stopped; an audio slot there is refused (handed back).
            let ret = ripple_engine::RETURN_LANE;
            let env = |pts: &[(u64, f32)]| Envelope::new(pts.to_vec());
            ctl.send(Command::SetSlot {
                track: ret,
                scene: 0,
                slot: Some(Box::new(SlotEntry {
                    env: Some(Arc::new(ripple_engine::session::SlotEnv::new(
                        0,
                        None,
                        None,
                        vec![
                            (Param::Gain, env(&[(0, 0.3), (2000, 1.0)])),
                            (Param::Send(1), env(&[(0, 0.0), (1000, 0.5)])),
                        ],
                    ))),
                    clip: SessionClip {
                        audio: None,
                        midi: None,
                        len: 2400,
                        origin: None,
                    },
                    info: SlotInfo::default(),
                })),
            })
            .unwrap();
            ctl.send(Command::SetSlot {
                track: ret,
                scene: 1,
                slot: Some(Box::new(SlotEntry {
                    env: None,
                    clip: SessionClip {
                        audio: Some(audio.clone()),
                        midi: None,
                        len: 2400,
                        origin: None,
                    },
                    info: SlotInfo::default(),
                })),
            })
            .unwrap();
            if round % 40 == 11 {
                ctl.send(Command::LaunchSlot {
                    track: ret,
                    scene: 0,
                    at: round as u64 * 512,
                    origin: None,
                })
                .unwrap();
            } else {
                ctl.send(Command::Launch {
                    track: ret,
                    clip: None,
                    at: round as u64 * 512 + 700,
                })
                .unwrap();
            }
            let _ = ctl.status().session(ret);
        }
        if round % 60 == 37 {
            ctl.send(Command::BackToArrangement).unwrap();
        }
        // The master chain switched on and off and moved; loudness reset now and then.
        if round % 15 == 0 {
            let on = round % 30 == 0;
            ctl.send(Command::SetMasterEq(EqSettings {
                on,
                mid_db: 3.0,
                ..Default::default()
            }))
            .unwrap();
            ctl.send(Command::SetMasterComp(CompSettings {
                on,
                threshold_db: -20.0,
                ..Default::default()
            }))
            .unwrap();
            ctl.send(Command::SetLimiter(LimiterSettings {
                on: round % 45 != 0,
                gain_db: (round % 12) as f32,
                ceiling_db: -1.0,
                release_ms: 60.0,
            }))
            .unwrap();
            ctl.send(Command::SetMasterGain(0.5 + (round % 4) as f32 * 0.25))
                .unwrap();
            // The master's automation: its fader and its free chain's devices (by slot) come
            // and go; ones it hasn't (pan, a fixed device's) are refused.
            use ripple_engine::params::DeviceParam;
            for param in [
                Param::Gain,
                Param::Unit { slot: 0, index: 1 },
                Param::Unit { slot: 1, index: 2 },
                Param::Device(DeviceParam::EqMid),
                Param::Pan,
            ] {
                let envelope = (round % 30 != 0).then(|| {
                    Arc::new(Envelope::new(vec![
                        (round as u64 * 512, 0.4),
                        (round as u64 * 512 + 20_000, 0.9),
                    ]))
                });
                let _ = ctl.send(Command::SetAutomation {
                    track: ripple_engine::MASTER_TRACK,
                    param,
                    envelope,
                });
            }
            if round % 60 == 0 {
                ctl.send(Command::ResetLoudness).unwrap();
            }
        }
        // Automation: the fader, pan, a send and every device parameter of track 1 come and go;
        // a bad send is refused.
        if round % 20 == 0 {
            let on = round % 40 == 0;
            use ripple_engine::params::DeviceParam;
            let devices = DeviceParam::ALL.map(Param::Device);
            for param in [Param::Gain, Param::Pan, Param::Send(1), Param::Send(5)]
                .into_iter()
                .chain(devices)
            {
                ctl.send(Command::SetAutomation {
                    track: 1,
                    param,
                    // Curved segments too (evaluated exactly every block).
                    envelope: on.then(|| {
                        Arc::new(Envelope::with_curves(vec![
                            (0, 0.0, 0.7),
                            (2000, 1.0, -0.5),
                            (4000, 0.2, 0.0),
                        ]))
                    }),
                })
                .unwrap();
            }
        }
        // Plug-in automation comes and goes (track 2 has no plug-in: nothing is set; track 0's
        // first insert has one, which is given points at their offsets).
        if round % 25 == 0 {
            ctl.send(Command::SetPluginAutomation {
                track: 0,
                slot: ripple_engine::Slot::Insert(0),
                id: 1,
                envelope: (round % 75 != 0).then(|| {
                    Arc::new(Envelope::with_curves(vec![
                        (0, 0.0, -0.8),
                        (3000, 1.0, 0.0),
                        (6000, 0.3, 0.0),
                    ]))
                }),
            })
            .unwrap();
            ctl.send(Command::SetPluginAutomation {
                track: 2,
                slot: ripple_engine::Slot::Insert(0),
                id: round % 3,
                envelope: (round % 50 == 0)
                    .then(|| Arc::new(Envelope::new(vec![(0, 0.0), (4000, 1.0)]))),
            })
            .unwrap();
        }
        if round == 120 {
            ctl.send(Command::Stop).unwrap();
            ctl.send(Command::Play).unwrap(); // with a count-in set
        }
        if round % 30 == 0 {
            ctl.send(Command::SetTrackArm {
                track: 3,
                arm: round % 60 == 0,
            })
            .unwrap();
            ctl.send(Command::SetRecording(round % 90 != 0)).unwrap();
            // A seek's mark (gaps-found 6): the status says once it is applied.
            ctl.send(Command::Ack(round as u64)).unwrap();
        }
        // Timed live notes (a native MIDI input): ahead, late, on synth and player tracks, to a
        // missing track; enough some rounds to fill a track's queue.
        let clock = engine.clock();
        for i in 0..[2u64, 3, 150][round as usize % 3] {
            live.send(LiveNote {
                track: [6, 7, 9][(round as usize + i as usize) % 3],
                pitch: ((round as u64 + i) % 90) as u8,
                velocity: if i % 2 == 0 { 0.6 } else { 0.0 },
                at: (clock + i * 37).saturating_sub(100),
                // Every fifth a controller: bend, the pedal.
                kind: match i % 5 {
                    3 => EventKind::Bend,
                    4 => EventKind::Cc,
                    _ => EventKind::Note,
                },
                // MPE channels (two fingers on one pitch) as well as none.
                channel: (i % 3) as u8 * 4,
            });
        }
        // Free device chains: devices put in and taken out of slots, new settings, orders with
        // racks and plug-in inserts, macros, automation by instance, MIDI effects, the master.
        if round % 7 == 0 {
            use ripple_engine::chain::{
                MacroMap, Order, RackLayout, INSERT_BASE, RACK, RACK_FLOATS,
            };
            let k = (round / 7) as usize;
            let util = [1.0, -3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            for (track, slot, code) in [
                (1, k % 5, [1u16, 2, 6, 7, 11, 13, 14][k % 7]),
                (6, 4, 32 + (k % 6) as u16),
            ] {
                let device = (k % 4 != 3).then(|| ctl.device(code, k % 3 != 1, &[]).unwrap());
                ctl.send(Command::SetDevice {
                    track,
                    slot,
                    device,
                })
                .unwrap();
            }
            let rack = ctl.device(RACK, true, &[0.5; RACK_FLOATS]);
            ctl.send(Command::SetDevice {
                track: 1,
                slot: 10,
                device: rack,
            })
            .unwrap();
            for s in 11..13 {
                let d = ctl.device(5, true, &util);
                ctl.send(Command::SetDevice {
                    track: 1,
                    slot: s,
                    device: d,
                })
                .unwrap();
            }
            let mut layout = RackLayout {
                count: 2,
                map_count: 2,
                ..Default::default()
            };
            layout.chains[0] = Order::new(&[11, INSERT_BASE]);
            layout.chains[1] = Order::new(&[12, 10]); // itself: never reached
            layout.maps[0] = MacroMap {
                macro_index: 0,
                target: 11,
                param: 1,
                min: -12.0,
                max: 0.0,
                log: false,
                ..Default::default()
            };
            layout.maps[1] = MacroMap {
                macro_index: 1,
                target: INSERT_BASE,
                param: 2,
                min: 0.0,
                max: 1.0,
                log: false,
                ..Default::default()
            };
            ctl.send(Command::SetRackLayout {
                track: 1,
                slot: 10,
                layout: Box::new(layout),
            })
            .unwrap();
            ctl.send(Command::SetDeviceParams {
                track: 1,
                slot: 11,
                params: Box::new(ripple_engine::chain::DeviceParams::new(
                    k.is_multiple_of(2),
                    &util,
                )),
            })
            .unwrap();
            ctl.send(Command::SetDeviceOrder {
                track: 1,
                order: Order::new(&[0, 1, 2, 10, 3, 4, INSERT_BASE + 1]),
            })
            .unwrap();
            ctl.send(Command::SetDeviceOrder {
                track: 6,
                order: Order::new(&[4]),
            })
            .unwrap();
            // Track 2 (session slots with clip envelopes on it) runs a free chain too, some of
            // the time.
            let d = (k % 3 != 2).then(|| ctl.device(5, true, &util).unwrap());
            ctl.send(Command::SetDevice {
                track: 2,
                slot: 0,
                device: d,
            })
            .unwrap();
            ctl.send(Command::SetDeviceOrder {
                track: 2,
                order: Order::new(&[0]),
            })
            .unwrap();
            ctl.send(Command::SetAutomation {
                track: 1,
                param: Param::Unit { slot: 10, index: 0 },
                envelope: (k % 3 != 2)
                    .then(|| Arc::new(Envelope::new(vec![(0, 0.0), (9000, 1.0)]))),
            })
            .unwrap();
            ctl.send(Command::SetAutomation {
                track: 1,
                param: Param::Unit {
                    slot: (k % 5) as u16,
                    index: 1,
                },
                envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (5000, 1.0)]))),
            })
            .unwrap();
            let d = ctl.device(13, true, &[1.0, 6.0, -1.0, 50.0]);
            ctl.send(Command::SetDevice {
                track: ripple_engine::MASTER_TRACK,
                slot: 0,
                device: d,
            })
            .unwrap();
            ctl.send(Command::SetDeviceOrder {
                track: ripple_engine::MASTER_TRACK,
                order: Order::new(&[0, 1]),
            })
            .unwrap();
            // Refused: a slot past the pool, a layout on a slot without a rack.
            let d = ctl.device(5, true, &util);
            ctl.send(Command::SetDevice {
                track: 1,
                slot: 999,
                device: d,
            })
            .unwrap();
            ctl.send(Command::SetRackLayout {
                track: 1,
                slot: 31,
                layout: Box::default(),
            })
            .unwrap();
        }
        // Routing: Audio From at every tap (tracks, a return, resampling), MIDI From and To,
        // several sidechain sources, the crossfader, the punch locators and the cue bus; some
        // loops or missing tracks, refused.
        if round % 6 == 1 {
            let tap = [Tap::PreFx, Tap::PostFx, Tap::PostMixer][round as usize % 3];
            let from = [
                Some((2, tap)),
                Some((RETURN_LANE, tap)),
                Some((ripple_engine::MASTER_TRACK, tap)),
                None,
                Some((7, tap)),
                Some((99, tap)),
            ][(round / 6) as usize % 6];
            ctl.send(Command::SetAudioFrom { track: 6, from }).unwrap();
            ctl.send(Command::SetAudioFrom {
                track: 2,
                from: (round % 4 == 1).then_some((6, Tap::PostMixer)),
            })
            .unwrap();
            ctl.send(Command::SetTrackArm {
                track: 6,
                arm: round % 12 != 7,
            })
            .unwrap();
            ctl.send(Command::SetMidiFrom {
                track: 7,
                from: (round % 5 != 0).then_some(6),
            })
            .unwrap();
            ctl.send(Command::SetMidiTo {
                track: [6, 1, 7][round as usize % 3],
                to: (round % 3 != 0).then_some(7),
            })
            .unwrap();
            // Each sidechain of a track (key 4 is past them: refused), and free-chain
            // compressors and gates that each hear their own (or none, or one past the last).
            ctl.send(Command::SetSidechainSource {
                track: 4,
                key: (round as usize / 6) % 5,
                index: (round as usize / 6) % 4,
                source: (round % 7 != 0).then_some((round as usize / 6) % 8),
                tap,
            })
            .unwrap();
            for (slot, code) in [(20usize, 2u16), (21, 4), (22, 2)] {
                let key = ((round as usize / 6 + slot) % 6) as f32;
                let d = ctl.device(code, true, &[1.0, -30.0, 4.0, 5.0, 50.0, 0.0, 0.0, key]);
                ctl.send(Command::SetDevice {
                    track: 4,
                    slot,
                    device: d,
                })
                .unwrap();
            }
            ctl.send(Command::SetDeviceOrder {
                track: 4,
                order: ripple_engine::chain::Order::new(&[20, 21, 22, 23, 24, 25, 26, 27, 28, 29]),
            })
            .unwrap();
            ctl.send(Command::SetCrossfade {
                track: [0, 3, RETURN_LANE][round as usize % 3],
                side: [None, Some(Side::A), Some(Side::B)][(round as usize / 6) % 3],
            })
            .unwrap();
            ctl.send(Command::SetCrossfader(((round % 9) as f32 - 4.0) / 4.0))
                .unwrap();
            ctl.send(Command::SetPunch {
                start: (round % 4 == 1).then_some(round as u64 * 200),
                end: (round % 8 == 1).then_some(round as u64 * 400),
            })
            .unwrap();
            ctl.send(Command::SetCue {
                sample: (round % 12 != 7).then(|| sample.clone()),
                gain: 0.5,
            })
            .unwrap();
        }
        // Effects round two in a free chain (track 4, slots 23..29, after the keyed compressors and gates in 20..22): every one put in, on and
        // off, its settings moving; a Hybrid Reverb's new decay brings a new impulse response
        // (the controller sends it ahead), each Vocoder hears one of its track's sidechains, named in its last number.
        if round % 3 == 0 {
            use ripple_engine::chain::{DeviceParams, Order};
            let on = round % 7 != 0;
            let x = (round % 10) as f32 / 10.0;
            let settings: [(u16, Vec<f32>); 7] = [
                (
                    echo::CODE,
                    echo::echo_floats(&EchoSettings {
                        on,
                        sync: round % 2 == 0,
                        mode: round % 3,
                        feedback: 1.1 * x,
                        reverb: x,
                        reverb_loop: round % 4 == 0,
                        duck: x,
                        noise: x,
                        ..Default::default()
                    })
                    .to_vec(),
                ),
                (
                    drum_buss::CODE,
                    drum_buss::drum_buss_floats(&DrumBussSettings {
                        on,
                        drive: x,
                        drive_type: round % 3,
                        crunch: x,
                        transients: 2.0 * x - 1.0,
                        boom: x,
                        damp: 2000.0 + 10_000.0 * x,
                        ..Default::default()
                    })
                    .to_vec(),
                ),
                (
                    roar::CODE,
                    roar::roar_floats(&RoarSettings {
                        on: on && round % 7 != 3,
                        routing: Routing::from_index(round % 5),
                        oversample: [1, 2, 4][(round % 3) as usize],
                        fb_amount: x,
                        fb_sync: round % 2 == 1,
                        comp: x,
                        ..Default::default()
                    })
                    .to_vec(),
                ),
                (
                    shifter::CODE,
                    shifter::shifter_floats(&ShifterSettings {
                        on,
                        mode: [ShiftMode::Pitch, ShiftMode::Frequency, ShiftMode::Ring]
                            [(round % 3) as usize],
                        semis: 24.0 * x - 12.0,
                        window_ms: 10.0 + 90.0 * x,
                        feedback: x * 0.9,
                        lfo_amount: x,
                        wide: round % 2 == 0,
                        ..Default::default()
                    })
                    .to_vec(),
                ),
                (
                    vocoder::CODE,
                    vocoder::vocoder_floats(
                        &VocoderSettings {
                            on,
                            carrier: [
                                Carrier::Noise,
                                Carrier::Saw,
                                Carrier::External,
                                Carrier::Modulator,
                            ][(round % 4) as usize],
                            bands: 8 + round % 33,
                            formant: 12.0 * x - 6.0,
                            unvoiced: x,
                            depth: x,
                            ..Default::default()
                        },
                        [None, Some(0), Some(3), Some(7)][(round % 4) as usize],
                    )
                    .to_vec(),
                ),
                (
                    vocoder::CODE,
                    vocoder::vocoder_floats(
                        &VocoderSettings {
                            on: true,
                            carrier: Carrier::External,
                            ..Default::default()
                        },
                        Some((round as usize / 3) % 4),
                    )
                    .to_vec(),
                ),
                (
                    hybrid::CODE,
                    hybrid::hybrid_floats(&HybridSettings {
                        on,
                        kind: IrKind::from_index(round / 40),
                        decay: 0.3 + (round / 50) as f32 * 0.4,
                        blend: x,
                        predelay_ms: 300.0 * x,
                        ..Default::default()
                    })
                    .to_vec(),
                ),
            ];
            let fresh = (round / 3) % 20 == 0;
            for (i, (code, v)) in settings.iter().enumerate() {
                let slot = 23 + i;
                if fresh {
                    let device = ctl.device(*code, true, v);
                    ctl.send(Command::SetDevice {
                        track: 4,
                        slot,
                        device,
                    })
                    .unwrap();
                } else {
                    ctl.send(Command::SetDeviceParams {
                        track: 4,
                        slot,
                        params: Box::new(DeviceParams::new(true, v)),
                    })
                    .unwrap();
                }
            }
            if fresh {
                ctl.send(Command::SetDeviceOrder {
                    track: 4,
                    order: Order::new(&[29, 28, 27, 26, 25, 24, 23, 20, 21, 22]),
                })
                .unwrap();
                ctl.send(Command::SetAutomation {
                    track: 4,
                    param: Param::Unit {
                        slot: 29,
                        index: 10,
                    },
                    envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (9000, 1.0)]))),
                })
                .unwrap();
            }
            // Buffers by hand: the wrong ones for a device (given straight back), to an empty
            // slot (refused).
            if round % 21 == 0 {
                ctl.send(Command::SetDeviceMemory {
                    track: 4,
                    slot: 23,
                    memory: Box::new([0u8; 16]),
                })
                .unwrap();
                ctl.send(Command::SetDeviceMemory {
                    track: 4,
                    slot: 31,
                    memory: Box::new(0u32),
                })
                .unwrap();
            }
        }
        // The tracks renumbered (M25 referee): routes, inputs, racks and plug-ins move with
        // them; now and then a renumbering that isn't one (refused on this side).
        if round % 17 == 9 {
            let to: Vec<u32> = match (round / 17) % 3 {
                0 => vec![1, 2, 3, 4, 5, 6, 7, 0],
                1 => vec![7, 0, 1, 2, 3, 4, 5, 6],
                _ => vec![2, 0, 1],
            };
            assert!(ctl.relane(&to).unwrap());
            assert!(!ctl.relane(&[0, 0]).unwrap());
        }
        // Odd block sizes, including one larger than max_block.
        let n = [128, 64, 512, 1, 333][round as usize % 5];
        let inp = Input {
            data: &input[..2 * n],
            channels: 2,
            frames: n,
        };
        // External outputs (Ext. Out, Cue Out): tracks, a return and the cue to other pairs.
        if round % 9 == 4 {
            ctl.send(Command::SetTrackExtOut {
                track: (round as usize / 9) % 10,
                pair: (round % 4) as u8,
            })
            .unwrap();
            ctl.send(Command::SetTrackExtOut {
                track: ripple_engine::RETURN_LANE,
                pair: (round % 3) as u8,
            })
            .unwrap();
            ctl.send(Command::SetCueOutput((round % 2) as u8 * 3))
                .unwrap();
        }
        let [el, er] = &mut ext;
        let ((), calls) = watched(|| {
            if round % 4 == 0 {
                engine.process(&mut left[..n], &mut right[..n])
            } else if round % 4 == 1 {
                let mut outs = [[&mut el[..n], &mut er[..n]]];
                engine.process_outputs(inp, &mut left[..n], &mut right[..n], &mut outs)
            } else {
                engine.process_with_input(inp, &mut left[..n], &mut right[..n])
            }
        });
        total += calls;
        ctl.collect(); // freeing happens here, outside the watched call
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    // N7f: the true RMS meters' power sums were kept all along (on the audio thread).
    assert!(
        ctl.status().take_power_frames() > 0,
        "the power sums were kept"
    );
    assert!(ctl.status().take_master_power()[0] >= 0.0);
    assert!(ctl.status().refused() > 0, "the refusal path was exercised");
    assert_eq!(ctl.status().leaked(), 0);
    assert_eq!(ctl.status().record_dropped(), 0);
    let recs = ctl.take_recordings();
    assert!(!recs.is_empty(), "the recording path was exercised");
    // (Before the workers stop: a thread that ends frees its own things.)
    if workers > 0 {
        assert_eq!(
            WORKER_CALLS.load(Ordering::Relaxed),
            0,
            "a worker touched the allocator"
        );
    }
    // The engine and its workers go on the control side, as in the app.
    drop(engine);
}

/// Instrument Racks, Drum Racks and MIDI Effect Racks never touch the allocator either: chains'
/// instruments made, switched and taken away, layouts changing, notes through every zone,
/// pads choking and sending to returns with effects in them, macros moving a chain's device and
/// a plug-in, the selector automated, MIDI Effect Rack chains merging an arpeggio and chords.
#[test]
fn racks_never_allocate() {
    racks_check(0);
}

fn racks_check(workers: usize) {
    use ripple_engine::chain::{
        MacroMap, Order, RackLayout, CHAIN_RACK_FLOATS, DRUM_RACK, INSERT_BASE, INSTRUMENT_RACK,
        MIDI_RACK, SELECTOR,
    };
    use ripple_engine::racks::{chain_lane, ChainLayout, Zone, CHAINS, RETURNS as DR_RETURNS};
    use ripple_engine::sampler::Kind;
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 4,
        clips_per_track: 4,
        queue: 1024,
        voices: 16,
        workers,
        ..Config::default()
    });
    let hit = Arc::new(Sample::new(vec![0.25; 4800], vec![0.25; 4800]));
    let (mut left, mut right) = (vec![0.0f32; 512], vec![0.0f32; 512]);
    let mut total = 0;
    let mut loud = 0.0f32;
    // Track 0: an Instrument Rack (slot 0) with a reverb (slot 1) in its second chain and a
    // utility (slot 2) in its third; a plug-in 24 frames late in insert slot 0 in the first
    // chain (the other chains are held back to it, racks::Pdc).
    // Track 1: a Drum Rack (slot 0), a delay in its first return (slot 1), a utility in pad 3
    // (slot 2). Track 2: a MIDI Effect Rack (slot 0) with an arpeggiator (slot 1) and a chord
    // (slot 2) in its chains, then an Instrument Rack (slot 3).
    for track in 0..3 {
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetTrackArm { track, arm: true }).unwrap();
    }
    ctl.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(Plug(0, 24))),
    })
    .unwrap();
    let put = |ctl: &mut ripple_engine::Controller, track, slot, code, floats: &[f32]| {
        let device = ctl.device(code, true, floats);
        ctl.send(Command::SetDevice {
            track,
            slot,
            device,
        })
        .unwrap();
    };
    put(&mut ctl, 0, 0, INSTRUMENT_RACK, &[0.3; CHAIN_RACK_FLOATS]);
    put(&mut ctl, 0, 1, 6, &[1.0, 0.5, 0.5, 1.0, 10.0, 0.5]);
    put(&mut ctl, 0, 2, 5, &[1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    put(&mut ctl, 1, 0, DRUM_RACK, &[]);
    put(
        &mut ctl,
        1,
        1,
        7,
        &[1.0, 1.0, 0.5, 250.0, 0.4, 0.0, 0.5, 0.5],
    );
    put(
        &mut ctl,
        1,
        2,
        5,
        &[1.0, -6.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    );
    put(&mut ctl, 2, 0, MIDI_RACK, &[]);
    put(&mut ctl, 2, 1, 32, &[1.0, 0.0, 0.125, 0.5, 2.0, 0.0]);
    put(&mut ctl, 2, 2, 33, &[1.0, 4.0, 7.0, 0.0, 0.0, 0.0, 0.0]);
    put(&mut ctl, 2, 3, INSTRUMENT_RACK, &[]);
    for (track, order) in [(0, vec![0]), (1, vec![0]), (2, vec![0, 3])] {
        ctl.send(Command::SetDeviceOrder {
            track,
            order: Order::new(&order),
        })
        .unwrap();
    }
    // Macros: the instrument rack's first moves the utility's gain and the plug-in.
    let mut maps = RackLayout::default();
    maps.maps[0] = MacroMap {
        macro_index: 0,
        target: 2,
        param: 1,
        min: -12.0,
        max: 6.0,
        log: false,
        ..Default::default()
    };
    maps.maps[1] = MacroMap {
        macro_index: 0,
        target: INSERT_BASE,
        param: 7,
        min: 0.0,
        max: 1.0,
        log: false,
        ..Default::default()
    };
    // M19: the rack's first macro also moves chain 0's instrument's first parameter (its
    // holder in the first parameter slot past the devices' and one).
    let params_at = ripple_engine::chain::SLOTS;
    maps.maps[2] = MacroMap {
        macro_index: 0,
        target: (params_at + 1) as u16,
        param: 0,
        min: 200.0,
        max: 8000.0,
        log: true,
        ..Default::default()
    };
    // M21: the 32nd macro moves the utility's pan on a power curve, the first modulates the
    // 32nd, and the second moves the plug-in on an S-curve.
    maps.maps[3] = MacroMap {
        macro_index: 31,
        target: 2,
        param: 3,
        min: -1.0,
        max: 1.0,
        curve: 0.6,
        ..Default::default()
    };
    maps.maps[4] = MacroMap {
        macro_index: 0,
        target: 0,
        param: 31,
        min: -0.5,
        max: 0.5,
        ..Default::default()
    };
    maps.maps[5] = MacroMap {
        macro_index: 1,
        target: INSERT_BASE,
        param: 8,
        curve: -0.4,
        s_curve: true,
        ..Default::default()
    };
    maps.map_count = 6;
    ctl.send(Command::SetRackLayout {
        track: 0,
        slot: 0,
        layout: Box::new(maps),
    })
    .unwrap();
    // Chain 1's instrument's first parameter automated.
    ctl.send(Command::SetAutomation {
        track: 0,
        param: Param::Unit {
            slot: (params_at + 2) as u16,
            index: 0,
        },
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.1), (96_000, 0.9)]))),
    })
    .unwrap();
    use ripple_engine::instparams as ip;
    let holders = [
        ip::SYNTH,
        ip::DRUM_SAMPLER,
        ip::WAVETABLE,
        ip::DRIFT,
        ip::FM,
        ip::SAMPLER,
    ];
    // The selector automated.
    let sel = Arc::new(Envelope::new(vec![(0, 0.0), (48_000, 127.0)]));
    ctl.send(Command::SetAutomation {
        track: 0,
        param: Param::Unit {
            slot: 0,
            index: SELECTOR as u16,
        },
        envelope: Some(sel),
    })
    .unwrap();
    let kinds = [
        Kind::Synth,
        Kind::Drums,
        Kind::Wavetable,
        Kind::Drift,
        Kind::Fm,
        Kind::Sampler,
    ];
    ctl.send(Command::Play).unwrap();
    for round in 0..160u32 {
        // Chains' instruments come and go, switch kinds, and take settings and samples.
        if round % 10 == 0 {
            for chain in 0..4 {
                let track = chain_lane(0, chain);
                if round % 50 == 40 && chain == 3 {
                    ctl.send(Command::SetInstrument { track, synth: None })
                        .unwrap();
                    continue;
                }
                ctl.send(Command::SetInstrument {
                    track,
                    synth: Some(SynthSettings::default()),
                })
                .unwrap();
                ctl.send(Command::SetInstrumentKind {
                    track,
                    kind: kinds[(chain + round as usize / 10) % kinds.len()],
                })
                .unwrap();
                ctl.send(Command::SetDrumPad {
                    track,
                    pad: 0,
                    settings: PadSettings::default(),
                })
                .unwrap();
                ctl.send(Command::SetDrumPadSample {
                    track,
                    pad: 0,
                    sample: Some(hit.clone()),
                })
                .unwrap();
            }
            for pad in 0..16 {
                let track = chain_lane(1, pad);
                ctl.send(Command::SetInstrument {
                    track,
                    synth: Some(SynthSettings::default()),
                })
                .unwrap();
                ctl.send(Command::SetInstrumentKind {
                    track,
                    kind: if pad % 4 == 3 {
                        Kind::Synth
                    } else {
                        Kind::Drums
                    },
                })
                .unwrap();
                ctl.send(Command::SetDrumPadSample {
                    track,
                    pad: 0,
                    sample: Some(hit.clone()),
                })
                .unwrap();
            }
            for chain in 0..2 {
                ctl.send(Command::SetInstrument {
                    track: chain_lane(2, chain),
                    synth: Some(SynthSettings::default()),
                })
                .unwrap();
            }
        }
        // M19: the chains' instruments' parameter holders come, change kind, take numbers and
        // go; the track's own and its pads' too.
        if round % 10 == 5 {
            for chain in 0..4usize {
                let code = holders[(chain + round as usize / 10) % holders.len()];
                let v = [0.5f32; ip::MOST];
                let device = if round % 30 == 25 && chain == 3 {
                    None
                } else {
                    ctl.device(code, true, &v)
                };
                ctl.send(Command::SetDevice {
                    track: 0,
                    slot: params_at + 1 + chain,
                    device,
                })
                .unwrap();
            }
            for (track, slot, code) in [
                (1, params_at + 1, ip::DRUM_SAMPLER),
                (1, params_at + 4, ip::DRUM_SAMPLER),
                (2, params_at, ip::SYNTH),
            ] {
                let device = ctl.device(code, true, &[0.3; ip::MOST]);
                ctl.send(Command::SetDevice {
                    track,
                    slot,
                    device,
                })
                .unwrap();
            }
        }
        if round % 5 == 1 {
            let v = [(round % 17) as f32 / 17.0; ip::MOST];
            ctl.send(Command::SetDeviceParams {
                track: 0,
                slot: params_at + 3,
                params: Box::new(ripple_engine::chain::DeviceParams::new(true, &v)),
            })
            .unwrap();
        }
        // Layouts change: zones, mix, choke groups, sends, returns.
        if round % 7 == 0 {
            let x = (round % 13) as f32;
            // M21: every other layout plays Round Robin.
            let rr = round % 14 == 7;
            let mut l = ChainLayout {
                count: 4,
                round_robin: rr,
                ..Default::default()
            };
            for (c, spec) in l.chains.iter_mut().take(4).enumerate() {
                spec.key = Zone::new(c as f32 * 30.0, c as f32 * 30.0 + 40.0, x, 3.0);
                spec.vel = Zone::new(0.0, 127.0, x * 2.0, 0.0);
                spec.sel = Zone::new(c as f32 * 32.0, c as f32 * 32.0 + 40.0, 4.0, 4.0);
                spec.pan = 0.5 - c as f32 * 0.3;
                spec.mute = round % 21 == 0 && c == 2;
                spec.solo = round % 35 == 0 && c == 1;
            }
            l.chains[0].order = Order::new(&[INSERT_BASE]);
            l.chains[1].order = Order::new(&[1]);
            l.chains[2].order = Order::new(&[2]);
            // Chain 3's instrument: a plug-in 12 frames late, put in or taken out (the old one
            // is handed back).
            ctl.send(Command::SetPlugin {
                track: chain_lane(0, 3),
                slot: Slot::Instrument,
                plugin: (round % 14 == 0).then(|| Box::new(Plug(0, 12)) as Box<dyn Plugin>),
            })
            .unwrap();
            ctl.send(Command::SetChainLayout {
                track: 0,
                slot: 0,
                layout: Box::new(l),
            })
            .unwrap();
            let mut d = ChainLayout {
                count: 16,
                return_count: 2,
                ..Default::default()
            };
            for (p, spec) in d.chains.iter_mut().take(16).enumerate() {
                let n = 36.0 + p as f32;
                spec.key = Zone::new(n, n, 0.0, 0.0);
                spec.play = 36;
                spec.choke = if p % 3 == 0 { 1 } else { 0 };
                spec.sends = [x / 13.0; DR_RETURNS];
            }
            d.chains[3].order = Order::new(&[2]);
            d.returns[0].order = Order::new(&[1]);
            ctl.send(Command::SetChainLayout {
                track: 1,
                slot: 0,
                layout: Box::new(d),
            })
            .unwrap();
            let mut m = ChainLayout {
                count: 3,
                round_robin: rr,
                ..Default::default()
            };
            m.chains[0].order = Order::new(&[1]);
            m.chains[1].order = Order::new(&[2]);
            m.chains[1].key = Zone::new(60.0, 127.0, x, 0.0);
            m.chains[2].vel = Zone::new(0.0, 90.0, 0.0, 20.0);
            ctl.send(Command::SetChainLayout {
                track: 2,
                slot: 0,
                layout: Box::new(m),
            })
            .unwrap();
            ctl.send(Command::SetChainLayout {
                track: 2,
                slot: 3,
                layout: Box::new(ChainLayout {
                    count: 2,
                    ..Default::default()
                }),
            })
            .unwrap();
            // A layout for a slot without a rack is refused and comes back.
            ctl.send(Command::SetChainLayout {
                track: 3,
                slot: 9,
                layout: Box::default(),
            })
            .unwrap();
            // A chain lane past the chains a track has names nothing.
            ctl.send(Command::SetSampler {
                track: chain_lane(3, CHAINS - 1),
                settings: SamplerSettings::default(),
            })
            .unwrap();
        }
        // Notes across the zones, pads, and the MIDI rack.
        for track in 0..3 {
            let p = [36u8, 40, 48, 60, 72, 90, 37, 39][(round as usize + track) % 8];
            let v = ((round * 37) % 127) as f32 / 127.0;
            if round % 3 == 0 {
                ctl.send(Command::NoteOn {
                    track,
                    pitch: p,
                    velocity: v.max(0.1),
                })
                .unwrap();
            } else if round % 3 == 2 {
                ctl.send(Command::NoteOff { track, pitch: p }).unwrap();
            }
        }
        if round % 40 == 39 {
            // The transport stops and starts: everything held is let go.
            ctl.send(Command::Stop).unwrap();
            ctl.send(Command::Play).unwrap();
        }
        let n = [128, 64, 512, 1, 333][round as usize % 5];
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        loud = left[..n].iter().fold(loud, |m, x| m.max(x.abs()));
        ctl.collect();
    }
    assert!(loud > 0.01, "the racks played");
    assert_eq!(total, 0, "racks touched the allocator {total} times");
    assert!(ctl.status().refused() > 0);
}

/// Effects round three (codes 22..29) in free chains: made fresh, moved
/// by new settings and automation every few blocks, Beat Repeat's Repeat and Spectral Time's
/// freeze held and let go, the transport starting and stopping, blocks of odd sizes: never an
/// allocation or a free inside `process`.
#[test]
fn effects_round_three_never_allocate() {
    use ripple_engine::amp::{AmpModel, AmpSettings};
    use ripple_engine::autopan::AutoPanSettings;
    use ripple_engine::beatrepeat::{BeatRepeatSettings, RepeatMix};
    use ripple_engine::chain::{DeviceParams, Order};
    use ripple_engine::corpus::{Body, CorpusSettings};
    use ripple_engine::effects::Shape;
    use ripple_engine::graindelay::GrainDelaySettings;
    use ripple_engine::kinds;
    use ripple_engine::kinds::cabinet::{CabinetSettings, MicPosition, Speaker};
    use ripple_engine::spectral::{SpectralResonatorSettings, SpectralTimeSettings};

    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 2,
        clips_per_track: 2,
        queue: 512,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let frames = 48_000;
    let sample = Arc::new(Sample::new(
        (0..frames)
            .map(|i| ((i * 31) % 97) as f32 / 97.0 - 0.5)
            .collect(),
        (0..frames)
            .map(|i| ((i * 17) % 89) as f32 / 89.0 - 0.5)
            .collect(),
    ));
    for track in 0..2 {
        ctl.send(Command::AddClip {
            track,
            clip: Clip::whole(1, 0, sample.clone()),
        })
        .unwrap();
    }
    let settings = |round: u32| -> [(u16, Vec<f32>); 8] {
        let on = round % 11 != 5;
        let x = (round % 10) as f32 / 10.0;
        [
            (
                kinds::auto_pan::CODE,
                AutoPanSettings {
                    on,
                    amount: x,
                    shape: Shape::from_index(round % 6),
                    sync: round.is_multiple_of(2),
                    rate: 0.1 + 20.0 * x,
                    phase: 360.0 * x,
                    push: x,
                    invert: round.is_multiple_of(3),
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                kinds::beat_repeat::CODE,
                BeatRepeatSettings {
                    on,
                    interval: [0.25, 1.0, 4.0][(round % 3) as usize],
                    offset: (round % 16) as f32,
                    grid: [0.125, 0.25, 1.0, 4.0][(round % 4) as usize],
                    variation: 10.0 * x,
                    auto: round % 2 == 1,
                    chance: x,
                    gate: 1.0 + (round % 64) as f32,
                    pitch: -48.0 * x,
                    pitch_decay: x,
                    filter: round.is_multiple_of(2),
                    decay: x,
                    mix: [RepeatMix::Mix, RepeatMix::Insert, RepeatMix::Gate][(round % 3) as usize],
                    repeat: round % 13 < 3,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                kinds::grain_delay::CODE,
                GrainDelaySettings {
                    on,
                    sync: round.is_multiple_of(2),
                    beats: 0.125 + 1.8 * x,
                    ms: 1.0 + 1999.0 * x,
                    freq: 1.0 + 149.0 * x,
                    pitch: -36.0 + 48.0 * x,
                    random: x,
                    spray: 500.0 * x,
                    feedback: 0.95 * x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                kinds::amp::CODE,
                AmpSettings {
                    on,
                    model: AmpModel::from_index(round % 7),
                    gain: x,
                    bass: 1.0 - x,
                    treble: x,
                    volume: x,
                    mix: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                kinds::cabinet::CODE,
                CabinetSettings {
                    on,
                    speaker: Speaker::ALL[(round % 5) as usize],
                    condenser: round.is_multiple_of(2),
                    position: [
                        MicPosition::NearOnAxis,
                        MicPosition::NearOffAxis,
                        MicPosition::Far,
                    ][(round % 3) as usize],
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                kinds::corpus::CODE,
                CorpusSettings {
                    on,
                    body: Body::from_index(round % 7),
                    freq: 40.0 + 3000.0 * x,
                    decay: x,
                    ratio: x,
                    inharmonic: 2.0 * x - 1.0,
                    filter_width: 0.5 + 9.5 * x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                kinds::spectral_resonator::CODE,
                SpectralResonatorSettings {
                    on,
                    pitch: 24.0 + 84.0 * x,
                    harmonics: 1.0 + 63.0 * x,
                    unison: 1.0 + (round % 4) as f32,
                    shift: 48.0 * x - 24.0,
                    stretch: 2.0 * x - 1.0,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                kinds::spectral_time::CODE,
                SpectralTimeSettings {
                    on,
                    freeze: round % 7 < 3,
                    retrigger: round.is_multiple_of(2),
                    freeze_beats: 0.25,
                    delay: !round.is_multiple_of(5),
                    sync: round.is_multiple_of(3),
                    ms: 20.0 + 1980.0 * x,
                    feedback: 0.95 * x,
                    tilt: 2.0 * x - 1.0,
                    spray: x,
                    mask: 2.0 * x - 1.0,
                    shift: 2000.0 * x - 1000.0,
                    stereo: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
        ]
    };
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    for round in 0..600u32 {
        if round.is_multiple_of(3) {
            let fresh = round.is_multiple_of(60);
            for (track, offset) in [(0usize, 0usize), (1, 4)] {
                for (i, (code, v)) in settings(round + track as u32).iter().enumerate() {
                    // Track 0 holds all eight; track 1 the second half, twice.
                    if track == 1 && i < 4 {
                        continue;
                    }
                    let slot = i + offset;
                    if fresh {
                        let device = ctl.device(*code, true, v);
                        ctl.send(Command::SetDevice {
                            track,
                            slot,
                            device,
                        })
                        .unwrap();
                    } else {
                        ctl.send(Command::SetDeviceParams {
                            track,
                            slot,
                            params: Box::new(DeviceParams::new(round % 9 != 4, v)),
                        })
                        .unwrap();
                    }
                }
            }
            if fresh {
                ctl.send(Command::SetDeviceOrder {
                    track: 0,
                    order: Order::new(&[7, 6, 5, 4, 3, 2, 1, 0]),
                })
                .unwrap();
                ctl.send(Command::SetDeviceOrder {
                    track: 1,
                    order: Order::new(&[8, 9, 10, 11]),
                })
                .unwrap();
                // Automation moves the Corpus's tuning and the Spectral Resonator's pitch.
                for (slot, index) in [(5, 2), (6, 1)] {
                    ctl.send(Command::SetAutomation {
                        track: 0,
                        param: Param::Unit { slot, index },
                        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (24_000, 1.0)]))),
                    })
                    .unwrap();
                }
            }
        }
        if round % 50 == 10 {
            ctl.send(Command::Play).unwrap();
        }
        if round % 50 == 45 {
            ctl.send(Command::Stop).unwrap();
        }
        let n = [128, 64, 512, 1, 333][round as usize % 5];
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        ctl.collect();
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

/// Round four: Pedal, Erosion, Vinyl Distortion, Resonators, Spectrum and Tuner, the three
/// modulators driving devices through their mappings, a Hybrid Reverb with a user impulse
/// response coming and going, and the Analog synth, the Electric piano and the Sampler's
/// One-Shot and Slice modes playing, all taking new settings every few blocks of odd sizes:
/// never an allocation or a free inside `process`.
#[test]
fn sound_round_four_never_allocates() {
    use ripple_engine::analog::AnalogSettings;
    use ripple_engine::chain::{DeviceParams, MacroMap, Order, RackLayout};
    use ripple_engine::electric::ElectricSettings;
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::erosion::{ErosionMode, ErosionSettings, CODE as EROSION};
    use ripple_engine::kinds::pedal::{PedalKind, PedalSettings, CODE as PEDAL};
    use ripple_engine::kinds::resonators::{ResonatorsSettings, CODE as RESONATORS};
    use ripple_engine::kinds::spectrum::CODE as SPECTRUM;
    use ripple_engine::kinds::tuner::CODE as TUNER;
    use ripple_engine::kinds::vinyl::{VinylSettings, CODE as VINYL};
    use ripple_engine::modulators::*;
    use ripple_engine::sampler::{Kind, SimplerMode, SimplerSettings};

    let (mut engine, mut ctl) = new(Config {
        max_block: 512,
        tracks: 4,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let frames = 48_000;
    let sample = Arc::new(Sample::new(
        (0..frames)
            .map(|i| ((i * 31) % 97) as f32 / 97.0 - 0.5)
            .collect(),
        (0..frames)
            .map(|i| ((i * 17) % 89) as f32 / 89.0 - 0.5)
            .collect(),
    ));
    let ir = Sample::new(
        (0..4800)
            .map(|i| (-(i as f32) / 800.0).exp() * 0.3)
            .collect(),
        (0..4800)
            .map(|i| (-(i as f32) / 900.0).exp() * 0.3)
            .collect(),
    );
    ctl.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, sample.clone()),
    })
    .unwrap();
    // Instruments on tracks 1..3, each with a held chord.
    for (track, kind) in [
        (1, Kind::named("analog")),
        (2, Kind::named("electric")),
        (3, Kind::Sampler),
    ] {
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentKind { track, kind })
            .unwrap();
        let notes = (0..24)
            .map(|i| Note {
                start: i * 2000,
                len: 3000,
                pitch: 36 + (i % 12) as u8,
                velocity: 0.8,
            })
            .collect();
        ctl.send(Command::AddMidiClip {
            track,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: 48_000,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::SetSamplerSample {
        track: 3,
        sample: Some(sample.clone()),
    })
    .unwrap();
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    let devices = |round: u32| -> Vec<(u16, Vec<f32>)> {
        let on = round % 11 != 5;
        let x = (round % 10) as f32 / 10.0;
        let mut shaper = ShaperSettings {
            on,
            sync: round.is_multiple_of(2),
            count: 2 + (round % 15) as usize,
            ..Default::default()
        };
        for (k, p) in shaper.points.iter_mut().enumerate() {
            *p = (k as f32 / 15.0, ((k as u32 * 7 + round) % 10) as f32 / 10.0);
        }
        vec![
            (
                PEDAL,
                PedalSettings {
                    on,
                    kind: PedalKind::from_index(round % 3),
                    gain: x,
                    bass: 2.0 * x - 1.0,
                    mid_freq: round % 3,
                    sub: round.is_multiple_of(2),
                    mix: 1.0 - x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                EROSION,
                ErosionSettings {
                    on,
                    mode: ErosionMode::from_index(round % 3),
                    freq: 800.0 + 17_000.0 * x,
                    width: x,
                    amount: x,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                VINYL,
                VinylSettings {
                    on,
                    trace_drive: x,
                    pinch_drive: 1.0 - x,
                    pinch_soft: round.is_multiple_of(2),
                    crackle: x,
                    density: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                RESONATORS,
                ResonatorsSettings {
                    on,
                    filter: round % 5,
                    mode_b: round.is_multiple_of(3),
                    decay: x,
                    note: 24.0 + 84.0 * x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (SPECTRUM, vec![on as u32 as f32, 1.0 + (round % 16) as f32]),
            (TUNER, vec![1.0, 2.0]),
            (
                LFO,
                LfoSettings {
                    on,
                    wave: round % 7,
                    sync: round.is_multiple_of(2),
                    hz: 0.1 + 30.0 * x,
                    jitter: x,
                    smooth: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                FOLLOWER,
                FollowerSettings {
                    on,
                    rise_ms: 1.0 + 100.0 * x,
                    invert: round.is_multiple_of(2),
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (SHAPER, shaper.to_floats().to_vec()),
            (
                21,
                hybrid::hybrid_floats(&HybridSettings {
                    on: true,
                    kind: if round % 40 < 30 {
                        IrKind::User
                    } else {
                        IrKind::Room
                    },
                    decay: 0.5 + x,
                    mix: 0.3,
                    ..Default::default()
                })
                .to_vec(),
            ),
        ]
    };
    let synth3 = |round: u32, kind: u8| -> Box<[f32; SYNTH3_FLOATS]> {
        let x = (round % 10) as f32 / 10.0;
        let v: Vec<f32> = match kind {
            6 => {
                let mut s = AnalogSettings {
                    routing: round % 3,
                    filter2_on: !round.is_multiple_of(3),
                    mono: round % 7 == 3,
                    glide_ms: 50.0 * x,
                    noise: x,
                    ..Default::default()
                };
                s.filter[0].kind = round % 6;
                s.filter[1].kind = (round + 2) % 6;
                s.lfo[0].amount = x;
                s.lfo[1].dest = round % 6;
                s.lfo[1].amount = x;
                s.to_floats().to_vec()
            }
            7 => ElectricSettings {
                stiffness: x,
                distance: 1.0 - x,
                symmetry: 2.0 * x - 1.0,
                ..Default::default()
            }
            .to_floats()
            .to_vec(),
            _ => {
                let mut s = SimplerSettings {
                    mode: SimplerMode::from_index(round % 3),
                    fade_in_ms: 5.0 * x,
                    fade_out_ms: 10.0 * x,
                    trigger: round.is_multiple_of(2),
                    poly: round % 4 < 2,
                    warp: 0.3 + x,
                    count: 1 + (round % 40) as usize,
                    ..Default::default()
                };
                let count = s.count;
                for (k, st) in s.starts.iter_mut().enumerate().take(count) {
                    *st = k as f32 / count as f32;
                }
                s.to_floats().to_vec()
            }
        };
        let mut b = Box::new([0.0f32; SYNTH3_FLOATS]);
        b[..v.len()].copy_from_slice(&v);
        b
    };
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    let mut loud = 0.0f32;
    ctl.send(Command::Play).unwrap();
    for round in 0..600u32 {
        if round.is_multiple_of(3) {
            let fresh = round.is_multiple_of(60);
            for (slot, (code, v)) in devices(round).iter().enumerate() {
                if fresh {
                    let device = ctl.device(*code, true, v);
                    ctl.send(Command::SetDevice {
                        track: 0,
                        slot,
                        device,
                    })
                    .unwrap();
                } else {
                    ctl.send(Command::SetDeviceParams {
                        track: 0,
                        slot,
                        params: Box::new(DeviceParams::new(round % 9 != 4, v)),
                    })
                    .unwrap();
                }
            }
            if fresh {
                ctl.send(Command::SetDeviceOrder {
                    track: 0,
                    order: Order::new(&[6, 7, 8, 0, 1, 2, 3, 4, 9, 5]),
                })
                .unwrap();
                // Each modulator moves two devices' settings.
                for (slot, targets) in [
                    (6, [(0, 2), (3, 4)]),
                    (7, [(1, 4), (2, 9)]),
                    (8, [(9, 9), (0, 9)]),
                ] {
                    let mut layout = RackLayout::default();
                    for (k, (target, param)) in targets.into_iter().enumerate() {
                        layout.maps[k] = MacroMap {
                            macro_index: 0,
                            target,
                            param,
                            min: 0.0,
                            max: 1.0,
                            log: false,
                            ..Default::default()
                        };
                    }
                    layout.map_count = 2;
                    ctl.send(Command::SetRackLayout {
                        track: 0,
                        slot,
                        layout: Box::new(layout),
                    })
                    .unwrap();
                }
            }
            if round % 30 == 3 {
                ctl.device_ir(0, 9, &ir).unwrap();
            }
            for (track, kind) in [(1, 6u8), (2, 7), (3, 1)] {
                ctl.send(Command::SetSynth3 {
                    track,
                    kind,
                    floats: synth3(round, kind),
                })
                .unwrap();
            }
        }
        if round % 100 == 70 {
            ctl.send(Command::Stop).unwrap();
        }
        if round % 100 == 80 {
            ctl.send(Command::Play).unwrap();
        }
        let n = [128, 64, 512, 1, 333][round as usize % 5];
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        loud = left[..n].iter().fold(loud, |m, x| m.max(x.abs()));
        ctl.collect();
    }
    assert!(loud > 0.01, "it played");
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

/// Every kind in the device registry (`ripple_engine::kinds`: audio and MIDI effects and
/// modulators) and every registered instrument, on instrument tracks playing notes, taking
/// new numbers every few blocks of odd sizes: never an allocation or a free inside `process`.
/// A device is covered here by being registered; one whose settings need particular values to
/// reach all its code gets a test of its own as well (as the rounds above).
#[test]
fn every_registered_device_never_allocates() {
    use ripple_engine::chain::{kinds, DeviceParams, Order, Role};
    use ripple_engine::instrument::{instruments, SYNTH3_FLOATS};
    use ripple_engine::sampler::Kind;

    let codes: Vec<(u16, usize)> = kinds()
        .filter(|k| matches!(k.role, Role::Audio | Role::Midi))
        .map(|k| (k.code, k.floats))
        .collect();
    // An order holds 32 entries: 24 devices a track.
    let chunks: Vec<&[(u16, usize)]> = codes.chunks(24).collect();
    let tracks = chunks.len();
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let inst: Vec<u8> = instruments().map(|i| i.code).collect();
    assert!(!inst.is_empty());
    for track in 0..tracks {
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        let notes = (0..24)
            .map(|i| Note {
                start: i * 2000,
                len: 3000,
                pitch: 36 + (i % 12) as u8,
                velocity: 0.8,
            })
            .collect();
        ctl.send(Command::AddMidiClip {
            track,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: 48_000,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    // Numbers that change with the round: the first (on) mostly on, the rest 0..1 (each kind
    // holds them to its ranges).
    let nums = |round: u32, n: usize, salt: usize| -> Vec<f32> {
        (0..n)
            .map(|j| match j {
                0 => (round % 11 != 5) as u32 as f32,
                _ => ((round as usize + salt + 7 * j) % 10) as f32 / 10.0,
            })
            .collect()
    };
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    for round in 0..40 * inst.len().max(6) as u32 {
        if round.is_multiple_of(40) {
            // The next registered instrument, with new numbers.
            let code = inst[(round / 40) as usize % inst.len()];
            for track in 0..tracks {
                ctl.send(Command::SetInstrumentKind {
                    track,
                    kind: Kind::from_index(code as u32),
                })
                .unwrap();
                let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
                floats.copy_from_slice(&nums(round, SYNTH3_FLOATS, track));
                floats[0] = 0.5;
                ctl.send(Command::SetSynth3 {
                    track,
                    kind: code,
                    floats,
                })
                .unwrap();
                // Its parameters' holder, if it has one (or none: the last one's goes).
                let holder = kinds().find(|k| k.params_for == Some(code));
                let device =
                    holder.and_then(|h| ctl.device(h.code, true, &nums(round, h.floats, 3)));
                ctl.send(Command::SetDevice {
                    track,
                    slot: ripple_engine::chain::SLOTS,
                    device,
                })
                .unwrap();
            }
        }
        if round % 4 == 2 {
            // The holder's numbers move (as automation and macros move them).
            let code = inst[(round / 40) as usize % inst.len()];
            if let Some(h) = kinds().find(|k| k.params_for == Some(code)) {
                for track in 0..tracks {
                    let mut v = nums(round, h.floats, track);
                    v[0] = 0.5;
                    ctl.send(Command::SetDeviceParams {
                        track,
                        slot: ripple_engine::chain::SLOTS,
                        params: Box::new(DeviceParams::new(true, &v)),
                    })
                    .unwrap();
                }
            }
        }
        if round.is_multiple_of(4) {
            let fresh = round.is_multiple_of(60);
            for (track, chunk) in chunks.iter().enumerate() {
                for (slot, &(code, n)) in chunk.iter().enumerate() {
                    let v = nums(round, n, slot);
                    if fresh {
                        let device = ctl.device(code, true, &v);
                        assert!(device.is_some(), "kind {code}");
                        ctl.send(Command::SetDevice {
                            track,
                            slot,
                            device,
                        })
                        .unwrap();
                    } else {
                        ctl.send(Command::SetDeviceParams {
                            track,
                            slot,
                            params: Box::new(DeviceParams::new(round % 9 != 4, &v)),
                        })
                        .unwrap();
                    }
                }
                if fresh {
                    let order: Vec<u16> = (0..chunk.len() as u16).collect();
                    ctl.send(Command::SetDeviceOrder {
                        track,
                        order: Order::new(&order),
                    })
                    .unwrap();
                }
            }
        }
        if round % 50 == 3 {
            ctl.send(Command::Play).unwrap();
        }
        if round % 50 == 45 {
            ctl.send(Command::Stop).unwrap();
        }
        let n = [128, 64, 256, 1, 333][round as usize % 5].min(256);
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        ctl.collect();
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

/// M20: the Granulator (a registered instrument that plays a sample, given by
/// `SetInstrumentSample`) playing notes with per-note expression and its settings changing,
/// and the Clipper, Transient Shaper and Tape at settings that reach all their code
/// (oversampling 1x/2x/4x, every curve, lookahead on and off). Replaced samples, and samples
/// sent to an instrument code nothing has, go back to the controller.
#[test]
fn granulator_and_its_effects_never_allocate() {
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::clipper::{self, ClipCurve, ClipperSettings};
    use ripple_engine::kinds::granulator::{self, GranulatorSettings, GRANULATOR_FLOATS};
    use ripple_engine::kinds::tape::{self, TapeSettings};
    use ripple_engine::kinds::transient_shaper::{self, TransientSettings};
    use ripple_engine::sampler::Kind;
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 2,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let sample = |freq: f32| {
        let x: Vec<f32> = (0..24_000)
            .map(|i| (i as f32 * freq * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect();
        Some(Arc::new(Sample::new(x.clone(), x)))
    };
    for track in 0..2 {
        // Armed: live notes and controllers are heard.
        ctl.send(Command::SetTrackArm { track, arm: true }).unwrap();
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentKind {
            track,
            kind: Kind::from_index(granulator::CODE as u32),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentSample {
            track,
            code: granulator::CODE,
            sample: sample(220.0),
        })
        .unwrap();
    }
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    let mut heard = 0;
    for round in 0..300u32 {
        if round.is_multiple_of(30) {
            let g = GranulatorSettings {
                mode: round / 30 % 2,
                density: [20.0, 120.0, 200.0][round as usize / 30 % 3],
                size_ms: [30.0, 200.0, 1000.0][round as usize / 30 % 3],
                spray_ms: 400.0,
                variation: 3.0,
                scan: if round % 60 == 0 { 1.5 } else { -0.5 },
                freeze: round % 90 == 0,
                reverse: 0.3,
                shape: (round / 30 % 5) as f32 / 4.0,
                ..Default::default()
            };
            for track in 0..2 {
                let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
                floats[..GRANULATOR_FLOATS].copy_from_slice(&g.to_floats());
                ctl.send(Command::SetSynth3 {
                    track,
                    kind: granulator::CODE,
                    floats,
                })
                .unwrap();
                // A new sample for the one track (the old goes back), none for a moment on the
                // other, and one to a code nothing has (refused, handed back).
                ctl.send(Command::SetInstrumentSample {
                    track,
                    code: granulator::CODE,
                    sample: if track == 0 || round % 60 == 0 {
                        sample(110.0 + round as f32)
                    } else {
                        None
                    },
                })
                .unwrap();
                ctl.send(Command::SetInstrumentSample {
                    track,
                    code: 250,
                    sample: sample(55.0),
                })
                .unwrap();
            }
            // Track 0's sidechain 0 hears track 1 (the Transient Shaper's key).
            ctl.send(Command::SetSidechainSource {
                track: 0,
                key: 0,
                index: 0,
                source: Some(1),
                tap: ripple_engine::Tap::PostMixer,
            })
            .unwrap();
            ctl.send(Command::SetInstrumentSample {
                track: 99, // no such track: refused, and handed back
                code: granulator::CODE,
                sample: sample(55.0),
            })
            .unwrap();
            // The effects, on both tracks' chains.
            let os = [1, 2, 4][round as usize / 30 % 3];
            let curve = round / 30 % 3;
            let fx: [(u16, Vec<f32>); 3] = [
                (
                    clipper::CODE,
                    ClipperSettings {
                        curve: ClipCurve::from_index(curve),
                        oversample: os,
                        input_db: 18.0,
                        mix: 0.7,
                        // M22: Delta, what the clipping takes away, now and then.
                        delta: round % 90 == 30,
                        ..Default::default()
                    }
                    .to_floats()
                    .to_vec(),
                ),
                (
                    transient_shaper::CODE,
                    // M22: keyed by the other track's sound half the time (its sidechain 0).
                    {
                        let mut v = TransientSettings {
                            attack: 0.8,
                            sustain: -0.5,
                            lookahead: round % 60 == 0,
                            mix: 0.8,
                            ..Default::default()
                        }
                        .to_floats()
                        .to_vec();
                        v.push((round % 60 == 30) as u32 as f32);
                        v
                    },
                ),
                (
                    tape::CODE,
                    TapeSettings {
                        slam_db: 9.0,
                        bump: 1.0,
                        mix: 0.9,
                        ..Default::default()
                    }
                    .to_floats()
                    .to_vec(),
                ),
            ];
            for track in 0..2 {
                for (slot, (code, v)) in fx.iter().enumerate() {
                    let device = ctl.device(*code, true, v);
                    assert!(device.is_some(), "kind {code}");
                    ctl.send(Command::SetDevice {
                        track,
                        slot,
                        device,
                    })
                    .unwrap();
                }
                ctl.send(Command::SetDeviceOrder {
                    track,
                    order: ripple_engine::chain::Order::new(&[0, 1, 2]),
                })
                .unwrap();
            }
        }
        for track in 0..2 {
            let pitch = 48 + (round % 24) as u8;
            ctl.send(Command::NoteOn {
                track,
                pitch,
                velocity: 0.8,
            })
            .unwrap();
            for (kind, value) in [
                (EventKind::NoteBend, (round % 7) as f32 - 3.0),
                (EventKind::NoteSlide, (round % 5) as f32 / 4.0),
                (EventKind::NotePressure, (round % 3) as f32 / 2.0),
                (EventKind::Bend, 0.25),
                (EventKind::Cc, 1.0),
            ] {
                ctl.send(Command::Control {
                    track,
                    kind,
                    number: if kind == EventKind::Cc { 64 } else { pitch },
                    value,
                })
                .unwrap();
            }
            if round % 3 == 0 {
                ctl.send(Command::NoteOff {
                    track,
                    pitch: 48 + ((round + 13) % 24) as u8,
                })
                .unwrap();
            }
            if round % 17 == 0 {
                ctl.send(Command::Control {
                    track,
                    kind: EventKind::Cc,
                    number: 64,
                    value: 0.0,
                })
                .unwrap();
            }
        }
        let n = [128, 64, 256, 1, 333][round as usize % 5].min(256);
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        heard += left[..n].iter().any(|x| x.abs() > 1e-4) as u32;
        ctl.collect();
    }
    assert!(heard > 100, "the Granulator sounded in {heard} blocks");
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

/// The Drum Synth on every voice and model, the Mallet and the Modal Resonator on every body,
/// with their parameters' holders' numbers moved by automation-like changes: the settings each
/// needs to reach all its code (the registry's own loop only reaches some of them).
#[test]
fn drum_synth_mallet_and_modal_resonator_never_allocate() {
    use ripple_engine::chain::{DeviceParams, Order, SLOTS};
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::drum_synth::{self as ds, DrumKind, DrumSettings};
    use ripple_engine::kinds::modal::{
        self as md, BankSettings, MalletSettings, ModalFxSettings, ModalKind,
    };
    use ripple_engine::sampler::Kind;

    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 2,
        clips_per_track: 2,
        queue: 256,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    for track in 0..2 {
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        let notes = (0..32)
            .map(|i| Note {
                start: i * 1500,
                len: 1000 + (i % 3) * 2000,
                pitch: 40 + (i * 5 % 30) as u8,
                velocity: 0.3 + (i % 4) as f32 * 0.2,
            })
            .collect();
        ctl.send(Command::AddMidiClip {
            track,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: 48_000,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
        let (code, holder, n) = if track == 0 {
            (ds::CODE, ds::PARAMS, ds::DRUM_FLOATS)
        } else {
            (md::MALLET_CODE, md::MALLET_PARAMS, md::MALLET_FLOATS)
        };
        ctl.send(Command::SetInstrumentKind {
            track,
            kind: Kind::from_index(code as u32),
        })
        .unwrap();
        let device = ctl.device(holder, true, &vec![0.5; n]);
        ctl.send(Command::SetDevice {
            track,
            slot: SLOTS,
            device,
        })
        .unwrap();
    }
    // The Modal Resonator after the Mallet.
    let device = ctl.device(md::FX_CODE, true, &ModalFxSettings::default().to_floats());
    ctl.send(Command::SetDevice {
        track: 1,
        slot: 0,
        device,
    })
    .unwrap();
    ctl.send(Command::SetDeviceOrder {
        track: 1,
        order: Order::new(&[0]),
    })
    .unwrap();
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let (mut total, mut loud) = (0, 0.0f32);
    for round in 0..14 * 24u32 {
        let r = round as usize;
        if round.is_multiple_of(24) {
            let which = r / 24;
            let drum = DrumSettings {
                model: (which % 2) as u8,
                decay: 0.9,
                a: 0.8,
                b: 0.6,
                c: 0.7,
                ..DrumSettings::for_kind(DrumKind::from_index(which / 2))
            };
            let body = ModalKind::from_index(which % 6);
            let bank = BankSettings {
                kind: body,
                modes: [4, 17, 32, 64][which % 4],
                inharmonicity: (which as f32 / 7.0) - 1.0,
                ..BankSettings::default()
            };
            let mallet = MalletSettings {
                bank,
                noise: (which % 3) as f32 / 2.0,
                sympathetic: (which % 2) as f32 * 0.7,
                ..MalletSettings::default()
            };
            for (track, kind, v) in [
                (0, ds::CODE, drum.to_floats().to_vec()),
                (1, md::MALLET_CODE, mallet.to_floats().to_vec()),
            ] {
                let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
                floats[..v.len()].copy_from_slice(&v);
                ctl.send(Command::SetSynth3 {
                    track,
                    kind,
                    floats,
                })
                .unwrap();
            }
            let fx = ModalFxSettings {
                on: true,
                note: 30.0 + which as f32 * 5.0,
                bank,
                mix: 0.5,
                ..ModalFxSettings::default()
            };
            ctl.send(Command::SetDeviceParams {
                track: 1,
                slot: 0,
                params: Box::new(DeviceParams::new(true, &fx.to_floats())),
            })
            .unwrap();
        }
        if round % 3 == 1 {
            // The holders' numbers move, as automation and macros move them.
            let x = (r % 10) as f32 / 10.0;
            let mut d = [x; ds::DRUM_FLOATS];
            d[0] = (r / 24 / 2) as f32;
            ctl.send(Command::SetDeviceParams {
                track: 0,
                slot: SLOTS,
                params: Box::new(DeviceParams::new(true, &d)),
            })
            .unwrap();
            let mut m = [x; md::MALLET_FLOATS];
            m[0] = (r / 24 % 6) as f32;
            m[7] = 8.0 + x * 50.0;
            ctl.send(Command::SetDeviceParams {
                track: 1,
                slot: SLOTS,
                params: Box::new(DeviceParams::new(true, &m)),
            })
            .unwrap();
        }
        let n = [128, 64, 256, 1, 333][r % 5].min(256);
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        loud = left[..n].iter().fold(loud, |m, x| m.max(x.abs()));
        ctl.collect();
    }
    assert!(loud > 0.01, "it played");
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

#[test]
fn tension_and_split_racks_never_allocate() {
    use ripple_engine::chain::{rack_defaults, DeviceParams, Order, RackLayout, RACK, RACK_FLOATS};
    use ripple_engine::chain::{FLOATS, SPLIT_AT};
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::tension::{BodyKind, Exciter, TensionSettings, CODE};
    use ripple_engine::sampler::Kind;

    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 3,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 16,
        workers: 0,
    });
    // Tension on every track, notes overlapping (more than its voices), with each note's own
    // bend, slide and pressure moving, the wheels and the pedal.
    for track in 0..3 {
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentKind {
            track,
            kind: Kind::named("tension"),
        })
        .unwrap();
        let notes: Vec<Note> = (0..40)
            .map(|i| Note {
                start: i * 1100,
                len: 5000,
                pitch: 30 + (i * 7 % 60) as u8,
                velocity: 0.3 + (i % 7) as f32 / 10.0,
            })
            .collect();
        let mut controls: Vec<Control> = Vec::new();
        for (i, n) in notes.iter().enumerate() {
            for (j, kind) in [
                EventKind::NoteBend,
                EventKind::NoteSlide,
                EventKind::NotePressure,
            ]
            .into_iter()
            .enumerate()
            {
                controls.push(Control {
                    at: n.start + 300 + 200 * j as u64,
                    kind,
                    number: n.pitch,
                    value: if j == 0 { (i % 5) as f32 - 2.0 } else { 0.7 },
                });
            }
        }
        for (at, kind, number, value) in [
            (5_000, EventKind::Bend, 0, 0.5),
            (9_000, EventKind::Cc, 1, 0.8),
            (12_000, EventKind::Cc, 64, 1.0),
            (30_000, EventKind::Cc, 64, 0.0),
            (40_000, EventKind::Cc, 121, 0.0),
        ] {
            controls.push(Control {
                at,
                kind,
                number,
                value,
            });
        }
        controls.sort_by_key(|c| c.at);
        ctl.send(Command::AddMidiClip {
            track,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: 48_000,
                notes: Arc::new(Notes::with_controls(notes, controls)),
            },
        })
        .unwrap();
    }
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    // A split rack on each track: three bands, four, mid and side, a plain rack, and three
    // and four linear-phase bands (their filters made on the control side as the option comes
    // on); each chain a Utility, one chain fewer than bands on track 2.
    let util = [1.0, -3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let splits: [[f32; 6]; 6] = [
        [1.0, 3.0, 200.0, 2000.0, 8000.0, 0.0],
        [1.0, 4.0, 100.0, 600.0, 5000.0, 1.0],
        [2.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        [0.0; 6],
        [1.0, 3.0, 150.0, 1500.0, 8000.0, 1.0],
        [1.0, 4.0, 100.0, 600.0, 5000.0, 0.0],
    ];
    let rack_floats = |round: u32, track: usize| {
        let mut v = [0.0f32; FLOATS];
        rack_defaults(&mut v);
        let s = splits[(round as usize / 30 + track) % 6];
        v[SPLIT_AT..SPLIT_AT + 6].copy_from_slice(&s);
        // The crossovers glide, a band mutes now and then.
        v[SPLIT_AT + 2] *= 1.0 + (round % 13) as f32 / 10.0;
        v[MACROS_AT + 4 * (round as usize % 4) + 2] = (round % 9 == 4) as u32 as f32;
        v
    };
    const MACROS_AT: usize = ripple_engine::chain::MACROS;
    for track in 0..3 {
        let rack = ctl.device(RACK, true, &rack_floats(0, track)[..RACK_FLOATS]);
        ctl.send(Command::SetDevice {
            track,
            slot: 0,
            device: rack,
        })
        .unwrap();
        let chains = if track == 2 { 3 } else { 4 };
        let mut layout = RackLayout {
            count: chains as u8,
            ..Default::default()
        };
        for (c, chain) in layout.chains.iter_mut().take(chains).enumerate() {
            let d = ctl.device(5, true, &util);
            ctl.send(Command::SetDevice {
                track,
                slot: 1 + c,
                device: d,
            })
            .unwrap();
            *chain = Order::new(&[1 + c as u16]);
        }
        ctl.send(Command::SetRackLayout {
            track,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        ctl.send(Command::SetDeviceOrder {
            track,
            order: Order::new(&[0]),
        })
        .unwrap();
    }
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    for round in 0..300u32 {
        if round % 25 == 0 {
            // New settings: each exciter and body in turn, sympathetic strings, vibrato.
            let k = round / 25;
            let s = TensionSettings {
                exciter: Exciter::ALL[k as usize % 3],
                body: BodyKind::ALL[k as usize % 5],
                sympathetic: (k % 2) as f32 * 0.7,
                vib_depth: 30.0,
                vib_delay: 0.0,
                damper: (k % 3) as f32 * 0.5,
                inharmonic: 0.5,
                ..Default::default()
            };
            for track in 0..3 {
                let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
                floats[..s.to_floats().len()].copy_from_slice(&s.to_floats());
                ctl.send(Command::SetSynth3 {
                    track,
                    kind: CODE,
                    floats,
                })
                .unwrap();
            }
        }
        if round % 3 == 0 {
            for track in 0..3 {
                let v = rack_floats(round, track);
                ctl.send(Command::SetDeviceParams {
                    track,
                    slot: 0,
                    params: Box::new(DeviceParams::new(true, &v[..RACK_FLOATS])),
                })
                .unwrap();
            }
        }
        if round % 100 == 2 {
            ctl.send(Command::Play).unwrap();
        }
        if round % 100 == 90 {
            ctl.send(Command::Stop).unwrap();
        }
        let n = [128, 64, 256, 1, 333][round as usize % 5].min(256);
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        ctl.collect();
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

/// Registered instruments are made on the control side the first time a lane asks for one
/// (`SetUnitInstrument`, sent by the controller ahead of `SetInstrumentKind`, `SetSynth3` or
/// `SetInstrumentSample`): a track and a rack chain switch between every kind while notes
/// play, one sent again where one is already (it goes back), one to a lane with no instrument
/// (refused, back), and a chain whose instrument goes and comes back (made again).
#[test]
fn instruments_made_when_first_asked_for_never_allocate() {
    use ripple_engine::instrument::{instruments, Instrument, SYNTH3_FLOATS};
    use ripple_engine::racks;
    use ripple_engine::sampler::Kind;
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 2,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 0,
        returns: RETURNS,
        voices: 4,
        workers: 0,
    });
    let count = instruments().count() as u8;
    let chain = racks::chain_lane(1, 0);
    for track in [0, chain] {
        ctl.send(Command::SetTrackArm { track, arm: true }).unwrap();
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
    }
    let unit = |i: u8| -> Box<dyn Instrument> {
        (instruments().nth(i as usize).unwrap().make)(
            &ripple_engine::instrument::InstrumentCtx::standard(4),
        )
    };
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut total = 0;
    let mut heard = 0;
    for round in 0..240u32 {
        if round.is_multiple_of(20) {
            let i = (round / 20) as u8 % count;
            // Track 0 plays each kind in turn; its settings come first for odd ones.
            if i % 2 == 1 {
                ctl.send(Command::SetSynth3 {
                    track: 0,
                    kind: instruments().nth(i as usize).unwrap().code,
                    floats: Box::new([0.5; SYNTH3_FLOATS]),
                })
                .unwrap();
            }
            ctl.send(Command::SetInstrumentKind {
                track: 0,
                kind: Kind::Unit(i),
            })
            .unwrap();
            ctl.send(Command::SetInstrumentKind {
                track: chain,
                kind: Kind::Unit((i + 1) % count),
            })
            .unwrap();
            // One again where one is (back), one to no such track (refused, back).
            ctl.send(Command::SetUnitInstrument {
                track: 0,
                index: i,
                unit: unit(i),
            })
            .unwrap();
            ctl.send(Command::SetUnitInstrument {
                track: 99,
                index: i,
                unit: unit(i),
            })
            .unwrap();
        }
        if round == 130 {
            // The chain's instrument goes and comes back: its kinds are made again.
            ctl.send(Command::SetInstrument {
                track: chain,
                synth: None,
            })
            .unwrap();
            ctl.send(Command::SetInstrument {
                track: chain,
                synth: Some(SynthSettings::default()),
            })
            .unwrap();
        }
        let pitch = 48 + (round % 12) as u8;
        ctl.send(Command::NoteOn {
            track: 0,
            pitch,
            velocity: 0.9,
        })
        .unwrap();
        if round % 2 == 1 {
            ctl.send(Command::NoteOff {
                track: 0,
                pitch: pitch - 1,
            })
            .unwrap();
        }
        let n = [128, 64, 256, 1][round as usize % 4];
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        heard += left[..n].iter().any(|x| x.abs() > 1e-5) as u32;
        ctl.collect();
    }
    assert!(heard > 60, "the instruments sounded in {heard} blocks");
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

/// Effects round five (M21): Filter Delay, Looper (recording, playing, overdubbing, doubling,
/// halving and clearing at odd speeds), Channel EQ, EQ Three, Dynamic Tube and Auto Shift on an
/// instrument track, a Vocoder with its pitch-tracking carrier, unvoiced detection and Enhance,
/// and a MIDI Shaper in each of its triggers sending a CC and driving the EQ through its map, all
/// taking new settings every few blocks of odd sizes: never an allocation or a free inside
/// `process`.
#[test]
fn effects_round_five_never_allocate() {
    use ripple_engine::chain::{DeviceParams, MacroMap, Order, RackLayout};
    use ripple_engine::kinds::{
        auto_shift, channel_eq, dynamic_tube, eq_three, filter_delay, looper, midi_shaper,
    };
    use ripple_engine::modulators::ShaperSettings;

    let (mut engine, mut ctl) = new(Config {
        max_block: 512,
        tracks: 1,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    ctl.send(Command::SetInstrument {
        track: 0,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    let notes = (0..24)
        .map(|i| Note {
            start: i * 2000,
            len: 1500,
            pitch: 48 + (i % 12) as u8,
            velocity: 0.8,
        })
        .collect();
    ctl.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 48_000,
            notes: Arc::new(Notes::new(notes)),
        },
    })
    .unwrap();
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    let settings = |round: u32| -> [(u16, Vec<f32>); 8] {
        let on = round % 11 != 5;
        let x = (round % 10) as f32 / 10.0;
        let mut fd = filter_delay::FilterDelaySettings {
            on,
            dry: x,
            ..Default::default()
        };
        for (k, l) in fd.lines.iter_mut().enumerate() {
            l.on = !(round + k as u32).is_multiple_of(3);
            l.sync = round.is_multiple_of(2);
            l.sixteenths = 1.0 + (round % 16) as f32;
            l.ms = 1.0 + 2999.0 * x;
            l.feedback = 0.95 * x;
            l.freq = 50.0 + 17_000.0 * x;
        }
        let mut shape = ShaperSettings {
            on,
            sync: round.is_multiple_of(2),
            beats: 0.25,
            hz: 8.0,
            amount: x,
            smooth: x,
            ..ShaperSettings::default()
        };
        shape.count = 2 + (round % 3) as usize;
        [
            (filter_delay::CODE, fd.to_floats().to_vec()),
            (
                looper::CODE,
                looper::LooperSettings {
                    on,
                    // Record, play, overdub, stop, in turn, with the odd edit between.
                    state: looper::State::from_index(
                        [1, 1, 2, 3, 3, 2, 0, 1][(round / 7) as usize % 8],
                    ),
                    bars: [0, 1, 0, 2][(round / 20) as usize % 4],
                    quantize: round / 30 % 3,
                    feedback: x,
                    speed: 24.0 * x - 12.0,
                    reverse: round % 13 < 4,
                    monitor: [
                        looper::Monitor::Always,
                        looper::Monitor::Never,
                        looper::Monitor::Recording,
                    ][(round % 3) as usize],
                    clear: (round / 90) as f32,
                    double: (round / 25) as f32,
                    half: (round / 37) as f32,
                    output_db: -12.0 * x,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                channel_eq::CODE,
                channel_eq::ChannelEqSettings {
                    on,
                    high_pass: round.is_multiple_of(2),
                    low_db: 30.0 * x - 15.0,
                    mid_db: 12.0 - 24.0 * x,
                    mid_freq: 120.0 + 7000.0 * x,
                    high_db: 30.0 * x - 15.0,
                    output_db: 6.0 * x,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                eq_three::CODE,
                eq_three::EqThreeSettings {
                    on,
                    low_db: -70.0 + 76.0 * x,
                    mid_db: 6.0 - 76.0 * x,
                    high_db: 6.0 * x,
                    freq_low: 50.0 + 1000.0 * x,
                    freq_high: 200.0 + 10_000.0 * x,
                    mid_on: round % 4 != 1,
                    slope48: round % 6 < 3,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                dynamic_tube::CODE,
                dynamic_tube::TubeSettings {
                    on,
                    drive_db: 36.0 * x,
                    tube: dynamic_tube::TubeKind::from_index(round % 3),
                    bias: x,
                    envelope: 6.0 * x - 3.0,
                    tone: 2.0 * x - 1.0,
                    mix: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                auto_shift::CODE,
                auto_shift::AutoShiftSettings {
                    on,
                    root: round % 12,
                    scale: round % 12,
                    retune_ms: 400.0 * x,
                    amount: x,
                    semis: (round % 25) as f32 - 12.0,
                    vibrato: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                vocoder::CODE,
                vocoder::vocoder_floats(
                    &VocoderSettings {
                        on,
                        carrier: [Carrier::Tracking, Carrier::Noise, Carrier::Saw]
                            [(round % 3) as usize],
                        bands: 8 + round % 33,
                        unvoiced: x,
                        sensitivity: 1.0 - x,
                        enhance: round % 4 < 2,
                        track_low: 60.0 + 100.0 * x,
                        ..Default::default()
                    },
                    None,
                )
                .to_vec(),
            ),
            (
                midi_shaper::CODE,
                midi_shaper::MidiShaperSettings {
                    shape,
                    trigger: [
                        midi_shaper::Trigger::Free,
                        midi_shaper::Trigger::Retrigger,
                        midi_shaper::Trigger::OneShot,
                    ][(round / 3) as usize % 3],
                    cc: [0, 1, 74][(round % 3) as usize],
                }
                .to_floats()
                .to_vec(),
            ),
        ]
    };
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    for round in 0..900u32 {
        if round.is_multiple_of(3) {
            let fresh = round.is_multiple_of(150);
            for (slot, (code, v)) in settings(round).iter().enumerate() {
                if fresh {
                    let device = ctl.device(*code, true, v);
                    assert!(device.is_some(), "kind {code}");
                    ctl.send(Command::SetDevice {
                        track: 0,
                        slot,
                        device,
                    })
                    .unwrap();
                } else {
                    ctl.send(Command::SetDeviceParams {
                        track: 0,
                        slot,
                        params: Box::new(DeviceParams::new(round % 9 != 4, v)),
                    })
                    .unwrap();
                }
            }
            if fresh {
                ctl.send(Command::SetDeviceOrder {
                    track: 0,
                    order: Order::new(&[7, 0, 1, 2, 3, 4, 5, 6]),
                })
                .unwrap();
                // The MIDI Shaper moves the Channel EQ's mid gain and the EQ Three's low gain.
                let mut maps = RackLayout::default();
                maps.maps[0] = MacroMap {
                    macro_index: 0,
                    target: 2,
                    param: 3,
                    min: -12.0,
                    max: 12.0,
                    log: false,
                    ..MacroMap::default()
                };
                maps.maps[1] = MacroMap {
                    macro_index: 0,
                    target: 3,
                    param: 1,
                    min: -70.0,
                    max: 6.0,
                    log: false,
                    ..MacroMap::default()
                };
                maps.map_count = 2;
                ctl.send(Command::SetRackLayout {
                    track: 0,
                    slot: 7,
                    layout: Box::new(maps),
                })
                .unwrap();
            }
        }
        if round % 100 == 10 {
            ctl.send(Command::Play).unwrap();
        }
        if round % 100 == 95 {
            ctl.send(Command::Stop).unwrap();
        }
        let n = [128, 64, 512, 1, 333][round as usize % 5];
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        ctl.collect();
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

/// The CPU meters (M21): every device, rack, plug-in insert, instrument, track, the master and
/// the engine timed on every block, and the control side's look at them (which the browser
/// makes on its audio thread) touch the allocator neither.
#[test]
fn cpu_meters_never_allocate() {
    use ripple_engine::chain::{self, Order, RackLayout, RACK, RACK_FLOATS};
    use ripple_engine::cpu::Meters;
    let (mut engine, mut ctl) = new(Config {
        max_block: 128,
        tracks: 4,
        clips_per_track: 4,
        ..Config::default()
    });
    let utility = chain::kind_named("utility").unwrap().code;
    let put =
        |ctl: &mut ripple_engine::Controller, track: usize, slot: usize, code: u16, v: &[f32]| {
            let device = ctl.device(code, true, v);
            ctl.send(Command::SetDevice {
                track,
                slot,
                device,
            })
            .unwrap();
        };
    ctl.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(
            1,
            0,
            Arc::new(Sample::new(vec![0.1; 48_000], vec![0.1; 48_000])),
        ),
    })
    .unwrap();
    put(&mut ctl, 0, 0, utility, &[]);
    put(&mut ctl, 0, 1, RACK, &[0.5; RACK_FLOATS]);
    put(&mut ctl, 0, 2, utility, &[]);
    let mut layout = RackLayout {
        count: 1,
        ..Default::default()
    };
    layout.chains[0] = Order::new(&[2, ripple_engine::chain::INSERT_BASE]);
    ctl.send(Command::SetRackLayout {
        track: 0,
        slot: 1,
        layout: Box::new(layout),
    })
    .unwrap();
    ctl.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(Plug(0, 0))),
    })
    .unwrap();
    ctl.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0, 1]),
    })
    .unwrap();
    ctl.send(Command::SetInstrument {
        track: 1,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    ctl.send(Command::SetTrackArm {
        track: 1,
        arm: true,
    })
    .unwrap();
    ctl.send(Command::NoteOn {
        track: 1,
        pitch: 60,
        velocity: 1.0,
    })
    .unwrap();
    put(&mut ctl, ripple_engine::MASTER_TRACK, 0, utility, &[]);
    ctl.send(Command::SetDeviceOrder {
        track: ripple_engine::MASTER_TRACK,
        order: Order::new(&[0]),
    })
    .unwrap();
    ctl.send(Command::Play).unwrap();
    let mut meters = Meters::new(ctl.status());
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    engine.process(&mut l, &mut r); // the commands' first block
    for lane in [
        Some(0),
        Some(ripple_engine::MASTER_TRACK),
        Some(RETURN_LANE),
        None,
    ] {
        meters.watch(ctl.status(), lane);
        let (_, calls) = watched(|| {
            for _ in 0..32 {
                engine.process(&mut l, &mut r);
                meters.update(ctl.status());
            }
        });
        assert_eq!(calls, 0, "watching {lane:?}");
    }
    assert!(meters.load() > 0.0);
    // The rack, the utility in its chain, and the plug-in in its chain have readings.
    meters.watch(ctl.status(), Some(0));
    for _ in 0..160 {
        engine.process(&mut l, &mut r);
        meters.update(ctl.status());
    }
    let row = meters.row();
    use ripple_engine::cpu;
    for at in [
        cpu::device(0),
        cpu::device(1),
        cpu::device(2),
        cpu::insert(0),
    ] {
        assert!(row[at] > 0.0, "{at}: {row:?}");
    }
    assert!(meters.instrument(1, ctl.status()) > 0.0);
}

/// M21: Looplet (a registered instrument playing a sample with four heads, tape and grains,
/// forwards and backwards, its loops anywhere, through the end of the sample too) with its
/// settings and its sample changing while notes play, Collision in series and parallel, and Meld
/// through every engine.
#[test]
fn looplet_collision_and_meld_never_allocate() {
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::collision::{self, CollisionSettings, COLLISION_FLOATS};
    use ripple_engine::kinds::looplet::{self, LoopletSettings, LOOPLET_FLOATS};
    use ripple_engine::kinds::meld::{self, Engine, MeldSettings, MELD_FLOATS};
    use ripple_engine::sampler::Kind;
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 3,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let sample = |freq: f32| {
        let x: Vec<f32> = (0..24_000)
            .map(|i| (i as f32 * freq * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect();
        Some(Arc::new(Sample::new(x.clone(), x)))
    };
    // Track 0 plays Looplet, track 1 Collision, track 2 Meld.
    for (track, code) in [(0, looplet::CODE), (1, collision::CODE), (2, meld::CODE)] {
        ctl.send(Command::SetTrackArm { track, arm: true }).unwrap();
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentKind {
            track,
            kind: Kind::from_index(code as u32),
        })
        .unwrap();
    }
    ctl.send(Command::SetInstrumentSample {
        track: 0,
        code: looplet::CODE,
        sample: sample(220.0),
    })
    .unwrap();
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    let mut heard = 0;
    for round in 0..300u32 {
        if round.is_multiple_of(30) {
            let k = round as usize / 30;
            let mut l = LoopletSettings {
                grain_ms: [10.0, 80.0, 500.0][k % 3],
                ..Default::default()
            };
            for (i, h) in l.heads.iter_mut().enumerate() {
                h.on = true;
                h.grain = (i + k).is_multiple_of(2);
                h.reverse = (i + k).is_multiple_of(3);
                h.start = [0.0, 0.9, 0.5, 0.99][(i + k) % 4];
                h.length = [1.0, 0.5, 0.001, 0.2][(i + k) % 4];
                h.speed = [0.0, 0.5, 1.0, 4.0][(i + k) % 4];
                h.pitch = [-24.0, 0.0, 7.0, 24.0][(i + k) % 4];
                // M25: ping-pong heads, turning at once or slowly.
                h.pingpong = (i + k) % 4 < 2;
            }
            // M25: the tape motor spinning up, stopping and turning, or off.
            l.spin_ms = [0.0, 30.0, 400.0][k % 3];
            l.stop_ms = [0.0, 50.0, 2000.0][(k + 1) % 3];
            l.turn_ms = [0.0, 20.0, 600.0][(k + 2) % 3];
            let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
            floats[..LOOPLET_FLOATS].copy_from_slice(&l.to_floats());
            ctl.send(Command::SetSynth3 {
                track: 0,
                kind: looplet::CODE,
                floats,
            })
            .unwrap();
            // A new sample now and then (the old goes back), none for a moment.
            ctl.send(Command::SetInstrumentSample {
                track: 0,
                code: looplet::CODE,
                sample: if k % 4 == 3 {
                    None
                } else {
                    sample(110.0 + round as f32)
                },
            })
            .unwrap();
            let c = CollisionSettings {
                series: k % 2 == 1,
                mix: (k % 3) as f32 / 2.0,
                noise: 0.5,
                tune_b: 7.0,
                ..Default::default()
            };
            let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
            floats[..COLLISION_FLOATS].copy_from_slice(&c.to_floats());
            ctl.send(Command::SetSynth3 {
                track: 1,
                kind: collision::CODE,
                floats,
            })
            .unwrap();
            // Meld through every engine pair, the filter swept.
            let mut m = MeldSettings {
                cutoff: [20.0, 800.0, 20_000.0][k % 3],
                resonance: (k % 4) as f32 / 3.0,
                filter_env: [-8.0, 0.0, 8.0][k % 3],
                ..Default::default()
            };
            m.osc[0].engine = Engine::from_index(k % 5);
            m.osc[1].engine = Engine::from_index((k + 2) % 5);
            m.osc[1].tune = 24.0;
            let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
            floats[..MELD_FLOATS].copy_from_slice(&m.to_floats());
            ctl.send(Command::SetSynth3 {
                track: 2,
                kind: meld::CODE,
                floats,
            })
            .unwrap();
        }
        for track in 0..3 {
            let pitch = 48 + (round % 24) as u8;
            ctl.send(Command::NoteOn {
                track,
                pitch,
                velocity: 0.8,
            })
            .unwrap();
            for (kind, value) in [(EventKind::Bend, 0.25), (EventKind::Cc, 1.0)] {
                ctl.send(Command::Control {
                    track,
                    kind,
                    number: 64,
                    value,
                })
                .unwrap();
            }
            if round % 3 == 0 {
                ctl.send(Command::NoteOff {
                    track,
                    pitch: 48 + ((round + 13) % 24) as u8,
                })
                .unwrap();
            }
            if round % 17 == 0 {
                ctl.send(Command::Control {
                    track,
                    kind: EventKind::Cc,
                    number: 64,
                    value: 0.0,
                })
                .unwrap();
            }
        }
        let n = [128, 64, 256, 1, 333][round as usize % 5].min(256);
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        heard += left[..n].iter().any(|x| x.abs() > 1e-4) as u32;
        ctl.collect();
    }
    assert_eq!(
        total, 0,
        "Looplet, Collision or Meld allocated on the audio thread"
    );
    assert!(heard > 100, "they played ({heard} blocks)");
}

/// Patches whose objects only run perform routines and pass numbers on ([`*~`], `[osc~]`,
/// `[mtof]`, `[+]`): what the patch devices do on the audio thread is Pd's ticks and the
/// parameters and MIDI they send in, none of which allocates. Pd's own allocator calls are
/// counted too (ripple_pd::allocations, per thread).
#[test]
fn patches_never_allocate() {
    use ripple_engine::chain::{DeviceParams, Order, SLOTS};
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::{pd_effect, pd_instrument, pd_midi};
    use ripple_engine::sampler::Kind;
    use ripple_pd::patch::hash_floats;
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 2,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let gain = hash_floats(ripple_pd::register(pd_effect::GAIN_PATCH));
    let shift = hash_floats(ripple_pd::register(pd_midi::SHIFT_PATCH));
    let sine = hash_floats(ripple_pd::register(pd_instrument::SINE_PATCH));
    let device = |h: [f32; 4], share: f32| {
        let mut v = vec![0.0; pd_effect::FLOATS];
        v[0] = 1.0;
        v[1..5].copy_from_slice(&h);
        v[5] = share;
        v
    };
    // Track 0: the Patch Instrument, its holder automated, a Patch MIDI Effect before it and a
    // Patch Effect after it. Track 1: the synth with two Patch Effects.
    ctl.send(Command::SetInstrument {
        track: 0,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    ctl.send(Command::SetInstrument {
        track: 1,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    ctl.send(Command::SetInstrumentKind {
        track: 0,
        kind: Kind::named("pdInstrument"),
    })
    .unwrap();
    let synth3 = |share: f32| {
        let mut f = Box::new([0.0f32; SYNTH3_FLOATS]);
        f[..4].copy_from_slice(&sine);
        f[4] = share;
        f
    };
    ctl.send(Command::SetSynth3 {
        track: 0,
        kind: pd_instrument::CODE,
        floats: synth3(0.5),
    })
    .unwrap();
    for (track, slot, code, v) in [
        (0, 0, pd_midi::CODE, device(shift, 0.5)),
        (0, 1, pd_effect::CODE, device(gain, 0.5)),
        (1, 0, pd_effect::CODE, device(gain, 0.4)),
        (1, 1, pd_effect::CODE, device(gain, 0.6)),
    ] {
        let d = ctl.device(code, true, &v);
        ctl.send(Command::SetDevice {
            track,
            slot,
            device: d,
        })
        .unwrap();
    }
    let holder = ctl.device(
        pd_instrument::PARAMS,
        true,
        &synth3(0.5)[..pd_instrument::FLOATS],
    );
    ctl.send(Command::SetDevice {
        track: 0,
        slot: SLOTS,
        device: holder,
    })
    .unwrap();
    for (track, entries) in [(0, [0u16, 1]), (1, [0, 1])] {
        ctl.send(Command::SetDeviceOrder {
            track,
            order: Order::new(&entries),
        })
        .unwrap();
    }
    for track in 0..2 {
        ctl.send(Command::AddMidiClip {
            track,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: 48_000,
                notes: Arc::new(Notes::new(
                    (0..24)
                        .map(|i| Note {
                            start: i * 2000,
                            len: 1500,
                            pitch: 48 + (i % 12) as u8,
                            velocity: 0.8,
                        })
                        .collect(),
                )),
            },
        })
        .unwrap();
    }
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    ctl.send(Command::SetAutomation {
        track: 1,
        param: Param::Unit { slot: 1, index: 5 },
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (48_000, 1.0)]))),
    })
    .unwrap();
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let (mut total, mut pd_total, mut heard) = (0, 0, 0);
    for round in 0..400u32 {
        let share = (round % 10) as f32 / 10.0;
        if round.is_multiple_of(7) {
            // New parameter values from the page, the instrument's through its settings and
            // its holder.
            ctl.send(Command::SetDeviceParams {
                track: 0,
                slot: 1,
                params: Box::new(DeviceParams::new(true, &device(gain, share))),
            })
            .unwrap();
            ctl.send(Command::SetDeviceParams {
                track: 0,
                slot: 0,
                params: Box::new(DeviceParams::new(true, &device(shift, share))),
            })
            .unwrap();
            ctl.send(Command::SetSynth3 {
                track: 0,
                kind: pd_instrument::CODE,
                floats: synth3(share),
            })
            .unwrap();
        }
        if round % 50 == 25 {
            // Another patch for an effect (its loaded patch arrives ahead and the old one goes
            // back), and back again.
            let h = if round % 100 == 25 { sine } else { gain };
            ctl.send(Command::SetDeviceParams {
                track: 1,
                slot: 0,
                params: Box::new(DeviceParams::new(true, &device(h, 0.5))),
            })
            .unwrap();
        }
        if round % 40 == 39 {
            ctl.send(Command::Control {
                track: 0,
                kind: EventKind::Bend,
                number: 0,
                value: 0.5,
            })
            .unwrap();
        }
        let n = [128, 64, 256, 1, 333][round as usize % 5].min(256);
        let pd_before = ripple_pd::allocations();
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        pd_total += ripple_pd::allocations() - pd_before;
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        heard += left[..n].iter().any(|x| x.abs() > 1e-4) as u32;
        ctl.collect();
    }
    assert_eq!(total, 0, "a patch device allocated on the audio thread");
    assert_eq!(pd_total, 0, "Pd allocated on the audio thread");
    assert!(heard > 200, "they played ({heard} blocks)");
}

/// Effects round six (M22): Overdrive, Align Delay, Spectral Blur, Re-Enveloper, Pitch Hack,
/// Gated Delay, Color Limiter and PitchLoop89; the Chorus's Vibrato and the Phaser's Flanger
/// and Doubler; Auto Shift with its MIDI sidechain and formants, on the instrument track and on
/// an audio track hearing it through MIDI From; and the MIDI effects CC Control, Pitch, Note
/// Echo, MPE Control, Expression Control and Envelope MIDI (the modulators driving the Overdrive
/// through their maps), all taking new settings every few blocks of odd sizes, the transport
/// starting and stopping: never an allocation or a free inside `process`.
#[test]
fn effects_round_six_never_allocate() {
    use ripple_engine::chain::{DeviceParams, MacroMap, Order, RackLayout};
    use ripple_engine::kinds::{
        align_delay, auto_shift, cc_control, color_limiter, envelope_midi, expression_control,
        gated_delay, midi_pitch, mpe_control, note_echo, overdrive, pitch_hack, pitch_loop,
        re_enveloper, spectral_blur,
    };

    let (mut engine, mut ctl) = new(Config {
        max_block: 512,
        tracks: 2,
        clips_per_track: 2,
        queue: 2048,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    ctl.send(Command::SetInstrument {
        track: 0,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    let notes = (0..24)
        .map(|i| Note {
            start: i * 2000,
            len: 1500,
            pitch: 48 + (i % 12) as u8,
            velocity: 0.8,
        })
        .collect();
    ctl.send(Command::AddMidiClip {
        track: 0,
        clip: MidiClip {
            id: 1,
            start: 0,
            len: 48_000,
            notes: Arc::new(Notes::new(notes)),
        },
    })
    .unwrap();
    // Track 1 plays a tone and hears track 0's notes (Auto Shift's MIDI sidechain).
    ctl.send(Command::AddClip {
        track: 1,
        clip: Clip::whole(
            1,
            0,
            Arc::new(Sample::new(
                (0..48_000).map(|i| 0.3 * (i as f32 * 0.06).sin()).collect(),
                (0..48_000).map(|i| 0.3 * (i as f32 * 0.06).sin()).collect(),
            )),
        ),
    })
    .unwrap();
    ctl.send(Command::SetMidiFrom {
        track: 1,
        from: Some(0),
    })
    .unwrap();
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    let settings = |round: u32| -> Vec<(u16, Vec<f32>)> {
        let on = round % 11 != 5;
        let x = (round % 10) as f32 / 10.0;
        let flag = |k: u32| round.is_multiple_of(k);
        let mut cc = cc_control::CcSettings {
            on,
            modwheel: x,
            bend: 2.0 * x - 1.0,
            sustain: flag(2),
            ..Default::default()
        };
        cc.slots[(round % 8) as usize] = ((round % 127) as u8 + 1, x);
        vec![
            (
                overdrive::CODE,
                overdrive::OverdriveSettings {
                    on,
                    drive: x,
                    freq: 50.0 + 19_000.0 * x,
                    width: 0.5 + 8.0 * x,
                    dynamics: x,
                    tone: x,
                    mix: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                align_delay::CODE,
                align_delay::AlignSettings {
                    on,
                    mode: [
                        align_delay::AlignMode::Time,
                        align_delay::AlignMode::Samples,
                        align_delay::AlignMode::Distance,
                    ][(round % 3) as usize],
                    link: flag(4),
                    left_ms: 1000.0 * x,
                    right_ms: 3.0,
                    left_samples: 48_000.0 * x,
                    right_samples: 0.5,
                    left_dist: 300.0 * x,
                    right_dist: 1.0,
                    celsius: 70.0 * x - 20.0,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                spectral_blur::CODE,
                spectral_blur::BlurSettings {
                    on,
                    low: 20.0 + 5000.0 * x,
                    high: 20_000.0 * x,
                    halo: x,
                    residual: x,
                    freeze: round % 7 < 2,
                    mix: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                re_enveloper::CODE,
                re_enveloper::ReEnvSettings {
                    on,
                    low: 30.0 + 1900.0 * x,
                    high: 100.0 + 15_000.0 * x,
                    amount: [2.0 * x - 1.0, 1.0 - 2.0 * x, x],
                    attack_ms: 0.1 + 100.0 * x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                pitch_hack::CODE,
                pitch_hack::PitchHackSettings {
                    on,
                    sync: flag(2),
                    beats: 0.03 + 3.9 * x,
                    ms: 10.0 + 1990.0 * x,
                    transpose: 72.0 * x - 36.0,
                    interval: 24.0 - 48.0 * x,
                    random: x,
                    reverse: 1.0 - x,
                    feedback: 0.95 * x,
                    mix: x,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                gated_delay::CODE,
                gated_delay::GatedSettings {
                    on,
                    sync: flag(2),
                    beats: 0.02 + 7.9 * x,
                    ms: 1.0 + 2400.0 * x,
                    feedback: 0.95 * x,
                    steps: 1 + round % 16,
                    rate: 0.04 + 3.9 * x,
                    pattern: round * 2654 % 65_536,
                    fade_ms: 0.5 + 49.0 * x,
                    mix: x,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                color_limiter::CODE,
                color_limiter::ColorLimiterSettings {
                    on,
                    gain_db: 24.0 * x,
                    ceiling_db: -24.0 * x,
                    release_ms: 1.0 + 999.0 * x,
                    lookahead: round % 3,
                    saturation: x,
                    color: 2.0 * x - 1.0,
                    mix: x,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                pitch_loop::CODE,
                pitch_loop::PitchLoopSettings {
                    on,
                    sync: flag(2),
                    beats: [0.04 + 3.9 * x, 0.5],
                    ms: [5.0 + 1995.0 * x, 30.0],
                    pitch: [48.0 * x - 24.0, 24.0 - 48.0 * x],
                    feedback: [0.98 * x, 0.5],
                    cross: 0.9 * x,
                    flutter: x,
                    lofi: x,
                    freeze: round % 13 < 3,
                    window_ms: 20.0 + 180.0 * x,
                    mix: x,
                }
                .to_floats()
                .to_vec(),
            ),
            // Chorus: on, ensemble, rate, depth, feedback, mix, vibrato.
            (
                9,
                vec![
                    on as u32 as f32,
                    flag(3) as u32 as f32,
                    0.1 + 10.0 * x,
                    x,
                    0.9 * x,
                    x,
                    flag(2) as u32 as f32,
                ],
            ),
            // Phaser: on, poles, freq, rate, sync, beats, depth, feedback, mix, mode, time.
            (
                10,
                vec![
                    on as u32 as f32,
                    4.0,
                    800.0,
                    5.0 * x,
                    (round % 2) as f32,
                    1.0,
                    x,
                    0.9 * x,
                    x,
                    (round % 3) as f32,
                    0.1 + 39.9 * x,
                ],
            ),
            (
                auto_shift::CODE,
                auto_shift::AutoShiftSettings {
                    on,
                    midi: flag(2),
                    formant: 24.0 * x - 12.0,
                    keep: flag(3),
                    semis: (round % 25) as f32 - 12.0,
                    mix: x,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (cc_control::CODE, cc.to_floats().to_vec()),
            (
                midi_pitch::CODE,
                midi_pitch::PitchSettings {
                    on,
                    pitch: (round % 97) as i32 - 48,
                    lowest: (round % 60) as u8,
                    range: (round % 40) as u8,
                    mode: [
                        midi_pitch::RangeMode::Block,
                        midi_pitch::RangeMode::Fold,
                        midi_pitch::RangeMode::Limit,
                    ][(round % 3) as usize],
                }
                .to_floats()
                .to_vec(),
            ),
            (
                note_echo::CODE,
                note_echo::EchoSettings {
                    on,
                    sync: flag(2),
                    beats: 0.04 + x,
                    ms: 1.0 + 300.0 * x,
                    feedback: x,
                    pitch: (round % 49) as i32 - 24,
                    repeats: 1 + round % 16,
                    thru: flag(3),
                    floor: 0.1 * x,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                mpe_control::CODE,
                mpe_control::MpeSettings {
                    on,
                    press_curve: 2.0 * x - 1.0,
                    slide_max: x,
                    bend: 4.0 * x - 2.0,
                    smooth_ms: 100.0 * x,
                    cc: (round % 3) as u8 * 30,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                expression_control::CODE,
                expression_control::ExprSettings {
                    on,
                    source: expression_control::Source::from_index((round % 9) as i32),
                    curve: 2.0 * x - 1.0,
                    min: x,
                    max: 1.0 - x,
                    smooth_ms: 50.0 * x,
                    cc: (round % 2) as u8 * 7,
                }
                .to_floats()
                .to_vec(),
            ),
            (
                envelope_midi::CODE,
                envelope_midi::EnvSettings {
                    on,
                    attack_ms: 50.0 * x,
                    decay_ms: 1.0 + 200.0 * x,
                    sustain: x,
                    release_ms: 1.0 + 300.0 * x,
                    velocity: x,
                    retrigger: flag(2),
                    cc: (round % 2) as u8 * 74,
                }
                .to_floats()
                .to_vec(),
            ),
        ]
    };
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    for round in 0..900u32 {
        if round.is_multiple_of(3) {
            let fresh = round.is_multiple_of(150);
            let all = settings(round);
            for (slot, (code, v)) in all.iter().enumerate() {
                if fresh {
                    let device = ctl.device(*code, true, v);
                    assert!(device.is_some(), "kind {code}");
                    ctl.send(Command::SetDevice {
                        track: 0,
                        slot,
                        device,
                    })
                    .unwrap();
                } else {
                    ctl.send(Command::SetDeviceParams {
                        track: 0,
                        slot,
                        params: Box::new(DeviceParams::new(round % 9 != 4, v)),
                    })
                    .unwrap();
                }
            }
            // Auto Shift on the audio track, hearing track 0's notes.
            let (code, v) = &all[10];
            if fresh {
                let device = ctl.device(*code, true, v);
                ctl.send(Command::SetDevice {
                    track: 1,
                    slot: 0,
                    device,
                })
                .unwrap();
                ctl.send(Command::SetDeviceOrder {
                    track: 1,
                    order: Order::new(&[0]),
                })
                .unwrap();
            } else {
                ctl.send(Command::SetDeviceParams {
                    track: 1,
                    slot: 0,
                    params: Box::new(DeviceParams::new(true, v)),
                })
                .unwrap();
            }
            if fresh {
                let order: Vec<u16> = (11..all.len() as u16).chain(0..11).collect();
                ctl.send(Command::SetDeviceOrder {
                    track: 0,
                    order: Order::new(&order),
                })
                .unwrap();
                // Each modulator moves the Overdrive's drive.
                for slot in [14usize, 15, 16] {
                    let mut maps = RackLayout::default();
                    maps.maps[0] = MacroMap {
                        macro_index: 0,
                        target: 0,
                        param: 3,
                        min: 0.0,
                        max: 1.0,
                        log: false,
                        ..MacroMap::default()
                    };
                    maps.map_count = 1;
                    ctl.send(Command::SetRackLayout {
                        track: 0,
                        slot,
                        layout: Box::new(maps),
                    })
                    .unwrap();
                }
            }
        }
        if round % 100 == 10 {
            ctl.send(Command::Play).unwrap();
        }
        if round % 100 == 95 {
            ctl.send(Command::Stop).unwrap();
        }
        let n = [128, 64, 512, 1, 333][round as usize % 5];
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        ctl.collect();
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    drop(engine);
}

/// M22 (workstream 8): Meld through all seventeen engines, in and out of key, its matrix moved by
/// MPE (each note's pressure, slide and bend), the channel's pressure and CC 74; the Drum Synth
/// through all 42 models (M25: rimshot and FX, the new models, the wheel and MPE); Poli in each chorus mode, poly and mono; Bass sliding legato and not.
#[test]
fn instruments_m22_never_allocate() {
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::bass::{self, BassSettings, BASS_FLOATS};
    use ripple_engine::kinds::drum_synth::{self as ds, DrumKind, DrumSettings, DRUM_FLOATS};
    use ripple_engine::kinds::meld::{
        self, Engine, MeldSettings, Mod, Scale, Source, Target, MELD_FLOATS,
    };
    use ripple_engine::kinds::poli::{self, PoliSettings, POLI_FLOATS};
    use ripple_engine::sampler::Kind;
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 4,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let codes = [meld::CODE, ds::CODE, poli::CODE, bass::CODE];
    for (track, code) in codes.into_iter().enumerate() {
        ctl.send(Command::SetTrackArm { track, arm: true }).unwrap();
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        ctl.send(Command::SetInstrumentKind {
            track,
            kind: Kind::from_index(code as u32),
        })
        .unwrap();
    }
    let engines: Vec<(DrumKind, u8)> = DrumKind::engines().collect();
    let send = |ctl: &mut ripple_engine::Controller, track: usize, kind: u8, v: &[f32]| {
        let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
        floats[..v.len()].copy_from_slice(v);
        ctl.send(Command::SetSynth3 {
            track,
            kind,
            floats,
        })
        .unwrap();
    };
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut total = 0;
    let mut heard = 0;
    for round in 0..528u32 {
        if round.is_multiple_of(12) {
            let k = round as usize / 12;
            let mut m = MeldSettings {
                cutoff: [20.0, 800.0, 20_000.0][k % 3],
                resonance: (k % 4) as f32 / 3.0,
                scale: Scale {
                    on: k % 2 == 1,
                    root: (k % 12) as u8,
                    mode: (k % 14) as u8,
                },
                lfo_rate: [0.1, 8.0, 40.0][k % 3],
                ..Default::default()
            };
            m.osc[0].engine = Engine::from_index(k % 17);
            m.osc[1].engine = Engine::from_index((k + 7) % 17);
            m.osc[0].macro1 = (k % 5) as f32 / 4.0;
            m.osc[1].macro2 = ((k + 2) % 5) as f32 / 4.0;
            for (i, slot) in m.mods.iter_mut().enumerate() {
                *slot = Mod {
                    source: Source::from_index((k + i) % 10),
                    target: Target::from_index((k + 3 * i) % 12),
                    amount: [1.0, -1.0, 0.5][(k + i) % 3],
                };
            }
            debug_assert_eq!(m.to_floats().len(), MELD_FLOATS);
            send(&mut ctl, 0, meld::CODE, &m.to_floats());
            let (kind, model) = engines[k % engines.len()];
            let d = DrumSettings {
                model,
                decay: (k % 3) as f32 / 2.0,
                ..DrumSettings::for_kind(kind)
            };
            debug_assert_eq!(d.to_floats().len(), DRUM_FLOATS);
            send(&mut ctl, 1, ds::CODE, &d.to_floats());
            let p = PoliSettings {
                chorus: (k % 4) as u8,
                mono: k % 3 == 2,
                glide_ms: [0.0, 100.0][k % 2],
                detune: [0.0, 20.0][(k / 2) % 2],
                hpf: [0.0, 0.5][k % 2],
                gate: k.is_multiple_of(5),
                pwm: 0.7,
                pulse: 0.5,
                noise: 0.1,
                ..Default::default()
            };
            debug_assert_eq!(p.to_floats().len(), POLI_FLOATS);
            send(&mut ctl, 2, poli::CODE, &p.to_floats());
            let b = BassSettings {
                legato: k.is_multiple_of(2),
                glide_ms: [0.0, 80.0][(k / 2) % 2],
                resonance: (k % 4) as f32 / 3.0,
                osc2: 0.5,
                noise: 0.1,
                ..Default::default()
            };
            debug_assert_eq!(b.to_floats().len(), BASS_FLOATS);
            send(&mut ctl, 3, bass::CODE, &b.to_floats());
        }
        for track in 0..4 {
            let pitch = 36 + (round % 30) as u8;
            ctl.send(Command::NoteOn {
                track,
                pitch,
                velocity: [0.5, 0.95][round as usize % 2],
            })
            .unwrap();
            for (kind, number, value) in [
                (EventKind::NotePressure, pitch, 0.7),
                (EventKind::NoteSlide, pitch, 0.4),
                (EventKind::NoteBend, pitch, 2.0),
                (EventKind::Pressure, 0, 0.3),
                (EventKind::Cc, 74, 0.6),
                (EventKind::Cc, 1, 0.5),
                (EventKind::Bend, 0, -0.2),
            ] {
                ctl.send(Command::Control {
                    track,
                    kind,
                    number,
                    value,
                })
                .unwrap();
            }
            if round % 2 == 0 {
                ctl.send(Command::NoteOff {
                    track,
                    pitch: 36 + ((round + 29) % 30) as u8,
                })
                .unwrap();
            }
        }
        let n = [128, 64, 256, 1, 333][round as usize % 5].min(256);
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        heard += left[..n].iter().any(|x| x.abs() > 1e-4) as u32;
        ctl.collect();
    }
    assert_eq!(
        total, 0,
        "Meld, the Drum Synth, Poli or Bass allocated on the audio thread"
    );
    assert!(heard > 200, "they played ({heard} blocks)");
}

/// Bug 3 (M22 referee): eight patch devices play while another thread loads enough patches to
/// make Pd's pool of instances grow several times (as adding patch devices during playback
/// does). Growing never stops a patch: every block is the patches' steady sound, and nothing
/// allocates on the audio thread, Pd included.
#[test]
fn patches_play_on_while_the_pool_grows() {
    use ripple_engine::chain::Order;
    use ripple_engine::kinds::pd_effect;
    use ripple_pd::patch::hash_floats;
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 4,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let gain = hash_floats(ripple_pd::register(pd_effect::GAIN_PATCH));
    let mut v = vec![0.0; pd_effect::FLOATS];
    v[0] = 1.0;
    v[1..5].copy_from_slice(&gain);
    v[5] = 0.5; // unity
    let sample = Arc::new(Sample::new(vec![0.25; 480_000], vec![0.25; 480_000]));
    for track in 0..4 {
        ctl.send(Command::AddClip {
            track,
            clip: Clip::whole(1, 0, sample.clone()),
        })
        .unwrap();
        for slot in 0..2 {
            let d = ctl.device(pd_effect::CODE, true, &v);
            ctl.send(Command::SetDevice {
                track,
                slot,
                device: d,
            })
            .unwrap();
        }
        ctl.send(Command::SetDeviceOrder {
            track,
            order: Order::new(&[0, 1]),
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let (mut left, mut right) = (vec![0.0f32; 128], vec![0.0f32; 128]);
    for _ in 0..8 {
        engine.process(&mut left, &mut right);
        ctl.collect();
    }
    let steady = left[127];
    assert!(steady > 0.1, "the patches play ({steady})");
    let made = ripple_pd::pool_counts().1;
    let loader = std::thread::spawn(|| {
        (0..3 * ripple_pd::GROW)
            .map(|_| ripple_pd::Loaded::load_text(pd_effect::GAIN_PATCH).unwrap())
            .collect::<Vec<_>>()
    });
    let (mut calls, mut pd_calls, mut blocks) = (0, 0, 0);
    while !loader.is_finished() || blocks < 50 {
        let pd_before = ripple_pd::allocations();
        let ((), c) = watched(|| engine.process(&mut left, &mut right));
        pd_calls += ripple_pd::allocations() - pd_before;
        calls += c;
        blocks += 1;
        for x in &left {
            assert!(
                (x - steady).abs() < 1e-5,
                "block {blocks}: {x} (steady {steady})"
            );
        }
    }
    let more = loader.join().unwrap();
    assert!(
        ripple_pd::pool_counts().1 >= made + 2 * ripple_pd::GROW,
        "the pool grew"
    );
    assert_eq!(calls, 0, "allocated on the audio thread");
    assert_eq!(pd_calls, 0, "Pd allocated on the audio thread");
    drop(more);
}

/// The External Audio Effect and External Instrument on an interface (M23): sending to
/// outputs, hearing inputs, pings (the effect's correlation spread over blocks, the
/// instrument's note and attack), MIDI out, meters, new settings every few blocks of odd
/// sizes, the transport starting and stopping: never an allocation or a free inside `process`.
/// The interface's bus is one for the process: the tests that attach it take turns.
static BUS_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn external_devices_never_allocate() {
    let _turn = BUS_TURN.lock().unwrap_or_else(|e| e.into_inner());
    use ripple_engine::chain::{DeviceParams, Order, SLOTS};
    use ripple_engine::external::{self, key_of, port_key};
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::external_fx::{self, ExternalFxSettings};
    use ripple_engine::kinds::external_instrument::{self as ei, ExternalInstrumentSettings};
    use ripple_engine::sampler::Kind;
    let (mut engine, mut ctl) = new(Config {
        max_block: 256,
        tracks: 2,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 16_384,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    let bus = external::open();
    let opened = bus.attach(4, 4);
    engine.set_interface(true);
    let fx = |mix: f32| ExternalFxSettings {
        to: Some(2),
        from: Some(2),
        mix,
        latency: 300,
        key: key_of("rt-fx"),
        ..Default::default()
    };
    let inst = |gain: f32| ExternalInstrumentSettings {
        port: port_key("Rt Synth"),
        channel: 1,
        from: Some(0),
        gain,
        latency: 200,
        key: key_of("rt-inst"),
        ..Default::default()
    };
    let synth3 = |s: ExternalInstrumentSettings| {
        let mut f = Box::new([0.0f32; SYNTH3_FLOATS]);
        f[..ei::FLOATS].copy_from_slice(&s.to_floats());
        f
    };
    for track in 0..2 {
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
    }
    ctl.send(Command::SetInstrumentKind {
        track: 1,
        kind: Kind::named("externalInstrument"),
    })
    .unwrap();
    ctl.send(Command::SetSynth3 {
        track: 1,
        kind: ei::CODE,
        floats: synth3(inst(0.0)),
    })
    .unwrap();
    let d = ctl.device(external_fx::CODE, true, &fx(1.0).to_floats());
    ctl.send(Command::SetDevice {
        track: 0,
        slot: 0,
        device: d,
    })
    .unwrap();
    let holder = ctl.device(ei::PARAMS, true, &inst(0.0).to_floats());
    ctl.send(Command::SetDevice {
        track: 1,
        slot: SLOTS,
        device: holder,
    })
    .unwrap();
    ctl.send(Command::SetDeviceOrder {
        track: 0,
        order: Order::new(&[0u16]),
    })
    .unwrap();
    for track in 0..2 {
        ctl.send(Command::AddMidiClip {
            track,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: 48_000,
                notes: Arc::new(Notes::new(
                    (0..24)
                        .map(|i| Note {
                            start: i * 2000,
                            len: 1500,
                            pitch: 48 + (i % 12) as u8,
                            velocity: 0.8,
                        })
                        .collect(),
                )),
            },
        })
        .unwrap();
    }
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    ctl.send(Command::Play).unwrap();
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let input = vec![0.1f32; 4 * 256];
    let mut outs = [vec![0.0f32; 256], vec![0.0f32; 256]];
    let (mut total, mut midi, mut sent) = (0, 0, 0);
    let mut pings = 0u32;
    for round in 0..600u32 {
        if round % 150 == 10 {
            // The page asks each for a ping (they claimed their meters as they first played).
            pings += 1;
            assert!(bus.ask_ping(key_of("rt-fx"), pings));
            assert!(bus.ask_ping(key_of("rt-inst"), pings));
        }
        if round.is_multiple_of(7) {
            let share = (round % 10) as f32 / 10.0;
            ctl.send(Command::SetDeviceParams {
                track: 0,
                slot: 0,
                params: Box::new(DeviceParams::new(true, &fx(share).to_floats())),
            })
            .unwrap();
            ctl.send(Command::SetSynth3 {
                track: 1,
                kind: ei::CODE,
                floats: synth3(inst(-share)),
            })
            .unwrap();
        }
        if round % 200 == 120 {
            ctl.send(Command::Stop).unwrap();
        }
        if round % 200 == 160 {
            ctl.send(Command::Play).unwrap();
        }
        if round == 400 {
            // A real-time render's engine is put on the live engine's clock between blocks
            // (Engine::set_clock, from the callback): an hour on, between pings.
            let c = engine.clock() + 48_000 * 3600;
            let ((), calls) = watched(|| engine.set_clock(c));
            total += calls;
        }
        let n = [128, 64, 256, 1, 333][round as usize % 5].min(256);
        let f0 = engine.clock();
        for c in 0..4 {
            bus.put_input(f0, c, &input[c * 256..c * 256 + n]);
        }
        bus.input_until(f0 + n as u64);
        let ((), calls) = watched(|| {
            engine.process_with_input(
                Input {
                    data: &input[..4 * n],
                    channels: 4,
                    frames: n,
                },
                &mut left[..n],
                &mut right[..n],
            )
        });
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        for (c, o) in outs.iter_mut().enumerate() {
            o[..n].fill(0.0);
            bus.take_output(f0, 2 + c, &mut o[..n]);
        }
        sent += outs[0][..n].iter().any(|x| *x != 0.0) as u32;
        while bus.pop_midi().is_some() {
            midi += 1;
        }
        ctl.collect();
    }
    engine.set_interface(false);
    bus.detach(opened);
    assert_eq!(total, 0, "an External device allocated on the audio thread");
    assert!(sent > 100, "the effect sent ({sent} blocks)");
    assert!(midi > 20, "the instrument played MIDI ({midi} messages)");
    let done = |k: &str| bus.find_meter(key_of(k)).map(|m| m.last_ping().0);
    assert_eq!(done("rt-fx"), Some(4), "the effect's pings finished");
    assert_eq!(done("rt-inst"), Some(4), "the instrument's pings finished");
}

/// M23 (workstream 3): the CV set and MIDI Monitor on an interface (the bus of
/// `ripple_engine::external` attached, inputs put in ahead of each block as the callback does):
/// every CV effect writing its outputs and reading its inputs, the modulators moving a device,
/// the MIDI Monitor listing a clip's notes, CV Instrument playing and calibrating, CV Triggers
/// firing; settings moving every few blocks, blocks of odd sizes.
#[test]
fn cv_set_and_midi_monitor_never_allocate() {
    use ripple_engine::chain::{DeviceParams, MacroMap, Order, RackLayout};
    use ripple_engine::external;
    use ripple_engine::instrument::SYNTH3_FLOATS;
    use ripple_engine::kinds::{
        cv_clock, cv_follower, cv_in, cv_instrument, cv_lfo, cv_shaper, cv_triggers, cv_utility,
        midi_monitor,
    };
    use ripple_engine::modulators::{FollowerSettings, LfoSettings};
    use ripple_engine::sampler::Kind;

    // The bus, made on the control side as the callback's end makes it.
    let _turn = BUS_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let bus = external::open();
    let opened = bus.attach(4, 16);
    let (mut engine, mut ctl) = new(Config {
        max_block: 512,
        tracks: 3,
        clips_per_track: 2,
        queue: 2048,
        record_buffer: 4096,
        max_latency: 8192,
        returns: RETURNS,
        voices: 8,
        workers: 0,
    });
    engine.set_interface(true);
    for track in 0..3 {
        ctl.send(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        let notes = (0..24)
            .map(|i| Note {
                start: i * 2000,
                len: 1500 + (i % 3) * 1000,
                pitch: 36 + (i % 12) as u8,
                velocity: 0.8,
            })
            .collect();
        ctl.send(Command::AddMidiClip {
            track,
            clip: MidiClip {
                id: 1,
                start: 0,
                len: 48_000,
                notes: Arc::new(Notes::new(notes)),
            },
        })
        .unwrap();
    }
    for (track, code) in [(1, cv_instrument::CODE), (2, cv_triggers::CODE)] {
        ctl.send(Command::SetInstrumentKind {
            track,
            kind: Kind::from_index(code as u32),
        })
        .unwrap();
    }
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    let settings = |round: u32| -> Vec<(u16, Vec<f32>)> {
        let x = (round % 10) as f32 / 10.0;
        let flag = |k: u32| round.is_multiple_of(k);
        vec![
            (
                midi_monitor::CODE,
                vec![(round % 11 != 5) as u32 as f32, 9.0],
            ),
            (
                cv_utility::CODE,
                cv_utility::CvUtilitySettings {
                    in_a: 1,
                    in_b: 2,
                    gain_a: 2.0 * x - 1.0,
                    offset_a: 10.0 * x - 5.0,
                    mode: cv_utility::Mode::from_index(round % 6),
                    mix: x,
                    rise_ms: 100.0 * x,
                    fall_ms: 50.0 * x,
                    out_a: 3,
                    out_b: 4,
                    quantize: flag(2),
                    slot: 10.0,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                cv_lfo::CODE,
                cv_lfo::CvLfoSettings {
                    lfo: LfoSettings {
                        on: true,
                        wave: round % 7,
                        sync: flag(3),
                        hz: 0.1 + 20.0 * x,
                        jitter: x,
                        smooth: x,
                        ..Default::default()
                    },
                    bipolar: flag(2),
                    out: 5,
                    slot: 11.0,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (cv_shaper::CODE, {
                let mut s = cv_shaper::CvShaperSettings {
                    trigger: [
                        cv_shaper::Trigger::Free,
                        cv_shaper::Trigger::Retrigger,
                        cv_shaper::Trigger::OneShot,
                    ][(round % 3) as usize],
                    out: 6,
                    slot: 12.0,
                    ..Default::default()
                };
                s.shape.sync = flag(2);
                s.shape.smooth = x;
                s.to_floats().to_vec()
            }),
            (
                cv_follower::CODE,
                cv_follower::CvFollowerSettings {
                    follow: FollowerSettings {
                        on: true,
                        rise_ms: 1.0 + 50.0 * x,
                        ..Default::default()
                    },
                    out: 7,
                    slot: 13.0,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                cv_in::CODE,
                cv_in::CvInSettings {
                    input: 1,
                    smooth_ms: 20.0 * x,
                    bipolar: flag(2),
                    slot: 14.0,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                cv_clock::CLOCK_IN,
                cv_clock::ClockInSettings {
                    input: 2,
                    ppqn: cv_clock::PPQN[(round % 8) as usize / 4 * 6],
                    slot: 15.0,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
            (
                cv_clock::CLOCK_OUT,
                cv_clock::ClockOutSettings {
                    out: 8,
                    ppqn: cv_clock::PPQN[(round % 8) as usize],
                    width: 0.05 + 0.9 * x,
                    reset: 9,
                    run: 10,
                    slot: 16.0,
                    ..Default::default()
                }
                .to_floats()
                .to_vec(),
            ),
        ]
    };
    let instrument = |round: u32| -> (Vec<f32>, Vec<f32>) {
        let x = (round % 10) as f32 / 10.0;
        let mut cv = cv_instrument::CvInstrumentSettings {
            pitch_out: 11,
            gate_out: 12,
            mod_out: 13,
            mod_source: [
                cv_instrument::ModSource::Velocity,
                cv_instrument::ModSource::Envelope,
                cv_instrument::ModSource::Bend,
            ][(round % 3) as usize],
            glide_ms: 100.0 * x,
            legato: round.is_multiple_of(2),
            cal_in: 3,
            // A calibration starts each time this moves.
            cal_run: (round / 300) as f32,
            slot: 17.0,
            ..Default::default()
        };
        if round % 600 > 300 {
            cv.calibration = Some(cv_instrument::Calibration {
                a: 0.98,
                b: 5.0,
                cents: [x; cv_instrument::CAL_POINTS],
            });
        }
        let mut trig = cv_triggers::CvTriggersSettings {
            gate: round.is_multiple_of(2),
            velocity: round.is_multiple_of(3),
            slot: 18.0,
            ..Default::default()
        };
        for (k, o) in trig.outs.iter_mut().enumerate() {
            *o = 3 + k as u8;
        }
        (cv.to_floats().to_vec(), trig.to_floats().to_vec())
    };
    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut input = [vec![0.0f32; 512], vec![0.0f32; 512], vec![0.0f32; 512]];
    let mut total = 0;
    let mut phase = 0.0f32;
    for round in 0..1200u32 {
        if round.is_multiple_of(3) {
            let fresh = round.is_multiple_of(150);
            let all = settings(round);
            for (slot, (code, v)) in all.iter().enumerate() {
                if fresh {
                    let device = ctl.device(*code, true, v);
                    assert!(device.is_some(), "kind {code}");
                    ctl.send(Command::SetDevice {
                        track: 0,
                        slot,
                        device,
                    })
                    .unwrap();
                } else {
                    ctl.send(Command::SetDeviceParams {
                        track: 0,
                        slot,
                        params: Box::new(DeviceParams::new(round % 9 != 4, v)),
                    })
                    .unwrap();
                }
            }
            if fresh {
                let order: Vec<u16> = (0..all.len() as u16).collect();
                ctl.send(Command::SetDeviceOrder {
                    track: 0,
                    order: Order::new(&order),
                })
                .unwrap();
                // The CV modulators move the LFO's level.
                for slot in [1usize, 3, 4, 5] {
                    let mut maps = RackLayout::default();
                    maps.maps[0] = MacroMap {
                        macro_index: 0,
                        target: 2,
                        param: cv_lfo::FLOATS as u32 - 5,
                        min: 0.0,
                        max: 10.0,
                        log: false,
                        ..MacroMap::default()
                    };
                    maps.map_count = 1;
                    ctl.send(Command::SetRackLayout {
                        track: 0,
                        slot,
                        layout: Box::new(maps),
                    })
                    .unwrap();
                }
            }
            let (cv, trig) = instrument(round);
            for (track, code, v) in [(1, cv_instrument::CODE, cv), (2, cv_triggers::CODE, trig)] {
                let mut floats = Box::new([0.0f32; SYNTH3_FLOATS]);
                floats[..v.len()].copy_from_slice(&v);
                ctl.send(Command::SetSynth3 {
                    track,
                    kind: code,
                    floats,
                })
                .unwrap();
            }
        }
        if round % 100 == 10 {
            ctl.send(Command::Play).unwrap();
        }
        if round % 100 == 95 {
            ctl.send(Command::Stop).unwrap();
        }
        let n = [128, 64, 512, 1, 333][round as usize % 5];
        // The interface's inputs for this block: an oscillator, a clock and a level.
        let frame = engine.clock();
        for i in 0..n {
            phase = (phase + 220.0 / 48_000.0).fract();
            input[0][i] = 0.3 * (2.0 * phase - 1.0);
            input[1][i] = if (frame as usize + i) % 1000 < 500 {
                0.5
            } else {
                0.0
            };
            input[2][i] = 0.2;
        }
        let ((), calls) = watched(|| {
            for (c, xs) in input.iter().enumerate() {
                bus.put_input(frame, c, &xs[..n]);
            }
            bus.input_until(frame + n as u64);
            engine.process(&mut left[..n], &mut right[..n]);
        });
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        ctl.collect();
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    // It did its work: the MIDI Monitor listed notes, the clock heard a tempo.
    use ripple_engine::kinds::cv_io::board_get;
    assert!(
        board_get(8, 0) > 0.0,
        "the MIDI Monitor listed the clip's notes"
    );
    bus.detach(opened);
    drop(engine);
}

/// W1: a plug-in's sidechain input and a multi-output instrument's extra outputs, as the
/// commands that key, route and unroute them come and go: no allocation.
struct KeyedMulti {
    key: Vec<f32>,
    outs: Vec<[Vec<f32>; 2]>,
    n: usize,
}

impl Plugin for KeyedMulti {
    fn process(&mut self, _: &Transport, _: &[NoteEvent], left: &mut [f32], right: &mut [f32]) {
        self.n = left.len();
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            *l = 0.5 * *l * (1.0 - self.key[i].abs().min(1.0)) + 0.01;
            *r = 0.5 * *r + 0.01;
        }
        for (k, [l, r]) in self.outs.iter_mut().enumerate() {
            l[..self.n].fill(0.1 * k as f32);
            r[..self.n].fill(-0.1 * k as f32);
        }
        self.key.fill(0.0);
    }
    fn set_key(&mut self, key: Option<(&[f32], &[f32])>) {
        if let Some((l, _)) = key {
            let n = l.len().min(self.key.len());
            self.key[..n].copy_from_slice(&l[..n]);
        }
    }
    fn extra_outs(&self) -> usize {
        self.outs.len()
    }
    fn extra_out(&self, k: usize, n: usize) -> Option<(&[f32], &[f32])> {
        let [l, r] = self.outs.get(k)?;
        let n = n.min(self.n);
        Some((&l[..n], &r[..n]))
    }
}

fn keyed_multi(max_block: usize) -> Box<dyn Plugin> {
    Box::new(KeyedMulti {
        key: vec![0.0; max_block],
        outs: (0..3)
            .map(|_| [vec![0.0; max_block], vec![0.0; max_block]])
            .collect(),
        n: 0,
    })
}

#[test]
fn plugin_buses_never_allocate() {
    for workers in [0, 2] {
        plugin_buses_check(workers);
    }
}

fn plugin_buses_check(workers: usize) {
    let max_block = 256;
    let (mut engine, mut ctl) = new(Config {
        max_block,
        tracks: 6,
        clips_per_track: 2,
        queue: 1024,
        record_buffer: 4096,
        max_latency: 0,
        returns: RETURNS,
        voices: 8,
        workers,
    });
    let constant = |v: f32| Arc::new(Sample::new(vec![v; 48_000], vec![v; 48_000]));
    for track in 0..6 {
        ctl.send(Command::AddClip {
            track,
            clip: Clip::whole(track as u32 + 1, 0, constant(0.2)),
        })
        .unwrap();
    }
    ctl.send(Command::SetInstrument {
        track: 0,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    ctl.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Instrument,
        plugin: Some(keyed_multi(max_block)),
    })
    .unwrap();
    for track in 1..4 {
        ctl.send(Command::SetPlugin {
            track,
            slot: Slot::Insert(track - 1),
            plugin: Some(keyed_multi(max_block)),
        })
        .unwrap();
    }
    ctl.send(Command::SetLoop(Some((0, 48_000)))).unwrap();
    ctl.send(Command::Play).unwrap();
    let (mut left, mut right) = (vec![0.0; max_block], vec![0.0; max_block]);
    let mut total = 0;
    for round in 0..240u32 {
        let r = round as usize;
        // Tracks 4 and 5 hear track 0's extra outputs (one past them: silence; one past
        // PLUGIN_OUTS: refused), or the track itself, or nothing.
        for listener in [4usize, 5] {
            if round % 7 == listener as u32 % 7 {
                ctl.send(Command::SetAudioFrom {
                    track: listener,
                    from: (!r.is_multiple_of(5)).then_some((0, Tap::PostMixer)),
                })
                .unwrap();
                ctl.send(Command::SetTrackMonitor {
                    track: listener,
                    monitor: if r.is_multiple_of(3) {
                        Monitor::Auto
                    } else {
                        Monitor::In
                    },
                })
                .unwrap();
            }
            ctl.send(Command::SetPluginOut {
                track: listener,
                out: [
                    None,
                    Some(0),
                    Some(2),
                    Some(3),
                    Some(ripple_engine::PLUGIN_OUTS),
                ][(r + listener) % 5],
            })
            .unwrap();
        }
        // The inserts hear sidechains (one past them: refused), fed by other tracks.
        ctl.send(Command::SetSidechainSource {
            track: 1 + r % 3,
            key: r % 4,
            index: 0,
            source: (!r.is_multiple_of(6)).then_some([0, 4, 5][r % 3]),
            tap: if r.is_multiple_of(2) {
                Tap::PostFx
            } else {
                Tap::PostMixer
            },
        })
        .unwrap();
        ctl.send(Command::SetPluginKey {
            track: 1 + (r / 3) % 3,
            slot: (r / 3) % 3 + r.is_multiple_of(11) as usize * 4,
            key: (!r.is_multiple_of(5)).then_some(r % 5),
        })
        .unwrap();
        if round % 40 == 39 {
            // The instrument replaced: its outs go quiet for a block, then come back.
            ctl.send(Command::SetPlugin {
                track: 0,
                slot: Slot::Instrument,
                plugin: Some(keyed_multi(max_block)),
            })
            .unwrap();
        }
        let n = [max_block, 64, 128, 1][r % 4];
        let ((), calls) = watched(|| engine.process(&mut left[..n], &mut right[..n]));
        total += calls;
        assert!(left[..n].iter().all(|x| x.is_finite()), "round {round}");
        ctl.collect();
    }
    assert_eq!(total, 0, "process touched the allocator {total} times");
    assert_eq!(ctl.status().leaked(), 0);
    assert!(ctl.status().refused() > 0, "the bad routes were refused");
}
