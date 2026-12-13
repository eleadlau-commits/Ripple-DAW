//! W1: a plug-in's sidechain input (its key from another track) and a multi-output
//! instrument's extra outputs heard by other tracks through their Audio From.

use super::*;

/// An instrument with two extra outputs: 0.1 on its main one, 0.3 on outs 3-4 and 0.7 on 5-6.
struct Multi {
    outs: [[Vec<f32>; 2]; 2],
    n: usize,
}

impl Plugin for Multi {
    fn process(&mut self, _: &Transport, _: &[NoteEvent], left: &mut [f32], right: &mut [f32]) {
        left.fill(0.1);
        right.fill(0.1);
        self.n = left.len();
        for (k, v) in [0.3, 0.7].into_iter().enumerate() {
            self.outs[k][0][..self.n].fill(v);
            self.outs[k][1][..self.n].fill(-v);
        }
    }
    fn extra_outs(&self) -> usize {
        2
    }
    fn extra_out(&self, k: usize, n: usize) -> Option<(&[f32], &[f32])> {
        let [l, r] = self.outs.get(k)?;
        let n = n.min(self.n);
        Some((&l[..n], &r[..n]))
    }
}

/// An effect that ducks by its key: out = in * (1 - |key left|), the key's frames as given.
struct Ducker {
    key: Vec<f32>,
    keyed: bool,
}

impl Plugin for Ducker {
    fn process(&mut self, _: &Transport, _: &[NoteEvent], left: &mut [f32], right: &mut [f32]) {
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let k = if self.keyed { self.key[i].abs() } else { 0.0 };
            *l *= 1.0 - k;
            *r *= 1.0 - k;
        }
        self.keyed = false;
    }
    fn set_key(&mut self, key: Option<(&[f32], &[f32])>) {
        self.keyed = key.is_some();
        if let Some((l, _)) = key {
            self.key[..l.len()].copy_from_slice(l);
        }
    }
}

fn multi() -> Box<dyn Plugin> {
    let b = || [vec![0.0; 64], vec![0.0; 64]];
    Box::new(Multi {
        outs: [b(), b()],
        n: 0,
    })
}

#[test]
fn a_track_hears_a_multi_output_instruments_extra_outputs() {
    hears_extra_outputs(small());
}

#[test]
fn extra_outputs_reach_their_track_with_tracks_side_by_side() {
    hears_extra_outputs(new(Config {
        workers: 2,
        ..small_config()
    }));
}

fn hears_extra_outputs((mut e, mut c): (Engine, Controller)) {
    c.send(Command::SetInstrument {
        track: 0,
        synth: Some(sine_synth()),
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Instrument,
        plugin: Some(multi()),
    })
    .unwrap();
    // Its own sound muted: what the master hears is track 1's.
    c.send(Command::SetTrackMute {
        track: 0,
        mute: true,
    })
    .unwrap();
    c.send(Command::SetAudioFrom {
        track: 1,
        from: Some((0, Tap::PostMixer)),
    })
    .unwrap();
    c.send(Command::SetPluginOut {
        track: 1,
        out: Some(0),
    })
    .unwrap();
    c.send(Command::SetTrackMonitor {
        track: 1,
        monitor: Monitor::In,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let centre = pan_gains(1.0, 0.0)[0];
    let (l, r) = run(&mut e, 1024);
    assert_eq!(c.status().refused(), 0);
    assert!(approx(l[1000], 0.3 * centre), "outs 3-4: {}", l[1000]);
    assert!(approx(r[1000], -0.3 * centre));
    c.send(Command::SetPluginOut {
        track: 1,
        out: Some(1),
    })
    .unwrap();
    let (l, _) = run(&mut e, 1024);
    assert!(approx(l[1000], 0.7 * centre), "outs 5-6: {}", l[1000]);
    // An output it doesn't have is silence, and refused past PLUGIN_OUTS.
    c.send(Command::SetPluginOut {
        track: 1,
        out: Some(5),
    })
    .unwrap();
    let (l, _) = run(&mut e, 1024);
    assert!(l[1000] == 0.0);
    c.send(Command::SetPluginOut {
        track: 1,
        out: Some(PLUGIN_OUTS),
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
    // Back to the track itself, after its fader: muted, so silent.
    c.send(Command::SetPluginOut {
        track: 1,
        out: None,
    })
    .unwrap();
    let (l, _) = run(&mut e, 1024);
    assert!(l[1000] == 0.0);
    c.send(Command::SetTrackMute {
        track: 0,
        mute: false,
    })
    .unwrap();
    let (l, _) = run(&mut e, 1024);
    // Track 0's own 0.1, and track 1 hearing it after its fader.
    assert!(
        approx(l[1000], 0.1 * centre * (1.0 + centre)),
        "{}",
        l[1000]
    );
}

#[test]
fn a_plugins_sidechain_input_hears_its_key_track() {
    let (mut e, mut c) = small();
    clip_on(&mut c, 0, 0.5);
    clip_on(&mut c, 1, 0.25);
    c.send(Command::SetTrackMute {
        track: 0,
        mute: true,
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 1,
        slot: Slot::Insert(2),
        plugin: Some(Box::new(Ducker {
            key: vec![0.0; 64],
            keyed: false,
        })),
    })
    .unwrap();
    // Sidechain 3 of track 1 listens to track 0 before its fader (it is muted).
    c.send(Command::SetSidechainSource {
        track: 1,
        key: 3,
        index: 0,
        source: Some(0),
        tap: Tap::PostFx,
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let centre = pan_gains(1.0, 0.0)[0];
    let (l, _) = run(&mut e, 1024);
    assert!(approx(l[1000], 0.25 * centre), "not keyed yet: {}", l[1000]);
    c.send(Command::SetPluginKey {
        track: 1,
        slot: 2,
        key: Some(3),
    })
    .unwrap();
    let (l, _) = run(&mut e, 1024);
    assert!(
        approx(l[1000], 0.125 * centre),
        "ducked by half: {}",
        l[1000]
    );
    c.send(Command::SetPluginKey {
        track: 1,
        slot: 2,
        key: None,
    })
    .unwrap();
    let (l, _) = run(&mut e, 1024);
    assert!(approx(l[1000], 0.25 * centre));
    c.send(Command::SetPluginKey {
        track: 1,
        slot: INSERTS,
        key: Some(0),
    })
    .unwrap();
    run(&mut e, 64);
    assert_eq!(c.status().refused(), 1);
}
