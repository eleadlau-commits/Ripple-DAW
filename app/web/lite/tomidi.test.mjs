// node --test app/web/lite/tomidi.test.mjs
// Convert Melody and Convert Drums to MIDI on audio made here with known notes and hits.
import test from 'node:test';
import assert from 'node:assert/strict';
import { melodyToNotes, drumsToNotes, KICK, SNARE, HAT } from './tomidi.js';
import { SOUNDS } from './kit.js';

const RATE = 48000;
// A sung-ish tone: a fundamental with a few harmonics, a little vibrato, soft edges.
function tone(out, at, dur, midi, amp = 0.4) {
  const f = 440 * 2 ** ((midi - 69) / 12);
  const a = Math.round(at * RATE), n = Math.round(dur * RATE);
  let ph = 0;
  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    ph += (2 * Math.PI * f * (1 + 0.003 * Math.sin(2 * Math.PI * 5 * t))) / RATE;
    const e = Math.min(1, t / 0.01, (dur - t) / 0.02);
    out[a + i] += amp * e * (Math.sin(ph) + 0.5 * Math.sin(2 * ph) + 0.25 * Math.sin(3 * ph));
  }
}

test('a melody comes back as its notes, in time', () => {
  const x = new Float32Array(RATE * 4);
  const want = [[0.2, 0.4, 57], [0.7, 0.3, 60], [1.1, 0.5, 64], [1.7, 0.25, 62], [2.0, 0.6, 67], [2.8, 0.3, 45], [3.2, 0.5, 76]];
  for (const [t, d, p] of want) tone(x, t, d, p);
  const got = melodyToNotes(x);
  assert.deepEqual(got.map((n) => n.p), want.map((w) => w[2]));
  got.forEach((n, i) => {
    assert.ok(Math.abs(n.t - want[i][0]) < 0.04, `note ${i} starts at ${n.t}`);
    assert.ok(Math.abs(n.d - want[i][1]) < 0.08, `note ${i} lasts ${n.d}`);
    assert.ok(n.v >= 1 && n.v <= 127);
  });
});

test('a repeated note with a new attack is two notes; silence is none', () => {
  const x = new Float32Array(RATE * 2);
  tone(x, 0.2, 0.4, 62, 0.1);
  tone(x, 0.6, 0.4, 62, 0.5); // played again, louder, straight after
  assert.deepEqual(melodyToNotes(x).map((n) => n.p), [62, 62]);
  assert.deepEqual(melodyToNotes(new Float32Array(RATE)), []);
});

test('a drum loop comes back as kick, snare and hi-hat hits', () => {
  const bpm = 120, step = 60 / bpm / 4;
  const pattern = { kick: [0, 6, 8, 16, 22, 24], snare: [4, 12, 20, 28], hatClosed: [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30] };
  const x = new Float32Array(Math.round(RATE * (32 * step + 0.5)));
  const level = { kick: 0.9, snare: 0.7, hatClosed: 0.35 };
  for (const [k, steps] of Object.entries(pattern)) {
    const s = SOUNDS[k]();
    for (const at of steps) { const o = Math.round((0.1 + at * step) * RATE); for (let i = 0; i < s.length && o + i < x.length; i++) x[o + i] += s[i] * level[k]; }
  }
  const got = drumsToNotes(x);
  const pad = { kick: KICK, snare: SNARE, hatClosed: HAT };
  for (const [k, steps] of Object.entries(pattern)) {
    const hits = got.filter((n) => n.p === pad[k]).map((n) => n.t);
    const want = steps.map((s) => 0.1 + s * step);
    const found = want.filter((t) => hits.some((h) => Math.abs(h - t) < 0.02));
    const extra = hits.filter((h) => !want.some((t) => Math.abs(h - t) < 0.02));
    assert.ok(found.length >= want.length - 1, `${k}: found ${found.length} of ${want.length}`);
    assert.ok(extra.length <= 1, `${k}: ${extra.length} extra hits (${extra.map((t) => t.toFixed(3))})`);
  }
});

// A loop of the kit's sounds: { sound: [sixteenth steps] } at 120 bpm, from 0.1 s.
function loop(pattern, level = { kick: 0.9, snare: 0.7, hatClosed: 0.35 }) {
  const step = 60 / 120 / 4;
  const x = new Float32Array(Math.round(RATE * (32 * step + 0.5)));
  for (const [k, steps] of Object.entries(pattern)) {
    const s = SOUNDS[k]();
    for (const at of steps) { const o = Math.round((0.1 + at * step) * RATE); for (let i = 0; i < s.length && o + i < x.length; i++) x[o + i] += s[i] * level[k]; }
  }
  return x;
}

test('a kick alone comes back as kicks only: no snares or hats on its leakage (M20 bug 5)', () => {
  const kicks = [0, 6, 8, 16, 22, 24, 27];
  const got = drumsToNotes(loop({ kick: kicks }));
  assert.deepEqual([...new Set(got.map((n) => n.p))], [KICK]);
  assert.equal(got.length, kicks.length);
});

test('a band too quiet against the loudest finds nothing, on each band', () => {
  assert.deepEqual([...new Set(drumsToNotes(loop({ hatClosed: [0, 2, 4, 6, 8, 10, 12, 14] })).map((n) => n.p))], [HAT]);
  const kh = drumsToNotes(loop({ kick: [0, 8, 16, 24], hatClosed: [2, 6, 10, 14, 18, 22, 26, 30] }));
  assert.equal(kh.filter((n) => n.p === SNARE).length, 0, 'no snares under a kick and hats');
  assert.equal(kh.filter((n) => n.p === KICK).length, 4);
  assert.equal(kh.filter((n) => n.p === HAT).length, 8);
  const sn = drumsToNotes(loop({ snare: [4, 12, 20, 28] }));
  assert.equal(sn.filter((n) => n.p === KICK).length, 0, 'no kicks under a snare alone');
  assert.equal(sn.filter((n) => n.p === SNARE).length, 4);
  assert.deepEqual(drumsToNotes(new Float32Array(RATE)), []);
});

// The demo song's Kick (core/samples/demo.briktion: 11.025 kHz 16-bit WAV), at 48 kHz.
async function demoKick() {
  const fs = await import('node:fs');
  const { resample } = await import('./spectral.js');
  const song = JSON.parse(fs.readFileSync(new URL('../../../core/samples/demo.briktion', import.meta.url), 'utf8'));
  const b = Buffer.from(song.files['m-kick'].data, 'base64');
  assert.equal(b.toString('ascii', 0, 4), 'RIFF');
  const rate = b.readUInt32LE(24), n = b.readUInt32LE(40) / 2;
  const x = new Float32Array(n);
  for (let i = 0; i < n; i++) x[i] = b.readInt16LE(44 + 2 * i) / 32768;
  return resample(x, rate, RATE);
}

test("the demo's Kick comes back as kicks only (M21 referee bug 2: 8 kicks and 7 snares)", async () => {
  const got = drumsToNotes(await demoKick());
  assert.deepEqual([...new Set(got.map((n) => n.p))], [KICK]);
  assert.equal(got.length, 8);
});

test('a snare on the same step as a louder kick is still found above the kick\'s leakage', () => {
  const got = drumsToNotes(loop({ kick: [0, 4, 8, 12, 16, 22], snare: [4, 12, 20, 28] }, { kick: 1, snare: 0.7, hatClosed: 0 }));
  const sn = got.filter((n) => n.p === SNARE).map((n) => n.t);
  const want = [4, 12, 20, 28].map((s) => 0.1 + s * 0.125);
  assert.ok(want.every((t) => sn.some((h) => Math.abs(h - t) < 0.02)), `snares: ${sn.map((t) => t.toFixed(3))}`);
  assert.equal(sn.length, 4, 'no snares on the kicks alone');
  assert.equal(got.filter((n) => n.p === KICK).length, 6);
});
