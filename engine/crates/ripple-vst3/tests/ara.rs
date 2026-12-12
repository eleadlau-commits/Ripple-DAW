//! Hosts the ARA test plug-in (crates/ripple-testara) end to end: its factory, a document
//! controller with a track, a recording and clips, the plug-in reading the recording through
//! the host's audio reader and analysing it, playing the clips as a playback renderer (in the
//! engine, without allocating), an edit made in it heard and archived, the archive restored
//! into a new document, and two document controllers side by side.

use ripple_engine::{new, Command, Config, Plugin, Sample, Slot, Transport};
use ripple_vst3::{
    binary_of, find, Document, Mode, Model, Module, RegionModel, SourceModel, TrackModel,
};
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

/// Builds the ARA test plug-in and lays it out as a .vst3 bundle; returns the folder.
pub fn bundle() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = Run::new(cargo)
        .current_dir(&root)
        .args(["build", "-q", "-p", "ripple-testara"])
        .status()
        .expect("cargo runs")
        .success();
    assert!(ok, "the ARA test plug-in builds");
    let (lib, arch, ext) = if cfg!(windows) {
        ("ripple_testara.dll", "x86_64-win", "vst3")
    } else if cfg!(target_os = "macos") {
        ("libripple_testara.dylib", "MacOS", "")
    } else {
        ("libripple_testara.so", "x86_64-linux", "so")
    };
    let built = root.join("target/debug").join(lib);
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ripple-ara-test-{}-{n}", std::process::id()));
    let contents = dir.join("Test ARA.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test ARA");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    dir
}

/// The plug-in's own test hooks, from the same loaded library.
struct Hooks {
    lib: libloading::Library,
}

impl Hooks {
    fn new(bundle: &std::path::Path) -> Self {
        // The library is already loaded by the module: this finds the same one.
        let lib = unsafe { libloading::Library::new(binary_of(bundle)).unwrap() };
        Hooks { lib }
    }

    /// The test's edit in the plug-in's window: a clip's gain.
    fn set_gain(&self, id: &str, gain: f32) -> u32 {
        let id = std::ffi::CString::new(id).unwrap();
        unsafe {
            let f = self
                .lib
                .get::<unsafe extern "C" fn(*const std::ffi::c_char, f32) -> u32>(
                    b"ripple_testara_set_gain",
                )
                .unwrap();
            f(id.as_ptr(), gain)
        }
    }

    /// (live document controllers, ARA initialisations).
    fn counts(&self) -> (u32, u32) {
        let (mut a, mut b) = (0, 0);
        unsafe {
            let f = self
                .lib
                .get::<unsafe extern "C" fn(*mut u32, *mut u32)>(b"ripple_testara_counts")
                .unwrap();
            f(&mut a, &mut b);
        }
        (a, b)
    }
}

const RATE: f64 = 48_000.0;

/// A second of a 440 Hz sine at 0.5, the left side, and 0.25 times it on the right.
fn tone() -> Arc<Sample> {
    let left: Vec<f32> = (0..48_000)
        .map(|i| 0.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / RATE).sin() as f32)
        .collect();
    let right = left.iter().map(|x| x * 0.5).collect();
    Arc::new(Sample::new(left, right))
}

fn model(sample: &Arc<Sample>, clips: &[(&str, f64, f64, f64)]) -> Model {
    Model {
        tracks: vec![TrackModel {
            track: 0,
            name: "Vocal".into(),
            color: Some([1.0, 0.5, 0.0]),
        }],
        sources: vec![SourceModel {
            id: "media-1".into(),
            name: "take.wav".into(),
            sample: sample.clone(),
        }],
        regions: clips
            .iter()
            .map(|&(id, start, len, offset)| RegionModel {
                id: id.into(),
                name: id.into(),
                track: 0,
                source: "media-1".into(),
                start,
                len,
                offset,
                source_len: len,
            })
            .collect(),
        bpm: 120.0,
        beats: 4,
        unit: 4,
    }
}

fn playing(at: u64) -> Transport {
    Transport::steady(true, at, 120.0, 4, 0)
}

/// Runs a plug-in for `n` frames from `at` (input `input` on both sides); returns left, right.
fn run(p: &mut dyn Plugin, at: u64, n: usize, input: f32) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (vec![input; n], vec![input; n]);
    p.process(&playing(at), &[], &mut l, &mut r);
    (l, r)
}

#[test]
fn an_ara_plugin_plays_edits_and_keeps_the_songs_clips() {
    let dir = bundle();
    let path = find(std::slice::from_ref(&dir))[0].clone();
    let module = Module::load(&path).unwrap();
    let hooks = Hooks::new(&path);
    let factory = module.ara().expect("an ARA factory");
    assert_eq!(factory.id, "org.ripple.testara");
    assert_eq!(factory.archive_id, "org.ripple.testara.archive.1");
    assert!(factory.stretches);
    assert_eq!(hooks.counts().1, 1, "ARA initialised once");
    let cid = module.classes()[0].cid;
    let sample = tone();

    let doc = Document::new(&factory, "Song").unwrap();
    // One clip: half a second from 0.5 s on the song, from 0.25 s into the recording.
    doc.apply(&model(&sample, &[("clip-a", 0.5, 0.5, 0.25)]));
    assert_eq!(doc.regions(), vec![(0, "clip-a".to_string())]);
    // It read the recording through the audio reader and analysed it.
    let updates = doc.poll();
    assert_eq!(updates.analysed, 1);
    let notes = doc.notes("media-1");
    assert_eq!(notes.len(), 1);
    let (freq, volume, start, len) = notes[0];
    assert!((freq - 440.0).abs() < 2.0, "{freq}");
    assert!((volume - 0.5).abs() < 1e-3, "{volume}");
    assert_eq!((start, len), (0.0, 1.0));

    // A playback renderer on the track.
    let (ctl, mut proc) = module
        .instantiate_ara(&cid, 256, Mode::Realtime, &doc)
        .unwrap();
    assert!(ctl.is_ara());
    // Not the renderer of any track yet: its input passes, nothing else.
    let (l, _) = run(&mut proc, 24_000, 256, 0.1);
    assert!(l.iter().all(|&x| (x - 0.1).abs() < 1e-6));
    ctl.ara_track(Some(0));
    // At 0.5 s + 100 frames on the song: the recording's 0.25 s + 100 frames, plus the input.
    let at = 24_000 + 100;
    let (l, r) = run(&mut proc, at, 64, 0.1);
    let src = 12_000 + 100;
    for i in 0..64 {
        assert!((l[i] - (sample.left[src + i] + 0.1)).abs() < 1e-6, "{i}");
        assert!((r[i] - (sample.right[src + i] + 0.1)).abs() < 1e-6, "{i}");
    }
    // Before the clip and after it: only the input.
    let (l, _) = run(&mut proc, 1000, 64, 0.0);
    assert!(l.iter().all(|&x| x == 0.0));
    let (l, _) = run(&mut proc, 48_000 + 10, 64, 0.0);
    assert!(l.iter().all(|&x| x == 0.0));
    // Stopped: silence from the renderer.
    let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
    proc.process(
        &Transport::steady(false, at, 120.0, 4, 0),
        &[],
        &mut l,
        &mut r,
    );
    assert!(l.iter().all(|&x| x == 0.0));

    // The clip moves to 0.75 s: the region follows (the renderer switched off and on).
    doc.apply(&model(&sample, &[("clip-a", 0.75, 0.5, 0.25)]));
    let (l, _) = run(&mut proc, 36_000, 8, 0.0);
    assert!((l[0] - sample.left[12_000]).abs() < 1e-6);

    // An edit in the plug-in: the clip at half its gain. The host hears of it and it plays.
    assert_eq!(hooks.set_gain("clip-a", 0.5), 1);
    assert_eq!(doc.poll().edits, 1);
    let (l, _) = run(&mut proc, 36_000, 8, 0.0);
    assert!((l[0] - 0.5 * sample.left[12_000]).abs() < 1e-6);

    // The edits as an archive, back in a new document with the same clips.
    let archive = doc.store().expect("an archive");
    assert!(archive.starts_with(b"RTARA1\n"));
    let doc2 = Document::new(&factory, "Song").unwrap();
    doc2.apply(&model(&sample, &[("clip-a", 0.75, 0.5, 0.25)]));
    assert!(doc2.restore(&archive, &factory.archive_id));
    assert!(
        !doc2.restore(&archive, "someone.else"),
        "another plug-in's archive"
    );
    let (_c2, mut p2) = module
        .instantiate_ara(&cid, 256, Mode::Offline, &doc2)
        .unwrap();
    _c2.ara_track(Some(0));
    let (l, _) = run(&mut p2, 36_000, 8, 0.0);
    assert!(
        (l[0] - 0.5 * sample.left[12_000]).abs() < 1e-6,
        "the restored edit plays (offline too)"
    );
    // The two document controllers are apart: an edit in the second leaves the first.
    assert_eq!(doc2.store().unwrap(), archive);
    assert_eq!(hooks.counts().0, 2);

    // A second clip; the first goes. Warped (twice as long as its audio): stretched.
    let mut m = model(&sample, &[("clip-b", 0.0, 0.5, 0.0)]);
    m.regions[0].source_len = 0.25;
    doc.apply(&m);
    assert_eq!(doc.regions(), vec![(0, "clip-b".to_string())]);
    let (l, _) = run(&mut proc, 200, 1, 0.0);
    assert!((l[0] - sample.left[100]).abs() < 1e-6, "half speed");
    let (l, _) = run(&mut proc, 36_000, 8, 0.0);
    assert!(l.iter().all(|&x| x == 0.0), "clip-a is gone");
    // Undone: clip-a comes back, its edit kept while it slept.
    doc.apply(&model(&sample, &[("clip-a", 0.75, 0.5, 0.25)]));
    let (l, _) = run(&mut proc, 36_000, 8, 0.0);
    assert!(
        (l[0] - 0.5 * sample.left[12_000]).abs() < 1e-6,
        "woken with its edit"
    );

    // The track goes from the song: the renderer has nothing to play.
    doc.apply(&Model::default());
    assert!(doc.regions().is_empty());
    let (l, _) = run(&mut proc, 200, 4, 0.25);
    assert!(l.iter().all(|&x| x == 0.25));

    drop((ctl, proc, _c2, p2, doc, doc2));
    assert_eq!(
        hooks.counts().0,
        0,
        "both document controllers went with their plug-ins"
    );
    drop(factory);
    assert_eq!(hooks.counts().1, 0, "ARA uninitialised");
    drop(module);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_engine_plays_an_ara_renderer_without_allocating() {
    let dir = bundle();
    let path = find(std::slice::from_ref(&dir))[0].clone();
    let module = Module::load(&path).unwrap();
    let factory = module.ara().unwrap();
    let cid = module.classes()[0].cid;
    let sample = tone();
    let doc = Document::new(&factory, "Song").unwrap();
    doc.apply(&model(&sample, &[("clip-a", 0.0, 1.0, 0.0)]));
    let (ctl, proc) = module
        .instantiate_ara(&cid, 256, Mode::Realtime, &doc)
        .unwrap();
    ctl.ara_track(Some(0));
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
    for k in 0..20 {
        // Halfway, the regions change under it (the gate keeps the audio half out).
        if k == 10 {
            doc.apply(&model(&sample, &[("clip-a", 0.0, 1.0, 0.5)]));
        }
        WATCHING.with(|w| w.set(true));
        engine.process(&mut l, &mut r);
        WATCHING.with(|w| w.set(false));
        calls += CALLS.with(|c| c.replace(0));
        heard = heard.max(l.iter().fold(0.0f32, |m, x| m.max(x.abs())));
        c.collect();
    }
    assert_eq!(calls, 0, "process touched the allocator {calls} times");
    assert!(
        heard > 0.2,
        "the renderer's clip plays through the track: {heard}"
    );
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: None,
    })
    .unwrap();
    engine.process(&mut l, &mut r);
    c.collect();
    drop((ctl, doc, factory, module));
    let _ = std::fs::remove_dir_all(dir);
}
