// node --test app/web/lite/fx3curves.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../../../core/lite.js';
import {
  autoPanGains, sideGain, pushed, repeatSlices, repeatTriggers, stackDb, cabinetDb, corpusModes, bodyModes,
  resonatorPartials, spectralDelayAt, corpusT60, noteHz,
} from './fx3curves.js';

test('Auto Pan: the sine law and the stereo phase', () => {
  assert.equal(sideGain(1, 1), 1);
  assert.ok(Math.abs(sideGain(-1, 1)) < 1e-9);
  assert.ok(Math.abs(sideGain(0, 1) - Math.SQRT1_2) < 1e-9);
  assert.ok(Math.abs(pushed(1, 1) - 1) < 1e-9);
  const s = L.autoPanOf({ amount: 1 });
  // A quarter cycle in: the sine is up on the left, down on the right (phase 180°).
  const [l, r] = autoPanGains(s, 0.25);
  assert.ok(l > 0.99 && r < 0.01);
  const [l2, r2] = autoPanGains({ ...s, phase: 0 }, 0.25);
  assert.equal(l2, r2);
});

test('Beat Repeat: slices over the gate, quieter and lower; triggers on the interval', () => {
  const s = L.beatRepeatOf({ grid: 0.25, gate: 4, decay: 0.5, pitch: -12, pitchDecay: 1 });
  const sl = repeatSlices(s);
  assert.equal(sl.length, 4);
  assert.deepEqual(sl.map((x) => x.semis), [0, -12, -15, -18]);
  assert.deepEqual(sl.map((x) => x.gain), [1, 0.5, 0.25, 0.125]);
  assert.deepEqual(repeatTriggers(L.beatRepeatOf({ interval: 1, offset: 2 }), 4), [0.5, 1.5, 2.5, 3.5]);
});

test('Amp: the tone stack is made up at noon and answers its knobs', () => {
  assert.ok(Math.abs(stackDb('clean', 0.5, 0.5, 0.5, 500)) < 1e-9);
  assert.ok(stackDb('clean', 1, 0.5, 0.5, 60) > stackDb('clean', 0, 0.5, 0.5, 60) + 6);
  assert.ok(stackDb('rock', 0.5, 0.5, 1, 5000) > stackDb('rock', 0.5, 0.5, 0, 5000) + 6);
  assert.ok(stackDb('lead', 0.5, 1, 0.5, 1000) > stackDb('lead', 0.5, 0, 0.5, 1000) + 6);
});

test('Cabinet: every speaker rolls off its fizz, off axis is darker', () => {
  for (const speaker of L.CABINET_SPEAKERS) {
    const s = L.cabinetOf({ speaker });
    assert.ok(cabinetDb(s, 10000) < cabinetDb(s, 1000) - 18, speaker);
    assert.ok(cabinetDb(s, 25) < cabinetDb(s, 400) - 6, speaker);
  }
  const on = L.cabinetOf({});
  assert.ok(cabinetDb(L.cabinetOf({ position: 'offAxis' }), 4000) < cabinetDb(on, 4000) - 3);
});

test('Corpus: the bodies’ modes', () => {
  const str = corpusModes(L.corpusOf({ body: 'string', freq: 100, hit: 0.5, listenL: 0.5 }));
  assert.equal(str[0].freq, 100);
  assert.ok(Math.abs(str[2].freq - 300) < 1e-9);
  assert.ok(Math.abs(bodyModes('beam', 0.5).r[1] - 2.756) < 0.001);
  assert.ok(Math.abs(bodyModes('membrane', 0.5).r[1] - 1.5933) < 0.001);
  assert.equal(bodyModes('plate', 0.5).r.length, 24);
  assert.ok(corpusModes(L.corpusOf({ body: 'marimba', freq: 4000 })).length < 6, 'modes past Nyquist left out');
  assert.ok(Math.abs(corpusT60(0) - 0.02) < 1e-9 && Math.abs(corpusT60(1) - 12) < 1e-9);
});

test('Spectral devices: partials and per-frequency delays', () => {
  const p = resonatorPartials(L.spectralResonatorOf({ pitch: 57, harmonics: 4, unison: 1 }));
  assert.deepEqual(p.map((x) => Math.round(x.freq)), [220, 440, 660, 880]);
  assert.equal(resonatorPartials(L.spectralResonatorOf({ harmonics: 4, unison: 3 })).length, 12);
  assert.ok(Math.abs(noteHz(69) - 440) < 1e-9);
  const s = L.spectralTimeOf({ tilt: 1 });
  assert.ok(spectralDelayAt(s, 0.3, 15000, 0) > spectralDelayAt(s, 0.3, 500, 0));
  assert.equal(spectralDelayAt(L.spectralTimeOf({ mask: 0.5 }), 0.3, 1000, 0), 0);
});
