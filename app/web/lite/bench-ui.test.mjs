// The UI benchmark's song and script are the native prototype's (engine/proto/native-ui):
// the same generator gives the same notes, and the script reaches the same places.
import test from 'node:test';
import assert from 'node:assert/strict';
import { benchSong, viewAt, stats, TRACKS, TRACK_H, RULER_H } from './bench-ui.js';

test('the song matches the prototype note for note at both ends', () => {
  const s = benchSong();
  assert.equal(s.length, 500);
  assert.ok(s.every((t) => t.clips.length === 24 && t.clips.every((c) => c.notes.length === 32)));
  assert.deepEqual(s[0].clips[0].notes.slice(0, 4).map((n) => [n.d, n.p]), [[1.25, 52], [1.25, 70], [1, 54], [0.75, 56]]);
  const last = s[499].clips[23].notes[31];
  assert.deepEqual([last.d, last.p], [1.25, 69]);
});

test('the script scrolls to the bottom, zooms eightfold and moves along the song', () => {
  const h = 900;
  assert.ok(Math.abs(viewAt(240, h).scrollY - (TRACKS * TRACK_H - (h - RULER_H))) < 1);
  assert.ok(Math.abs(viewAt(660, h).ppb - 96) < 0.5);
  assert.ok(viewAt(1199, h).scrollX > 590);
});

test('stats are quantiles', () => {
  const v = Array.from({ length: 100 }, (_, i) => i + 1);
  assert.equal(stats(v).p50, 51);
});
