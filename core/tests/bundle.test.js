import { test, assert } from './testing.js';
import { pack, unpack, renew, toBase64, fromBase64, fileName } from '../bundle.js';

const snap = {
  room: { id: 'r1', title: 'Song', tags: [{ id: 'g1', name: 'demo' }], markers: [{ id: 'k1', t: 0, name: 'Verse' }], layers: [{ id: 'y1', name: 'Pass 1' }], finished: { media: 'm1', seconds: 3 } },
  items: [
    { id: 'i1', room: 'r1', kind: 'memo', media: 'm1', active: 't1', takes: [{ id: 't1', media: 'm1' }], at: 0, tags: ['g1'] },
    { id: 'i2', room: 'r1', kind: 'lyrics', versions: [{ id: 'v1', text: 'hello' }], active: 'v1', anchor: { to: 'i1', t: 1, dx: 0, dy: -90 } },
  ],
  links: [{ id: 'l1', room: 'r1', from: 'i1', to: 'i2', kind: 'grew' }],
  comments: [
    { id: 'c1', room: 'r1', target: 'i2', layer: 'y1', at: { version: 'v1', start: 0, end: 5 }, text: 'nice' },
    { id: 'c2', room: 'r1', target: 'marker:k1', layer: 'y1', text: 'earlier' },
    { id: 'c3', room: 'r1', target: 'i1', layer: 'y1', at: { t: 1, take: 't1' }, text: 'here' },
  ],
};

test('a room survives a round trip', () => {
  const back = unpack(pack(snap, { m1: { mime: 'audio/wav', data: 'AAA=' } }));
  assert.equal(back.room.title, 'Song');
  assert.equal(back.items.length, 2);
  assert.equal(back.comments.length, 3);
  assert.equal(back.files.m1.mime, 'audio/wav');
});

test('first-version files still open', () => {
  const back = unpack(JSON.stringify({ format: 'briktion/1', room: { id: 'r', title: 'Old', sections: [] }, items: [], links: [], files: {} }));
  assert.equal(back.format, 'briktion/1');
  assert.equal(back.comments.length, 0);
});

test('other files are refused with a clear message', () => {
  assert.throws(() => unpack('{"hello":1}'));
  assert.throws(() => unpack('not json'));
});

test('a copy gets fresh ids that still point at each other', () => {
  let n = 0;
  const copy = renew({ ...snap, files: { m1: { mime: 'x', data: '' } } }, (p) => `${p}-new${n++}`);
  assert.ok(copy.room.id !== 'r1');
  const [rec, lyr] = copy.items;
  assert.equal(lyr.anchor.to, rec.id);
  assert.equal(rec.takes[0].id, rec.active);
  assert.equal(rec.takes[0].media, rec.media);
  assert.equal(copy.room.finished.media, rec.media);
  assert.equal(rec.tags[0], copy.room.tags[0].id);
  assert.equal(lyr.versions[0].id, lyr.active);
  assert.equal(copy.links[0].from, rec.id);
  assert.ok(copy.files[rec.media]);
  const [c1, c2, c3] = copy.comments;
  assert.equal(c1.target, lyr.id);
  assert.equal(c1.at.version, lyr.active);
  assert.equal(c1.layer, copy.room.layers[0].id);
  assert.equal(c2.target, `marker:${copy.room.markers[0].id}`);
  assert.equal(c3.at.take, rec.active);
});

test('base64 round trip and file names', () => {
  const bytes = new Uint8Array([0, 1, 2, 250, 255]);
  assert.deepEqual(Array.from(fromBase64(toBase64(bytes))), [0, 1, 2, 250, 255]);
  assert.equal(fileName('Night bus / home!'), 'Night-bus-home.briktion');
});
