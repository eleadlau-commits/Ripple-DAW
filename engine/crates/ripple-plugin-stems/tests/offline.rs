//! The desktop app's background separations (jobs) and the offline render-stems pass
//! (`ripple-stems`), with ONNX Runtime and the tiny stand-in model.

mod common;
use common::*;
use ripple_plugin_stems::demucs::{Quality, Stereo};
use ripple_plugin_stems::jobs::{Jobs, Source};
use ripple_plugin_stems::wav;
use std::time::{Duration, Instant};

fn unpack(b: &[u8]) -> Vec<Stereo> {
    let n = u32::from_le_bytes(b[0..4].try_into().unwrap()) as usize;
    let count = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
    assert_eq!(b.len(), 8 + count * 8 * n);
    let f = |k: usize| -> Vec<f32> {
        b[8 + 4 * k * n..8 + 4 * (k + 1) * n]
            .chunks(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect()
    };
    (0..count)
        .map(|s| Stereo {
            left: f(2 * s),
            right: f(2 * s + 1),
        })
        .collect()
}

#[test]
fn a_job_reports_progress_and_hands_back_four_stems_once() {
    onnxruntime();
    let jobs = Jobs::new(Source::Model(tiny_model()));
    let (l, r) = mix(3.0);
    let id = jobs.start(l.clone(), r.clone(), Quality::Fast);
    let t = Instant::now();
    let mut phases = Vec::new();
    loop {
        let s = jobs.status(id).expect("the job");
        let phase = s["phase"].as_str().unwrap().to_string();
        if phases.last() != Some(&phase) {
            phases.push(phase.clone());
        }
        if phase == "done" {
            assert_eq!(s["share"], 1.0);
            break;
        }
        assert_ne!(phase, "error", "{s}");
        assert!(t.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        phases
            .iter()
            .all(|p| ["load", "run", "done"].contains(&p.as_str())),
        "{phases:?}"
    );
    let stems = unpack(&jobs.take(id).expect("the stems"));
    assert_eq!(stems.len(), 4);
    let sum: Vec<f32> = (0..l.len())
        .map(|i| stems.iter().map(|s| s.left[i]).sum())
        .collect();
    assert!(error_db(&sum, &l) < -60.0);
    assert!(
        jobs.take(id).is_none() && jobs.status(id).is_none(),
        "taken once"
    );
    assert!(jobs.status(999).is_none());
}

#[test]
fn a_part_job_hands_back_only_the_part_and_it_adds_up_to_the_mix_there() {
    // Live 12.4: only a clip's audible part, or a time selection, is separated. The page sends
    // the part with a second of context each side and asks for the part alone.
    onnxruntime();
    let jobs = Jobs::new(Source::Model(tiny_model()));
    let (l, r) = mix(4.0);
    let keep = 48_000..120_000;
    let id = jobs.start_part(l.clone(), r.clone(), Quality::Fast, Some(keep.clone()));
    let t = Instant::now();
    loop {
        let s = jobs.status(id).expect("the job");
        if s["phase"] == "done" {
            break;
        }
        assert_ne!(s["phase"], "error", "{s}");
        assert!(t.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(5));
    }
    let stems = unpack(&jobs.take(id).expect("the stems"));
    assert_eq!(stems.len(), 4);
    assert!(stems
        .iter()
        .all(|s| s.left.len() == keep.len() && s.right.len() == keep.len()));
    for (ch, x) in [(0, &l), (1, &r)] {
        let part = &x[keep.clone()];
        let sum: Vec<f32> = (0..keep.len())
            .map(|i| {
                stems
                    .iter()
                    .map(|s| if ch == 0 { s.left[i] } else { s.right[i] })
                    .sum()
            })
            .collect();
        assert!(error_db(&sum, part) < -60.0, "the part adds up");
        // Each stem is its share of the part, the same as the whole recording's separation
        // gives there (the context hides the cut).
        for (k, s) in stems.iter().enumerate() {
            let y = if ch == 0 { &s.left } else { &s.right };
            let want: Vec<f32> = part.iter().map(|v| v * SHARE[k]).collect();
            let db = error_db(y, &want);
            assert!(
                db < -35.0,
                "stem {k} is {db:.1} dB off its share of the part"
            );
        }
    }
}

#[test]
fn a_cancelled_job_is_forgotten() {
    onnxruntime();
    let jobs = Jobs::new(Source::Model(tiny_model()));
    let (l, r) = mix(20.0);
    let id = jobs.start(l, r, Quality::Best);
    jobs.cancel(id);
    assert!(jobs.status(id).is_none());
    assert!(jobs.take(id).is_none());
}

#[test]
fn ripple_stems_renders_four_wav_files_from_one() {
    onnxruntime();
    let dir = std::env::temp_dir().join(format!("ripple-stems-offline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (l, r) = mix(2.0);
    let input = dir.join("Song.wav");
    std::fs::write(
        &input,
        wav::write(&Stereo {
            left: l.clone(),
            right: r,
        }),
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ripple-stems"))
        .arg(&input)
        .args(["--out"])
        .arg(dir.join("stems"))
        .arg("--model")
        .arg(tiny_model())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let listed: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(listed.len(), 4);
    let mut sum = vec![0.0f32; l.len()];
    for name in ["Drums", "Bass", "Other", "Vocals"] {
        let p = dir.join("stems").join(format!("Song ({name}).wav"));
        let s = wav::read(&std::fs::read(&p).unwrap()).unwrap();
        for (a, b) in sum.iter_mut().zip(&s.left) {
            *a += b;
        }
    }
    assert!(error_db(&sum, &l) < -60.0);
    // No such file: a message, not a crash.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ripple-stems"))
        .arg(dir.join("none.wav"))
        .arg("--model")
        .arg(tiny_model())
        .output()
        .unwrap();
    assert!(!out.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}
