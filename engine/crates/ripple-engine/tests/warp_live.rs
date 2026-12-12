//! Complex and Beats warped in the engine as they play (M19): a tempo change under eight
//! Complex clips is taken in the block it arrives in, plays on without a break, and the next
//! hit lands on its beat at the new tempo; nothing waits for a render.

use ripple_engine::stretch::{ClipWarp, Mode};
use ripple_engine::{new, Clip, Command, Config, Sample};
use std::sync::Arc;

const RATE: f64 = 48_000.0;
/// The recording: a click every beat at 100 bpm (28 800 frames) over a soft tone.
const BEAT: usize = 28_800;

fn recording(beats: usize) -> (Arc<Sample>, Vec<f64>) {
    let n = beats * BEAT + 4_000;
    let mut x = vec![0.0f32; n];
    for (i, v) in x.iter_mut().enumerate() {
        *v = 0.05 * (i as f32 * 0.0577).sin();
    }
    let mut seed = 7u32;
    let mut hits = Vec::new();
    for b in 0..beats {
        let f = b * BEAT;
        hits.push(f as f64);
        for j in 0..300 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
            x[f + j] += noise * 1.2 * (-(j as f32) / 60.0).exp();
        }
    }
    (Arc::new(Sample::new(x.clone(), x)), hits)
}

fn retime(bpm: f32) -> Command {
    Command::Retime {
        bpm,
        beats: 4,
        unit: 4,
        offset: 0,
        map: None,
        keep: true,
        at: None,
    }
}

/// Eight tracks, each a Complex clip of `beats` (the recording's beats, at 120 in the song),
/// playing from beat 0. Returns the engine and its controller.
fn eight(beats: usize, mode: Mode) -> (ripple_engine::Engine, ripple_engine::Controller) {
    let (mut engine, mut ctl) = new(Config {
        max_block: 128,
        tracks: 8,
        clips_per_track: 2,
        queue: 256,
        record_buffer: 4096,
        max_latency: 0,
        returns: ripple_engine::RETURNS,
        voices: 4,
        workers: 0,
    });
    let (sample, hits) = recording(beats);
    let pts = [(0.0, 0.0), (beats as f64, (beats * BEAT) as f64)];
    ctl.send(retime(120.0)).unwrap();
    for t in 0..8 {
        let warp = ClipWarp::live(mode, 0.0, &pts, 0.0, beats as f64).with_marks(&hits);
        ctl.send(Command::AddWarpedClip {
            track: t,
            clip: Clip::whole(t as u32 + 1, 0, sample.clone()),
            warp: Box::new(warp),
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    engine.process(&mut l, &mut r);
    (engine, ctl)
}

/// Plays `blocks` of 128 into one buffer (left).
fn play(engine: &mut ripple_engine::Engine, blocks: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(blocks * 128);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    for _ in 0..blocks {
        engine.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

/// Where the clicks start in `x` (frames): rises over a threshold, at least 100 ms apart.
/// (Complex smears a click over its window, so the threshold is half the loudest.)
fn clicks(x: &[f32], threshold: f32) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for (i, v) in x.iter().enumerate() {
        if v.abs() > threshold && out.last().is_none_or(|&l| i - l > 4_800) {
            out.push(i);
        }
    }
    out
}

#[test]
fn a_tempo_drag_under_eight_complex_clips_is_taken_at_once() {
    for mode in [Mode::Complex, Mode::Beats] {
        let (mut engine, mut ctl) = eight(16, mode);
        // Beats 0..4 at 120 (24 000 frames a beat), to just after beat 4.
        let before = play(&mut engine, 96_000 / 128 + 10);
        let was = engine.position();
        // A drag: the tempo moves block by block, then rests at 90.
        let mut joined = before.clone();
        for (i, bpm) in [110.0, 100.0, 95.0, 90.0].into_iter().enumerate() {
            ctl.send(retime(bpm)).unwrap();
            let block = play(&mut engine, 1);
            if i == 0 {
                // In the block it arrives in: the playhead has kept its beat (so the clips
                // carry on from where they were), and they still sound.
                let beat_was = was as f64 / 24_000.0;
                let beat_now = (engine.position() - 128) as f64 / (RATE * 60.0 / 110.0);
                assert!(
                    (beat_now - beat_was).abs() < 1e-3,
                    "{mode:?}: the beat is kept"
                );
            }
            joined.extend_from_slice(&block);
        }
        // No break where the tempo moved: the steps there are no bigger than the music's own.
        let at = before.len();
        let own = before[at - 4_000..at]
            .windows(2)
            .fold(0.0f32, |m, p| m.max((p[1] - p[0]).abs()));
        let join = joined[at - 1..at + 4 * 128]
            .windows(2)
            .fold(0.0f32, |m, p| m.max((p[1] - p[0]).abs()));
        assert!(
            join <= own * 2.0 + 0.05,
            "{mode:?}: a step of {join} (own {own})"
        );
        // At 90 from here (32 000 frames a beat): the clicks of beats 6, 7 and 8 land on their
        // beats at the new tempo, with no render in between.
        let after = play(&mut engine, 4 * 32_000 / 128 + 10);
        let start = engine.position() as usize - after.len();
        let top = after.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let found = clicks(&after, top * 0.5);
        for b in [6usize, 7, 8] {
            // Beat 4 was at frame `was`'s beat; the playhead's frame now is that beat's under
            // 90 plus what was played since.
            let want = (b as f64 * 32_000.0) as i64;
            let near = found
                .iter()
                .map(|&f| (f + start) as i64 - want)
                .min_by_key(|d| d.abs())
                .unwrap_or(i64::MAX);
            assert!(
                near.abs() < 480,
                "{mode:?}: beat {b} {near} frames from its place at 90"
            );
        }
    }
}
