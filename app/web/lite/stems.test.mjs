// node --test app/web/lite/stems.test.mjs (build the wasm first: scripts/build-web.sh)
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render } from './render.js';
import { renderStems, stemList, stemName, soloJob, soloMessages } from './stems.js';
import { zip, unzip } from './zip.js';
import { RETURN_LANE } from '../../../core/lite.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
const noise = (n, seed) => {
  const l = new Float32Array(n), r = new Float32Array(n);
  let s = seed;
  for (let i = 0; i < n; i++) { s = (s * 1664525 + 1013904223) >>> 0; l[i] = (s / 2 ** 32 - 0.5) * 0.4; r[i] = l[i] * 0.6; }
  return { left: l, right: r };
};

// Three tracks: 1 and 2 into group 0, track 3 to the master with a send to return A (a reverb);
// the master's chain off.
const job = () => ({
  tracks: [
    { lane: 0, gain: 0.8, pan: 0, mute: false, solo: false },
    { lane: 1, gain: 1, pan: -0.3, mute: false, solo: false, output: 0 },
    { lane: 2, gain: 0.5, pan: 0.4, mute: false, solo: true, output: 0 },
    { lane: 3, gain: 0.7, pan: 0, mute: false, solo: false, sends: [0.5, 0] },
  ],
  samples: [noise(30000, 1), noise(30000, 2)],
  clips: [
    { track: 1, sample: 0, start: 0, offset: 0, len: 30000, gain: 1, fadeIn: 0, fadeOut: 0 },
    { track: 2, sample: 1, start: 4000, offset: 0, len: 20000, gain: 1, fadeIn: 100, fadeOut: 100 },
    { track: 3, sample: 1, start: 0, offset: 0, len: 30000, gain: 1, fadeIn: 0, fadeOut: 0 },
  ],
  returns: [{ gain: 1, pan: 0, mute: false, solo: false, chain: ['reverb'], reverb: { on: true, size: 0.5, damp: 0.5, width: 1, predelay: 0, mix: 1 } }],
  master: 1, start: 0, end: 36000,
});

const routed = (j) => { for (const t of j.tracks) if (t.output != null) t.output = t.output; return j; };

test('stems in one pass add up to the master when its chain is off', () => {
  const j = routed(job());
  const { stems, master } = renderStems(wasm, j, [0, 1, 2, 3, RETURN_LANE], { master: true });
  assert.equal(stems.length, 5);
  // The group, track 3 and the return reach the master.
  let worst = 0, level = 0;
  for (let i = 0; i < master.left.length; i++) {
    const sum = stems[0].left[i] + stems[3].left[i] + stems[4].left[i];
    worst = Math.max(worst, Math.abs(sum - master.left[i]));
    level = Math.max(level, Math.abs(master.left[i]));
  }
  assert.ok(level > 0.05, `the master sounds: ${level}`);
  assert.ok(worst < 1e-4, `stems add up: ${worst}`);
  // Solo is left out of stems: track 1 sounds though track 2 was soloed.
  assert.ok(stems[1].left.some((x) => Math.abs(x) > 0.01));
  // Track 2's stem is silent before its clip.
  assert.ok(stems[2].left.slice(0, 4000).every((x) => x === 0));
  // The return is silent without the send.
  const dry = job(); dry.tracks[3].sends = [0, 0];
  const quiet = renderStems(wasm, dry, [RETURN_LANE]).stems[0];
  assert.ok(quiet.left.every((x) => Math.abs(x) < 1e-6));
});

test('stems with the return and master effects are each a soloed render', () => {
  const j = job();
  const { stems } = renderStems(wasm, j, [3], { withFx: true, normalise: true });
  const alone = render(wasm, soloJob(j, 3));
  // Normalised: the same render scaled to -0.3 dBFS.
  let peak = 0;
  for (let i = 0; i < alone.left.length; i++) peak = Math.max(peak, Math.abs(alone.left[i]), Math.abs(alone.right[i]));
  const g = 10 ** (-0.3 / 20) / peak;
  assert.ok(Math.abs(stems[0].left[5000] - alone.left[5000] * g) < 1e-5);
  // It has the reverb's tail after the clip ends at 30000.
  assert.ok(stems[0].left.slice(31000, 36000).some((x) => Math.abs(x) > 1e-4), 'the return is in it');
});

test('which tracks a choice exports, and their names', () => {
  const tracks = [
    { lane: 0, name: 'Drums', group: true },
    { lane: 1, name: 'Kick', output: 0 },
    { lane: 2, name: 'Bass' },
    { lane: 3, name: 'Empty' },
  ];
  const returns = [{ name: 'Reverb' }, { name: 'Delay' }];
  tracks[2].sends = [0.3, 0];
  const all = stemList(tracks, returns, [1, 2], 'all');
  assert.deepEqual(all.map((s) => s.name), ['Drums', 'Kick', 'Bass', 'A Reverb']);
  assert.deepEqual(all.map((s) => s.kind), ['group', 'track', 'track', 'return']);
  assert.deepEqual(stemList(tracks, returns, [1, 2], 'selected', new Set([2, 3])).map((s) => s.lane), [2, 3]);
  assert.deepEqual(stemList(tracks, returns, [], 'track:2').map((s) => s.name), ['Bass']);
  assert.deepEqual(stemList(tracks, returns, [], `track:${RETURN_LANE + 1}`).map((s) => s.name), ['B Delay']);
  assert.deepEqual(stemList(tracks, returns, [1], 'master'), []);
  const d = new Date(2026, 11, 11);
  assert.equal(stemName('{song} - {n} {track}', { song: 'My: Song', track: 'Bass/Gtr', n: 3, date: d }, 'flac'), 'My Song - 03 Bass Gtr.flac');
  assert.equal(stemName('{range} {date}', { range: 'Loop', date: d }), 'Loop 2026-12-11.wav');
  assert.equal(stemName('', {}), 'Untitled Master.wav');
  assert.equal(stemName('???', {}), 'Untitled.wav');
});

test('desktop stems with effects solo one lane in the song\'s messages', () => {
  const msgs = [{ type: 'gain', track: 0, gain: 1 }, { type: 'solo', track: 0, on: true }, { type: 'solo', track: 1, on: false }];
  assert.deepEqual(soloMessages(msgs, 1), [{ type: 'gain', track: 0, gain: 1 }, { type: 'solo', track: 1, on: true }]);
  assert.deepEqual(soloMessages(msgs), [{ type: 'gain', track: 0, gain: 1 }]);
});

test('a zip holds every stem, names kept apart', () => {
  const files = [{ name: 'a.wav', bytes: new Uint8Array([1, 2]) }, { name: 'A.wav', bytes: new Uint8Array([3]) }];
  const back = unzip(zip(files));
  assert.deepEqual(back.map((f) => f.name), ['a.wav', 'A 2.wav']);
  assert.deepEqual([...back[1].bytes], [3]);
});

test('a clip\'s gain envelope and equal-power fades render', () => {
  const flat = { left: new Float32Array(48000).fill(0.5), right: new Float32Array(48000).fill(0.5) };
  const j = {
    tracks: [{ lane: 0, gain: 1, pan: -1, mute: false, solo: false }],
    samples: [flat],
    clips: [{ track: 0, sample: 0, start: 0, offset: 0, len: 48000, gain: 1, fadeIn: 0, fadeOut: 4800, powerOut: true, gainEnv: [[0, 1], [24000, 0], [24001, 1]], panEnv: [[0, 0], [30000, 1]] }],
    master: 1, start: 0, end: 48000,
  };
  const { left, right } = render(wasm, j);
  // Half way down, and panned 0.4 right (a balance: the left side at 0.6).
  assert.ok(Math.abs(left[12000] - 0.25 * 0.6) < 1e-3, `half way down: ${left[12000]}`);
  assert.ok(Math.abs(left[23999]) < 1e-3);
  // Pan right from 30000 on: the left side silent (a balance).
  assert.ok(Math.abs(left[36000]) < 1e-6 && right[36000] === 0, 'track panned hard left');
  // The equal-power fade-out: half way through it, sin(pi/4) of the level.
  const j2 = { ...j, tracks: [{ lane: 0, gain: 1, pan: -1, mute: false, solo: false }], clips: [{ ...j.clips[0], gainEnv: null, panEnv: null }] };
  const out = render(wasm, j2);
  assert.ok(Math.abs(out.left[48000 - 2400] - 0.5 * Math.SQRT1_2) < 1e-3, `${out.left[45600]}`);
});
