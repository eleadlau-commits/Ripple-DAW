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

/// Bug 3 (M22 referee): adding a patch past the pool's size used to silence every patch that
/// played while new instances were made. Now the pool grows ahead and growing never stops a
/// tick: eight patches play on a thread of their own, never allocating there and never
/// silent, while this thread loads enough patches to make the pool grow several times.
#[test]
fn the_pool_grows_while_eight_patches_play_without_a_silent_tick() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let stop = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let mut playing: Vec<Loaded> = (0..8).map(|_| Loaded::load_text(GAIN).unwrap()).collect();
    let player = {
        let (stop, started) = (stop.clone(), started.clone());
        std::thread::spawn(move || {
            let input = [0.5; 2 * BLOCK];
            let mut out = [0.0; 2 * BLOCK];
            let (mut ticks, mut silent) = (0usize, 0usize);
            let before = allocations();
            while !stop.load(Ordering::SeqCst) {
                for p in playing.iter_mut() {
                    p.tick(&input, &mut out);
                    ticks += 1;
                    if out.iter().any(|x| (x - 0.5).abs() > 1e-6) {
                        silent += 1;
                    }
                }
                started.store(true, Ordering::SeqCst);
            }
            (ticks, silent, allocations() - before, playing)
        })
    };
    while !started.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    let made_before = pool_counts().1;
    let more: Vec<Loaded> = (0..3 * GROW)
        .map(|_| Loaded::load_text(GAIN).unwrap())
        .collect();
    assert!(pool_counts().1 >= made_before + 2 * GROW, "the pool grew");
    assert!(pool_counts().0 >= 1, "and keeps some ahead");
    stop.store(true, Ordering::SeqCst);
    let (ticks, silent, allocated, playing) = player.join().unwrap();
    assert!(ticks > 100, "{ticks} ticks");
    assert_eq!(
        silent, 0,
        "{silent} of {ticks} ticks were not the patch's sound"
    );
    assert_eq!(allocated, 0, "Pd allocated on the playing thread");
    drop(more);
    drop(playing);
}

/// What a patch prints while it plays reaches its console, and a tick in which it makes Pd
/// allocate (here `[pipe]`, which allocates a cell per message) is counted there; a patch that
/// only computes sound counts none.
#[test]
fn the_console_hears_prints_and_counts_allocating_ticks() {
    const CHATTY: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 loadbang;\n\
#X obj 30 60 metro 5;\n\
#X obj 30 90 pipe 0;\n\
#X obj 30 120 print chatty;\n\
#X connect 0 0 1 0;\n\
#X connect 1 0 2 0;\n\
#X connect 2 0 3 0;\n";
    let mut p = Loaded::load_text(CHATTY).unwrap();
    let mut q = Loaded::load_text(GAIN).unwrap();
    let input = ramp();
    let mut out = [0.0; 2 * BLOCK];
    for _ in 0..20 {
        p.tick(&input, &mut out);
        q.tick(&input, &mut out);
    }
    assert!(p.console().allocating() > 0, "pipe allocates");
    assert_eq!(q.console().allocating(), 0);
    let all = console::reports();
    let r = all.iter().find(|r| r.hash == p.hash()).expect("its report");
    assert!(r.text.contains("chatty: 0\n"), "{:?}", r.text);
    assert!(r.allocating > 0);
    let g = all.iter().find(|r| r.hash == q.hash()).expect("the gain's");
    assert_eq!(g.allocating, 0);
    // Read once: the next report has only what came after.
    p.tick(&input, &mut out);
    let again = console::reports();
    let r2 = again.iter().find(|r| r.hash == p.hash()).unwrap();
    assert!(r2.text.len() < r.text.len(), "{:?}", r2.text);
    assert!(console::reports_json().contains(&format!("\"{:016x}\"", p.hash())));
}

/// The bundled library (app/web/patches, index.json): its patches with their kinds.
pub fn library() -> Vec<(String, String, String)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../app/web/patches");
    let index = std::fs::read_to_string(format!("{dir}/index.json")).expect("index.json");
    let field = |entry: &str, key: &str| {
        let at = entry.find(&format!("\"{key}\": \"")).unwrap() + key.len() + 5;
        entry[at..at + entry[at..].find('"').unwrap()].to_string()
    };
    index
        .split('{')
        .skip(1)
        .map(|e| {
            let file = field(e, "file");
            let text = std::fs::read_to_string(format!("{dir}/{file}")).expect("patch");
            (file, field(e, "kind"), text)
        })
        .collect()
}

/// Each bundled patch loads without an error, declares a range for each of its parameters, and
/// does what its kind does at its defaults: an effect changes the sound it is given, a MIDI
/// effect sends notes for a note, an instrument sounds a note. None allocates while it plays.
#[test]
fn each_bundled_patch_loads_and_sounds() {
    let lib = library();
    assert!(lib.len() >= 12, "{} patches", lib.len());
    for (file, kind, text) in &lib {
        let mut p = Loaded::load_text(text).unwrap_or_else(|| panic!("{file} loads"));
        assert_eq!(p.errors(), "", "{file}");
        assert!(!p.params().is_empty(), "{file}");
        let declared = patch::messages(text)
            .iter()
            .filter(|m| m.len() > 4 && m[1] == "text" && m[4] == "param")
            .count();
        assert_eq!(
            declared,
            p.params().len(),
            "{file}: every parameter has a range"
        );
        let mut input = [0.0f32; 2 * BLOCK];
        let mut out = [0.0f32; 2 * BLOCK];
        let (mut notes, mut diff, mut loud) = (0, 0.0f32, 0.0f32);
        let before = allocations();
        for t in 0..400 {
            for (i, x) in input.iter_mut().enumerate() {
                let n = t * BLOCK + i % BLOCK;
                *x = ((n % 109) as f32 / 54.5 - 1.0) * 0.3;
            }
            if t == 1 {
                p.midi_in(Midi::Note {
                    channel: 0,
                    pitch: 57,
                    velocity: 100,
                });
            }
            if t == 300 {
                p.midi_in(Midi::Note {
                    channel: 0,
                    pitch: 57,
                    velocity: 0,
                });
            }
            p.tick(&input, &mut out);
            p.midi_out(|m| {
                if matches!(m, Midi::Note { velocity, .. } if velocity > 0) {
                    notes += 1
                }
            });
            if t > 20 {
                for (o, x) in out.iter().zip(&input) {
                    diff = diff.max((o - x).abs());
                    loud = loud.max(o.abs());
                }
            }
            assert!(
                out.iter().all(|x| x.is_finite() && x.abs() < 4.0),
                "{file}: {out:?}"
            );
        }
        let allocated = allocations() - before;
        match kind.as_str() {
            "pdEffect" => assert!(
                diff > 0.01 && loud > 0.01,
                "{file}: diff {diff} loud {loud}"
            ),
            "pdMidi" => assert!(notes > 0, "{file}: {notes} notes"),
            _ => assert!(loud > 0.02, "{file}: loud {loud}"),
        }
        println!(
            "{file}: {kind} notes {notes} diff {diff:.3} loud {loud:.3} allocations {allocated}"
        );
        assert_eq!(
            p.console().allocating(),
            0,
            "{file} allocated while it played"
        );
    }
}

/// Ticks of each bundled patch in the shared fixture.
pub const PROBE_TICKS: usize = 24;

/// The desktop's Pd renders each bundled patch through [`probe`] as the fixture
/// (app/web/lite/fixtures/pd-probe.f32) says, within 1e-6; the browser's Pd is held to the same
/// fixture (app/web/lite/pd.test.mjs), so the two builds play a patch alike. `RIPPLE_BLESS=1`
/// writes the fixture again (after a patch in the library changes).
#[test]
fn the_library_renders_as_the_shared_fixture() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../app/web/lite/fixtures/pd-probe.f32"
    );
    let mut all = Vec::new();
    for (file, _, text) in library() {
        let v = probe(&text, PROBE_TICKS).unwrap_or_else(|| panic!("{file}"));
        assert_eq!(v.len(), PROBE_TICKS * 2 * BLOCK);
        all.extend(v);
    }
    if std::env::var_os("RIPPLE_BLESS").is_some() {
        let bytes: Vec<u8> = all.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(path, bytes).unwrap();
    }
    let bytes = std::fs::read(path).expect("the fixture (RIPPLE_BLESS=1 writes it)");
    let want: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    assert_eq!(want.len(), all.len(), "the library changed: RIPPLE_BLESS=1");
    let worst = want
        .iter()
        .zip(&all)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(worst <= 1e-6, "{worst}");
    assert!(all.iter().any(|x| x.abs() > 0.01), "the fixture has sound");
}
