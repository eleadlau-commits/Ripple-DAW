// Song loading under a fuzzer (M24 W6): truncated files, fields of the wrong type, fields
// missing, and old songs. Every one must open (and then save and open again) or be refused
// with a message for people, never throw a TypeError or the like part way through.
//
// Seeded and bounded, so each run checks the same cases: FUZZ_RUNS=<n> runs more of them
// (FUZZ_SEED=<n> starts elsewhere).
import { readFileSync } from 'node:fs';
import { test, assert } from './testing.js';
import { pack } from '../bundle.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { rng, richSong } from './random-song.js';
import { Song } from '../../app/web/lite/song.js';

const RUNS = Number(process.env.FUZZ_RUNS) || 250;
const SEED = Number(process.env.FUZZ_SEED) || 1;

// An engine that hears nothing (every message dropped).
const quiet = () => new Proxy({ native: false, timing: undefined, pluginAutomation: undefined }, { get: (t, k) => (k in t ? t[k] : () => undefined) });

const demo = readFileSync(new URL('../samples/demo.briktion', import.meta.url), 'utf8');
// Rich songs (instruments, racks, MIDI, audio, scenes, returns, maps, automation), packed.
const rich = [3, 7, 11].map((seed) => {
  const s = richSong(seed, 160);
  return pack({ room: M.roomOf(s.world, s.roomId), items: M.itemsIn(s.world, s.roomId), links: [], comments: [] }, s.files);
});
const BASES = [demo, ...rich];

// Wrong values of every type, and a few that are the right type but out of range.
const WRONG = [null, undefined, 0, -1, 1e12, -1e12, 0.5, '', 'x', '12', 'NaN', true, false, [], [null], [1, 'a'], {}, { id: 1 }, { lane: -5 }];

// Every path into `x` (objects and arrays), skipping the files' audio.
function paths(x, at = [], out = []) {
  if (x && typeof x === 'object') {
    for (const k of Object.keys(x)) {
      if (at.length === 0 && k === 'files') continue;
      out.push([...at, k]);
      paths(x[k], [...at, k], out);
    }
  }
  return out;
}
function setAt(x, path, v) {
  let o = x;
  for (const k of path.slice(0, -1)) o = o[k];
  const k = path.at(-1);
  if (v === undefined) { if (Array.isArray(o)) o.splice(Number(k), 1); else delete o[k]; } else o[k] = structuredClone(v);
}

// One damaged copy of `text`: which way, by R.
function damage(text, R) {
  const way = R.int(10);
  if (way === 0) return text.slice(0, R.int(text.length)); // cut short (a crash mid-write)
  const data = JSON.parse(text);
  if (way === 1) {
    // An old song: format 1, and Lite's later fields gone.
    data.format = 'briktion/1';
    for (const k of ['tracks', 'returns', 'session', 'midi', 'master', 'tempo', 'loop', 'midiMap', 'grooves']) if (R() < 0.5) delete data.room[k];
    return JSON.stringify(data);
  }
  if (way === 3 && data.files && Object.keys(data.files).length) {
    // A recording's file damaged: wrong-typed, or its audio cut short.
    const id = R.pick(Object.keys(data.files));
    if (R() < 0.5) data.files[id] = R.pick(WRONG);
    else if (data.files[id]?.data) data.files[id].data = data.files[id].data.slice(0, R.int(data.files[id].data.length));
    return JSON.stringify(data);
  }
  // A few fields at random, each given a wrong value (or removed).
  const all = paths(data);
  for (let n = 1 + R.int(way === 2 ? 12 : 3); n > 0 && all.length; n--) {
    const p = R.pick(all);
    if (p[0] === 'room' && p[1] === 'id' && R() < 0.8) continue; // mostly about the song's contents
    try { setAt(data, p, R.pick(WRONG)); } catch { /* the path went with an earlier change */ }
  }
  return JSON.stringify(data);
}

// A plain Error (a refusal, with a message for people) is fine; a TypeError, RangeError... is a bug.
const refusal = (e) => e?.constructor === Error && typeof e.message === 'string' && e.message.length > 0;

// Opens `text` as the page does and reads everything a page draws and the engine is sent, then
// saves it and opens that. Resolves with 'opened' or 'refused'; rejects with what went wrong.
async function load(text) {
  const song = new Song(quiet());
  try {
    await song.open(text);
  } catch (e) {
    // A refusal that hides a TypeError is still a bug: the song was readable or should be.
    if (refusal(e) && !e.cause) return 'refused';
    throw e;
  }
  song.tracks(); song.returns(); song.engineTracks();
  L.endOf(song.clips());
  L.sessionOf(song.room);
  song.autosaveState();
  const { text: saved } = song.save();
  const again = new Song(quiet());
  await again.open(saved);
  assert.equal(again.tracks().length, song.tracks().length, 'saved and opened, the same tracks');
  return 'opened';
}

test('the songs the fuzzer starts from open as they are', async () => {
  for (const text of BASES) assert.equal(await load(text), 'opened');
});

test(`damaged songs open or are refused cleanly (${RUNS} cases from seed ${SEED})`, async () => {
  const R = rng(SEED);
  const seen = { opened: 0, refused: 0 };
  const bugs = new Map(); // where it threw → the first case that did
  for (let i = 0; i < RUNS; i++) {
    const text = damage(R.pick(BASES), R);
    try {
      seen[await load(text)]++;
    } catch (e) {
      const lines = String(e.cause?.stack || e.stack || e).split('\n');
      const where = lines.find((l) => l.includes(' at ')) || lines[0];
      if (!bugs.has(where)) bugs.set(where, `case ${i}: ${lines.slice(0, 4).join('\n  ')}`);
    }
  }
  assert.equal(bugs.size, 0, `seed ${SEED}: opening threw\n${[...bugs.values()].join('\n')}`);
  // Most damaged songs still open (a wrong field is mended, not a reason to refuse).
  assert.ok(seen.opened > seen.refused, JSON.stringify(seen));
});

test('a song cut short is refused with a message, not opened half way', async () => {
  const song = new Song(quiet());
  for (const cut of [0, 1, 10, demo.length >> 1, demo.length - 1]) {
    await assert.ok(await song.open(demo.slice(0, cut)).then(() => false, (e) => refusal(e) && /Ripple room file/.test(e.message)), `cut at ${cut}`);
  }
});

// Each damage the fuzzer found (M24 W6), as its own case.
test('the damage the fuzzer found opens', async () => {
  const base = JSON.parse(rich[0]);
  const memo = base.items.findIndex((i) => i.kind === 'memo');
  const cases = {
    'a clip named by a number': (d) => { d.items[memo].text = 12; },
    'a recording a trillion seconds long': (d) => { d.items[memo].takes[0].seconds = 1e12; d.items[memo].seconds = 1e12; d.items[memo].warp = { on: true, bpm: 120, mode: 'beats' }; },
    'a media id that is a number': (d) => { d.items[memo].takes[0].media = 0; d.items[memo].media = 0; },
    'a ruler that is null': (d) => { d.room.ruler = null; },
    'a hole in the takes': (d) => { d.items[memo].takes.unshift(null); },
    'takes that are a number, on a note': (d) => { d.items.push({ id: 'n1', room: d.room.id, kind: 'note', text: 'x', takes: 0.5 }); },
    'a hole in a lyric\'s versions': (d) => { d.items.push({ id: 'w1', room: d.room.id, kind: 'words', versions: [null], active: 'v' }); },
  };
  for (const [name, hurt] of Object.entries(cases)) {
    const d = structuredClone(base);
    hurt(d);
    assert.equal(await load(JSON.stringify(d)), 'opened', name);
  }
});

test('a file that is refused leaves the open song as it was', async () => {
  const song = new Song(quiet());
  await song.open(rich[1]);
  const before = song.snapshot();
  for (const bad of ['', '{', JSON.stringify({ format: 'ripple/2', room: { id: 'r' } }).replace('"r"', 'null')]) {
    await song.open(bad).then(() => assert.ok(false, 'refused'), (e) => assert.ok(refusal(e), e.message));
    assert.equal(song.snapshot(), before);
  }
});
