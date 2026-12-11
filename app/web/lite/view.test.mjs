// node --test app/web/lite/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { View, RULER_H, TRACK_H, snap, gridStep, gridLines, gridUnit, barBeat, clock, hit, grab, boxed } from './view.js';
import { Commands, keyName } from './commands.js';

const tempo = { bpm: 120, beats: 4, startOffset: 0 };

test('time and pixels convert both ways', () => {
  const v = new View();
  v.pps = 100;
  v.scrollX = 2;
  assert.equal(v.x(3), 100);
  assert.equal(v.time(250), 4.5);
});

test('lanes and their y positions agree', () => {
  const v = new View();
  v.scrollY = 10;
  assert.equal(v.y(2), RULER_H + 2 * TRACK_H - 10);
  assert.equal(v.lane(v.y(3) + 5), 3);
});

test('zoom keeps the time under the pointer still', () => {
  const v = new View();
  v.pps = 50;
  v.scrollX = 10;
  const t = v.time(300);
  v.zoom(2, 300);
  assert.ok(Math.abs(v.time(300) - t) < 1e-9);
  assert.equal(v.pps, 100);
});

test('the grid steps up from beats to bars as you zoom out', () => {
  assert.equal(gridStep(tempo, 100), 0.5); // a beat is 50 px
  assert.equal(gridStep(tempo, 10), 2); // a beat would be 5 px, a bar is 20 px
  assert.equal(gridStep(tempo, 2), 8); // bars doubled until 14 px apart
});

test('snapping lands on the grid', () => {
  assert.equal(snap(1.3, tempo, 100), 1.5);
  assert.equal(snap(1.2, tempo, 100), 1.0);
  assert.equal(snap(-3, tempo, 100), 0);
});

test('bar and beat read like a musician counts', () => {
  assert.equal(barBeat(0, tempo), '1.1');
  assert.equal(barBeat(0.5, tempo), '1.2');
  assert.equal(barBeat(2, tempo), '2.1');
  assert.equal(clock(61.25), '1:01.250');
});

test('hit finds the clip under the pointer', () => {
  const v = new View();
  v.pps = 100;
  const clips = [{ id: 'a', lane: 1, at: 1, len: 2 }, { id: 'b', lane: 1, at: 2, len: 2 }];
  assert.equal(hit(clips, v, 150, v.y(1) + 5)?.id, 'a');
  assert.equal(hit(clips, v, 250, v.y(1) + 5)?.id, 'b', 'the later (top) clip wins');
  assert.equal(hit(clips, v, 150, v.y(0) + 5), null);
});

test('commands run by key and list themselves for the palette', () => {
  const ran = [];
  const c = new Commands();
  c.add({ id: 'play', name: 'Play or stop', keys: ['Space'], run: () => ran.push('play') });
  c.add({ id: 'undo', name: 'Undo', keys: ['Ctrl+Z'], run: () => ran.push('undo'), when: () => false });
  assert.equal(c.key({ key: ' ', code: 'Space', ctrlKey: false, metaKey: false, shiftKey: false, altKey: false }), true);
  assert.equal(c.key({ key: 'z', code: 'KeyZ', ctrlKey: true, metaKey: false, shiftKey: false, altKey: false }), false, 'not available now');
  assert.deepEqual(ran, ['play']);
  assert.deepEqual(c.search('pla').map((x) => x.id), ['play']);
  assert.equal(keyName({ key: 'Z', code: 'KeyZ', ctrlKey: true, shiftKey: true, altKey: false, metaKey: false }), 'Ctrl+Shift+Z');
});

test('zoomed in, the grid divides the beat, down to sixteenths of it', () => {
  assert.equal(gridStep(tempo, 200), 0.25); // a beat is 100 px: eighth notes, 50 px apart
  assert.equal(gridStep(tempo, 5000), 0.5 / 16);
  assert.equal(gridStep(tempo, 200, 7), 0.125, 'a finer grid setting');
  assert.equal(snap(0.3, tempo, 200), 0.25);
});

test('grab finds fade handles, edges and the body', () => {
  const v = new View();
  v.pps = 100;
  v.width = 1000;
  const clip = { id: 'a', lane: 0, at: 1, len: 4, fadeIn: 0, fadeOut: 1 };
  const top = v.y(0) + 2;
  const mid = v.y(0) + 40;
  assert.equal(grab([clip], v, 300, mid).part, 'body');
  assert.equal(grab([clip], v, 102, mid).part, 'start');
  assert.equal(grab([clip], v, 498, mid).part, 'end');
  assert.equal(grab([clip], v, 104, top + 3).part, 'fadeIn');
  assert.equal(grab([clip], v, 400, top + 3).part, 'fadeOut', 'at the fade-out point');
  assert.equal(grab([clip], v, 50, mid), null);
});

test('a box selects the clips it touches', () => {
  const v = new View();
  v.pps = 100;
  const clips = [
    { id: 'a', lane: 0, at: 0, len: 1 },
    { id: 'b', lane: 1, at: 2, len: 1 },
    { id: 'c', lane: 3, at: 0, len: 5 },
  ];
  const ids = boxed(clips, v, 50, v.y(0) + 5, 250, v.y(1) + 5).map((c) => c.id);
  assert.deepEqual(ids, ['a', 'b']);
});

test('take lanes under a track push the tracks below down and are found by y', async () => {
  const { View, TRACK_H, TAKE_H, RULER_H, hit } = await import('./view.js');
  const v = new View();
  v.setHidden(new Set(), 8);
  v.setTakes(new Map([[1, 3]]));
  assert.equal(v.y(0), RULER_H);
  assert.equal(v.y(1), RULER_H + TRACK_H);
  assert.equal(v.y(2), RULER_H + 2 * TRACK_H + 3 * TAKE_H, 'below the take lanes');
  assert.equal(v.y(9), RULER_H + 9 * TRACK_H + 3 * TAKE_H, 'past the last track too');
  assert.equal(v.lane(v.y(2) + 5), 2);
  assert.equal(v.lane(v.y(1) + TRACK_H + 5), 1, 'a take lane belongs to its track');
  assert.deepEqual(v.takeAt(v.y(1) + TRACK_H + TAKE_H + 2), { lane: 1, take: 1 });
  assert.equal(v.takeAt(v.y(1) + 10), null, 'the track\'s own row');
  assert.equal(v.extra(), 3 * TAKE_H);
  // A clip doesn't reach down into its track's take lanes.
  const clips = [{ id: 'a', lane: 1, at: 0, len: 10 }];
  v.scrollX = 0;
  assert.equal(hit(clips, v, 10, v.y(1) + 10)?.id, 'a');
  assert.equal(hit(clips, v, 10, v.y(1) + TRACK_H + 10), null);
  // Folded away: no take lanes.
  v.setHidden(new Set([1]), 8);
  v.setTakes(new Map([[1, 3]]));
  assert.equal(v.extra(), 0);
  v.setTakes(null);
  v.setHidden(new Set(), 8);
  assert.equal(v.y(2), RULER_H + 2 * TRACK_H);
});

test('two commands on one key: the last added that is available runs', () => {
  const c = new Commands();
  const ran = [];
  let busy = false;
  c.add({ id: 'home', name: 'Home', keys: ['Enter'], run: () => ran.push('home') });
  c.add({ id: 'promote', name: 'Promote', keys: ['Enter'], when: () => busy, run: () => ran.push('promote') });
  const ev = { key: 'Enter', code: 'Enter', ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
  c.key(ev);
  busy = true;
  c.key(ev);
  assert.deepEqual(ran, ['home', 'promote']);
});

test('the grid, snapping and bar.beat follow the tempo map', () => {
  // 120 bpm for two bars (4 s), then 60 in 3/4 from bar 3: bars at 0, 2, 4, 7, 10 s.
  const t = { bpm: 120, beats: 4, startOffset: 0, points: [{ b: 8, bpm: 60 }], sigs: [{ bar: 3, beats: 3 }] };
  const bars = gridLines(t, 0, 10.5, 10).filter((g) => g.bar);
  assert.deepEqual(bars.map((g) => [g.t, g.n]), [[0, 1], [2, 2], [4, 3], [7, 4], [10, 5]]);
  const beats = gridLines(t, 3, 6, 100); // a beat is 50 px at 120, 100 px at 60
  assert.ok(beats.some((g) => g.t === 4 && g.bar));
  assert.ok(beats.some((g) => g.t === 5 && !g.bar));
  assert.equal(barBeat(4.5, t), '3.1');
  assert.equal(barBeat(5, t), '3.2');
  assert.equal(barBeat(7, t), '4.1');
  assert.equal(snap(5.4, t, 100), 5.5, 'half beats at 60 bpm: half seconds');
  assert.equal(snap(1.3, t, 100), 1.5);
  assert.deepEqual(gridUnit(t, 10, 0), { bars: 1 });
});

test('a 7/8 bar grid: bar lines every three and a half quarters, beats in eighths', () => {
  // 4/4 for a bar, then 7/8 from bar 2, at 120: bar 2 starts at 2 s and lasts 1.75 s.
  const t = { bpm: 120, beats: 4, startOffset: 0, sigs: [{ bar: 2, beats: 7, unit: 8 }] };
  const bars = gridLines(t, 0, 6, 10).filter((g) => g.bar).map((g) => g.t);
  assert.deepEqual(bars, [0, 2, 3.75, 5.5]);
  // Zoomed in on bar 2: a line each eighth (0.25 s), the bar's first marked.
  const lines = gridLines(t, 2, 3.75 - 1e-6, 60);
  assert.deepEqual(lines.map((g) => g.t), [2, 2.25, 2.5, 2.75, 3, 3.25, 3.5]);
  assert.deepEqual(lines.map((g) => g.bar), [true, false, false, false, false, false, false]);
  assert.equal(gridUnit(t, 60, 2.1).beats, 0.5);
  // Counted in eighths: 3.5 s is bar 2's seventh eighth; 3.75 s is bar 3.
  assert.equal(barBeat(3.5, t), '2.7');
  assert.equal(barBeat(3.75, t), '3.1');
  // Snapping finds the bar line at 3.75 s (half a quarter off the quarter grid).
  assert.equal(snap(3.74, t, 60), 3.75);
  // A steady 7/8 song snaps to eighths too.
  const s = { bpm: 120, beats: 7, unit: 8, startOffset: 0 };
  assert.equal(gridStep(s, 60), 0.25);
  assert.equal(snap(1.76, s, 60), 1.75);
});
