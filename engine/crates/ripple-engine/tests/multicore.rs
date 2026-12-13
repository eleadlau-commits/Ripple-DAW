//! The worker pool must not change a single bit of the mix: the same song, played with every
//! track on the audio thread and with independent tracks spread over workers, comes out
//! identical, block by block, through groups, sends, return-to-return sends, sidechains at
//! every tap, Audio From (a track, a return, the master), MIDI From and To, instruments,
//! plug-ins with latency (delay compensation), an Instrument Rack and a Drum Rack (their
//! chains' instruments and effects, pad sends to the rack's returns, choke groups), stems,
//! mutes, solos and routing changes while it plays.

use ripple_engine::chain::{Order, DRUM_RACK, INSTRUMENT_RACK};
use ripple_engine::devices::{Device, GateSettings, SaturatorSettings};
use ripple_engine::fx::{CompSettings, EqSettings};
use ripple_engine::racks::{chain_lane, ChainLayout, Zone};
use ripple_engine::sampler::{Kind, PadSettings, FIRST_PAD};
use ripple_engine::synth::SynthSettings;
use ripple_engine::{
    new, Clip, Command, Config, Engine, Input, MidiClip, Monitor, Note, Notes, Plugin, Sample,
    Slot, Tap, Taps, TrackInput, Transport, MASTER_TRACK, RETURN_LANE,
};
use std::sync::Arc;

/// A plug-in with a delay and some state, so a plug-in that moved threads would show.
struct Lag {
    line: Vec<[f32; 2]>,
    at: usize,
    gain: f32,
}

impl Lag {
    fn new(frames: usize) -> Self {
        Lag {
            line: vec![[0.0; 2]; frames.max(1)],
            at: 0,
            gain: 1.0,
        }
    }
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
            self.gain = 0.999 * self.gain + 0.001 * 0.7;
            l[i] = a * self.gain;
            r[i] = b * self.gain;
        }
    }
    fn latency(&self) -> u32 {
        self.line.len() as u32
    }
}

const TRACKS: usize = 42;

fn engine(workers: usize, max_block: usize) -> (Engine, ripple_engine::Controller) {
    new(Config {
        max_block,
        tracks: TRACKS,
        clips_per_track: 4,
        queue: 8192,
        record_buffer: 1 << 16,
        max_latency: 4096,
        returns: ripple_engine::RETURNS,
        voices: 8,
        workers,
    })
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

/// The song: commands in the order they are sent.
fn song(ctl: &ripple_engine::Controller) -> Vec<Command> {
    let mut c = Vec::new();
    let frames = 48_000 * 3;
    // Groups: 30..33 (32 inside 33), tracks 0..30 feed them.
    for t in 0..30 {
        if t % 5 == 4 {
            // Instrument tracks.
            c.push(Command::SetInstrumentKind {
                track: t,
                kind: match t % 3 {
                    0 => Kind::Synth,
                    1 => Kind::Wavetable,
                    _ => Kind::Fm,
                },
            });
            c.push(Command::SetInstrument {
                track: t,
                synth: Some(SynthSettings::default()),
            });
            let notes: Vec<Note> = (0..40)
                .map(|i| Note {
                    start: i * 3_000,
                    len: 2_500 + (i % 3) * 700,
                    pitch: 40 + ((i * 7 + t as u64) % 36) as u8,
                    velocity: 0.5 + (i % 4) as f32 * 0.1,
                })
                .collect();
            c.push(Command::AddMidiClip {
                track: t,
                clip: MidiClip {
                    id: 1,
                    start: 0,
                    len: frames as u64,
                    notes: Arc::new(Notes::new(notes)),
                },
            });
        } else {
            let amp = if t % 7 == 3 { 0.004 } else { 0.5 };
            c.push(Command::AddClip {
                track: t,
                clip: Clip::whole(1, (t * 37) as u64, noise(t as u32 * 77 + 5, frames, amp)),
            });
        }
        c.push(Command::SetTrackOutput {
            track: t,
            output: Some(30 + t % 3),
        });
        c.push(Command::SetTrackPan {
            track: t,
            pan: (t as f32 / 15.0) - 1.0,
        });
        c.push(Command::SetTrackEq {
            track: t,
            eq: EqSettings {
                on: true,
                cut: 30.0 + t as f32,
                mid_db: -2.0,
                ..Default::default()
            },
        });
        c.push(Command::SetTrackComp {
            track: t,
            comp: CompSettings {
                on: true,
                threshold_db: -24.0,
                ..Default::default()
            },
        });
        if t % 4 == 1 {
            c.push(Command::SetTrackGate {
                track: t,
                gate: GateSettings {
                    on: true,
                    threshold_db: -35.0,
                    ..Default::default()
                },
            });
        }
        if t % 6 == 2 {
            c.push(Command::SetTrackSaturator {
                track: t,
                saturator: SaturatorSettings {
                    on: true,
                    drive_db: 8.0,
                    ..Default::default()
                },
            });
        }
        for send in 0..3 {
            c.push(Command::SetTrackSend {
                track: t,
                send,
                amount: 0.1 + 0.05 * ((t + send) % 4) as f32,
            });
        }
        c.push(Command::SetSendPre {
            track: t,
            send: 2,
            pre: t % 2 == 0,
        });
    }
    c.push(Command::SetTrackOutput {
        track: 32,
        output: Some(33),
    });
    // Sidechains: track 0 keys every other track's compressor (pre FX on some); tracks 1
    // and 2 together key the gates of a few, at their other taps.
    for t in 3..30 {
        c.push(Command::SetSidechainSource {
            track: t,
            key: 0,
            index: 0,
            source: Some(0),
            tap: if t % 3 == 0 {
                Tap::PreFx
            } else {
                Tap::PostMixer
            },
        });
        if t % 4 == 1 {
            for (index, src) in [1usize, 2].into_iter().enumerate() {
                c.push(Command::SetSidechainSource {
                    track: t,
                    key: 1,
                    index,
                    source: Some(src),
                    tap: if src == 1 { Tap::PostFx } else { Tap::PreFx },
                });
            }
        }
    }
    // Delay compensation: plug-ins with latency on a few tracks and a group.
    for (t, lag) in [(5usize, 64usize), (11, 300), (31, 129), (17, 7)] {
        c.push(Command::SetPlugin {
            track: t,
            slot: Slot::Insert(0),
            plugin: Some(Box::new(Lag::new(lag))),
        });
    }
    // Audio From: 34 hears track 6 after its effects, 35 hears group 31, 36 a return (a block
    // late), 37 resamples the master; all monitor.
    for (t, from) in [
        (34usize, (6usize, Tap::PostFx)),
        (35, (31, Tap::PostMixer)),
        (36, (RETURN_LANE + 1, Tap::PostMixer)),
        (37, (MASTER_TRACK, Tap::PostMixer)),
    ] {
        c.push(Command::SetAudioFrom {
            track: t,
            from: Some(from),
        });
        c.push(Command::SetTrackMonitor {
            track: t,
            monitor: Monitor::In,
        });
        c.push(Command::SetTrackArm {
            track: t,
            arm: true,
        });
    }
    // MIDI From and To: 38 plays track 4's notes, track 9's notes go to 39.
    for t in [38usize, 39] {
        c.push(Command::SetInstrumentKind {
            track: t,
            kind: Kind::Synth,
        });
        c.push(Command::SetInstrument {
            track: t,
            synth: Some(SynthSettings::default()),
        });
        c.push(Command::SetTrackMonitor {
            track: t,
            monitor: Monitor::In,
        });
    }
    c.push(Command::SetMidiFrom {
        track: 38,
        from: Some(4),
    });
    c.push(Command::SetInstrumentKind {
        track: 9,
        kind: Kind::Synth,
    });
    c.push(Command::SetInstrument {
        track: 9,
        synth: Some(SynthSettings::default()),
    });
    c.push(Command::AddMidiClip {
        track: 9,
        clip: MidiClip {
            id: 2,
            start: 1000,
            len: frames as u64,
            notes: Arc::new(Notes::new(
                (0..30)
                    .map(|i| Note {
                        start: i * 4_000,
                        len: 3_000,
                        pitch: 60 + (i % 12) as u8,
                        velocity: 0.8,
                    })
                    .collect(),
            )),
        },
    });
    c.push(Command::SetMidiTo {
        track: 9,
        to: Some(39),
    });
    // Return-to-return sends and the interface's input monitored on a track.
    c.push(Command::SetTrackSend {
        track: RETURN_LANE,
        send: 3,
        amount: 0.4,
    });
    c.push(Command::SetTrackSend {
        track: RETURN_LANE + 1,
        send: 2,
        amount: 0.3,
    });
    c.push(Command::SetTrackInput {
        track: 33,
        input: Some(TrackInput {
            channel: 0,
            stereo: true,
        }),
    });
    c.push(Command::SetTrackMonitor {
        track: 33,
        monitor: Monitor::In,
    });
    racks(ctl, &mut c, frames as u64);
    c.push(Command::SetRecording(true));
    c.push(Command::SetTaps(Some(Box::new(Taps::new(
        &[3, 31, RETURN_LANE + 2, 40, 41],
        8192,
    )))));
    c.push(Command::Play);
    c
}

/// An EQ in a free-chain slot (for a rack's chain or return).
const EQ: [f32; 9] = [1.0, 40.0, 120.0, 2.0, 1000.0, -3.0, 0.9, 8000.0, 1.5];

/// Track `track` playing `notes` (pitch, start) through a rack of `code` in slot 0 of its free
/// chain, with `layout`.
fn rack(
    ctl: &ripple_engine::Controller,
    c: &mut Vec<Command>,
    track: usize,
    code: u16,
    layout: ChainLayout,
    notes: Vec<Note>,
) {
    c.push(Command::SetInstrument {
        track,
        synth: Some(SynthSettings::default()),
    });
    c.push(Command::SetDevice {
        track,
        slot: 0,
        device: ctl.device(code, true, &[]),
    });
    // Slots 1.. hold EQs for the chains' and the returns' orders.
    for slot in 1..=8 {
        let mut eq = EQ;
        eq[5] = -6.0 + slot as f32;
        c.push(Command::SetDevice {
            track,
            slot,
            device: ctl.device(1, true, &eq),
        });
    }
    c.push(Command::SetChainLayout {
        track,
        slot: 0,
        layout: Box::new(layout),
    });
    c.push(Command::SetDeviceOrder {
        track,
        order: Order::new(&[0]),
    });
    c.push(Command::AddMidiClip {
        track,
        clip: MidiClip {
            id: 3,
            start: 500,
            len: 48_000 * 3,
            notes: Arc::new(Notes::new(notes)),
        },
    });
}

/// Track 40: an Instrument Rack of three chains (a synth, a wavetable, an FM synth) split by
/// key and velocity, each with an EQ, into group 31 and sending to the returns. Track 41: a
/// Drum Rack of four pads (Drum Samplers), two in a choke group, sending to the rack's two
/// returns, with the track's own sends too.
fn racks(ctl: &ripple_engine::Controller, c: &mut Vec<Command>, frames: u64) {
    let mut l = ChainLayout {
        count: 3,
        ..Default::default()
    };
    for (i, spec) in l.chains.iter_mut().take(3).enumerate() {
        let lo = 36.0 + 12.0 * i as f32;
        spec.key = Zone::new(lo, lo + 17.0, 3.0, 3.0);
        spec.vel = if i == 1 {
            Zone::new(0.0, 100.0, 0.0, 20.0)
        } else {
            Zone::default()
        };
        spec.pan = i as f32 * 0.6 - 0.6;
        spec.volume = 0.8;
        spec.order = Order::new(&[1 + i as u16]);
    }
    let notes = (0..48)
        .map(|i| Note {
            start: i * 2_700,
            len: 2_000 + (i % 4) * 900,
            pitch: 36 + ((i * 5) % 48) as u8,
            velocity: 0.4 + (i % 6) as f32 * 0.1,
        })
        .collect();
    rack(ctl, c, 40, INSTRUMENT_RACK, l, notes);
    for (i, kind) in [Kind::Synth, Kind::Wavetable, Kind::Fm]
        .into_iter()
        .enumerate()
    {
        let track = chain_lane(40, i);
        c.push(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        });
        c.push(Command::SetInstrumentKind { track, kind });
    }
    c.push(Command::SetTrackOutput {
        track: 40,
        output: Some(31),
    });
    for send in 0..2 {
        c.push(Command::SetTrackSend {
            track: 40,
            send,
            amount: 0.3,
        });
    }

    let mut l = ChainLayout {
        count: 4,
        return_count: 2,
        ..Default::default()
    };
    for (pad, spec) in l.chains.iter_mut().take(4).enumerate() {
        let note = (FIRST_PAD as usize + pad) as f32;
        spec.key = Zone::new(note, note, 0.0, 0.0);
        spec.play = FIRST_PAD;
        spec.pan = pad as f32 / 2.0 - 0.75;
        spec.choke = (pad >= 2) as u8;
        spec.sends = [0.0; ripple_engine::racks::RETURNS];
        spec.sends[0] = 0.2 + 0.2 * pad as f32;
        spec.sends[1] = if pad % 2 == 0 { 0.5 } else { 0.0 };
        spec.order = Order::new(&[1 + pad as u16]);
    }
    l.returns[0].order = Order::new(&[5]);
    l.returns[0].pan = 0.7;
    l.returns[1].order = Order::new(&[6]);
    l.returns[1].volume = 0.6;
    let notes = (0..96)
        .map(|i| Note {
            start: i * 1_500,
            len: 600,
            pitch: FIRST_PAD + ((i * 3) % 4) as u8,
            velocity: 0.5 + (i % 5) as f32 * 0.1,
        })
        .filter(|n| n.start < frames)
        .collect();
    rack(ctl, c, 41, DRUM_RACK, l, notes);
    for pad in 0..4u32 {
        let track = chain_lane(41, pad as usize);
        c.push(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        });
        c.push(Command::SetInstrumentKind {
            track,
            kind: Kind::Drums,
        });
        c.push(Command::SetDrumPadSample {
            track,
            pad: 0,
            sample: Some(noise(pad * 991 + 3, 9_000, 0.6)),
        });
        c.push(Command::SetDrumPad {
            track,
            pad: 0,
            settings: PadSettings {
                tune: pad as f32 - 1.5,
                ..Default::default()
            },
        });
    }
    for send in 1..3 {
        c.push(Command::SetTrackSend {
            track: 41,
            send,
            amount: 0.25,
        });
    }
}

/// Changes while it plays, by block.
fn change(block: usize) -> Vec<Command> {
    match block {
        40 => vec![Command::SetTrackMute {
            track: 7,
            mute: true,
        }],
        60 => vec![Command::SetTrackSolo {
            track: 31,
            solo: true,
        }],
        90 => vec![
            Command::SetTrackSolo {
                track: 31,
                solo: false,
            },
            Command::SetTrackOutput {
                track: 12,
                output: None,
            },
            Command::SetSidechain {
                track: 14,
                device: Device::Comp,
                source: Some(12),
                pre: true,
            },
        ],
        130 => vec![Command::Seek(20_000)],
        170 => vec![Command::SetTrackMute {
            track: 7,
            mute: false,
        }],
        _ => Vec::new(),
    }
}

/// Plays the song for `blocks` blocks of varying sizes and returns every frame of the output
/// and the stems.
fn play(workers: usize) -> (Vec<f32>, Vec<f32>) {
    let mut racks = [0.0f32; 2];
    let mut pads = 0;
    let max_block = 256;
    let (mut e, mut ctl) = engine(workers, max_block);
    for cmd in song(&ctl) {
        assert!(ctl.send(cmd).is_ok());
    }
    let input: Vec<f32> = (0..2 * 1024)
        .map(|i| ((i as f32) * 0.013).sin() * 0.3)
        .collect();
    let mut out = Vec::new();
    let mut stems = Vec::new();
    let mut l = vec![0.0f32; 1024];
    let mut r = vec![0.0f32; 1024];
    for b in 0..220 {
        for cmd in change(b) {
            assert!(ctl.send(cmd).is_ok());
        }
        let n = [128, 64, 256, 37, 300, 1][b % 6];
        let inp = Input {
            data: &input[..2 * n],
            channels: 2,
            frames: n,
        };
        e.process_with_input(inp, &mut l[..n], &mut r[..n]);
        out.extend_from_slice(&l[..n]);
        out.extend_from_slice(&r[..n]);
        if let Some(t) = e.taps() {
            for k in 0..t.len() {
                stems.extend_from_slice(t.channel(k, 0));
                stems.extend_from_slice(t.channel(k, 1));
                if k >= 3 {
                    racks[k - 3] += t.channel(k, 0).iter().map(|x| x.abs()).sum::<f32>();
                }
            }
        }
        pads |= ctl.status().take_track_pads(41);
        ctl.collect();
    }
    let _ = ctl.take_recordings();
    assert_eq!(ctl.status().refused(), 0, "every command was taken");
    assert!(
        racks.iter().all(|&e| e > 1.0),
        "both racks sound: {racks:?}"
    );
    assert_eq!(pads & 0b1111, 0b1111, "every pad of the Drum Rack was hit");
    (out, stems)
}

#[test]
fn workers_make_the_same_mix_bit_for_bit() {
    let (one, one_stems) = play(0);
    assert!(one.iter().any(|&x| x.abs() > 0.01), "the song sounds");
    assert!(one.iter().all(|x| x.is_finite()));
    for workers in [1, 3] {
        let (many, many_stems) = play(workers);
        assert_eq!(one.len(), many.len());
        let first = one
            .iter()
            .zip(&many)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(
            first, None,
            "{workers} workers: differs at sample {first:?}"
        );
        assert!(
            one_stems
                .iter()
                .zip(&many_stems)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "{workers} workers: the stems differ"
        );
    }
}

/// The song at one callback length (as an audio interface calls), with a loop, with or without
/// anticipative processing; every frame of the output and the stems, and how many tracks were
/// rendered ahead.
fn play_steady(workers: usize, ahead: bool, block: usize) -> (Vec<f32>, Vec<f32>, u64) {
    let (out, stems, s, _) = play_deep(workers, ahead, block, 1, false, true, false);
    (out, stems, s.tracks)
}

/// [`play_steady`] with the tracks up to `depth` blocks ahead (M23); with `map`, under a tempo
/// map that ramps (the blocks ahead each have their own tempo); without `live`, with no track
/// monitoring or armed (one that is keeps every track one block ahead). The callbacks come with
/// a short gap after each when `depth` is over one, so the workers get ahead.
fn play_deep(
    workers: usize,
    ahead: bool,
    block: usize,
    depth: usize,
    map: bool,
    live: bool,
    size: bool,
) -> (Vec<f32>, Vec<f32>, ripple_engine::ahead::AheadStats, usize) {
    let (mut e, mut ctl) = engine(workers, 256);
    e.set_anticipative(ahead);
    if size {
        // Rings for this block and depth (M25), not for the engine's 256 frames.
        e.size_ahead(depth, block);
    } else {
        e.set_anticipative_depth(depth);
    }
    for cmd in song(&ctl) {
        if !live
            && matches!(
                cmd,
                Command::SetTrackArm { .. } | Command::SetTrackMonitor { .. }
            )
        {
            continue;
        }
        assert!(ctl.send(cmd).is_ok());
    }
    if map {
        let m = ripple_engine::TempoMap::new(
            0,
            &[(0.0, 120.0, true), (16.0, 97.0, false), (40.0, 133.0, true)],
            &[(4, 4)],
        );
        assert!(ctl.send(Command::SetTempoMap(Some(Arc::new(m)))).is_ok());
    }
    // Half the keyed tracks lose their key (a keyed track runs live): they go ahead.
    for t in (4..30)
        .filter(|t| t % 4 != 1 && t % 2 == 0)
        .chain([5, 11, 17])
    {
        let cmd = Command::SetSidechainSource {
            track: t,
            key: 0,
            index: 0,
            source: None,
            tap: Tap::PostMixer,
        };
        assert!(ctl.send(cmd).is_ok());
    }
    // A loop whose end falls inside a callback (that callback runs live) and on one.
    assert!(ctl
        .send(Command::SetLoop(Some((
            3_000,
            3_000 + 97 * block as u64 + 41
        ))))
        .is_ok());
    let input: Vec<f32> = (0..2 * block)
        .map(|i| ((i as f32) * 0.013).sin() * 0.3)
        .collect();
    let (mut out, mut stems) = (Vec::new(), Vec::new());
    let (mut l, mut r) = (vec![0.0f32; block], vec![0.0f32; block]);
    // Past the second the setup's commands keep their tracks live, then 300 blocks more.
    for _ in 0..ripple_engine::ahead::HOLD as usize / block + 300 {
        let inp = Input {
            data: &input,
            channels: 2,
            frames: block,
        };
        e.process_with_input(inp, &mut l, &mut r);
        out.extend_from_slice(&l);
        out.extend_from_slice(&r);
        if let Some(t) = e.taps() {
            for k in 0..t.len() {
                stems.extend_from_slice(t.channel(k, 0));
                stems.extend_from_slice(t.channel(k, 1));
            }
        }
        if ahead && depth > 1 {
            std::thread::sleep(std::time::Duration::from_micros(1500));
        }
    }
    let s = e.ahead_stats();
    assert_eq!(s.missed, 0, "every block came as predicted");
    (out, stems, s, e.ahead_ring_bytes())
}

#[test]
fn tracks_rendered_ahead_make_the_same_mix_bit_for_bit() {
    for block in [128, 64] {
        let (one, one_stems, none) = play_steady(0, false, block);
        assert_eq!(none, 0);
        assert!(one.iter().any(|&x| x.abs() > 0.01), "the song sounds");
        for workers in [1, 3] {
            let (many, many_stems, ahead) = play_steady(workers, true, block);
            assert!(
                ahead > 10 * 300,
                "{workers} workers: tracks went ahead ({ahead})"
            );
            let first = one
                .iter()
                .zip(&many)
                .position(|(a, b)| a.to_bits() != b.to_bits());
            assert_eq!(
                first, None,
                "{workers} workers, {block} frames: differs at sample {first:?}"
            );
            assert!(
                one_stems
                    .iter()
                    .zip(&many_stems)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{workers} workers: the stems differ"
            );
        }
    }
}

#[test]
fn tracks_rendered_several_blocks_ahead_make_the_same_mix_bit_for_bit() {
    for (block, depth, map) in [(128, 4, false), (64, 8, false), (128, 8, true)] {
        let (one, one_stems, _, _) = play_deep(0, false, block, 1, map, false, false);
        let (many, many_stems, s, _) = play_deep(3, true, block, depth, map, false, false);
        assert!(s.tracks > 10 * 300, "tracks went ahead: {s:?}");
        assert!(s.deepest > 1, "more than a block ahead: {s:?}");
        let first = one
            .iter()
            .zip(&many)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(
            first, None,
            "{block} frames, {depth} deep, map {map}: differs at sample {first:?}"
        );
        assert!(
            one_stems
                .iter()
                .zip(&many_stems)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "{block} frames, {depth} deep: the stems differ"
        );
    }
}

/// M25: rings sized for the block and the depth (and its growth) hold what the engine's own
/// did, for a fraction of the memory, bit for bit; the depth reported is at least the one asked.
#[test]
fn rings_sized_by_depth_make_the_same_mix_bit_for_bit() {
    for (block, depth, map) in [(64, 4, false), (128, 2, true)] {
        let (one, _, _, _) = play_deep(0, false, block, 1, map, false, false);
        let (_, _, _, full) = play_deep(3, true, block, depth, map, false, false);
        let (many, _, s, sized) = play_deep(3, true, block, depth, map, false, true);
        assert!(s.tracks > 10 * 300, "tracks went ahead: {s:?}");
        assert!(s.deepest > 1, "more than a block ahead: {s:?}");
        assert!(s.depth as usize >= depth, "{s:?}");
        assert!(
            sized * 2 <= full,
            "{block} frames, {depth} deep: {sized} bytes against {full}"
        );
        let first = one
            .iter()
            .zip(&many)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(
            first, None,
            "{block} frames, {depth} deep: differs at {first:?}"
        );
    }
}

/// Every track ahead eight blocks deep (with gaps between the callbacks), track 5 with an
/// input. Arming it (Monitor Auto) puts its input on the air from the second block, and the
/// other tracks fall back to one block ahead.
#[test]
fn arming_switches_a_track_to_live_within_one_block() {
    let (mut e, mut ctl) = engine(3, 128);
    e.set_anticipative(true);
    e.set_anticipative_depth(8);
    let sample = noise(7, 48_000 * 20, 0.5);
    for t in 0..TRACKS {
        ctl.send(Command::SetTrackGain {
            track: t,
            gain: if t == 5 { 1.0 } else { 0.0 },
        })
        .unwrap();
        if t != 5 {
            ctl.send(Command::AddClip {
                track: t,
                clip: Clip::whole(1, 0, sample.clone()),
            })
            .unwrap();
        }
    }
    // Track 5 plays an empty clip far off, so it is rendered ahead too.
    ctl.send(Command::AddClip {
        track: 5,
        clip: Clip::whole(1, 48_000 * 60, noise(3, 64, 0.0)),
    })
    .unwrap();
    ctl.send(Command::SetTrackInput {
        track: 5,
        input: Some(TrackInput {
            channel: 0,
            stereo: true,
        }),
    })
    .unwrap();
    ctl.send(Command::Play).unwrap();
    let input = vec![0.25f32; 2 * 128];
    let inp = || Input {
        data: &input,
        channels: 2,
        frames: 128,
    };
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    let gap = || std::thread::sleep(std::time::Duration::from_micros(400));
    let mut deepest = 0;
    for _ in 0..(ripple_engine::ahead::HOLD as usize / 128 + 40) {
        e.process_with_input(inp(), &mut l, &mut r);
        gap();
        deepest = deepest.max(e.ahead_depth_now());
    }
    assert!(deepest >= 4, "the tracks went deep ({deepest})");
    assert!(l.iter().all(|&x| x == 0.0), "nothing heard yet");
    let before = e.ahead_stats().tracks;
    e.process_with_input(inp(), &mut l, &mut r);
    assert_eq!(
        e.ahead_stats().tracks - before,
        TRACKS as u64,
        "track 5 is ahead too, one block deep"
    );
    gap();
    ctl.send(Command::SetTrackArm {
        track: 5,
        arm: true,
    })
    .unwrap();
    // The block rendered before the arm plays; the next hears the input.
    e.process_with_input(inp(), &mut l, &mut r);
    assert!(l.iter().all(|&x| x == 0.0));
    gap();
    let n = e.ahead_stats().tracks;
    e.process_with_input(inp(), &mut l, &mut r);
    assert!(l[127] != 0.0, "the input is heard in the next block");
    assert_eq!(e.ahead_stats().tracks - n, (TRACKS - 1) as u64);
    // The others drain to one block ahead, and stay there while it is armed.
    for _ in 0..12 {
        gap();
        e.process_with_input(inp(), &mut l, &mut r);
    }
    gap();
    assert!(e.ahead_depth_now() <= 1, "one block ahead while armed");
    assert_eq!(e.ahead_stats().missed, 0);
}

/// A clip of noise on every track, every fader down, the song rolling at 128 frames, every
/// track ahead.
fn lone_track(ahead: bool) -> (Engine, ripple_engine::Controller) {
    let (mut e, mut ctl) = engine(3, 128);
    e.set_anticipative(ahead);
    for t in 0..TRACKS {
        ctl.send(Command::SetTrackGain {
            track: t,
            gain: 0.0,
        })
        .unwrap();
    }
    // Every track has the clip; only track 0 is heard.
    let sample = noise(7, 48_000 * 20, 0.5);
    for t in 0..TRACKS {
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1, 0, sample.clone()),
        })
        .unwrap();
    }
    ctl.send(Command::Play).unwrap();
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    // Past the HOLD of the setup's commands, so the track is ahead.
    for _ in 0..(ripple_engine::ahead::HOLD as usize / 128 + 4) {
        e.process(&mut l, &mut r);
    }
    (e, ctl)
}

#[test]
fn a_touch_or_an_arm_is_heard_in_the_next_block() {
    let (mut e, mut ctl) = lone_track(true);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    let before = e.ahead_stats().tracks;
    e.process(&mut l, &mut r);
    assert!(e.ahead_stats().tracks > before, "the tracks are ahead");
    // Track 0 comes up: the block already rendered plays as it was, the next has it.
    let (mut same, _cs) = lone_track(true);
    let (mut l2, mut r2) = (vec![0.0; 128], vec![0.0; 128]);
    same.process(&mut l2, &mut r2);
    ctl.send(Command::SetTrackGain {
        track: 0,
        gain: 1.0,
    })
    .unwrap();
    e.process(&mut l, &mut r);
    same.process(&mut l2, &mut r2);
    assert!(l.iter().all(|&x| x == 0.0) && l2.iter().all(|&x| x == 0.0));
    e.process(&mut l, &mut r);
    let mid = l[64].abs() + l[127].abs();
    assert!(mid > 0.0, "the gain is heard in the next block");
    // It was touched: it stays live (not rendered ahead) for a while.
    let n = e.ahead_stats().tracks;
    e.process(&mut l, &mut r);
    assert_eq!(e.ahead_stats().tracks - n, (TRACKS - 1) as u64);
    // An arm with monitoring (a live input) takes a track out of the ahead set at once.
    let (mut e, mut ctl) = lone_track(true);
    ctl.send(Command::SetTrackMonitor {
        track: 5,
        monitor: Monitor::In,
    })
    .unwrap();
    ctl.send(Command::SetTrackInput {
        track: 5,
        input: Some(TrackInput {
            channel: 0,
            stereo: true,
        }),
    })
    .unwrap();
    e.process(&mut l, &mut r);
    let n = e.ahead_stats().tracks;
    e.process(&mut l, &mut r);
    assert_eq!(e.ahead_stats().tracks - n, (TRACKS - 1) as u64);
    // The same engine without ahead and with: the same output while nothing changes.
    let (mut a, _ca) = lone_track(false);
    let (mut b, _cb) = lone_track(true);
    let (mut l2, mut r2) = (vec![0.0; 128], vec![0.0; 128]);
    for _ in 0..50 {
        a.process(&mut l, &mut r);
        b.process(&mut l2, &mut r2);
        assert!(l.iter().zip(&l2).all(|(x, y)| x.to_bits() == y.to_bits()));
    }
}

#[test]
fn a_seek_while_tracks_are_ahead_waits_a_block_and_runs_live() {
    let (mut e, mut ctl) = lone_track(true);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    let at = e.position();
    ctl.send(Command::Seek(10_000)).unwrap();
    e.process(&mut l, &mut r);
    // The block rendered ahead played on from where it was.
    assert_eq!(e.position(), at + 128);
    let n = e.ahead_stats();
    e.process(&mut l, &mut r);
    assert_eq!(e.position(), 10_000 + 128);
    assert_eq!(e.ahead_stats().blocks, n.blocks, "that block ran live");
    assert_eq!(e.ahead_stats().missed, 0);
}

/// Heavy racks on a few tracks: an Audio Effect Rack of six chains, a Multiband Rack of four
/// bands and a Mid-Side Rack, each chain with six EQs (heavy enough unoptimised; the bench's
/// rows time it in release). Each rack's 32 macros move its chains' EQs on curves (macro 1
/// modulating macro 32), and the macros move while it plays.
fn heavy_racks(workers: usize, ahead: bool) -> Vec<f32> {
    use ripple_engine::chain::{
        rack_defaults, DeviceParams, MacroMap, RackLayout, FLOATS, MACROS, RACK, SPLIT_AT,
    };
    let mut racks = Vec::new();
    let (mut e, mut ctl) = engine(workers, 128);
    e.set_anticipative(ahead);
    let eq = [1.0, 40.0, 120.0, 2.0, 1000.0, -3.0, 0.9, 8000.0, 1.5];
    let splits: [[f32; 5]; 3] = [
        [0.0; 5],
        [1.0, 4.0, 200.0, 1000.0, 5000.0],
        [2.0, 0.0, 0.0, 0.0, 0.0],
    ];
    for (t, split) in splits.iter().enumerate() {
        let chains = [6usize, 4, 2][t];
        ctl.send(Command::AddClip {
            track: t,
            clip: Clip::whole(1, 0, noise(t as u32 * 31 + 3, 48_000 * 10, 0.3)),
        })
        .unwrap();
        let mut rack = [0.0f32; FLOATS];
        rack_defaults(&mut rack);
        rack[SPLIT_AT..SPLIT_AT + 5].copy_from_slice(split);
        let device = ctl.device(RACK, true, &rack);
        ctl.send(Command::SetDevice {
            track: t,
            slot: 0,
            device,
        })
        .unwrap();
        let mut layout = RackLayout {
            count: chains as u8,
            ..Default::default()
        };
        for (c, chain) in layout.chains.iter_mut().enumerate().take(chains) {
            let mut order = [0u16; 6];
            for (k, o) in order.iter_mut().enumerate() {
                let mut eq = eq;
                eq[4] = 300.0 * (1 + c + k) as f32;
                let slot = 1 + 6 * c + k;
                let device = ctl.device(1, true, &eq);
                ctl.send(Command::SetDevice {
                    track: t,
                    slot,
                    device,
                })
                .unwrap();
                *o = slot as u16;
            }
            *chain = Order::new(&order);
        }
        // Macro 32 sets the first chain's first EQ's gain on a power curve, macro 1 adds to
        // macro 32, macro 2 sweeps the second chain's last EQ on an S-curve (log).
        layout.map_count = 3;
        layout.maps[0] = MacroMap {
            macro_index: MACROS as u8 - 1,
            target: 1,
            param: 5,
            min: -9.0,
            max: 9.0,
            curve: 1.0 / 3.0,
            ..Default::default()
        };
        layout.maps[1] = MacroMap {
            macro_index: 0,
            target: 0,
            param: MACROS as u32 - 1,
            min: 0.0,
            max: 0.5,
            ..Default::default()
        };
        layout.maps[2] = MacroMap {
            macro_index: 1,
            target: 12,
            param: 4,
            min: 200.0,
            max: 6000.0,
            log: true,
            curve: 0.4,
            s_curve: true,
        };
        racks.push(rack);
        ctl.send(Command::SetRackLayout {
            track: t,
            slot: 0,
            layout: Box::new(layout),
        })
        .unwrap();
        ctl.send(Command::SetDeviceOrder {
            track: t,
            order: Order::new(&[0]),
        })
        .unwrap();
        let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
        e.process(&mut l, &mut r);
    }
    ctl.send(Command::Play).unwrap();
    let mut out = Vec::new();
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    for block in 0..ripple_engine::ahead::HOLD as usize / 128 + 100 {
        if block % 50 == 25 {
            for (t, rack) in racks.iter_mut().enumerate() {
                let x = (block / 50 + t) as f32;
                rack[0] = (x * 0.37).fract();
                rack[1] = (x * 0.61).fract();
                rack[MACROS - 1] = (x * 0.23).fract();
                ctl.send(Command::SetDeviceParams {
                    track: t,
                    slot: 0,
                    params: Box::new(DeviceParams::new(true, rack)),
                })
                .unwrap();
            }
        }
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
        out.extend_from_slice(&r);
        ctl.collect();
    }
    out
}

#[test]
fn heavy_racks_run_their_chains_side_by_side_bit_for_bit() {
    let one = heavy_racks(0, false);
    assert!(one.iter().any(|&x| x.abs() > 0.01), "the racks sound");
    let before = ripple_engine::parchains::spread();
    for (workers, ahead) in [(3, false), (3, true)] {
        let many = heavy_racks(workers, ahead);
        let first = one
            .iter()
            .zip(&many)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(first, None, "{workers} workers, ahead {ahead}: differs");
    }
    assert!(
        ripple_engine::parchains::spread() > before,
        "some racks ran their chains on more than one thread"
    );
}

/// Track 39: a Round Robin Instrument Rack of six chains (synths, wavetables and FM synths
/// taking turns), each with an EQ, playing overlapping chords: each note-on's chain is picked
/// before the chains run, so the picks hold however the chains are spread over threads.
fn round_robin_rack(ctl: &ripple_engine::Controller, c: &mut Vec<Command>) {
    let mut l = ChainLayout {
        count: 6,
        round_robin: true,
        ..Default::default()
    };
    for (i, spec) in l.chains.iter_mut().take(6).enumerate() {
        spec.pan = i as f32 * 0.4 - 1.0;
        spec.volume = 0.7;
        spec.order = Order::new(&[1 + i as u16]);
    }
    // Chain 6 takes only the low notes (Round Robin passes it over for the others).
    l.chains[5].key = Zone::new(0.0, 55.0, 0.0, 0.0);
    let notes = (0..120)
        .map(|i| Note {
            start: (i / 3) * 3_100 + (i % 3) * 7,
            len: 1_500 + (i % 5) * 1_100,
            pitch: 48 + ((i * 7) % 24) as u8,
            velocity: 0.5 + (i % 4) as f32 * 0.1,
        })
        .collect();
    rack(ctl, c, 39, INSTRUMENT_RACK, l, notes);
    for i in 0..6 {
        let track = chain_lane(39, i);
        c.push(Command::SetInstrument {
            track,
            synth: Some(SynthSettings::default()),
        });
        let kind = [Kind::Synth, Kind::Wavetable, Kind::Fm][i % 3];
        c.push(Command::SetInstrumentKind { track, kind });
    }
}

/// The song's Instrument Rack and Drum Rack alone (tracks 40 and 41), and a Round Robin
/// Instrument Rack (track 39), played steadily.
fn instrument_racks(workers: usize, ahead: bool) -> Vec<f32> {
    let (mut e, mut ctl) = engine(workers, 128);
    e.set_anticipative(ahead);
    let mut c = Vec::new();
    racks(&ctl, &mut c, 48_000 * 3);
    round_robin_rack(&ctl, &mut c);
    for cmd in c {
        assert!(ctl.send(cmd).is_ok());
    }
    ctl.send(Command::Play).unwrap();
    let mut out = Vec::new();
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    for _ in 0..ripple_engine::ahead::HOLD as usize / 128 + 200 {
        e.process(&mut l, &mut r);
        out.extend_from_slice(&l);
        out.extend_from_slice(&r);
        ctl.collect();
    }
    out
}

#[test]
fn instrument_and_drum_rack_chains_side_by_side_bit_for_bit() {
    let one = instrument_racks(0, false);
    assert!(one.iter().any(|&x| x.abs() > 0.01), "the racks sound");
    let before = ripple_engine::parchains::waves();
    for (workers, ahead) in [(3, false), (3, true)] {
        let many = instrument_racks(workers, ahead);
        let first = one
            .iter()
            .zip(&many)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(first, None, "{workers} workers, ahead {ahead}: differs");
    }
    assert!(
        ripple_engine::parchains::waves() > before,
        "the racks' chains ran on more than one thread"
    );
}

/// The CV LFO's settings, sending to output `out` (0: none).
fn lfo_floats(out: u8) -> (u16, Vec<f32>) {
    use ripple_engine::kinds::cv_lfo;
    use ripple_engine::modulators::LfoSettings;
    let s = cv_lfo::CvLfoSettings {
        lfo: LfoSettings {
            on: true,
            hz: 3.0,
            ..Default::default()
        },
        out,
        ..Default::default()
    };
    (cv_lfo::CODE, s.to_floats().to_vec())
}

/// Track 0 plays a clip through `device` (M23 W3's CV set, on W2's bus); the engine on an
/// interface (`io`) or not. Every callback's mix and what reached output 1, how deep the track
/// went ahead (eight blocks asked, with gaps between the callbacks) and its blocks ahead.
fn cv_track(
    workers: usize,
    ahead: bool,
    device: (u16, Vec<f32>),
    io: bool,
) -> (Vec<f32>, Vec<f32>, u64, u64) {
    use ripple_engine::external;
    let bus = external::open();
    bus.attach(2, 4);
    let (mut e, mut ctl) = engine(workers, 128);
    e.set_interface(io);
    e.set_anticipative(ahead);
    e.set_anticipative_depth(8);
    ctl.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, noise(11, 48_000 * 20, 0.4)),
    })
    .unwrap();
    let device = ctl.device(device.0, true, &device.1);
    assert!(device.is_some());
    ctl.send(Command::SetDevice {
        track: 0,
        slot: 0,
        device,
    })
    .unwrap();
    ctl.send(Command::SetDeviceOrder {
        track: 0,
        order: ripple_engine::chain::Order::new(&[0]),
    })
    .unwrap();
    ctl.send(Command::Play).unwrap();
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    let (mut mix, mut cv, mut deepest) = (Vec::new(), Vec::new(), 0);
    let mut frame = 0u64;
    for _ in 0..(ripple_engine::ahead::HOLD as usize / 128 + 200) {
        e.process(&mut l, &mut r);
        mix.extend_from_slice(&l);
        mix.extend_from_slice(&r);
        let mut o = [0.0f32; 128];
        bus.take_output(frame, 0, &mut o);
        cv.extend_from_slice(&o);
        frame += 128;
        if ahead {
            std::thread::sleep(std::time::Duration::from_micros(400));
        }
        deepest = deepest.max(e.ahead_depth_now());
    }
    let s = e.ahead_stats();
    assert_eq!(s.missed, 0);
    (mix, cv, deepest, s.tracks)
}

/// On an interface, a track whose CV device sends to it every block (`Unit::always`) goes one
/// block ahead at most, and what it sends and plays is bit for bit the one-thread run's;
/// without the output the same track goes deep. One whose device hears the interface (CV In:
/// `Unit::live_only`) runs in the callback; with no interface it may go ahead (it hears
/// silence there).
#[test]
fn a_track_sending_cv_goes_one_block_ahead_and_stays_the_same() {
    let (one, one_cv, _, _) = cv_track(0, false, lfo_floats(1), true);
    let (many, many_cv, deepest, _) = cv_track(3, true, lfo_floats(1), true);
    assert!(one_cv.iter().any(|&x| x != 0.0), "the LFO reaches output 1");
    assert!(one.iter().any(|&x| x.abs() > 0.01), "the clip sounds");
    assert!(deepest <= 1, "one block ahead at most ({deepest})");
    let first = one
        .iter()
        .zip(&many)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(first, None, "the mix differs at sample {first:?}");
    let first = one_cv
        .iter()
        .zip(&many_cv)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(first, None, "the CV differs at sample {first:?}");
    let (_, quiet, deep, _) = cv_track(3, true, lfo_floats(0), true);
    assert!(quiet.iter().all(|&x| x == 0.0));
    assert!(deep >= 4, "without an output the track goes deep ({deep})");

    use ripple_engine::kinds::cv_in;
    let cv_in = cv_in::CvInSettings {
        on: true,
        input: 1,
        ..Default::default()
    };
    let cv_in = (cv_in::CODE, cv_in.to_floats().to_vec());
    let (_, _, _, ahead) = cv_track(3, true, cv_in.clone(), true);
    assert_eq!(
        ahead, 0,
        "a track hearing the interface runs in the callback"
    );
    let (_, _, deep, ahead) = cv_track(3, true, cv_in, false);
    assert!(
        ahead > 0 && deep >= 4,
        "with no interface it goes ahead ({ahead}, {deep})"
    );
}

/// M25: the depth adapts. Callbacks back to back leave the workers no gap, so they fall behind
/// and the depth grows past the two blocks asked (by [`ripple_engine::ahead::ADAPT_EXTRA`] at
/// most); the mix is the same whatever the depth.
///
/// Whether the workers fall behind is a race with two steady states (M28 integration: it
/// failed on CI's Windows runners about every other run, `behind: 0, depth: 2`, and locally
/// about one run in twelve): either they fall behind at every callback, or, from a lucky start,
/// they keep up with every one for the whole run (the callback's own work, its commits and the
/// mix, takes about as long as the workers' share). Making the tracks heavier doesn't change
/// that (a run takes as long with a Roar on every silent track). So a run that kept up is
/// played again on a fresh engine, up to [`DEPTH_TRIES`] times: only a run in which the workers
/// fell behind says anything about the depth, and in each such run it must have grown.
const DEPTH_TRIES: usize = 8;

#[test]
fn the_depth_grows_while_the_workers_fall_behind() {
    let mut runs = Vec::new();
    for _ in 0..DEPTH_TRIES {
        let (mut e, _ctl) = lone_track(true);
        e.set_anticipative_depth(2);
        let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
        for _ in 0..200 {
            e.process(&mut l, &mut r);
        }
        let s = e.ahead_stats();
        if s.behind > 0 {
            assert!(s.depth > 2, "{s:?}");
            assert!(s.depth as usize <= 2 + ripple_engine::ahead::ADAPT_EXTRA);
            return;
        }
        runs.push(s);
    }
    panic!("the workers kept up in every run: {runs:?}");
}

/// M25 referee: the depth that adapts never delays what is played live. With the depth grown
/// to its most (two blocks asked, [`ripple_engine::ahead::ADAPT_EXTRA`] more), a live note on
/// an armed, monitoring track is heard in the block it arrives before (such a track is never
/// rendered ahead), and a fader on a track ahead in the block after next, as at any depth (the
/// one rendered before it plays; the touched track then runs live).
#[test]
fn a_grown_depth_never_delays_a_live_note() {
    let (mut e, mut ctl) = lone_track(true);
    // Track 5: no clip, a synth, armed and monitoring, heard; the rest down.
    ctl.send(Command::RemoveClip { track: 5, id: 1 }).unwrap();
    ctl.send(Command::SetInstrument {
        track: 5,
        synth: Some(SynthSettings::default()),
    })
    .unwrap();
    ctl.send(Command::SetTrackGain {
        track: 5,
        gain: 1.0,
    })
    .unwrap();
    ctl.send(Command::SetTrackMonitor {
        track: 5,
        monitor: Monitor::In,
    })
    .unwrap();
    ctl.send(Command::SetTrackArm {
        track: 5,
        arm: true,
    })
    .unwrap();
    let mut live = ctl.live_input().unwrap();
    e.set_anticipative_depth(2);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    // Callbacks back to back: the workers fall behind, the depth grows to its most.
    for _ in 0..(ripple_engine::ahead::HOLD as usize / 128 + 200) {
        e.process(&mut l, &mut r);
    }
    let s = e.ahead_stats();
    let most = 2 + ripple_engine::ahead::ADAPT_EXTRA as u64;
    assert_eq!(s.depth, most, "the depth grew to its most: {s:?}");
    assert!(s.tracks > 0, "the other tracks are ahead: {s:?}");
    assert!(l.iter().all(|&x| x == 0.0), "nothing heard yet");
    // A note played now is heard in the very next block.
    for round in 0..5 {
        let at = e.clock();
        assert!(live.send(ripple_engine::LiveNote {
            track: 5,
            pitch: 60,
            velocity: 0.8,
            at,
            kind: ripple_engine::EventKind::Note,
            channel: 0,
        }));
        e.process(&mut l, &mut r);
        assert!(
            l.iter().any(|&x| x != 0.0),
            "round {round}: the note is heard in the next block"
        );
        assert_eq!(e.ahead_stats().depth, most, "still grown");
        live.send(ripple_engine::LiveNote {
            track: 5,
            pitch: 60,
            velocity: 0.0,
            at: e.clock(),
            kind: ripple_engine::EventKind::Note,
            channel: 0,
        });
        // Its release dies away.
        for _ in 0..200 {
            e.process(&mut l, &mut r);
        }
    }
    // A fader on a track ahead: the block already rendered plays, the next has it.
    ctl.send(Command::SetTrackGain {
        track: 5,
        gain: 0.0,
    })
    .unwrap();
    for _ in 0..4 {
        e.process(&mut l, &mut r);
    }
    ctl.send(Command::SetTrackGain {
        track: 0,
        gain: 1.0,
    })
    .unwrap();
    let mut blocks = 0;
    loop {
        e.process(&mut l, &mut r);
        blocks += 1;
        if l.iter().any(|&x| x != 0.0) || blocks > 16 {
            break;
        }
    }
    assert_eq!(blocks, 2, "heard after {blocks} blocks, {most} deep");
}

/// M25 referee: a command with every lane it names renumbered by `to` (old lane → new; rack
/// chains' lanes with their tracks; returns, the master and lanes past `to` stay), as the page
/// would send the renumbered song from the start. Panics on a command the songs here don't use.
fn renumber(c: Command, to: &[u32]) -> Command {
    use ripple_engine::racks::chain_of;
    let m = |l: usize| -> usize {
        if let Some(&t) = to.get(l) {
            return t as usize;
        }
        match chain_of(l) {
            Some((t, k)) if t < to.len() => chain_lane(to[t] as usize, k),
            _ => l,
        }
    };
    use Command as C;
    match c {
        C::AddClip { track, clip } => C::AddClip {
            track: m(track),
            clip,
        },
        C::AddMidiClip { track, clip } => C::AddMidiClip {
            track: m(track),
            clip,
        },
        C::SetInstrumentKind { track, kind } => C::SetInstrumentKind {
            track: m(track),
            kind,
        },
        C::SetInstrument { track, synth } => C::SetInstrument {
            track: m(track),
            synth,
        },
        C::SetTrackOutput { track, output } => C::SetTrackOutput {
            track: m(track),
            output: output.map(m),
        },
        C::SetTrackPan { track, pan } => C::SetTrackPan {
            track: m(track),
            pan,
        },
        C::SetTrackGain { track, gain } => C::SetTrackGain {
            track: m(track),
            gain,
        },
        C::SetTrackMute { track, mute } => C::SetTrackMute {
            track: m(track),
            mute,
        },
        C::SetTrackSolo { track, solo } => C::SetTrackSolo {
            track: m(track),
            solo,
        },
        C::SetTrackEq { track, eq } => C::SetTrackEq {
            track: m(track),
            eq,
        },
        C::SetTrackComp { track, comp } => C::SetTrackComp {
            track: m(track),
            comp,
        },
        C::SetTrackGate { track, gate } => C::SetTrackGate {
            track: m(track),
            gate,
        },
        C::SetTrackSaturator { track, saturator } => C::SetTrackSaturator {
            track: m(track),
            saturator,
        },
        C::SetTrackSend {
            track,
            send,
            amount,
        } => C::SetTrackSend {
            track: m(track),
            send,
            amount,
        },
        C::SetSendPre { track, send, pre } => C::SetSendPre {
            track: m(track),
            send,
            pre,
        },
        C::SetSidechainSource {
            track,
            key,
            index,
            source,
            tap,
        } => C::SetSidechainSource {
            track: m(track),
            key,
            index,
            source: source.map(m),
            tap,
        },
        C::SetSidechain {
            track,
            device,
            source,
            pre,
        } => C::SetSidechain {
            track: m(track),
            device,
            source: source.map(m),
            pre,
        },
        C::SetPlugin {
            track,
            slot,
            plugin,
        } => C::SetPlugin {
            track: m(track),
            slot,
            plugin,
        },
        C::SetAudioFrom { track, from } => C::SetAudioFrom {
            track: m(track),
            from: from.map(|(l, tap)| (m(l), tap)),
        },
        C::SetTrackMonitor { track, monitor } => C::SetTrackMonitor {
            track: m(track),
            monitor,
        },
        C::SetTrackArm { track, arm } => C::SetTrackArm {
            track: m(track),
            arm,
        },
        C::SetTrackInput { track, input } => C::SetTrackInput {
            track: m(track),
            input,
        },
        C::SetMidiFrom { track, from } => C::SetMidiFrom {
            track: m(track),
            from: from.map(m),
        },
        C::SetMidiTo { track, to: d } => C::SetMidiTo {
            track: m(track),
            to: d.map(m),
        },
        C::SetDevice {
            track,
            slot,
            device,
        } => C::SetDevice {
            track: m(track),
            slot,
            device,
        },
        C::SetChainLayout {
            track,
            slot,
            layout,
        } => C::SetChainLayout {
            track: m(track),
            slot,
            layout,
        },
        C::SetDeviceOrder { track, order } => C::SetDeviceOrder {
            track: m(track),
            order,
        },
        C::SetDrumPad {
            track,
            pad,
            settings,
        } => C::SetDrumPad {
            track: m(track),
            pad,
            settings,
        },
        C::SetDrumPadSample { track, pad, sample } => C::SetDrumPadSample {
            track: m(track),
            pad,
            sample,
        },
        C::SetTaps(Some(t)) => {
            let lanes: Vec<usize> = (0..t.len()).map(|i| m(t.lane(i))).collect();
            C::SetTaps(Some(Box::new(Taps::new(&lanes, 8192))))
        }
        c @ (C::Play | C::Seek(_) | C::SetRecording(_) | C::SetLoop(_) | C::SetTempoMap(_)) => c,
        other => panic!("renumber doesn't know {other:?}"),
    }
}

/// An engine of `RELANE_TRACKS` tracks (the song uses the first 42; the rest are free, as
/// past a song's last track), with `workers` workers.
const RELANE_TRACKS: usize = 48;
fn relane_engine(workers: usize, max_block: usize) -> (Engine, ripple_engine::Controller) {
    new(Config {
        max_block,
        tracks: RELANE_TRACKS,
        clips_per_track: 4,
        queue: 8192,
        record_buffer: 1 << 16,
        max_latency: 4096,
        returns: ripple_engine::RETURNS,
        voices: 8,
        workers,
    })
}

/// A track inserted at `at` (the first free lane, 42, comes in there), and lane `from` moved
/// to `to` (as the page's renumberings are made: core/lite.js remapLanes).
fn insert_at(at: usize) -> Vec<u32> {
    (0..RELANE_TRACKS)
        .map(|l| match l {
            42 => at,
            l if l >= at && l < 42 => l + 1,
            l => l,
        } as u32)
        .collect()
}
fn move_lane(from: usize, to: usize) -> Vec<u32> {
    let mut order: Vec<usize> = (0..RELANE_TRACKS).collect();
    let x = order.remove(from);
    order.insert(to, x);
    let mut out = vec![0u32; RELANE_TRACKS];
    for (new, &old) in order.iter().enumerate() {
        out[old] = new as u32;
    }
    out
}
fn compose(a: &[u32], b: &[u32]) -> Vec<u32> {
    a.iter().map(|&x| b[x as usize]).collect()
}

/// The song sent, a few silent blocks while stopped (`play`: the song's own Play held back),
/// then `relane` (if any), then `blocks` blocks played with the interface's input; `remap`:
/// the song sent already renumbered so (the full resync). Every frame and stem.
fn play_relaned(
    workers: usize,
    relane: Option<&[u32]>,
    remap: Option<&[u32]>,
    blocks: usize,
) -> (Vec<f32>, Vec<f32>) {
    let (mut e, mut ctl) = relane_engine(workers, 256);
    let mut held = Vec::new();
    for cmd in song(&ctl) {
        let cmd = match remap {
            Some(to) => renumber(cmd, to),
            None => cmd,
        };
        if matches!(cmd, Command::Play) {
            held.push(cmd);
            continue;
        }
        assert!(ctl.send(cmd).is_ok());
    }
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for _ in 0..3 {
        e.process(&mut l, &mut r);
        ctl.collect();
    }
    if let Some(to) = relane {
        assert!(ctl.relane(to).unwrap());
    }
    for cmd in held {
        assert!(ctl.send(cmd).is_ok());
    }
    let to = relane.or(remap);
    let input: Vec<f32> = (0..2 * 1024)
        .map(|i| ((i as f32) * 0.013).sin() * 0.3)
        .collect();
    let (mut out, mut stems) = (Vec::new(), Vec::new());
    let (mut l, mut r) = (vec![0.0f32; 1024], vec![0.0f32; 1024]);
    for b in 0..blocks {
        for cmd in change(b) {
            let cmd = match to {
                Some(to) => renumber(cmd, to),
                None => cmd,
            };
            assert!(ctl.send(cmd).is_ok());
        }
        let n = [128, 64, 256, 37, 300, 1][b % 6];
        let inp = Input {
            data: &input[..2 * n],
            channels: 2,
            frames: n,
        };
        e.process_with_input(inp, &mut l[..n], &mut r[..n]);
        out.extend_from_slice(&l[..n]);
        out.extend_from_slice(&r[..n]);
        if let Some(t) = e.taps() {
            for k in 0..t.len() {
                stems.extend_from_slice(t.channel(k, 0));
                stems.extend_from_slice(t.channel(k, 1));
            }
        }
        ctl.collect();
    }
    let _ = ctl.take_recordings();
    assert_eq!(ctl.status().refused(), 0, "every command was taken");
    (out, stems)
}

fn first_difference(a: &[f32], b: &[f32]) -> Option<usize> {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .position(|(x, y)| x.to_bits() != y.to_bits())
}

/// M25 referee: renumbering the tracks in one command ([`Command::Relane`]) leaves the engine
/// exactly as sending the renumbered song from the start does: every frame of the mix and of
/// the stems is the same, bit for bit, through groups, sidechains, sends, Audio From, MIDI
/// From and To, plug-ins with latency, an Instrument and a Drum Rack (their chains' lanes),
/// stems and the changes while it plays (sent with the new lanes). Insertions, moves of a
/// track out of a group and into another, and every track's lane changed at once.
#[test]
fn renumbering_in_one_command_is_a_full_resync_bit_for_bit() {
    let mut reversed: Vec<u32> = (0..42).rev().collect();
    reversed.extend(42..RELANE_TRACKS as u32);
    let cases = [
        insert_at(0),
        insert_at(10),
        insert_at(31),
        move_lane(3, 35),
        move_lane(40, 1),
        compose(&insert_at(5), &move_lane(20, 2)),
        reversed,
    ];
    for workers in [0, 2] {
        let (plain, _) = play_relaned(workers, None, None, 150);
        assert!(plain.iter().any(|&x| x.abs() > 0.01), "the song sounds");
        for to in &cases {
            let (full, full_stems) = play_relaned(workers, None, Some(to), 150);
            let (one, one_stems) = play_relaned(workers, Some(to), None, 150);
            assert_eq!(
                first_difference(&full, &one),
                None,
                "{workers} workers, {to:?}: the mix"
            );
            assert_eq!(
                first_difference(&full_stems, &one_stems),
                None,
                "{workers} workers, {to:?}: the stems"
            );
        }
    }
}

/// M25 referee: a renumbering while the song plays with the tracks rendered several blocks
/// ahead waits for a callback with nothing ahead, and then the song plays on exactly as one
/// sent renumbered from the start: an inserted track keeps every track in the same order,
/// so the sums are made in the same order too, and the mix is the same bit for bit throughout.
#[test]
fn renumbering_while_tracks_are_ahead_plays_on_bit_for_bit() {
    let block = 128;
    let run = |relane: Option<&[u32]>, remap: Option<&[u32]>| {
        let (mut e, mut ctl) = relane_engine(3, 256);
        e.set_anticipative(true);
        e.size_ahead(4, block);
        for cmd in song(&ctl) {
            if matches!(
                cmd,
                Command::SetTrackArm { .. } | Command::SetTrackMonitor { .. }
            ) {
                continue;
            }
            let cmd = match remap {
                Some(to) => renumber(cmd, to),
                None => cmd,
            };
            assert!(ctl.send(cmd).is_ok());
        }
        let (mut out, mut l, mut r) = (Vec::new(), vec![0.0f32; block], vec![0.0f32; block]);
        let mut ahead_at_relane = 0;
        for b in 0..ripple_engine::ahead::HOLD as usize / block + 200 {
            if b == ripple_engine::ahead::HOLD as usize / block + 50 {
                if let Some(to) = relane {
                    ahead_at_relane = e.ahead_depth_now();
                    assert!(ctl.relane(to).unwrap());
                }
            }
            e.process(&mut l, &mut r);
            out.extend_from_slice(&l);
            out.extend_from_slice(&r);
            ctl.collect();
            std::thread::sleep(std::time::Duration::from_micros(600));
        }
        assert_eq!(ctl.status().refused(), 0);
        (out, e.ahead_stats(), ahead_at_relane)
    };
    let to = insert_at(7);
    let (full, _, _) = run(None, Some(&to));
    let (one, s, depth) = run(Some(&to), None);
    assert!(s.tracks > 300 && s.deepest > 1, "tracks went ahead: {s:?}");
    assert!(depth > 0, "tracks were ahead when it was sent");
    assert_eq!(first_difference(&full, &one), None);
}
