//! The WebBridge's messages are the page's: every one it posts is read by ripple-native's
//! `Msg` (the same protocol the AudioWorklet takes) and played by a native engine standing in
//! for the worklet, samples answered late as the worklet answers them. After random edits it
//! plays the song as a fresh NativeBridge does, bit for bit.

mod common;
use common::*;
use ripple_bridge::web::{Incoming, Outgoing, Port};
use ripple_bridge::{Audio, EngineBridge, WebBridge};
use ripple_engine::Engine;
use ripple_native::{Backend, Msg};

/// The worklet, played by a native backend: JSON messages in, answers out on the next read.
struct Worklet {
    backend: Backend,
    engine: Engine,
    answers: Vec<Incoming>,
    posted: usize,
}

impl Worklet {
    fn new() -> Self {
        let (backend, engine) = Backend::new(config());
        Worklet {
            backend,
            engine,
            answers: Vec::new(),
            posted: 0,
        }
    }
    fn process(&mut self, frames: usize) -> Audio {
        let mut out = Audio {
            left: vec![0.0; frames],
            right: vec![0.0; frames],
        };
        let mut at = 0;
        while at < frames {
            let n = 128.min(frames - at);
            self.engine
                .process(&mut out.left[at..at + n], &mut out.right[at..at + n]);
            at += n;
        }
        self.backend.collect();
        out
    }
}

impl Port for Worklet {
    fn post(&mut self, m: Outgoing) {
        match m {
            Outgoing::Batch(list) => {
                for v in list {
                    self.posted += 1;
                    if v["type"] == "relane" {
                        let to: Vec<u32> = serde_json::from_value(v["to"].clone()).unwrap();
                        assert!(self.backend.relane(&to), "the engine renumbers");
                        continue;
                    }
                    let msg: Msg = serde_json::from_value(v.clone())
                        .unwrap_or_else(|e| panic!("the page's protocol reads {v}: {e}"));
                    let _ = self.backend.handle(msg);
                }
                // The worklet drains its queue every block.
                self.engine.process(&mut [], &mut []);
            }
            Outgoing::Sample {
                reference,
                left,
                right,
            } => {
                let id = self.backend.add_sample(left, right);
                self.answers.push(Incoming::Sample { reference, id });
            }
            Outgoing::StatusBack(_) => {}
        }
    }
    fn receive(&mut self) -> Vec<Incoming> {
        std::mem::take(&mut self.answers)
    }
    fn now(&self) -> f64 {
        0.0
    }
}

fn play(web: &mut WebBridge<Worklet>, frames: usize) -> Audio {
    web.poll();
    web.port().process(256);
    web.locate(0);
    web.play();
    let out = web.port().process(frames);
    web.stop();
    out
}

#[test]
fn the_web_bridge_speaks_the_pages_protocol() {
    for seed in 1..4 {
        let mut song = demo();
        let mut rng = Rng::new(seed);
        let mut web = WebBridge::new(Worklet::new(), 64);
        web.open_song(&song);
        // Clips wait for their samples' ids: nothing names a sample the engine hasn't got.
        web.poll();
        for _ in 0..50 {
            let change = random_edit(&mut song, &mut rng);
            web.song_changed(&song, &change);
            if rng.below(3) == 0 {
                web.poll(); // samples answered now and then, as the worklet does
            }
        }
        web.poll();
        assert!(web.port().posted > 50);
        let a = play(&mut web, 48_000 * 4);
        let mut fresh = manual();
        fresh.open_song(&song);
        let b = play_from_start(&mut fresh, 48_000 * 4);
        if let Some(i) = first_difference(&a, &b) {
            panic!("seed {seed}: the web bridge's engine differs from frame {i}");
        }
        assert_eq!(web.sync_state().memory(), fresh.sync_state().memory());
    }
}

#[test]
fn the_demo_is_heard_through_the_web_bridge() {
    let song = demo();
    let mut web = WebBridge::new(Worklet::new(), 64);
    web.open_song(&song);
    let out = play(&mut web, 48_000 * 3);
    assert!(
        rms(&out.left) > 0.01,
        "the demo through the page's messages: {}",
        rms(&out.left)
    );
}
