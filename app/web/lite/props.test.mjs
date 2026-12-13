// node --test app/web/lite/props.test.mjs
// Undo and redo as properties (M24 W6): random edits, each one step, then undone and redone in
// random runs, always come back to the very song each step left (its text, what the engine
// is sent, and the file Save writes). Seeded and bounded: PROPS_RUNS=<n> runs more songs,
// PROPS_SEED=<n> starts elsewhere.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';
import { parseWav } from './wavetables.js';
import { rng, EDITS, SILENCE, richSong } from '../../../core/tests/random-song.js';

const RUNS = Number(process.env.PROPS_RUNS) || 6;
const SEED = Number(process.env.PROPS_SEED) || 1;
const STEPS = 60;

// An engine that hears nothing (every message dropped) but decodes WAV files, so clips are placed.
function quiet({ relane = false } = {}) {
  let next = 1;
  const buffer = (left, right) => ({ numberOfChannels: 2, length: left.length, duration: left.length / 48000, getChannelData: (c) => (c ? right : left) });
  const own = {
    native: false, timing: undefined, pluginAutomation: undefined,
    decode: async (bytes) => { const w = parseWav(bytes); return buffer(w.channels[0], w.channels[1] || w.channels[0]); },
    addSample: async () => next++,
    // M25 referee: an engine that renumbers its tracks in one step (EngineLink.relane), so
    // the song moves what it holds per lane instead of sending every track again.
    ...(relane ? { relane: () => { own.relanes = (own.relanes || 0) + 1; return true; } } : {}),
  };
  return new Proxy(own, { get: (t, k) => (k in t ? t[k] : () => undefined) });
}

// What the page has told the engine it holds (clips, MIDI, routing, monitoring, automation,
// devices), by what, not by the engine's own numbers.
const HELD = ['placed', 'midiPlaced', 'routePlaced', 'monitorPlaced', 'autoPlaced', 'plugAutoPlaced', 'extPlaced', 'laneSynced', 'chainLanes'];
// A lane no track uses any more may keep what a plain track has (the engine's lanes are
// fixed; a deleted track's is left as a new track's would be): `plain`, a new song's lane 0.
const held = (song, plain = null) => Object.fromEntries(HELD.map((k) => {
  const lanes = song.tracks().length;
  const unused = (lane) => typeof lane === 'number' && lane >= lanes && lane < L.RETURN_LANE;
  const entries = [...(song[k] || new Map()).entries()].filter(([lane, v]) => !(plain && unused(lane) && JSON.stringify(v) === JSON.stringify(plain[k]?.get(0))));
  return [k, JSON.stringify(entries.sort())];
}));

// What the song is at a step: its text, what the engine is sent for its tracks, and its file
// (without the time it was saved).
function state(song) {
  const file = JSON.parse(song.save().text);
  delete file.saved;
  return { text: song.snapshot(), engine: JSON.stringify(song.engineTracks()), file: JSON.stringify(file) };
}
const same = (a, b, what) => {
  assert.equal(a.text, b.text, `${what}: the song`);
  assert.equal(a.engine, b.engine, `${what}: what the engine is sent`);
  assert.equal(a.file, b.file, `${what}: the saved file`);
};

async function newSong(seed, opts) {
  const song = new Song(quiet(opts));
  const s = richSong(seed, 40);
  song.world = s.world;
  song.roomId = s.roomId;
  song.files = { 'm-fuzz': SILENCE };
  song.reset();
  await song.sync();
  return song;
}

for (const relane of [false, true]) test(`random edits undo and redo to the same song (${RUNS} songs from seed ${SEED}${relane ? '; tracks renumbered in one step' : ''})`, async () => {
  let relanes = 0;
  for (let run = 0; run < RUNS; run++) {
    const seed = SEED + run;
    const R = rng(seed * 7919);
    const song = await newSong(seed, { relane });
    // history[k]: the song after k steps of what is undone and redone now.
    const history = [state(song)];
    let at = 0; // steps from the start, now
    const log = [];
    for (let i = 0; i < STEPS; i++) {
      const roll = R();
      if (roll < 0.15 && at > 0) {
        // Undo a few.
        for (let n = 1 + R.int(4); n > 0 && at > 0; n--) {
          await song.undo();
          at--;
          log.push('undo');
          same(state(song), history[at], `seed ${seed}, ${log.join(' > ')}`);
        }
      } else if (roll < 0.25 && at < history.length - 1) {
        for (let n = 1 + R.int(4); n > 0 && at < history.length - 1; n--) {
          await song.redo();
          at++;
          log.push('redo');
          same(state(song), history[at], `seed ${seed}, ${log.join(' > ')}`);
        }
      } else {
        const edit = R.pick(EDITS);
        const before = song.snapshot();
        await song.change(edit[0], (w, r) => edit[1](w, r, R));
        log.push(edit[0]);
        if (song.snapshot() === before) continue; // nothing to change: no step
        // A new step: what could be redone is gone.
        history.length = at + 1;
        history.push(state(song));
        at++;
        assert.equal(song.redos.length, 0, 'nothing to redo after an edit');
      }
      assert.equal(song.undos.length, at, `seed ${seed}: one undo step per edit (${log.join(' > ')})`);
    }
    // All the way back, and all the way forward again.
    while (at > 0) { await song.undo(); at--; same(state(song), history[at], `seed ${seed}: back to step ${at}`); }
    assert.equal(await song.undo(), null, 'nothing more to undo');
    while (at < history.length - 1) { await song.redo(); at++; same(state(song), history[at], `seed ${seed}: forward to step ${at}`); }
    assert.equal(await song.redo(), null, 'nothing more to redo');
    // After all that, the engine holds what it holds when the song is opened afresh.
    const fresh = new Song(quiet());
    await fresh.open(song.save().text);
    const plain = new Song(quiet());
    plain.newSong();
    await plain.sync();
    assert.deepEqual(held(song, plain), held(fresh), `seed ${seed}: the engine holds the song as a fresh open does`);
    relanes += song.engine.relanes || 0;
  }
  if (relane) assert.ok(relanes > RUNS, `the tracks were renumbered in one step (${relanes} times)`);
});

test('a change made live (a knob turned) is one step, and undoes with the edits around it', async () => {
  const R = rng(SEED);
  const song = await newSong(SEED);
  const start = state(song);
  await song.change('gain', (w, r) => L.setTrack(w, r, 0, { gain: 0.3 }));
  const one = state(song);
  for (let i = 0; i < 20; i++) song.live('Pan', (w, r) => L.setTrack(w, r, 1, { pan: R.range(-1, 1) }));
  await song.change('mute', (w, r) => L.setTrack(w, r, 2, { mute: true }));
  assert.equal(song.undos.length, 3, 'the turn is one step');
  await song.undo();
  await song.undo();
  same(state(song), one, 'the turn undone whole');
  await song.undo();
  same(state(song), start, 'back to the start');
});

test('undo keeps the newest 200 steps, and goes back exactly that far', async () => {
  const song = await newSong(SEED);
  const states = [song.snapshot()];
  for (let i = 0; i < 230; i++) {
    await song.change('gain', (w, r) => L.setTrack(w, r, 0, { gain: (i + 1) / 1000 }));
    states.push(song.snapshot());
  }
  assert.equal(song.undos.length, 200);
  while (song.undos.length) await song.undo();
  assert.equal(song.snapshot(), states[30], 'the oldest step kept');
  while (song.redos.length) await song.redo();
  assert.equal(song.snapshot(), states[230]);
});

test('edits on a song opened from a file undo back to the file', async () => {
  const song = await newSong(SEED + 100);
  const { text } = song.save();
  const opened = new Song(quiet());
  await opened.open(text);
  const start = state(opened);
  const R = rng(SEED + 100);
  for (let i = 0; i < 40; i++) {
    const edit = R.pick(EDITS);
    await opened.change(edit[0], (w, r) => edit[1](w, r, R));
  }
  while (opened.undos.length) await opened.undo();
  same(state(opened), start, 'back to the file');
  assert.ok(M.roomOf(opened.world, opened.roomId));
});

test('deleting the last track, soloed and monitoring, leaves nothing of it in the engine', async () => {
  const sent = new Map(); // lane → its gain, mute, solo and monitor as the engine holds them
  const engine = quiet();
  const at = (lane) => sent.get(lane) || {};
  const own = new Proxy({}, {
    get: (_, k) => (k === 'track' ? (lane, t) => sent.set(lane, { ...at(lane), solo: t.solo, mute: t.mute })
      : k === 'monitor' ? (lane, m) => sent.set(lane, { ...at(lane), monitor: m })
        : k === 'route' ? (lane, output) => sent.set(lane, { ...at(lane), output })
          : engine[k]),
  });
  const song = new Song(own);
  song.newSong();
  await song.sync();
  const last = song.tracks().length - 1;
  await song.change('Group', (w, r) => L.groupTracks(w, r, [last]));
  const lane = song.tracks().length - 1;
  const group = song.tracks()[lane].output;
  assert.ok(song.tracks()[group]?.group, 'the last track plays into a group');
  await song.change('Solo', (w, r) => L.setTrack(w, r, lane, { solo: true, monitor: 'in' }));
  assert.deepEqual(at(lane), { solo: true, mute: false, monitor: 'in', output: group });
  await song.change('Delete', (w, r) => L.deleteTracks(w, r, [lane]));
  assert.equal(song.tracks().length, lane);
  assert.deepEqual(at(lane), { solo: false, mute: false, monitor: 'auto', output: null }, 'its lane is a new track again');
  // Undo brings it back as it was.
  await song.undo();
  assert.deepEqual(at(lane), { solo: true, mute: false, monitor: 'in', output: group });
});
