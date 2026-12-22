//! The factory sounds (the page's kit.js, the same recipes): drum one-shots synthesized here (no
//! recorded samples, so nothing anyone owns) and a two-bar beat to preview. 48 kHz mono floats,
//! deterministic (a seeded noise), so a sound's media id is fixed (`m-ripple-<key>`): loading it
//! twice keeps one copy, and a song the page made keeps the page's.

use std::f64::consts::TAU;

const RATE: f64 = 48_000.0;

/// The sounds by key, with their names (kit.js SOUND_NAMES, in order).
pub const SOUNDS: [(&str, &str); 11] = [
    ("kick", "Kick"),
    ("snare", "Snare"),
    ("clap", "Clap"),
    ("hatClosed", "Hat Closed"),
    ("hatOpen", "Hat Open"),
    ("crash", "Crash"),
    ("rim", "Rim"),
    ("tomLow", "Tom Low"),
    ("tomMid", "Tom Mid"),
    ("tomHigh", "Tom High"),
    ("cowbell", "Cowbell"),
];

/// The beat's tempo.
pub const BEAT_BPM: f64 = 120.0;

/// The fixed media id of a factory sound.
pub fn media_id(key: &str) -> String {
    format!("m-ripple-{key}")
}

/// A seeded noise in [-1, 1) (xorshift32).
struct Noise(u32);

impl Noise {
    fn new(seed: u32) -> Noise {
        Noise(if seed == 0 { 1 } else { seed })
    }
    fn next(&mut self) -> f64 {
        let mut s = self.0;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.0 = s;
        s as f64 / 2_147_483_648.0 - 1.0
    }
}

fn buf(seconds: f64) -> Vec<f64> {
    vec![0.0; (seconds * RATE).round() as usize]
}

fn env(t: f64, decay: f64) -> f64 {
    (-t / decay).exp()
}

fn highpass(x: &mut [f64], hz: f64) {
    let a = 1.0 / (1.0 + TAU * hz / RATE);
    let (mut px, mut py) = (0.0, 0.0);
    for v in x.iter_mut() {
        let y = a * (py + *v - px);
        px = *v;
        py = y;
        *v = y;
    }
}

fn lowpass(x: &mut [f64], hz: f64) {
    let a = 1.0 - (-TAU * hz / RATE).exp();
    let mut y = 0.0;
    for v in x.iter_mut() {
        y += a * (*v - y);
        *v = y;
    }
}

/// Scaled to a peak of `peak`, with a short fade at the end so it never clicks off.
fn finish(mut x: Vec<f64>, peak: f64) -> Vec<f32> {
    let m = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let g = if m > 0.0 { peak / m } else { 0.0 };
    let n = x.len();
    let fade = n.min(240) as f64;
    for (i, v) in x.iter_mut().enumerate() {
        *v *= g * (((n - i) as f64) / fade).min(1.0);
    }
    x.into_iter().map(|v| v as f32).collect()
}

/// A pitched drum: a sine falling from `hi` to `lo` Hz, with a click at the start.
fn drum(seconds: f64, hi: f64, lo: f64, sweep: f64, decay: f64, click: f64, seed: u32) -> Vec<f32> {
    let mut x = buf(seconds);
    let mut n = Noise::new(seed);
    let mut ph = 0.0;
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f64 / RATE;
        let f = lo + (hi - lo) * (-t / sweep).exp();
        ph += TAU * f / RATE;
        *v = ph.sin() * env(t, decay) + click * n.next() * env(t, 0.002);
    }
    finish(x, 0.9)
}

fn metal(seconds: f64, decay: f64, hp: f64, seed: u32) -> Vec<f32> {
    let mut n = Noise::new(seed);
    let mut x = buf(seconds);
    for (i, v) in x.iter_mut().enumerate() {
        *v = n.next() * env(i as f64 / RATE, decay);
    }
    highpass(&mut x, hp);
    highpass(&mut x, hp);
    finish(x, 0.7)
}

/// A factory sound's samples (None: no such key).
pub fn sound(key: &str) -> Option<Vec<f32>> {
    Some(match key {
        "kick" => drum(0.6, 160.0, 46.0, 0.035, 0.22, 0.35, 11),
        "snare" => {
            let mut n = Noise::new(23);
            let mut x = buf(0.35);
            let mut ph = 0.0;
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f64 / RATE;
                ph += TAU * (180.0 + 60.0 * (-t / 0.01).exp()) / RATE;
                *v = 0.55 * ph.sin() * env(t, 0.05) + 0.8 * n.next() * env(t, 0.09);
            }
            highpass(&mut x, 120.0);
            finish(x, 0.9)
        }
        "clap" => {
            let mut n = Noise::new(37);
            let mut x = buf(0.4);
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f64 / RATE;
                // Three quick hands, then the room.
                let burst: f64 = [0.0, 0.011, 0.022]
                    .iter()
                    .map(|s| if t >= *s { env(t - s, 0.004) } else { 0.0 })
                    .sum();
                let room = if t >= 0.025 {
                    0.6 * env((t - 0.025).max(0.0), 0.08)
                } else {
                    0.0
                };
                *v = n.next() * (burst + room);
            }
            highpass(&mut x, 800.0);
            lowpass(&mut x, 6000.0);
            finish(x, 0.9)
        }
        "hatClosed" => metal(0.12, 0.022, 6000.0, 41),
        "hatOpen" => metal(0.6, 0.18, 6000.0, 43),
        "crash" => metal(2.0, 0.55, 3500.0, 47),
        "rim" => {
            let mut x = buf(0.08);
            let mut n = Noise::new(53);
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f64 / RATE;
                *v = (TAU * 1700.0 * t).sin() * env(t, 0.008) + 0.4 * n.next() * env(t, 0.003);
            }
            highpass(&mut x, 400.0);
            finish(x, 0.9)
        }
        "tomLow" => drum(0.6, 130.0, 82.0, 0.06, 0.2, 0.15, 61),
        "tomMid" => drum(0.5, 190.0, 120.0, 0.05, 0.17, 0.15, 67),
        "tomHigh" => drum(0.45, 260.0, 170.0, 0.04, 0.14, 0.15, 71),
        "cowbell" => {
            let mut x = buf(0.4);
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f64 / RATE;
                let sq = |f: f64| {
                    if (TAU * f * t).sin() >= 0.0 {
                        1.0
                    } else {
                        -1.0
                    }
                };
                *v = (sq(540.0) + sq(800.0)) * env(t, 0.09);
            }
            highpass(&mut x, 400.0);
            lowpass(&mut x, 3000.0);
            finish(x, 0.6)
        }
        "beat" => beat(),
        _ => return None,
    })
}

/// A two-bar beat at 120 bpm (16ths), mixed from the kit: 4 s.
pub fn beat() -> Vec<f32> {
    let step = 60.0 / BEAT_BPM / 4.0 * RATE;
    let mut out = vec![0.0f64; (32.0 * step).round() as usize];
    let pattern: [(&str, &[u32], f64); 4] = [
        ("kick", &[0, 6, 8, 16, 22, 24, 27], 0.9),
        ("snare", &[4, 12, 20, 28], 0.7),
        (
            "hatClosed",
            &[0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28],
            0.35,
        ),
        ("hatOpen", &[30], 0.35),
    ];
    for (k, steps, level) in pattern {
        let s = sound(k).unwrap_or_default();
        for at in steps {
            let o = (*at as f64 * step).round() as usize;
            for (i, v) in s.iter().enumerate() {
                if o + i >= out.len() {
                    break;
                }
                out[o + i] += *v as f64 * level;
            }
        }
    }
    finish(out, 0.9)
}

/// A factory sound as the project's WAV (48 kHz 32-bit float, mono).
pub fn wav(key: &str) -> Option<Vec<u8>> {
    let s = sound(key)?;
    Some(crate::clips::peaks::wav_f32(RATE as u32, &[&s]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_made_the_same_each_time_and_peaks_where_kit_js_puts_it() {
        for (k, _) in SOUNDS {
            let a = sound(k).unwrap();
            assert_eq!(a, sound(k).unwrap(), "{k}");
            let peak = a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let want = if ["hatClosed", "hatOpen", "crash"].contains(&k) {
                0.7
            } else if k == "cowbell" {
                0.6
            } else {
                0.9
            };
            assert!((peak - want).abs() < 0.02, "{k}: {peak}");
            assert!(a.last().unwrap().abs() < 0.01, "{k} fades out");
        }
        assert_eq!(sound("kick").unwrap().len(), 28_800);
        assert_eq!(beat().len(), 192_000, "two bars at 120: 4 s");
        assert!(sound("nope").is_none());
    }

    #[test]
    fn a_sound_is_a_wav_the_engine_reads() {
        let w = wav("snare").unwrap();
        let a = ripple_bridge::media::decode(&w, "audio/wav").unwrap();
        assert_eq!(a.frames(), (0.35 * RATE).round() as usize);
        assert_eq!(media_id("kick"), "m-ripple-kick");
    }
}
