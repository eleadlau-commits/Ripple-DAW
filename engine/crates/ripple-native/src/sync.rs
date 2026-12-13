//! The desktop app's sync and controller output: the MIDI outputs (a grid controller's lights,
//! the `midiout` message), MIDI clock out to the outputs the page chose (the `sync` message,
//! [`crate::clock`]), and Ableton Link when it is on ([`crate::link`]). The page's messages
//! for these are handled here, off the audio thread.

use crate::audio;
use crate::clock;
use crate::link::Link;
use crate::midi::MidiOutputs;
use crate::tempo_follow::TempoFollower;
use ripple_engine::Status;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

pub struct Sync {
    pub outputs: Arc<Mutex<MidiOutputs>>,
    clock_on: Arc<AtomicBool>,
    /// MIDI clock out's sync delay, µs ([`clock::delay_us`]).
    clock_delay: Arc<AtomicI64>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub link: Link,
    pub follower: TempoFollower,
}

impl Sync {
    /// Ready, with the clock thread running (sending only once outputs are chosen).
    pub fn start(status: Arc<Status>, shared: Arc<audio::Shared>, outputs: MidiOutputs) -> Self {
        let outputs = Arc::new(Mutex::new(outputs));
        let clock_on = Arc::new(AtomicBool::new(false));
        let clock_delay = Arc::new(AtomicI64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let out: Arc<Mutex<dyn clock::MidiOut>> = outputs.clone();
            let (on, stop) = (clock_on.clone(), stop.clone());
            let status = status.clone();
            let shared = shared.clone();
            let delay = clock_delay.clone();
            std::thread::Builder::new()
                .name("midi clock".into())
                .spawn(move || clock::run(status, shared, out, on, delay, stop))
                .ok()
        };
        Self {
            outputs,
            clock_on,
            clock_delay,
            stop,
            thread,
            link: Link::new(status, Some(shared.clone())),
            follower: TempoFollower::new(shared),
        }
    }

    /// Handles one of the page's messages if it is one of these; true if it was.
    pub fn handle(&mut self, v: &Value) -> bool {
        match v["type"].as_str() {
            Some("midiout") => {
                let device = v["device"].as_str().unwrap_or("");
                let data: Vec<u8> = v["data"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_u64())
                            .map(|x| x as u8)
                            .collect()
                    })
                    .unwrap_or_default();
                if !data.is_empty() {
                    if let Ok(mut o) = self.outputs.lock() {
                        o.send_to(device, &data);
                    }
                }
                true
            }
            Some("sync") => {
                if let Some(list) = v["clockOut"].as_array() {
                    let names: Vec<String> = list
                        .iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect();
                    self.clock_on.store(!names.is_empty(), Ordering::Relaxed);
                    if let Ok(mut o) = self.outputs.lock() {
                        o.set_clock(names);
                    }
                }
                if let Some(ms) = v["clockDelay"].as_f64() {
                    self.clock_delay
                        .store(clock::delay_us(ms), Ordering::Relaxed);
                }
                if let Some(q) = v["quantum"].as_f64() {
                    self.link.set_quantum(q);
                }
                if let Some(on) = v["arrange"].as_bool() {
                    self.link.set_arrange(on);
                }
                if let Some(on) = v["startStop"].as_bool() {
                    self.link.set_start_stop(on);
                }
                if let Some(on) = v["followOnly"].as_bool() {
                    self.link.set_follow_only(on);
                }
                if let Some(on) = v["link"].as_bool() {
                    self.link.set_enabled(on);
                }
                // Link Audio: { send, name, from } (from: a channel's id, '' for none).
                let a = &v["linkAudio"];
                if a.is_object() {
                    self.link.set_audio(
                        a["send"].as_bool(),
                        a["name"].as_str(),
                        a["from"].as_str(),
                    );
                }
                true
            }
            // The Tempo Follower: { channel } (0 is input 1; null or missing: off).
            Some("tempofollow") => {
                let channel = v["channel"].as_u64().map(|c| c.min(255) as usize);
                self.follower.set(channel);
                true
            }
            Some("linktempo") => {
                if let Some(bpm) = v["bpm"].as_f64() {
                    self.link.set_tempo(bpm);
                }
                true
            }
            _ => false,
        }
    }

    /// Looks for MIDI outputs plugged in or out; call it now and then from the UI thread.
    pub fn refresh(&mut self) {
        if let Ok(mut o) = self.outputs.lock() {
            let _ = o.refresh();
        }
    }

    /// Frames to nudge the transport by to keep Link's phase ([`crate::link::PhaseLock`]), for
    /// the engine (`Command::NudgePhase`); 0 for none.
    pub fn take_nudge(&self) -> i64 {
        self.link.take_nudge()
    }

    /// Link's news for the page (`{ type: 'link', bpm?, playing?, locate? }`), and the Tempo
    /// Follower's (`{ type: 'tempofollow', bpm, sure }`).
    pub fn take_events(&self) -> Vec<Value> {
        let mut e = self.link.take_events();
        e.extend(self.follower.take_events());
        e
    }

    /// For the page's status: the MIDI outputs, and Link's state.
    pub fn status(&self) -> Value {
        let names = self
            .outputs
            .lock()
            .map(|o| o.names().to_vec())
            .unwrap_or_default();
        json!({
            "outputs": names,
            "clock": self.clock_on.load(Ordering::Relaxed),
            "clockDelay": self.clock_delay.load(Ordering::Relaxed) as f64 / 1000.0,
            "link": self.link.status(),
            "follow": self.follower.status(),
        })
    }
}

impl Drop for Sync {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn messages_reach_the_outputs_and_the_clock_runs_while_playing() {
        let (mut engine, mut ctl) = ripple_engine::new(ripple_engine::Config::default());
        let shared = Arc::new(audio::Shared::default());
        let mut sync = Sync::start(
            ctl.status().clone(),
            shared.clone(),
            MidiOutputs::with_names(&["Launchpad X", "Synth"]),
        );
        // A grid controller's light, to its own output only.
        assert!(sync
            .handle(&json!({ "type": "midiout", "device": "Launchpad X", "data": [144, 11, 5] })));
        assert!(!sync.handle(&json!({ "type": "play" })));
        assert_eq!(
            sync.outputs.lock().unwrap().log,
            vec![("Launchpad X".to_string(), vec![144, 11, 5])]
        );
        // Clock to the synth: nothing until the transport rolls, then the pointer, Start and
        // 24 ticks a beat.
        assert!(sync.handle(&json!({ "type": "sync", "clockOut": ["Synth"] })));
        assert_eq!(sync.status()["clock"], true);
        assert_eq!(sync.status()["outputs"], json!(["Launchpad X", "Synth"]));
        ctl.send(ripple_engine::Command::Play).unwrap();
        let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
        for _ in 0..4 {
            engine.process(&mut l, &mut r);
        }
        shared.clock.publish(audio::ClockPoint {
            ns: audio::now_ns(),
            block: 128,
            position: 512 - 128,
            rolling: true,
            ..Default::default()
        });
        std::thread::sleep(Duration::from_millis(60));
        let sent: Vec<Vec<u8>> = sync.outputs.lock().unwrap().log[1..]
            .iter()
            .map(|(name, m)| {
                assert_eq!(name, "Synth");
                m.clone()
            })
            .collect();
        assert_eq!(sent[0], vec![0xF2, 0, 0], "song position: the top");
        assert_eq!(sent[1], vec![0xFA], "Start");
        assert!(
            sent[2..].iter().all(|m| m == &[0xF8]) && sent.len() > 2,
            "{sent:?}"
        );
        // Off: no more.
        assert!(sync.handle(&json!({ "type": "sync", "clockOut": [] })));
        assert_eq!(sync.status()["clock"], false);
        // The sync delay and Link's quantum, in the status.
        assert!(sync.handle(&json!({ "type": "sync", "clockDelay": -3.5, "quantum": 8 })));
        assert_eq!(sync.status()["clockDelay"], -3.5);
        assert_eq!(sync.status()["link"]["quantum"], 8.0);
        assert_eq!(sync.take_nudge(), 0);
        // Arrangement Sync on, in the status.
        assert_eq!(sync.status()["link"]["arrange"], false);
        assert!(sync.handle(&json!({ "type": "sync", "arrange": true })));
        assert_eq!(sync.status()["link"]["arrange"], true);
        // Start Stop Sync (on unless set) and Follow Only (off unless set), in the status.
        assert_eq!(sync.status()["link"]["startStop"], true);
        assert_eq!(sync.status()["link"]["followOnly"], false);
        assert!(sync.handle(&json!({ "type": "sync", "startStop": false, "followOnly": true })));
        assert_eq!(sync.status()["link"]["startStop"], false);
        assert_eq!(sync.status()["link"]["followOnly"], true);
        // Link's tempo before it is on, and its state for the page.
        assert!(sync.handle(&json!({ "type": "linktempo", "bpm": 128.0 })));
        assert_eq!(sync.status()["link"]["enabled"], false);
        assert_eq!(sync.status()["link"]["bpm"], 128.0);
    }
}
