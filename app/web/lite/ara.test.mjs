import { test } from 'node:test';
import assert from 'node:assert/strict';
import { araLanes, araTracks, rgb } from './ara.js';

const track = (lane, plugins, extra = {}) => ({ lane, name: `T${lane}`, color: '#ff8000', plugins, ...extra });

test('a track\'s first effect slot whose plug-in joined an ARA document plays its clips', () => {
  const tracks = [
    track(0, [{ slot: 2 }, { slot: 0 }, { slot: 1 }]),
    track(1, [{ slot: -1 }, { slot: 3 }]),
    track(2, [{ slot: 0 }], { frozen: { media: 'f' } }),
    track(3, [{ slot: 0 }]),
  ];
  const ara = new Map([['0:1', 'f.a'], ['0:2', 'f.b'], ['1:-1', 'f.a'], ['1:3', 'f.b'], ['2:0', 'f.a']]);
  const lanes = araLanes(tracks, ara);
  assert.deepEqual([...lanes], [[0, { slot: 1, factory: 'f.a' }], [1, { slot: 3, factory: 'f.b' }]]);
  assert.equal(araLanes(tracks, new Map()).size, 0);
});

test('the ara message lists each ARA track\'s audio clips in seconds, with their audio', () => {
  const tracks = [track(0, [{ slot: 0 }]), track(1, [])];
  const lanes = new Map([[0, { slot: 0, factory: 'f' }]]);
  const clips = [
    { id: 'a', lane: 0, at: 4, len: 2.5, offset: 1, src: [1, 3.5], media: 'm1', name: 'Vox' },
    { id: 'b', lane: 0, at: 8, len: 4, offset: 0, src: [0, 2], media: 'm1', name: 'Vox warped' }, // warped: 2 s played over 4
    { id: 'c', lane: 0, at: 9, len: 1, media: 'm2', name: 'Not loaded yet' },
    { id: 'd', lane: 1, at: 0, len: 1, media: 'm1', name: 'Another track' },
    { id: 'e', lane: 0, midi: true, at: 0, len: 1 },
  ];
  const out = araTracks(tracks, clips, lanes, new Map([['m1', 7]]), new Map([['m1', 'take.wav']]));
  assert.equal(out.length, 1);
  assert.deepEqual({ ...out[0], clips: null }, { track: 0, slot: 0, name: 'T0', color: [1, 0.502, 0], clips: null });
  assert.deepEqual(out[0].clips, [
    { id: 'a', name: 'Vox', media: 'm1', mediaName: 'take.wav', sample: 7, start: 4, len: 2.5, offset: 1, sourceLen: 2.5 },
    { id: 'b', name: 'Vox warped', media: 'm1', mediaName: 'take.wav', sample: 7, start: 8, len: 4, offset: 0, sourceLen: 2 },
  ]);
});

test('colours go as 0..1', () => {
  assert.deepEqual(rgb('#000000'), [0, 0, 0]);
  assert.deepEqual(rgb('ffffff'), [1, 1, 1]);
  assert.equal(rgb('hsl(0 0% 0%)'), null);
  assert.equal(rgb(null), null);
});
