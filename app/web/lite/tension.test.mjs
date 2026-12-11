// node --test app/web/lite/tension.test.mjs (build the wasm first: scripts/build-web.sh)
// Tension and the Multiband and Mid-Side Racks render in the browser engine as the song says:
// a Tension track plays (each exciter), and a split
// rack with nothing in its chains is its input again while a muted band takes its range away.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render } from './render.js';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
const rms = (a, from = 0) => Math.sqrt(a.slice(from).reduce((s, x) => s + x * x, 0) / Math.max(1, a.length - from));

function world(tracks) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Tension' }, 1000);
  M.updateRoom(w, room.id, { tracks });
  return { w, room };
}

// The job as song.js renderJob builds it, for track 0.
function job(t, midi, extra = {}) {
  const out = { tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }], clips: [], midi, master: 1, start: 0, end: 48000, samples: [], instruments: [], pads: [], samplers: [], ...extra };
  for (const x of L.instrumentTargets(t)) if (!x.off) out.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
  return out;
}

test('a Tension track plays each exciter', () => {
  for (const exciter of L.TENSION_EXCITERS) {
    const { w, room } = world([{ lane: 0, instrument: {} }]);
    L.setInstrument(w, room.id, 0, 'tension');
    L.setTrack(w, room.id, 0, { tension: { ...L.tensionOf(null), exciter, bowAttack: 0 } });
    const t = L.tracksOf(w, room.id)[0];
    const out = render(wasm, job(t, [{ track: 0, start: 0, len: 48000, notes: [[0, 30000, 52, 1]] }]));
    assert.ok(rms(out.left, 4800) > 1e-3, `${exciter} sounds: ${rms(out.left, 4800)}`);
    assert.ok(out.left.every(Number.isFinite));
  }
});

test('a Multiband Rack left alone is its input; muting a band takes its range away', () => {
  const tone = (f) => { const v = new Float32Array(48000).map((_, i) => 0.2 * Math.sin((2 * Math.PI * f * i) / 48000)); return { left: v, right: v }; };
  const play = (split, muted, f) => {
    const { w, room } = world([{ lane: 0 }]);
    L.insertDevice(w, room.id, 0, 'rack');
    const id = L.tracksOf(w, room.id)[0].devices.find((d) => d.kind === 'rack').id;
    if (split) L.setRackSplit(w, room.id, 0, id, split);
    if (muted != null) L.setRackChain(w, room.id, 0, id, muted, { mute: true });
    const t = L.tracksOf(w, room.id)[0];
    const j = job(t, [], { clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: 48000, gain: 1, fadeIn: 0, fadeOut: 0 }], samples: [tone(f)] });
    return rms(render(wasm, j).left, 12000);
  };
  for (const f of [80, 1000, 9000]) {
    const one = play(null, null, f); // one chain at the centre: a plain rack's -3 dB
    const split = play({ kind: 'bands', bands: 3 }, null, f);
    assert.ok(Math.abs(20 * Math.log10(split / one) - 3.01) < 0.2, `${f} Hz: ${20 * Math.log10(split / one)}`);
  }
  const high = play({ kind: 'bands', bands: 3 }, null, 9000);
  assert.ok(play({ kind: 'bands', bands: 3 }, 2, 9000) < high * 0.03, 'the high band muted');
  const ms = play({ kind: 'midSide' }, null, 440);
  assert.ok(play({ kind: 'midSide' }, 0, 440) < ms * 1e-3, 'a mono tone is all mid');
  assert.ok(Math.abs(play({ kind: 'midSide' }, 1, 440) / ms - 1) < 1e-3, 'and no side');
});
