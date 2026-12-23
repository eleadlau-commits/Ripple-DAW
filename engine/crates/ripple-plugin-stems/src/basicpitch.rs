//! Convert Harmony to MIDI: Spotify's Basic Pitch (R. M. Bittner, J. J. Bosch, D. Rubinstein,
//! G. Meseguer-Brocal and S. Ewert, "A Lightweight Instrument-Agnostic Model for Polyphonic
//! Note Transcription and Multipitch Estimation", ICASSP 2022), everything around its network,
//! as the page's `app/web/lite/basicpitch.js` (itself ported from basic-pitch 0.4.0, Apache
//! License 2.0, Copyright 2022 Spotify AB: inference.py and note_creation.py), step for step.
//! The network is the page's own `models/basic-pitch.onnx` (the package's nmp.onnx), run in
//! ONNX Runtime ([`BasicPitch`]); [`PitchNetwork`] is handed in, so the tests use a stand-in.
//!
//! Changes from the original (the page's): the melodia trick's repeated "largest remaining
//! activation" is found from one sorted list, and pitch bends are not made.

use crate::demucs::Error;

pub const RATE: u32 = 22050;
pub const HOP: usize = 256;
pub const FPS: usize = 86; // floor(RATE / HOP)
pub const WINDOW: usize = RATE as usize * 2 - HOP; // 43844
pub const WINDOW_FRAMES: usize = FPS * 2; // 172
pub const OVERLAP_FRAMES: usize = 30;
pub const OVERLAP: usize = OVERLAP_FRAMES * HOP; // 7680
pub const WINDOW_HOP: usize = WINDOW - OVERLAP;
pub const PITCHES: usize = 88;
pub const MIDI_OFFSET: usize = 21;
const MAX_FREQ_IDX: usize = 87;

/// The network: `n` windows of `WINDOW` samples in, their note and onset activations out
/// (`[n][WINDOW_FRAMES][PITCHES]` each).
pub trait PitchNetwork {
    fn run(&mut self, input: &[f32], n: usize) -> Result<(Vec<f32>, Vec<f32>), Error>;
}

/// get_audio_input: the windows the model reads, from mono audio at 22.05 kHz.
pub fn windows(audio: &[f32]) -> Vec<Vec<f32>> {
    let mut padded = vec![0f32; audio.len() + OVERLAP / 2];
    padded[OVERLAP / 2..].copy_from_slice(audio);
    let mut out = Vec::new();
    let mut i = 0;
    while i < padded.len() {
        let mut w = vec![0f32; WINDOW];
        let end = (i + WINDOW).min(padded.len());
        w[..end - i].copy_from_slice(&padded[i..end]);
        out.push(w);
        i += WINDOW_HOP;
    }
    out
}

/// unwrap_output: the windows' outputs as one `[frames][bins]` matrix for audio `length`
/// samples long, half the overlap dropped at each window's ends. (data, frames)
pub fn unwrap(outputs: &[&[f32]], length: usize, bins: usize) -> (Vec<f32>, usize) {
    let n = (length as f64 * (FPS as f64 / RATE as f64)).floor() as usize;
    let mut out = vec![0f32; n * bins];
    let mut f = 0;
    for o in outputs {
        let mut t = OVERLAP_FRAMES / 2;
        while t < WINDOW_FRAMES - OVERLAP_FRAMES / 2 && f < n {
            out[f * bins..(f + 1) * bins].copy_from_slice(&o[t * bins..(t + 1) * bins]);
            t += 1;
            f += 1;
        }
    }
    (out, n.min(f))
}

/// model_frames_to_time: each frame's time, seconds.
pub fn frame_times(n: usize) -> Vec<f64> {
    let offset =
        (HOP as f64 / RATE as f64) * (WINDOW_FRAMES as f64 - WINDOW as f64 / HOP as f64) + 0.0018;
    (0..n)
        .map(|i| (i * HOP) as f64 / RATE as f64 - offset * (i / WINDOW_FRAMES) as f64)
        .collect()
}

fn infer_onsets(onsets: &[f32], frames: &[f32], t_n: usize) -> Vec<f32> {
    let f_n = PITCHES;
    let n_diff = 2;
    let mut diff = vec![0f32; t_n * f_n];
    let mut max_diff = 0f32;
    let mut max_on = 0f32;
    for t in 0..t_n {
        for f in 0..f_n {
            let mut m = f32::INFINITY;
            for n in 1..=n_diff {
                let prev = if t >= n {
                    frames[(t - n) * f_n + f]
                } else {
                    0.0
                };
                m = m.min(frames[t * f_n + f] - prev);
            }
            let v = if t < n_diff || m < 0.0 { 0.0 } else { m };
            diff[t * f_n + f] = v;
            if v > max_diff {
                max_diff = v;
            }
        }
    }
    for &v in onsets {
        if v > max_on {
            max_on = v;
        }
    }
    (0..t_n * f_n)
        .map(|i| {
            if max_diff > 0.0 {
                onsets[i].max(max_on * diff[i] / max_diff)
            } else {
                // numpy's max with a NaN is NaN, and a NaN is never an onset.
                f32::NAN
            }
        })
        .collect()
}

/// output_to_notes_polyphonic (onset 0.5, frame 0.3, energy tolerance 11, onsets inferred,
/// melodia on): (start frame, end frame, MIDI pitch, amplitude).
pub fn notes_from_activations(
    frames: &[f32],
    onsets0: &[f32],
    t_n: usize,
    min_note_len: usize,
) -> Vec<(usize, usize, usize, f32)> {
    let (onset_threshold, frame_threshold, energy_tol) = (0.5f32, 0.3f32, 11usize);
    let f_n = PITCHES;
    let onsets = infer_onsets(onsets0, frames, t_n);
    let mut found = Vec::new();
    for t in 1..t_n.saturating_sub(1) {
        for f in 0..f_n {
            let v = onsets[t * f_n + f];
            if v > onsets[(t - 1) * f_n + f]
                && v > onsets[(t + 1) * f_n + f]
                && v >= onset_threshold
            {
                found.push((t, f));
            }
        }
    }
    found.reverse();
    let mut energy = frames.to_vec();
    let mean = |a: usize, b: usize, f: usize| -> f32 {
        if b > a {
            (a..b).map(|t| frames[t * f_n + f]).sum::<f32>() / (b - a) as f32
        } else {
            f32::NAN
        }
    };
    let clear = |energy: &mut Vec<f32>, t: usize, f: usize| {
        energy[t * f_n + f] = 0.0;
        if f < MAX_FREQ_IDX {
            energy[t * f_n + f + 1] = 0.0;
        }
        if f > 0 {
            energy[t * f_n + f - 1] = 0.0;
        }
    };
    let mut notes = Vec::new();
    for (start, f) in found {
        if start + 1 >= t_n {
            continue;
        }
        let (mut i, mut k) = (start + 1, 0);
        while i + 1 < t_n && k < energy_tol {
            if energy[i * f_n + f] < frame_threshold {
                k += 1;
            } else {
                k = 0;
            }
            i += 1;
        }
        i -= k;
        if i - start <= min_note_len {
            continue;
        }
        for t in start..i {
            clear(&mut energy, t, f);
        }
        notes.push((start, i, f + MIDI_OFFSET, mean(start, i, f)));
    }
    // The melodia trick: the cells above the threshold, largest first.
    let mut cells: Vec<usize> = (0..t_n * f_n)
        .filter(|&i| energy[i] > frame_threshold)
        .collect();
    cells.sort_by(|&a, &b| energy[b].total_cmp(&energy[a]).then(a.cmp(&b)));
    for cell in cells {
        if energy[cell].partial_cmp(&frame_threshold) != Some(std::cmp::Ordering::Greater) {
            continue;
        }
        let (mid, f) = (cell / f_n, cell % f_n);
        energy[cell] = 0.0;
        let (mut i, mut k) = (mid + 1, 0);
        while i + 1 < t_n && k < energy_tol {
            if energy[i * f_n + f] < frame_threshold {
                k += 1;
            } else {
                k = 0;
            }
            clear(&mut energy, i, f);
            i += 1;
        }
        let end = i as i64 - 1 - k as i64;
        let (mut i, mut k) = (mid as i64 - 1, 0);
        while i > 0 && k < energy_tol {
            if energy[i as usize * f_n + f] < frame_threshold {
                k += 1;
            } else {
                k = 0;
            }
            clear(&mut energy, i as usize, f);
            i -= 1;
        }
        let begin = i + 1 + k as i64;
        if end - begin <= min_note_len as i64 {
            continue;
        }
        let (b, e) = (begin as usize, end as usize);
        notes.push((b, e, f + MIDI_OFFSET, mean(b, e, f)));
    }
    notes
}

/// predict's minimum note length in frames (127.7 ms: 11 frames).
pub fn min_note_frames() -> usize {
    (0.1277 * (RATE as f64 / HOP as f64)).round() as usize
}

/// A note heard (seconds of the audio).
pub use crate::tomidi::Note;

/// The whole transcription of mono audio at 22.05 kHz, four windows a run. `progress` gets
/// 0..1; `cancelled` stops between runs.
pub fn transcribe(
    audio: &[f32],
    net: &mut dyn PitchNetwork,
    progress: &mut dyn FnMut(f32),
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Note>, Error> {
    let ws = windows(audio);
    let per = WINDOW_FRAMES * PITCHES;
    let (mut notes_out, mut onsets_out): (Vec<Vec<f32>>, Vec<Vec<f32>>) = (Vec::new(), Vec::new());
    let batch = 4;
    let mut i = 0;
    while i < ws.len() {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let part = &ws[i..(i + batch).min(ws.len())];
        let mut input = Vec::with_capacity(part.len() * WINDOW);
        for w in part {
            input.extend_from_slice(w);
        }
        let (note, onset) = net.run(&input, part.len())?;
        if note.len() < part.len() * per || onset.len() < part.len() * per {
            return Err(Error::Failed(
                "the pitch network gave too little back".into(),
            ));
        }
        for j in 0..part.len() {
            notes_out.push(note[j * per..(j + 1) * per].to_vec());
            onsets_out.push(onset[j * per..(j + 1) * per].to_vec());
        }
        i += part.len();
        progress((i as f32 / ws.len() as f32).min(0.95));
    }
    let nr: Vec<&[f32]> = notes_out.iter().map(Vec::as_slice).collect();
    let or: Vec<&[f32]> = onsets_out.iter().map(Vec::as_slice).collect();
    let (fr, t_n) = unwrap(&nr, audio.len(), PITCHES);
    let (on, _) = unwrap(&or, audio.len(), PITCHES);
    if t_n < 3 {
        return Ok(Vec::new());
    }
    let raw = notes_from_activations(
        &fr[..t_n * PITCHES],
        &on[..t_n * PITCHES],
        t_n,
        min_note_frames(),
    );
    let times = frame_times(t_n.max(1) + 1);
    progress(1.0);
    let mut out: Vec<Note> = raw
        .into_iter()
        .map(|(a, b, p, amp)| Note {
            t: times[a].max(0.0),
            d: (times[b.min(times.len() - 1)] - times[a]).max(0.01),
            p: p as u8,
            v: ((127.0 * amp as f64 + 0.5).floor()).clamp(1.0, 127.0) as u8,
        })
        .collect();
    out.sort_by(|x, y| x.t.total_cmp(&y.t).then(x.p.cmp(&y.p)));
    Ok(out)
}

/// The harmony of 48 kHz audio (left, right): mono, at 22.05 kHz, transcribed.
pub fn harmony_to_notes(
    left: &[f32],
    right: Option<&[f32]>,
    net: &mut dyn PitchNetwork,
    progress: &mut dyn FnMut(f32),
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Note>, Error> {
    let mono: Vec<f32> = match right {
        Some(r) => left.iter().zip(r).map(|(a, b)| (a + b) / 2.0).collect(),
        None => left.to_vec(),
    };
    let audio = crate::dsp::resample(&mono, 48000, RATE);
    transcribe(&audio, net, progress, cancelled)
}

/// The page's stand-in network (ml-jobs.js mockPitch): a C major chord heard all through, its
/// onsets in the first window.
pub struct MockPitch;

impl PitchNetwork for MockPitch {
    fn run(&mut self, _input: &[f32], n: usize) -> Result<(Vec<f32>, Vec<f32>), Error> {
        let per = WINDOW_FRAMES * PITCHES;
        let (mut note, mut onset) = (vec![0f32; n * per], vec![0f32; n * per]);
        for j in 0..n {
            for p in [60usize, 64, 67] {
                for t in 0..WINDOW_FRAMES {
                    note[j * per + t * PITCHES + p - MIDI_OFFSET] = 0.8;
                }
                if j == 0 {
                    onset[j * per + 16 * PITCHES + p - MIDI_OFFSET] = 0.9;
                }
            }
        }
        Ok((note, onset))
    }
}

/// Basic Pitch's own model, shipped with the page (230 kB).
pub const MODEL: &[u8] = include_bytes!("../../../../app/web/lite/models/basic-pitch.onnx");

/// Basic Pitch in an ONNX Runtime session.
pub struct BasicPitch {
    session: ort::session::Session,
}

impl BasicPitch {
    /// Loads the model (ONNX Runtime beside the app, as the separation's).
    pub fn load() -> Result<BasicPitch, Error> {
        let env = crate::runtime::environment()?;
        let session = ort::session::Session::builder(env)
            .and_then(|mut b| b.commit_from_memory(MODEL))
            .map_err(|e| Error::Failed(format!("Basic Pitch didn't load: {e}")))?;
        Ok(BasicPitch { session })
    }
}

impl PitchNetwork for BasicPitch {
    fn run(&mut self, input: &[f32], n: usize) -> Result<(Vec<f32>, Vec<f32>), Error> {
        use ort::value::TensorRef;
        let e = |e: ort::Error| Error::Failed(format!("Basic Pitch failed: {e}"));
        let name = self.session.inputs()[0].name().to_string();
        let a = TensorRef::from_array_view(([n, WINDOW, 1usize], input)).map_err(e)?;
        let out = self
            .session
            .run(ort::inputs![name.as_str() => a])
            .map_err(e)?;
        let get = |k: &str| -> Result<Vec<f32>, Error> {
            Ok(out[k].try_extract_tensor::<f32>().map_err(e)?.1.to_vec())
        };
        Ok((
            get("StatefulPartitionedCall:1")?,
            get("StatefulPartitionedCall:2")?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stand_in_hears_a_c_major_chord() {
        let audio = vec![0f32; 48000 * 2];
        let notes = harmony_to_notes(&audio, None, &mut MockPitch, &mut |_| {}, &|| false).unwrap();
        let mut ps: Vec<u8> = notes.iter().map(|n| n.p).collect();
        ps.sort();
        ps.dedup();
        assert_eq!(ps, [60, 64, 67], "{notes:?}");
        // As the page's transcribe with the same stand-in.
        for n in &notes {
            assert_eq!((n.t, n.v), (0.0, 102), "{notes:?}");
            assert!((n.d - 1.9736961451247166).abs() < 1e-9, "{notes:?}");
        }
    }

    #[test]
    fn windows_cover_the_audio() {
        let ws = windows(&vec![1.0; WINDOW * 2]);
        assert_eq!(ws.len(), 3);
        assert_eq!(ws[0][OVERLAP / 2], 1.0);
        assert_eq!(ws[0][0], 0.0);
        assert_eq!(min_note_frames(), 11);
        let t = frame_times(400);
        assert_eq!(t[0], 0.0);
        assert!(t[172] < 172.0 * 256.0 / 22050.0);
    }

    #[test]
    fn cancelled_stops() {
        let audio = vec![0f32; 48000];
        assert!(matches!(
            harmony_to_notes(&audio, None, &mut MockPitch, &mut |_| {}, &|| true),
            Err(Error::Cancelled)
        ));
    }
}
