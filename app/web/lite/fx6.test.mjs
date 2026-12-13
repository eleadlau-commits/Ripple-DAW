// Effects round six (M22): Overdrive, Align Delay, Spectral Blur, Re-Enveloper, Pitch Hack,
// Gated Delay, Color Limiter, PitchLoop89 and the MIDI devices CC Control, Pitch, Note Echo,
// MPE Control, Expression Control and Envelope MIDI (core/devices/), with Chorus's Vibrato,
// Phaser's Flanger and Doubler (core/lite.js) and Auto Shift's MIDI and formants.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render } from './render.js';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';
import { effectFloats } from './mixwasm.js';
import { overdriveCurve, overdriveMakeup } from '../../../core/devices/overdrive.js';
import { alignDelayOf, alignFrames, soundSpeed } from '../../../core/devices/align-delay.js';
import { haloSeconds } from '../../../core/devices/spectral-blur.js';
import { reshapeGain, reEnveloperOf } from '../../../core/devices/re-enveloper.js';
import { stepLit, flipStep, stepAt, gatedDelayOf } from '../../../core/devices/gated-delay.js';
import { limitDb, colorLimiterOf } from '../../../core/devices/color-limiter.js';
import { loopRatio, pitchLoopOf } from '../../../core/devices/pitch-loop.js';
import { movedPitch, midiPitchOf } from '../../../core/devices/midi-pitch.js';
import { noteName } from '../../../core/lite.js';
import { echoesOf, noteEchoOf } from '../../../core/devices/note-echo.js';
import { ccControlOf, ccValue } from '../../../core/devices/cc-control.js';
import { expressionShape, expressionControlOf } from '../../../core/devices/expression-control.js';
import { envelopeAt, envelopeMidiOf } from '../../../core/devices/envelope-midi.js';
import { mpeControlOf } from '../../../core/devices/mpe-control.js';
import { autoShiftOf } from '../../../core/devices/auto-shift.js';

const KINDS = {
  overdrive: 68, alignDelay: 70, spectralBlur: 71, reEnveloper: 72, pitchHack: 73, gatedDelay: 74, colorLimiter: 75, pitchLoop89: 76,
  ccControl: 40, midiPitch: 41, noteEcho: 42, mpeControl: 43, expressionControl: 44, envelopeMidi: 45,
};
// The engine's float counts (src/kinds/*.rs *_FLOATS).
const FLOATS = {
  overdrive: 8, alignDelay: 10, spectralBlur: 8, reEnveloper: 14, pitchHack: 10, gatedDelay: 10, colorLimiter: 8, pitchLoop89: 16,
  ccControl: 22, midiPitch: 5, noteEcho: 9, mpeControl: 11, expressionControl: 7, envelopeMidi: 8, autoShift: 15, chorus: 7, phaser: 11,
};
const MIDI = ['ccControl', 'midiPitch', 'noteEcho', 'mpeControl', 'expressionControl', 'envelopeMidi'];
const MODULATORS = ['mpeControl', 'expressionControl', 'envelopeMidi'];

test('round six devices are registered with their codes, and their numbers match the engine\'s', () => {
  for (const [k, code] of Object.entries(KINDS)) {
    assert.equal(L.DEVICE_KINDS[k].code, code, k);
    assert.ok(L.DEVICE_MODULES[k].card, k);
    assert.ok(L.DEVICE_MODULES[k].presets.length >= 3, k);
    assert.equal(L.DEVICE_KINDS[k].role, MIDI.includes(k) ? 'midi' : 'audio', k);
    assert.equal(L.isModulator(k), MODULATORS.includes(k), k);
    if (MIDI.includes(k)) assert.ok(L.MIDI_KINDS.includes(k), k);
    else assert.ok(L.DEVICE_MODULES[k].check.heard, k);
  }
  for (const [k, n] of Object.entries(FLOATS)) {
    const d = { ...L.DEVICE_KINDS[k].settings({}), kind: k, id: `${k}-1` };
    assert.equal(L.deviceFloats(d).length, n, k);
    assert.ok(L.deviceFloats(d).every(Number.isFinite), k);
  }
  // Presets are settings each kind keeps.
  for (const k of Object.keys(KINDS)) {
    for (const [name, p] of L.DEVICE_MODULES[k].presets) {
      const s = L.DEVICE_KINDS[k].settings(p);
      for (const [f, v] of Object.entries(p)) assert.deepEqual(s[f], v, `${k} ${name} ${f}`);
    }
  }
});

test('settings are held to their ranges', () => {
  assert.equal(alignDelayOf({ mode: 'x', leftMs: 5000 }).mode, 'time');
  assert.equal(alignDelayOf({ leftMs: 5000 }).leftMs, 1000);
  assert.equal(reEnveloperOf({ low: 1000, high: 1100 }).high, 1500);
  assert.equal(gatedDelayOf({ pattern: 1e9, steps: 0 }).pattern, 65535);
  assert.equal(gatedDelayOf({ steps: 0 }).steps, 1);
  assert.equal(colorLimiterOf({ lookahead: 7 }).lookahead, 2);
  assert.equal(pitchLoopOf({ feedbackL: 3 }).feedbackL, 0.98);
  assert.equal(midiPitchOf({ pitch: 99, mode: 'nope' }).pitch, 48);
  assert.equal(midiPitchOf({ mode: 'nope' }).mode, 'block');
  assert.equal(noteEchoOf({ repeats: 99 }).repeats, 16);
  assert.equal(ccControlOf({ cc3: 300 }).cc3, 127);
  assert.equal(expressionControlOf({ source: 'zz' }).source, 'velocity');
  assert.equal(envelopeMidiOf({ decay: 0 }).decay, 1);
  assert.equal(mpeControlOf({ source: 'zz' }).source, 'slide');
  // Old songs: Chorus and Phaser and Auto Shift as they were.
  assert.equal(L.chorusOf({ on: true }).vibrato, false);
  assert.deepEqual([L.phaserOf({}).mode, L.phaserOf({}).time], ['phaser', 2.5]);
  assert.deepEqual([L.phaserOf({ mode: 'x', time: 99 }).mode, L.phaserOf({ time: 99 }).time], ['phaser', 40]);
  const as = autoShiftOf({ root: 3 });
  assert.deepEqual([as.midi, as.formant, as.keep], [false, 0, false]);
  assert.equal(autoShiftOf({ formant: 40 }).formant, 12);
});

test('Chorus Vibrato and the Phaser\'s modes reach the engine in its order', () => {
  const ch = L.chorusOf({ on: true, vibrato: true });
  assert.equal(effectFloats('chorus', ch)[6], 1);
  assert.deepEqual(L.deviceFloats({ ...ch, kind: 'chorus', id: 'chorus-1' }), effectFloats('chorus', ch));
  const ph = L.phaserOf({ on: true, mode: 'doubler', time: 12 });
  assert.deepEqual(effectFloats('phaser', ph).slice(9), [2, 12]);
  assert.deepEqual(L.deviceFloats({ ...ph, kind: 'phaser', id: 'phaser-1' }), effectFloats('phaser', ph));
  assert.deepEqual(effectFloats('phaser', L.phaserOf({ mode: 'flanger' })).slice(9), [1, 2.5]);
});

test('the pictures and numbers follow the engine\'s arithmetic', () => {
  // Overdrive: odd, rising, held under 1.
  assert.ok(Math.abs(overdriveCurve(1, 1)) < 1);
  assert.ok(overdriveCurve(0.5, 0.5) > overdriveCurve(0.5, 0.1));
  // Align Delay: 343 m/s at 20 °C; 1 m is about 140 frames.
  assert.ok(Math.abs(soundSpeed(20) - 343.2) < 0.2);
  assert.deepEqual(alignFrames(alignDelayOf({ leftMs: 10, rightMs: 2 })), [480, 96]);
  assert.deepEqual(alignFrames(alignDelayOf({ mode: 'samples', leftSamples: 7, rightSamples: 9, link: true })), [7, 7]);
  assert.ok(Math.abs(alignFrames(alignDelayOf({ mode: 'distance', leftDist: 1 }))[0] - 139.9) < 0.5);
  assert.deepEqual([haloSeconds(0), haloSeconds(1)], [0.05, 20]);
  assert.equal(reshapeGain(2, 1, 0.5), 2);
  assert.equal(reshapeGain(1000, 1, 1), 16);
  assert.equal(reshapeGain(1, 1, 0), 1);
  assert.equal(limitDb(-20, 6, -3), -14);
  assert.equal(limitDb(-6, 6, -3), -3);
  assert.equal(loopRatio(12), 2);
  // Gated Delay's steps.
  assert.ok(stepLit(5193, 0) && !stepLit(5193, 1));
  assert.equal(flipStep(flipStep(5193, 7), 7), 5193);
  assert.equal(stepAt(16, 0.25, 1), 4);
  assert.equal(stepAt(4, 0.25, 1.25), 1);
  // Pitch's range: block, fold by octaves, limit.
  const r = { pitch: 12, lowest: 48, range: 24 };
  assert.equal(movedPitch({ ...r, mode: 'block' }, 60), 72);
  assert.equal(movedPitch({ ...r, mode: 'block' }, 70), null);
  assert.equal(movedPitch({ ...r, mode: 'fold' }, 70), 70);
  assert.equal(movedPitch({ ...r, mode: 'limit' }, 70), 72);
  assert.equal(noteName(60), 'C3');
  assert.equal(ccValue(1), 127);
  // Expression's curve: a line at 0, later above 0... (2^(-2c) as the exponent).
  assert.equal(expressionShape(0.5, 0, 0, 1), 0.5);
  assert.equal(expressionShape(0.5, 0.5, 0, 1), Math.sqrt(0.5));
  assert.equal(expressionShape(1, -1, 0.2, 0.6), 0.6);
  // Envelope MIDI: up in the attack, to the sustain, down after the release.
  const e = envelopeMidiOf({ attack: 10, decay: 100, sustain: 0.5, release: 100 });
  assert.equal(envelopeAt(e, 5, 1000), 0.5);
  assert.ok(Math.abs(envelopeAt(e, 1000, 1000) - 0.5) < 1e-3);
  assert.ok(envelopeAt(e, 1100, 1000) < 0.01);
});

test('Note Echo\'s repeats fall on the delay\'s grid, quieter each time, until the floor', () => {
  const s = noteEchoOf({ beats: 0.5, feedback: 0.5, repeats: 8, floor: 0.1, pitch: 12 });
  const out = echoesOf(s, 60, 1);
  assert.deepEqual(out.map((x) => x.beats), [0.5, 1, 1.5]);
  assert.deepEqual(out.map((x) => x.velocity), [0.5, 0.25, 0.125]);
  assert.deepEqual(out.map((x) => x.pitch), [72, 84, 96]);
  // Off the keyboard it stops.
  assert.equal(echoesOf(noteEchoOf({ pitch: 24, feedback: 1, repeats: 8 }), 100, 1).length, 1);
});

test('the MIDI modulators map like one; MIDI devices go on instrument tracks only', () => {
  for (const k of MODULATORS) {
    const w = M.emptyWorld();
    M.makeRoom(w, { title: 'Song', id: 'r1' });
    L.setInstrument(w, 'r1', 1, 'synth');
    let t = L.insertDevice(w, 'r1', 1, 'utility').track;
    const u = t.devices.find((d) => d.kind === 'utility');
    t = L.insertDevice(w, 'r1', 1, k, { settings: { maps: [{ device: u.id, field: 'gain', min: -30, max: 0 }] } }).track;
    const mod = t.devices.find((d) => d.kind === k);
    assert.equal(mod.maps.length, 1, k);
    const slots = new L.DeviceSlots();
    slots.keep(L.flatDevices(t.devices).map((d) => d.id));
    const rack = L.devicesMessage(t.devices, slots).racks.find((x) => x.slot === slots.slot(mod.id));
    assert.ok(rack, `${k} runs as a rack of maps`);
    assert.equal(rack.maps[0][1], slots.slot(u.id));
    assert.equal(L.insertDevice(w, 'r1', 2, k), null, `${k} won't go on an audio track`);
  }
});

test('Auto Shift keeps its new settings, and the track it follows is the track\'s MIDI From', () => {
  const w = M.emptyWorld();
  M.makeRoom(w, { title: 'Song', id: 'r1' });
  L.setInstrument(w, 'r1', 1, 'synth');
  const t = L.insertDevice(w, 'r1', 2, 'autoShift', { settings: { midi: true, formant: 3, keep: true } }).track;
  const d = t.devices.find((x) => x.kind === 'autoShift');
  assert.deepEqual(L.deviceFloats(d).slice(12), [1, 3, 1]);
  L.setTrack(w, 'r1', 2, { midiFrom: 1 });
  assert.equal(L.tracksOf(w, 'r1')[2].midiFrom, 1);
});

// M22 referee bug 4: Overdrive at its defaults came out 8.5 dB down. Rendered in the browser
// engine (build the wasm first: scripts/build-web.sh): the synth's default chord (C2-G2-C3-E3 at
// velocity 100), as it plays and 5 dB hotter (a Utility before it), keeps its loudness (RMS)
// within 2 dB with Overdrive at its defaults, and at no drive or full drive. Its peaks come down
// more: clipping is what flattens them.
test('Overdrive at its defaults is about as loud as the dry sound', () => {
  const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
  const play = (gain, od) => {
    const w = M.emptyWorld();
    const room = M.makeRoom(w, { title: 'Overdrive' }, 1000);
    M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
    L.setInstrument(w, room.id, 0, 'synth');
    if (gain) L.insertDevice(w, room.id, 0, 'utility', { settings: { on: true, gain } });
    if (od) L.insertDevice(w, room.id, 0, 'overdrive', { settings: od });
    const t = L.tracksOf(w, room.id)[0];
    assert.equal(t.devices.some((d) => d.kind === 'overdrive'), !!od);
    const job = {
      tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }],
      clips: [], midi: [{ track: 0, start: 0, len: 96000, notes: [48, 55, 60, 64].map((p) => [0, 60000, p, 100 / 127]) }],
      master: 1, start: 0, end: 96000, samples: [], instruments: [], pads: [], samplers: [],
    };
    for (const x of L.instrumentTargets(t)) if (!x.off) job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
    const o = render(wasm, job);
    let s = 0, n = 0, peak = 0;
    for (const a of [o.left, o.right]) for (let i = 4800; i < 57600; i++) { s += a[i] * a[i]; n++; peak = Math.max(peak, Math.abs(a[i])); }
    return { rms: Math.sqrt(s / n), peak };
  };
  for (const gain of [0, 5]) {
    const dry = play(gain, null);
    for (const od of [{}, { drive: 0 }, { drive: 1 }]) {
      const wet = play(gain, od);
      const db = 20 * Math.log10(wet.rms / dry.rms);
      assert.ok(Math.abs(db) < 2, `${gain} dB in, ${JSON.stringify(od)}: ${db.toFixed(1)} dB`);
      assert.ok(wet.peak < 1, `${wet.peak}`);
    }
  }
  // The card's curve carries the same make-up as the engine.
  assert.ok(Math.abs(overdriveMakeup(0) - 1) < 0.1);
  assert.ok(Math.abs(overdriveCurve(0.5, 0.3) - 0.3) < 0.01, 'a peak at the matching level comes out at its own');
});
