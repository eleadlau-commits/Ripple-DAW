// node --test app/web/lite/pd-levels.test.mjs (build first: scripts/build-web.sh, which builds
// ripple_pd.wasm when wasi-libc is installed)
//
// The bundled Pd effects (app/web/patches) at their defaults sit near the dry level: the
// chord C3-G3-C4-E4 on the synth, through each Patch Effect in the browser engine, within 2 dB of
// the synth alone (RMS over two seconds), so a patch first loaded sounds as loud as the sound it
// was given. (Their Mix is equal-power, dry by cos and wet by sin of a quarter turn, with the
// wet side made up where the effect takes level out.)
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import { render } from './render.js';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { withPatch } from '../../../core/devices/pd-patch.js';

const web = new URL('../', import.meta.url);
const wasm = readFileSync(new URL('ripple_wasm.wasm', web));
const pdPath = new URL('ripple_pd.wasm', web);
const skip = !existsSync(pdPath) && !process.env.CI ? 'ripple_pd.wasm is not built (needs wasi-libc)' : false;
const patches = new URL('../patches/', import.meta.url);
const library = JSON.parse(readFileSync(new URL('index.json', patches), 'utf8'));
const LEN = 96000; // two seconds

// The synth's chord through `fx` (a device's settings, or none), rendered; its RMS.
function level(fx) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Levels' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
  L.setInstrument(w, room.id, 0, 'synth');
  if (fx) L.insertDevice(w, room.id, 0, 'pdEffect', { settings: fx });
  const t = L.tracksOf(w, room.id)[0];
  const chord = [60, 67, 72, 76].map((p) => [0, LEN * 0.75, p, 100 / 127]);
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }],
    clips: [], midi: [{ track: 0, start: 0, len: LEN, notes: chord }],
    master: 1, start: 0, end: LEN, samples: [], instruments: [], pads: [], samplers: [],
    ...(fx ? { pd: { wasm: readFileSync(pdPath), texts: [fx.patch.text] } } : {}),
  };
  for (const x of L.instrumentTargets(t)) if (!x.off) job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
  const o = render(wasm, job);
  let s = 0;
  for (const a of [o.left, o.right]) for (let i = 0; i < a.length; i++) s += a[i] * a[i];
  return Math.sqrt(s / (o.left.length + o.right.length));
}

test('the bundled effects at their defaults are within 2 dB of dry', { skip }, () => {
  const dry = level(null);
  assert.ok(dry > 0.01, `the synth plays (${dry})`);
  const report = [];
  for (const p of library.filter((x) => x.kind === 'pdEffect')) {
    const text = readFileSync(new URL(p.file, patches), 'utf8');
    const db = 20 * Math.log10(level(withPatch(p.file, text)) / dry);
    report.push(`${p.name} ${db.toFixed(1)} dB`);
    assert.ok(Number.isFinite(db) && Math.abs(db) <= 2, `${p.name}: ${db.toFixed(2)} dB from dry`);
  }
  console.log(report.join(', '));
});
