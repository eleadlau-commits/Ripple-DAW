// node --test app/web/lite/basicpitch.test.mjs
// Basic Pitch's windowing and note decoding against basic-pitch 0.4.0's own
// (fixtures/ml-reference.json, made by tools/models/make_fixtures.py).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { notesFromActivations, frameTimes, windows, unwrap, transcribe, WINDOW, WINDOW_FRAMES, WINDOW_HOP, OVERLAP, PITCHES, RATE, minNoteFrames } from './basicpitch.js';

const ref = JSON.parse(readFileSync(new URL('./fixtures/ml-reference.json', import.meta.url)));

test('note decoding is output_to_notes_polyphonic (onsets, then the melodia trick)', () => {
  const { frames, onsets, T, notes, times } = ref.notes;
  const got = notesFromActivations(Float32Array.from(frames), Float32Array.from(onsets), T, { minNoteLen: 11 });
  assert.equal(got.length, notes.length);
  got.forEach((n, i) => {
    assert.deepEqual(n.slice(0, 3), notes[i].slice(0, 3), `note ${i}`);
    assert.ok(Math.abs(n[3] - notes[i][3]) < 1e-5, `amplitude ${i}`);
  });
  const t = frameTimes(T);
  times.forEach((v, i) => assert.ok(Math.abs(t[i] - v) < 1e-6, `time ${i}`));
});

test('minimum note length in frames', () => assert.equal(minNoteFrames(), 11));

test('windows overlap by 30 frames and unwrap back to one frame per hop', () => {
  const n = RATE * 5;
  const audio = Float32Array.from({ length: n }, (_, i) => i);
  const ws = windows(audio);
  assert.equal(ws[0].length, WINDOW);
  assert.equal(ws[0][OVERLAP / 2], 0);
  assert.equal(ws[0][OVERLAP / 2 + 1], 1);
  assert.equal(ws[1][0], WINDOW_HOP - OVERLAP / 2);
  assert.equal(ws.length, Math.ceil((n + OVERLAP / 2) / WINDOW_HOP));
  // Each window's frames carry their window and frame number; unwrapped they run in order.
  const outs = ws.map((_, w) => Float32Array.from({ length: WINDOW_FRAMES * 2 }, (_, i) => w * 1000 + Math.floor(i / 2)));
  const { data, frames } = unwrap(outs, n, 2);
  assert.equal(frames, Math.floor(n * (86 / RATE)));
  assert.equal(data[0], 15);
  assert.equal(data[2 * (WINDOW_FRAMES - 31)], WINDOW_FRAMES - 16);
  assert.equal(data[2 * (WINDOW_FRAMES - 30)], 1000 + 15);
});

test('transcribe: a stand-in network that hears a held C major chord', async () => {
  const run = async (input, n) => {
    const per = WINDOW_FRAMES * PITCHES;
    const note = new Float32Array(n * per), onset = new Float32Array(n * per);
    for (let j = 0; j < n; j++) for (const p of [60, 64, 67]) {
      for (let t = 0; t < WINDOW_FRAMES; t++) note[j * per + t * PITCHES + p - 21] = 0.8;
      if (j === 0 && input[j * WINDOW + 7680 / 2 + 100] !== 0) onset[j * per + 16 * PITCHES + p - 21] = 0.9;
    }
    return { note, onset };
  };
  const audio = new Float32Array(RATE * 3).fill(0.1);
  const notes = await transcribe(audio, run);
  assert.deepEqual(notes.map((x) => x.p), [60, 64, 67]);
  for (const x of notes) {
    assert.ok(x.t < 0.05, `starts at once (${x.t})`);
    assert.ok(x.d > 2.5, `holds (${x.d})`);
    assert.equal(x.v, Math.round(127 * 0.8));
  }
});
