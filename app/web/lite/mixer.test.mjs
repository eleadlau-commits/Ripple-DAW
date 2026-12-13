// Live 13's mixer additions (mixview.js): Unsolo all as one plan and one undo step, and the
// mixer's view (Configure Mixer's sections, sends as sliders) as a page setting.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { unsoloPlan, anySolo, unsoloAll, normView, loadMixView, saveMixView, withSection, withSliders, sectionShown, viewKey, MIX_SECTIONS, MIX_VIEW_KEY } from './mixview.js';

const store = () => { const m = new Map(); return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, String(v)), m }; };

test('the unsolo plan names every soloed track and return, and nothing else', () => {
  const tracks = [{ lane: 0, solo: true }, { lane: 1 }, { lane: 2, solo: true }, { lane: 3, solo: false }];
  const returns = [{ index: 0 }, { index: 1, solo: true }];
  assert.deepEqual(unsoloPlan(tracks, returns), { lanes: [0, 2], returns: [1] });
  assert.equal(anySolo(tracks, returns), true);
  assert.deepEqual(unsoloPlan([{ lane: 0 }], [{ index: 0 }]), { lanes: [], returns: [] });
  assert.equal(anySolo([{ lane: 0 }], []), false);
  assert.deepEqual(unsoloPlan(), { lanes: [], returns: [] });
});

test('Unsolo all takes every solo off in the song, and leaves mutes and the rest', () => {
  const w = M.emptyWorld();
  M.makeRoom(w, { title: 'Song', id: 'r1' });
  L.insertTracks(w, 'r1', 0, 3);
  const n = L.tracksOf(w, 'r1').length;
  assert.ok(n >= 3);
  L.setTrack(w, 'r1', 0, { solo: true });
  L.setTrack(w, 'r1', 2, { solo: true, mute: true, gain: 0.5 });
  L.setReturn(w, 'r1', 1, { solo: true });
  const room = () => w.rooms.find((r) => r.id === 'r1');
  assert.equal(anySolo(L.tracksOf(w, 'r1'), L.returnsOf(room())), true);
  assert.equal(unsoloAll(w, 'r1'), 3);
  assert.equal(anySolo(L.tracksOf(w, 'r1'), L.returnsOf(room())), false);
  const t2 = L.tracksOf(w, 'r1')[2];
  assert.equal(t2.mute, true, 'mute kept');
  assert.equal(t2.gain, 0.5, 'volume kept');
  assert.equal(unsoloAll(w, 'r1'), 0, 'nothing more to do');
});

test('the mixer view: sections hidden and shown, sliders, kept on this computer', () => {
  const s = store();
  const v0 = loadMixView(s);
  assert.deepEqual(v0, { hidden: [], sendsSliders: false }, 'everything shows, sends as dials');
  for (const { id } of MIX_SECTIONS) assert.equal(sectionShown(v0, id), true);
  const v1 = withSection(withSection(v0, 'sends'), 'slots', false);
  assert.deepEqual(v1.hidden, ['slots', 'sends'], 'in the strip\'s order');
  assert.equal(sectionShown(v1, 'io'), true);
  assert.deepEqual(withSection(v1, 'sends').hidden, ['slots'], 'toggled back');
  assert.deepEqual(withSection(v1, 'slots', false).hidden, ['slots', 'sends'], 'hidden twice is hidden once');
  const v2 = withSliders(v1);
  assert.equal(v2.sendsSliders, true);
  assert.equal(withSliders(v2).sendsSliders, false);
  assert.notEqual(viewKey(v1), viewKey(v2));
  saveMixView(v2, s);
  assert.deepEqual(JSON.parse(s.m.get(MIX_VIEW_KEY)), v2);
  assert.deepEqual(loadMixView(s), v2, 'read back');
  // Unknown sections and junk are dropped.
  assert.deepEqual(normView({ hidden: ['nope', 'io', 'io'], sendsSliders: 1 }), { hidden: ['io'], sendsSliders: true });
  s.setItem(MIX_VIEW_KEY, '{not json');
  assert.deepEqual(loadMixView(s), { hidden: [], sendsSliders: false });
  assert.deepEqual(loadMixView(null), { hidden: [], sendsSliders: false });
});

// M29 W1: Track Delay's field, typed in ms or samples (the toggle, kept on this computer).
import { parseDelay, delayInSamples, DELAY_UNIT_KEY } from './mixer.js';
test('Track Delay: typed in ms or samples, kept to a second either way', () => {
  assert.equal(parseDelay('10', false), 10);
  assert.equal(parseDelay('-2,5 ms', false), -2.5);
  assert.equal(parseDelay('480', true), 10, '480 samples at 48 kHz');
  assert.equal(parseDelay('-48 smp', true), -1);
  assert.equal(parseDelay('99999', false), 1000);
  assert.equal(parseDelay('fast', false), null);
  const store = new Map();
  const storage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
  assert.equal(delayInSamples(storage), false);
  storage.setItem(DELAY_UNIT_KEY, '1');
  assert.equal(delayInSamples(storage), true);
});
