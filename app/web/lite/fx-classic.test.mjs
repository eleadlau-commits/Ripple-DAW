// M25 (W8, Live 13's small gaps): device level checks in the browser engine (build the wasm
// first: scripts/build-web.sh). The classic dynamics and EQ as voiced in M25 (Console EQ's
// class A drive, the Opto Compressor's tube stage) keep the level they had, and every Drum
// Synth sound type and model, Live 13's nine among them, sounds through a track.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render } from './render.js';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';
import * as D from '../../../core/drumsynth.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));

// Renders one track: `kind` as its instrument with `inst` settings, through `fx` (a device
// kind and settings, or null), a few notes; its RMS and peak from `from` (frames; the first
// 100 ms left out by default).
function play({ kind = 'synth', inst = null, fx = null, from = 4800, notes = [48, 55, 60, 64].map((p) => [0, 60000, p, 100 / 127]) }) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Level' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
  L.setInstrument(w, room.id, 0, kind);
  if (inst) L.setTrack(w, room.id, 0, { [kind]: inst });
  if (fx) L.insertDevice(w, room.id, 0, fx[0], { settings: fx[1] });
  const t = L.tracksOf(w, room.id)[0];
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }],
    clips: [], midi: [{ track: 0, start: 0, len: 72000, notes }],
    master: 1, start: 0, end: 72000, samples: [], instruments: [], pads: [], samplers: [],
  };
  for (const x of L.instrumentTargets(t)) if (!x.off) job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
  const o = render(wasm, job);
  let s = 0, n = 0, peak = 0, finite = true;
  for (const a of [o.left, o.right]) {
    for (let i = from; i < a.length; i++) { s += a[i] * a[i]; n++; peak = Math.max(peak, Math.abs(a[i])); finite &&= Number.isFinite(a[i]); }
  }
  return { rms: Math.sqrt(s / n), peak, finite };
}
const db = (a, b) => 20 * Math.log10(a / b);

test('Console EQ\'s class A drive and the Opto\'s tube stage keep the level', () => {
  const dry = play({});
  // At rest both are all but transparent.
  for (const fx of [['consoleEq', {}], ['optoComp', {}]]) {
    const wet = play({ fx });
    assert.ok(Math.abs(db(wet.rms, dry.rms)) < 0.3, `${fx[0]} at rest: ${db(wet.rms, dry.rms).toFixed(2)} dB`);
  }
  // Driven, the console rounds the peaks but keeps the loudness near.
  for (const drive of [0.35, 0.75, 1]) {
    const wet = play({ fx: ['consoleEq', { drive }] });
    assert.ok(wet.finite && Math.abs(db(wet.rms, dry.rms)) < 3, `drive ${drive}: ${db(wet.rms, dry.rms).toFixed(2)} dB`);
    assert.ok(wet.peak <= dry.peak * 1.05, `drive ${drive}: peak ${wet.peak} against ${dry.peak}`);
  }
  // Its presets are settings it keeps.
  for (const k of ['consoleEq', 'optoComp']) {
    for (const [name, p] of L.DEVICE_MODULES[k].presets) {
      const s = L.DEVICE_KINDS[k].settings(p);
      for (const [f, v] of Object.entries(p)) assert.deepEqual(s[f], v, `${k} ${name} ${f}`);
    }
  }
});

test('every Drum Synth sound type and model sounds through a track', () => {
  const quiet = [];
  for (const voice of D.DRUM_VOICES) {
    D.DRUM_MODELS[voice].forEach((name, model) => {
      const r = play({ kind: 'drumSynth', inst: { voice, model }, from: 0, notes: [[0, 2400, 60, 1], [24000, 2400, 60, 0.6]] });
      assert.ok(r.finite, `${voice} ${name}`);
      // Each about as loud as the others: a peak between -26 and 0 dBFS at its defaults.
      if (!(r.peak > 0.05 && r.peak < 1)) quiet.push(`${voice}/${name}: ${r.peak.toFixed(3)}`);
    });
  }
  assert.deepEqual(quiet, []);
});

test('the Drum Synth presets each sound', () => {
  const silent = [];
  for (const [name, p] of D.FACTORY_DRUM_SYNTH) {
    const r = play({ kind: 'drumSynth', inst: p, from: 0, notes: [[0, 2400, 60, 1]] });
    if (!(r.finite && r.peak > 0.02 && r.peak < 1.5)) silent.push(`${name}: ${r.peak}`);
  }
  assert.deepEqual(silent, []);
});
