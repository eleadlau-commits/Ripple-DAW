//! The plug-in sandbox (crash isolation): the test plug-in run in a child process sounds as it
//! does in the app itself; when it crashes (hidden parameter 5), the host keeps going, the
//! plug-in is bypassed and says it crashed, and a new sandbox brings its state back.

use ripple_engine::{NoteEvent, Plugin, Transport};
use ripple_vst3::{find, sandbox, Mode, Module};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;
use std::process::Command as Run;
use std::sync::Arc;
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

/// The tests here one at a time: the first times its blocks against their limits, which the
/// other's engines and children would compete with on a small machine.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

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
    // A bundle of its own for each test (Windows won't overwrite a plug-in another has loaded).
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ripple-sandbox-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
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
    let _one = serial();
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

    // Its audio half allocates nothing, while it waits as when it gets an answer, inside a
    // marked callback as between callbacks (rendered ahead).
    let t = Transport::steady(true, 0, 120.0, 4, 0);
    let mut l = vec![0.5f32; 128];
    let mut r = vec![0.5f32; 128];
    WATCHING.with(|w| w.set(true));
    for i in 0..50 {
        if i % 2 == 0 {
            sandbox::begin_callback(256);
        }
        boxed.set_param_at(0, 3, 0.5);
        boxed.process(&t, &[on], &mut l, &mut r);
        if i % 2 == 0 {
            sandbox::end_callback();
        }
    }
    WATCHING.with(|w| w.set(false));
    assert_eq!(CALLS.with(|c| c.get()), 0, "the audio half allocated");

    // A plug-in that stalls once (8 ms, hidden parameter 7) inside a callback: that block is
    // stood in for at its limit (256 frames and a millisecond: 6.3 ms; the callback's share is
    // longer here) with its own last sound, not its dry input (M26). The next, inside a
    // callback while the child is still on the late block, is stood in for at once: the
    // callback doesn't wait for it. Once the child is back, the block after plays (crossfaded
    // in from the stand-in). Nothing allocates.
    let late = ctl.late();
    let x = vec![0.5f32; 256];
    let y: Vec<f32> = x.iter().map(|v| -v).collect();
    for p in [&mut local as &mut dyn Plugin, &mut boxed] {
        p.set_param_at(0, 0, 0.5);
        p.set_param_at(7, 0, 0.8);
    }
    let mut expect = [(x.clone(), y.clone()), (x.clone(), y.clone())];
    for (l, r) in expect.iter_mut() {
        local.process(&t, &[], l, r);
    }
    let [_, expect] = expect;
    let (mut l2, mut r2) = (x.clone(), y.clone());
    let (mut l3, mut r3) = (x.clone(), y.clone());
    let (mut l4, mut r4) = (x.clone(), y.clone());
    // What it played last (0.5 through the gain at 0.5, as set above).
    let last = l[127];
    WATCHING.with(|w| w.set(true));
    sandbox::begin_callback(1024);
    let start = Instant::now();
    boxed.process(&t, &[], &mut l2, &mut r2);
    let first = start.elapsed();
    sandbox::end_callback();
    sandbox::begin_callback(1024);
    let start = Instant::now();
    boxed.process(&t, &[], &mut l3, &mut r3);
    let second = start.elapsed();
    sandbox::end_callback();
    WATCHING.with(|w| w.set(false));
    std::thread::sleep(Duration::from_millis(10));
    WATCHING.with(|w| w.set(true));
    sandbox::begin_callback(1024);
    boxed.process(&t, &[], &mut l4, &mut r4);
    sandbox::end_callback();
    WATCHING.with(|w| w.set(false));
    assert_eq!(CALLS.with(|c| c.get()), 0, "the audio half allocated");
    assert!(
        first < Duration::from_millis(8),
        "within its limit: {first:?}"
    );
    assert!(
        l2.iter().all(|v| (v - last).abs() < 1e-6),
        "the stalled block is its last sound, not dry ({:?} against {last})",
        &l2[..4]
    );
    assert!(
        second < Duration::from_millis(1),
        "the callback doesn't wait for a child that is behind: {second:?}"
    );
    assert_eq!(ctl.late(), late + 2, "the stalled block and the one after");
    let x = sandbox::conceal::XFADE;
    assert_eq!(
        (&l4[x..], &r4[x..]),
        (&expect.0[x..], &expect.1[x..]),
        "then it plays"
    );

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
    assert_eq!(ctl.late(), late + 2, "no other block went unanswered");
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

    // It crashes: the host goes on, the effect is stood in for and then bypassed (its input
    // passes on, M26: after the stand-in's hold and fade), and the control half says so.
    ctl.set_param(5, 1.0);
    let start = Instant::now();
    block(&mut boxed, 1.0, &[]);
    assert!(start.elapsed() < Duration::from_millis(50), "bounded wait");
    let until = Instant::now() + Duration::from_secs(5);
    while !ctl.crashed() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ctl.crashed(), "it says it crashed");
    for i in 0..10 {
        let start = Instant::now();
        let (l, r) = block(&mut boxed, 1.0, &[]);
        if (i + 1) * 128 >= sandbox::conceal::HOLD + sandbox::conceal::FADE {
            assert!(
                l.iter().all(|x| *x == 1.0) && r.iter().all(|x| *x == -1.0),
                "bypassed"
            );
        }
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

/// M24 referee: a track with a sandboxed plug-in is rendered ahead on the workers, between
/// callbacks, like any other, and sounds bit for bit as with the plug-in in the app; so does
/// one with three in a row, played as a run (M25).
#[test]
fn a_sandboxed_track_goes_ahead_and_sounds_the_same() {
    let _one = serial();
    use ripple_engine::{new, Clip, Command, Config, Sample, Slot};
    sandbox::set_host_exe(env!("CARGO_BIN_EXE_ripple-plughost").into(), vec![]);
    let path = bundle();
    let module = Module::load(&path).expect("loads");
    let info = module.classes().remove(0);
    let n = 64;
    let mut keep = Vec::new();
    let mut controls = Vec::new();
    let mut play = |boxed: bool| {
        let (mut engine, mut ctl) = new(Config {
            max_block: n,
            tracks: 3,
            clips_per_track: 1,
            queue: 64,
            record_buffer: 1024,
            max_latency: 256,
            returns: ripple_engine::RETURNS,
            voices: 8,
            workers: 2,
        });
        for t in 0..3 {
            let k = t as f32 + 1.0;
            let sample = Arc::new(Sample::new(
                (0..48_000)
                    .map(|i| ((i as f32) * 0.01 * k).sin() * 0.3)
                    .collect(),
                (0..48_000)
                    .map(|i| ((i as f32) * 0.013 * k).cos() * 0.3)
                    .collect(),
            ));
            ctl.send(Command::AddClip {
                track: t,
                clip: Clip::whole(1, 0, sample),
            })
            .unwrap();
            // Offline: the waits are patient, so a slow machine can't make a block late here.
            // Track 0 has three in a row (M25: a run, handing the block on).
            for slot in 0..if t == 0 { 3 } else { 1 } {
                let g = 0.3 + 0.1 * t as f64 + 0.2 * slot as f64;
                let plugin: Box<dyn Plugin> = if boxed {
                    let (c, mut p) = sandbox::spawn(&path, info.clone(), n, Mode::Offline).unwrap();
                    p.set_param_at(0, 0, g);
                    controls.push(c);
                    Box::new(p)
                } else {
                    let (c, mut p) = module.instantiate_in(&info.cid, n, Mode::Offline).unwrap();
                    p.set_param_at(0, 0, g);
                    keep.push(c);
                    Box::new(p)
                };
                ctl.send(Command::SetPlugin {
                    track: t,
                    slot: Slot::Insert(slot),
                    plugin: Some(plugin),
                })
                .unwrap();
            }
        }
        ctl.send(Command::Play).unwrap();
        engine.set_anticipative(true);
        engine.set_anticipative_depth(4);
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        let mut out = Vec::new();
        // (No callbacks marked: the other test here times its own; offline waits ignore them.)
        for i in 0..(48_000 / n + 200) {
            if i % 100 == 0 {
                // Time for the children to link up (their control side, every 20 ms).
                std::thread::sleep(Duration::from_millis(5));
            }
            engine.process(&mut l, &mut r);
            out.extend_from_slice(&l);
            out.extend_from_slice(&r);
        }
        (out, engine.ahead_stats().tracks)
    };
    let (here, here_ahead) = play(false);
    let runs = sandbox::runs();
    let (there, there_ahead) = play(true);
    assert!(sandbox::runs() > runs, "track 0's three went as one");
    assert!(here_ahead > 0, "the tracks went ahead in the app");
    assert!(there_ahead > 0, "and sandboxed");
    assert!(here.iter().any(|x| *x != 0.0));
    assert!(here == there, "the same sound, bit for bit");
    assert!(controls.iter().all(|c| c.late() == 0));
}

/// Waits for the plug-in to say (an edit of hidden parameter 9) that its window was attached
/// (1) or removed (0).
fn heard_view(ctl: &sandbox::SandboxControl, value: f64) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if ctl
            .take_edits()
            .iter()
            .any(|e| e.id == 9 && e.value == value)
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// M25 (bug 1 of the M24 referee): a sandboxed plug-in's own window opens in its sandbox (a
/// real window on Windows; the test plug-in's headless view elsewhere), resizes both ways,
/// comes to the front when asked again, closes, opens again, and goes with a crash while the
/// host plays on.
#[test]
fn a_sandboxed_plugins_window_opens_resizes_and_closes_in_its_sandbox() {
    let _one = serial();
    sandbox::set_host_exe(env!("CARGO_BIN_EXE_ripple-plughost").into(), vec![]);
    let path = bundle();
    let module = Module::load(&path).expect("loads");
    let info = module.classes().remove(0);
    let (ctl, mut boxed) =
        sandbox::spawn(&path, info.clone(), 256, Mode::Realtime).expect("starts");
    assert!(ctl.has_editor(), "it has a window its sandbox can show");
    assert_eq!(ctl.editor_size(), None, "none open yet");

    // Open: the view is attached in the child, at its own size.
    assert_eq!(ctl.open_editor(0, 0).expect("opens"), (320, 200));
    assert!(heard_view(&ctl, 1.0), "the view was attached");
    assert_eq!(ctl.editor_size(), Some((320, 200)));
    // The plug-in asks for a size (hidden parameter 8): the window follows.
    ctl.show_param(8, 0.5);
    assert_eq!(ctl.editor_size(), Some((500, 250)));
    // A person drags it smaller than the plug-in allows: it settles at its smallest.
    assert_eq!(ctl.drag_editor(150, 80), Some((200, 100)));
    assert_eq!(ctl.drag_editor(640, 360), Some((640, 360)));
    // Asked again while open: the same window, to the front (no second view).
    assert_eq!(ctl.open_editor(0, 0).expect("still open"), (640, 360));
    assert!(!heard_view_soon(&ctl, 1.0), "not attached twice");
    // Its sound goes on while the window is open.
    ctl.set_param(0, 0.5);
    let (l, _) = block(&mut boxed, 1.0, &[]);
    assert!((l[127] - 0.5).abs() < 1e-6, "it plays: {}", l[127]);

    // Closed: the view is removed; it opens again afterwards.
    ctl.close_editor();
    assert!(heard_view(&ctl, 0.0), "the view was removed");
    assert_eq!(ctl.editor_size(), None);
    assert_eq!(ctl.open_editor(0, 1).expect("opens again"), (320, 200));
    assert!(heard_view(&ctl, 1.0));

    // A crash with the window open takes only the sandbox (and its window) down.
    ctl.set_param(5, 1.0);
    let _ = block(&mut boxed, 1.0, &[]);
    let until = Instant::now() + Duration::from_secs(5);
    while !ctl.crashed() && Instant::now() < until {
        let _ = block(&mut boxed, 1.0, &[]);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(ctl.crashed(), "it says it crashed");
    assert!(
        ctl.open_editor(0, 0).is_err(),
        "no window from a crashed sandbox"
    );
    assert_eq!(ctl.editor_size(), None);
}

/// Whether the plug-in says so within a short while (for what must not happen).
fn heard_view_soon(ctl: &sandbox::SandboxControl, value: f64) -> bool {
    std::thread::sleep(Duration::from_millis(100));
    ctl.take_edits()
        .iter()
        .any(|e| e.id == 9 && e.value == value)
}

/// M25: sandboxed plug-ins next to each other in a chain play a block with one round trip, each
/// child handing its result straight to the next; bit for bit what one after another makes,
/// without allocating. A stall in the middle loses that block from there on only, and the run
/// plays again after.
#[test]
fn a_run_of_sandboxes_hands_the_block_on_and_sounds_the_same() {
    let _one = serial();
    sandbox::set_host_exe(env!("CARGO_BIN_EXE_ripple-plughost").into(), vec![]);
    let path = bundle();
    let module = Module::load(&path).expect("loads");
    let info = module.classes().remove(0);
    let n = 128;
    let gains = [0.3, 0.7, 0.45];
    let mut keep = Vec::new();
    // (Offline, as the first sandboxes: the test plug-in adds an offset offline.)
    let mut locals = Vec::new();
    for g in gains {
        let (c, mut p) = module
            .instantiate_in(&info.cid, 256, Mode::Offline)
            .unwrap();
        p.set_param_at(0, 0, g);
        keep.push(c);
        locals.push(p);
    }
    let run = |mode: Mode| {
        let (mut ctls, mut boxed) = (Vec::new(), Vec::new());
        for g in gains {
            let (c, mut p) = sandbox::spawn(&path, info.clone(), 256, mode).unwrap();
            p.set_param_at(0, 0, g);
            ctls.push(c);
            boxed.push(p);
        }
        (ctls, boxed)
    };
    // Offline first (patient waits: a busy machine can't make a block late), then in real time.
    let (ctls, mut boxed) = run(Mode::Offline);
    let t = Transport::steady(true, 0, 120.0, 4, 0);
    let x: Vec<f32> = (0..n).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    let y: Vec<f32> = (0..n).map(|i| (i as f32 * 0.07).cos() * 0.5).collect();
    let mut expect = || {
        let (mut l, mut r) = (x.clone(), y.clone());
        for p in locals.iter_mut() {
            p.process(&t, &[], &mut l, &mut r);
        }
        (l, r)
    };
    let want = expect();
    // One block through the run (one by one when it can't go together); whether it went
    // together. Nothing here allocates.
    let play = |boxed: &mut [ripple_vst3::sandbox::Sandboxed], l: &mut [f32], r: &mut [f32]| {
        let [a, b, c] = boxed else { unreachable!() };
        let mut rest: [Option<&mut dyn Plugin>; 2] = [Some(b), Some(c)];
        sandbox::begin_callback(256);
        let ran = a.process_run(&mut rest, &t, l, r);
        if !ran {
            a.process(&t, &[], l, r);
            for p in rest.iter_mut().flatten() {
                p.process(&t, &[], l, r);
            }
        }
        sandbox::end_callback();
        ran
    };
    // The children link to the next within a few tens of ms; until then, one by one.
    let until = Instant::now() + Duration::from_secs(5);
    let mut together = false;
    while !together && Instant::now() < until {
        let (mut l, mut r) = (x.clone(), y.clone());
        together = play(&mut boxed, &mut l, &mut r);
        assert_eq!((l, r), want, "the same, together or not");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(together, "the run plays together");
    let runs = sandbox::runs();
    let (mut l, mut r) = (x.clone(), y.clone());
    let (mut apart, mut wrong) = (0, 0);
    WATCHING.with(|w| w.set(true));
    for _ in 0..50 {
        l.copy_from_slice(&x);
        r.copy_from_slice(&y);
        apart += !play(&mut boxed, &mut l, &mut r) as u32;
        wrong += ((&l, &r) != (&want.0, &want.1)) as u32;
    }
    WATCHING.with(|w| w.set(false));
    assert_eq!(CALLS.with(|c| c.get()), 0, "the run allocated");
    assert_eq!((apart, wrong), (0, 0), "together, and the same");
    assert!(sandbox::runs() >= runs + 50);
    assert!(ctls.iter().all(|c| c.late() == 0));

    drop(ctls);
    let (ctls, mut boxed) = run(Mode::Realtime);
    let until = Instant::now() + Duration::from_secs(5);
    let mut together = false;
    while !together && Instant::now() < until {
        let (mut l, mut r) = (x.clone(), y.clone());
        together = play(&mut boxed, &mut l, &mut r);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(together, "the run plays together in real time");
    let before: Vec<u64> = ctls.iter().map(|c| c.late()).collect();

    // The middle one stalls (8 ms): the first is heard, the middle is late and the last
    // never gets the block; both stand in with their own last sound (M26), so the run plays
    // its last block's sound on from where it was, not the first's result.
    boxed[1].set_param_at(7, 0, 0.8);
    let (mut l, mut r) = (x.clone(), y.clone());
    let start = Instant::now();
    play(&mut boxed, &mut l, &mut r);
    assert!(
        start.elapsed() < Duration::from_millis(8),
        "within the share"
    );
    let first = {
        let (c, mut p) = module
            .instantiate_in(&info.cid, 256, Mode::Realtime)
            .unwrap();
        p.set_param_at(0, 0, gains[0]);
        let (mut l, mut r) = (x.clone(), y.clone());
        p.process(&t, &[], &mut l, &mut r);
        drop(c);
        (l, r)
    };
    assert_ne!((&l, &r), (&first.0, &first.1), "not the first's result");
    // The run's last block (in real time: the input times the three gains) mirrored at its
    // end: it goes on from its last frame.
    let heard: Vec<f32> = x.iter().map(|v| v * 0.3 * 0.7 * 0.45).collect();
    let slope = (heard[n - 1] - heard[n - 2]).abs();
    assert!(
        (l[0] - heard[n - 1]).abs() <= 2.0 * slope + 1e-4,
        "{} goes on from {}",
        l[0],
        heard[n - 1]
    );
    let lost_at = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let (a, b) = (lost_at(&l), lost_at(&heard));
    assert!((a / b - 1.0).abs() < 0.5, "its level: {a} against {b}");
    let late: Vec<u64> = ctls.iter().map(|c| c.late()).collect();
    let lost: Vec<u64> = late.iter().zip(&before).map(|(a, b)| a - b).collect();
    assert_eq!(lost, [0, 1, 1], "the middle late, the last never asked");
    // Then it plays again (once the late answer is in, so a busy machine can't make the next
    // block's one wait miss): one by one, then together.
    std::thread::sleep(Duration::from_millis(10));
    let until = Instant::now() + Duration::from_secs(5);
    let mut again = 0;
    while again < 5 && Instant::now() < until {
        let (mut l, mut r) = (x.clone(), y.clone());
        if play(&mut boxed, &mut l, &mut r) {
            again += 1;
            let bad = l
                .iter()
                .zip(&x)
                .position(|(a, b)| (a - b * 0.3 * 0.7 * 0.45).abs() >= 1e-3);
            assert!(
                bad.is_none(),
                "frame {bad:?}: {:?} against {:?}, late {:?}",
                &l[..6],
                x[..6]
                    .iter()
                    .map(|v| v * 0.3 * 0.7 * 0.45)
                    .collect::<Vec<_>>(),
                ctls.iter().map(|c| c.late()).collect::<Vec<_>>()
            );
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(again, 5, "together again");
    let after: u64 = ctls.iter().map(|c| c.late()).sum();
    assert_eq!(
        after,
        late.iter().sum::<u64>(),
        "only the stalled block lost"
    );
}
