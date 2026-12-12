//! Clip envelopes on session clips (Live's): they loop with their clip, or on their own length
//! (unlinked), and stop when the track goes back to the arrangement. And the master's
//! automation: its fader follows an envelope on `MASTER_TRACK`, its devices theirs by slot, as a
//! track's do. A slot's envelopes move free-chain devices too.

use ripple_engine::params::DeviceParam;
use ripple_engine::session::SlotEnv;
use ripple_engine::{
    new, Clip, Command, Config, Controller, Engine, Envelope, Param, Sample, SessionClip,
    SlotEntry, SlotInfo, MASTER_TRACK,
};
use std::sync::Arc;

const BEAT: u64 = 24_000; // at 120 bpm

fn engine() -> (Engine, Controller) {
    new(Config {
        max_block: 128,
        tracks: 2,
        clips_per_track: 4,
        queue: 256,
        record_buffer: 1024,
        max_latency: 0,
        voices: 16,
        workers: 0,
        returns: 2,
    })
}

fn run(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    let mut r = vec![0.0; 128];
    for c in out.chunks_mut(128) {
        let n = c.len();
        e.process(c, &mut r[..n]);
    }
    out
}

/// The mean level over `[a, b)`.
fn level(x: &[f32], a: u64, b: u64) -> f32 {
    let s = &x[a as usize..b as usize];
    s.iter().map(|v| v.abs()).sum::<f32>() / s.len() as f32
}

/// A one-beat slot of a constant level on track 0, with `env`, launched at 0 and playing.
fn play_slot(c: &mut Controller, env: Option<SlotEnv>) {
    put_slot(c, 0, env);
    c.send(Command::LaunchSlot {
        track: 0,
        scene: 0,
        at: 0,
        origin: None,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
}

/// The same one-beat slot in scene `scene` of track 0, not launched.
fn put_slot(c: &mut Controller, scene: usize, env: Option<SlotEnv>) {
    let sample = Arc::new(Sample::new(vec![0.5; 400_000], vec![0.5; 400_000]));
    let mut audio = Clip::whole(1, 0, sample);
    audio.len = BEAT;
    c.send(Command::SetSlot {
        track: 0,
        scene,
        slot: Some(Box::new(SlotEntry {
            clip: SessionClip {
                audio: Some(audio),
                midi: None,
                len: BEAT,
                origin: None,
            },
            info: SlotInfo {
                beats: 1.0,
                ..Default::default()
            },
            env: env.map(Arc::new),
        })),
    })
    .unwrap();
}

/// A Utility (kind 5: on, gain dB, ...) at `gain_db` in slot 0 of `track`'s free chain, which
/// runs it alone.
fn utility(c: &mut Controller, track: usize, gain_db: f32) {
    let device = c.device(5, true, &[1.0, gain_db, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert!(device.is_some());
    c.send(Command::SetDevice {
        track,
        slot: 0,
        device,
    })
    .unwrap();
    c.send(Command::SetDeviceOrder {
        track,
        order: ripple_engine::chain::Order::new(&[0]),
    })
    .unwrap();
}

/// The Utility's gain (float 1 of slot 0).
const UTIL_GAIN: Param = Param::Unit { slot: 0, index: 1 };

/// Silent for the first half of `len`, then full: a step.
fn step(len: u64) -> Envelope {
    Envelope::new(vec![
        (0, 0.0),
        (len / 2 - 1, 0.0),
        (len / 2, 1.0),
        (len, 1.0),
    ])
}

#[test]
fn a_slot_volume_envelope_is_heard_each_time_round_its_loop() {
    let (mut e, mut c) = engine();
    play_slot(
        &mut c,
        Some(SlotEnv::new(0, Some(step(BEAT)), None, vec![])),
    );
    let out = run(&mut e, 3 * BEAT as usize);
    for k in 0..3 {
        let s = k * BEAT;
        let quiet = level(&out, s + 1000, s + BEAT / 2 - 1000);
        let loud = level(&out, s + BEAT / 2 + 1000, s + BEAT - 1000);
        assert!(quiet < 0.01, "time {k}: the first half is silent ({quiet})");
        assert!(loud > 0.2, "time {k}: the second half sounds ({loud})");
    }
}

#[test]
fn an_unlinked_envelope_loops_on_its_own_length() {
    let (mut e, mut c) = engine();
    // Two beats long over a one-beat clip: the first beat silent, the second heard.
    let env = SlotEnv::new(2 * BEAT, None, None, vec![(Param::Gain, step(2 * BEAT))]);
    play_slot(&mut c, Some(env));
    let out = run(&mut e, 4 * BEAT as usize);
    for k in 0..4 {
        let s = k * BEAT;
        let l = level(&out, s + 1000, s + BEAT - 1000);
        if k % 2 == 0 {
            assert!(l < 0.01, "beat {k} silent ({l})");
        } else {
            assert!(l > 0.2, "beat {k} heard ({l})");
        }
    }
}

#[test]
fn slot_envelopes_stop_with_the_session() {
    let (mut e, mut c) = engine();
    let env = SlotEnv::new(
        0,
        None,
        None,
        vec![
            (Param::Gain, Envelope::new(vec![(0, 0.0)])),
            (
                Param::Device(DeviceParam::UtilGain),
                Envelope::new(vec![(0, -12.0)]),
            ),
        ],
    );
    play_slot(&mut c, Some(env));
    let out = run(&mut e, BEAT as usize);
    assert!(
        level(&out, 1000, BEAT) < 0.01,
        "the fader is held at silence"
    );
    c.send(Command::BackToArrangement).unwrap();
    run(&mut e, 1024);
    // Back to the arrangement (nothing there): the fader is the track's again.
    assert!(c.status().session(0).playing.is_none());
}

#[test]
fn the_master_fader_follows_its_automation() {
    let (mut e, mut c) = engine();
    play_slot(&mut c, None);
    c.send(Command::SetAutomation {
        track: MASTER_TRACK,
        param: Param::Gain,
        envelope: Some(Arc::new(step(2 * BEAT))),
    })
    .unwrap();
    let out = run(&mut e, 2 * BEAT as usize);
    assert!(level(&out, 1000, BEAT - 1000) < 0.01, "the master is down");
    assert!(level(&out, BEAT + 1000, 2 * BEAT - 1000) > 0.2, "then up");
    // One it hasn't is refused (and handed back).
    c.send(Command::SetAutomation {
        track: MASTER_TRACK,
        param: Param::Pan,
        envelope: Some(Arc::new(step(BEAT))),
    })
    .unwrap();
    run(&mut e, 128);
    assert!(c.status().refused() > 0);
}

#[test]
fn slot_envelopes_move_free_chain_devices_over_the_tracks_automation() {
    let (mut e, mut c) = engine();
    utility(&mut c, 0, 0.0);
    // The track's automation holds the Utility at 0 dB; the slot's envelope puts it at -40.
    c.send(Command::SetAutomation {
        track: 0,
        param: UTIL_GAIN,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0)]))),
    })
    .unwrap();
    let env = SlotEnv::new(
        0,
        None,
        None,
        vec![(UTIL_GAIN, Envelope::new(vec![(0, -40.0)]))],
    );
    play_slot(&mut c, Some(env));
    // The same clip without envelopes, launched on beat 2.
    put_slot(&mut c, 1, None);
    c.send(Command::LaunchSlot {
        track: 0,
        scene: 1,
        at: 2 * BEAT,
        origin: None,
    })
    .unwrap();
    let out = run(&mut e, 3 * BEAT as usize);
    let with_env = level(&out, 1000, BEAT - 1000);
    let without = level(&out, 2 * BEAT + 1000, 3 * BEAT - 1000);
    assert!(without > 0.2, "the automation's 0 dB again ({without})");
    assert!(
        with_env < without * 0.02,
        "the slot's -40 dB wins ({with_env} vs {without})"
    );
}

#[test]
fn the_masters_devices_and_fader_are_automated_by_slot() {
    let (mut e, mut c) = engine();
    play_slot(&mut c, None);
    utility(&mut c, MASTER_TRACK, 0.0);
    // The Utility goes from -60 dB to 0 dB at beat 1, the fader stays up.
    c.send(Command::SetAutomation {
        track: MASTER_TRACK,
        param: UTIL_GAIN,
        envelope: Some(Arc::new(Envelope::new(vec![
            (0, -60.0),
            (BEAT - 1, -60.0),
            (BEAT, 0.0),
        ]))),
    })
    .unwrap();
    c.send(Command::SetAutomation {
        track: MASTER_TRACK,
        param: Param::Gain,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 1.0)]))),
    })
    .unwrap();
    let out = run(&mut e, 2 * BEAT as usize);
    assert!(level(&out, 1000, BEAT - 1000) < 0.01, "the Utility is down");
    assert!(level(&out, BEAT + 1000, 2 * BEAT - 1000) > 0.2, "then up");
    // The fader's automation works with the free chain too.
    c.send(Command::SetAutomation {
        track: MASTER_TRACK,
        param: Param::Gain,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0)]))),
    })
    .unwrap();
    let out = run(&mut e, BEAT as usize);
    assert!(level(&out, 1000, BEAT - 1000) < 0.01, "the fader is down");
    // A fixed device's parameter isn't the master's any more: refused.
    let before = c.status().refused();
    c.send(Command::SetAutomation {
        track: MASTER_TRACK,
        param: Param::Device(DeviceParam::EqLow),
        envelope: Some(Arc::new(step(BEAT))),
    })
    .unwrap();
    run(&mut e, 128);
    assert!(c.status().refused() > before);
}

/// Live 13's envelope clips on return tracks: a return's slot with envelopes only moves its
/// devices while it plays, and stops with it. A return's slot may not hold audio or notes.
#[test]
fn a_returns_envelope_clip_moves_its_devices_while_it_plays() {
    use ripple_engine::RETURN_LANE;
    let (mut e, mut c) = engine();
    // Track 0 plays only into return A (its own fader down, a pre-fader send).
    play_slot(&mut c, None);
    c.send(Command::SetTrackGain {
        track: 0,
        gain: 0.0,
    })
    .unwrap();
    c.send(Command::SetSendPre {
        track: 0,
        send: 0,
        pre: true,
    })
    .unwrap();
    c.send(Command::SetTrackSend {
        track: 0,
        send: 0,
        amount: 1.0,
    })
    .unwrap();
    let ret = RETURN_LANE;
    utility(&mut c, ret, 0.0);
    // Its envelope clip in scene 0 holds the Utility at -40 dB.
    c.send(Command::SetSlot {
        track: ret,
        scene: 0,
        slot: Some(Box::new(SlotEntry {
            clip: SessionClip {
                audio: None,
                midi: None,
                len: BEAT,
                origin: None,
            },
            info: SlotInfo {
                beats: 1.0,
                ..Default::default()
            },
            env: Some(Arc::new(SlotEnv::new(
                0,
                None,
                None,
                vec![(UTIL_GAIN, Envelope::new(vec![(0, -40.0)]))],
            ))),
        })),
    })
    .unwrap();
    c.send(Command::LaunchSlot {
        track: ret,
        scene: 0,
        at: 0,
        origin: None,
    })
    .unwrap();
    let mut out = run(&mut e, BEAT as usize);
    // The page sees what the return plays.
    assert_eq!(
        c.status().session(ret).playing.map(|p| p.scene),
        Some(Some(0))
    );
    // Stopped on beat 2.
    c.send(Command::Launch {
        track: ret,
        clip: None,
        at: 2 * BEAT,
    })
    .unwrap();
    out.extend(run(&mut e, 2 * BEAT as usize));
    let playing = level(&out, 1000, 2 * BEAT - 1000);
    let after = level(&out, 2 * BEAT + 1000, 3 * BEAT - 1000);
    assert!(after > 0.2, "the return at 0 dB again ({after})");
    assert!(
        playing < after * 0.02,
        "the clip's -40 dB ({playing} vs {after})"
    );
    assert!(c.status().session(ret).playing.is_none());
    // Audio on a return's slot is refused.
    let before = c.status().refused();
    put_slot_on(&mut c, ret, 1);
    run(&mut e, 128);
    assert!(c.status().refused() > before);
}

/// The one-beat audio slot in scene `scene` of `track`, not launched.
fn put_slot_on(c: &mut Controller, track: usize, scene: usize) {
    let sample = Arc::new(Sample::new(vec![0.5; 1000], vec![0.5; 1000]));
    let audio = Clip::whole(1, 0, sample);
    c.send(Command::SetSlot {
        track,
        scene,
        slot: Some(Box::new(SlotEntry {
            clip: SessionClip {
                audio: Some(audio),
                midi: None,
                len: BEAT,
                origin: None,
            },
            info: SlotInfo::default(),
            env: None,
        })),
    })
    .unwrap();
}
