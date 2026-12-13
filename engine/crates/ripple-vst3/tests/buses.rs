//! W1: plug-ins' buses past their main ones. The test plug-in's ducker hears a sidechain key on
//! its aux input and its multi-output instrument plays on outs 3-4 and 5, in the app and in a
//! sandbox (the key and the outputs cross through the shared memory), with the same sound.

use ripple_engine::{NoteEvent, Plugin, Transport};
use ripple_vst3::{find, sandbox, Buses, Mode, Module, OutBus};
use std::path::PathBuf;
use std::process::Command as Run;

/// Builds the test plug-in and lays it out as a .vst3 bundle of its own; returns the bundle.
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
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ripple-buses-test-{}-{}",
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

fn transport() -> Transport {
    Transport::steady(true, 0, 120.0, 4, 0)
}

/// The ducker over a block of 0.5 (left) and -0.5 (right), keyed with `key` (left) or not.
fn ducked(p: &mut dyn Plugin, key: Option<f32>) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (vec![0.5; 128], vec![-0.5; 128]);
    let kl = vec![key.unwrap_or(0.0); 128];
    let kr = vec![0.9; 128];
    p.set_key(key.map(|_| (&kl[..], &kr[..])));
    p.process(&transport(), &[], &mut l, &mut r);
    (l, r)
}

/// The instrument's block: its main pair, and each extra output's left and right at frame 5.
fn played(p: &mut dyn Plugin, events: &[NoteEvent]) -> (f32, Vec<(f32, f32)>) {
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    p.process(&transport(), events, &mut l, &mut r);
    let outs = (0..p.extra_outs())
        .map(|k| {
            let (a, b) = p.extra_out(k, 128).expect("made this block");
            assert_eq!((a.len(), b.len()), (128, 128));
            (a[5], b[5])
        })
        .collect();
    (l[5], outs)
}

fn classes(module: &Module) -> (ripple_vst3::ClassInfo, ripple_vst3::ClassInfo) {
    let all = module.classes();
    let by = |n: &str| all.iter().find(|c| c.name == n).cloned().expect(n);
    (by("Ripple Test Ducker"), by("Ripple Test Multi"))
}

fn check_ducker(p: &mut dyn Plugin) {
    let (l, r) = ducked(p, None);
    assert_eq!((l[7], r[7]), (0.5, -0.5), "silent key: untouched");
    let (l, r) = ducked(p, Some(-0.5));
    assert_eq!(
        (l[7], r[7]),
        (0.25, -0.25),
        "keyed: ducked by its left channel"
    );
    let (l, _) = ducked(p, None);
    assert_eq!(l[7], 0.5, "a key that stops is silence, not the last one");
}

fn check_multi(p: &mut dyn Plugin) {
    assert_eq!(p.extra_outs(), 2);
    let (main, outs) = played(p, &[]);
    assert_eq!(main, 0.25);
    assert_eq!(
        outs,
        vec![(0.5, -0.5), (0.75, 0.75)],
        "outs 3-4, and mono 5"
    );
    let (main, _) = played(p, &[NoteEvent::note(0, true, 60, 1.0)]);
    assert!((main - 0.35).abs() < 1e-6, "it hears notes");
    assert!(p.extra_out(2, 128).is_none());
}

fn want_buses() -> (Buses, Buses) {
    (
        Buses {
            key: Some("Sidechain".into()),
            outs: vec![],
        },
        Buses {
            key: None,
            outs: vec![
                OutBus {
                    name: "Drums".into(),
                    channels: 2,
                    first: 3,
                },
                OutBus {
                    name: "Click".into(),
                    channels: 1,
                    first: 5,
                },
            ],
        },
    )
}

#[test]
fn the_buses_play_in_the_app() {
    let module = Module::load(&bundle()).expect("loads");
    let (ducker, multi) = classes(&module);
    assert!(!ducker.is_instrument() && multi.is_instrument());
    let (want_d, want_m) = want_buses();
    let (ctl, mut p) = module.instantiate(&ducker.cid, 256).expect("makes");
    assert_eq!(ctl.buses(), want_d);
    check_ducker(&mut p);
    let (ctl, mut p) = module.instantiate(&multi.cid, 256).expect("makes");
    assert_eq!(ctl.buses(), want_m);
    assert_eq!(
        ctl.buses()
            .outs
            .iter()
            .map(OutBus::label)
            .collect::<Vec<_>>(),
        ["3-4", "5"]
    );
    check_multi(&mut p);
    // The gain has neither.
    let gain = module.classes().remove(0);
    let (ctl, p) = module.instantiate(&gain.cid, 256).expect("makes");
    assert_eq!(ctl.buses(), Buses::default());
    assert_eq!(p.extra_outs(), 0);
}

#[test]
fn the_buses_cross_into_a_sandbox() {
    sandbox::set_host_exe(env!("CARGO_BIN_EXE_ripple-plughost").into(), vec![]);
    let path = bundle();
    let module = Module::load(&path).expect("loads");
    let (ducker, multi) = classes(&module);
    let (want_d, want_m) = want_buses();
    // Offline: the waits are as long as the child takes (a busy test machine).
    let (ctl, mut p) = sandbox::spawn(&path, ducker, 256, Mode::Offline).expect("starts");
    assert_eq!(ctl.buses(), want_d);
    check_ducker(&mut p);
    let (ctl, mut p) = sandbox::spawn(&path, multi, 256, Mode::Offline).expect("starts");
    assert_eq!(ctl.buses(), want_m);
    check_multi(&mut p);
    assert!(!ctl.crashed());
}
