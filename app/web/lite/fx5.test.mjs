// Effects round five (M21): Filter Delay, Looper, Channel EQ, EQ Three, Dynamic Tube, Auto
// Shift and the MIDI Shaper (core/devices/), the Vocoder's new settings, and the Texture warp
// mode (core/lite.js warpOf, song.js warpSound, the wasm render).

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';
import { eqThreeOf, eqThreeDb, EQ3_KILL } from '../../../core/devices/eq-three.js';
import { channelEqOf, channelEqDb, channelMidQ } from '../../../core/devices/channel-eq.js';
import { dynamicTubeOf, tubeCurve } from '../../../core/devices/dynamic-tube.js';
import { filterDelayOf, bandGain, lineSeconds } from '../../../core/devices/filter-delay.js';
import { looperOf, looperNext } from '../../../core/devices/looper.js';
import { autoShiftOf, nearestInScale, AUTO_SHIFT_SCALES } from '../../../core/devices/auto-shift.js';
import { midiShaperOf, midiShaperValue } from '../../../core/devices/midi-shaper.js';
import { warpOf, warpSound, transposeOf } from './song.js';
import { renderWith } from './warp.js';
import { WASM_ENV } from './wasmenv.js';

const KINDS = { filterDelay: 30, looper: 31, channelEq: 87, eqThree: 88, dynamicTube: 89, autoShift: 90, midiShaper: 38 };
// The engine's float counts (src/kinds/*.rs FLOATS).
const FLOATS = { filterDelay: 29, looper: 12, channelEq: 7, eqThree: 10, dynamicTube: 10, autoShift: 15, midiShaper: 42, vocoder: 19 };

test('round five devices are registered with their codes, and their numbers match the engine\'s', () => {
  for (const [k, code] of Object.entries(KINDS)) {
    assert.equal(L.DEVICE_KINDS[k].code, code, k);
    assert.ok(L.DEVICE_MODULES[k].card, k);
    assert.ok(L.DEVICE_MODULES[k].presets.length >= 5, k);
  }
  for (const [k, n] of Object.entries(FLOATS)) {
    const d = { ...L.DEVICE_KINDS[k].settings({}), kind: k, id: `${k}-1` };
    assert.equal(L.deviceFloats(d).length, n, k);
    assert.ok(L.deviceFloats(d).every(Number.isFinite), k);
  }
  assert.equal(L.DEVICE_KINDS.midiShaper.role, 'midi');
  assert.ok(L.MIDI_KINDS.includes('midiShaper'));
  assert.ok(L.isModulator('midiShaper'));
  assert.ok(!L.isModulator('looper'));
});

test('settings are held to their ranges', () => {
  assert.deepEqual(eqThreeOf({ low: -999, high: 99, freqLow: 1, slope: 48 }), { on: true, low: EQ3_KILL, mid: 0, high: 6, freqLow: 50, freqHigh: 2500, lowOn: true, midOn: true, highOn: true, slope: '48' });
  assert.equal(channelEqOf({ mid: 40 }).mid, 12);
  assert.equal(dynamicTubeOf({ tube: 'x' }).tube, 'a');
  const fd = filterDelayOf({ time1: 99, feedback2: 3, on2: 1 });
  assert.equal(fd.time1, 16);
  assert.equal(fd.feedback2, 0.95);
  assert.equal(fd.on2, true);
  assert.equal(fd.on3, true);
  const lp = looperOf({ state: 'zzz', bars: 3, clear: -2 });
  assert.equal(lp.state, 'stop');
  assert.equal(lp.bars, 0);
  assert.equal(lp.clear, 0);
  const as = autoShiftOf({ root: 13, scale: 'nope', low: 400, high: 300 });
  assert.equal(as.root, 11);
  assert.equal(as.scale, 'chromatic');
  assert.equal(as.high, 600);
  const ms = midiShaperOf({ trigger: 'x', cc: 400, maps: [{ device: 'eq-1', field: 'mid' }, { bad: 1 }] });
  assert.equal(ms.trigger, 'retrigger');
  assert.equal(ms.cc, 127);
  assert.equal(ms.maps.length, 1);
  assert.equal(AUTO_SHIFT_SCALES.length, 12);
});

test('the pictures follow the engine\'s arithmetic', () => {
  // EQ Three: flat at rest, a kill deep in its band.
  const flat = eqThreeOf({});
  for (const f of [40, 250, 1000, 2500, 12000]) assert.ok(Math.abs(eqThreeDb(flat, f)) < 0.01, f);
  assert.ok(eqThreeDb(eqThreeOf({ low: EQ3_KILL, slope: '48' }), 40) < -40);
  assert.ok(Math.abs(eqThreeDb(eqThreeOf({ high: 6 }), 15000) - 6) < 0.2);
  // Channel EQ (channel_eq.rs: flat at rest; mid exactly its gain at its centre).
  assert.ok(Math.abs(channelEqDb(channelEqOf({}), 1000)) < 1e-9);
  assert.ok(Math.abs(channelEqDb(channelEqOf({ mid: -10, midFreq: 2000 }), 2000) + 10) < 0.01);
  assert.ok(channelEqDb(channelEqOf({ highPass: true }), 30) < -12);
  assert.ok(channelEqDb(channelEqOf({ high: -15 }), 15000) < -12);
  assert.ok(channelMidQ(12) > channelMidQ(1));
  // Dynamic Tube: silence stays silent; tube A straight below its threshold.
  for (const t of ['a', 'b', 'c']) assert.ok(Math.abs(tubeCurve(t, 0, 0.7)) < 1e-12);
  assert.ok(Math.abs(tubeCurve('a', 0.3, 0) - 0.3) < 1e-12);
  // Filter Delay: unity at the centre; a sixteenth at 120 bpm is 125 ms.
  assert.ok(Math.abs(bandGain(1000, 2, 1000) - 1) < 1e-12);
  assert.ok(bandGain(1000, 0.5, 4000) < 0.2);
  assert.ok(Math.abs(lineSeconds(filterDelayOf({}), 1, 120) - 0.375) < 1e-12);
  // Looper's one button: record, overdub, play, overdub.
  assert.deepEqual(['stop', 'record', 'overdub', 'play'].map(looperNext), ['record', 'overdub', 'play', 'overdub']);
  // Auto Shift: as auto_shift.rs nearest_in_scale.
  assert.equal(nearestInScale(61.3, 0, 'major'), 62);
  assert.equal(nearestInScale(61.0, 0, 'major'), 60);
  assert.equal(nearestInScale(70.2, 9, 'minorPentatonic'), 69);
  // MIDI Shaper: a ramp's middle is 0.5; amount 0 holds 0.5.
  const ramp = midiShaperOf({ points: [{ x: 0, y: 0 }, { x: 1, y: 1 }] });
  assert.ok(Math.abs(midiShaperValue(ramp, 0.75) - 0.75) < 1e-9);
  assert.equal(midiShaperValue({ ...ramp, amount: 0 }, 0.9), 0.5);
});

test('a MIDI Shaper on an instrument track maps like a modulator', () => {
  const w = M.emptyWorld();
  M.makeRoom(w, { title: 'Song', id: 'r1' });
  L.setInstrument(w, 'r1', 1, 'synth');
  let t = L.insertDevice(w, 'r1', 1, 'channelEq').track;
  const eq = t.devices.find((d) => d.kind === 'channelEq');
  t = L.insertDevice(w, 'r1', 1, 'midiShaper', { settings: { maps: [{ device: eq.id, field: 'mid', min: -12, max: 12 }] } }).track;
  const sh = t.devices.find((d) => d.kind === 'midiShaper');
  assert.equal(sh.maps.length, 1);
  const slots = new L.DeviceSlots();
  slots.keep(L.flatDevices(t.devices).map((d) => d.id));
  const m = L.devicesMessage(t.devices, slots);
  const rack = m.racks.find((r) => r.slot === slots.slot(sh.id));
  assert.ok(rack, 'the MIDI Shaper runs as a rack of maps');
  assert.equal(rack.maps.length, 1);
  // [macro, target slot, its number (Channel EQ's mid: 3), min, max, log]
  assert.deepEqual(rack.maps[0], [0, slots.slot(eq.id), 3, -12, 12, 0, 0, 0]);
  // It won't go on an audio track.
  assert.equal(L.insertDevice(w, 'r1', 2, 'midiShaper'), null);
});

test('the Vocoder keeps its new settings; old songs get the defaults', () => {
  const v = L.DEVICE_KINDS.vocoder.settings({ carrier: 'tracking', sensitivity: 2, trackLow: 100, trackHigh: 120, enhance: 1 });
  assert.equal(v.carrier, 'tracking');
  assert.equal(v.sensitivity, 1);
  assert.equal(v.trackHigh, 150);
  assert.equal(v.enhance, true);
  const old = L.DEVICE_KINDS.vocoder.settings({ carrier: 'saw' });
  assert.deepEqual([old.sensitivity, old.trackLow, old.trackHigh, old.enhance], [0.5, 70, 800, false]);
  const f = L.deviceFloats({ ...v, kind: 'vocoder', id: 'vocoder-1' });
  assert.equal(f[1], 4, 'the carrier index the engine reads as Tracking');
  assert.deepEqual(f.slice(14, 18), [1, 100, 150, 1]);
});

test('Texture: a warp mode of its own, with grain size and flux, sent as the engine\'s sound', () => {
  assert.equal(L.WARP_MODES.at(-1), 'texture');
  const item = { warp: { on: true, bpm: 100, mode: 'texture', grain: 140, flux: 30, transpose: 3 } };
  const w = L.warpOf(item);
  assert.deepEqual([w.mode, w.grain, w.flux], ['texture', 100, 30]);
  assert.equal(transposeOf(w), 3);
  assert.deepEqual(warpSound(w), { envelope: 1, transpose: 3, formants: 0.3 });
  assert.deepEqual(warpSound({ mode: 'texture' }), { envelope: 0.4, transpose: 0, formants: 0 });
  assert.deepEqual(warpSound({ mode: 'beats', envelope: 50, formants: 20 }), { envelope: 0.5, transpose: 0, formants: 0.2 });
  // The engine's message for a warped Texture clip: mode 7 and its sound.
  const c = { warp: w, map: [[0, 0], [1, 1.2]], beat0: 0, raw: 4 };
  const msg = warpOf(c, { start: 0, len: 48000 }, { bpm: 120, beats: 4 });
  assert.equal(msg.mode, 7);
  assert.equal(msg.envelope, 1);
  assert.equal(msg.formants, 0.3);
});

test('Texture renders through the wasm engine: grains that keep the pitch', () => {
  const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
  const w = new WebAssembly.Instance(new WebAssembly.Module(wasm), WASM_ENV).exports;
  const n = 48000;
  const x = Float32Array.from({ length: n }, (_, i) => Math.sin((2 * Math.PI * 330 * i) / 48000));
  const out = renderWith(w, x, x, { points: [[0, 0], [2 * n, n]], mode: 'texture', from: 0, to: 2 * n, envelope: 0.4, formants: 0.2 });
  assert.equal(out.left.length, 2 * n);
  assert.ok(out.left.every(Number.isFinite));
  let peak = 0;
  for (const v of out.left.subarray(10000, 80000)) peak = Math.max(peak, Math.abs(v));
  assert.ok(peak > 0.5 && peak < 1.6, `level ${peak}`);
  // Zero crossings: still about 330 Hz, though twice as long.
  let ups = 0;
  for (let i = 10001; i < 90000; i++) if (out.left[i - 1] < 0 && out.left[i] >= 0) ups++;
  const hz = (ups * 48000) / 80000;
  assert.ok(Math.abs(hz - 330) < 25, `${hz} Hz`);
});
