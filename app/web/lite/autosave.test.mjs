import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Autosave, memoryStore, EVERY, recoveryPlan } from './autosave.js';

// A song stand-in, a clock and timers the test drives by hand.
function rig(session = 'a', store = memoryStore(), live = async () => new Set()) {
  const song = {
    dirty: false, roomId: 'r1', title: 'Night bus', files: { m1: { mime: 'audio/wav', data: 'AAAA' } },
    autosaveState() { return { title: this.title, room: { id: this.roomId, title: this.title }, items: [{ id: 'i1', media: 'm1' }], links: [], comments: [], media: ['m1'] }; },
  };
  const timers = [];
  let t = 1000;
  const writes = [];
  const putFile = store.putFile;
  store.putFile = async (id, f) => { writes.push(id); return putFile(id, f); };
  const a = new Autosave({
    store, session, song, now: () => t, live,
    setTimer: (fn, ms) => { timers.push({ fn, ms }); return timers.length; },
    clearTimer: (h) => { timers[h - 1].fn = null; },
    idle: (fn) => fn(),
  });
  return { a, song, store, timers, writes, tick: (ms) => { t += ms; }, fire: async () => { const x = timers.shift(); x?.fn?.(); await a.writing; } };
}

test('nothing is kept while the song has no unsaved changes', async () => {
  const { a, timers, store } = rig();
  a.changed();
  assert.equal(timers.length, 0);
  await a.flush();
  assert.equal((await store.records()).length, 0);
});

test('a change is kept once, about 30 s later, however many changes come', async () => {
  const { a, song, timers, store, fire } = rig();
  song.dirty = true;
  a.changed(); a.changed(); a.changed();
  assert.equal(timers.length, 1);
  assert.equal(timers[0].ms, EVERY);
  assert.equal((await store.records()).length, 0, 'not yet');
  await fire();
  const [r] = await store.records();
  assert.equal(r.key, 'a:r1');
  assert.equal(r.title, 'Night bus');
  assert.equal(r.savedAt, 1000);
  assert.deepEqual(await store.file('m1'), { mime: 'audio/wav', data: 'AAAA' });
  a.changed();
  assert.equal(timers.length, 1, 'the next change starts a new timer');
});

test('audio files are written once, the song\'s text every time', async () => {
  const { a, song, store, writes, tick } = rig();
  song.dirty = true;
  await a.flush();
  tick(5000);
  song.title = 'Night bus 2';
  await a.flush();
  assert.deepEqual(writes, ['m1']);
  const [r] = await store.records();
  assert.equal(r.title, 'Night bus 2');
  assert.equal(r.savedAt, 6000);
});

test('saving to the file clears the kept copy and its files', async () => {
  const { a, song, store } = rig();
  song.dirty = true;
  await a.flush();
  song.dirty = false;
  await a.saved();
  assert.equal((await store.records()).length, 0);
  assert.deepEqual(await store.fileKeys(), []);
});

test('another page\'s record is offered only when that page is gone, and can be loaded or discarded', async () => {
  const store = memoryStore();
  const first = rig('a', store);
  first.song.dirty = true;
  await first.a.flush();
  // A second page while the first is open: nothing to recover.
  const open = rig('b', store, async () => new Set(['a']));
  assert.equal((await open.a.pending()).length, 0);
  // The first page crashed: its record is offered, with its audio.
  const later = rig('c', store, async () => new Set());
  const [r] = await later.a.pending();
  assert.equal(r.session, 'a');
  const loaded = await later.a.load(r);
  assert.equal(loaded.room.title, 'Night bus');
  assert.deepEqual(loaded.files, { m1: { mime: 'audio/wav', data: 'AAAA' } });
  assert.equal((await later.a.pending()).length, 1, 'loading keeps it until the page keeps its own copy');
  await later.a.discard(r);
  assert.equal((await later.a.pending()).length, 0);
  assert.deepEqual(await store.fileKeys(), [], 'its files go with it');
  // Its own page never offers its own record.
  assert.equal((await first.a.pending()).length, 0);
});

test('only the newest records are kept', async () => {
  const store = memoryStore();
  for (let i = 0; i < 12; i++) {
    const x = rig(`s${i}`, store);
    x.song.dirty = true;
    x.tick(i * 1000);
    await x.a.flush();
  }
  const all = await store.records();
  assert.equal(all.length, 8);
  assert.ok(!all.some((r) => r.session === 's0'), 'the oldest went');
});

test('a write that fails is logged and the next one still runs', async () => {
  const { a, song, store } = rig();
  song.dirty = true;
  const put = store.putRecord;
  store.putRecord = async () => { throw new Error('quota'); };
  const warn = console.warn;
  console.warn = () => {};
  await a.flush();
  console.warn = warn;
  store.putRecord = put;
  await a.flush();
  assert.equal((await store.records()).length, 1);
});

test('versions keep named snapshots with their audio, list newest first, and restore', async () => {
  const { a, song, store, tick } = rig();
  const v1 = await a.saveVersion('Verse idea');
  assert.equal(v1.name, 'Verse idea');
  tick(1000);
  song.title = 'Night bus (chorus)';
  song.files.m2 = { mime: 'audio/wav', data: 'BBBB' };
  const state = song.autosaveState.bind(song);
  song.autosaveState = () => ({ ...state(), items: [{ id: 'i1', media: 'm1' }, { id: 'i2', media: 'm2' }], media: ['m1', 'm2'] });
  const v2 = await a.saveVersion('');
  assert.equal(v2.name, 'Version 2', 'a default name');
  const list = await a.versions();
  assert.deepEqual(list.map((v) => v.name), ['Version 2', 'Verse idea']);
  const back = await a.loadVersion(v1.id);
  assert.equal(back.room.title, 'Night bus');
  assert.deepEqual(Object.keys(back.files), ['m1']);
  const later = await a.loadVersion(v2.id);
  assert.deepEqual(Object.keys(later.files).sort(), ['m1', 'm2']);
  // Another song's versions are not listed here.
  assert.equal((await a.versions('other')).length, 0);
  // A save to the file (which sweeps the autosave's files) keeps the versions' audio.
  await a.saved();
  assert.deepEqual((await store.fileKeys()).sort(), ['m1', 'm2']);
  await a.deleteVersion(v2.id);
  assert.deepEqual(await store.fileKeys(), ['m1'], 'audio only the deleted version used goes');
  assert.equal((await a.versions()).length, 1);
});

test('after a crash, a page opened empty restores the kept song; one opening a song offers it', async () => {
  // A page (session a) is killed with unsaved changes: its record stays.
  const store = memoryStore();
  const { a, song } = rig('a', store);
  song.dirty = true;
  await a.flush();
  // The next page (session b) starts: a is not live any more.
  const { a: b } = rig('b', store);
  const pending = await b.pending();
  assert.equal(pending.length, 1);
  assert.equal(recoveryPlan({ pending }), 'restore');
  assert.equal(recoveryPlan({ pending, opening: true }), 'offer', '?demo or a hand-off is opening a song');
  assert.equal(recoveryPlan({ pending, untouched: false }), 'offer', 'the open song has been worked on');
  assert.equal(recoveryPlan({ pending: [] }), 'none');
  assert.equal(recoveryPlan(), 'none');
  // Restored: the song comes back whole from the record.
  const back = await b.load(pending[0]);
  assert.equal(back.room.title, 'Night bus');
  assert.deepEqual(Object.keys(back.files), ['m1']);
});
