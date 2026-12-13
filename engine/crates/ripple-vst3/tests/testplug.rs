//! Hosts the test plug-in (crates/ripple-testplug) end to end: find it in a bundle, list it,
//! make it, process audio and notes, change a parameter, save and bring back its state.

use ripple_engine::{
    new, Clip, Command, Config, Envelope, EventKind, NoteEvent, Plugin, Sample, Slot, Transport,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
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
use ripple_vst3::{find, split_state, Gesture, Mode, Module};
use std::path::PathBuf;
use std::process::Command as Run;

/// Builds the test plug-in and lays it out as a .vst3 bundle; returns the folder holding it.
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
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ripple-vst3-test-{}-{n}", std::process::id()));
    let contents = dir.join("Test Gain.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Test Gain");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    dir
}

fn stopped() -> Transport {
    Transport::steady(false, 0, 120.0, 4, 0)
}

#[test]
fn hosts_the_test_plugin() {
    let dir = bundle();
    let found = find(std::slice::from_ref(&dir));
    assert_eq!(found.len(), 1, "{found:?}");
    let module = Module::load(&found[0]).expect("loads");
    let classes = module.classes();
    // The gain, then the W1 ducker and multi-output instrument (tests/buses.rs).
    assert_eq!(classes.len(), 3);
    assert_eq!(classes[0].name, "Ripple Test Gain");
    assert!(!classes[0].is_instrument());

    let (ctl, mut proc) = module.instantiate(&classes[0].cid, 256).expect("makes");
    // Its window (a headless stub) opens, asks for a new size and closes, in the app itself.
    assert!(ctl.has_editor(), "the test plug-in has a window");
    {
        let asked = std::rc::Rc::new(std::cell::Cell::new((0, 0)));
        let heard = asked.clone();
        let (editor, size) = unsafe {
            ctl.open_editor(
                std::ptr::null_mut(),
                Box::new(move |w, h| heard.set((w, h))),
            )
        }
        .expect("its window opens");
        assert_eq!(size, (320, 200));
        let opened = ctl.take_edits();
        assert!(
            opened.iter().any(|e| e.id == 9 && e.value == 1.0),
            "attached"
        );
        ctl.show_param(8, 0.5);
        assert_eq!(asked.get(), (500, 250), "it asked for a new size");
        assert!(editor.resizable());
        assert_eq!(editor.resized(150, 80), (200, 100), "its smallest");
        drop(editor);
        let closed = ctl.take_edits();
        assert!(
            closed.iter().any(|e| e.id == 9 && e.value == 0.0),
            "removed"
        );
    }
    let params = ctl.params();
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].name, "Gain");
    assert_eq!(proc.latency(), 32, "its delay, for compensation");
    // It changes its delay and says so (restartComponent, kLatencyChanged): the host reads it
    // again on the UI thread, and the audio half reports the new one.
    assert_eq!(ctl.refresh_latency(), None, "nothing changed yet");
    ctl.set_param(1, 0.5);
    assert_eq!(ctl.refresh_latency(), Some(500));
    assert_eq!(proc.latency(), 500);
    assert_eq!(ctl.refresh_latency(), None, "heard once");
    ctl.set_param(1, 0.032);
    assert_eq!(ctl.refresh_latency(), Some(32));

    // Gain 1: audio passes as it is; blocks larger than the plug-in's are split.
    let t = stopped();
    let mut l = vec![0.5f32; 600];
    let mut r = vec![-0.5f32; 600];
    proc.process(&t, &[], &mut l, &mut r);
    assert!(l.iter().all(|x| (*x - 0.5).abs() < 1e-6) && r.iter().all(|x| (*x + 0.5).abs() < 1e-6));

    // A parameter set on the control side is heard from the next block.
    ctl.set_param(params[0].id, 0.5);
    let mut l = vec![0.5f32; 128];
    let mut r = vec![0.5f32; 128];
    proc.process(&t, &[], &mut l, &mut r);
    assert!((l[100] - 0.25).abs() < 1e-6, "{}", l[100]);
    assert!((ctl.params()[0].value - 0.5).abs() < 1e-9);

    // Notes arrive (the test plug-in adds 0.1 per note-on in a block).
    let on = NoteEvent::note(10, true, 60, 0.8);
    let mut l = vec![0.0f32; 128];
    let mut r = vec![0.0f32; 128];
    proc.process(&t, &[on, NoteEvent { pitch: 64, ..on }], &mut l, &mut r);
    assert!((l[0] - 0.2).abs() < 1e-6, "two note-ons: {}", l[0]);

    // A controller the plug-in maps (CC 7 to its Gain, IMidiMapping) moves that parameter on
    // its frame; one it doesn't map does nothing, and isn't heard as a note.
    let mut l = vec![1.0f32; 128];
    let mut r = vec![1.0f32; 128];
    let cc = |n, v| NoteEvent::control(64, EventKind::Cc, n, v);
    proc.process(&t, &[cc(1, 1.0), cc(7, 0.25)], &mut l, &mut r);
    assert!(
        (l[0] - 0.5).abs() < 0.01,
        "gain still near 0.5 at the start: {}",
        l[0]
    );
    assert!(
        (l[127] - 0.25).abs() < 1e-6,
        "CC 7 took it to 0.25: {}",
        l[127]
    );
    let mut l = vec![1.0f32; 128];
    let mut r = vec![1.0f32; 128];
    proc.process(&t, &[cc(7, 0.5)], &mut l, &mut r);
    assert!((l[100] - 0.5).abs() < 1e-6, "{}", l[100]);

    // IMidiMapping is asked on every channel: CC 11 is mapped on channel 2 only.
    let mut l = vec![1.0f32; 128];
    let mut r = vec![1.0f32; 128];
    proc.process(&t, &[cc(11, 0.75)], &mut l, &mut r);
    assert!(
        (l[127] - 0.75).abs() < 1e-6,
        "CC 11 took it to 0.75: {}",
        l[127]
    );

    // What the page sets is not told back to it as the plug-in's own edit.
    assert!(ctl.take_edits().is_empty());
    ctl.set_param(0, 0.5);
    assert!(ctl.take_edits().is_empty());
    // Its window turns the Gain (hidden parameter 4 plays a person dragging its knob): the
    // page hears the gesture, and the audio half the value.
    ctl.show_param(4, 0.3);
    let edits = ctl.take_edits();
    assert_eq!(
        edits.iter().map(|e| e.gesture).collect::<Vec<_>>(),
        [Gesture::Begin, Gesture::Move, Gesture::End]
    );
    assert_eq!((edits[1].id, edits[1].value), (0, 0.3));
    assert!(ctl.take_edits().is_empty(), "heard once");
    let mut l = vec![1.0f32; 128];
    let mut r = vec![1.0f32; 128];
    proc.process(&t, &[], &mut l, &mut r);
    assert!((l[127] - 0.3).abs() < 1e-6, "{}", l[127]);
    // Showing automation's value moves the window only: nothing goes to the audio half.
    ctl.show_param(0, 0.9);
    assert!((ctl.params()[0].value - 0.9).abs() < 1e-9);
    let mut l = vec![1.0f32; 128];
    let mut r = vec![1.0f32; 128];
    proc.process(&t, &[], &mut l, &mut r);
    assert!((l[127] - 0.3).abs() < 1e-6, "still 0.3: {}", l[127]);
    assert!(ctl.take_edits().is_empty());
    // Its audio half moves the Gain itself (hidden parameter 3, outputParameterChanges): the
    // page hears it and the controller is told.
    ctl.set_param(3, 0.6);
    let mut l = vec![1.0f32; 128];
    let mut r = vec![1.0f32; 128];
    proc.process(&t, &[], &mut l, &mut r);
    assert!((l[127] - 0.6).abs() < 1e-6, "{}", l[127]);
    let edits = ctl.take_edits();
    assert_eq!(
        edits,
        [ripple_vst3::Edit {
            id: 0,
            value: 0.6,
            gesture: Gesture::Move
        }]
    );
    assert!((ctl.params()[0].value - 0.6).abs() < 1e-9);
    ctl.set_param(0, 0.5);
    proc.process(&t, &[], &mut l, &mut r);

    // State: saved, changed, brought back.
    let saved = ctl.state();
    let (component, _) = split_state(&saved).unwrap();
    assert_eq!(component, 0.5f64.to_le_bytes());
    ctl.set_param(0, 1.0);
    proc.process(&t, &[], &mut l, &mut r);
    ctl.set_state(&saved).unwrap();
    let mut l = vec![1.0f32; 64];
    let mut r = vec![1.0f32; 64];
    proc.process(&t, &[], &mut l, &mut r);
    assert!((l[0] - 0.5).abs() < 1e-6, "gain back at 0.5: {}", l[0]);
    assert!(ctl.set_state(b"nonsense").is_err());

    // The halves can go in either order; the module closes after both.
    drop(ctl);
    drop(proc);
    drop(module);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_engine_plays_through_a_vst3_without_allocating() {
    let dir = bundle();
    let module = Module::load(&find(std::slice::from_ref(&dir))[0]).unwrap();
    let cid = module.classes()[0].cid;
    let config = Config {
        tracks: 2,
        clips_per_track: 4,
        max_block: 256,
        ..Config::default()
    };
    let (mut engine, mut c) = new(config);
    let (ctl, proc) = module.instantiate(&cid, 256).unwrap();
    let sample = Arc::new(Sample::new(vec![0.5; 48_000], vec![0.5; 48_000]));
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, sample),
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(proc)),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    ctl.set_param(0, 0.5);
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut calls = 0;
    for _ in 0..20 {
        WATCHING.with(|w| w.set(true));
        engine.process(&mut l, &mut r);
        WATCHING.with(|w| w.set(false));
        calls += CALLS.with(|c| c.replace(0));
        c.collect();
    }
    assert_eq!(calls, 0, "process touched the allocator {calls} times");
    let centre = (0.5f32).sqrt();
    assert!(
        (l[200] - 0.25 * centre).abs() < 1e-3,
        "half the clip through the centre pan: {}",
        l[200]
    );
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: None,
    })
    .unwrap();
    engine.process(&mut l, &mut r);
    assert_eq!(c.collect(), 1, "the processor came back to be freed here");
    drop(ctl);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn automation_ramps_inside_blocks_without_allocating() {
    let dir = bundle();
    let module = Module::load(&find(std::slice::from_ref(&dir))[0]).unwrap();
    let cid = module.classes()[0].cid;
    // On its own: a ramp across a 128-frame block, which it processes in two pieces of 64.
    let (ctl, mut proc) = module.instantiate(&cid, 64).unwrap();
    proc.set_param_at(0, 0, 0.0);
    proc.set_param_at(0, 127, 1.0);
    let (mut l, mut r) = (vec![1.0f32; 128], vec![1.0f32; 128]);
    proc.process(&stopped(), &[], &mut l, &mut r);
    for (i, x) in l.iter().enumerate() {
        assert!((x - i as f32 / 127.0).abs() < 1e-5, "frame {i}: {x}");
    }
    let (mut l, mut r) = (vec![1.0f32; 64], vec![1.0f32; 64]);
    proc.process(&stopped(), &[], &mut l, &mut r);
    assert!(l.iter().all(|x| (x - 1.0).abs() < 1e-6), "then it holds");
    drop((ctl, proc));

    // Through the engine: an envelope from 0 to 1 over 4800 frames moves the gain smoothly,
    // frame by frame, on time.
    let config = Config {
        tracks: 1,
        clips_per_track: 1,
        max_block: 256,
        ..Config::default()
    };
    let (mut engine, mut c) = new(config);
    let (ctl, proc) = module.instantiate(&cid, 256).unwrap();
    let sample = Arc::new(Sample::new(vec![0.5; 48_000], vec![0.5; 48_000]));
    c.send(Command::AddClip {
        track: 0,
        clip: Clip::whole(1, 0, sample),
    })
    .unwrap();
    c.send(Command::SetPlugin {
        track: 0,
        slot: Slot::Insert(0),
        plugin: Some(Box::new(proc)),
    })
    .unwrap();
    c.send(Command::SetPluginAutomation {
        track: 0,
        slot: Slot::Insert(0),
        id: 0,
        envelope: Some(Arc::new(Envelope::new(vec![(0, 0.0), (4800, 1.0)]))),
    })
    .unwrap();
    c.send(Command::Play).unwrap();
    let mut out = Vec::new();
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut calls = 0;
    for _ in 0..24 {
        WATCHING.with(|w| w.set(true));
        engine.process(&mut l, &mut r);
        WATCHING.with(|w| w.set(false));
        calls += CALLS.with(|c| c.replace(0));
        out.extend_from_slice(&l);
        c.collect();
    }
    assert_eq!(calls, 0, "process touched the allocator {calls} times");
    // On the frames the envelope says (the plug-in's reported delay is compensated on other
    // tracks; this one, the latest, plays as it comes).
    let centre = 0.5f32.sqrt();
    for f in (300..4700).step_by(37) {
        let want = 0.5 * centre * f as f32 / 4800.0;
        assert!(
            (out[f] - want).abs() < 2e-3,
            "frame {f}: {} not {want}",
            out[f]
        );
    }
    let biggest = out[300..4700]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(biggest < 1e-3, "no steps: the biggest is {biggest}");
    drop(ctl);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_export_runs_plug_ins_offline() {
    let dir = bundle();
    let module = Module::load(&find(std::slice::from_ref(&dir))[0]).unwrap();
    let cid = module.classes()[0].cid;
    // The test plug-in adds 1 when it runs offline.
    for (mode, add) in [(Mode::Realtime, 0.0), (Mode::Offline, 1.0)] {
        let (ctl, mut proc) = module.instantiate_in(&cid, 64, mode).unwrap();
        let (mut l, mut r) = (vec![0.25f32; 64], vec![0.25f32; 64]);
        proc.process(&stopped(), &[], &mut l, &mut r);
        assert!((l[10] - (0.25 + add)).abs() < 1e-6, "{mode:?}: {}", l[10]);
        drop((ctl, proc));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn split_state_reads_both_parts() {
    let mut b = b"RV3S".to_vec();
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&[7, 8]);
    b.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(split_state(&b), Some((&[7u8, 8][..], &[][..])));
    assert_eq!(split_state(&b[..7]), None);
}

/// An Instrument Rack's macro moves a VST3 parameter: the plug-in sits in a chain of the rack
/// (an insert slot in the chain's order) and the macro is mapped to its gain.
#[test]
fn a_rack_macro_moves_a_plugin_parameter() {
    use ripple_engine::chain::{
        MacroMap, Order, RackLayout, CHAIN_RACK_FLOATS, INSERT_BASE, INSTRUMENT_RACK,
    };
    use ripple_engine::racks::{chain_lane, ChainLayout};
    use ripple_engine::synth::SynthSettings;
    let dir = bundle();
    let module = Module::load(&find(std::slice::from_ref(&dir))[0]).unwrap();
    let cid = module.classes()[0].cid;
    let level = |macro0: f32| {
        let (mut engine, mut c) = new(Config {
            tracks: 2,
            clips_per_track: 4,
            max_block: 256,
            ..Config::default()
        });
        let (_ctl, proc) = module.instantiate(&cid, 256).unwrap();
        c.send(Command::SetInstrument {
            track: 0,
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        c.send(Command::SetTrackArm {
            track: 0,
            arm: true,
        })
        .unwrap();
        c.send(Command::SetPlugin {
            track: 0,
            slot: Slot::Insert(0),
            plugin: Some(Box::new(proc)),
        })
        .unwrap();
        let mut floats = [0.0; CHAIN_RACK_FLOATS];
        floats[0] = macro0;
        let rack = c.device(INSTRUMENT_RACK, true, &floats);
        c.send(Command::SetDevice {
            track: 0,
            slot: 0,
            device: rack,
        })
        .unwrap();
        c.send(Command::SetDeviceOrder {
            track: 0,
            order: Order::new(&[0]),
        })
        .unwrap();
        let mut l = ChainLayout {
            count: 1,
            ..Default::default()
        };
        l.chains[0].order = Order::new(&[INSERT_BASE]);
        c.send(Command::SetChainLayout {
            track: 0,
            slot: 0,
            layout: Box::new(l),
        })
        .unwrap();
        let mut maps = RackLayout::default();
        maps.maps[0] = MacroMap {
            macro_index: 0,
            target: INSERT_BASE,
            param: 0,
            min: 0.0,
            max: 1.0,
            log: false,
            ..Default::default()
        };
        maps.map_count = 1;
        c.send(Command::SetRackLayout {
            track: 0,
            slot: 0,
            layout: Box::new(maps),
        })
        .unwrap();
        c.send(Command::SetInstrument {
            track: chain_lane(0, 0),
            synth: Some(SynthSettings::default()),
        })
        .unwrap();
        c.send(Command::NoteOn {
            track: 0,
            pitch: 60,
            velocity: 1.0,
        })
        .unwrap();
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        let mut sum = 0.0f32;
        for i in 0..40 {
            engine.process(&mut l, &mut r);
            if i >= 20 {
                sum += l.iter().map(|x| x * x).sum::<f32>();
            }
            c.collect();
        }
        sum.sqrt()
    };
    let (quiet, loud) = (level(0.25), level(1.0));
    assert!(loud > 0.01, "the rack plays through the plug-in: {loud}");
    assert!(
        (loud / quiet - 4.0).abs() < 0.4,
        "the macro sets the plug-in's gain: {quiet} {loud}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
