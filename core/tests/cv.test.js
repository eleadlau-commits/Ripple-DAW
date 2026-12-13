// The CV set and MIDI Monitor's pages (core/devices/cv-*.js, midi-monitor.js): their numbers
// are as many as the engine reads (src/kinds/cv_*.rs, midi_monitor.rs), in its order, and the
// pictures' and readings' arithmetic is the engine's.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../lite.js';
import { cvCombine, quantizeVolts } from '../devices/cv-utility.js';
import { cvLfoVolts, cvLfoOf } from '../devices/cv-lfo.js';
import { cvShaperVolts, cvShaperOf } from '../devices/cv-shaper.js';
import { cvFollowerVolts, cvFollowerOf } from '../devices/cv-follower.js';
import { cvInValue, cvInOf } from '../devices/cv-in.js';
import { pulseFrames, cvClockOutOf } from '../devices/cv-clock.js';
import { cvInstrumentOf, cvInstrumentFloats, cvNoteVolts, calibrated, calibrationSummary } from '../devices/cv-instrument.js';
import { cvTriggersOf, cvTriggersFloats, triggersFor } from '../devices/cv-triggers.js';
import { monitorSince } from '../devices/midi-monitor.js';
import { boardSlot, monitorEntries, monitorLine, calibrationOf, MONITOR_WORDS, BOARD_WORDS } from '../devices/cv-card.js';
import { noteName } from '../notes.js';

// The engine's FLOATS for each (cv_*.rs, midi_monitor.rs).
const ENGINE_FLOATS = { cvUtility: 15, cvLfo: 15, cvShaper: 46, cvEnvFollower: 10, cvIn: 8, cvClockIn: 6, cvClockOut: 8, midiMonitor: 2 };

test('each kind sends as many numbers as the engine reads, its board slot last', () => {
  for (const [key, n] of Object.entries(ENGINE_FLOATS)) {
    const k = L.DEVICE_KINDS[key];
    assert.ok(k, key);
    const d = { id: `${key}-t1`, kind: key, ...k.settings({}) };
    const v = L.deviceFloats(d);
    assert.equal(v.length, n, key);
    assert.ok(v.every(Number.isFinite), key);
    assert.equal(v.at(-1), boardSlot(d.id), `${key}: its board slot`);
    assert.ok(v.at(-1) >= 1);
  }
  assert.equal(cvInstrumentFloats(cvInstrumentOf({})).length, 34);
  assert.equal(cvTriggersFloats(cvTriggersOf({})).length, 21);
  assert.equal(L.DEVICE_KINDS.cvInstrument.code, 127);
  assert.equal(L.DEVICE_KINDS.cvTriggers.code, 128);
  assert.equal(L.INSTRUMENTS.cvInstrument.code, 19);
  assert.equal(L.INSTRUMENTS.cvTriggers.code, 20);
  assert.equal(L.DEVICE_KINDS.midiMonitor.role, 'midi');
});

test('the shaper sends its points between the Shaper numbers and its own', () => {
  const s = cvShaperOf({ trigger: 'oneShot', level: 8, out: 3, points: [{ x: 0, y: 1 }, { x: 1, y: 0 }] });
  const v = L.deviceFloats({ id: 'cvShaper-x', kind: 'cvShaper', ...s });
  assert.deepEqual(v.slice(6, 12), [2, 0, 0, 1, 1, 0]);
  // trigger, level, offset, bipolar, out after the 16 points.
  assert.deepEqual(v.slice(40, 45), [2, 8, 0, 0, 3]);
});

test('voltages as the engine makes them', () => {
  assert.equal(cvCombine('mix', 0.25, 0, 4), 1);
  assert.equal(cvCombine('multiply', 0, 3, 10), 3);
  assert.equal(cvCombine('difference', 0, 3, 1), 2);
  assert.ok(Math.abs(quantizeVolts(0.49) - 0.5) < 1e-9);
  const lfo = cvLfoOf({ wave: 'square', level: 5, cvOffset: 1 });
  assert.equal(cvLfoVolts(lfo, 0.25), 6);
  assert.equal(cvLfoVolts(lfo, 0.75), -4);
  assert.equal(cvLfoVolts({ ...lfo, bipolar: false }, 0.75), 1);
  const sh = cvShaperOf({ trigger: 'oneShot', points: [{ x: 0, y: 1 }, { x: 1, y: 0 }] });
  assert.equal(cvShaperVolts(sh, 0.5), 2.5);
  assert.equal(cvFollowerVolts(cvFollowerOf({}), 0.5), 2.5);
  assert.equal(cvInValue(cvInOf({ range: 5 }), 2.5), 0.5);
  assert.equal(cvInValue(cvInOf({ range: 5, bipolar: true }), -5), 0);
  // 24 PPQN at 120 bpm: a pulse every 1000 frames.
  assert.equal(pulseFrames(120, 24), 1000);
  assert.equal(cvClockOutOf({ ppqn: 7 }).ppqn, 24, 'only the offered rates');
});

test('CV Instrument: by hand a volt an octave; calibrated, on the measured curve', () => {
  const s = cvInstrumentOf({});
  assert.equal(cvNoteVolts(s, 36), 0);
  assert.equal(cvNoteVolts(s, 48), 1);
  // An oscillator that tracks 0.98 V an octave, 50 Hz at 0 V, straight.
  const c = { a: 0.98, b: Math.log2(50), cents: new Array(11).fill(0) };
  const k = { ...s, ...calibrated(c) };
  const hz = (v) => 2 ** (c.a * v + c.b);
  for (const note of [24, 48, 60, 84]) {
    const want = 440 * 2 ** ((note - 69) / 12);
    assert.ok(Math.abs(1200 * Math.log2(hz(cvNoteVolts(k, note)) / want)) < 0.01, `${note}`);
  }
  const sum = calibrationSummary(k);
  assert.ok(Math.abs(sum.voltsPerOctave - 1 / 0.98) < 1e-9);
  // The board's calibration words (cv_instrument.rs report).
  const words = new Float32Array(BOARD_WORDS);
  words.set([1.5, 2, 1, 0.98, 5.6]);
  words[27] = 3;
  const got = calibrationOf(words);
  assert.equal(got.state, 2);
  assert.equal(got.run, 3);
  assert.ok(Math.abs(got.a - 0.98) < 1e-6);
});

test('CV Triggers: each note fires its trigger', () => {
  const s = cvTriggersOf({ note2: 38 });
  assert.deepEqual(triggersFor(s, 38), [2]);
  assert.deepEqual(triggersFor(s, 36), [0]);
  assert.equal(noteName(36), 'C1');
  assert.equal(noteName(60), 'C3');
});

test('MIDI Monitor lists the newest first, with times, and Clear starts afresh', () => {
  const words = new Float32Array(BOARD_WORDS);
  const put = (k, e) => words.set(e, 1 + MONITOR_WORDS * k);
  put(0, [1, 60, 100 / 127, 0, 0, 1000]);
  put(1, [2, 1, 0.5, 0, 4.5, 3250]);
  put(2, [0, 60, 0, 0, 5, 3500]);
  words[0] = 3;
  const list = monitorEntries(words);
  assert.deepEqual(list.map((e) => e.kind), [0, 2, 1]);
  assert.deepEqual(monitorLine(list[2]), ['0:01.000  1.1.1', 'Note On', 'C3', '100']);
  assert.deepEqual(monitorLine(list[1]), ['0:03.250  2.1.3', 'CC', 'CC 1', '64']);
  assert.equal(monitorSince(words, 2).length, 1);
  assert.equal(monitorSince(words, 3).length, 0);
});

test('board slots: one per device, kept', () => {
  const a = boardSlot('cvLfo-a'), b = boardSlot('cvLfo-b');
  assert.notEqual(a, b);
  assert.equal(boardSlot('cvLfo-a'), a);
  assert.equal(boardSlot(''), 0);
});
