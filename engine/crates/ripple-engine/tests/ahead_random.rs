//! Anticipative processing and the worker threads under random arm and disarm (M24 W6).
//!
//! Three engines play the same song and get the same commands at the same callbacks: the
//! reference (one thread, nothing ahead), the workers alone (must match it bit for bit, every
//! block), and the workers with tracks rendered ahead, several blocks deep (must match it
//! except for the blocks a command is allowed to be late by: one for an arm, a monitor switch
//! or an input on a track that has had an input, as it is never more than a block ahead; as
//! many as the tracks have ahead otherwise). Between callbacks a random short gap lets the
//! workers get ahead. Tracks arm, disarm, switch monitoring and gain or lose their input at
//! random (and the input is heard); while any is armed or monitoring, no track is more than a block ahead; no block is
//! missed; and once the commands stop, the three come back together bit for bit.
//!
//! Seeded and bounded: `AHEAD_RANDOM_SEEDS=<n>` runs more seeds.

use ripple_engine::{new, Clip, Command, Config, Engine, Input, Monitor, Sample, TrackInput};
use std::sync::Arc;

const TRACKS: usize = 12;
/// The tracks that have an audio input (some of the time): the rest only play their clips.
const INPUTS: usize = 5;
const BLOCK: usize = 128;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, p: f64) -> bool {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }
}

fn noise(seed: u32, frames: usize, amp: f32) -> Arc<Sample> {
    let mut x = seed | 1;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32 - 0.5) * amp
    };
    let l: Vec<f32> = (0..frames).map(|_| next()).collect();
    let r: Vec<f32> = (0..frames).map(|_| next()).collect();
    Arc::new(Sample::new(l, r))
}

/// What happens to a track, as each engine is sent it.
#[derive(Clone, Copy, Debug)]
enum Event {
    Arm(usize, bool),
    Monitor(usize, Monitor),
    Input(usize, bool),
}

impl Event {
    fn command(self) -> Command {
        match self {
            Event::Arm(track, arm) => Command::SetTrackArm { track, arm },
            Event::Monitor(track, monitor) => Command::SetTrackMonitor { track, monitor },
            Event::Input(track, on) => Command::SetTrackInput {
                track,
                input: on.then_some(TrackInput {
                    channel: (track % 2) as u16 * 2,
                    stereo: track % 3 != 0,
                }),
            },
        }
    }
    fn track(self) -> usize {
        match self {
            Event::Arm(t, _) | Event::Monitor(t, _) | Event::Input(t, _) => t,
        }
    }
}

struct Player {
    e: Engine,
    ctl: ripple_engine::Controller,
    out: Vec<f32>,
}

fn player(workers: usize, ahead: bool, depth: usize, clips: &[Arc<Sample>]) -> Player {
    let (mut e, mut ctl) = new(Config {
        max_block: 256,
        tracks: TRACKS,
        clips_per_track: 2,
        queue: 4096,
        record_buffer: 1 << 14,
        max_latency: 1024,
        returns: ripple_engine::RETURNS,
        voices: 4,
        workers,
    });
    e.set_anticipative(ahead);
    e.set_anticipative_depth(depth);
    for (t, sample) in clips.iter().enumerate() {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1, (t * 311) as u64, sample.clone()),
        })
        .unwrap();
        ctl.send(Command::SetTrackGain {
            track: t,
            gain: 0.2 + 0.05 * t as f32,
        })
        .unwrap();
        ctl.send(Command::SetTrackPan {
            track: t,
            pan: (t as f32 / TRACKS as f32) * 2.0 - 1.0,
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    Player {
        e,
        ctl,
        out: vec![0.0; 2 * BLOCK],
    }
}

impl Player {
    fn send(&mut self, ev: Event) {
        assert!(self.ctl.send(ev.command()).is_ok(), "the queue took {ev:?}");
    }
    fn play(&mut self, input: &[f32]) {
        let (l, r) = self.out.split_at_mut(BLOCK);
        self.e.process_with_input(
            Input {
                data: input,
                channels: 4,
                frames: BLOCK,
            },
            l,
            r,
        );
        self.ctl.collect();
    }
    fn same_as(&self, other: &Player) -> bool {
        self.out
            .iter()
            .zip(&other.out)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    }
}

/// The interface's input for block `b`: four channels, each its own tone (the same for every
/// engine).
fn input_for(b: usize, buf: &mut [f32]) {
    for c in 0..4 {
        for i in 0..BLOCK {
            let n = (b * BLOCK + i) as f32;
            buf[c * BLOCK + i] = (n * (0.011 + 0.007 * c as f32)).sin() * 0.25;
        }
    }
}

/// One seed: `blocks` callbacks of random events and gaps, then the settle.
fn run(seed: u64, blocks: usize) {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let depth = 2 + rng.below(7) as usize; // 2..=8
    let clips: Vec<Arc<Sample>> = (0..TRACKS)
        .map(|t| noise(t as u32 * 31 + seed as u32, 48_000 * 30, 0.4))
        .collect();
    let mut reference = player(0, false, 1, &clips);
    let mut threads = player(3, false, 1, &clips);
    let mut ahead = player(3, true, depth, &clips);
    // The reference again, its interface silent.
    let mut deaf = player(0, false, 1, &clips);
    let silence = vec![0.0f32; 4 * BLOCK];
    let mut input = vec![0.0f32; 4 * BLOCK];
    // Each input track's state, as the three engines hold it.
    let mut armed = [false; INPUTS];
    let mut monitor = [Monitor::Auto; INPUTS];
    let mut has_input = [false; INPUTS];
    // The callback since which a track has had its input (None: none now).
    let mut input_since = [None::<usize>; INPUTS];
    // Up to which callback the tracks-ahead engine may differ from the reference.
    let mut late_until = 0usize;
    let mut compared = 0usize;
    let mut heard = 0usize;
    let mut shallow_checks = 0usize;
    let mut live_since = None::<usize>;
    let gap = |rng: &mut Rng| {
        let us = rng.below(700);
        if us > 150 {
            std::thread::sleep(std::time::Duration::from_micros(us));
        }
    };
    let hold = ripple_engine::ahead::HOLD as usize / BLOCK;
    let total = hold + blocks + hold + 3 * depth + 40;
    for b in 0..total {
        // Random events, only after the setup's hold (so the tracks have gone ahead) and before
        // the settle.
        if b > hold && b < hold + blocks && rng.chance(0.06) {
            let t = rng.below(INPUTS as u64) as usize;
            let ev = match rng.below(4) {
                0 | 1 => Event::Arm(t, !armed[t]),
                2 => Event::Monitor(
                    t,
                    [Monitor::Auto, Monitor::In, Monitor::Off][rng.below(3) as usize],
                ),
                _ => Event::Input(t, !has_input[t]),
            };
            // An arm or a monitor switch on a track with an input it has had for a while is
            // heard in the next block; anything else once the blocks ahead are heard.
            let settled = input_since[t].is_some_and(|s| b > s + depth + 2);
            let late = match ev {
                Event::Arm(..) | Event::Monitor(..) if settled => 1,
                _ => depth + 1,
            };
            late_until = late_until.max(b + late);
            match ev {
                Event::Arm(_, on) => armed[t] = on,
                Event::Monitor(_, m) => monitor[t] = m,
                Event::Input(_, on) => {
                    has_input[t] = on;
                    input_since[t] = on.then_some(b);
                }
            }
            assert_eq!(ev.track(), t);
            if std::env::var("AHEAD_RANDOM_LOG").is_ok() {
                eprintln!(
                    "block {b}: {ev:?} (depth {depth}, now {})",
                    ahead.e.ahead_depth_now()
                );
            }
            for p in [&mut reference, &mut threads, &mut ahead, &mut deaf] {
                p.send(ev);
            }
        }
        // Every so often, everything disarmed and back to Auto (the tracks then go deep again).
        if b > hold && b < hold + blocks && rng.chance(0.004) {
            if std::env::var("AHEAD_RANDOM_LOG").is_ok() {
                eprintln!("block {b}: all disarmed");
            }
            for t in 0..INPUTS {
                for ev in [Event::Arm(t, false), Event::Monitor(t, Monitor::Auto)] {
                    for p in [&mut reference, &mut threads, &mut ahead, &mut deaf] {
                        p.send(ev);
                    }
                }
                let settled = input_since[t].is_some_and(|s| b > s + depth + 2);
                late_until = late_until.max(b + if settled { 1 } else { depth + 1 });
                armed[t] = false;
                monitor[t] = Monitor::Auto;
            }
        }
        input_for(b, &mut input);
        for p in [&mut reference, &mut threads, &mut ahead] {
            p.play(&input);
        }
        deaf.play(&silence);
        assert!(
            reference.out.iter().all(|x| x.is_finite()),
            "seed {seed}: block {b} is finite"
        );
        assert!(
            threads.same_as(&reference),
            "seed {seed}: the workers alone differ from one thread at block {b}"
        );
        if b > late_until {
            compared += 1;
            assert!(
                ahead.same_as(&reference),
                "seed {seed} ({depth} deep): tracks ahead differ at block {b}, {} after the last command was due",
                b - late_until
            );
        }
        if !deaf.same_as(&reference) {
            heard += 1;
        }
        // While a track is armed or monitoring (once the blocks the others had ahead when it
        // began are heard), every track is at most one block ahead.
        // (An audio track monitors In only with an input: without one it hears nothing.)
        let live = (0..INPUTS).any(|t| armed[t] || (has_input[t] && monitor[t] == Monitor::In));
        if !live {
            live_since = None;
        } else if live_since.is_none() {
            live_since = Some(b);
        }
        if live_since.is_some_and(|s| b > s + depth + 2) {
            shallow_checks += 1;
            assert!(
                ahead.e.ahead_depth_now() <= 1,
                "seed {seed}: {} blocks ahead at block {b} while a track is armed or monitoring (since {live_since:?}; armed {armed:?}, monitor {monitor:?}, input {has_input:?})",
                ahead.e.ahead_depth_now()
            );
        }
        gap(&mut rng);
    }
    let s = ahead.e.ahead_stats();
    assert_eq!(s.missed, 0, "seed {seed}: every block came as predicted");
    assert!(
        s.tracks > (blocks / 2) as u64,
        "seed {seed}: tracks went ahead ({s:?})"
    );
    assert!(
        compared > total / 2,
        "seed {seed}: most blocks compared ({compared} of {total})"
    );
    assert!(
        shallow_checks > 0,
        "seed {seed}: some blocks had a track live"
    );
    // The arms are heard: the input reaches the mix (the same engine with no input differs).
    assert!(heard > 0, "seed {seed}: the input is heard");
    for p in [&reference, &threads, &ahead] {
        assert_eq!(
            p.ctl.status().refused(),
            0,
            "seed {seed}: every command taken"
        );
    }
}

#[test]
fn random_arm_and_disarm_keep_the_mix_bit_for_bit() {
    let seeds = std::env::var("AHEAD_RANDOM_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3u64);
    for seed in 1..=seeds {
        run(seed, 900);
    }
}
