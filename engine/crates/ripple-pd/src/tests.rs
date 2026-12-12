use super::*;

/// Input times the `gain` parameter (0..2, default 1).
pub const GAIN: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 adc~ 1 2;\n\
#X obj 30 90 *~;\n\
#X obj 120 90 *~;\n\
#X obj 200 30 r param-gain;\n\
#X obj 30 150 dac~ 1 2;\n\
#X text 10 200 param gain 0 2 1 x;\n\
#X connect 0 0 1 0;\n\
#X connect 0 1 2 0;\n\
#X connect 3 0 1 1;\n\
#X connect 3 0 2 1;\n\
#X connect 1 0 4 0;\n\
#X connect 2 0 4 1;\n";

/// Each note up an octave, on the same channel.
const OCTAVE: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 notein;\n\
#X obj 30 60 + 12;\n\
#X obj 30 120 noteout;\n\
#X obj 150 30 ctlin;\n\
#X obj 150 90 ctlout;\n\
#X connect 0 0 1 0;\n\
#X connect 1 0 2 0;\n\
#X connect 0 1 2 1;\n\
#X connect 0 2 2 2;\n\
#X connect 3 0 4 0;\n\
#X connect 3 1 4 1;\n\
#X connect 3 2 4 2;\n";

/// A sine at the note's pitch while a note is held.
const SINE: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 notein;\n\
#X obj 30 60 mtof;\n\
#X obj 30 90 osc~;\n\
#X obj 100 60 / 127;\n\
#X obj 30 120 *~;\n\
#X obj 30 150 dac~;\n\
#X connect 0 0 1 0;\n\
#X connect 1 0 2 0;\n\
#X connect 0 1 3 0;\n\
#X connect 3 0 4 1;\n\
#X connect 2 0 4 0;\n\
#X connect 4 0 5 0;\n\
#X connect 4 0 5 1;\n";

fn ramp() -> [f32; 2 * BLOCK] {
    std::array::from_fn(|i| (i % BLOCK) as f32 / 100.0 + if i >= BLOCK { 0.5 } else { 0.0 })
}

#[test]
fn a_gain_patch_scales_its_input_and_hears_its_parameter() {
    let mut p = Loaded::load_text(GAIN).expect("loads");
    assert_eq!(p.errors(), "", "{}", p.errors());
    assert_eq!(p.params().len(), 1);
    let input = ramp();
    let mut out = [0.0; 2 * BLOCK];
    assert!(p.tick(&input, &mut out));
    // Default 1 (half way along 0..2).
    for (o, i) in out.iter().zip(&input) {
        assert!((o - i).abs() < 1e-6, "{o} {i}");
    }
    p.set_param(0, 1.0);
    p.tick(&input, &mut out);
    for (o, i) in out.iter().zip(&input) {
        assert!((o - 2.0 * i).abs() < 1e-5);
    }
    p.set_param(0, 0.0);
    let before = allocations();
    p.tick(&input, &mut out);
    assert_eq!(allocations(), before, "no allocation while it ticks");
    assert!(out.iter().all(|x| *x == 0.0));
}

#[test]
fn a_stream_is_one_tick_late_in_any_blocks() {
    let mut p = Loaded::load_text(GAIN).unwrap();
    let mut s = Stream::default();
    let total = 1000;
    let src: Vec<f32> = (0..total).map(|i| (i as f32 * 0.01).sin()).collect();
    let (mut l, mut r) = (src.clone(), src.clone());
    let mut at = 0;
    for n in [1usize, 37, 64, 128, 5, 300].iter().cycle() {
        if at >= total {
            break;
        }
        let e = (at + n).min(total);
        s.process(Some(&mut p), &mut l[at..e], &mut r[at..e]);
        at = e;
    }
    for i in Stream::LATENCY..total {
        assert!((l[i] - src[i - Stream::LATENCY]).abs() < 1e-6, "{i}");
        assert!((r[i] - src[i - Stream::LATENCY]).abs() < 1e-6, "{i}");
    }
    // Without a patch: straight through, as late.
    let mut s = Stream::default();
    let (mut l, mut r) = (src.clone(), src.clone());
    s.process(None, &mut l, &mut r);
    assert_eq!(l[100], src[100 - Stream::LATENCY]);
}

#[test]
fn midi_goes_in_and_out() {
    let mut p = Loaded::load_text(OCTAVE).unwrap();
    assert_eq!(p.errors(), "");
    p.midi_in(Midi::Note {
        channel: 3,
        pitch: 60,
        velocity: 100,
    });
    p.midi_in(Midi::Cc {
        channel: 0,
        number: 74,
        value: 64,
    });
    let mut got = Vec::new();
    p.midi_out(|m| got.push(m));
    assert_eq!(
        got,
        [
            Midi::Note {
                channel: 3,
                pitch: 72,
                velocity: 100
            },
            Midi::Cc {
                channel: 0,
                number: 74,
                value: 64
            }
        ]
    );
    got.clear();
    p.midi_out(|m| got.push(m));
    assert!(got.is_empty());
}

#[test]
fn a_voice_plays_notes() {
    let mut p = Loaded::load_text(SINE).unwrap();
    assert_eq!(p.errors(), "");
    let mut v = Voice::default();
    let (mut l, mut r) = (vec![0.0; 300], vec![0.0; 300]);
    assert!(!v.process(&mut p, &mut l, &mut r));
    p.midi_in(Midi::Note {
        channel: 0,
        pitch: 69,
        velocity: 127,
    });
    let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
    assert!(v.process(&mut p, &mut l[..100], &mut r[..100]));
    v.process(&mut p, &mut l[100..], &mut r[100..]);
    let peak = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.9 && peak <= 1.0, "{peak}");
    // 440 Hz: about 44 rising zero crossings in 0.1 s.
    let ups = l.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    assert!((42..=46).contains(&ups), "{ups}");
    p.midi_in(Midi::Note {
        channel: 0,
        pitch: 69,
        velocity: 0,
    });
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    v.process(&mut p, &mut l, &mut r);
    assert!(l[128..].iter().all(|x| *x == 0.0));
}

#[test]
fn many_patches_load_and_run_side_by_side_on_threads() {
    let threads: Vec<_> = (0..4)
        .map(|t| {
            std::thread::spawn(move || {
                let mut done = 0;
                for round in 0..6 {
                    let mut p = Loaded::load_text(GAIN).unwrap();
                    p.set_param(0, (t + round) as f32 / 10.0);
                    let input = ramp();
                    let mut out = [0.0; 2 * BLOCK];
                    for _ in 0..50 {
                        if p.tick(&input, &mut out) {
                            done += 1;
                        }
                    }
                    let g = 2.0 * (t + round) as f32 / 10.0;
                    assert!((out[10] - g * input[10]).abs() < 1e-5);
                }
                done
            })
        })
        .collect();
    let done: usize = threads.into_iter().map(|t| t.join().unwrap()).sum();
    assert!(done > 0);
}

#[test]
fn a_bad_patch_says_what_failed_and_unknown_numbers_load_nothing() {
    let p = Loaded::load_text("#N canvas 0 0 100 100 12;\n#X obj 0 0 nosuchobject~;\n").unwrap();
    assert!(p.errors().contains("nosuchobject~"), "{}", p.errors());
    assert!(Loaded::load(0x1234).is_none());
    let h = register(GAIN);
    assert_eq!(h, patch::hash(GAIN));
    assert_eq!(Loaded::load(h).unwrap().hash(), h);
}

/// The page's factory patches (core/devices/pd-patch.js PATCHES): each loads without an error,
/// with the parameters it declares, and makes sound or MIDI.
#[test]
fn the_pages_factory_patches_load_cleanly() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../core/devices/pd-patch.js"
    );
    let js = std::fs::read_to_string(path).expect("core/devices/pd-patch.js");
    let mut found = 0;
    for part in js.split(".pd', `").skip(1) {
        let text = &part[..part.find('`').unwrap()];
        let p = Loaded::load_text(text).expect("loads");
        assert_eq!(p.errors(), "", "{text}");
        assert!(!p.params().is_empty(), "{text}");
        for q in p.params() {
            assert!(q.min != q.max && q.default >= q.min.min(q.max), "{q:?}");
        }
        // Each does something at its defaults: plays its input, answers a note, or sounds one.
        let mut p = p;
        let input = [0.25; 2 * BLOCK];
        let mut out = [0.0; 2 * BLOCK];
        p.midi_in(Midi::Note {
            channel: 0,
            pitch: 60,
            velocity: 100,
        });
        let mut notes = 0;
        p.midi_out(|_| notes += 1);
        let mut loud = 0.0f32;
        for _ in 0..40 {
            p.tick(&input, &mut out);
            loud = out.iter().fold(loud, |m, x| m.max(x.abs()));
        }
        assert!(notes > 0 || loud > 0.05, "silent: {text}");
        found += 1;
    }
    assert!(found >= 6, "{found} patches");
}
