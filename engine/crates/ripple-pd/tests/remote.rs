//! Isolated patches (`ripple_pd::remote`), with a stand-in for the desktop's other process: a
//! patch loaded here behind the `Remote` interface, which a flag can make "crash". A patch moves
//! into it and back while it plays, a crashed one is bypassed and reported, and a restart
//! brings it back with its parameters. (Its own test binary: isolation is set for the process.)

use ripple_pd::remote::{self, Audio, Remote, Reply, Spawned};
use ripple_pd::{Loaded, Midi, BLOCK};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Counts this thread's allocator calls while watching: the audio side of a move (taking the
/// new instance, leaving the old one) and of a call elsewhere must make none.
struct Counting;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<u64> = const { Cell::new(0) };
}

fn note() {
    let _ = WATCHING.try_with(|w| {
        if w.get() {
            let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static A: Counting = Counting;

/// Runs `f` as the audio side; how many allocator calls it made.
fn audio_side(f: impl FnOnce()) -> u64 {
    ALLOCS.with(|c| c.set(0));
    WATCHING.with(|w| w.set(true));
    f();
    WATCHING.with(|w| w.set(false));
    ALLOCS.with(|c| c.get())
}

/// Input times the `gain` parameter (0..2, default 1).
const GAIN: &str = "#N canvas 0 50 450 300 12;\n\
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

/// Each note up an octave, and prints it.
const OCTAVE: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 notein;\n\
#X obj 30 60 + 12;\n\
#X obj 30 120 noteout;\n\
#X obj 150 60 print up;\n\
#X connect 0 0 1 0;\n\
#X connect 1 0 2 0;\n\
#X connect 0 1 2 1;\n\
#X connect 0 2 2 2;\n\
#X connect 1 0 3 0;\n";

/// The "other process": a patch loaded here.
struct Stand {
    patch: Loaded,
    crashed: Arc<AtomicBool>,
}

static CALLS: AtomicUsize = AtomicUsize::new(0);
static FLAGS: Mutex<Vec<Arc<AtomicBool>>> = Mutex::new(Vec::new());

impl Remote for Stand {
    fn call(
        &mut self,
        params: &[(u8, f32)],
        midi: Option<Midi>,
        audio: Option<Audio<'_>>,
        reply: &mut dyn FnMut(Reply<'_>),
    ) -> bool {
        if self.crashed.load(Ordering::Acquire) {
            return false;
        }
        CALLS.fetch_add(1, Ordering::Relaxed);
        for &(i, v) in params {
            self.patch.set_param(i as usize, v);
        }
        if let Some(m) = midi {
            self.patch.midi_in(m);
        }
        if let Some((input, output)) = audio {
            self.patch.tick(input, output);
        }
        self.patch.midi_out(|m| reply(Reply::Midi(m)));
        let mut buf = [0u8; 64];
        let n = self.patch.console().take_into(&mut buf);
        if n > 0 {
            reply(Reply::Printed(&buf[..n]));
        }
        true
    }
}

fn stand(text: &str) -> Result<Spawned, String> {
    let patch = Loaded::load_here(text).ok_or("no patch")?;
    let crashed = Arc::new(AtomicBool::new(false));
    FLAGS.lock().unwrap().push(crashed.clone());
    Ok(Spawned {
        errors: patch.errors().to_string(),
        remote: Box::new(Stand {
            patch,
            crashed: crashed.clone(),
        }),
        crashed,
    })
}

fn tick(p: &mut Loaded, x: f32) -> f32 {
    let input = [x; 2 * BLOCK];
    let mut output = [0.0; 2 * BLOCK];
    p.tick(&input, &mut output);
    output[10]
}

#[test]
fn a_patch_moves_out_and_back_while_it_plays_and_a_crash_is_bypassed_then_restarted() {
    // In the app at first.
    let mut p = Loaded::load_text(GAIN).unwrap();
    p.set_param(0, 0.25); // gain 0.5
    assert!(!p.isolated());
    assert_eq!(tick(&mut p, 1.0), 0.5);
    assert_eq!(remote::counts(), (1, 0));

    // Isolation on: it moves at its next tick, keeping its parameter.
    assert!(remote::set_isolation(Some(stand)).is_empty());
    assert_eq!(remote::counts(), (0, 1));
    let before = CALLS.load(Ordering::Relaxed);
    let mut out = 0.0;
    assert_eq!(
        audio_side(|| out = tick(&mut p, 1.0)),
        0,
        "the move allocates nothing"
    );
    assert_eq!(out, 0.5);
    assert!(p.isolated());
    assert!(CALLS.load(Ordering::Relaxed) > before, "ran elsewhere");
    remote::maintain(); // the instance it left is closed
                        // A new patch starts isolated; MIDI goes there and back, with what it printed.
    let mut q = Loaded::load_text(OCTAVE).unwrap();
    assert!(q.isolated());
    q.midi_in(Midi::Note {
        channel: 2,
        pitch: 60,
        velocity: 90,
    });
    let mut heard = Vec::new();
    q.midi_out(|m| heard.push(m));
    assert_eq!(
        heard,
        vec![Midi::Note {
            channel: 2,
            pitch: 72,
            velocity: 90
        }]
    );
    let r = ripple_pd::console::reports();
    let printed = r.iter().find(|r| r.hash == q.hash()).unwrap();
    assert!(printed.text.contains("up: 72"), "{:?}", printed.text);
    assert!(remote::crashed().is_empty());

    // The gain patch's process crashes: it is bypassed (its input comes out) and reported.
    FLAGS.lock().unwrap()[0].store(true, Ordering::Release);
    assert_eq!(remote::crashed(), vec![p.hash()]);
    assert_eq!(tick(&mut p, 1.0), 1.0, "bypassed");
    assert_eq!(tick(&mut q, 0.0), 0.0, "the other patch plays on");
    // Restarted: a fresh process, its parameter sent again.
    assert_eq!(remote::restart(p.hash()), Ok(1));
    assert!(remote::crashed().is_empty());
    assert_eq!(audio_side(|| out = tick(&mut p, 1.0)), 0);
    assert_eq!(out, 0.5);
    assert_eq!(remote::restart(p.hash()), Ok(0), "only crashed ones");

    // Isolation off: both come back into the app.
    assert!(remote::set_isolation(None).is_empty());
    assert_eq!(tick(&mut p, 2.0), 1.0);
    assert!(!p.isolated());
    tick(&mut q, 0.0);
    assert!(!q.isolated());
    remote::maintain();
    assert_eq!(remote::counts(), (2, 0));
    drop((p, q));
    assert_eq!(remote::counts(), (0, 0));
}
