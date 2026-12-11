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
