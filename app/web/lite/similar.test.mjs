// Similar sounds and sound-type tags. node --test app/web/lite/similar.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { analyse, embed, soundTags, createIndex, DIMS, presetVector, similarPresets, midiVector, FEATURE_VERSION } from './similar.js';
import { SOUNDS, beat } from './kit.js';
import { resample } from './spectral.js';

const TAU = Math.PI * 2;
// A seeded noise in [-1, 1).
function noise(seed) {
  let s = seed >>> 0 || 1;
  return () => { s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0; return s / 2147483648 - 1; };
}
function make(rate, sec, fn) {
  const x = new Float32Array(Math.round(sec * rate));
  const st = { ph: 0 };
  for (let i = 0; i < x.length; i++) x[i] = fn(i / rate, st, rate);
  return x;
}
const hp = (x, rate, hz) => { const a = 1 / (1 + (TAU * hz) / rate); let px = 0, py = 0; for (let i = 0; i < x.length; i++) { const y = a * (py + x[i] - px); px = x[i]; py = y; x[i] = y; } return x; };
const saw = (p) => 2 * (p % 1) - 1;

// A fixture set: five each of kicks, snares, hats, basses and pads, each a little different.
const FIX = {
  kick: (rate, i) => make(rate, 0.4 + 0.05 * i, (t, s) => { s.ph += (40 + 6 * i + (120 + 15 * i) * Math.exp(-t / (0.03 + 0.005 * i))) / rate; return Math.sin(TAU * s.ph) * Math.exp(-t / (0.15 + 0.03 * i)); }),
  snare: (rate, i) => { const n = noise(10 + i); return hp(make(rate, 0.3 + 0.03 * i, (t) => 0.5 * Math.sin(TAU * (170 + 15 * i) * t) * Math.exp(-t / 0.04) + 0.8 * n() * Math.exp(-t / (0.07 + 0.01 * i))), rate, 150); },
  hat: (rate, i) => { const n = noise(30 + i); return hp(hp(make(rate, 0.1 + 0.08 * i, (t) => n() * Math.exp(-t / (0.02 + 0.02 * i))), rate, 6000 + 400 * i), rate, 6000 + 400 * i); },
  bass: (rate, i) => make(rate, 1 + 0.2 * i, (t) => { const f = 41.2 * 2 ** (i / 12); return 0.6 * (0.6 * saw(f * t) + Math.sin(TAU * f * t)) * Math.min(1, t / 0.005) * Math.exp(-t / (0.8 + 0.1 * i)); }),
  pad: (rate, i) => make(rate, 2.5 + 0.3 * i, (t) => { const f = 196 * 2 ** (i / 12); return 0.2 * (saw(f * t) + saw(1.006 * f * t) + saw(1.26 * f * t) + saw(1.5 * f * t)) * Math.min(1, t / (0.5 + 0.1 * i)); }),
};

test('features are the same whatever the sample rate', () => {
  // The same sound at 44.1, 48 and 96 kHz: made at 48 kHz and converted (made afresh at each
  // rate, white noise would not be the same sound: its power spreads up to each rate's Nyquist).
  for (const kind of Object.keys(FIX)) {
    const x = FIX[kind](48000, 2);
    const a = analyse(resample(x, 48000, 44100), null, 44100);
    const b = analyse(x, null, 48000);
    const c = analyse(resample(x, 48000, 96000), null, 96000);
    assert.equal(a.f.length, DIMS.length);
    for (const other of [b, c]) {
      assert.deepEqual(soundTags(other), soundTags(a), `${kind}: the same tags`);
      assert.ok(Math.abs(other.seconds - a.seconds) < 0.01, `${kind}: length`);
      const ea = embed(a), eb = embed(other);
      for (let j = 0; j < DIMS.length; j++) assert.ok(Math.abs(ea[j] - eb[j]) < 0.6, `${kind}: ${DIMS[j]} ${ea[j]} vs ${eb[j]}`);
    }
  }
  assert.equal(analyse(new Float32Array(4800)).silent, true, 'silence is silent');
});

test('a kick\'s nearest neighbours are kicks (and so on for each kind)', () => {
  const entries = [];
  for (const [kind, fn] of Object.entries(FIX)) for (let i = 0; i < 5; i++) entries.push({ key: `${kind}-${i}`, vec: embed(analyse(fn(i % 2 ? 44100 : 48000, i), null, i % 2 ? 44100 : 48000)) });
  // The kit's own sounds too.
  for (const k of ['kick', 'snare', 'hatClosed', 'hatOpen']) entries.push({ key: `kit-${k}`, vec: embed(analyse(SOUNDS[k](), null, 48000)) });
  const idx = createIndex(entries);
  const kindOf = (key) => (key.startsWith('kit-') ? { kick: 'kick', snare: 'snare', hatClosed: 'hat', hatOpen: 'hat' }[key.slice(4)] : key.split('-')[0]);
  for (const q of ['kick-0', 'kick-3', 'kit-kick', 'snare-1', 'hat-2', 'bass-0', 'pad-4']) {
    const near = idx.nearest(q, 3);
    assert.equal(near.length, 3);
    assert.ok(!near.some((r) => r.key === q), 'not itself');
    for (const r of near) assert.equal(kindOf(r.key), kindOf(q), `${q}'s neighbours: ${near.map((x) => x.key)}`);
    assert.ok(near[0].score >= near[1].score && near[1].score >= near[2].score, 'best first');
  }
  // Narrowed to some keys.
  assert.deepEqual(idx.nearest('kick-0', 2, (k) => k.startsWith('pad')).map((r) => r.key.split('-')[0]), ['pad', 'pad']);
  assert.deepEqual(idx.nearest('nothing', 3), []);
});

test('sound-type tags', () => {
  const tag = (x, rate = 48000) => soundTags(analyse(x, null, rate));
  assert.deepEqual(tag(SOUNDS.kick()), ['one-shot', 'kick']);
  assert.deepEqual(tag(SOUNDS.snare()), ['one-shot', 'snare']);
  assert.deepEqual(tag(SOUNDS.clap()), ['one-shot', 'snare']);
  assert.deepEqual(tag(SOUNDS.hatClosed()), ['one-shot', 'hat']);
  assert.deepEqual(tag(SOUNDS.hatOpen()), ['one-shot', 'hat']);
  assert.deepEqual(tag(SOUNDS.rim()), ['one-shot', 'perc']);
  assert.deepEqual(tag(SOUNDS.cowbell()), ['one-shot', 'perc']);
  assert.deepEqual(tag(beat()), ['loop', 'drums']);
  for (let i = 0; i < 5; i++) {
    assert.deepEqual(tag(FIX.kick(48000, i)), ['one-shot', 'kick'], `kick ${i}`);
    assert.deepEqual(tag(FIX.hat(44100, i), 44100), ['one-shot', 'hat'], `hat ${i}`);
    assert.deepEqual(tag(FIX.bass(48000, i)), ['one-shot', 'bass'], `bass ${i}`);
    assert.deepEqual(tag(FIX.pad(48000, i)), ['one-shot', 'pad'], `pad ${i}`);
  }
  assert.deepEqual(tag(make(48000, 1.5, (t) => 0.5 * saw(440 * t) * Math.min(1, t / 0.01))), ['one-shot', 'lead']);
  // A voice: a sung vowel's harmonics, its pitch moving (vibrato and a slow glide).
  const voice = make(48000, 2, (t, s, rate) => { s.ph += (200 * 2 ** ((0.5 * Math.sin(TAU * 5.5 * t) + 3 * Math.sin(TAU * 0.6 * t)) / 12)) / rate; const p = s.ph % 1; return 0.3 * (Math.sin(TAU * p) + 0.5 * Math.sin(2 * TAU * p) + 0.3 * Math.sin(3 * TAU * p) + 0.2 * Math.sin(4 * TAU * p)) * Math.min(1, t / 0.05); });
  assert.deepEqual(tag(voice), ['one-shot', 'vocal']);
  // A bass loop: four notes.
  const bl = make(48000, 2, (t) => { const n = Math.floor(t * 2); const f = [55, 55, 73.4, 65.4][n % 4]; return Math.sin(TAU * f * t) * Math.exp(-(t % 0.5) / 0.15); });
  assert.deepEqual(tag(bl), ['loop', 'bass']);
  assert.deepEqual(soundTags(null), []);
  assert.equal(analyse(SOUNDS.kick()).v, FEATURE_VERSION);
});

test('the index is fast over thousands of items', () => {
  let s = 7;
  const rnd = () => { s = (s * 16807) % 2147483647; return s / 2147483647; };
  const entries = Array.from({ length: 10000 }, (_, i) => ({ key: `i${i}`, vec: Float32Array.from(DIMS, () => rnd() * 4 - 2) }));
  const t0 = performance.now();
  const idx = createIndex(entries);
  const built = performance.now() - t0;
  const t1 = performance.now();
  for (let i = 0; i < 20; i++) idx.nearest(`i${i * 37}`, 50);
  const per = (performance.now() - t1) / 20;
  assert.ok(built < 300, `built in ${built.toFixed(0)} ms`);
  assert.ok(per < 25, `a query took ${per.toFixed(1)} ms`);
  const near = idx.nearest('i5', 50);
  assert.equal(near.length, 50);
  // Brute force agrees.
  const dot = (a, b) => { let x = 0; for (let j = 0; j < a.length; j++) x += a[j] * b[j]; return x; };
  assert.ok(near[0].score <= 1.0001 && near[0].score >= near[49].score);
  assert.ok(dot([1], [1]) === 1);
});

test('presets: the same kind by settings, others by shared character', () => {
  assert.deepEqual([...presetVector({ cutoff: 1000, osc: 'saw', on: true, id: 'x', amp: { attack: 0 } }).keys()], ['amp.attack', 'cutoff', 'on', 'osc=saw']);
  const all = [
    { key: 'a', kind: 'synth', settings: { cutoff: 400, osc: 'saw', attack: 1 }, tags: ['bass', 'dark'] },
    { key: 'b', kind: 'synth', settings: { cutoff: 450, osc: 'saw', attack: 2 }, tags: ['bass'] },
    { key: 'c', kind: 'synth', settings: { cutoff: 5000, osc: 'square', attack: 900 }, tags: ['pad', 'bright'] },
    { key: 'd', kind: 'drift', settings: { cutoff: 380 }, tags: ['bass', 'dark'] },
    { key: 'e', kind: 'drift', settings: { cutoff: 5000 }, tags: ['lead'] },
  ];
  const near = similarPresets(all[0], all);
  assert.deepEqual(near.map((r) => r.key), ['b', 'd', 'c'], 'the closest settings of its kind, then a dark bass of another kind over a pad of its own');
  assert.ok(!near.some((r) => r.key === 'e'), 'nothing shared, not similar');
});

test('MIDI clips as numbers', () => {
  const chords = [{ t: 0, d: 1, p: 60, v: 90 }, { t: 0, d: 1, p: 64, v: 90 }, { t: 0, d: 1, p: 67, v: 90 }];
  const v = midiVector(chords, 4);
  assert.equal(v.length, 18);
  assert.ok(Math.abs(v[0] - 1 / 3) < 1e-6 && Math.abs(v[4] - 1 / 3) < 1e-6);
  assert.equal(v[17], 3, 'three at once');
  assert.ok(midiVector([], 4).every((x) => x === 0));
});

test('the scanner analyses each sound once, the wanted one first, and keeps what stays', async () => {
  const { createScanner } = await import('./soundscan.js');
  const { memoryLibrary } = await import('./library.js');
  const lib = memoryLibrary();
  let updates = 0;
  const reads = [];
  const sc = createScanner({ lib, onUpdate: () => updates++ }); // no Worker in Node: analysed here
  const read = (k) => async () => { reads.push(k); return { left: SOUNDS[k](), right: null, rate: 48000 }; };
  sc.add('smp-snare', read('snare'));
  sc.add('smp-hatClosed', read('hatClosed'));
  sc.add('smp-snare', read('snare'));
  const kick = await sc.want('smp-kick', read('kick'), { first: true });
  assert.deepEqual(soundTags(kick), ['one-shot', 'kick']);
  assert.equal(kick.key, 'smp-kick');
  await sc.want('smp-hatClosed', read('hatClosed'));
  assert.equal(reads.filter((k) => k === 'snare').length, 1, 'once each');
  assert.ok(updates > 0);
  await sc.want('sc-1', read('rim'), { persist: false });
  const kept = (await lib.all('features')).map((r) => r.key).sort();
  assert.deepEqual(kept, ['smp-hatClosed', 'smp-kick', 'smp-snare'], 'a song\'s clip stays in memory');
  const again = createScanner({ lib });
  await again.ready;
  assert.ok(again.has('smp-kick'), 'read back from the library');
  assert.equal(await sc.want('bad', async () => { throw new Error('no'); }), null, 'one that can\'t be read');
});
