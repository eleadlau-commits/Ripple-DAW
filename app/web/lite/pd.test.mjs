// node --test app/web/lite/pd.test.mjs (build first: scripts/build-web.sh, which builds
// ripple_pd.wasm when wasi-libc is installed)
//
// Pure Data in the browser: ripple_wasm's patch devices reach libpd built as a module of its
// own (ripple_pd.wasm) through pd-bridge.js. The bundled library renders here as on the desktop
// (the desktop's renders are the fixture: ripple-pd's the_library_renders_as_the_shared_fixture).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import { PdBridge, probe, consoleOf, registerPatch } from './pd-bridge.js';
import { wasmEnv, WASM_ENV } from './wasmenv.js';

const web = new URL('../', import.meta.url);
const engineBytes = readFileSync(new URL('ripple_wasm.wasm', web));
const pdPath = new URL('ripple_pd.wasm', web);
const built = existsSync(pdPath);
// CI builds it; a machine without wasi-libc skips (scripts/build-pd-wasm.sh says why).
const skip = !built && !process.env.CI ? 'ripple_pd.wasm is not built (needs wasi-libc)' : false;
const patches = new URL('../patches/', import.meta.url);
const library = JSON.parse(readFileSync(new URL('index.json', patches), 'utf8'));
const TICKS = 24; // ripple-pd tests.rs PROBE_TICKS

function engine(withPd = true) {
  const pd = new PdBridge();
  const w = new WebAssembly.Instance(new WebAssembly.Module(engineBytes), wasmEnv(pd)).exports;
  pd.attach(w);
  if (withPd) pd.load(readFileSync(pdPath));
  return { w, pd };
}

test('without the Pd module the engine runs and loads no patch', () => {
  const w = new WebAssembly.Instance(new WebAssembly.Module(engineBytes), WASM_ENV).exports;
  assert.equal(w.rl_pd_ready(), 0);
  assert.equal(probe(w, readFileSync(new URL(library[0].file, patches), 'utf8'), 4), null);
});

test('the bundled library renders as the desktop does (within 1e-6)', { skip }, () => {
  const { w } = engine();
  assert.equal(w.rl_pd_ready(), 1, 'Pd set up');
  const fixture = new Float32Array(readFileSync(new URL('fixtures/pd-probe.f32', import.meta.url)).buffer.slice(0));
  assert.equal(fixture.length, library.length * TICKS * 128, 'the fixture has every patch (RIPPLE_BLESS=1 cargo test -p ripple-pd)');
  library.forEach((p, i) => {
    const got = probe(w, readFileSync(new URL(p.file, patches), 'utf8'), TICKS);
    assert.ok(got, `${p.file} loads`);
    let worst = 0, at = -1;
    for (let k = 0; k < got.length; k++) {
      const d = Math.abs(got[k] - fixture[i * TICKS * 128 + k]);
      if (d > worst) { worst = d; at = k; }
    }
    assert.ok(worst <= 1e-6, `${p.file}: ${worst} at ${at}`);
  });
});

test('a Patch Effect plays its patch in the browser engine, and its console reports', { skip }, async () => {
  const { w } = engine();
  w.rl_init(128, 2, 2, 4096);
  w.rl_pd_ready();
  const { applyDevices } = await import('./mixwasm.js');
  const { devicesMessage, DeviceSlots } = await import('../../../core/lite.js');
  const ring = library.find((p) => p.name === 'Ring Modulator');
  const text = readFileSync(new URL(ring.file, patches), 'utf8');
  const { withPatch } = await import('../../../core/devices/pd-patch.js');
  const dev = { id: 'pd1', kind: 'pdEffect', on: true, ...withPatch(ring.file, text) };
  registerPatch(w, text);
  applyDevices(w, 0, devicesMessage([dev], new DeviceSlots(), {}));
  // A sine sample on track 0, played through the patch.
  const n = 48000;
  const id = w.rl_sample_new(n);
  const l = new Float32Array(w.memory.buffer, w.rl_sample_ptr(id, 0), n);
  for (let i = 0; i < n; i++) l[i] = 0.5 * Math.sin(2 * Math.PI * 1000 * i / 48000);
  new Float32Array(w.memory.buffer, w.rl_sample_ptr(id, 1), n).set(l);
  w.rl_sample_commit(id);
  w.rl_clip_add(0, 1, id, 0, 0, n, 1, 0, 0);
  w.rl_play();
  const out = [];
  for (let b = 0; b < 100; b++) {
    w.rl_process(128);
    out.push(...new Float32Array(w.memory.buffer, w.rl_out_ptr(0), 128));
  }
  // Ring modulation at 220 Hz (mix 0.6) of a 1 kHz sine: no longer the sine alone. Compare
  // with the same song without the patch.
  const plain = engine(false).w;
  plain.rl_init(128, 2, 2, 4096);
  const id2 = plain.rl_sample_new(n);
  new Float32Array(plain.memory.buffer, plain.rl_sample_ptr(id2, 0), n).set(l);
  new Float32Array(plain.memory.buffer, plain.rl_sample_ptr(id2, 1), n).set(l);
  plain.rl_sample_commit(id2);
  plain.rl_clip_add(0, 1, id2, 0, 0, n, 1, 0, 0);
  applyDevices(plain, 0, devicesMessage([dev], new DeviceSlots(), {}));
  plain.rl_play();
  const ref = [];
  for (let b = 0; b < 100; b++) {
    plain.rl_process(128);
    ref.push(...new Float32Array(plain.memory.buffer, plain.rl_out_ptr(0), 128));
  }
  let diff = 0, loud = 0;
  for (let i = 6000; i < out.length; i++) { diff = Math.max(diff, Math.abs(out[i] - ref[i])); loud = Math.max(loud, Math.abs(out[i])); }
  assert.ok(loud > 0.05, `it sounds (${loud})`);
  assert.ok(diff > 0.05, `the patch changes the sound (${diff})`);
  const c = consoleOf(w);
  const mine = c.find((r) => r.errors === '' && typeof r.hash === 'string');
  assert.ok(mine, JSON.stringify(c));
  assert.equal(mine.allocating, 0);
});

test('core/devices/pd-library.js is the library as it is (node scripts/pd-library.mjs)', async () => {
  const { libraryModule } = await import('../../../scripts/pd-library.mjs');
  assert.equal(readFileSync(new URL('../../../core/devices/pd-library.js', import.meta.url), 'utf8'), libraryModule());
  const { LIBRARY } = await import('../../../core/devices/pd-library.js');
  assert.ok(LIBRARY.length >= 12, `${LIBRARY.length} patches`);
  for (const kind of ['pdEffect', 'pdMidi', 'pdInstrument']) assert.ok(LIBRARY.some((p) => p.kind === kind), kind);
  // Each is a preset of its device in the browser.
  const { DEVICE_MODULES, INSTRUMENTS } = await import('../../../core/devices/index.js');
  for (const p of LIBRARY) {
    const presets = (DEVICE_MODULES[p.kind] || INSTRUMENTS[p.kind]).presets;
    assert.ok(presets.some(([name, x]) => name === p.name && x.patch.text === p.text), p.name);
  }
});

test('the page keeps each patch\'s console by its number, and its allocation warning', async () => {
  const { takeReports, consoles, hashHex } = await import('./pd-card.js');
  const h = hashHex('#N canvas 0 0 10 10 12;\n');
  assert.match(h, /^[0-9a-f]{16}$/);
  takeReports([{ hash: h, errors: '', text: 'a: 1\n', allocating: 0, dropped: 0 }]);
  takeReports([{ hash: h, errors: '', text: 'a: 2\n', allocating: 3, dropped: 0 }]);
  assert.equal(consoles.get(h).text, 'a: 1\na: 2\n');
  assert.equal(consoles.get(h).allocating, 3);
});

test('the worklet loads Pd on request, plays a Patch Effect and answers for its console', { skip }, async () => {
  let Processor;
  globalThis.AudioWorkletProcessor = class { constructor() { this.port = { posted: [], postMessage(m) { this.posted.push(m); } }; } };
  globalThis.registerProcessor = (_name, cls) => { Processor = cls; };
  await import('../engine-worklet.js');
  const p = new Processor({ processorOptions: { wasm: engineBytes, maxBlock: 1024, tracks: 2, clipsPerTrack: 2 } });
  const send = (data) => p.port.onmessage({ data });
  const { devicesMessage, DeviceSlots } = await import('../../../core/lite.js');
  const { withPatch } = await import('../../../core/devices/pd-patch.js');
  const ring = library.find((x) => x.name === 'Bit Crusher');
  const text = readFileSync(new URL(ring.file, patches), 'utf8');
  // As engine.js sends them: Pd, the patch's text, then the devices naming it (in one batch).
  send({ type: 'pdmodule', module: readFileSync(pdPath) });
  assert.deepEqual(p.port.posted.find((m) => m.type === 'pdready'), { type: 'pdready', ok: true, error: null });
  const dev = { id: 'pd1', kind: 'pdEffect', on: true, ...withPatch(ring.file, text), p2: 0 }; // 1 bit
  send({ type: 'batch', json: JSON.stringify([{ type: 'pdpatch', text }, { type: 'devices', track: 0, json: JSON.stringify(devicesMessage([dev], new DeviceSlots(), {})) }]) });
  const n = 9600;
  const left = new Float32Array(n).map((_, i) => 0.3 * Math.sin(i / 20));
  send({ type: 'sample', ref: 1, left, right: left.slice() });
  const { id } = p.port.posted.find((m) => m.type === 'sample');
  send({ type: 'clip', track: 0, clip: 1, sample: id, start: 0, len: n });
  send({ type: 'play' });
  const out = [[new Float32Array(128), new Float32Array(128)]];
  const peakOf = (blocks) => {
    let peak = 0;
    for (let i = 0; i < blocks; i++) {
      p.process([], out);
      if (i > blocks / 2) for (const x of out[0][0]) peak = Math.max(peak, Math.abs(x));
    }
    return peak;
  };
  // One bit rounds a sine of 0.3 to nothing; at 16 bits it is all there.
  const crushed = peakOf(30);
  assert.ok(crushed < 0.02, `crushed to ${crushed}`);
  send({ type: 'devices', track: 0, json: JSON.stringify(devicesMessage([{ ...dev, p2: 1 }], new DeviceSlots(), {})) });
  const fine = peakOf(30);
  assert.ok(fine > 0.2, `16 bits: ${fine}`);
  send({ type: 'pdconsole' });
  const c = p.port.posted.find((m) => m.type === 'pdconsole');
  assert.ok(c.list.some((r) => r.allocating === 0), JSON.stringify(c.list));
});

test('the worklet\'s own UTF-8 matches the browser\'s (a patch\'s number is of its UTF-8 bytes)', async () => {
  const { utf8 } = await import('./pd-bridge.js');
  const s = '#X text 0 0 café ∑ 𝄞 \\, ok;';
  assert.deepEqual([...utf8.encode(s)], [...new TextEncoder().encode(s)]);
  assert.equal(utf8.decode(new TextEncoder().encode(s)), s);
});

// A patch that plays through [scale~ 2] and [scale~ 3], an abstraction it carries (as
// ripple-pd's edit_tests: the desktop's Pd loads the same).
const MAIN = '#N canvas 0 50 450 300 12;\n#X obj 30 30 adc~ 1 2;\n#X obj 30 90 scale~ 2;\n#X obj 120 90 scale~ 3;\n#X obj 30 150 dac~ 1 2;\n#X connect 0 0 1 0;\n#X connect 0 1 2 0;\n#X connect 1 0 3 0;\n#X connect 2 0 3 1;\n';
const SCALE = '#N canvas 0 50 450 300 12;\n#X obj 30 30 inlet~;\n#X obj 30 90 *~ \\$1;\n#X obj 30 150 outlet~;\n#X obj 120 30 loadbang;\n#X obj 120 60 f \\$1;\n#X obj 120 90 s \\$0-k;\n#X obj 200 90 r \\$0-k;\n#X connect 0 0 1 0;\n#X connect 1 0 2 0;\n#X connect 3 0 4 0;\n#X connect 4 0 5 0;\n#X connect 6 0 1 1;\n';
const OFFSET = '#N canvas 0 50 450 300 12;\n#X obj 30 30 inlet~;\n#X obj 30 90 +~ \\$1;\n#X obj 30 150 outlet~;\n#X connect 0 0 1 0;\n#X connect 1 0 2 0;\n';

test('an abstraction the song carries loads in the browser’s Pd, each patch its own', { skip }, async () => {
  const { patchSource } = await import('../../../core/devices/pd-patch.js');
  const { w } = engine();
  // probe's input (ripple_pd::probe): two saws.
  const input = (t, i) => { const n = t * 64 + (i % 64); return i < 64 ? ((n % 109) / 54.5 - 1) * 0.5 : ((n % 173) / 86.5 - 1) * 0.25; };
  const check = (got, f, g) => {
    for (let t = 2; t < 6; t++) {
      for (let i = 0; i < 128; i++) {
        const want = i < 64 ? f(input(t, i)) : g(input(t, i));
        assert.ok(Math.abs(got[t * 128 + i] - want) < 1e-5, `tick ${t} sample ${i}: ${got[t * 128 + i]} ${want}`);
      }
    }
  };
  const scaled = probe(w, patchSource({ text: MAIN, files: { 'scale~.pd': SCALE } }), 8);
  assert.ok(scaled, 'loads');
  check(scaled, (x) => Math.fround(x) * 2, (x) => Math.fround(x) * 3);
  const offset = probe(w, patchSource({ text: MAIN, files: { 'scale~.pd': OFFSET } }), 8);
  check(offset, (x) => Math.fround(x) + 2, (x) => Math.fround(x) + 3);
  // Without it, Pd can't make [scale~]: nothing reaches [dac~].
  const bare = probe(w, MAIN, 8);
  assert.ok(bare && bare.every((x) => x === 0), 'silent without its abstraction');
});
