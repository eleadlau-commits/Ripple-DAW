// Drum programming (drumpads.js): a Drum Rack clip's rows, the kick pad, the browser's ranking
// by the selection, and loading a kit onto an empty rack. node --test app/web/lite/drumpads.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';
import { setUp } from './songsetup.mjs';
import { Tree, buildIndex, search } from './browser-index.js';
import { FACTORY_KIT, FACTORY_DRUM_SYNTH_KIT, FACTORY_FX, KIND_NAMES } from './presets.js';
import { drumRackOf, padRows, padLabel, kickPad, selectionFit, fitPenalty, loadKit } from './drumpads.js';

const engine = () => new Proxy({ native: false }, { get: (t, k) => (k in t ? t[k] : () => undefined) });
function drumSong() {
  const song = new Song(engine());
  song.newSong('Drums');
  setUp(song, (w, r) => L.setInstrument(w, r, 0, 'drums'));
  return song;
}
const change = (song) => async (label, fn) => song.change(label, fn);

test('an empty Drum Rack shows its first 16 pads, lowest at the bottom, named by note', () => {
  const song = drumSong();
  const rack = drumRackOf(song.tracks()[0]);
  assert.equal(rack.kind, 'drumRack');
  assert.equal(rack.chains.length, 0);
  const rows = padRows(rack, []);
  assert.equal(rows.length, 16);
  assert.equal(rows[0], 51);
  assert.equal(rows.at(-1), 36);
  assert.equal(padLabel(rack, 36), 'C1');
  assert.equal(kickPad(rack), 36);
  // Another instrument is no rack.
  setUp(song, (w, r) => L.setInstrument(w, r, 1, 'synth'));
  assert.equal(drumRackOf(song.tracks()[1]), null);
  assert.equal(drumRackOf(null), null);
});

test('a loaded kit folds to its pads, named; a note off every pad keeps its row', async () => {
  const song = drumSong();
  await loadKit(song, change(song), 0, FACTORY_DRUM_SYNTH_KIT);
  const rack = drumRackOf(song.tracks()[0]);
  assert.deepEqual(padRows(rack, []), [56, 51, 49, 46, 45, 42, 41, 39, 38, 37, 36]);
  assert.equal(padLabel(rack, 36), '808 Kick');
  assert.equal(padLabel(rack, 42), 'Closed Hat');
  assert.deepEqual(padRows(rack, [{ p: 60 }, { p: 36 }]).slice(0, 2), [60, 56]);
  assert.equal(padLabel(rack, 60), 'C3');
  assert.equal(kickPad(rack), 36);
  // The kick pad by its name, wherever it sits; else the lowest pad.
  assert.equal(kickPad({ chains: [{ note: 40, name: 'Snare' }, { note: 44, name: 'Big Kick' }] }), 44);
  assert.equal(kickPad({ chains: [{ note: 40, name: 'Snare' }, { note: 38, name: 'Hat' }] }), 38);
});

test('loading a kit fills the empty rack in place, with its samples, in one undo step', async () => {
  const song = drumSong();
  await loadKit(song, change(song), 0, FACTORY_KIT);
  const t = song.tracks()[0];
  assert.equal(t.devices.filter((d) => d.kind === 'drumRack').length, 1);
  const rack = drumRackOf(t);
  assert.equal(rack.chains.find((c) => c.note === 36)?.name, 'Kick');
  for (const c of rack.chains) assert.ok(song.files[L.chainInstrument(c).media], `${c.name}'s sample is in the song`);
  song.undo();
  assert.equal(drumRackOf(song.tracks()[0]).chains.length, 0);
});

test('the browser ranks Ripple Kit first for "kit" with an empty rack', async () => {
  // The browser's own rows for this search (browser.js build): the Drum Rack, its kits, the
  // Drum Buss's presets and the drum samples.
  const tree = new Tree();
  tree.add({ id: 'instruments', name: 'Instruments', kind: 'cat', parent: null, children: [], unsearchable: true });
  tree.add({ id: 'inst-drums', name: 'Drum Rack', kind: 'instrument', inst: 'drums', parent: 'instruments', children: [], tags: 'instrument kit drums' });
  tree.add({ id: 'fp-kit', name: FACTORY_KIT.name, kind: 'preset', preset: FACTORY_KIT, parent: 'inst-drums', tags: 'drum kit' });
  tree.add({ id: 'fp-dskit', name: FACTORY_DRUM_SYNTH_KIT.name, kind: 'preset', preset: FACTORY_DRUM_SYNTH_KIT, parent: 'inst-drums', tags: 'drum kit synth 808' });
  tree.add({ id: 'fx', name: 'Audio Effects', kind: 'cat', parent: null, children: [], unsearchable: true });
  tree.add({ id: 'dev-drumBuss', name: 'Drum Buss', kind: 'device', device: 'drumBuss', parent: 'fx', children: [], tags: 'audio effect device' });
  for (const p of FACTORY_FX.filter((q) => q.kind === 'drumBuss')) tree.add({ id: `fpx-${p.kind}-${p.name}`, name: p.name, kind: 'preset', preset: p, parent: 'dev-drumBuss', tags: `${KIND_NAMES[p.kind]} effect preset` });
  tree.add({ id: 'smp-kick', name: 'Kick', kind: 'sample', parent: 'fx', tags: 'drum one-shot kit' });
  const index = buildIndex(tree);
  // With nothing to go by, the Drum Buss's Punchy Kit comes first (the M25 bug).
  assert.equal(tree.get(search(index, 'kit')[0]).name, 'Punchy Kit');
  const song = drumSong();
  const fit = selectionFit(song.tracks()[0]);
  assert.equal(fit, 'empty-rack');
  const ranked = search(index, 'kit', 2000, (id) => fitPenalty(tree.get(id), fit)).map((id) => tree.get(id).name);
  assert.equal(ranked[0], 'Ripple Kit');
  assert.equal(ranked[1], 'Drum Synth Kit');
  assert.ok(ranked.indexOf('Punchy Kit') > ranked.indexOf('Drum Rack'), 'instruments before effects');
  // A rack with pads: kits and samples first.
  await loadKit(song, change(song), 0, FACTORY_KIT);
  assert.equal(selectionFit(song.tracks()[0]), 'rack');
  assert.equal(fitPenalty(tree.get('smp-kick'), 'rack'), 0);
  assert.equal(fitPenalty(tree.get('fpx-drumBuss-Punchy Kit'), 'rack'), 4);
  // A synth track: no preference.
  setUp(song, (w, r) => L.setInstrument(w, r, 1, 'synth'));
  assert.equal(selectionFit(song.tracks()[1]), null);
});
