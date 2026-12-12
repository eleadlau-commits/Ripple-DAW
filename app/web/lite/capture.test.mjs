import test from 'node:test';
import assert from 'node:assert/strict';
import { detectTempo, barsOf, passesOf, takeNotes, quantizeBeats, capturedSpan, onsetsOf } from './capture.js';
import { createMidiInput } from './midi-input.js';

// A phrase played freely: n notes every `div` beats at `bpm`, a few ms off.
const phrase = (bpm, n, div, seed = 1) => Array.from({ length: n }, (_, i) => i * (60 / bpm) * div + (((i * 7919 + seed) % 11) - 5) * 0.0015);

test('the tempo of a phrase played while stopped', () => {
  for (const [bpm, n, div] of [[100, 16, 0.5], [128, 32, 0.5], [90, 8, 1], [140, 16, 0.25], [110, 12, 0.5]]) {
    const got = detectTempo(phrase(bpm, n, div));
    assert.ok(Math.abs(got.bpm - bpm) < 1, `${bpm}: ${got.bpm}`);
  }
  assert.equal(detectTempo(phrase(100, 16, 0.5)).bars, 2);
  // A tune of mixed lengths, and a chord per beat (each chord one onset).
  const b = 60 / 95;
  assert.ok(Math.abs(detectTempo([0, 1, 1.5, 2, 3, 3.5, 4, 5, 6, 6.5, 7].map((x) => x * b)).bpm - 95) < 1);
  const chords = phrase(120, 8, 1).flatMap((t) => [t, t + 0.01, t + 0.02]);
  assert.equal(onsetsOf(chords).length, 8);
  assert.ok(Math.abs(detectTempo(chords).bpm - 120) < 1);
  assert.equal(detectTempo([0, 0.5]), null);
});

test('bars are a power of two', () => {
  assert.equal(barsOf(2, 120), 1);
  assert.equal(barsOf(2.6, 120), 2);
  assert.equal(barsOf(7, 120), 4);
});

test('loop passes: each wrap begins a pass, a held note ends at the loop end', () => {
  const ev = [
    { p: 60, v: 100, t: 1 }, { p: 60, v: 0, t: 1.5 },
    { p: 62, v: 100, t: 3.8 }, // held over the wrap
    { p: 64, v: 100, t: 2.1 }, { p: 62, v: 0, t: 2.2 }, { p: 64, v: 0, t: 2.5 },
  ];
  const passes = passesOf(ev, 4, 2.6);
  assert.equal(passes.length, 2);
  assert.deepEqual(passes[0].map((n) => [n.p, n.t, +n.d.toFixed(3)]), [[60, 1, 0.5], [62, 3.8, 0.2]]);
  assert.deepEqual(passes[1].map((n) => [n.p, n.t, +n.d.toFixed(3)]), [[64, 2.1, 0.4]]);
  assert.equal(passesOf([{ p: 60, v: 100, t: 1 }], 4, 2).length, 1);
  // With steady times the wraps are counted, even when the playhead seems to move on.
  const steady = [{ p: 60, v: 100, t: 0.5, w: 10 }, { p: 60, v: 0, t: 0.7, w: 10.2 }, { p: 67, v: 100, t: 1, w: 12.5 }, { p: 67, v: 0, t: 1.2, w: 12.7 }];
  const p2 = passesOf(steady, 2, 1.3, 2);
  assert.deepEqual(p2.map((x) => x.map((n) => n.p)), [[60], [67]]);
  assert.equal(passesOf(steady.map((e, i) => (i > 1 ? { ...e, w: e.w + 4 } : e)), 2, 1.3, 2).length, 4, 'two silent passes between');
});

test('record quantisation lands on the song grid; a captured clip covers whole bars', () => {
  assert.deepEqual(quantizeBeats([{ t: 0.1 }, { t: 0.9 }], 0.5, 0.25).map((n) => n.t), [0.25, 0.75]);
  assert.deepEqual(quantizeBeats([{ t: 0.1 }], 0), [{ t: 0.1 }]);
  const bar = (b) => [Math.floor(b / 4) * 4, 4];
  assert.deepEqual(capturedSpan([{ t: 5, d: 1 }, { t: 9, d: 0.5 }], bar), { from: 4, to: 12 });
  assert.deepEqual(capturedSpan([{ t: 4, d: 1 }], bar), { from: 4, to: 8 });
});

// M22 referee bug 2: two fingers on one pitch (MPE ids 5 and 6) in an Arrangement take.
const twoFingers = () => ({
  events: [
    { p: 67, v: 100, t: 0, id: 5 },
    { p: 67, v: 90, t: 0.2, id: 6 },
    { p: 67, v: 0, t: 0.5, id: 6 },
    { p: 67, v: 0, t: 1.0, id: 5 },
  ],
  exprs: [
    { key: 'bend', p: 67, value: 0, t: 0, id: 5 },
    { key: 'bend', p: 67, value: 2, t: 0.1, id: 5 },
    { key: 'bend', p: 67, value: -2, t: 0.3, id: 6 },
  ],
});
const shape = (notes) => notes.map((n) => [n.p, n.t, +n.d.toFixed(6), n.x?.bend?.map((b) => b[1]) ?? null, 'id' in n]);

test('passesOf keeps same-pitch notes with different MPE ids apart, ids on the notes', () => {
  const { events } = twoFingers();
  const [pass] = passesOf(events, 2, 2);
  assert.deepEqual(pass.map((n) => [n.t, n.d, n.id]), [[0, 1, 5], [0.2, 0.3, 6]]);
  // Without ids, a pitch is one note at a time, as before.
  assert.deepEqual(passesOf(events.map(({ id: _id, ...e }) => e), 2, 2)[0].map((n) => [n.t, +n.d.toFixed(6)]), [[0, 0.2], [0.2, 0.3]]);
});

test('an Arrangement take (recordMidi) keeps two fingers on one pitch: both lengths, their own bends', () => {
  const { events, exprs } = twoFingers();
  const { passes, notes } = takeNotes(events, exprs, { loopEnd: 2, to: 2 });
  assert.equal(passes.length, 1);
  assert.deepEqual(shape(notes), [[67, 0, 1, [0, 2], false], [67, 0.2, 0.3, [-2], false]]);
  // Punched: the first finger is cut at punch-out, its bend stays its own.
  const punched = takeNotes(events, exprs, { loopEnd: 2, to: 2, punch: [0, 0.4] }).notes;
  assert.deepEqual(shape(punched), [[67, 0, 0.4, [0, 2], false], [67, 0.2, 0.2, [-2], false]]);
});

test('played through the MIDI input (Web MIDI and the desktop app) into a take', () => {
  // Web MIDI: an MPE controller, channels 5 and 6 (ids 6 and 7), bending each its own way.
  let t = 0;
  const engine = { noteOn() {}, noteOff() {}, control() {}, midiMpe() {} };
  const m = createMidiInput({ engine, targets: () => [0], now: () => t, clock: () => t });
  m.setMpe(true);
  m.startRecording();
  const at = (s, data) => { t = s; m.message(data, 'Seaboard'); };
  at(0, [0x95, 67, 100]);
  at(0.1, [0xe5, 0, 80]); // up
  at(0.2, [0x96, 67, 90]);
  at(0.3, [0xe6, 0, 48]); // down
  at(0.5, [0x86, 67, 0]);
  at(1.0, [0x85, 67, 0]);
  m.stopRecording(0, 2);
  const web = takeNotes(m.recordedEvents(), m.recordedExpression(), { loopEnd: 2, to: 2 }).notes;
  assert.deepEqual(web.map((n) => [n.t, +n.d.toFixed(6)]), [[0, 1], [0.2, 0.3]]);
  assert.ok(web[0].x.bend.every(([, v]) => v >= 0) && web[0].x.bend.some(([, v]) => v > 0), 'the first bends up only');
  assert.ok(web[1].x.bend.every(([, v]) => v < 0), 'the second bends down only');

  // The desktop app: its notes and expression arrive with their channels; MPE on gives them ids.
  const native = { status: { midi: { devices: 1, mpe: true } }, nativeMidi: () => true, midiTargets() {} };
  const d = createMidiInput({ engine: native, targets: () => [0], now: () => 0 });
  d.startRecording();
  d.nativeNote(67, 100, 0, 4);
  d.nativeControl({ kind: 3, channel: 4, number: 67, value: 2, t: 0.1 });
  d.nativeNote(67, 90, 0.2, 5);
  d.nativeControl({ kind: 3, channel: 5, number: 67, value: -2, t: 0.3 });
  d.nativeNote(67, 0, 0.5, 5);
  d.nativeNote(67, 0, 1.0, 4);
  d.stopRecording(0, 2);
  assert.deepEqual(shape(takeNotes(d.recordedEvents(), d.recordedExpression(), { loopEnd: 2, to: 2 }).notes), [[67, 0, 1, [2], false], [67, 0.2, 0.3, [-2], false]]);
  // MPE off: a pitch is one note at a time (its channel isn't an id).
  native.status.midi.mpe = false;
  d.startRecording();
  d.nativeNote(67, 100, 0, 4);
  d.nativeNote(67, 0, 1.0, 4);
  d.stopRecording(0, 2);
  assert.equal(d.recordedEvents().some((e) => 'id' in e), false);
});
