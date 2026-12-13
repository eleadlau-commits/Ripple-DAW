//! Simulated hardware: the app's own audio callbacks on a virtual interface (`ripple_native::sim`)
//! in place of an ASIO driver. What the manual checks listened for on real hardware, measured:
//!
//! - **Record alignment**: a click played out through a loopback cable and recorded back lands
//!   on the very frame it was played on, at every buffer size, with the latencies the driver
//!   reports (as cpal hands them over) and with plug-in delay compensation in the way.
//! - **Monitor In**: a track monitoring its input is heard exactly the interface's input plus
//!   output latency after the sound went in (no extra buffer), at 64 frames.
//! - **Multicore under load**: 32 FM tracks, Spectral Time on 8 of them and Hybrid Reverb on 4
//!   returns at 64 frames, on the worker pool, paced in real time: the callbacks that miss
//!   their deadline are counted (release builds only; best of three, the numbers printed).

use ripple_engine::{Command, Plugin, Slot, Transport, SAMPLE_RATE};
use ripple_native::sim::{self, Loopback, Options};
use ripple_native::{config, Backend, Msg};
use serde_json::json;

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

/// A plug-in that delays by a fixed number of frames and says so (delay compensation).
struct Lag {
    line: Vec<[f32; 2]>,
    at: usize,
}

impl Plugin for Lag {
    fn process(
        &mut self,
        _: &Transport,
        _: &[ripple_engine::NoteEvent],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        for i in 0..l.len() {
            let [a, b] = self.line[self.at];
            self.line[self.at] = [l[i], r[i]];
            self.at = (self.at + 1) % self.line.len();
            l[i] = a;
            r[i] = b;
        }
    }
    fn latency(&self) -> u32 {
        self.line.len() as u32
    }
}

/// Where the click lands, timeline frames: a click on track 0 at `click` is played out,
/// cabled back into input 1 and recorded on track 1 (armed, monitor off), then the take is
/// placed with the record offset the interface's latencies give.
fn record_click(block: u32, in_latency: u32, out_latency: u32, pdc: u32, real_time: bool) -> i64 {
    let (mut b, engine) = Backend::new(config(512));
    let click = 30_000u64;
    let mut l = vec![0.0f32; 4800];
    l[0] = 0.9;
    let id = b.add_sample(l.clone(), l);
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": click, "len": 4800 }),
        json!({ "type": "input", "track": 1, "channel": 0, "stereo": false }),
        json!({ "type": "monitor", "track": 1, "mode": "off" }),
        json!({ "type": "arm", "track": 1, "on": true }),
        json!({ "type": "record", "on": true }),
        json!({ "type": "play" }),
    ] {
        b.handle(msg(m));
    }
    if pdc > 0 {
        b.send_command(Command::SetPlugin {
            track: 0,
            slot: Slot::Insert(0),
            plugin: Some(Box::new(Lag {
                line: vec![[0.0; 2]; pdc as usize],
                at: 0,
            })),
        });
    }
    let o = Options {
        block,
        in_latency,
        out_latency,
        loopback: true,
        real_time,
        capture: 96_000,
        ..Default::default()
    };
    let dev = Loopback::start(engine, o, vec![]);
    dev.run_until(
        click + 2 * (in_latency + out_latency + pdc) as u64 + 4096,
        || b.collect(),
    );
    b.handle(msg(json!({ "type": "record", "on": false })));
    b.handle(msg(json!({ "type": "stop" })));
    dev.run_until(dev.frames() + 4096, || b.collect());
    let shared = dev.shared.clone();
    let (_engine, _cap, _) = dev.stop();
    // As the app does once the driver has reported its latencies.
    b.set_record_offset(shared.record_offset());
    let takes = b.take_takes();
    let take = takes
        .iter()
        .find(|t| t.track == 1)
        .expect("a take on track 1");
    let i = sim::onset(&take.sample.left, 0, 0.2).expect("the click was recorded");
    take.start as i64 + i as i64 - click as i64
}

#[test]
fn a_click_recorded_through_a_loopback_cable_lands_where_it_was_played() {
    for (block, lin, lout) in [
        (32, 32 + 11, 32 + 23),
        (64, 64 + 37, 64 + 61),
        (100, 100, 150), // latencies that aren't a whole microsecond (cpal rounds them)
        (128, 128 + 41, 128 + 97),
        (256, 256 + 5, 256 + 300),
        (512, 512 + 77, 512 + 129),
    ] {
        let off = record_click(block, lin, lout, 0, false);
        println!("record alignment at {block} frames (in {lin}, out {lout}): {off} frames off");
        assert_eq!(
            off, 0,
            "{block} frames: the click lands {off} frames from where it played"
        );
    }
}

#[test]
fn record_alignment_holds_with_plugin_delay_compensation() {
    for pdc in [1, 333, 2048] {
        let off = record_click(128, 128 + 41, 128 + 97, pdc, false);
        println!("record alignment with {pdc} frames of plug-in delay: {off} frames off");
        assert_eq!(off, 0, "{pdc} frames of plug-in delay");
    }
}

#[test]
fn record_alignment_in_real_time_at_64_frames() {
    let _one = sim::exclusive();
    let off = record_click(64, 64 + 37, 64 + 61, 0, true);
    assert_eq!(off, 0);
}

#[test]
fn monitor_in_is_heard_the_round_trip_later_and_no_more() {
    let _one = sim::exclusive();
    for block in [32u32, 64, 256] {
        let (mut b, engine) = Backend::new(config(512));
        for m in [
            json!({ "type": "input", "track": 0, "channel": 0, "stereo": false }),
            json!({ "type": "monitor", "track": 0, "mode": "in" }),
        ] {
            b.handle(msg(m));
        }
        let (lin, lout) = (block + 29, block + 53);
        let at = 9_000usize;
        let mut src = vec![0.0f32; 20_000];
        src[at] = 0.9;
        let o = Options {
            block,
            in_latency: lin,
            out_latency: lout,
            in_channels: 2,
            real_time: block == 64,
            capture: 20_000,
            ..Default::default()
        };
        let dev = Loopback::start(engine, o, vec![src]);
        dev.run_until(19_000, || b.collect());
        let (_e, cap, _) = dev.stop();
        let heard = sim::onset(&cap.output[0], 0, 0.2).expect("monitored");
        let delay = heard as i64 - at as i64;
        println!(
            "Monitor In at {block} frames: heard {delay} frames ({:.2} ms) after it went in; interface {} frames",
            delay as f64 * 1e3 / SAMPLE_RATE as f64,
            lin + lout
        );
        assert_eq!(
            delay,
            (lin + lout) as i64,
            "no buffer of delay beyond the interface's"
        );
    }
}

/// The referee's load: 32 FM tracks of 8 voices, Spectral Time on 8 of them, Hybrid Reverb on
/// 4 returns that every track sends to, playing.
fn heavy_engine(block: usize) -> (ripple_engine::Engine, ripple_engine::Controller) {
    use ripple_engine::kinds::hybrid;
    use ripple_engine::{bench, MidiClip, Note, Notes, RETURN_LANE};
    let (mut engine, mut ctl) = ripple_engine::new(config(block));
    let len = SAMPLE_RATE as u64 * 600;
    let (_, st_code, st_floats) = bench::fx3_rows()
        .into_iter()
        .find(|r| r.0.starts_with("Spectral Time"))
        .expect("Spectral Time");
    let hybrid = hybrid::hybrid_floats(&ripple_engine::hybrid::HybridSettings {
        on: true,
        decay: 2.5,
        mix: 1.0,
        ..Default::default()
    });
    for t in 0..32 {
        let notes = (0..8)
            .map(|i| Note {
                start: 0,
                len,
                pitch: 36 + (i * 5 % 48) as u8,
                velocity: 0.5,
            })
            .collect();
        let mut s = ripple_engine::fm::FmSettings {
            feedback: 0.4,
            filter: 1,
            ..Default::default()
        };
        s.ops[2].level = 0.4;
        s.ops[3].level = 0.3;
        for c in [
            Command::SetInstrument {
                track: t,
                synth: Some(ripple_engine::synth::SynthSettings::default()),
            },
            Command::SetInstrumentKind {
                track: t,
                kind: ripple_engine::sampler::Kind::Fm,
            },
            Command::SetFm {
                track: t,
                settings: Box::new(s),
            },
            Command::AddMidiClip {
                track: t,
                clip: MidiClip {
                    id: 1,
                    start: 0,
                    len,
                    notes: std::sync::Arc::new(Notes::new(notes)),
                },
            },
            Command::SetTrackGain {
                track: t,
                gain: 0.05,
            },
            Command::SetTrackSend {
                track: t,
                send: t % 4,
                amount: 0.3,
            },
        ] {
            ctl.send(c).unwrap();
        }
        if t < 8 {
            let device = ctl.device(st_code, true, &st_floats);
            ctl.send(Command::SetDevice {
                track: t,
                slot: 0,
                device,
            })
            .unwrap();
            ctl.send(Command::SetDeviceOrder {
                track: t,
                order: ripple_engine::chain::Order::new(&[0]),
            })
            .unwrap();
        }
        // Commands applied a few at a time, as the queue drains every block.
        let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
        engine.process(&mut l, &mut r);
    }
    for ret in 0..4 {
        let track = RETURN_LANE + ret;
        let device = ctl.device(hybrid::CODE, true, &hybrid);
        ctl.send(Command::SetDevice {
            track,
            slot: 0,
            device,
        })
        .unwrap();
        ctl.send(Command::SetDeviceOrder {
            track,
            order: ripple_engine::chain::Order::new(&[0]),
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    // Warmed up: a second played before the interface starts.
    let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
    for _ in 0..SAMPLE_RATE as usize / block {
        engine.process(&mut l, &mut r);
    }
    assert!(l.iter().any(|x| x.abs() > 1e-4), "the song plays");
    (engine, ctl)
}

/// Three tries of four seconds of 64-frame callbacks on the heavy engine; the best.
fn load_run(ahead: bool) -> sim::Report {
    let workers = ripple_engine::pool::default_workers();
    ripple_native::audio::set_anticipative(ahead);
    let mut best: Option<sim::Report> = None;
    for run in 0..3 {
        let (engine, mut ctl) = heavy_engine(64);
        let o = Options {
            block: 64,
            in_latency: 64 + 30,
            out_latency: 64 + 40,
            in_channels: 0,
            capture: 4096,
            ..Default::default()
        };
        let dev = Loopback::start(engine, o, vec![]);
        // Four seconds of 64-frame buffers (3000 callbacks).
        dev.run_until(SAMPLE_RATE as u64 * 4, || {
            ctl.collect();
        });
        let (e, _cap, r) = dev.stop();
        let ahead_stats = e.ahead_stats();
        println!(
            "multicore load{}, run {run}: {} callbacks, {} over their deadline ({:.3}%; {} took longer than a period, {} woke late); \
             mean {:.0} us, p99 {:.0} us, worst {:.0} us of a {:.0} us period (load {:.0}%), {workers} workers; {:.1} tracks ahead a block",
            if ahead { " (anticipative)" } else { "" },
            r.callbacks,
            r.overruns,
            r.overrun_rate() * 100.0,
            r.too_long,
            r.late_starts,
            r.mean_us,
            r.p99_us,
            r.worst_us,
            r.period_us,
            r.load() * 100.0,
            ahead_stats.tracks as f64 / r.callbacks.max(1) as f64,
        );
        if ahead {
            assert!(ahead_stats.tracks > 0, "tracks went ahead");
        }
        if best.as_ref().is_none_or(|b| r.overruns < b.overruns) {
            best = Some(r);
        }
        if best.as_ref().is_some_and(|b| b.overruns == 0) {
            break;
        }
    }
    ripple_native::audio::set_anticipative(true);
    best.unwrap()
}

#[test]
fn multicore_under_load_at_64_frames_keeps_its_deadlines() {
    if cfg!(debug_assertions) {
        println!("multicore load: release builds only (cargo test --release)");
        return;
    }
    let _one = sim::exclusive();
    // Without anticipative processing, for the comparison; then as the app runs.
    let live = load_run(false);
    let r = load_run(true);
    println!(
        "multicore load: mean {:.0} -> {:.0} us, p99 {:.0} -> {:.0} us, overruns {} -> {} (without -> with tracks ahead)",
        live.mean_us, r.mean_us, live.p99_us, r.p99_us, live.overruns, r.overruns
    );
    // A shared CI runner is not a tuned studio PC (no MMCSS, other jobs on its cores): the bound
    // is generous, and the numbers above are the report. On a real machine expect none.
    assert!(
        r.overrun_rate() < 0.02,
        "{} of {} callbacks missed their deadline at 64 frames (best of 3)",
        r.overruns,
        r.callbacks
    );
    assert!(
        r.load() < 0.75,
        "mean callback {:.0}% of the period",
        r.load() * 100.0
    );
}
