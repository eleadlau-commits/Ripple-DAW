//! Ripple's own VST3 host (`ripple-vst3`) loads the built Ripple Spectral library, sees its
//! parameters and state, and hears it render bit-equal to the engine's own devices.

use ripple_engine::chain::{kind_named, Ctx, MakeCtx, FLOATS};
use ripple_engine::effects::Clock;
use ripple_engine::Transport;
use ripple_vst3::{find, Module};
use std::path::PathBuf;
use std::process::Command as Run;

/// Builds the plug-in and lays it out as a .vst3 bundle; returns the folder holding it.
fn bundle() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let ok = Run::new(cargo)
        .current_dir(&root)
        .args(["build", "-q", "-p", "ripple-plugin-spectral"])
        .status()
        .expect("cargo runs")
        .success();
    assert!(ok, "the plug-in builds");
    let (lib, arch, ext) = if cfg!(windows) {
        ("ripple_plugin_spectral.dll", "x86_64-win", "vst3")
    } else if cfg!(target_os = "macos") {
        ("libripple_plugin_spectral.dylib", "MacOS", "")
    } else {
        ("libripple_plugin_spectral.so", "x86_64-linux", "so")
    };
    let target = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("target"));
    let built = target.join("debug").join(lib);
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ripple-spectral-{}-{n}", std::process::id()));
    let contents = dir.join("Ripple Spectral.vst3/Contents").join(arch);
    std::fs::create_dir_all(&contents).unwrap();
    let mut dest = contents.join("Ripple Spectral");
    if !ext.is_empty() {
        dest.set_extension(ext);
    }
    std::fs::copy(&built, &dest).unwrap();
    dir
}

/// A state for the host's `set_state`: the component's bytes (the settings JSON), no
/// controller's.
fn host_state(json: &str) -> Vec<u8> {
    let mut out = b"RV3S".to_vec();
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(json.as_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// A second of a chord of partials and a click, stereo.
fn input(frames: usize) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0f32; frames];
    let mut r = vec![0.0f32; frames];
    for i in 0..frames {
        let t = i as f32 / 48_000.0;
        let s = 0.2 * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
            + 0.1 * (2.0 * std::f32::consts::PI * 331.0 * t).sin()
            + if i % 9_000 == 0 { 0.5 } else { 0.0 };
        l[i] = s;
        r[i] = 0.7 * s + 0.05 * (2.0 * std::f32::consts::PI * 97.0 * t).sin();
    }
    (l, r)
}

/// What the engine's own device of `kind` makes of the input, with these numbers, in blocks
/// of `block`.
fn engine(kind: &str, floats: &[f32], block: usize, l: &mut [f32], r: &mut [f32]) -> usize {
    let k = kind_named(kind).unwrap();
    let mut u = (k.make)(&MakeCtx {
        max_block: block,
        lookahead: false,
        sample_rate: ripple_engine::SAMPLE_RATE as f32,
    });
    let mut f = [0.0; FLOATS];
    f[..floats.len()].copy_from_slice(floats);
    u.set(&f);
    let ctx = Ctx {
        clock: Clock::STOPPED,
        keys: Default::default(),
        lookahead: false,
        cpu: None,
        io: ripple_engine::external::Io::NONE,
        sample_rate: ripple_engine::SAMPLE_RATE as f32,
    };
    for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        u.process(a, b, &ctx);
    }
    u.latency()
}

/// Whether the engine's device of `kind` makes `want` of `input`, bit for bit, at one of the
/// four hop phases its frames can start at (each device made starts its hop a step on from the
/// last, so tracks' transforms land in different blocks: `spectral.rs` `STAGGER`).
fn same_at_some_phase(
    kind: &str,
    floats: &[f32],
    block: usize,
    input: (&[f32], &[f32]),
    want: &(Vec<f32>, Vec<f32>),
) -> bool {
    (0..4).any(|_| {
        let (mut l, mut r) = (input.0.to_vec(), input.1.to_vec());
        engine(kind, floats, block, &mut l, &mut r);
        let n = want.0.len();
        l[..n]
            .iter()
            .zip(&want.0)
            .chain(r[..n].iter().zip(&want.1))
            .all(|(a, b)| a.to_bits() == b.to_bits())
    })
}

fn floats_of(fields: &[ripple_plugin::spec::Field], on: bool) -> Vec<f32> {
    fields
        .iter()
        .map(|f| {
            if f.key == "on" {
                on as u32 as f32
            } else {
                f.default as f32
            }
        })
        .collect()
}

#[test]
fn ripples_host_loads_the_plugin_and_hears_the_engines_devices() {
    let dir = bundle();
    let found = find(std::slice::from_ref(&dir));
    assert_eq!(found.len(), 1, "{found:?}");
    let module = Module::load(&found[0]).expect("loads");
    let classes = module.classes();
    assert_eq!(classes.len(), 1);
    assert_eq!(classes[0].name, "Ripple Spectral");
    assert!(!classes[0].is_instrument());

    const BLOCK: usize = 256;
    let (ctl, mut proc) = module.instantiate(&classes[0].cid, BLOCK).expect("makes");
    assert!(!ctl.has_editor());
    let params = ctl.params();
    let fields = ripple_plugin_spectral::RESONATOR.len() + ripple_plugin_spectral::TIME.len();
    assert_eq!(params.len(), fields);
    assert_eq!(params[0].name, "Resonator On");
    assert_eq!(params[2].name, "Resonator Decay");
    assert_eq!(params[2].units, "ms");
    assert_eq!(params[3].steps, 63, "harmonics in whole steps");
    assert_eq!(params[11].name, "Time On");
    assert_eq!(params[11].id, 256, "ids by device and field");
    assert_eq!(ctl.param_text(2, params[2].default), "800.0 ms");

    // Its latency is one spectral frame per device, on or off.
    let res_full = engine(
        "spectralResonator",
        &floats_of(ripple_plugin_spectral::RESONATOR, true),
        BLOCK,
        &mut [],
        &mut [],
    );
    let time_full = engine(
        "spectralTime",
        &floats_of(ripple_plugin_spectral::TIME, true),
        BLOCK,
        &mut [],
        &mut [],
    );
    assert!(res_full > 0 && time_full > 0);
    assert_eq!(
        ripple_engine::Plugin::latency(&proc) as usize,
        res_full + time_full
    );

    let frames = 48_000;
    let (inl, inr) = input(frames);
    let t = Transport::steady(false, 0, 120.0, 4, 0);
    let render = |proc: &mut ripple_vst3::Processor| {
        let (mut l, mut r) = (inl.clone(), inr.clone());
        for (a, b) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
            ripple_engine::Plugin::process(proc, &t, &[], a, b);
        }
        (l, r)
    };

    // The Resonator alone (Time off: its frame of latency is a plain delay).
    ctl.set_state(&host_state(
        r#"{"format":"ripple-plugin","devices":[{"kind":"spectralTime","on":false}]}"#,
    ))
    .expect("takes its state");
    let (pl, pr) = render(&mut proc);
    let late = time_full;
    let want: (Vec<f32>, Vec<f32>) = (pl[late..].to_vec(), pr[late..].to_vec());
    let res = floats_of(ripple_plugin_spectral::RESONATOR, true);
    assert!(same_at_some_phase(
        "spectralResonator",
        &res,
        BLOCK,
        (&inl, &inr),
        &want
    ));
    assert!(
        pl[late..].iter().any(|x| x.abs() > 0.01),
        "the resonator sounds"
    );
    assert!(pl[..late].iter().all(|x| *x == 0.0));

    // Spectral Time alone, in a fresh instance (Resonator off: its frame comes first).
    let (ctl, mut proc) = module.instantiate(&classes[0].cid, BLOCK).expect("makes");
    let json = r#"{"format":"ripple-plugin","devices":[{"kind":"spectralResonator","on":false},{"kind":"spectralTime","on":true,"time":120,"feedback":0.6,"tilt":0.3,"shift":40}]}"#;
    ctl.set_state(&host_state(json)).unwrap();
    let (pl, pr) = render(&mut proc);
    let mut time = floats_of(ripple_plugin_spectral::TIME, true);
    time[8] = 120.0;
    time[9] = 0.6;
    time[10] = 0.3;
    time[13] = 40.0;
    let mut el = vec![0.0; res_full];
    el.extend_from_slice(&inl);
    let mut er = vec![0.0; res_full];
    er.extend_from_slice(&inr);
    el.truncate(frames);
    er.truncate(frames);
    assert!(same_at_some_phase(
        "spectralTime",
        &time,
        BLOCK,
        (&el, &er),
        &(pl.clone(), pr.clone())
    ));
    assert!(pl.iter().any(|x| x.abs() > 0.01), "the delay sounds");

    // Its state is the settings JSON, and comes back as it went.
    let state = ctl.state();
    let (component, _) = ripple_vst3::split_state(&state).unwrap();
    let text = std::str::from_utf8(component).unwrap();
    assert!(
        text.contains(r#"{"kind":"spectralTime","on":true,"freeze":false"#),
        "{text}"
    );
    assert!(text.contains(r#""time":120,"feedback":0.6"#), "{text}");
    let (ctl2, _proc2) = module.instantiate(&classes[0].cid, BLOCK).unwrap();
    ctl2.set_state(&state).unwrap();
    assert_eq!(ctl2.state(), state);
    assert_eq!(ctl2.params(), ctl.params());
    // Garbage is refused and changes nothing.
    assert!(ctl2.set_state(&host_state("not json")).is_err());
    assert_eq!(ctl2.state(), state);

    // A parameter set from the host is heard: the Resonator's dry/wet to dry is the input,
    // a frame late.
    let (ctl, mut proc) = module.instantiate(&classes[0].cid, BLOCK).expect("makes");
    let id_time_on = 256;
    ctl.set_param(id_time_on, 0.0);
    ctl.set_param(10, 0.0);
    let (pl, _) = render(&mut proc);
    let late = res_full + time_full;
    // The dry input comes through (after the frames the transforms were filling).
    for i in BLOCK * 2..frames - late {
        assert!(
            (pl[i + late] - inl[i]).abs() < 1e-4,
            "{i}: {} {}",
            pl[i + late],
            inl[i]
        );
    }
    let _ = ctl;
}

#[test]
fn the_same_library_is_a_clap_plugin() {
    use clap_sys::entry::clap_plugin_entry;
    use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
    let dir = bundle();
    let found = find(std::slice::from_ref(&dir));
    let binary = ripple_vst3::binary_of(&found[0]);
    unsafe {
        let lib = libloading::Library::new(&binary).expect("loads");
        let entry = *lib
            .get::<*const clap_plugin_entry>(b"clap_entry")
            .expect("clap_entry");
        let entry = &*entry;
        assert_eq!(entry.clap_version.major, 1);
        let path = std::ffi::CString::new(binary.to_string_lossy().as_bytes()).unwrap();
        assert!((entry.init.unwrap())(path.as_ptr()));
        let f = (entry.get_factory.unwrap())(CLAP_PLUGIN_FACTORY_ID.as_ptr())
            as *const clap_plugin_factory;
        assert!(!f.is_null());
        assert_eq!(((*f).get_plugin_count.unwrap())(f), 1);
        let d = ((*f).get_plugin_descriptor.unwrap())(f, 0);
        assert_eq!(std::ffi::CStr::from_ptr((*d).id), c"com.ripple.spectral");
        assert!((entry.get_factory.unwrap())(c"clap.nothing".as_ptr()).is_null());
        (entry.deinit.unwrap())();
    }
}
