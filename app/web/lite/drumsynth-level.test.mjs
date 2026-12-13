// Drum Synth's default level (M26 W7, the M25 referee's bug 7), in the browser engine (build the
// wasm first: scripts/build-web.sh). The referee read 1.45 (+3.2 dBFS) on the track meter for
// "single hits at velocity 110", but that probe stacked seven clips on one track, so each hit
// played seven times at once. One hit at the defaults peaks near -12 dBFS, under the -6 dBFS
// the referee asked for, so the default level (-7 dB, core/drumsynth.js and drum_synth.rs) is
// kept: raising it would make every saved Drum Synth that never moved its Volume louder.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render } from './render.js';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';
import * as D from '../../../core/drumsynth.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));

// The peak of one track playing the Drum Synth (`inst` settings) with `notes` stacked in
// `clips` clips at the same place, as the referee's probe did.
function peakOf(inst, notes, clips = 1) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Level' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
  L.setInstrument(w, room.id, 0, 'drumSynth');
  if (inst) L.setTrack(w, room.id, 0, { drumSynth: inst });
  const t = L.tracksOf(w, room.id)[0];
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }],
    clips: [], midi: Array.from({ length: clips }, () => ({ track: 0, start: 0, len: 96000, notes })),
    master: 1, start: 0, end: 96000, samples: [], instruments: [], pads: [], samplers: [],
  };
  for (const x of L.instrumentTargets(t)) if (!x.off) job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
  const o = render(wasm, job);
  let peak = 0;
  for (const a of [o.left, o.right]) for (const v of a) peak = Math.max(peak, Math.abs(v));
  return peak;
}
const dbfs = (x) => 20 * Math.log10(x);
const V110 = 110 / 127;
// The referee's notes: 36, 43, 48 and 60, a beat apart at 120 bpm.
const HITS = [36, 43, 48, 60].map((p, i) => [i * 24000, 2160, p, V110]);

test('one Drum Synth hit at its defaults and velocity 110 peaks well under full scale', () => {
  assert.equal(D.drumSynthOf(null).gain, -7);
  const one = peakOf(null, HITS);
  assert.ok(dbfs(one) > -15 && dbfs(one) < -6, `${dbfs(one).toFixed(1)} dBFS`);
  // Every sound type's default model, one hit: none over -3 dBFS.
  for (const voice of D.DRUM_VOICES) {
    const p = peakOf({ voice }, [[0, 2160, 60, V110]]);
    assert.ok(dbfs(p) < -3, `${voice}: ${dbfs(p).toFixed(1)} dBFS`);
  }
});

test('the referee\'s 1.45 was seven clips stacked on one track', () => {
  const one = peakOf(null, HITS);
  const seven = peakOf(null, HITS, 7);
  // 1.447 here as there; six voices' worth (the Drum Synth's voices for one note: the
  // seventh steals the first).
  assert.ok(Math.abs(seven - 1.45) < 0.1, `seven stacked: ${seven.toFixed(3)}`);
  assert.ok(seven / one > 5, `several times one hit (${(seven / one).toFixed(2)})`);
});
