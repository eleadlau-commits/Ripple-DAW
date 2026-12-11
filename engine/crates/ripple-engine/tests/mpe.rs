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
