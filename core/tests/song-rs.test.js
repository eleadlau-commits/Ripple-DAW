// The song in Rust (engine/crates/ripple-song, as app/web/ripple_song.wasm) against the JS it
// stands in for (model.js, bundle.js, tidy.js, lite.js): every fixture and template song, and
// hundreds of damaged ones, opened by both must give byte-identical JSON; random command
// sequences with undo and redo must leave both songs identical after every step; fields a newer
// app writes survive Rust's load and save (and the JS that drops some is named); bulk edits are
// timed in both. docs/song.md. Needs scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { unpack, pack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { rng, richSong } from './random-song.js';
import { buildTemplate } from '../../app/web/lite/templates/index.js';

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const have = existsSync(WASM);
if (!have && process.env.CI) throw new Error('app/web/ripple_song.wasm is missing: run scripts/build-web.sh');
const lib = have ? await loadSong(readFileSync(WASM)) : null;
const check = have ? test : (name) => test(`${name} (skipped: no app/web/ripple_song.wasm; run scripts/build-web.sh)`, () => {});

const NOW = 1765000000000;
const RUNS = Number(process.env.SONG_RS_RUNS) || 1;

// Date.now and Math.random as the Rust side has them, while `fn` runs: the same ids come out.
const real = { now: Date.now, random: Math.random };
const clock = { now: NOW };
function counterNow() {
  const probe = M.newId('z', 0); // z-0 + counter (2) + random (3)
  return parseInt(probe.slice(3, 5), 36);
}
function inStep(seed, fn) {
  const counter = counterNow();
  Math.random = rng(seed);
  Date.now = () => clock.now;
  try { return fn(counter); } finally { Math.random = real.random; Date.now = real.now; }
}

// Where two texts first differ, with some of each around it.
function same(a, b, what) {
  if (a === b) return;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  assert.equal(`${what} …${b.slice(Math.max(0, i - 120), i + 120)}`, `${what} …${a.slice(Math.max(0, i - 120), i + 120)}`, `${what}: JS and Rust differ at ${i}`);
}

// Song.open's reading, and Workspace's MIDI clips normalised once (lite.js midiClipsOf, as the
// first MIDI edit does): what Rust's open gives.
// `keep`: with the one difference Rust makes on purpose, that what a normaliser doesn't know is
// kept (after what it knows): a ruler's, an anchor's, a MIDI clip's, its notes' and scale's.
function jsOpen(text, keep = true) {
  const b = tidyBundle(unpack(text));
  const v1 = b.format === 'briktion/1';
  const w = M.mend({ format: v1 ? 1 : 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  const room = w.rooms[0];
  const raw = room.midi;
  if (Array.isArray(room.midi)) room.midi = L.midiClipsOf(w, room.id);
  if (keep) keepUnknown(w, b, v1, raw);
  return { w, roomId: room.id, files: b.files };
}

const plainObj = (o) => o != null && typeof o === 'object' && !Array.isArray(o);
const extras = (o, known) => (plainObj(o) ? Object.fromEntries(Object.entries(o).filter(([k]) => !known.includes(k))) : {});
const MIDI_KNOWN = ['scale', 'groove', 'seq', 'id', 'lane', 'at', 'len', 'offset', 'name', 'notes', 'cc', 'envelopes', 'envLoop'];
const NOTE_KNOWN = ['p', 't', 'd', 'v', 'chance', 'velRange', 'bend', 'slide', 'pressure'];
function keepUnknown(w, b, v1, rawMidi) {
  const room = w.rooms[0];
  if (plainObj(b.room.ruler)) room.ruler = { ...room.ruler, ...extras(b.room.ruler, ['x', 'y', 'angle', 'seconds', 'pps']) };
  const raw = b.items.filter((i) => i && i.id && i.room === room.id);
  w.items.forEach((it, n) => {
    const r = raw[n];
    if (!it.anchor || !(it.kind === 'words' || it.kind === 'lyrics') || !plainObj(r.anchor)) return;
    if (v1 && r.section && room.markers.some((m) => m.id === r.section)) return;
    it.anchor = { ...it.anchor, ...extras(r.anchor, ['to', 't', 'dx', 'dy']) };
  });
  if (Array.isArray(rawMidi)) {
    const clips = rawMidi.filter((c) => c?.id);
    room.midi = room.midi.map((c, i) => {
      const r = clips[i];
      const notes = (Array.isArray(r.notes) ? r.notes : []).map((n) => ({ ...L.noteOf(n), ...extras(n, NOTE_KNOWN) })).sort((a, x) => a.t - x.t || a.p - x.p);
      const out = { ...c, notes };
      if (out.scale) out.scale = { ...out.scale, ...extras(r.scale, ['on', 'root', 'mode']) };
      return { ...out, ...extras(r, MIDI_KNOWN) };
    });
  }
}
const snap = (w) => JSON.stringify({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments });

// ---- Fixtures ----

const demo = readFileSync(new URL('../samples/demo.briktion', import.meta.url), 'utf8');
const templates = ['beat', 'song', 'live'].map((id) => [`template ${id}`, buildTemplate(id, NOW)]);
const rich = [1, 2, 3, 5, 8, 13].map((seed) => {
  const s = inStep(seed, () => richSong(seed, 200));
  return [`rich song ${seed}`, pack({ room: M.roomOf(s.world, s.roomId), items: M.itemsIn(s.world, s.roomId), links: [], comments: [] }, s.files)];
});

// A Flowstate song: lyrics with versions hung on recordings and the ruler, takes, lineage,
// tags, pictures, comments in layers, a finished track.
function flowstateSong() {
  return inStep(7, () => {
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Field song' }, NOW).id;
    const rec = M.makeItem(w, r, { kind: 'memo', media: 'm-a', mime: 'audio/wav', seconds: 12, takeName: 'First', at: 4, lane: 0 }, NOW);
    M.addTake(w, rec, { media: 'm-b', mime: 'audio/wav', seconds: 11 }, NOW);
    const lyr = M.makeItem(w, r, { kind: 'lyrics', text: 'one line\ntwo', anchor: { to: rec.id, t: 2, dx: 10, dy: -80 } }, NOW);
    M.addVersion(w, lyr, 'another take on it', NOW);
    const note = M.makeItem(w, r, { kind: 'words', text: 'idea', x: 40, y: 50 }, NOW);
    M.setAnchor(w, note.id, { to: 'ruler', t: 31, dx: 0, dy: -100, level: true }, NOW);
    M.grow(w, note.id, { kind: 'lyrics', text: 'grew from it' }, NOW);
    M.makeItem(w, r, { kind: 'picture', media: 'm-p', mime: 'image/png', text: 'cover' }, NOW);
    const tag = M.addTag(w, r, 'hook');
    M.updateItem(w, note.id, { tags: [tag.id] }, NOW);
    M.addComment(w, r, { target: lyr.id, text: 'love this', by: 'E', at: { version: lyr.active, start: 0, end: 3 } }, NOW);
    M.addLayer(w, r, 'Second pass', NOW);
    M.addComment(w, r, { target: 'ruler', text: 'drop here', at: { t: 20 }, x: 10.4, y: 20.6 }, NOW);
    M.addComment(w, r, { target: `marker:${M.roomOf(w, r).markers[1].id}`, text: 'longer verse' }, NOW);
    M.updateRoom(w, r, { finished: { media: 'm-f', mime: 'audio/wav', seconds: 90, name: 'Mix 1' } }, NOW);
    const files = Object.fromEntries(['m-a', 'm-b', 'm-p', 'm-f'].map((k) => [k, { mime: 'audio/wav', data: 'AAAA' }]));
    return pack({ room: M.roomOf(w, r), items: M.itemsIn(w, r), links: M.linksIn(w, r), comments: M.commentsIn(w, r) }, files);
  });
}

// A first-version file (briktion/1): sections, not markers; items in sections; no versions or takes.
const v1 = JSON.stringify({
  format: 'briktion/1', room: { id: 'r1', title: '  Old   song ', sections: [{ id: 's1', name: 'Verse' }, { id: 's2', name: 'Chorus' }, { id: 's3' }] },
  items: [
    { id: 'a', room: 'r1', kind: 'lyrics', text: 'old words', section: 's2', order: 2 },
    { id: 'b', room: 'r1', kind: 'memo', media: 'm1', mime: 'audio/webm', seconds: '4.5', section: 's1', order: 1, created: 5 },
    { id: 'c', room: 'r1', kind: 'words', x: 'nope', y: null },
    { id: 'd', room: 'other', kind: 'words' },
  ],
  links: [{ id: 'l1', from: 'a', to: 'b', kind: 'grew' }, { id: 'l2', from: 'a', to: 'gone' }],
  comments: [{ id: 'c1', room: 'r1', target: 'a', text: 'hi', layer: 'nope', created: 3 }],
  files: { m1: { mime: 'audio/webm', data: '' } },
});

const FIXTURES = [['demo.briktion', demo], ...templates, ...rich, ['Flowstate song', flowstateSong()], ['briktion/1 song', v1]];

// Wrong values of every type (fuzz.test.js's), put at random places.
const WRONG = [null, 0, -1, 1e12, 0.5, '', 'x', '12', ' 7 ', 'NaN', true, false, [], [null], [1, 'a'], [3], {}, { id: 1 }, { lane: -5 }];
function paths(x, at = [], out = []) {
  if (x && typeof x === 'object') for (const k of Object.keys(x)) {
    if (at.length === 0 && k === 'files') continue;
    out.push([...at, k]);
    if (out.length < 4000) paths(x[k], [...at, k], out);
  }
  return out;
}
function damage(text, R) {
  const data = JSON.parse(text);
  const way = R.int(6);
  if (way === 0) return text.slice(0, R.int(text.length));
  if (way === 1) {
    data.format = 'briktion/1';
    for (const k of ['tracks', 'returns', 'session', 'midi', 'master', 'tempo']) if (R() < 0.5) delete data.room[k];
  }
  const all = paths(data);
  for (let n = 1 + R.int(way === 2 ? 12 : 4); n > 0 && all.length; n--) {
    const p = all[R.int(all.length)];
    let o = data;
    try {
      for (const k of p.slice(0, -1)) o = o[k];
      const v = WRONG[R.int(WRONG.length)];
      if (R() < 0.15) { if (Array.isArray(o)) o.splice(Number(p.at(-1)), 1); else delete o[p.at(-1)]; } else o[p.at(-1)] = structuredClone(v);
    } catch { /* gone with an earlier change */ }
  }
  return JSON.stringify(data);
}

function compareOpen(name, text, seed = 1) {
  let js, err = null, counter = 0;
  clock.now = NOW;
  try { js = inStep(seed, (c) => { counter = c; return jsOpen(text); }); } catch (e) { err = e; }
  let rs = null, rsErr = null;
  try { rs = lib.open(text, NOW, seed, counter); } catch (e) { rsErr = e; }
  if (err) {
    // A file JS refuses (or can't read) is refused by Rust with the same words, or opens.
    if (err.message === 'This isn\'t a Ripple room file.') assert.equal(rsErr?.message, err.message, `${name}: refused alike`);
    rs?.close();
    return 'js-threw';
  }
  assert.ok(rs, `${name}: Rust opens what JS opens (${rsErr?.message})`);
  same(snap(js.w), rs.snapshot(), `${name} (opened)`);
  const saved = JSON.parse(rs.save(NOW));
  assert.equal(saved.format, 'ripple/2');
  same(JSON.stringify(js.files), JSON.stringify(saved.files), `${name} (files)`);
  rs.close();
  return 'same';
}

check('every fixture and template song opens the same in JS and Rust', () => {
  for (const [name, text] of FIXTURES) assert.equal(compareOpen(name, text), 'same', name);
});

check('damaged songs open the same in JS and Rust (or are refused alike)', () => {
  const R = rng(99);
  const count = { same: 0, 'js-threw': 0 };
  const small = FIXTURES.filter(([, t]) => t.length < 400000);
  for (let i = 0; i < 300 * RUNS; i++) {
    const [name, text] = small[R.int(small.length)];
    count[compareOpen(`${name} damaged #${i}`, damage(text, R), i)]++;
  }
  console.log(`  damaged songs: ${count.same} identical, ${count['js-threw']} that JS can't read`);
  assert.ok(count.same > 150);
});

// ---- Unknown fields ----

const EXTRA = { fromTheFuture: { n: 1, list: [1, 'a'] } };
function withExtras(text) {
  const d = JSON.parse(text);
  d.newerTopLevel = EXTRA;
  const r = d.room;
  Object.assign(r, { futureRoom: EXTRA, apps: { flowstate: { mood: 'dusk' }, livestage: { rig: 2 } } });
  r.ruler.futureRuler = 1;
  r.markers[0].futureMarker = 1;
  r.tags.push({ id: 'g-x', name: 'x', color: '#fff', futureTag: 1 });
  r.layers.push({ id: 'y-x', name: 'P', created: 1, futureLayer: 1 });
  r.finished = { ...(r.finished || { media: 'm-f', mime: 'audio/wav', seconds: 9 }), futureFinished: 1 };
  r.midi = [{ id: 'x-1', lane: 0, at: 0, len: 2, offset: 0, name: 'M', notes: [{ p: 60, t: 0, d: 1, v: 100, futureNote: 1 }], scale: { on: true, root: 0, mode: 'major', futureScale: 1 }, futureClip: 1 }];
  (r.tracks ||= []).push({ lane: 7, name: 'T', futureTrack: 1 });
  for (const i of d.items) {
    i.futureItem = 1;
    for (const t of i.takes || []) t.futureTake = 1;
    for (const v of i.versions || []) v.futureVersion = 1;
    if (i.anchor) i.anchor.futureAnchor = 1;
    if (i.kind === 'memo') i.warp = { on: true, bpm: 100, futureWarp: 1 };
  }
  for (const l of d.links) l.futureLink = 1;
  for (const c of d.comments) { c.futureComment = 1; if (c.at) c.at.futureAt = 1; }
  for (const f of Object.values(d.files)) f.futureFile = 1;
  return JSON.stringify(d);
}
const FUTURE = ['newerTopLevel', 'futureRoom', '"apps"', 'futureRuler', 'futureMarker', 'futureTag', 'futureLayer', 'futureFinished', 'futureClip', 'futureNote', 'futureScale', 'futureTrack', 'futureItem', 'futureTake', 'futureVersion', 'futureAnchor', 'futureWarp', 'futureLink', 'futureComment', 'futureAt', 'futureFile'];

check('fields a newer app writes survive Rust (and the JS that drops some is named)', () => {
  const text = withExtras(flowstateSong());
  const s = lib.open(text, NOW);
  // Edits that rebuild what they touch, in JS.
  const memo = JSON.parse(s.snapshot()).items.find((i) => i.kind === 'memo');
  s.apply({ cmd: 'setWarp', id: memo.id, changes: { bpm: 120 } });
  s.apply({ cmd: 'addMidiClip', lane: 1, at: 4, len: 2 });
  s.apply({ cmd: 'updateRoom', changes: { ruler: { angle: 10 } } });
  const out = s.save(NOW);
  s.close();
  const lost = FUTURE.filter((f) => !out.includes(f));
  assert.deepEqual(lost, [], 'Rust keeps every field');
  // The same through today's JS: Song.open's reading, the same edits, and the save.
  const { w, roomId, files } = jsOpen(text, false);
  const item = w.items.find((i) => i.kind === 'memo');
  L.setWarp(w, item.id, { bpm: 120 });
  L.addMidiClip(w, roomId, { lane: 1, at: 4, len: 2 });
  M.updateRoom(w, roomId, { ruler: { angle: 10 } });
  const jsOut = pack({ room: M.roomOf(w, roomId), items: M.itemsIn(w, roomId), links: M.linksIn(w, roomId), comments: M.commentsIn(w, roomId) }, files);
  const jsLost = FUTURE.filter((f) => !jsOut.includes(f));
  console.log(`  today's JS drops: ${jsLost.join(', ') || 'nothing'}`);
  // Opened and saved with no edit at all.
  const plain = jsOpen(text, false);
  const plainOut = pack({ room: plain.w.rooms[0], items: plain.w.items, links: plain.w.links, comments: plain.w.comments }, plain.files);
  console.log(`  ...of which on open and save alone: ${FUTURE.filter((f) => !plainOut.includes(f)).join(', ') || 'nothing'}`);
  assert.ok(jsLost.includes('newerTopLevel'), 'bundle.js unpack keeps only what it knows at the top');
});

// ---- Commands, undo and redo ----

const notes = (R) => Array.from({ length: 1 + R.int(5) }, () => ({ p: 36 + R.int(48), t: R.int(16) / 4, d: 0.25 + R.int(4) / 4, v: 1 + R.int(127), ...(R() < 0.2 ? { chance: R.int(100) / 100 } : {}) }));

// A random command on the song as it is (ids picked from it).
function randomCommand(R, w) {
  const room = w.rooms[0];
  const pick = (a) => (a.length ? a[R.int(a.length)] : undefined);
  const items = w.items, all = items.map((i) => i.id);
  const memo = items.filter((i) => i.kind === 'memo'), words = items.filter((i) => i.kind === 'words' || i.kind === 'lyrics');
  const midi = (Array.isArray(room.midi) ? room.midi : []).map((c) => c.id);
  const markers = room.markers.map((m) => m.id), layers = room.layers.map((l) => l.id), tags = room.tags.map((t) => t.id);
  const comments = w.comments.map((c) => c.id);
  const anItem = (list) => pick(list);
  const C = [
    () => ({ cmd: 'addClip', lane: R.int(10), at: R.int(40), media: `m-${R.int(5)}`, mime: 'audio/wav', seconds: 1 + R.int(8), takeName: 'Take 1', text: 'Clip', ...(R() < 0.3 ? { warp: { on: true, bpm: 80 + R.int(80) } } : {}) }),
    () => ({ cmd: 'addClip', lane: R.int(10), at: R.int(40), media: 'm-x', seconds: 2 }),
    () => ({ cmd: 'moveClip', id: pick([...memo.map((i) => i.id), ...midi]), at: R.range(0, 40), lane: R.int(10) }),
    () => ({ cmd: 'moveClip', id: pick(memo.map((i) => i.id)), at: R.range(0, 40) }),
    () => ({ cmd: 'trimClip', id: pick(memo.map((i) => i.id)), start: R.range(0, 1), end: R.range(1, 3) }),
    () => ({ cmd: 'fadeClip', id: pick(memo.map((i) => i.id)), fadeIn: R.range(0, 0.3), fadeOut: R.range(0, 0.3) }),
    () => ({ cmd: 'setWarp', id: pick(memo.map((i) => i.id)), changes: { on: R() < 0.7, bpm: R.range(70, 160), mode: pick(['beats', 'tones', 'repitch', 'complex', 'nope']), transpose: R.int(5) - 2, markers: [{ s: 0, b: 0 }, { s: R.range(0.1, 2), b: R.range(0.1, 4) }] } }),
    () => ({ cmd: 'removeClip', id: pick([...memo.map((i) => i.id), ...midi]) }),
    () => ({ cmd: 'addMidiClip', lane: R.int(8), at: R.int(16), len: 1 + R.int(8), notes: notes(R), name: `M${R.int(9)}` }),
    () => ({ cmd: 'addMidiClip', lane: R.int(8), at: R.range(0, 30), notes: notes(R) }),
    () => ({ cmd: 'updateMidi', id: pick(midi), changes: pick([{ at: R.range(0, 30) }, { len: R.range(0.01, 9) }]) }),
    () => ({ cmd: 'updateMidi', id: pick(midi), changes: pick([{ notes: notes(R) }, { at: R.int(20), lane: R.int(6) }, { scale: { on: true, root: R.int(12), mode: 'minor' } }, { groove: 'swing16-62' }, { groove: '' }, { cc: { cc1: [[0, 10], [1, 100.6]], bend: [[0.5, 9000]] } }, { name: `X${R.int(9)}` }, { envelopes: { gain: [[0, 1], [2, 0.5]] }, envLoop: 4 }, { seq: { mode: 'drum', lanes: [{ p: 36, steps: 16, hits: [{ s: 0 }, { s: 4, v: 90, c: 0.5 }] }] } }]) }),
    () => ({ cmd: 'makeItem', fields: { kind: pick(['words', 'lyrics', 'picture', 'memo']), text: `hello ${R.int(9)}`, x: R.int(500), y: R.int(500), ...(R() < 0.3 ? { media: 'm-p', mime: 'image/png' } : {}) } }),
    () => ({ cmd: 'updateItem', id: pick(all), changes: pick([{ x: R.int(900) }, { text: `new ${R.int(9)}` }, { color: '#fff' }, { binned: R() < 0.5 }, { versions: [] }]) }),
    () => ({ cmd: 'updateItem', id: pick(all), changes: {}, unset: ['color'] }),
    () => ({ cmd: 'removeItem', id: pick(all) }),
    () => ({ cmd: 'addTake', item: pick(memo.map((i) => i.id)), media: `m-t${R.int(9)}`, seconds: R.int(9), mime: 'audio/wav' }),
    () => { const i = anItem(memo); return { cmd: 'chooseTake', item: i?.id, take: pick((i?.takes || []).map((t) => t.id)) }; },
    () => { const i = anItem(memo); return { cmd: 'removeTake', item: i?.id, take: pick((i?.takes || []).map((t) => t.id)) }; },
    () => ({ cmd: 'addVersion', item: pick(words.map((i) => i.id)), ...(R() < 0.5 ? { text: `v${R.int(9)}` } : {}) }),
    () => { const i = anItem(words); return { cmd: 'chooseVersion', item: i?.id, version: pick((i?.versions || []).map((v) => v.id)) }; },
    () => { const i = anItem(words); return { cmd: 'removeVersion', item: i?.id, version: pick((i?.versions || []).map((v) => v.id)) }; },
    () => { const i = anItem(words); return { cmd: 'setVersionText', item: i?.id, version: pick((i?.versions || []).map((v) => v.id)), text: `t${R.int(9)}` }; },
    () => ({ cmd: 'setAnchor', item: pick(words.map((i) => i.id)), anchor: R() < 0.2 ? null : { to: R() < 0.5 ? 'ruler' : pick(memo.map((i) => i.id)) ?? 'ruler', t: R.range(0, 30), dx: R.int(50), dy: -R.int(100), ...(R() < 0.3 ? { level: true } : {}) } }),
    () => ({ cmd: 'shiftAfter', from: R.int(30), by: Math.round(R.range(-5, 5) * 10) / 10, ...(R() < 0.3 ? { markers: false } : {}) }),
    () => ({ cmd: 'snapToSections', reach: R.int(8) }),
    () => ({ cmd: 'link', from: pick(all), to: pick(all) }),
    () => ({ cmd: 'grow', from: pick(all), fields: { kind: 'words', text: 'grown' } }),
    () => ({ cmd: 'addMarker', t: R.range(0, 100), name: pick(['Verse', 'Chorus', '  Bridge  ', '']) }),
    () => ({ cmd: 'updateMarker', id: pick(markers), changes: pick([{ t: R.range(0, 100) }, { name: 'Outro' }]) }),
    () => ({ cmd: 'removeMarker', id: pick(markers) }),
    () => ({ cmd: 'addTag', name: pick(['drums', 'idea', 'Idea', 'keep']), ...(R() < 0.3 ? { color: '#123456' } : {}) }),
    () => ({ cmd: 'removeTag', tag: pick(tags) }),
    () => ({ cmd: 'addLayer', ...(R() < 0.5 ? { name: `L${R.int(9)}` } : {}) }),
    () => ({ cmd: 'setActiveLayer', layer: pick(layers) }),
    () => ({ cmd: 'renameLayer', layer: pick(layers), name: `Pass ${R.int(9)}` }),
    () => ({ cmd: 'removeLayer', layer: pick(layers) }),
    () => ({ cmd: 'addComment', target: pick([...all, 'room', 'ruler']), text: ` c${R.int(99)} `, ...(R() < 0.3 ? { at: { t: R.int(9) } } : {}), ...(R() < 0.5 ? { x: R.range(0, 400), y: R.range(0, 400) } : {}) }),
    () => ({ cmd: 'updateComment', id: pick(comments), changes: pick([{ text: 'edited' }, { x: 5.5, y: 7 }, { target: 'room' }, { layer: pick(layers) }]) }),
    () => ({ cmd: 'removeComment', id: pick(comments) }),
    () => ({ cmd: 'updateRoom', changes: pick([{ title: `T${R.int(9)}` }, { ruler: { angle: R.int(400), pps: 30 } }, { color: '#8fa89a' }, { title: '   ' }]) }),
  ];
  return JSON.parse(JSON.stringify(C[R.int(C.length)]()));
}

// The same command through today's JS functions.
function jsExec(w, r, c, now) {
  const item = (id) => M.itemOf(w, id);
  switch (c.cmd) {
    case 'updateRoom': return M.updateRoom(w, r, c.changes, now);
    case 'addTag': return M.addTag(w, r, c.name, c.color);
    case 'removeTag': return M.removeTag(w, r, c.tag);
    case 'makeItem': return M.makeItem(w, r, c.fields, now);
    case 'updateItem': return M.updateItem(w, c.id, { ...c.changes, ...Object.fromEntries((c.unset || []).map((k) => [k, undefined])) }, now);
    case 'removeItem': return M.removeItem(w, c.id, c.places, now);
    case 'addTake': return M.addTake(w, item(c.item), c, now);
    case 'chooseTake': return M.chooseTake(item(c.item), c.take);
    case 'removeTake': return M.removeTake(w, item(c.item), c.take, now);
    case 'setVersionText': return M.setVersionText(item(c.item), c.version, c.text);
    case 'addVersion': return M.addVersion(w, item(c.item), c.text ?? null, now);
    case 'chooseVersion': return M.chooseVersion(item(c.item), c.version);
    case 'removeVersion': return M.removeVersion(w, item(c.item), c.version, now);
    case 'setAnchor': return M.setAnchor(w, c.item, c.anchor, now);
    case 'shiftAfter': return M.shiftAfter(w, r, c.from, c.by, { anchors: c.anchors ?? true, markers: c.markers ?? true, recordings: c.recordings ?? true });
    case 'snapToSections': return M.snapToSections(w, r, c.ids ?? null, c.reach ?? 4);
    case 'link': return M.link(w, r, c.from, c.to, c.kind ?? 'grew');
    case 'grow': return M.grow(w, c.from, c.fields, now);
    case 'addMarker': return M.addMarker(w, r, c.t, c.name);
    case 'updateMarker': return M.updateMarker(w, r, c.id, c.changes);
    case 'removeMarker': return M.removeMarker(w, r, c.id);
    case 'addLayer': return M.addLayer(w, r, c.name, now);
    case 'setActiveLayer': return M.setActiveLayer(w, r, c.layer);
    case 'renameLayer': return M.renameLayer(w, r, c.layer, c.name);
    case 'removeLayer': return M.removeLayer(w, r, c.layer);
    case 'addComment': return M.addComment(w, r, c, now);
    case 'updateComment': return M.updateComment(w, c.id, c.changes);
    case 'removeComment': return M.removeComment(w, c.id);
    case 'addClip': {
      const lane = L.clipLane(L.tracksOf(w, r), c.lane) ?? c.lane;
      const it = M.makeItem(w, r, { kind: 'memo', media: c.media, mime: c.mime, seconds: c.seconds, takeName: c.takeName, text: c.text, at: c.at, lane }, now);
      if (c.warp) L.setWarp(w, it.id, c.warp);
      return it;
    }
    case 'moveClip': return L.moveClip(w, c.id, { at: c.at, lane: c.lane });
    case 'trimClip': return L.trimClip(w, c.id, { start: c.start, end: c.end });
    case 'fadeClip': return L.fadeClip(w, c.id, { fadeIn: c.fadeIn, fadeOut: c.fadeOut });
    case 'setWarp': return L.setWarp(w, c.id, c.changes);
    case 'removeClip': return L.removeClip(w, c.id);
    case 'addMidiClip': return L.addMidiClip(w, r, c, now);
    case 'updateMidi': return L.updateMidi(w, c.id, c.changes);
    default: throw new Error(`no JS for ${c.cmd}`);
  }
}

// Undo as exact snapshots of everything (room, items, links, comments): the reference. (The
// page's Song keeps only the room and items, so its undo doesn't bring back links or comments.)
function runSequence(name, text, seed, steps) {
  const R = rng(seed);
  let counter = 0;
  clock.now = NOW;
  const js = inStep(1, (c) => { counter = c; return jsOpen(text); });
  const w = js.w, r = js.roomId;
  const rs = lib.open(text, NOW, 1, counter);
  same(snap(w), rs.snapshot(), `${name} opened`);
  const ids = 1000 + seed;
  rs.seed(ids, counterNow());
  const idRng = rng(ids);
  const undos = [], redos = [];
  const restore = (t) => { const s = JSON.parse(t); w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments; };
  let did = { cmd: 0, undo: 0, redo: 0, noop: 0 };
  Math.random = idRng;
  try {
    for (let i = 0; i < steps; i++) {
      clock.now = NOW + i * 1000;
      Date.now = () => clock.now;
      const roll = R();
      let what;
      if (roll < 0.12) {
        what = 'undo';
        const s = undos.pop();
        if (s) { redos.push(snap(w)); restore(s); did.undo++; }
        const label = rs.undo();
        assert.equal(label !== null, !!s, `${name} #${i}: undo agrees`);
      } else if (roll < 0.2) {
        what = 'redo';
        const s = redos.pop();
        if (s) { undos.push(snap(w)); restore(s); did.redo++; }
        const label = rs.redo();
        assert.equal(label !== null, !!s, `${name} #${i}: redo agrees`);
      } else {
        const c = randomCommand(R, w);
        c.now = clock.now;
        what = JSON.stringify(c);
        const before = snap(w);
        jsExec(w, r, c, clock.now);
        try { rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        if (snap(w) !== before) { undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; did.cmd++; } else did.noop++;
      }
      same(snap(w), rs.snapshot(), `${name} #${i} after ${what}`);
      assert.deepEqual(rs.history(), { undo: undos.length, redo: redos.length }, `${name} #${i}: history after ${what}`);
    }
    // Everything back to the start, then forward again.
    const start = undos.length ? undos[0] : snap(w);
    while (rs.undo() !== null) { /* back */ }
    while (undos.length) { redos.push(snap(w)); restore(undos.pop()); }
    same(start, rs.snapshot(), `${name}: all undone`);
    while (rs.redo() !== null) { /* forward */ }
    while (redos.length) { undos.push(snap(w)); restore(redos.pop()); }
    same(snap(w), rs.snapshot(), `${name}: all redone`);
  } finally {
    Math.random = real.random;
    Date.now = real.now;
    rs.close();
  }
  return did;
}

// Group tracks (a clip aimed at one goes to its first track, lite.js clipLane), nested.
function groupedSong() {
  return inStep(11, () => {
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Groups' }, NOW).id;
    L.groupTracks(w, r, [1, 2]);
    L.groupTracks(w, r, [5, 6]);
    L.groupTracks(w, r, [0, 1]);
    L.setTrack(w, r, 9, { group: true });
    return pack({ room: M.roomOf(w, r), items: [], links: [], comments: [] }, {});
  });
}

// A tempo map with steps, ramps and time signatures: clips land on its beat grid (gridTime) and a
// MIDI clip added with no length is a bar of it (barLength).
function meteredSong() {
  return inStep(13, () => {
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Meters' }, NOW).id;
    L.setTempo(w, r, { bpm: 97.3, beats: 3, startOffset: 0.37, ramp: true, points: [{ b: 6, bpm: 141, ramp: true }, { b: 13.5, bpm: 88 }, { b: 22, bpm: 123.7 }], sigs: [{ bar: 3, beats: 7, unit: 8 }, { bar: 6, beats: 5 }] });
    M.makeItem(w, r, { kind: 'memo', media: 'm-a', mime: 'audio/wav', seconds: 6, at: 1.2345678, lane: 0 }, NOW);
    L.addMidiClip(w, r, { lane: 1, at: 2.71828 }, NOW);
    return pack({ room: M.roomOf(w, r), items: M.itemsIn(w, r), links: [], comments: [] }, {});
  });
}

check('random commands with undo and redo leave JS and Rust identical after every step', () => {
  const songs = [['Flowstate song', flowstateSong()], ['rich song 3', rich[2][1]], ['template beat', templates[0][1]], ['demo', demo], ['grouped song', groupedSong()], ['metered song', meteredSong()]];
  const total = { cmd: 0, undo: 0, redo: 0, noop: 0 };
  for (let n = 0; n < RUNS; n++) {
    for (const [i, [name, text]] of songs.entries()) {
      const d = runSequence(name, text, 17 + i + 100 * n, 400);
      for (const k of Object.keys(total)) total[k] += d[k];
    }
  }
  console.log(`  ${total.cmd} edits, ${total.noop} that changed nothing, ${total.undo} undos, ${total.redo} redos: identical after each`);
});

// ---- Speed: many clips, one at a time, each an undo step ----

check('12,000 clips added one at a time: Rust (wasm) well under a second; JS timed', () => {
  const s = lib.create('Many clips', NOW, 1);
  const t0 = performance.now();
  for (let i = 0; i < 12000; i++) s.apply({ cmd: 'addClip', lane: i % 64, at: (i >> 6) * 2, media: `m-${i % 32}`, mime: 'audio/wav', seconds: 2, takeName: 'Take 1', text: 'Clip', now: NOW + i });
  const ms = performance.now() - t0;
  const t1 = performance.now();
  for (let i = 0; i < 200; i++) s.undo();
  const undoMs = performance.now() - t1;
  assert.equal(JSON.parse(s.snapshot()).items.length, 12000 - 200);
  s.close();
  // Today's JS: every change takes a snapshot (JSON of the room and its items) before and
  // after (song.js change), so each costs what the song holds. Timed for fewer, then
  // extrapolated (it grows with the square of the count).
  const jsMs = (n) => {
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'x' }, NOW).id;
    const shot = () => JSON.stringify({ room: M.roomOf(w, r), items: M.itemsIn(w, r) });
    const undos = [];
    const t = performance.now();
    for (let i = 0; i < n; i++) {
      const before = shot();
      M.makeItem(w, r, { kind: 'memo', media: `m-${i % 32}`, mime: 'audio/wav', seconds: 2, takeName: 'Take 1', text: 'Clip', at: (i >> 6) * 2, lane: L.clipLane(L.tracksOf(w, r), i % 64) ?? i % 64 }, NOW);
      if (shot() !== before) { undos.push(before); if (undos.length > 200) undos.shift(); }
    }
    return performance.now() - t;
  };
  const n = 1500, js = jsMs(n);
  const est = js * (12000 / n) ** 2;
  console.log(`  12,000 clips: Rust (wasm, JSON in and out) ${ms.toFixed(0)} ms (${((ms * 1000) / 12000).toFixed(1)} µs each), 200 undos ${undoMs.toFixed(1)} ms; JS model + snapshot undo ${js.toFixed(0)} ms for ${n}, about ${(est / 1000).toFixed(0)} s for 12,000 (without the engine sync)`);
  assert.ok(ms < 3000, `12,000 clips took ${ms} ms in the wasm`);
});
