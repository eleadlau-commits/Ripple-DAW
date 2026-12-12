//! The plug-in sandbox (crash isolation): the test plug-in run in a child process sounds as it
//! does in the app itself; when it crashes (hidden parameter 5), the host keeps going, the
//! plug-in is bypassed and says it crashed, and a new sandbox brings its state back.

use ripple_engine::{NoteEvent, Plugin, Transport};
use ripple_vst3::{find, sandbox, Mode, Module};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;
use std::process::Command as Run;
use std::time::{Duration, Instant};

struct Counting;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

fn note() {
    let _ = WATCHING.try_with(|w| {
        if w.get() {
            let _ = CALLS.try_with(|c| c.set(c.get() + 1));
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

/// Builds the test plug-in and lays it out as a .vst3 bundle; returns the bundle.
fn bundle() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = Run::new(cargo)
        .current_dir(&root)
        .args(["build", "-q", "-p", "ripple-testplug"])
        .status()
        .expect("cargo runs")
        .success();
    assert!(ok, "the test plug-in builds");
    let (lib, arch, ext) = if cfg!(windows) {
        ("ripple_testplug.dll", "x86_64-win", "vst3")
    } else if cfg!(target_os = "macos") {
        ("libripple_testplug.dylib", "MacOS", "")
    } else {
        ("libripple_testplug.so", "x86_64-linux", "so")
    };
    let built = root.join("target/debug").join(lib);
    let dir = std::env::temp_dir().join(format!("ripple-sandbox-test-{}", std::process::id()));
    let contents = dir.join("Test Gain.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test Gain");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    find(&[dir]).remove(0)
}

fn block(p: &mut dyn Plugin, x: f32, events: &[NoteEvent]) -> (Vec<f32>, Vec<f32>) {
    let t = Transport::steady(true, 0, 120.0, 4, 0);
    let mut l = vec![x; 128];
    let mut r = vec![-x; 128];
    p.process(&t, events, &mut l, &mut r);
    (l, r)
}

#[test]
fn a_sandboxed_plugin_sounds_the_same_and_survives_its_crash() {
    sandbox::set_host_exe(env!("CARGO_BIN_EXE_ripple-plughost").into(), vec![]);
    let path = bundle();
    let module = Module::load(&path).expect("loads");
    let info = module.classes().remove(0);
    let (local_ctl, mut local) = module.instantiate(&info.cid, 256).expect("makes");
    let (ctl, mut boxed) =
        sandbox::spawn(&path, info.clone(), 256, Mode::Realtime).expect("starts");
    assert!(!ctl.crashed());
    assert_ne!(ctl.pid(), std::process::id(), "in a process of its own");

    // The same parameters, the same delay, the same sound (gain, notes, parameter points).
    assert_eq!(ctl.params(), local_ctl.params());
    assert_eq!(boxed.latency(), local.latency());
    assert_eq!(ctl.param_text(0, 0.5), local_ctl.param_text(0, 0.5));
    for p in [&mut local as &mut dyn Plugin, &mut boxed] {
        p.set_param_at(0, 64, 0.5);
    }
    let on = NoteEvent::note(10, true, 60, 0.8);
    for _ in 0..3 {
        let a = block(&mut local, 0.5, &[on]);
        let b = block(&mut boxed, 0.5, &[on]);
        assert_eq!(a, b);
    }
    local_ctl.set_param(0, 0.25);
    ctl.set_param(0, 0.25);
    assert_eq!(block(&mut local, 1.0, &[]), block(&mut boxed, 1.0, &[]));
    // The plug-in's own edits (its audio half moving the Gain, hidden parameter 3) come back.
    ctl.set_param(3, 0.6);
    let (l, _) = block(&mut boxed, 1.0, &[]);
    assert!((l[127] - 0.6).abs() < 1e-6, "{}", l[127]);
    let until = Instant::now() + Duration::from_secs(2);
    let mut edits = Vec::new();
    while edits.is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(30));
        edits = ctl.take_edits();
    }
    assert!(
        edits
            .iter()
            .any(|e| e.id == 0 && (e.value - 0.6).abs() < 1e-9),
        "{edits:?}"
    );

    // State goes both ways.
    let state = ctl.state();
    assert!(!state.is_empty());
    ctl.set_state(&local_ctl.state()).expect("takes the state");
    assert_eq!(block(&mut local, 1.0, &[]), block(&mut boxed, 1.0, &[]));
    ctl.set_state(&state).unwrap();
    let saved = ctl.state();

    // Its audio half allocates nothing, while it waits as when it gets an answer.
    let t = Transport::steady(true, 0, 120.0, 4, 0);
    let mut l = vec![0.5f32; 128];
    let mut r = vec![0.5f32; 128];
    WATCHING.with(|w| w.set(true));
    for _ in 0..50 {
        boxed.set_param_at(0, 3, 0.5);
        boxed.process(&t, &[on], &mut l, &mut r);
    }
    WATCHING.with(|w| w.set(false));
    assert_eq!(CALLS.with(|c| c.get()), 0, "the audio half allocated");

    // How long a block takes there and back, against the plug-in in the app itself.
    let mut time = |p: &mut dyn Plugin| {
        let mut best = Duration::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            for _ in 0..200 {
                p.process(&t, &[], &mut l, &mut r);
            }
            best = best.min(start.elapsed() / 200);
        }
        best
    };
    let (a, b) = (time(&mut local), time(&mut boxed));
    println!("a 128-frame block: {a:?} in the app, {b:?} in a sandbox");
    assert_eq!(ctl.late(), 0, "no block went unanswered");
    // And paced as the audio interface paces it (a block every 2.7 ms: the child has gone to
    // sleep by the next one, so this counts waking it).
    let mut worst = Duration::ZERO;
    let mut sum = Duration::ZERO;
    for _ in 0..100 {
        std::thread::sleep(Duration::from_micros(2_700));
        let start = Instant::now();
        boxed.process(&t, &[], &mut l, &mut r);
        let took = start.elapsed();
        sum += took;
        worst = worst.max(took);
    }
    println!(
        "paced: {:?} on average, {worst:?} at worst, {} late",
        sum / 100,
        ctl.late()
    );

    // It crashes: the host goes on, the effect is bypassed (its input passes on), and the
    // control half says so.
    ctl.set_param(5, 1.0);
    let start = Instant::now();
    let (l, r) = block(&mut boxed, 1.0, &[]);
    assert!(
        l.iter().all(|x| *x == 1.0) && r.iter().all(|x| *x == -1.0),
        "bypassed"
    );
    assert!(start.elapsed() < Duration::from_millis(50), "bounded wait");
    let until = Instant::now() + Duration::from_secs(5);
    while !ctl.crashed() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ctl.crashed(), "it says it crashed");
    for _ in 0..10 {
        let start = Instant::now();
        let (l, _) = block(&mut boxed, 1.0, &[]);
        assert!(l.iter().all(|x| *x == 1.0));
        assert!(
            start.elapsed() < Duration::from_millis(5),
            "no wait once it's gone"
        );
    }
    assert!(!boxed.sounding());
    assert!(ctl.params().is_empty());
    // What it last said its state was is kept, and a new sandbox takes it back.
    assert_eq!(ctl.state(), saved);
    let (ctl2, mut boxed2) = sandbox::spawn(&path, info, 256, Mode::Realtime).expect("reloads");
    ctl2.set_state(&saved).unwrap();
    local_ctl.set_state(&saved).unwrap();
    assert_eq!(block(&mut local, 1.0, &[]), block(&mut boxed2, 1.0, &[]));
    drop(ctl);
    drop(ctl2);
}

#[test]
fn a_plugin_that_wont_load_says_why() {
    sandbox::set_host_exe(env!("CARGO_BIN_EXE_ripple-plughost").into(), vec![]);
    let info = ripple_vst3::ClassInfo {
        cid: [7; 16],
        name: "Nothing".into(),
        vendor: String::new(),
        categories: String::new(),
    };
    let e = sandbox::spawn(
        std::path::Path::new("/nowhere.vst3"),
        info,
        256,
        Mode::Realtime,
    )
    .err()
    .expect("fails");
    assert!(!e.0.is_empty());
}
