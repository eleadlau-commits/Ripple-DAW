//! The separation through ONNX Runtime: the tiny stand-in model on every run, and Demucs
//! itself (174 MB, downloaded and checked once) when `RIPPLE_STEMS_FULL=1` (CI's Stems job).

mod common;
use common::*;
use ripple_plugin_stems::demucs::{separate, Quality, SOURCES};
use ripple_plugin_stems::runtime::{self, Separator};

#[test]
fn ten_seconds_through_onnx_runtime_give_four_stems_that_add_up_to_the_mix() {
    onnxruntime();
    let mut net = Separator::load(&tiny_model()).expect("the tiny model loads");
    let (l, r) = mix(10.0);
    let mut seen = Vec::new();
    let stems = separate(
        &l,
        &r,
        &mut net,
        Quality::Fast,
        &mut |p| seen.push(p),
        &|| false,
    )
    .unwrap();
    assert_eq!(seen.first(), Some(&0.0));
    assert_eq!(seen.last(), Some(&1.0));
    for (ch, x) in [(0, &l), (1, &r)] {
        let side = |s: &ripple_plugin_stems::demucs::Stereo| {
            if ch == 0 {
                s.left.clone()
            } else {
                s.right.clone()
            }
        };
        let mut sum = vec![0.0f32; x.len()];
        for (k, s) in stems.iter().enumerate() {
            let y = side(s);
            assert_eq!(y.len(), x.len());
            for (a, b) in sum.iter_mut().zip(&y) {
                *a += b;
            }
            // Each stem is the model's share of the recording, through both branches (what
            // is above 20.9 kHz never reaches the model's 44.1 kHz: it comes back as the
            // residual, shared by loudness rather than by the model's shares).
            let want: Vec<f32> = x.iter().map(|v| v * SHARE[k]).collect();
            let db = error_db(&y[4800..y.len() - 4800], &want[4800..want.len() - 4800]);
            assert!(db < -35.0, "{} is {db:.1} dB off its share", SOURCES[k]);
        }
        let db = error_db(&sum, x);
        assert!(db < -60.0, "the stems add up to within {db:.1} dB");
    }
}

#[test]
fn best_quality_runs_twice_as_many_passes_and_still_adds_up() {
    onnxruntime();
    let mut net = Separator::load(&tiny_model()).unwrap();
    let (l, r) = mix(3.0);
    let stems = separate(&l, &r, &mut net, Quality::Best, &mut |_| {}, &|| false).unwrap();
    let sum: Vec<f32> = (0..l.len())
        .map(|i| stems.iter().map(|s| s.left[i]).sum())
        .collect();
    assert!(error_db(&sum, &l) < -60.0);
}

#[test]
fn a_missing_model_is_an_error_not_a_crash() {
    onnxruntime();
    let e = Separator::load(std::path::Path::new("/nowhere/htdemucs.onnx"))
        .err()
        .expect("an error");
    assert!(e.to_string().contains("didn't load"), "{e}");
}

/// Demucs itself on a 10 s mix: the four stems add up to the input within -60 dB, and the
/// separation is a real one (the bass line goes to bass, the bursts to drums).
#[test]
fn demucs_separates_ten_seconds() {
    if std::env::var("RIPPLE_STEMS_FULL").as_deref() != Ok("1") {
        eprintln!("skipped: set RIPPLE_STEMS_FULL=1 to run Demucs itself (downloads 174 MB once)");
        return;
    }
    onnxruntime();
    let path = runtime::ensure_model(&mut |_| {}, &|| false).expect("the model");
    let mut net = Separator::load(&path).expect("Demucs loads");
    let (l, r) = mix(10.0);
    let t = std::time::Instant::now();
    let stems = separate(&l, &r, &mut net, Quality::Fast, &mut |_| {}, &|| false).unwrap();
    eprintln!(
        "Demucs: 10 s separated in {:.1} s",
        t.elapsed().as_secs_f64()
    );
    let sum: Vec<f32> = (0..l.len())
        .map(|i| stems.iter().map(|s| s.left[i]).sum())
        .collect();
    let db = error_db(&sum, &l);
    eprintln!("sum against the mix: {db:.1} dB");
    assert!(db < -60.0, "{db}");
    let energy = |x: &[f32]| x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
    let e: Vec<f64> = stems.iter().map(|s| energy(&s.left)).collect();
    eprintln!("energies drums, bass, other, vocals: {e:?}");
    // The bass line (55 Hz at 0.3) is most of bass; the noise bursts most of drums.
    let low = |x: &[f32]| {
        // 55 Hz's share: correlate with the bass line.
        let tau = std::f32::consts::TAU;
        let (mut s, mut c) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let a = tau * 55.0 * i as f32 / 48_000.0;
            s += (v * a.sin()) as f64;
            c += (v * a.cos()) as f64;
        }
        (s * s + c * c).sqrt() / x.len() as f64
    };
    let lows: Vec<f64> = stems.iter().map(|s| low(&s.left)).collect();
    eprintln!("55 Hz in each: {lows:?}");
    assert!(
        lows[1] > 0.5 * lows.iter().sum::<f64>(),
        "the bass line is in bass"
    );
    assert!(e[0] > e[3], "drums over vocals");
}
