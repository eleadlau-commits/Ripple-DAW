//! Ripple's own VST3 and ARA host (`ripple-vst3`) loads the built Ripple Stems bundle: its ARA
//! factory, a document with a recording and a clip, the analysis in the background (ONNX
//! Runtime with the tiny stand-in model), the clip played back as its stems with their levels
//! (in the engine, without allocating), the parameters and the state.

mod common;
use common::*;
use ripple_engine::{new, Command, Config, Plugin, Sample, Slot, Transport};
use ripple_vst3::{find, Document, Mode, Model, Module, RegionModel, SourceModel, TrackModel};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;
use std::process::Command as Run;
use std::sync::Arc;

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

/// Builds the plug-in and lays it out as a .vst3 bundle, once; returns the folder holding it.
/// The tests take turns (`ONE`): one copy of the library, loaded by one test at a time.
fn bundle() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(build).clone()
}

static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn build() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = Run::new(cargo)
        .current_dir(&root)
        .args(["build", "-q", "-p", "ripple-plugin-stems", "--lib"])
        .status()
        .expect("cargo runs")
        .success();
    assert!(ok, "the plug-in builds");
    let (lib, arch, ext) = if cfg!(windows) {
        ("ripple_plugin_stems.dll", "x86_64-win", "vst3")
    } else if cfg!(target_os = "macos") {
        ("libripple_plugin_stems.dylib", "MacOS", "")
    } else {
        ("libripple_plugin_stems.so", "x86_64-linux", "so")
    };
    let target = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("target"));
    // In the target folder (kept for the next run, replaced each time).
    let dir = target.join("ripple-stems-test-bundle");
    let _ = std::fs::remove_dir_all(&dir);
    let contents = dir.join("Ripple Stems.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Ripple Stems");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(target.join("debug").join(lib), &dest).unwrap();
    dir
}

/// The plug-in's model and runtime: the tiny stand-in, ONNX Runtime from the tests' copy.
fn setup() {
    onnxruntime();
    // SAFETY: before the plug-in reads them; every test sets the same values.
    unsafe { std::env::set_var("RIPPLE_STEMS_MODEL", tiny_model()) };
}

fn recording(seconds: f64) -> Arc<Sample> {
    let (l, r) = mix(seconds);
    Arc::new(Sample::new(l, r))
}

fn model(sample: &Arc<Sample>, start: f64, len: f64, offset: f64) -> Model {
    Model {
        tracks: vec![TrackModel {
            track: 0,
            name: "Mix".into(),
            color: None,
        }],
        sources: vec![SourceModel {
            id: "media-1".into(),
            name: "mix.wav".into(),
            sample: sample.clone(),
        }],
        regions: vec![RegionModel {
            id: "clip-a".into(),
            name: "clip-a".into(),
            track: 0,
            source: "media-1".into(),
            start,
            len,
            offset,
            source_len: len,
        }],
        bpm: 120.0,
        beats: 4,
        unit: 4,
    }
}

fn run(p: &mut dyn Plugin, at: u64, n: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    p.process(
        &Transport::steady(true, at, 120.0, 4, 0),
        &[],
        &mut l,
        &mut r,
    );
    (l, r)
}

/// Waits until the plug-in has told the host its analysis is done, and checks it worked.
fn analysed(doc: &Document, bundle: &std::path::Path) {
    let t = std::time::Instant::now();
    while doc.poll().analysed < 1 {
        assert!(t.elapsed().as_secs() < 300, "the analysis ends");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The plug-in's own hook, from the same loaded library.
    let lib = unsafe { libloading::Library::new(ripple_vst3::binary_of(bundle)).unwrap() };
    let mut buf = [0u8; 512];
    let n = unsafe {
        let f = lib
            .get::<unsafe extern "C" fn(*mut u8, usize) -> usize>(b"ripple_stems_last_error")
            .unwrap();
        f(buf.as_mut_ptr(), buf.len())
    };
    assert_eq!(
        n,
        0,
        "the analysis failed: {}",
        String::from_utf8_lossy(&buf[..n.min(512)])
    );
}

#[test]
fn a_host_hands_it_a_clip_and_hears_its_stems_with_their_levels() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    setup();
    let dir = bundle();
    let path = find(std::slice::from_ref(&dir))[0].clone();
    let module = Module::load(&path).unwrap();
    let factory = module.ara().expect("an ARA factory");
    assert_eq!(factory.id, "com.ripple.stems");
    assert_eq!(factory.name, "Ripple Stems");
    assert_eq!(factory.archive_id, "com.ripple.stems.archive.1");
    assert!(factory.stretches);
    let cid = module.classes()[0].cid;
    let sample = recording(4.0);
    let doc = Document::new(&factory, "Song").unwrap();
    // A clip of 2 s at 1 s on the song, from 1 s into the recording.
    doc.apply(&model(&sample, 1.0, 2.0, 1.0));
    let (ctl, mut proc) = module
        .instantiate_ara(&cid, 256, Mode::Realtime, &doc)
        .unwrap();
    assert!(ctl.is_ara());
    let names: Vec<String> = ctl.params().iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, ["Vocals", "Drums", "Bass", "Other"]);
    assert_eq!(ctl.param_text(0, 0.0), "Off");
    assert_eq!(ctl.param_text(0, 1.0), "6.00 dB");
    ctl.ara_track(Some(0));
    analysed(&doc, &path);
    // At 1.5 s on the song: the recording's 1.5 s. All levels at 0 dB: the stems add up to it.
    let at = 72_000u64;
    let (l, r) = run(&mut proc, at, 256);
    let src = 72_000;
    assert!(
        error_db(&l, &sample.left[src..src + 256]) < -60.0,
        "{}",
        error_db(&l, &sample.left[src..src + 256])
    );
    assert!(error_db(&r, &sample.right[src..src + 256]) < -60.0);
    // Vocals off: the other three, 65% of the mix with the tiny model.
    ctl.set_param(0, 0.0);
    run(&mut proc, at, 256); // the level eases over a block
    let (l, _) = run(&mut proc, at, 256);
    let want: Vec<f32> = sample.left[src..src + 256]
        .iter()
        .map(|x| x * (1.0 - SHARE[3]))
        .collect();
    let db = error_db(&l, &want);
    assert!(db < -30.0, "without the vocals: {db:.1} dB off");
    // Outside the clip: silence; its input is ignored.
    let (l, _) = run(&mut proc, 10, 64);
    assert!(l.iter().all(|&x| x == 0.0));
    // The levels are its state.
    let state = ctl.state();
    ctl.set_param(0, 1.0);
    ctl.set_state(&state).unwrap();
    assert_eq!(ctl.params()[0].value, 0.0);
    // The archive is its own and refuses others'.
    let archive = doc.store().expect("an archive");
    assert!(archive.starts_with(b"RSTEMS1\n"));
    assert!(!doc.restore(&archive, "someone.else"));
    drop((ctl, proc, doc, factory, module));
}

#[test]
fn the_engine_plays_the_analysed_stems_without_allocating() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    setup();
    let dir = bundle();
    let path = find(std::slice::from_ref(&dir))[0].clone();
    let module = Module::load(&path).unwrap();
    let factory = module.ara().unwrap();
    let cid = module.classes()[0].cid;
    let sample = recording(2.0);
    let doc = Document::new(&factory, "Song").unwrap();
    doc.apply(&model(&sample, 0.0, 2.0, 0.0));
    let (ctl, proc) = module
        .instantiate_ara(&cid, 256, Mode::Realtime, &doc)
        .unwrap();
    ctl.ara_track(Some(0));
    analysed(&doc, &path);
    ctl.set_param(1, 0.5); // drums down: the stems are mixed, not the recording
    let config = Config {
        tracks: 2,
        clips_per_track: 4,
        max_block: 256,
        ..Config::default()
    };
    let (mut engine, mut c) = new(config);
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(proc)),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut calls = 0;
    let mut heard = 0.0f32;
    for _ in 0..40 {
        WATCHING.with(|w| w.set(true));
        engine.process(&mut l, &mut r);
        WATCHING.with(|w| w.set(false));
        calls += CALLS.with(|c| c.replace(0));
        heard = heard.max(l.iter().fold(0.0f32, |m, x| m.max(x.abs())));
        c.collect();
    }
    assert_eq!(calls, 0, "process touched the allocator {calls} times");
    assert!(heard > 0.1, "the stems play through the track: {heard}");
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: None,
    })
    .unwrap();
    engine.process(&mut l, &mut r);
    c.collect();
    drop((ctl, doc, factory, module));
}
