//! The Tempo Follower, as Live's: listens to one of the interface's inputs (a drummer, a band)
//! and moves the song's tempo to what it hears. The audio callback copies the chosen channel
//! into a tap ([`crate::tap`]); this module's thread reads it, keeps the onset strength
//! ([`ripple_engine::Onsets`]) and every quarter second asks the beat tracker
//! ([`ripple_engine::tempo_of_onsets`]) for the tempo. [`Follow`] smooths what it says
//! (a confident estimate within a few percent eases in; a new tempo must be heard twice running
//! before it is taken, so one odd fill doesn't move the song) and the page hears
//! `{ type: 'tempofollow', bpm, sure }`, which it applies as Link's tempo is (song.js
//! followTempo: no undo steps while following).

use crate::audio;
use crate::tap::Tap;
use ripple_engine::{tempo_of_onsets, Onsets, ONSET_HOP, ONSET_HOPS};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often the tempo is estimated, in samples (a quarter second).
pub const EVERY: usize = 12_000;
/// The least sureness (the beat tracker's 0..1) a tempo is taken at.
pub const SURE: f64 = 0.3;
/// Within this share of the current tempo, a new estimate eases in; past it, it must be heard
/// twice running.
pub const NEAR: f64 = 0.04;

/// The follower's state, fed samples with explicit time (for tests and the thread alike).
pub struct Follow {
    onsets: Onsets,
    hops: Vec<f32>,
    since: usize,
    bpm: Option<f64>,
    /// A far tempo heard once, waiting to be heard again.
    pending: Option<f64>,
    pub sure: f64,
}

impl Default for Follow {
    fn default() -> Self {
        Self {
            onsets: Onsets::default(),
            hops: vec![0.0; ONSET_HOPS],
            since: 0,
            bpm: None,
            pending: None,
            sure: 0.0,
        }
    }
}

impl Follow {
    /// The tempo followed so far.
    pub fn bpm(&self) -> Option<f64> {
        self.bpm
    }

    pub fn clear(&mut self) {
        self.onsets.clear();
        self.since = 0;
        self.bpm = None;
        self.pending = None;
        self.sure = 0.0;
    }

    /// Takes samples (mono, 48 kHz); the tempo when it moved.
    pub fn push(&mut self, xs: &[f32]) -> Option<f64> {
        self.onsets.push(xs);
        self.since += xs.len();
        if self.since < EVERY {
            return None;
        }
        self.since = 0;
        let n = self.onsets.last(&mut self.hops);
        let (bpm, sure) = tempo_of_onsets(
            &self.hops[..n],
            ONSET_HOP as f64 / ripple_engine::SAMPLE_RATE as f64,
        )?;
        self.sure = sure;
        if sure < SURE {
            return None;
        }
        self.take(bpm)
    }

    /// One confident estimate: eased in when near, taken when heard twice when far.
    pub fn take(&mut self, bpm: f64) -> Option<f64> {
        let near = |a: f64, b: f64| (a - b).abs() <= NEAR * b;
        let next = match (self.bpm, self.pending) {
            (Some(cur), _) if near(bpm, cur) => {
                self.pending = None;
                cur + 0.5 * (bpm - cur)
            }
            (_, Some(p)) if near(bpm, p) => {
                self.pending = None;
                bpm
            }
            (None, _) => bpm,
            _ => {
                self.pending = Some(bpm);
                return None;
            }
        };
        // Hundredths of a bpm, as the tempo field shows them.
        let next = (next * 100.0).round() / 100.0;
        if self.bpm == Some(next) {
            return None;
        }
        self.bpm = Some(next);
        Some(next)
    }
}

/// The follower on its own thread, listening to `audio`'s follow tap.
pub struct TempoFollower {
    audio: Arc<audio::Shared>,
    events: Arc<Mutex<Vec<Value>>>,
    state: Arc<Mutex<(Option<f64>, f64)>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    channel: Option<usize>,
}

impl TempoFollower {
    pub fn new(audio: Arc<audio::Shared>) -> Self {
        Self {
            audio,
            events: Arc::default(),
            state: Arc::default(),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
            channel: None,
        }
    }

    /// Following input `channel` (0 is the interface's input 1), or off.
    pub fn set(&mut self, channel: Option<usize>) {
        if channel == self.channel {
            return;
        }
        self.channel = channel;
        self.audio.follow_channel.set(channel);
        if let Some(t) = self.thread.take() {
            self.stop.store(true, Ordering::Relaxed);
            let _ = t.join();
        }
        let tap = &self.audio.follow;
        tap.on.store(channel.is_some(), Ordering::Relaxed);
        if channel.is_none() {
            return;
        }
        tap.clear();
        self.stop = Arc::new(AtomicBool::new(false));
        let (audio, events, state, stop) = (
            self.audio.clone(),
            self.events.clone(),
            self.state.clone(),
            self.stop.clone(),
        );
        self.thread = std::thread::Builder::new()
            .name("tempo follower".into())
            .spawn(move || run(&audio.follow, events, state, stop))
            .ok();
    }

    /// What it heard since last asked: `{ type: 'tempofollow', bpm, sure }`.
    pub fn take_events(&self) -> Vec<Value> {
        self.events
            .lock()
            .map(|mut e| std::mem::take(&mut *e))
            .unwrap_or_default()
    }

    pub fn status(&self) -> Value {
        let (bpm, sure) = self.state.lock().map(|s| *s).unwrap_or((None, 0.0));
        json!({ "channel": self.channel, "bpm": bpm, "sure": sure })
    }
}

impl Drop for TempoFollower {
    fn drop(&mut self) {
        self.set(None);
    }
}

fn run(
    tap: &Tap,
    events: Arc<Mutex<Vec<Value>>>,
    state: Arc<Mutex<(Option<f64>, f64)>>,
    stop: Arc<AtomicBool>,
) {
    let mut follow = Follow::default();
    let mut buf = vec![0.0f32; 4096];
    while !stop.load(Ordering::Relaxed) {
        let n = tap.read(&mut buf);
        if n == 0 {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        if let Some(bpm) = follow.push(&buf[..n]) {
            if let Ok(mut e) = events.lock() {
                e.push(json!({ "type": "tempofollow", "bpm": bpm, "sure": follow.sure }));
            }
        }
        if let Ok(mut s) = state.lock() {
            *s = (follow.bpm(), follow.sure);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click at `bpm` (a 1 ms 2 kHz burst a beat) over a little noise, `secs` long.
    fn clicks(bpm: f64, secs: f64) -> Vec<f32> {
        let n = (secs * 48_000.0) as usize;
        let period = 60.0 / bpm * 48_000.0;
        let mut seed = 0x9e37_79b9u32;
        (0..n)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let r = (seed as f32 / u32::MAX as f32 - 0.5) * 0.02;
                let since = i as f64 - (i as f64 / period).floor() * period;
                let c = if since < 48.0 {
                    (std::f64::consts::TAU * 2000.0 * since / 48_000.0).sin() as f32 * 0.8
                } else {
                    0.0
                };
                c + r
            })
            .collect()
    }

    #[test]
    fn it_locks_to_a_123_bpm_click_within_two_seconds() {
        let mut f = Follow::default();
        let x = clicks(123.0, 2.0);
        let mut first = None;
        // As the thread hears it: blocks of 512.
        for (i, block) in x.chunks(512).enumerate() {
            if let Some(bpm) = f.push(block) {
                first.get_or_insert((i + 1) * 512);
                assert!((bpm - 123.0).abs() < 0.5, "{bpm}");
            }
        }
        let at = first.expect("locked") as f64 / 48_000.0;
        assert!(at <= 2.0, "{at} s");
        assert!((f.bpm().unwrap() - 123.0).abs() < 0.5);
    }

    #[test]
    fn it_eases_near_tempos_in_and_takes_a_far_one_heard_twice() {
        let mut f = Follow::default();
        assert_eq!(f.take(120.0), Some(120.0));
        assert_eq!(f.take(122.0), Some(121.0));
        // One far estimate (a fill at half time) is held back; heard again, it is taken.
        assert_eq!(f.take(90.0), None);
        assert_eq!(f.bpm(), Some(121.0));
        assert_eq!(f.take(121.0), None);
        assert_eq!(f.take(90.0), None);
        assert_eq!(f.take(90.5), Some(90.5));
        f.clear();
        assert_eq!(f.bpm(), None);
    }

    #[test]
    fn it_follows_a_change_of_tempo() {
        let mut f = Follow::default();
        for block in clicks(100.0, 4.0).chunks(512) {
            f.push(block);
        }
        assert!((f.bpm().unwrap() - 100.0).abs() < 0.5);
        for block in clicks(130.0, 6.0).chunks(512) {
            f.push(block);
        }
        assert!((f.bpm().unwrap() - 130.0).abs() < 0.6, "{:?}", f.bpm());
    }

    #[test]
    fn the_thread_hears_the_tap_and_says_the_tempo() {
        let audio = Arc::new(audio::Shared::default());
        let mut t = TempoFollower::new(audio.clone());
        t.set(Some(0));
        assert!(audio.follow.on.load(Ordering::Relaxed));
        assert_eq!(audio.follow_channel.get(), Some(0));
        let x = clicks(123.0, 3.0);
        for block in x.chunks(4800) {
            while audio.follow.room() < block.len() {
                std::thread::sleep(Duration::from_millis(1));
            }
            audio.follow.write(block.iter().copied());
        }
        let mut heard = None;
        for _ in 0..300 {
            if let Some(e) = t.take_events().last() {
                heard = e["bpm"].as_f64();
            }
            if heard.is_some() && audio.follow.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let bpm = heard.expect("an event");
        assert!((bpm - 123.0).abs() < 0.5, "{bpm}");
        t.set(None);
        assert!(!audio.follow.on.load(Ordering::Relaxed));
        assert_eq!(audio.follow_channel.get(), None);
    }
}
