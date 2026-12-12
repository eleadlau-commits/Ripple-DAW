//! What the tests share: ONNX Runtime (Microsoft's release build, downloaded once into the
//! target folder and checked against its SHA-256, unless `ORT_DYLIB_PATH` names one), and the
//! tiny stand-in model (`tests/fixtures/tiny-demucs.onnx`, tools/models/make_tiny_demucs.py).
//! The same pins are in scripts/onnxruntime.sh, which the bundles and CI use.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const VERSION: &str = ripple_plugin_stems::runtime::ORT_VERSION;

/// (archive, SHA-256, the library inside it) for this system.
fn archive() -> (String, &'static str, String) {
    if cfg!(windows) {
        (
            format!("onnxruntime-win-x64-{VERSION}.zip"),
            "5869e26bb25314375f2d5ef1877e3ea06b1543d6c710e6e4a1ec2f7177ab4b2c",
            format!("onnxruntime-win-x64-{VERSION}/lib/onnxruntime.dll"),
        )
    } else {
        (
            format!("onnxruntime-linux-x64-{VERSION}.tgz"),
            "c849e36a1ef3e22d4ff217b9d1ce4a3cf5b9467b975610913ae959ad5b16bdc9",
            format!("onnxruntime-linux-x64-{VERSION}/lib/libonnxruntime.so"),
        )
    }
}

fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"))
}

/// ONNX Runtime's library, ready to load (and `ORT_DYLIB_PATH` set to it, before anything
/// loads it).
pub fn onnxruntime() -> PathBuf {
    static LIB: OnceLock<PathBuf> = OnceLock::new();
    LIB.get_or_init(|| {
        if let Some(p) = std::env::var_os("ORT_DYLIB_PATH").filter(|p| !p.is_empty()) {
            return PathBuf::from(p);
        }
        let (name, sha, inside) = archive();
        let dir = target_dir().join("onnxruntime");
        let lib = dir.join(&inside);
        if !lib.is_file() {
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(&name);
            if ripple_plugin_stems::runtime::sha256_file(&file)
                .ok()
                .as_deref()
                != Some(sha)
            {
                let url = format!(
                    "https://github.com/microsoft/onnxruntime/releases/download/v{VERSION}/{name}"
                );
                let ok = Command::new("curl")
                    .args(["-fsSL", "--retry", "3", "-o"])
                    .arg(&file)
                    .arg(&url)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                assert!(
                    ok,
                    "ONNX Runtime downloads from {url} (or set ORT_DYLIB_PATH)"
                );
                assert_eq!(
                    ripple_plugin_stems::runtime::sha256_file(&file).unwrap(),
                    sha,
                    "ONNX Runtime's checksum"
                );
            }
            // Windows' own tar (bsdtar) reads zip; Git's doesn't.
            let tar = match std::env::var("SYSTEMROOT") {
                Ok(r) if cfg!(windows) => format!("{r}\\System32\\tar.exe"),
                _ => "tar".into(),
            };
            let ok = Command::new(tar)
                .arg("-xf")
                .arg(&file)
                .arg("-C")
                .arg(&dir)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            assert!(ok && lib.is_file(), "ONNX Runtime unpacks");
        }
        // SAFETY: set once, before any test loads the library.
        unsafe { std::env::set_var("ORT_DYLIB_PATH", &lib) };
        lib
    })
    .clone()
}

/// The tiny stand-in model: source s is FREQ[s] times the spectrogram plus TIME[s] times the
/// mix, so stem s is SHARE[s] times the recording.
pub fn tiny_model() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny-demucs.onnx")
}
pub const SHARE: [f32; 4] = [0.2, 0.1, 0.35, 0.35];

/// Ten seconds of a mix: a bass line, a chord and noise bursts on the beat, different on each side.
pub fn mix(seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let n = (seconds * 48_000.0) as usize;
    let mut seed = 1u32;
    let mut noise = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    };
    let tau = std::f32::consts::TAU;
    // The bursts' noise through two one-pole low-passes (about 5 kHz), so little of the mix is
    // above the model's 44.1 kHz band.
    let (mut p1, mut p2) = (0.0f32, 0.0f32);
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / 48_000.0;
        let beat = t % 0.5;
        p1 += 0.5 * (noise() - p1);
        p2 += 0.5 * (p1 - p2);
        let hit = if beat < 0.08 {
            (1.0 - beat / 0.08) * 0.8 * p2
        } else {
            0.0
        };
        let bass = 0.3 * (tau * 55.0 * t).sin();
        let chord =
            0.1 * ((tau * 261.6 * t).sin() + (tau * 329.6 * t).sin() + (tau * 392.0 * t).sin());
        l.push(bass + chord + hit);
        r.push(bass + 0.8 * chord + 0.9 * hit);
    }
    (l, r)
}

/// How far `got` is from `want`, in dB of `want`'s level.
pub fn error_db(got: &[f32], want: &[f32]) -> f64 {
    let e: f64 = got
        .iter()
        .zip(want)
        .map(|(a, b)| ((a - b) as f64).powi(2))
        .sum();
    let s: f64 = want.iter().map(|b| (*b as f64).powi(2)).sum();
    10.0 * (e.max(1e-300) / s.max(1e-300)).log10()
}
