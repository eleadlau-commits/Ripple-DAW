// node --test app/web/lite/pd-card.test.mjs
// Patch devices (core/devices/pd-*.js) and the song's Patches folder (pd-card.js): a song with
// patches round-trips its folder (written, edited as in Pd, read back with each parameter kept
// by name) and its file (the song carries every patch's text), and the engine's numbers name
// the patch by its hash, as ripple_pd::patch::hash does.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { pack, unpack } from '../../../core/bundle.js';
import * as P from '../../../core/devices/pd-patch.js';
import { songPatches, patchFiles, writePatches, readPatches, setPatch, reloaded, pickPatch, usedFiles, PATCH_FOLDER } from './pd-card.js';
import * as T from './pd-patchtext.js';
import { memoryFolder } from './autosave.js';

const text8 = (b) => new TextDecoder().decode(b);

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Patches' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }, { lane: 1, instrument: {} }] });
  L.setInstrument(w, room.id, 0, 'pdInstrument');
  L.addDevice(w, room.id, 0, 'pdEffect');
  L.addDevice(w, room.id, 1, 'pdMidi');
  const of = (lane, kind) => L.flatDevices(L.tracksOf(w, room.id)[lane].devices).find((d) => d.kind === kind).id;
  return { w, room, fx: of(0, 'pdEffect'), midi: of(1, 'pdMidi') };
}

test('the hash is ripple_pd::patch::hash (FNV-1a 64) in four 16-bit numbers', () => {
  assert.equal(P.pdHash('a').toString(16), 'af63dc4c8601ec8c');
  const f = P.hashFloats('a');
  assert.equal(f.length, 4);
  assert.ok(f.every((x) => Number.isInteger(x) && x >= 0 && x < 65536));
  assert.deepEqual(P.hashFloats(''), [0, 0, 0, 0], 'no patch, no number');
});

test('a patch\'s parameters come from its [r param-*] receivers and their comments', () => {
  const ps = P.pdParams(P.PATCHES.gain[1]);
  assert.deepEqual(ps.map((p) => [p.name, p.min, p.max, p.default, p.unit]), [['gain', 40, 112, 100, 'dB']]);
  const s = P.factory('gain');
  assert.ok(Math.abs(P.paramValue(ps[0], s.p1) - 100) < 1e-9, 'a new device starts at the default');
  for (const [key] of Object.entries(P.PATCHES)) assert.ok(P.pdParams(P.PATCHES[key][1]).length > 0, `${key} has parameters`);
});

test('the devices\' numbers start with the patch\'s hash', () => {
  const { w, room, fx } = song();
  const t = L.tracksOf(w, room.id)[0];
  const d = L.flatDevices(t.devices).find((x) => x.id === fx);
  const v = L.deviceFloats(d);
  assert.deepEqual(v.slice(1, 5), P.hashFloats(d.patch.text));
  assert.equal(v.length, 1 + 4 + P.MAX_PARAMS);
  const inst = L.INSTRUMENTS.pdInstrument;
  assert.deepEqual(L.instrumentFloats('pdInstrument', t.pdInstrument).slice(0, 4), P.hashFloats(inst.of(t.pdInstrument).patch.text));
  // Automation lanes are named after the patch's parameters.
  assert.equal(L.DEVICE_KINDS.pdEffect.paramName(d, 'p1'), P.pdParams(d.patch.text)[0].name);
});

test('a song with patches round-trips its Patches folder and its file', async () => {
  const { w, room, fx } = song();
  let list = songPatches(w, room.id);
  assert.deepEqual(list.map((e) => e.kind).sort(), ['pdEffect', 'pdInstrument', 'pdMidi']);
  const folder = memoryFolder();
  assert.deepEqual(await writePatches(folder, list), []);
  const names = [...patchFiles(list).values()];
  assert.deepEqual((await folder.list()).sort(), [...new Set(names)].sort());
  for (const e of list) assert.equal(text8(await folder.read(patchFiles(list).get(e))), e.settings.patch.text);
  assert.deepEqual(await readPatches(folder, list), [], 'nothing changed');

  // The effect's patch edited in Pd: its first parameter turned, a new parameter added.
  const fxEntry = list.find((e) => e.id === fx);
  const before = P.pdParams(fxEntry.settings.patch.text);
  setPatch(w, room.id, fxEntry, { ...fxEntry.settings, p1: 0.3 });
  list = songPatches(w, room.id);
  const file = patchFiles(list).get(list.find((e) => e.id === fx));
  const edited = `${fxEntry.settings.patch.text}#X obj 400 30 r param-mix;\n#X text 400 60 param mix 0 100 50 %;\n`;
  await folder.write(file, new TextEncoder().encode(edited));
  const changed = await readPatches(folder, list);
  assert.equal(changed.length, 1);
  for (const { entry, settings } of changed) setPatch(w, room.id, entry, settings);
  const after = songPatches(w, room.id).find((e) => e.id === fx).settings;
  assert.equal(after.patch.text, edited);
  const ps = P.pdParams(edited);
  assert.equal(ps.length, before.length + 1);
  assert.ok(Math.abs(after.p1 - 0.3) < 1e-9, 'a parameter keeps its position by name');
  assert.ok(Math.abs(after[P.PARAM_FIELDS[ps.length - 1]] - 0.5) < 1e-9, 'a new one starts at its default');

  // The song file carries every patch: reopened, its folder is written the same.
  const snap = { room: M.roomOf(w, room.id), items: [], links: [], comments: [] };
  const b = unpack(pack(JSON.parse(JSON.stringify(snap)), {}));
  const w2 = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  const list2 = songPatches(w2, room.id);
  assert.deepEqual(list2.map((e) => e.settings.patch.text).sort(), songPatches(w, room.id).map((e) => e.settings.patch.text).sort());
  const folder2 = memoryFolder();
  await writePatches(folder2, list2);
  for (const n of await folder.list()) assert.equal(text8(await folder2.read(n)), text8(await folder.read(n)), n);
  assert.equal(PATCH_FOLDER, 'Patches');
});

test('two different patches with one name get files of their own; names are safe files', async () => {
  const a = { settings: P.withPatch('../My:patch.pd', P.PATCHES.gain[1]) };
  const b = { settings: P.withPatch('My patch', P.PATCHES.tremolo[1]) };
  const c = { settings: P.withPatch('My patch.pd', P.PATCHES.tremolo[1]) };
  assert.equal(a.settings.patch.name, 'My patch.pd');
  const files = patchFiles([a, b, c]);
  assert.equal(files.get(a), 'My patch.pd');
  assert.equal(files.get(b), 'My patch 2.pd');
  assert.equal(files.get(c), 'My patch 2.pd', 'the same patch shares its file');
  const renamed = await writePatches(memoryFolder(), [a, b, c]);
  assert.deepEqual(renamed.map((r) => r.name), ['My patch 2.pd', 'My patch 2.pd']);
});

test('a reloaded patch without a parameter lets its position go', () => {
  const s = { ...P.factory('gain'), p1: 0.9 };
  const next = reloaded(s, '#N canvas 0 50 400 300 12;\n#X obj 30 30 adc~ 1 2;\n#X obj 30 90 dac~ 1 2;\n#X connect 0 0 1 0;\n');
  assert.equal(next.p1, 0);
  assert.equal(P.pdParams(next.patch.text).length, 0);
});

const VOICE = '#N canvas 0 50 450 300 12;\n#X obj 30 30 inlet~;\n#X obj 30 90 *~ 0.5;\n#X obj 30 150 outlet~;\n#X connect 0 0 1 0;\n#X connect 1 0 2 0;\n';
const USES = '#N canvas 0 50 450 300 12;\n#X obj 30 30 adc~ 1 2;\n#X obj 30 90 voice~;\n#X obj 30 150 dac~ 1 2;\n#X connect 0 0 1 0;\n#X connect 1 0 2 0;\n#X connect 1 0 2 1;\n';

test('abstractions: carried with the patch, in its number, written beside it and read back', async () => {
  const { w, room, fx } = song();
  let list = songPatches(w, room.id);
  const e = list.find((x) => x.id === fx);
  setPatch(w, room.id, e, P.withPatch('Uses.pd', USES, { 'voice~.pd': VOICE, 'bad/name.pd': 'x', 'nul.pd': 'a\0b' }));
  let s = songPatches(w, room.id).find((x) => x.id === fx).settings;
  assert.deepEqual(s.patch.files, { 'voice~.pd': VOICE }, 'only valid files are kept');
  // The engine is given both, and the number is theirs.
  assert.equal(P.patchSource(s.patch), `${USES}\0voice~.pd\0${VOICE}`);
  assert.notDeepEqual(P.hashFloats(s.patch), P.hashFloats(USES));
  assert.deepEqual(L.DEVICE_KINDS.pdEffect.floats(s, {}, new Array(30).fill(0)).slice(1, 5), P.hashFloats(s.patch));
  // The folder holds it beside the patch; Pd's edit of the abstraction comes back.
  const folder = memoryFolder();
  list = songPatches(w, room.id);
  await writePatches(folder, list);
  assert.equal(text8(await folder.read('voice~.pd')), VOICE);
  const louder = VOICE.replace('*~ 0.5', '*~ 0.8');
  await folder.write('voice~.pd', new TextEncoder().encode(louder));
  const changed = await readPatches(folder, list);
  assert.equal(changed.length, 1);
  assert.equal(changed[0].settings.patch.text, USES);
  assert.deepEqual(changed[0].settings.patch.files, { 'voice~.pd': louder });
  // A patch that stops using it lets it go.
  assert.deepEqual(usedFiles(P.PATCHES.gain[1], { 'voice~.pd': VOICE }), {});
  // Several files chosen at once: the patch, and what it uses.
  const got = pickPatch([{ name: 'voice~.pd', text: VOICE }, { name: 'Uses.pd', text: USES }, { name: 'Other.pd', text: VOICE }]);
  assert.deepEqual(got, { name: 'Uses.pd', text: USES, files: { 'voice~.pd': VOICE } });
  // The song file keeps it.
  const snap = { room: M.roomOf(w, room.id), items: [], links: [], comments: [] };
  const b = unpack(pack(JSON.parse(JSON.stringify(snap)), {}));
  const w2 = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  assert.deepEqual(songPatches(w2, room.id).find((x) => x.id === fx).settings.patch.files, { 'voice~.pd': VOICE });
});

test('an edit in the patch view keeps the parameters by name, as one change of the patch', () => {
  const lib = P.PATCHES.tremolo;
  const s = { ...P.withPatch(lib[0], lib[1]), p1: 0.7 };
  const p = T.parsePatch(s.patch.text);
  const k = p.root.boxes.findIndex((b) => T.boxText(b.atoms) === 'osc~ 4');
  const r = T.retext(p, [], k, 'osc~ 5');
  const next = reloaded(s, T.writePatch(r.patch), {});
  assert.equal(next.p1, 0.7, 'rate keeps its place');
  assert.match(next.patch.text, /#X obj 250 30 osc~ 5;\n#X connect /, 'retyped, it is the last box (as in Pd)');
  // Reading the written text again gives the same text.
  assert.equal(T.writePatch(T.parsePatch(next.patch.text)), next.patch.text);
});
