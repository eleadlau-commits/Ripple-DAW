//! MIDI keyboards straight into the engine, in the desktop app: every MIDI input is opened
//! here (WinMM, through `midir`), and note-ons and -offs go to the engine's live notes on their
//! own queue ([`ripple_engine::LiveInput`]), each stamped with the engine frame it is heard on.
//! That frame comes from the message's timestamp against the audio clock
//! ([`audio::AudioClock`]): every note is heard one audio block after it was played, the same
//! delay for all, on its own frame, whatever the page or the UI thread is doing.
//!
//! The page still says which tracks hear the keyboard (the `miditargets` message: armed
//! instrument tracks); it is told each note played, for recording (`on_note`).

use crate::audio::{self, ClockPoint};
use ripple_engine::{LiveInput, LiveNote, SAMPLE_RATE};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A note-on or -off in a MIDI message: (pitch, velocity), velocity 0 for an off.
pub fn parse(msg: &[u8]) -> Option<(u8, u8)> {
    let (&status, rest) = msg.split_first()?;
    let (&pitch, rest) = rest.split_first()?;
    let velocity = rest.first().copied().unwrap_or(0);
    if pitch >= 128 || velocity >= 128 {
        return None;
    }
    match status & 0xf0 {
        0x90 => Some((pitch, velocity)),
        0x80 => Some((pitch, 0)),
        _ => None,
    }
}

/// How far a timestamp clock may drift against the system's, parts per million, before
/// [`StampMap`] follows it.
const DRIFT_PPM: i128 = 200;

/// Maps one input's timestamps (microseconds from when it was opened) onto [`audio::now_ns`].
/// A message can't arrive before it was played, so the offset is the smallest arrival
/// delay seen: the fastest message defines it, and slower ones keep their own timestamps
/// rather than the moment they happened to arrive. It may grow slowly, for clock drift.
#[derive(Debug, Default, Clone)]
pub struct StampMap {
    offset: Option<i128>,
    last_ns: u64,
}

impl StampMap {
    /// When a message stamped `stamp_us` that arrived at `now_ns` was played, as [`audio::now_ns`].
    pub fn map(&mut self, stamp_us: u64, now_ns: u64) -> u64 {
        let stamp = stamp_us as i128 * 1000;
        let seen = now_ns as i128 - stamp;
        let offset = match self.offset {
            Some(o) => {
                let slack = (now_ns.saturating_sub(self.last_ns) as i128) * DRIFT_PPM / 1_000_000;
                seen.min(o + slack)
            }
            None => seen,
        };
        self.offset = Some(offset);
        self.last_ns = now_ns;
        (stamp + offset).clamp(0, now_ns as i128) as u64
    }
}

/// The engine frame a message played at `played_ns` is heard on: a block after the audio
/// callback that was running then would have it, so every note gets the same delay. Never
/// before the block after the last callback (that one is under way).
pub fn frame_for(played_ns: u64, clock: &ClockPoint) -> u64 {
    let since = played_ns as i128 - clock.ns as i128;
    let frames = since * SAMPLE_RATE as i128 / 1_000_000_000;
    let next = clock.frame + clock.block as u64;
    (next as i128 + frames).max(next as i128) as u64
}

/// Where on the timeline the engine frame `at` falls, in seconds, for recording.
pub fn timeline_seconds(at: u64, clock: &ClockPoint) -> f64 {
    let ahead = if clock.rolling {
        at.saturating_sub(clock.frame)
    } else {
        0
    };
    (clock.position + ahead) as f64 / SAMPLE_RATE as f64
}

/// Which tracks each held note went to, so its note-off follows it there even if the tracks
/// that listen change while it is held.
#[derive(Debug, Clone)]
pub struct Router {
    held: [u64; 128],
}

impl Default for Router {
    fn default() -> Self {
        Self { held: [0; 128] }
    }
}

impl Router {
    /// The (track, velocity) pairs a note becomes, given the tracks listening (`targets`, one
    /// bit per track): a note-on goes to them (ending the same pitch first where it still
    /// sounds), a note-off to where its note-on went.
    pub fn route(
        &mut self,
        pitch: u8,
        velocity: u8,
        targets: u64,
        mut out: impl FnMut(usize, f32),
    ) {
        let p = pitch as usize & 127;
        let held = std::mem::take(&mut self.held[p]);
        for t in bits(held) {
            out(t, 0.0);
        }
        if velocity > 0 {
            self.held[p] = targets;
            for t in bits(targets) {
                out(t, velocity as f32 / 127.0);
            }
        }
    }
}

fn bits(mut mask: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let t = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(t)
    })
}

/// The tracks listening to the keyboard as a bit mask (tracks 0..63).
pub fn targets_mask(tracks: &[usize]) -> u64 {
    tracks
        .iter()
        .filter(|&&t| t < 64)
        .fold(0, |m, &t| m | 1 << t)
}

/// Told of each note played: pitch, velocity (0..127, 0 for an off) and where on the
/// timeline it lands, seconds.
pub type OnNote = Box<dyn FnMut(u8, u8, f64) + Send>;

/// What the inputs' callbacks share.
struct State {
    live: LiveInput,
    router: Router,
    targets: Arc<AtomicU64>,
    clock: Arc<audio::Shared>,
    on_note: OnNote,
}

impl State {
    fn handle(&mut self, map: &mut StampMap, stamp_us: u64, now_ns: u64, msg: &[u8]) {
        let Some((pitch, velocity)) = parse(msg) else {
            return;
        };
        let played = map.map(stamp_us, now_ns);
        let clock = self.clock.clock.read().unwrap_or(ClockPoint {
            ns: now_ns,
            ..Default::default()
        });
        let at = frame_for(played, &clock);
        let live = &mut self.live;
        self.router.route(
            pitch,
            velocity,
            self.targets.load(Ordering::Relaxed),
            |track, v| {
                live.send(LiveNote {
                    track,
                    pitch,
                    velocity: v,
                    at,
                });
            },
        );
        (self.on_note)(pitch, velocity, timeline_seconds(at, &clock));
    }
}

/// The open MIDI inputs.
pub struct MidiInputs {
    state: Arc<Mutex<State>>,
    names: Vec<String>,
    #[cfg(windows)]
    conns: Vec<midir::MidiInputConnection<StampMap>>,
}

impl MidiInputs {
    /// Ready to open inputs ([`MidiInputs::refresh`]): notes go to `live`, on the tracks in
    /// `targets`, timed against `clock` (the audio callbacks').
    pub fn new(
        live: LiveInput,
        targets: Arc<AtomicU64>,
        clock: Arc<audio::Shared>,
        on_note: OnNote,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                live,
                router: Router::default(),
                targets,
                clock,
                on_note,
            })),
            names: Vec::new(),
            #[cfg(windows)]
            conns: Vec::new(),
        }
    }

    /// How many inputs are open.
    pub fn count(&self) -> usize {
        self.names.len()
    }

    /// Handles one message as an input's callback does (`map` is that input's).
    pub fn feed(&self, map: &mut StampMap, stamp_us: u64, now_ns: u64, msg: &[u8]) {
        if let Ok(mut s) = self.state.lock() {
            s.handle(map, stamp_us, now_ns, msg);
        }
    }

    /// Opens every MIDI input there is, again if the list changed (a keyboard plugged in or
    /// out); returns how many are open, or an error if there is no MIDI at all. Call it now and
    /// then from the UI thread.
    #[cfg(windows)]
    pub fn refresh(&mut self) -> Result<usize, String> {
        let probe = midir::MidiInput::new("Ripple Workspace").map_err(|e| e.to_string())?;
        let ports = probe.ports();
        let names: Vec<String> = ports
            .iter()
            .map(|p| probe.port_name(p).unwrap_or_default())
            .collect();
        if names == self.names {
            return Ok(self.count());
        }
        self.conns.clear(); // closes them
        self.names.clear();
        for (port, name) in ports.iter().zip(names) {
            let Ok(mut input) = midir::MidiInput::new("Ripple Workspace") else {
                continue;
            };
            input.ignore(midir::Ignore::All);
            let state = self.state.clone();
            let conn = input.connect(
                port,
                "Ripple Workspace",
                move |stamp, msg, map: &mut StampMap| {
                    let now = audio::now_ns();
                    if let Ok(mut s) = state.lock() {
                        s.handle(map, stamp, now, msg);
                    }
                },
                StampMap::default(),
            );
            if let Ok(c) = conn {
                self.conns.push(c);
                self.names.push(name);
            }
        }
        Ok(self.count())
    }

    /// No native MIDI here (the desktop app is Windows only): none open.
    #[cfg(not(windows))]
    pub fn refresh(&mut self) -> Result<usize, String> {
        Err("native MIDI is Windows only".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_notes_only() {
        assert_eq!(parse(&[0x90, 60, 100]), Some((60, 100)));
        assert_eq!(
            parse(&[0x93, 61, 0]),
            Some((61, 0)),
            "a note-on at 0 ends it"
        );
        assert_eq!(parse(&[0x80, 62, 64]), Some((62, 0)));
        assert_eq!(parse(&[0xb0, 1, 64]), None, "a controller");
        assert_eq!(parse(&[0x90, 200, 1]), None);
        assert_eq!(parse(&[0x90]), None);
    }

    #[test]
    fn stamps_map_through_the_fastest_arrival() {
        let mut m = StampMap::default();
        // Opened at 1 s: the first message, stamped 10 ms, arrives 2 ms late.
        assert_eq!(m.map(10_000, 1_012_000_000), 1_012_000_000);
        // One that arrives faster sets the offset lower.
        assert_eq!(m.map(20_000, 1_021_000_000), 1_021_000_000);
        // One held up 8 ms keeps its own time (give or take the drift allowance, 200 ppm).
        let t = m.map(30_000, 1_039_000_000);
        assert!((1_031_000_000..1_031_010_000).contains(&t), "{t}");
        // Never after it arrived.
        assert!(m.map(40_000, 1_041_000_000) <= 1_041_000_000);
    }

    #[test]
    fn a_note_is_heard_a_block_after_it_was_played() {
        let c = ClockPoint {
            frame: 48_000,
            ns: 2_000_000_000,
            block: 128,
            position: 96_000,
            rolling: true,
        };
        // Played as the callback began: the next block's first frame.
        assert_eq!(frame_for(2_000_000_000, &c), 48_128);
        // 1 ms later: 48 frames into it.
        assert_eq!(frame_for(2_001_000_000, &c), 48_176);
        // Before the callback (it arrived late): as soon as it can be.
        assert_eq!(frame_for(1_990_000_000, &c), 48_128);
        assert!((timeline_seconds(48_176, &c) - (96_176.0 / 48_000.0)).abs() < 1e-9);
        let stopped = ClockPoint {
            rolling: false,
            ..c
        };
        assert_eq!(timeline_seconds(48_176, &stopped), 2.0);
    }

    #[test]
    fn note_offs_follow_their_note_ons() {
        let mut r = Router::default();
        let mut got = Vec::new();
        r.route(60, 127, targets_mask(&[1, 3]), |t, v| got.push((t, v)));
        assert_eq!(got, vec![(1, 1.0), (3, 1.0)]);
        got.clear();
        // The listening tracks change while it is held: its off still goes to 1 and 3.
        r.route(60, 0, targets_mask(&[2]), |t, v| got.push((t, v)));
        assert_eq!(got, vec![(1, 0.0), (3, 0.0)]);
        got.clear();
        r.route(60, 0, targets_mask(&[2]), |t, v| got.push((t, v)));
        assert!(got.is_empty(), "nothing held");
        // Played again while held: ended first.
        r.route(61, 64, targets_mask(&[2]), |_, _| {});
        r.route(61, 100, targets_mask(&[2]), |t, v| got.push((t, v)));
        assert_eq!(got, vec![(2, 0.0), (2, 100.0 / 127.0)]);
        assert_eq!(targets_mask(&[0, 63, 64, 99]), 1 | 1 << 63);
    }
}
