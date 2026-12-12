// Contextual Browsing's rules. node --test app/web/lite/contextual.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../../../core/lite.js';
import { sideOf, rowKind, rowSide, contextOf, fit, contextRows, stepGroup, openContextual, CONTEXT_EVENT, chainEndTarget, trackTarget, dropIndex } from './contextual.js';

const rows = [
  { id: 'inst-synth', kind: 'instrument', inst: 'synth' },
  { id: 'fp-Bass', kind: 'preset', preset: { kind: 'synth' } },
  { id: 'inst-drift', kind: 'instrument', inst: 'drift' },
  { id: 'fpd-Warm Pad', kind: 'preset', preset: { kind: 'drift' } },
  { id: 'dev-echo', kind: 'device', device: 'echo' },
  { id: 'fpx-echo-Dub Delay', kind: 'preset', preset: { kind: 'echo' } },
  { id: 'dev-reverb', kind: 'device', device: 'reverb' },
  { id: 'fpx-reverb-Hall', kind: 'preset', preset: { kind: 'reverb' } },
  { id: 'mfx-midiArp', kind: 'midifx', device: 'midiArp' },
  { id: 'pl-a', kind: 'plugin', plugin: { instrument: false } },
  { id: 'pl2-a', kind: 'plugin', plugin: { instrument: false }, unsearchable: true },
  { id: 'smp-kick', kind: 'sample' },
  { id: 'ul-p-x', markKey: 'fpx-echo-Dub Delay', kind: 'preset', preset: { kind: 'echo' } },
  { id: 'note', kind: 'note' },
  { id: 'cat', kind: 'cat' },
];

test('each kind has its side', () => {
  assert.equal(sideOf('synth'), 'instrument');
  assert.equal(sideOf('drums'), 'instrument');
  assert.equal(sideOf('instrumentRack'), 'instrument');
  assert.equal(sideOf('midiArp'), 'midi');
  assert.equal(sideOf('midiRack'), 'midi');
  assert.equal(sideOf('echo'), 'audio');
  assert.equal(sideOf('rack'), 'audio');
  assert.equal(sideOf(null), 'audio');
  assert.equal(rowKind(rows[1]), 'synth');
  assert.equal(rowSide(rows[9]), 'audio');
  assert.equal(rowSide({ kind: 'plugin', plugin: { instrument: true } }), 'instrument');
  assert.equal(rowKind({ kind: 'folder' }), null);
});

test('an effect\'s title: its own kind first, then the other effects, then plug-ins', () => {
  const c = contextOf({ lane: 0, id: 'd1', kind: 'echo' });
  assert.equal(c.side, 'audio');
  const ids = contextRows(rows, c).map((r) => r.id);
  assert.deepEqual(ids, ['dev-echo', 'fpx-echo-Dub Delay', 'dev-reverb', 'fpx-reverb-Hall', 'pl-a']);
  assert.equal(fit(rows[0], c), -1, 'no instrument');
  assert.equal(fit(rows[8], c), -1, 'no MIDI effect');
});

test('an instrument, a MIDI effect, a Sampler, a return and an empty slot', () => {
  const inst = contextRows(rows, contextOf({ lane: 0, inst: true, kind: 'drift' })).map((r) => r.id);
  assert.deepEqual(inst, ['inst-drift', 'fpd-Warm Pad', 'inst-synth', 'fp-Bass']);
  assert.deepEqual(contextRows(rows, contextOf({ lane: 0, id: 'm', kind: 'midiArp' })).map((r) => r.id), ['mfx-midiArp']);
  assert.ok(contextRows(rows, contextOf({ lane: 0, inst: true, kind: 'sampler' })).some((r) => r.id === 'smp-kick'), 'samples for a Sampler');
  const ret = contextOf({ lane: L.RETURN_LANE, id: null, index: 0 });
  assert.ok(ret.ret);
  assert.deepEqual(contextRows(rows, ret).map((r) => r.id), ['dev-echo', 'fpx-echo-Dub Delay', 'dev-reverb', 'fpx-reverb-Hall', 'pl-a'], 'an empty slot: every effect');
  assert.equal(fit(rows[0], contextOf({ lane: L.MASTER_LANE, side: 'instrument' })), -1, 'the master plays no instrument');
});

test('← → jump between kinds; ↑ ↓ are the list\'s', () => {
  const r = contextRows(rows, contextOf({ lane: 0, id: 'd1', kind: 'echo' }));
  // groups: echo (0, 1), reverb (2, 3), plug-in (4)
  assert.equal(stepGroup(r, 0, 1), 2);
  assert.equal(stepGroup(r, 1, 1), 2);
  assert.equal(stepGroup(r, 2, 1), 4);
  assert.equal(stepGroup(r, 4, 1), 4, 'stays on the last');
  assert.equal(stepGroup(r, 3, -1), 2, 'to its group\'s first');
  assert.equal(stepGroup(r, 2, -1), 0, 'then the group before');
  assert.equal(stepGroup(r, 0, -1), 0);
  assert.equal(stepGroup([], 0, 1), 0);
});

test('openContextual sends the target to the browser', () => {
  const got = [];
  const was = globalThis.dispatchEvent;
  const et = new EventTarget();
  globalThis.dispatchEvent = (e) => et.dispatchEvent(e);
  et.addEventListener(CONTEXT_EVENT, (e) => got.push(e.detail));
  try {
    assert.equal(openContextual({ lane: 2, id: null, index: 1 }), true);
    assert.equal(openContextual(null), false);
  } finally {
    if (was) globalThis.dispatchEvent = was; else delete globalThis.dispatchEvent;
  }
  assert.deepEqual(got, [{ lane: 2, id: null, index: 1 }]);
});

test('the chain\'s end: audio effects, or an instrument for a MIDI track without one', () => {
  const audio = { lane: 2, devices: [{ id: 'echo', kind: 'echo' }] };
  assert.deepEqual(chainEndTarget(audio, 2), { lane: 2, id: null, index: null, side: 'audio', name: 'End of the chain' });
  assert.equal(contextOf(chainEndTarget(audio, 2)).side, 'audio');
  const bare = { lane: 1, instrument: {}, devices: [] };
  const t = chainEndTarget(bare, 1);
  assert.equal(t.inst, true);
  assert.equal(contextOf(t).side, 'instrument');
  // With its instrument, the end takes audio effects.
  assert.equal(chainEndTarget({ ...bare, devices: [{ id: 'synth', kind: 'synth' }] }, 1).side, 'audio');
  const master = { lane: L.MASTER_LANE, master: true, devices: [] };
  assert.ok(contextOf(chainEndTarget(master, L.MASTER_LANE)).master);
  assert.equal(chainEndTarget({ group: true, devices: [] }, 3), null, 'a group has no chain');
  assert.equal(chainEndTarget(null, 0), null);
});

test('the track header browses for the instrument in its place, or into the chain', () => {
  const midi = { lane: 0, instrument: {}, devices: [{ id: 'arp', kind: 'midiArp' }, { id: 'drift', kind: 'drift' }] };
  const t = trackTarget(midi);
  assert.equal(t.inst, true);
  assert.equal(t.kind, 'drift');
  assert.equal(t.id, null);
  const c = contextOf(t);
  const r = contextRows(rows, c).map((x) => x.id);
  assert.deepEqual(r.slice(0, 2), ['inst-drift', 'fpd-Warm Pad'], 'its own instrument first');
  assert.ok(!r.includes('dev-echo'));
  const audio = trackTarget({ lane: 4, devices: [] });
  assert.equal(audio.side, 'audio');
  assert.equal(audio.lane, 4);
  assert.equal(trackTarget({ lane: 5, group: true }), null);
  assert.equal(trackTarget(undefined), null);
});

test('a drop on the mixer\'s slots lands before the row under its upper half', () => {
  const rects = [{ top: 0, bottom: 18 }, { top: 19, bottom: 37 }, { top: 38, bottom: 56 }];
  assert.equal(dropIndex(rects, 2), 0);
  assert.equal(dropIndex(rects, 12), 1);
  assert.equal(dropIndex(rects, 30), 2);
  assert.equal(dropIndex(rects, 50), 3, 'the lower half of the last: the end');
  assert.equal(dropIndex([], 5), 0);
});
