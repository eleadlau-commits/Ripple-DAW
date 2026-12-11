// node --test app/web/lite/render.test.mjs (build the wasm first: scripts/build-web.sh)
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render, renderTo, toTarget, toTargetNative, masterPass, masterOff, masterAutoAt, analyse, encode, normalize, peakOf } from './render.js';
import { MASTER } from './mixwasm.js';
import { MASTER_TRACK } from './engine.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
const flat = (n, v) => ({ left: new Float32Array(n).fill(v), right: new Float32Array(n).fill(v) });

test('renders clips at full level from the first frame, with mute and solo', () => {
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: -1, mute: false, solo: false }, { lane: 1, gain: 0.5, pan: 1, mute: false, solo: false }],
    samples: [flat(48000, 0.5)],
    clips: [{ track: 0, sample: 0, start: 100, offset: 0, len: 1000, gain: 1, fadeIn: 0, fadeOut: 0 }, { track: 1, sample: 0, start: 0, offset: 0, len: 48000, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 1, start: 0, end: 20000,
  };
  const { left, right } = render(wasm, job);
  assert.equal(left.length, 20000);
  assert.ok(Math.abs(right[0] - 0.25) < 1e-6, `no fade-in: ${right[0]}`);
  assert.equal(left[99], 0);
  assert.ok(Math.abs(left[100] - 0.5) < 1e-6);
  assert.ok(Math.abs(left[1099] - 0.5) < 1e-6);
  assert.equal(left[1100], 0);
  job.tracks[1].mute = true;
  assert.equal(render(wasm, job).right[500], 0, 'muted');
});

test('a track\'s own Delay insert renders its echo in the export', () => {
  const delay = { on: true, sync: false, beats: 1, time: 100, feedback: 0, pingPong: false, tone: 20000, mix: 0.5 };
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, delay, chain: ['plugins', 'delay'] }],
    samples: [flat(480, 0.5)],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: 480, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 1, start: 0, end: 12000,
  };
  const { left } = render(wasm, job);
  const centre = Math.SQRT1_2;
  assert.ok(Math.abs(left[100] - 0.25 * centre) < 1e-3, `dry at half: ${left[100]}`);
  // The echo, 100 ms (4800 frames) later, after the clip has ended.
  assert.ok(Math.abs(left[4800 + 100] - 0.25 * centre) < 2e-2, `the echo: ${left[4900]}`);
  assert.ok(Math.abs(left[3000]) < 1e-3, 'silence between');
});

test('a range renders from its start; normalize peaks at -0.3 dBFS', () => {
  const job = { tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false }], samples: [flat(1000, 0.1)], clips: [{ track: 0, sample: 0, start: 5000, offset: 0, len: 1000, gain: 1, fadeIn: 0, fadeOut: 0 }], master: 1, start: 4500, end: 6500 };
  const { left, right } = render(wasm, job);
  assert.equal(left[499], 0);
  assert.ok(left[500] > 0.07);
  normalize(left, right);
  assert.ok(Math.abs(peakOf(left, right) - 10 ** (-0.3 / 20)) < 1e-6);
});

test('encodes to each format', () => {
  const l = new Float32Array(100).fill(0.25), r = new Float32Array(100).fill(-0.25);
  assert.equal(encode(l, r, { kind: 'wav', bits: 32 }).bytes.length, 44 + 800);
  assert.equal(encode(l, r, { kind: 'wav', bits: 24 }).bytes.length, 44 + 600);
  assert.equal(encode(l, r, { kind: 'wav', bits: 16 }).bytes.length, 44 + 400);
  const f = encode(l, r, { kind: 'flac', bits: 16 });
  assert.equal(f.ext, 'flac');
  assert.equal(String.fromCharCode(...f.bytes.slice(0, 4)), 'fLaC');
});

test('MP3 at 320 kbps through ripple_mp3.wasm', () => {
  const mp3wasm = readFileSync(new URL('../ripple_mp3.wasm', import.meta.url));
  const n = 48000;
  const l = new Float32Array(n), r = new Float32Array(n);
  for (let i = 0; i < n; i++) { l[i] = 0.5 * Math.sin(i * 0.05); r[i] = 0.3 * Math.sin(i * 0.07); }
  const out = encode(l, r, { kind: 'mp3', bits: 320 }, mp3wasm);
  assert.equal(out.ext, 'mp3');
  assert.ok(out.bytes.length > 35000 && out.bytes.length < 45000, `${out.bytes.length} bytes`);
  // Starts with an MPEG frame sync (the Info tag frame).
  assert.equal(out.bytes[0], 0xff);
  assert.equal(out.bytes[1] & 0xe0, 0xe0);
});

test('the export runs the effects: a send to the delay echoes on the song tempo', async () => {
  const { eqOf, compOf, returnsOf } = await import('../../../core/lite.js');
  const returns = returnsOf({ returns: [{}, { delay: { beats: 0.5, feedback: 0, pingPong: false, tone: 20000 } }] });
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, sends: [0, 1], eq: eqOf(null), comp: compOf(null) }],
    samples: [flat(100, 0.5)],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: 100, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 1, returns, tempo: { bpm: 120, beats: 4, offset: 0 }, start: 0, end: 20000,
  };
  const { left } = render(wasm, job);
  // The dry hit, then its echo half a beat (12 000 frames at 120 bpm) later: through the track's
  // and then the return's centre pan, -3 dB twice.
  assert.ok(Math.abs(left[50] - 0.5 * Math.SQRT1_2) < 1e-5, `dry ${left[50]}`);
  assert.equal(left[11_000], 0);
  assert.ok(Math.abs(left[12_050] - 0.25) < 1e-3, `echo ${left[12_050]}`);
});

test('the export renders every return as it plays: pre-fader sends, chains, returns feeding returns', async () => {
  const { eqOf, compOf, returnsOf } = await import('../../../core/lite.js');
  // Return C passes its sends through untouched (no devices) and sends before its fader to E,
  // which does the same; C itself is silent. The track is silent too, sending before its fader.
  const returns = returnsOf({ returns: [{}, {}, { chain: [], gain: 0, sends: [0, 0, 0, 0, 1], sendsPre: [false, false, false, false, true] }, { chain: [] }, { chain: [], pan: -1 }] });
  const job = {
    tracks: [{ lane: 0, gain: 0, pan: 0, mute: false, solo: false, sends: [0, 0, 1], sendsPre: [false, false, true], eq: eqOf(null), comp: compOf(null) }],
    samples: [flat(100, 0.5)],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: 100, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 1, returns, start: 0, end: 200,
  };
  const { left, right } = render(wasm, job);
  assert.ok(Math.abs(left[50] - 0.5) < 1e-6, `through C into E: ${left[50]}`);
  assert.equal(right[50], 0, 'E is panned hard left');
  assert.equal(left[150], 0);
});

test('the export plays MIDI clips through the synth', async () => {
  const { synthOf } = await import('../../../core/lite.js');
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, instrument: synthOf({ gain: 0 }) }],
    samples: [], clips: [],
    midi: [{ track: 0, start: 4800, len: 24000, notes: [[0, 9600, 57, 0.8]] }],
    master: 1, start: 0, end: 48000,
  };
  const { left } = render(wasm, job);
  const peak = (a, b) => left.subarray(a, b).reduce((m, x) => Math.max(m, Math.abs(x)), 0);
  assert.equal(peak(0, 4800), 0, 'silent before the clip');
  assert.ok(peak(5000, 14000) > 0.05, 'the note');
  assert.ok(peak(40000, 48000) < 1e-3, 'released');
});

test('the export follows automation', () => {
  const job = {
    tracks: [{ lane: 0, gain: 0.25, pan: -1, mute: false, solo: false }],
    samples: [flat(48000, 1)],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: 48000, gain: 1, fadeIn: 0, fadeOut: 0 }],
    automation: [{ track: 0, param: 0, points: [[0, 0], [24000, 1]] }],
    master: 1, start: 0, end: 30000,
  };
  const { left } = render(wasm, job);
  assert.ok(Math.abs(left[12000] - 0.5) < 1e-3, `half way up: ${left[12000]}`);
  assert.ok(Math.abs(left[28000] - 1) < 1e-6, `then full, not the fader's 0.25: ${left[28000]}`);
});

test('the export goes through the master chain: the limiter holds its ceiling', async () => {
  const { masterOf } = await import('../../../core/lite.js');
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false }],
    samples: [flat(48000, 0.9)],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: 48000, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 1, masterFx: masterOf({ master: { limiter: { on: true, gain: 6, ceiling: -3 } } }), start: 0, end: 24000,
  };
  const { left } = render(wasm, job);
  const ceiling = 10 ** (-3 / 20);
  assert.ok(left.every((x) => Math.abs(x) <= ceiling + 1e-6), 'never over the ceiling');
  assert.ok(Math.abs(left[20000] - ceiling) < 1e-3, `held at the ceiling: ${left[20000]}`);
});

test('a LUFS target drives the limiter until the song measures it, true peak under -1 dBTP', async () => {
  const { masterOf } = await import('../../../core/lite.js');
  // Four seconds of a quiet tone: about -26 LUFS as mixed.
  const n = 4 * 48000;
  const tone = new Float32Array(n).map((_, i) => 0.05 * Math.sin((2 * Math.PI * 440 * i) / 48000));
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false }],
    samples: [{ left: tone, right: tone }],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: n, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 1, masterFx: masterOf(null), start: 0, end: n,
  };
  const before = analyse(wasm, ...Object.values(render(wasm, job)));
  assert.ok(before.lufs < -20, `quiet to start: ${before.lufs}`);
  const out = renderTo(wasm, job, { kind: 'lufs', lufs: -14, truePeak: -1 });
  assert.ok(Math.abs(out.lufs + 14) < 0.3, `reached -14 LUFS: ${out.lufs} in ${out.passes} passes`);
  assert.ok(20 * Math.log10(out.truePeak) <= -0.95, `true peak ${20 * Math.log10(out.truePeak)} dBTP`);
  const asMixed = renderTo(wasm, job, { kind: 'none' });
  assert.ok(Math.abs(asMixed.lufs - before.lufs) < 1e-3);
  // Through another renderer that answers later (the desktop engine): the same passes.
  let renders = 0;
  const later = await toTarget((masterFx, p, gain) => { renders++; return new Promise((ok) => setTimeout(() => ok(render(wasm, { ...job, masterFx, master: gain ?? job.master })), 1)); }, wasm, job.masterFx, { kind: 'lufs', lufs: -14, truePeak: -1 });
  assert.equal(later.passes, out.passes);
  assert.ok(out.passes > 1, 'took more than one pass');
  assert.equal(renders, 1, 'the song is rendered once, whatever the passes');
  assert.ok(Math.abs(later.lufs - out.lufs) < 1e-6);

  // The desktop engine's way: the render is kept there, passes come back as measures only,
  // the chosen one is kept in place and fetched once. A stand-in link does it with the wasm.
  const calls = [];
  let kept = null;
  const chainFx = (chain) => ({ fx: chain.findLast((m) => m.type === 'masterfx'), gain: chain.findLast((m) => m.type === 'master')?.gain ?? 1 });
  const link = {
    async renderKeep(messages, start, frames) {
      calls.push('render');
      const { fx, gain } = chainFx(messages);
      kept = render(wasm, { ...job, masterFx: fx, master: gain, start, end: start + frames });
      return frames;
    },
    async masterPass({ chain = [], keep = false, normalize: norm = false }) {
      calls.push(keep ? 'keep' : norm ? 'normalize' : chain.length ? 'measure' : 'as is');
      let o = kept;
      if (chain.length) { const { fx, gain } = chainFx(chain); o = masterPass(wasm, kept, fx, gain); }
      if (norm) { o = { left: kept.left.slice(), right: kept.right.slice() }; normalize(o.left, o.right); }
      if (keep || norm) kept = { left: o.left, right: o.right };
      return { ...analyse(wasm, o.left, o.right), peak: peakOf(o.left, o.right) };
    },
    async rendered() { calls.push('fetch'); return { ...kept, buffer: null }; },
  };
  const native = await toTargetNative(link, [], job, { kind: 'lufs', lufs: -14, truePeak: -1 });
  assert.equal(native.passes, out.passes);
  assert.ok(Math.abs(native.lufs - out.lufs) < 1e-6);
  assert.deepEqual(calls, ['render', ...Array(out.passes).fill('measure').map((x, i) => (i === 4 ? 'keep' : x)), ...(out.passes < 5 ? ['keep'] : []), 'fetch']);
  assert.ok(Math.abs(analyse(wasm, native.left, native.right).lufs - out.lufs) < 1e-6, 'what is fetched is the chosen pass');
  calls.length = 0;
  const peaked = await toTargetNative(link, [], job, { kind: 'peak' });
  assert.deepEqual(calls, ['render', 'normalize', 'fetch']);
  assert.ok(Math.abs(20 * Math.log10(peaked.peak) + 0.3) < 1e-3);
});

test('the master chain on a pre-master render matches a full render', async () => {
  const { masterOf } = await import('../../../core/lite.js');
  const n = 48000;
  const tone = new Float32Array(n).map((_, i) => 0.6 * Math.sin((2 * Math.PI * 220 * i) / 48000));
  const masterFx = masterOf({ master: { comp: { on: true, threshold: -20 }, limiter: { on: true, gain: 6, ceiling: -2 } } });
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false }],
    samples: [{ left: tone, right: tone }],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: n, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 0.8, masterFx, start: 0, end: n,
  };
  const full = render(wasm, job);
  const pre = render(wasm, { ...job, masterFx: masterOff(masterFx), master: 1 });
  const out = masterPass(wasm, pre, masterFx, 0.8);
  let worst = 0;
  for (let i = 0; i < n; i++) worst = Math.max(worst, Math.abs(full.left[i] - out.left[i]), Math.abs(full.right[i] - out.right[i]));
  assert.ok(worst < 1e-5, `differs by ${worst}`);
  assert.ok(Math.abs(analyse(wasm, full.left, full.right).lufs - out.lufs) < 1e-3);
});

test('the master is one lane everywhere', async () => {
  const { MASTER_LANE } = await import('../../../core/lite.js');
  assert.equal(MASTER, MASTER_LANE);
  assert.equal(MASTER_TRACK, MASTER_LANE);
});

test('the master\'s automation (fader and devices by slot) plays in a pass over a pre-master render', async () => {
  const L = await import('../../../core/lite.js');
  const n = 48000;
  const masterFx = L.masterOf({ master: { devices: [{ id: 'utility', kind: 'utility', on: true, gain: 0 }] } });
  const util = L.unitParam(0, 'utility', 'gain');
  const fx = {
    ...masterFx,
    slots: [['utility', 0]],
    auto: [{ param: 0, points: [[0, 0.5, 0], [n, 1, 0]] }, { param: util, points: [[0, -24, 0], [n, 0, 0]] }],
    autoAt: 12000,
  };
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false }],
    samples: [flat(n, 0.5)],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: n, gain: 1, fadeIn: 0, fadeOut: 0 }],
    master: 1, masterFx: fx, start: 12000, end: 36000,
  };
  const full = render(wasm, job);
  // At 24000 (12000 into the render): the fader at 0.75, the Utility at -12 dB (the track's
  // centre pan is -3 dB).
  const want = 0.5 * Math.SQRT1_2 * 0.75 * 10 ** (-12 / 20);
  assert.ok(Math.abs(full.left[12000] - want) < 0.01, `automated: ${full.left[12000]} vs ${want}`);
  const pre = render(wasm, { ...job, masterFx: masterOff(fx), master: 1 });
  assert.ok(Math.abs(pre.left[12000] - 0.5 * Math.SQRT1_2) < 1e-4, `none before the master: ${pre.left[12000]}`);
  const out = masterPass(wasm, pre, fx, 1);
  for (const i of [100, 6000, 12000, 23000]) assert.ok(Math.abs(full.left[i] - out.left[i]) < 0.01, `frame ${i}: ${full.left[i]} vs ${out.left[i]}`);
  // Cut where the render starts: the value there, then the rest.
  assert.deepEqual(masterAutoAt({ auto: [{ param: 0, points: [[0, 0, 0], [100, 1, 0], [300, 0, 0.5]] }] }, 50), [{ param: 0, points: [[0, 0.5, 0], [50, 1, 0], [250, 0, 0.5]] }]);
  assert.deepEqual(masterAutoAt({ auto: [{ param: 0, points: [[0, 0.2, 0]] }] }, 50), [{ param: 0, points: [[0, 0.2, 0]] }]);
});

test('the export plays a Drum Rack and a Sampler from their samples', async () => {
  const { synthOf, padOf, samplerOf } = await import('../../../core/lite.js');
  const hit = flat(2400, 0.5);
  const job = {
    tracks: [
      { lane: 0, gain: 1, pan: -1, mute: false, solo: false, instrument: synthOf(null), instrumentKind: 'drums' },
      { lane: 1, gain: 1, pan: 1, mute: false, solo: false, instrument: synthOf(null), instrumentKind: 'sampler' },
    ],
    samples: [hit], clips: [],
    pads: [{ track: 0, pad: 2, sample: 0, settings: padOf({ velocity: 0 }) }],
    samplers: [{ track: 1, sample: 0, settings: samplerOf({ velocity: 0, oneShot: true }) }],
    midi: [
      { track: 0, start: 4800, len: 24000, notes: [[0, 100, 38, 1], [9600, 100, 36, 1]] },
      { track: 1, start: 24000, len: 24000, notes: [[0, 100, 60, 1]] },
    ],
    master: 1, start: 0, end: 48000,
  };
  const { left, right } = render(wasm, job);
  const peak = (x, a, b) => x.subarray(a, b).reduce((m, v) => Math.max(m, Math.abs(v)), 0);
  assert.equal(peak(left, 0, 4800), 0, 'silent before the hit');
  assert.ok(peak(left, 4900, 7000) > 0.3, 'pad 2 (note 38), one-shot past its note');
  assert.ok(peak(left, 7300, 14000) < 1e-6, 'it ended with its sample; pad 0 is empty');
  assert.ok(peak(right, 24100, 26000) > 0.3, 'the sampler');
});

test('the export plays the Granulator from its sample, and is silent without one', async () => {
  const { synthOf, granulatorOf } = await import('../../../core/lite.js');
  const n = 48000;
  const tone = { left: new Float32Array(n), right: new Float32Array(n) };
  for (let i = 0; i < n; i++) tone.left[i] = tone.right[i] = 0.5 * Math.sin((2 * Math.PI * 220 * i) / 48000);
  const settings = granulatorOf({ density: 40, size: 100, amp: { attack: 1 }, gain: 0 });
  const job = {
    tracks: [0, 1].map((lane) => ({ lane, gain: 1, pan: lane ? 1 : -1, mute: false, solo: false, instrument: synthOf(null), instrumentKind: 'granulator' })),
    instruments: [
      { track: 0, synth: synthOf(null), kind: 'granulator', settings, sample: 0 },
      { track: 1, synth: synthOf(null), kind: 'granulator', settings },
    ],
    samples: [tone], clips: [],
    midi: [0, 1].map((track) => ({ track, start: 4800, len: 24000, notes: [[0, 24000, 60, 1]] })),
    master: 1, start: 0, end: 48000,
  };
  const { left, right } = render(wasm, job);
  const peak = (x, a, b) => x.subarray(a, b).reduce((m, v) => Math.max(m, Math.abs(v)), 0);
  assert.equal(peak(left, 0, 4800), 0, 'silent before the note');
  assert.ok(peak(left, 9600, 28000) > 0.05, `grains while the note is held (${peak(left, 9600, 28000)})`);
  assert.ok(peak(right, 0, 48000) < 1e-6, 'no sample, no sound');
});
