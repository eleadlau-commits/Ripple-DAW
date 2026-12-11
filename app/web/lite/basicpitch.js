// Convert Harmony to MIDI: Spotify's Basic Pitch (R. M. Bittner, J. J. Bosch, D. Rubinstein,
// G. Meseguer-Brocal and S. Ewert, "A Lightweight Instrument-Agnostic Model for Polyphonic
// Note Transcription and Multipitch Estimation", ICASSP 2022), everything around its network:
// the windowing of the audio, the unwrapping of the windows' outputs and the decoding of the
// note and onset activations into notes, ported from basic-pitch 0.4.0 (Apache License 2.0,
// Copyright 2022 Spotify AB; https://github.com/spotify/basic-pitch: inference.py and
// note_creation.py), step for step. The network (models/basic-pitch.onnx, the package's own
// nmp.onnx) runs in ONNX Runtime; `run` is handed in, so the tests use a stand-in.
//
// Changes from the original: the melodia trick's repeated "largest remaining activation" is
// found from one sorted list instead of a full search each time (the same order, ties broken
// the same way, as values only ever drop to zero), and pitch bends are not made.

export const RATE = 22050;
export const HOP = 256; // FFT_HOP
export const FPS = Math.floor(RATE / HOP); // 86
export const WINDOW = RATE * 2 - HOP; // AUDIO_N_SAMPLES: 43844
export const WINDOW_FRAMES = FPS * 2; // ANNOT_N_FRAMES: 172
export const OVERLAP_FRAMES = 30;
export const OVERLAP = OVERLAP_FRAMES * HOP; // 7680
export const WINDOW_HOP = WINDOW - OVERLAP; // 36164
export const PITCHES = 88;
export const MIDI_OFFSET = 21;
const MAX_FREQ_IDX = 87;

// get_audio_input: the windows (WINDOW samples each) the model reads, from mono audio at 22.05
// kHz: OVERLAP/2 zeros first, then a window every WINDOW_HOP samples, the last zero-padded.
export function windows(audio) {
  const padded = new Float32Array(audio.length + OVERLAP / 2);
  padded.set(audio, OVERLAP / 2);
  const out = [];
  for (let i = 0; i < padded.length; i += WINDOW_HOP) {
    const w = new Float32Array(WINDOW);
    w.set(padded.subarray(i, i + WINDOW));
    out.push(w);
  }
  return out;
}

// unwrap_output: the windows' outputs ([WINDOW_FRAMES][bins] each) as one [frames][bins]
// matrix for audio `length` samples long, half the overlap dropped at each window's ends.
export function unwrap(outputs, length, bins) {
  const keep = WINDOW_FRAMES - OVERLAP_FRAMES;
  const n = Math.floor(length * (FPS / RATE));
  const out = new Float32Array(n * bins);
  let f = 0;
  for (const o of outputs) {
    for (let t = OVERLAP_FRAMES / 2; t < WINDOW_FRAMES - OVERLAP_FRAMES / 2 && f < n; t++, f++) out.set(o.subarray(t * bins, (t + 1) * bins), f * bins);
  }
  return { data: out, frames: Math.min(n, f), keep };
}

// model_frames_to_time: each frame's time, seconds (with the package's own window offset).
export function frameTimes(n) {
  const offset = (HOP / RATE) * (WINDOW_FRAMES - WINDOW / HOP) + 0.0018;
  return Float64Array.from({ length: n }, (_, i) => (i * HOP) / RATE - offset * Math.floor(i / WINDOW_FRAMES));
}

// get_infered_onsets: the onsets, or the frames' rises where those are larger.
function inferOnsets(onsets, frames, T, F, nDiff = 2) {
  const diff = new Float32Array(T * F);
  let maxDiff = 0, maxOn = 0;
  for (let t = 0; t < T; t++) {
    for (let f = 0; f < F; f++) {
      let m = Infinity;
      for (let n = 1; n <= nDiff; n++) {
        const prev = t - n >= 0 ? frames[(t - n) * F + f] : 0;
        m = Math.min(m, frames[t * F + f] - prev);
      }
      const v = t < nDiff || m < 0 ? 0 : m;
      diff[t * F + f] = v;
      if (v > maxDiff) maxDiff = v;
    }
  }
  for (const v of onsets) if (v > maxOn) maxOn = v;
  const out = new Float32Array(T * F);
  for (let i = 0; i < T * F; i++) out[i] = Math.max(onsets[i], maxDiff > 0 ? (maxOn * diff[i]) / maxDiff : NaN);
  // numpy's max with a NaN (0/0 when nothing rises) is NaN, and a NaN is never an onset.
  return out;
}

// output_to_notes_polyphonic: [[startFrame, endFrame, midiPitch, amplitude]], frames and onsets
// [T][88] Float32Arrays (copies are taken).
export function notesFromActivations(framesIn, onsetsIn, T, { onsetThreshold = 0.5, frameThreshold = 0.3, minNoteLen = 11, inferOnsets: infer = true, melodia = true, energyTol = 11, minPitch = null, maxPitch = null } = {}) {
  const F = PITCHES;
  const frames = Float32Array.from(framesIn), onsets0 = Float32Array.from(onsetsIn);
  // constrain_frequency (as MIDI pitches here).
  for (let t = 0; t < T; t++) for (let f = 0; f < F; f++) {
    const p = f + MIDI_OFFSET;
    if ((maxPitch != null && p >= maxPitch) || (minPitch != null && p < minPitch)) { frames[t * F + f] = 0; onsets0[t * F + f] = 0; }
  }
  const onsets = infer ? inferOnsets(onsets0, frames, T, F) : onsets0;
  // Peaks in time (scipy.signal.argrelmax along axis 0: strictly above both neighbours).
  const found = [];
  for (let t = 1; t < T - 1; t++) for (let f = 0; f < F; f++) {
    const v = onsets[t * F + f];
    if (v > onsets[(t - 1) * F + f] && v > onsets[(t + 1) * F + f] && v >= onsetThreshold) found.push([t, f]);
  }
  found.reverse(); // backwards in time, as the original
  const energy = Float32Array.from(frames);
  const notes = [];
  const mean = (a, b, f) => { let s = 0; for (let t = a; t < b; t++) s += frames[t * F + f]; return b > a ? s / (b - a) : NaN; };
  const clear = (t, f) => {
    energy[t * F + f] = 0;
    if (f < MAX_FREQ_IDX) energy[t * F + f + 1] = 0;
    if (f > 0) energy[t * F + f - 1] = 0;
  };
  for (const [start, f] of found) {
    if (start >= T - 1) continue;
    let i = start + 1, k = 0;
    while (i < T - 1 && k < energyTol) { if (energy[i * F + f] < frameThreshold) k++; else k = 0; i++; }
    i -= k;
    if (i - start <= minNoteLen) continue;
    for (let t = start; t < i; t++) clear(t, f);
    notes.push([start, i, f + MIDI_OFFSET, mean(start, i, f)]);
  }
  if (melodia) {
    // The cells above the threshold, largest first (ties: earliest in row-major order, as
    // np.argmax). A cell's value only ever drops to zero, so the largest one left is the next
    // in this list that hasn't been cleared.
    const cells = [];
    for (let i = 0; i < T * F; i++) if (energy[i] > frameThreshold) cells.push(i);
    cells.sort((a, b) => energy[b] - energy[a] || a - b);
    for (const cell of cells) {
      if (!(energy[cell] > frameThreshold)) continue;
      const mid = Math.floor(cell / F), f = cell % F;
      energy[cell] = 0;
      let i = mid + 1, k = 0;
      while (i < T - 1 && k < energyTol) {
        if (energy[i * F + f] < frameThreshold) k++; else k = 0;
        clear(i, f);
        i++;
      }
      const end = i - 1 - k;
      i = mid - 1; k = 0;
      while (i > 0 && k < energyTol) {
        if (energy[i * F + f] < frameThreshold) k++; else k = 0;
        clear(i, f);
        i--;
      }
      const begin = i + 1 + k;
      if (end - begin <= minNoteLen) continue;
      notes.push([begin, end, f + MIDI_OFFSET, mean(begin, end, f)]);
    }
  }
  return notes;
}

// predict's minimum note length in frames, from milliseconds (127.7 ms: 11 frames).
export const minNoteFrames = (ms = 127.7) => Math.round((ms / 1000) * (RATE / HOP));

// The whole transcription of mono audio at 22.05 kHz: [{ t, d (seconds), p (MIDI), v (1..127) }].
// `run(batch: Float32Array [n][WINDOW], n)` resolves with { note, onset } Float32Arrays
// [n][WINDOW_FRAMES][88]. `progress` reports 0..1; `cancelled()` stops between batches.
export async function transcribe(audio, run, { batch = 4, progress = () => {}, cancelled = () => false, ...opts } = {}) {
  const ws = windows(audio);
  const notesOut = [], onsetsOut = [];
  const per = WINDOW_FRAMES * PITCHES;
  for (let i = 0; i < ws.length; i += batch) {
    if (cancelled()) throw new Error('cancelled');
    const part = ws.slice(i, i + batch);
    const input = new Float32Array(part.length * WINDOW);
    part.forEach((w, j) => input.set(w, j * WINDOW));
    const { note, onset } = await run(input, part.length);
    for (let j = 0; j < part.length; j++) { notesOut.push(note.subarray(j * per, (j + 1) * per)); onsetsOut.push(onset.subarray(j * per, (j + 1) * per)); }
    progress(Math.min(0.95, (i + part.length) / ws.length));
  }
  const fr = unwrap(notesOut, audio.length, PITCHES), on = unwrap(onsetsOut, audio.length, PITCHES);
  const T = fr.frames;
  if (T < 3) return [];
  const raw = notesFromActivations(fr.data, on.data, T, { minNoteLen: minNoteFrames(), ...opts });
  const times = frameTimes(T);
  progress(1);
  return raw.map(([a, b, p, amp]) => ({ t: Math.max(0, times[a]), d: Math.max(0.01, times[b] - times[a]), p, v: Math.max(1, Math.min(127, Math.round(127 * amp))) }))
    .sort((x, y) => x.t - y.t || x.p - y.p);
}
