// node --test app/web/lite/songswitch.test.mjs
// The page's song held in Rust (docs/song.md, phase 2; songstore.js): fields a newer Flowstate
// or Workspace writes survive opening, editing and saving in the page; undo is Rust's exact
// undo (a deleted item comes back with its comments and links); the page's copy is what Rust
// holds after every command, undo, redo and refused change; adding clips one by one costs
// what one clip costs.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { pack, unpack } from '../../../core/bundle.js';
import { tidyBundle } from '../../../core/tidy.js';
import { Song } from './song.js';
import { rng, EDITS, richSong } from '../../../core/tests/random-song.js';

// An engine that hears nothing (every message dropped).
const quiet = () => new Proxy({ native: false, timing: undefined, pluginAutomation: undefined }, { get: (t, k) => (k in t ? t[k] : () => undefined) });

// The page's copy and Rust's song, the same down to the order of their keys.
function inStep(song, what) {
  const copy = JSON.stringify({ room: song.room, items: song.world.items, links: song.world.links, comments: song.world.comments });
  assert.equal(copy, song.store.rs.snapshot(), `${what}: the page's copy is Rust's song`);
  const h = song.store.history();
  assert.deepEqual([song.undos.length, song.redos.length], [h.undo, h.redo], `${what}: the page's steps are Rust's`);
  // And what the copy compares against is what it holds.
  const st = song.store;
  assert.deepEqual(st.diff().cmds, [], `${what}: nothing left to hand over`);
}

// A song as a newer Flowstate (or Workspace) might write it: fields nobody here knows, at
// every level.
function futureSong() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'From the future' }, 1765000000000);
  L.setTrack(w, room.id, 0, { name: 'Keys', instrument: L.synthOf(null) });
  const memo = M.makeItem(w, room.id, { kind: 'memo', media: 'm1', mime: 'audio/wav', seconds: 2, takeName: 'Take 1', text: 'Riff', at: 1, lane: 1 });
  L.setWarp(w, memo.id, { on: true, bpm: 120 });
  const words = M.makeItem(w, room.id, { kind: 'words', text: 'la la' });
  M.setAnchor(w, words.id, { to: memo.id, t: 0.5, dx: 0, dy: 0 });
  M.link(w, room.id, memo.id, words.id, 'grew');
  M.addComment(w, room.id, { target: memo.id, text: 'nice' });
  M.addMarker(w, room.id, 4, 'Chorus');
  L.addMidiClip(w, room.id, { lane: 0, at: 0, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 100 }] });
  const file = JSON.parse(pack({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments }, { m1: { mime: 'audio/wav', data: 'AAAA', future: 1 } }));
  // The future's fields.
  file.flowstate3 = { lens: 'wide' };
  file.room.mood = 'blue';
  file.room.apps = { flowstate: { view: 2 }, livestage: { setlist: [1, 2] } };
  file.room.ruler.curve = 0.3;
  file.room.markers[0].colour = 'red';
  file.room.tracks[0].future = { a: 1 };
  file.room.midi[0].swingLock = true;
  file.room.midi[0].notes[0].timbre = 0.7;
  const m = file.items.find((i) => i.id === memo.id);
  m.loudness = -14;
  m.warp.feel = 'loose';
  m.takes[0].mic = 'SM7';
  const wd = file.items.find((i) => i.id === words.id);
  wd.anchor.level = true;
  wd.anchor.wobble = 2;
  file.links[0].strength = 3;
  file.comments[0].reaction = 'heart';
  return { text: JSON.stringify(file), memo: memo.id, words: words.id };
}

// Each future field, read from a saved file.
const FUTURE = {
  'the file': (f) => f.flowstate3?.lens,
  'the room': (f) => f.room.mood,
  'an app\'s own': (f) => f.room.apps?.livestage?.setlist?.[1],
  'the ruler': (f) => f.room.ruler.curve,
  'a marker': (f) => f.room.markers[0].colour,
  'a track': (f) => f.room.tracks[0].future?.a,
  'a MIDI clip': (f) => f.room.midi[0].swingLock,
  'a note': (f) => f.room.midi[0].notes[0].timbre,
  'an item': (f) => f.items[0].loudness,
  'a warp': (f) => f.items[0].warp.feel,
  'a take': (f) => f.items[0].takes[0].mic,
  'an anchor (level)': (f) => f.items[1].anchor.level,
  'an anchor': (f) => f.items[1].anchor.wobble,
  'a link': (f) => f.links[0].strength,
  'a comment': (f) => f.comments[0].reaction,
  'a file': (f) => f.files.m1?.future,
};
const lost = (f) => Object.entries(FUTURE).filter(([, get]) => get(f) === undefined).map(([k]) => k);

test('fields a newer app writes survive opening, editing and saving in the page', async () => {
  const { text, memo } = futureSong();
  const song = new Song(quiet());
  await song.open(text);
  inStep(song, 'opened');
  assert.deepEqual(lost(JSON.parse(song.save().text)), [], 'opened and saved: nothing lost');
  // Edited: Rust commands (a clip moved, its warp, a MIDI clip's notes) and edits made in JS
  // (a track's gain, the tempo).
  await song.command('Move clip', { cmd: 'moveClip', id: memo, at: 2 });
  await song.command('Warp', { cmd: 'setWarp', id: memo, changes: { bpm: 100 } });
  const midi = song.room.midi[0].id;
  await song.command('Notes', { cmd: 'updateMidi', id: midi, changes: { notes: [{ p: 62, t: 0, d: 1, v: 90, timbre: 0.7 }] } });
  await song.change('Gain', (w, r) => L.setTrack(w, r, 0, { gain: 0.5 }));
  await song.change('Marker', (w, r) => M.updateMarker(w, r, song.room.markers[0].id, { name: 'Hook' }));
  inStep(song, 'edited');
  const saved = JSON.parse(song.save().text);
  // But for what an edit made in JS rebuilds from the fields it knows: lite.js setTrack makes
  // the track afresh (until tracks' edits are Rust commands, docs/song.md phase 2 step 4).
  assert.deepEqual(lost(saved), ['a track'], 'edited and saved: nothing lost but the track setTrack rebuilt');
  assert.equal(saved.items[0].at, 2);
  assert.equal(saved.room.tracks[0].gain, 0.5);
  // Undone all the way: the file as it was opened (but for the time it was saved).
  while (song.undos.length) await song.undo();
  inStep(song, 'undone');
  const back = JSON.parse(song.save().text);
  const first = new Song(quiet());
  await first.open(text);
  const was = JSON.parse(first.save().text);
  delete back.saved; delete was.saved;
  assert.deepEqual(back, was, 'undone: the song as it opened');
  // What today's JS kept of the same file (bundle.js unpack, model.js mend): it lost some of
  // them, which is why the page reads and writes through Rust now.
  const b = tidyBundle(unpack(text));
  const w = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  const js = JSON.parse(pack({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments }, b.files));
  assert.ok(lost(js).length > 0, 'the JS alone loses some');
  console.log(`  the JS alone loses: ${lost(js).join(', ')}`);
});

test('undoing a deleted item brings back its comments and links', async () => {
  const { text, memo, words } = futureSong();
  const song = new Song(quiet());
  await song.open(text);
  const before = song.save().text;
  await song.change('Delete', (w) => M.removeItem(w, memo));
  assert.equal(song.world.comments.length, 0);
  assert.equal(song.world.links.length, 0);
  assert.equal(M.itemOf(song.world, words).anchor.to, 'ruler', 'the box hung on it is freed in place');
  await song.undo();
  inStep(song, 'undone');
  assert.equal(song.world.comments.length, 1, 'its comment');
  assert.equal(song.world.links.length, 1, 'its link');
  assert.equal(M.itemOf(song.world, words).anchor.to, memo, 'the box hangs on it again');
  const a = JSON.parse(before), b = JSON.parse(song.save().text);
  delete a.saved; delete b.saved;
  assert.deepEqual(b, a, 'the song as it was');
  await song.redo();
  inStep(song, 'redone');
  assert.equal(song.world.comments.length, 0);
});

test('the page\'s copy is Rust\'s song after every edit, undo, redo and refused change', async () => {
  for (let seed = 1; seed <= 3; seed++) {
    const R = rng(seed * 31);
    const song = new Song(quiet());
    const s = richSong(seed, 30);
    song.adopt(s.world);
    song.files = {};
    song.reset();
    const log = [];
    for (let i = 0; i < 120; i++) {
      const roll = R();
      if (roll < 0.15) { await song.undo(); log.push('undo'); } else if (roll < 0.25) { await song.redo(); log.push('redo'); }
      else if (roll < 0.35) {
        // A Rust command on a clip there is.
        const c = R.pick(song.audioClips().concat(song.midiClips()));
        if (c) await song.command('Move', { cmd: 'moveClip', id: c.id, at: R.range(0, 30), lane: R.int(4) });
        log.push('move');
      } else if (roll < 0.4) {
        for (let k = 0; k < 5; k++) song.live('Pan', (w, r) => L.setTrack(w, r, 1, { pan: R.range(-1, 1) }));
        log.push('live');
      } else {
        const edit = R.pick(EDITS);
        await song.change(edit[0], (w, r) => edit[1](w, r, R)).catch(() => {});
        log.push(edit[0]);
      }
      if (!song.liveStep) inStep(song, `seed ${seed}, step ${i}: ${log.slice(-6).join(' > ')}`);
    }
    song.settle();
    inStep(song, `seed ${seed}, settled`);
  }
});

test('a change to a frozen track is refused and taken back in Rust too', async () => {
  const song = new Song(quiet());
  song.newSong('Frozen');
  await song.change('Synth', (w, r) => L.setTrack(w, r, 0, { instrument: L.synthOf(null) }));
  await song.change('Clip', (w, r) => L.addMidiClip(w, r, { lane: 0, at: 0, len: 1, notes: [] }));
  await song.change('Freeze', (w, r) => L.setTrack(w, r, 0, { frozen: { media: 'm-f', at: 0, seconds: 2, bpm: 120 } }));
  let told = null;
  song.onFrozenEdit = (lane) => { told = lane; };
  const steps = song.undos.length;
  const id = song.room.midi[0].id;
  assert.equal(await song.command('Move', { cmd: 'moveClip', id, at: 3 }), null);
  assert.equal(told, 0);
  assert.equal(song.room.midi[0].at, 0, 'the clip stays');
  assert.equal(song.undos.length, steps, 'no step');
  inStep(song, 'refused');
  // A redo kept through a refusal.
  await song.change('Name', (w, r) => L.setTrack(w, r, 1, { name: 'Other' }));
  await song.undo();
  told = null;
  await song.command('Move', { cmd: 'moveClip', id, at: 3 });
  assert.equal(song.redos.length, 1, 'what could be redone still can');
  inStep(song, 'refused with a redo');
});

test('adding 12,000 clips one at a time costs what one costs', async () => {
  const song = new Song(quiet());
  song.newSong('Big');
  song.files.m1 = { mime: 'audio/wav', data: 'AAAA' };
  const t0 = performance.now();
  const marks = [];
  for (let i = 0; i < 12000; i++) {
    await song.addClip({ lane: i % 8, at: i * 0.5, media: 'm1', mime: 'audio/wav', seconds: 0.5, takeName: 'Take 1', text: `c${i}` });
    if ((i + 1) % 3000 === 0) marks.push(performance.now() - t0);
  }
  const ms = performance.now() - t0;
  assert.equal(song.world.items.length, 12000);
  assert.equal(song.undos.length, 200);
  inStep(song, '12,000 clips');
  const per = marks.map((m, i) => (m - (marks[i - 1] || 0)) / 3000);
  console.log(`  12,000 clips one at a time (song only, no audio engine): ${(ms / 1000).toFixed(2)} s; ms per clip by quarter: ${per.map((x) => x.toFixed(3)).join(', ')}`);
  // Linear: the last quarter costs about what the first did (the JS snapshot undo grew with the square).
  assert.ok(per[3] < per[0] * 3 + 0.2, `the last clips cost no more than the first: ${per}`);
  const t1 = performance.now();
  for (let i = 0; i < 200; i++) await song.undo();
  console.log(`  200 undos: ${(performance.now() - t1).toFixed(0)} ms`);
  assert.equal(song.world.items.length, 11800);
  inStep(song, 'undone');
});

// M28 integration: fields other M28 work added to core/lite.js (plugbuses, W1: a track's
// Audio From plug-in output `input.out`, a plug-in entry's `sidechain`) go to Rust through the
// generic set/unset path, survive saving and opening, and undo and redo exactly.
test('M28 fields (a plug-in output, a plug-in\'s sidechain) survive save, open, undo and redo', async () => {
  const song = new Song(quiet());
  song.newSong('Buses');
  await song.change('Kit', (w, r) => L.setTrack(w, r, 0, { name: 'Drums', instrument: L.synthOf(null), plugins: [{ slot: -1, path: 'C:/x/Kit.vst3', name: 'Kit', instrument: true }] }));
  await song.change('Duck', (w, r) => L.setTrack(w, r, 1, { plugins: [{ slot: 0, path: 'C:/x/Duck.vst3', name: 'Duck' }], devices: [{ id: 'plug0', kind: 'plugin', on: true, slot: 0 }] }));
  const plain = JSON.parse(song.save().text);
  await song.change('Key', (w, r) => L.setDevice(w, r, 1, 'plug0', { sidechain: { from: [0], pre: true } }));
  await song.change('Out', (w, r) => L.setTrack(w, r, 2, { input: { from: 0, out: 1 } }));
  inStep(song, 'set');
  const fields = (f) => [f.room.tracks[2].input?.out, f.room.tracks[1].devices?.find((d) => d.id === 'plug0')?.sidechain];
  const saved = JSON.parse(song.save().text);
  assert.deepEqual(fields(saved), [1, { from: [0], pre: true }], 'saved');
  const again = new Song(quiet());
  await again.open(JSON.stringify(saved));
  inStep(again, 'opened');
  assert.deepEqual(fields(JSON.parse(again.save().text)), [1, { from: [0], pre: true }], 'opened and saved again');
  assert.equal(L.routeOf(again.tracks()[2]).out, 1, 'the route plays the output');
  // Unset (Audio From picks another source): the field goes in Rust too.
  await song.change('From', (w, r) => L.setTrack(w, r, 2, { input: { from: 1, out: null } }));
  inStep(song, 'unset');
  assert.equal(JSON.parse(song.save().text).room.tracks[2].input.out, undefined);
  await song.undo(); await song.undo(); await song.undo();
  inStep(song, 'undone');
  const back = JSON.parse(song.save().text);
  delete back.saved; delete plain.saved;
  assert.deepEqual(back, plain, 'undone: as before either was set');
  await song.redo(); await song.redo();
  inStep(song, 'redone');
  assert.deepEqual(fields(JSON.parse(song.save().text)), [1, { from: [0], pre: true }], 'redone');
});

// M29 W1: Track Delay (`trackDelay`) is set through Rust's setTrackDelay, survives another
// edit of the track (setTrack's normaliser knows it), saving and opening, and undoes exactly.
test('Track Delay survives an edit of its track, save and open, and undo', async () => {
  const song = new Song(quiet());
  song.newSong('Delay');
  await song.change('Name', (w, r) => L.setTrack(w, r, 1, { name: 'Bass' }));
  await song.setTrackDelay(1, -12.5);
  assert.equal(song.undos.at(-1).label, 'Track Delay');
  assert.equal(await song.setTrackDelay(1, -12.5), null, 'the same delay again: no step');
  await song.change('Volume', (w, r) => L.setTrack(w, r, 1, { gain: 0.5 }));
  inStep(song, 'set and edited');
  assert.equal(song.tracks()[1].trackDelay, -12.5, 'kept through setTrack');
  const again = new Song(quiet());
  await again.open(song.save().text);
  assert.equal(again.tracks()[1].trackDelay, -12.5, 'saved and opened');
  await song.undo();
  await song.undo();
  inStep(song, 'undone');
  assert.equal(song.tracks()[1].trackDelay, 0);
  assert.equal(JSON.stringify(song.room.tracks).includes('trackDelay'), false, 'not stored at 0');
});
