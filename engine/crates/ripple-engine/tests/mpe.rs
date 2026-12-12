//! Per-note expression (MPE) in the built-in synths: a note's own bend moves only that note,
//! its slide and pressure change only it, and the next note on the same pitch starts plain.

use ripple_engine::drift::Drift;
use ripple_engine::fm::Fm;
use ripple_engine::synth::Synth;
use ripple_engine::wavetable::WavetableSynth;
use ripple_engine::EventKind;

/// The common face of the four synths, for the test.
trait Voices {
    fn on(&mut self, note: u8);
    fn ctl(&mut self, kind: EventKind, number: u8, value: f32);
    fn run(&mut self, l: &mut [f32], r: &mut [f32]);
}

macro_rules! voices {
    ($t:ty) => {
        impl Voices for $t {
            fn on(&mut self, note: u8) {
                self.note_on(note, 0.8);
            }
            fn ctl(&mut self, kind: EventKind, number: u8, value: f32) {
                self.control(kind, number, value);
            }
            fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
                self.process(l, r);
            }
        }
    };
}
voices!(Synth);
voices!(Drift);
voices!(Fm);
voices!(WavetableSynth);

/// Plays notes 60 and 67, applies `events` after the first block, and returns the output.
fn render(s: &mut dyn Voices, events: &[(EventKind, u8, f32)]) -> Vec<f32> {
    s.on(60);
    s.on(67);
    let mut out = Vec::new();
    for b in 0..40 {
        if b == 1 {
            for &(k, n, v) in events {
                s.ctl(k, n, v);
            }
        }
        let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
        s.run(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

fn differ(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

fn check(make: &dyn Fn() -> Box<dyn Voices>, name: &str, kinds: &[EventKind]) {
    let plain = render(&mut *make(), &[]);
    assert!(plain.iter().any(|x| x.abs() > 1e-3), "{name} sounds");
    for &k in kinds {
        let value = if k == EventKind::NoteBend { 7.0 } else { 1.0 };
        // On a pitch nothing plays: nothing changes.
        let other = render(&mut *make(), &[(k, 61, value)]);
        assert_eq!(
            differ(&plain, &other),
            0.0,
            "{name} {k:?} on a silent pitch"
        );
        // On a sounding note: it changes.
        let moved = render(&mut *make(), &[(k, 60, value)]);
        assert!(differ(&plain, &moved) > 1e-3, "{name} {k:?} moves its note");
    }
    // A note's expression ends with it: the same pitch again starts plain.
    let mut s = make();
    s.on(60);
    s.ctl(EventKind::NoteBend, 60, 12.0);
    let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
    s.run(&mut l, &mut r);
    // The bent note's voice is retaken by the same pitch: its bend starts at rest.
    let again = {
        let mut fresh = make();
        fresh.on(60);
        let (mut a, mut b) = ([0.0f32; 128], [0.0f32; 128]);
        fresh.run(&mut a, &mut b);
        let mut x = Vec::new();
        for _ in 0..4 {
            let (mut a, mut b) = ([0.0f32; 128], [0.0f32; 128]);
            fresh.run(&mut a, &mut b);
            x.extend_from_slice(&a);
        }
        x
    };
    s.on(60);
    let mut after = Vec::new();
    for _ in 0..4 {
        let (mut a, mut b) = ([0.0f32; 128], [0.0f32; 128]);
        s.run(&mut a, &mut b);
        after.extend_from_slice(&a);
    }
    // Same pitch (zero crossings close), whatever the phase.
    let crossings = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as i32;
    assert!(
        (crossings(&again) - crossings(&after)).abs() <= 2,
        "{name}: {} vs {}",
        crossings(&again),
        crossings(&after)
    );
}

#[test]
fn each_synth_hears_a_notes_own_expression() {
    let all = [
        EventKind::NoteBend,
        EventKind::NoteSlide,
        EventKind::NotePressure,
    ];
    check(&|| Box::new(Synth::default()), "synth", &all);
    check(&|| Box::new(Drift::new(8)), "drift", &all);
    check(&|| Box::new(WavetableSynth::new(8)), "wavetable", &all);
    // FM takes the bend (its filter and levels stay as they are).
    check(&|| Box::new(Fm::new(8)), "fm", &[EventKind::NoteBend]);
}

// ---- M22: a note is (channel, pitch) from input to voice (M21 referee bug 3) ----

use ripple_engine::instrument::{instrument_index, Builtin};
use ripple_engine::sampler::Kind;
use ripple_engine::NoteEvent;

/// Two fingers on pitch 67 (MPE channels 4 and 5: 5 and 6 plus one), the first bent up an
/// octave, then the finger `lift` lifted: what sounds a second later (mono), and the level.
fn two_fingers(kind: Kind, lift: u8) -> (Vec<f32>, f32) {
    let table = ripple_engine::wavetable::Wavetable::shared(0);
    let mut b = Builtin::new(8, table);
    if let Kind::Unit(i) = kind {
        b.make_unit(i, 8);
    }
    b.set_kind(kind);
    let ev = |e: NoteEvent, ch: u8| e.on_channel(ch);
    b.event(&ev(NoteEvent::note(0, true, 67, 0.8), 5));
    b.event(&ev(NoteEvent::note(0, true, 67, 0.8), 6));
    b.event(&ev(NoteEvent::control(0, EventKind::NoteBend, 67, 12.0), 5));
    let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
    for _ in 0..40 {
        b.process(&mut l, &mut r);
    }
    b.event(&ev(NoteEvent::note(0, false, 67, 0.0), lift));
    // Long enough for the lifted note's release to end.
    for _ in 0..750 {
        (l, r) = ([0.0; 128], [0.0; 128]);
        b.process(&mut l, &mut r);
    }
    let mut out = Vec::new();
    for _ in 0..32 {
        (l, r) = ([0.0; 128], [0.0; 128]);
        b.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    let level = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    (out, level)
}

/// The period, samples: the shortest lag whose autocorrelation is near the best (half as
/// long an octave up).
fn period(x: &[f32]) -> f32 {
    let r = |lag: usize| -> f32 { x.iter().zip(&x[lag..]).map(|(a, b)| a * b).sum() };
    let best = (20..400).map(r).fold(0.0f32, f32::max);
    (20..400)
        .find(|&k| r(k) >= 0.9 * best && r(k) >= r(k - 1) && r(k) >= r(k + 1))
        .unwrap_or(0) as f32
}

#[test]
fn two_fingers_on_one_pitch_sound_bend_and_end_apart() {
    let tension = instrument_index(8).expect("tension");
    for (kind, name) in [
        (Kind::Synth, "synth"),
        (Kind::Drift, "drift"),
        (Kind::Fm, "fm"),
        (Kind::Wavetable, "wavetable"),
        (Kind::Unit(tension), "tension"),
    ] {
        // Channel 4's note (bent) lifted: channel 5's plays on, unbent.
        let (plain, level) = two_fingers(kind, 5);
        assert!(
            level > 1e-3,
            "{name}: the other finger still sounds ({level})"
        );
        // Channel 5's lifted: channel 4's plays on, an octave up.
        let (bent, level) = two_fingers(kind, 6);
        assert!(
            level > 1e-3,
            "{name}: the bent finger still sounds ({level})"
        );
        let (a, b) = (period(&plain), period(&bent));
        assert!(
            (a / 2.0 - b).abs() < 3.0 && (a - 48000.0 / 392.0).abs() < 3.0,
            "{name}: the bend is the bent finger's only (periods {a} and {b})"
        );
    }
}

#[test]
fn an_instrument_with_one_voice_a_pitch_holds_it_until_the_last_finger_lifts() {
    let analog = instrument_index(6).expect("analog");
    let mut b = Builtin::new(8, None);
    b.make_unit(analog, 8);
    b.set_kind(Kind::Unit(analog));
    let run = |b: &mut Builtin, blocks: usize| {
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
            b.process(&mut l, &mut r);
            peak = l.iter().fold(peak, |m, x| m.max(x.abs()));
        }
        peak
    };
    b.event(&NoteEvent::note(0, true, 60, 0.8).on_channel(5));
    b.event(&NoteEvent::note(0, true, 60, 0.8).on_channel(6));
    run(&mut b, 40);
    b.event(&NoteEvent::note(0, false, 60, 0.0).on_channel(5));
    run(&mut b, 750);
    assert!(run(&mut b, 8) > 1e-3, "still held by the other finger");
    b.event(&NoteEvent::note(0, false, 60, 0.0).on_channel(6));
    run(&mut b, 1500);
    assert!(run(&mut b, 8) < 1e-4, "let go with the last finger");
}
