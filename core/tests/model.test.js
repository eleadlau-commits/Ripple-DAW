import { test, assert } from './testing.js';
import * as M from '../model.js';

function setup() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: '  Night  bus ' }, 1000);
  return { w, room };
}
const rec = (w, room, f = {}) => M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 20, ...f });

test('a room has a ruler, markers and no layers yet', () => {
  const { room } = setup();
  assert.equal(room.title, 'Night bus');
  assert.deepEqual(room.markers.map((m) => m.name), ['Intro', 'Verse', 'Chorus']);
  assert.equal(room.ruler.angle, 0);
  assert.deepEqual(room.layers, []);
});

test('the ruler angle is kept between -180 and 180', () => {
  assert.equal(M.normRuler({ angle: 190 }).angle, -170);
  assert.equal(M.normRuler({ angle: -190 }).angle, 170);
  assert.equal(M.normRuler({ angle: 37.5 }).angle, 37.5);
});

test('takes stack on one strip; choosing one mirrors it on the strip', () => {
  const { w, room } = setup();
  const r = rec(w, room);
  const t2 = M.addTake(w, r, { media: 'm2', seconds: 31 });
  assert.equal(r.takes.length, 2);
  assert.equal(r.active, t2.id);
  assert.equal(r.media, 'm2');
  M.chooseTake(r, r.takes[0].id);
  assert.equal(r.seconds, 20);
  assert.equal(r.takes[1].name, 'Take 2');
});

test('removing the chosen take falls back to the newest left; the last leaves an empty strip', () => {
  const { w, room } = setup();
  const r = rec(w, room);
  const t2 = M.addTake(w, r, { media: 'm2', seconds: 31 });
  M.addComment(w, room.id, { target: r.id, at: { t: 3, take: t2.id }, text: 'pitchy' });
  assert.equal(M.removeTake(w, r, t2.id), 'm2');
  assert.equal(r.media, 'm1');
  assert.equal(w.comments.length, 0);
  M.removeTake(w, r, r.takes[0].id);
  assert.equal(r.takes.length, 0);
  assert.equal(r.active, null);
  assert.ok(M.itemOf(w, r.id));
});

test('lyric versions: the box shows the chosen one and always keeps one', () => {
  const { w, room } = setup();
  const l = M.makeItem(w, room.id, { kind: 'lyrics', text: 'first' });
  const v2 = M.addVersion(w, l, 'second');
  assert.equal(l.text, 'second');
  M.setVersionText(l, l.versions[0].id, 'first, edited');
  assert.equal(l.text, 'second');
  M.chooseVersion(l, l.versions[0].id);
  assert.equal(l.text, 'first, edited');
  assert.ok(M.removeVersion(w, l, v2.id));
  assert.ok(!M.removeVersion(w, l, l.versions[0].id));
  M.updateItem(w, l.id, { text: 'via update' });
  assert.equal(l.versions[0].text, 'via update');
});

test('anchors give song time on the ruler or through a recording on it', () => {
  const { w, room } = setup();
  const r = rec(w, room, { at: 30 });
  const l = M.makeItem(w, room.id, { kind: 'lyrics', text: 'x' });
  M.setAnchor(w, l.id, { to: r.id, t: 4.5 });
  assert.equal(M.anchorTime(w, l), 34.5);
  M.updateItem(w, r.id, { at: 40 });
  assert.equal(M.anchorTime(w, l), 44.5);
  M.updateItem(w, r.id, { at: null });
  assert.equal(M.anchorTime(w, l), null);
  M.setAnchor(w, l.id, { to: 'ruler', t: 12 });
  assert.equal(M.anchorTime(w, l), 12);
  assert.equal(M.setAnchor(w, l.id, { to: 'nothing', t: 1 }), null);
});

test('deleting a recording re-hangs its lyrics instead of losing them', () => {
  const { w, room } = setup();
  const onRuler = rec(w, room, { at: 30 });
  const free = rec(w, room);
  const a = M.makeItem(w, room.id, { kind: 'lyrics', text: 'a' });
  const b = M.makeItem(w, room.id, { kind: 'lyrics', text: 'b' });
  M.setAnchor(w, a.id, { to: onRuler.id, t: 2 });
  M.setAnchor(w, b.id, { to: free.id, t: 2 });
  M.removeItem(w, onRuler.id);
  M.removeItem(w, free.id, { [b.id]: { x: 500, y: 600 } });
  assert.deepEqual([a.anchor.to, a.anchor.t], ['ruler', 32]);
  assert.equal(b.anchor, null);
  assert.equal(b.x, 500);
});

test('comments stack in layers, oldest first; a layer goes with its comments', () => {
  const { w, room } = setup();
  const p = M.makeItem(w, room.id, { kind: 'picture', media: 'p' });
  M.addComment(w, room.id, { target: p.id, text: 'one' }, 10);
  const l2 = M.addLayer(w, room.id, 'Producer notes', 20);
  M.addComment(w, room.id, { target: p.id, text: 'two' }, 30);
  assert.deepEqual(M.commentsOn(w, room.id, p.id).map((c) => c.text), ['one', 'two']);
  assert.equal(room.layers.length, 2);
  M.removeLayer(w, room.id, l2.id);
  assert.deepEqual(M.commentsOn(w, room.id, p.id).map((c) => c.text), ['one']);
  assert.equal(M.addComment(w, room.id, { target: p.id, text: '   ' }), null);
});

test('fates: on the ruler is in the song; its roots feed it', () => {
  const { w, room } = setup();
  const seed = M.makeItem(w, room.id, { kind: 'words', text: 'theme' });
  const line = M.grow(w, seed.id, { kind: 'lyrics', text: 'line' });
  const r = rec(w, room, { at: 0 });
  const lost = M.makeItem(w, room.id, { kind: 'words' });
  M.setAnchor(w, line.id, { to: r.id, t: 1 });
  M.updateItem(w, lost.id, { binned: true });
  const f = M.fates(w, room.id);
  assert.equal(f.get(line.id).fate, 'song');
  assert.equal(f.get(seed.id).fate, 'feeding');
  assert.equal(f.get(lost.id).fate, 'bin');
  assert.equal(M.songLength(w, room.id), 20);
});

test('moving from Unsorted into a song lets go of old anchors and lineage', () => {
  const { w, room } = setup();
  const inbox = M.makeRoom(w, { kind: M.UNSORTED, id: M.UNSORTED });
  const a = M.makeItem(w, inbox.id, { kind: 'memo', media: 'x', at: 3 });
  M.moveToRoom(w, a.id, room.id);
  assert.equal(a.room, room.id);
  assert.equal(a.at, null);
  assert.equal(inbox.markers.length, 0);
});

test('format 1 worlds are converted: sections become markers, memos get takes', () => {
  const v1 = {
    rooms: [{ id: 'r', title: 'Old', sections: [{ id: 's1', name: 'Verse' }, { id: 's2', name: 'Chorus' }] }],
    items: [
      { id: 'a', room: 'r', kind: 'memo', media: 'm', seconds: 9, section: 's2', order: 0 },
      { id: 'b', room: 'r', kind: 'lyrics', text: 'hi', section: 's1', order: 1 },
      { id: 'c', room: 'r', kind: 'words', text: 'loose', section: null },
    ],
    links: [{ id: 'l', from: 'a', to: 'b', kind: 'grew', room: 'r' }],
  };
  const w = M.mend(v1);
  assert.equal(w.format, 2);
  assert.deepEqual(w.rooms[0].markers.map((m) => [m.name, m.t]), [['Verse', 0], ['Chorus', 30]]);
  const a = w.items[0];
  assert.equal(a.takes.length, 1);
  assert.equal(a.at, 30);
  assert.equal(w.items[1].anchor.to, 'ruler');
  assert.equal(w.items[1].versions[0].text, 'hi');
  assert.equal(w.items[2].anchor, null);
  assert.equal(w.links.length, 1);
});

test('mend drops anchors and comments that point at nothing', () => {
  const w = M.mend({ format: 2, rooms: [{ id: 'r', title: 'x' }], items: [{ id: 'i', room: 'r', kind: 'lyrics', anchor: { to: 'gone', t: 1 } }], comments: [{ id: 'c', room: 'r', target: 'gone', text: 'x' }, { id: 'd', room: 'r', target: 'i', text: 'y' }] });
  assert.equal(w.items[0].anchor, null);
  assert.equal(w.comments.length, 1);
  assert.equal(w.rooms[0].layers.length, 1);
});

test('headline and seconds read well', () => {
  assert.equal(M.headline({ kind: 'memo', text: '' }), 'Recording');
  assert.equal(M.headline({ kind: 'lyrics', text: '\nFirst line\nsecond' }), 'First line');
  assert.equal(M.seconds(75.4), '1:15');
});
