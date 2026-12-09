//! The benchmark project: many tracks of clips all sounding at once. Shared by the benchmark
//! test (the CI gate) and the `bench` example (a readable report).

use crate::fx::{CompSettings, EqSettings};
use crate::{new, Clip, Command, Config, Engine, MidiClip, Note, Notes, Sample, SAMPLE_RATE};
use std::sync::Arc;
use std::time::Instant;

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
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: clips,
        queue: tracks * (clips + 5) + 16,
        record_buffer: 4096,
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
            ctl.send(Command::SetTrackEq { track: t, eq }).unwrap();
            ctl.send(Command::SetTrackComp { track: t, comp }).unwrap();
            for send in 0..crate::RETURNS {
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

/// Instrument tracks: each plays the built-in synth with `voices` notes held at once (a long
/// chord, so every voice sounds the whole time), then times `blocks` blocks of `block` frames.
pub fn run_synth(tracks: usize, voices: usize, block: usize, blocks: usize) -> Report {
    let (mut engine, mut ctl) = new(Config {
        max_block: block,
        tracks,
        clips_per_track: 1,
        queue: tracks * 4 + 16,
        record_buffer: 4096,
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
    for _ in 0..blocks {
        let t0 = Instant::now();
        engine.process(left, right);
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

fn warm_up(engine: &mut Engine, left: &mut [f32], right: &mut [f32]) {
    for _ in 0..50 {
        engine.process(left, right);
    }
}
