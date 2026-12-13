// node --test app/web/lite/smf.test.mjs
// Standard MIDI Files: type 0 and 1 read (running status, note-on velocity 0, SMPTE refused
// nothing), type 1 written with the tempo map, and back again.
import test from 'node:test';
import assert from 'node:assert/strict';
import { parseSmf, smfToSong, partClip, writeSmf, tempoEvents, controllerSteps, clipPart, midiExport, PPQ, writeTempoSmf, tempoFileName, fileTempo } from './smf.js';
import * as L from '../../../core/lite.js';

const vlq = (v) => { const o = [v & 0x7f]; while ((v >>= 7) > 0) o.unshift((v & 0x7f) | 0x80); return o; };
const chunk = (id, body) => [...id].map((c) => c.charCodeAt(0)).concat([(body.length >>> 24) & 255, (body.length >>> 16) & 255, (body.length >>> 8) & 255, body.length & 255], body);
const file = (format, division, tracks) => new Uint8Array([...chunk('MThd', [0, format, 0, tracks.length, division >> 8, division & 255]), ...tracks.flatMap((t) => chunk('MTrk', t))]);

// A type 0 file at 96 ticks a beat: 100 bpm, 3/4, two channels in one track with running status.
const type0 = () => file(0, 96, [[
  0, 0xff, 0x03, 4, ...[...'Riff'].map((c) => c.charCodeAt(0)),
  0, 0xff, 0x51, 3, 0x09, 0x27, 0xc0, // 600000 µs: 100 bpm
  0, 0xff, 0x58, 4, 3, 2, 24, 8, // 3/4
  0, 0x90, 60, 100, // C4 on, channel 1
  0, 64, 90, // running status: E4 on
  0, 0x99, 36, 120, // kick on channel 10
  ...vlq(48), 0x89, 36, 0, // kick off
  ...vlq(48), 0x90, 60, 0, // C4 off by velocity 0
  0, 64, 0, // E4 off (running status)
  0, 0xb0, 1, 64, // mod wheel
  ...vlq(96), 0xe0, 0, 0x60, // bend up
  ...vlq(192), 0xff, 0x51, 3, 0x07, 0xa1, 0x20, // 500000 µs: 120 bpm at beat 4
  0, 0xff, 0x2f, 0,
]]);

test('a type 0 file: its channels become tracks, with its tempo and time signature', () => {
  const smf = parseSmf(type0());
  assert.equal(smf.format, 0);
  assert.equal(smf.ppq, 96);
  const s = smfToSong(smf, 'riff');
  assert.deepEqual(s.tempo, { bpm: 100, beats: 3, unit: 4, ramp: false, points: [{ b: 4, bpm: 120 }], sigs: [] });
  assert.equal(s.tracks.length, 2);
  assert.equal(s.tracks[0].name, 'Riff 1');
  assert.equal(s.tracks[1].name, 'Riff 10');
  assert.deepEqual(s.tracks[0].notes, [{ p: 60, t: 0, d: 1, v: 100 }, { p: 64, t: 0, d: 1, v: 90 }]);
  assert.deepEqual(s.tracks[1].notes, [{ p: 36, t: 0, d: 0.5, v: 120 }]);
  assert.equal(s.tracks[1].channel, 9);
  assert.deepEqual(s.tracks[0].cc.cc1, [[1, 64]]);
  assert.deepEqual(s.tracks[0].cc.bend, [[2, (0x60 << 7) - 8192]]);
  assert.equal(s.notes, 3);
});

test('a type 1 file round-trips through writing: notes, controllers, tempo steps and meters', () => {
  const tempo = L.tempoOf({ tempo: { bpm: 97, beats: 4, points: [{ b: 16, bpm: 133.5 }], sigs: [{ bar: 5, beats: 3 }, { bar: 7, beats: 4 }] } });
  const notes = [{ p: 60, t: 0, d: 0.5, v: 100 }, { p: 67, t: 17.25, d: 2, v: 1 }, { p: 72, t: 17.25, d: 0.125, v: 127 }];
  const bytes = writeSmf({ name: 'Song', tempo, tracks: [{ name: 'Keys', channel: 0, notes, cc: { cc74: [[0, 10], [0.5, 10]], press: [[1, 50]] } }, { name: 'Drums', channel: 9, notes: [{ p: 36, t: 3, d: 0.25, v: 110 }] }] });
  const smf = parseSmf(bytes);
  assert.equal(smf.format, 1);
  assert.equal(smf.ppq, PPQ);
  assert.equal(smf.tracks.length, 3, 'a conductor track, then a track a part');
  const s = smfToSong(smf);
  assert.deepEqual(s.tempo, { bpm: 97, beats: 4, unit: 4, ramp: false, points: [{ b: 16, bpm: 133.5 }], sigs: [{ bar: 5, beats: 3 }, { bar: 7, beats: 4 }] });
  assert.deepEqual(s.tracks.map((t) => t.name), ['Keys', 'Drums']);
  assert.deepEqual(s.tracks[0].notes, [...notes].sort((a, b) => a.t - b.t || a.p - b.p));
  assert.deepEqual(s.tracks[0].cc.cc74, [[0, 10]]);
  assert.deepEqual(s.tracks[0].cc.press, [[1, 50]]);
  assert.equal(s.tracks[1].channel, 9);
});

// The referee's repro (M20 bug 4): a type 0 file at 120 bpm in 7/8 with a note on each downbeat.
const sevenEight = () => file(0, 96, [[
  0, 0xff, 0x51, 3, 0x07, 0xa1, 0x20, // 120 bpm
  0, 0xff, 0x58, 4, 7, 3, 12, 8, // 7/8
  ...[0, 1, 2, 3].flatMap((i) => [...vlq(i ? 336 - 48 : 0), 0x90, 60, 100, ...vlq(48), 0x80, 60, 0]),
  0, 0xff, 0x2f, 0,
]]);

test('a 7/8 file imports on the grid, every downbeat on a bar line, and round-trips', () => {
  const s = smfToSong(parseSmf(sevenEight()), 'odd');
  assert.deepEqual(s.warnings, []);
  assert.deepEqual(s.tempo, { bpm: 120, beats: 7, unit: 8, ramp: false, points: [], sigs: [] });
  assert.deepEqual(s.tracks[0].notes.map((n) => n.t), [0, 3.5, 7, 10.5]);
  const tempo = L.tempoOf({ tempo: s.tempo });
  const map = L.tempoMap(tempo);
  for (const n of s.tracks[0].notes) assert.equal(L.barAt(map, n.t).b0, n.t, `beat ${n.t} starts a bar`);
  assert.deepEqual(s.tracks[0].notes.map((n) => L.barAt(map, n.t).bar), [0, 1, 2, 3]);
  // Written back: 7/8 (bottom 2^3, 12 clocks a click), then 5/16 and 3/4 from later bars.
  const more = L.tempoOf({ tempo: { ...s.tempo, sigs: [{ bar: 3, beats: 5, unit: 16 }, { bar: 4, beats: 3 }] } });
  const bytes = writeSmf({ name: 'Odd', tempo: more, tracks: [{ name: 'Keys', channel: 0, notes: s.tracks[0].notes }] });
  const back = parseSmf(bytes);
  assert.deepEqual(back.sigs.map((x) => [x.num, x.den]), [[7, 8], [5, 16], [3, 4]]);
  assert.deepEqual(back.sigs.map((x) => x.tick / PPQ), [0, 7, 8.25]);
  const again = smfToSong(back);
  assert.deepEqual(again.tempo.sigs, [{ bar: 3, beats: 5, unit: 16 }, { bar: 4, beats: 3 }]);
  assert.equal(again.tempo.unit, 8);
  assert.deepEqual(again.tracks[0].notes, s.tracks[0].notes);
  // A bottom the song doesn't keep is brought to the nearest, and says so.
  const odd = smfToSong({ ...parseSmf(sevenEight()), sigs: [{ tick: 0, num: 7, den: 32 }] });
  assert.deepEqual(odd.warnings, ['7/32 is kept as 7/16']);
});

test('an imported part lands on its bars', () => {
  const map = L.tempoMap(L.tempoOf({ tempo: { bpm: 120, beats: 4 } }));
  const c = partClip({ notes: [{ p: 60, t: 5, d: 4, v: 90 }], cc: { cc1: [[4, 3], [6, 9]] }, first: 5, last: 9 }, map);
  assert.equal(c.at, 2, 'bar 2');
  assert.equal(c.len, 4, 'to the end of bar 3');
  assert.deepEqual(c.notes, [{ p: 60, t: 1, d: 4, v: 90 }]);
  assert.deepEqual(c.cc.cc1, [[0, 3], [2, 9]]);
});

test('a ramp is written as steps that land where the ramp puts each beat', () => {
  const tempo = L.tempoOf({ tempo: { bpm: 90, beats: 4, ramp: true, points: [{ b: 64, bpm: 140 }, { b: 128, bpm: 140, ramp: true }, { b: 256, bpm: 100 }] } });
  const map = L.tempoMap(tempo);
  const ev = tempoEvents(tempo, 300);
  assert.ok(ev.length > 1000 && ev.length < 4000, `${ev.length} steps`);
  // The file's own time of beat b: the sum of its steps.
  const fileTime = (b) => {
    let t = 0;
    ev.forEach((e, i) => { const end = Math.min(b, ev[i + 1]?.b ?? Infinity); if (end > e.b) t += ((end - e.b) * e.uspq) / 1e6; });
    return t;
  };
  for (const b of [16, 64, 100, 128, 200, 256, 300]) assert.ok(Math.abs(fileTime(b) - L.timeAt(map, b)) < 2e-6, `beat ${b}: ${fileTime(b)} against ${L.timeAt(map, b)}`);
  // And back: a file read in lands every bar within a sample of where the song had it.
  const back = smfToSong(parseSmf(writeSmf({ tempo, tracks: [{ name: 'x', channel: 0, notes: [{ p: 60, t: 0, d: 1, v: 99 }] }] })));
  assert.deepEqual({ bpm: back.tempo.bpm, ramp: back.tempo.ramp, points: back.tempo.points }, { bpm: tempo.bpm, ramp: true, points: tempo.points }, 'its ramps come back as ramps');
  const map2 = L.tempoMap(L.tempoOf({ tempo: back.tempo }));
  for (const b of [64, 128, 256]) assert.ok(Math.abs(L.timeAt(map2, b) - L.timeAt(map, b)) * 48000 < 1, `bar at beat ${b}`);
});

test('controller lines become values every 1/32 beat where they change', () => {
  assert.deepEqual(controllerSteps([[0, 0], [1, 0]]), [[0, 0]], 'a held value is sent once');
  const s = controllerSteps([[0, 0], [1, 127]]);
  assert.equal(s[0][1], 0);
  assert.equal(s.at(-1)[1], 127);
  assert.ok(s.length >= 32 && s.length <= 34);
});

test('the song, a track and a clip export with their notes on the right beats', () => {
  const room = { title: 'Demo', tempo: { bpm: 120, beats: 4 } };
  const clip = { id: 'x', lane: 1, at: 2, len: 2, offset: 1, name: 'Hook', notes: [{ p: 60, t: 0, d: 1, v: 100 }, { p: 62, t: 1, d: 8, v: 100 }, { p: 64, t: 4, d: 1, v: 100 }], cc: {} };
  assert.deepEqual(clipPart(clip, L.tempoMap(L.tempoOf(room))).notes, [{ p: 62, t: 4, d: 4, v: 100 }, { p: 64, t: 7, d: 1, v: 100 }], 'from its offset, cut at its end');
  const tracks = [{ name: 'A' }, { name: 'Lead', instrumentKind: 'drums' }];
  const song = midiExport({ kind: 'song' }, { room, clips: [clip], tracks });
  assert.equal(song.tracks[0].name, 'Lead');
  assert.equal(song.tracks[0].channel, 9);
  const one = midiExport({ kind: 'clip', clip }, { room, clips: [clip], tracks });
  assert.deepEqual(one.tracks[0].notes, [{ p: 62, t: 0, d: 4, v: 100 }, { p: 64, t: 3, d: 1, v: 100 }]);
  assert.equal(midiExport({ kind: 'track', lane: 0 }, { room, clips: [clip], tracks }), null, 'nothing on track A');
  const bytes = writeSmf(song);
  assert.equal(smfToSong(parseSmf(bytes)).tracks[0].notes[0].t, 4);
});

test('what isn\'t a MIDI file says so', () => {
  assert.throws(() => parseSmf(new Uint8Array([1, 2, 3])), /not a MIDI file/);
  assert.throws(() => parseSmf(file(2, 96, [[0, 0xff, 0x2f, 0]])), /type 2/);
});

test('importing a file adds its parts as MIDI tracks on free lanes, with its tempo map; exporting gives it back', async () => {
  const M = await import('../../../core/model.js');
  const { importMidi, exportMidi, freeLanes } = await import('./midifile.js');
  // The page's song (song.js on ripple-song: importMidi is its command).
  const { Song } = await import('./song.js');
  const song = new Song(new Proxy({ native: false }, { get: (t, k) => (k in t ? t[k] : () => undefined) }));
  song.newSong('Imported');
  await song.addClip({ lane: 0, at: 0, media: 'm1', mime: 'audio/wav', seconds: 4, takeName: 'Take 1', text: 'Audio' });
  const { world } = song;
  const room = { id: song.roomId };
  const tempo = L.tempoOf({ tempo: { bpm: 100, beats: 3, ramp: true, points: [{ b: 12, bpm: 130 }] } });
  const bytes = writeSmf({ tempo, tracks: [{ name: 'Bass', channel: 0, notes: [{ p: 40, t: 3, d: 1, v: 90 }], cc: { cc1: [[3, 20]] } }, { name: 'Kit', channel: 9, notes: [{ p: 36, t: 0, d: 0.5, v: 100 }] }] });
  const r = await importMidi(song, bytes, 'groove.mid', 0);
  assert.deepEqual(r, { tracks: 2, notes: 2, tempo: true, warnings: [] });
  const t = L.tempoOf(song.room);
  assert.deepEqual([t.bpm, t.beats, t.ramp, t.points], [100, 3, true, [{ b: 12, bpm: 130 }]]);
  const tracks = L.tracksOf(world, room.id);
  assert.equal(tracks[1].name, 'Bass', 'lane 0 has audio: the parts start on lane 1');
  assert.ok(tracks[1].instrument && tracks[2].instrument);
  const clips = L.midiClipsOf(world, room.id);
  const bass = clips.find((c) => c.lane === 1);
  assert.ok(Math.abs(bass.at - L.timeAt(L.tempoMapOf(song.room), 3)) <= 0.0005, 'on bar 2 (3/4; clips keep their place to the millisecond)');
  assert.deepEqual(bass.notes.map((n) => [n.p, n.t, n.d]), [[40, 0, 1]]);
  assert.deepEqual(bass.cc.cc1, [[0, 20]]);
  const out = exportMidi(song, tracks, { kind: 'song' });
  assert.equal(out.name, 'Imported.mid');
  const again = smfToSong(parseSmf(out.bytes));
  assert.deepEqual(again.tracks.map((x) => [x.name, x.notes[0].t]), [['Bass', 3], ['Kit', 0]]);
  assert.deepEqual(again.tempo.points, [{ b: 12, bpm: 130 }]);
  assert.equal(exportMidi(song, tracks, { kind: 'clip', id: bass.id }).name, 'Bass.mid');
  assert.equal(exportMidi(song, tracks, { kind: 'track', lane: 0 }), null, 'no MIDI on the audio track');
  assert.deepEqual(freeLanes([{}, { group: true }, {}], [{ lane: 0 }], 0, 2), [2, 3]);
});

// Seconds from the file's start to `tick`, by its tempo events (500000 µs a beat before the first).
function fileSeconds(smf, tick) {
  let s = 0, at = 0, u = 500000;
  for (const e of smf.tempos) {
    if (e.tick >= tick) break;
    s += ((e.tick - at) / smf.ppq) * u / 1e6;
    at = e.tick;
    u = e.uspq;
  }
  return s + ((tick - at) / smf.ppq) * u / 1e6;
}

test('Export Tempo and Time Signatures: the range\'s tempo map and meters, no notes, lined up with the audio', () => {
  // 120 bpm from a 0.25 s start offset, a ramp from beat 8 to 140 at beat 16, then steady; 3/4
  // from bar 5, 7/8 from bar 9.
  const tempo = { bpm: 120, beats: 4, startOffset: 0.25, points: [{ b: 8, bpm: 120, ramp: true }, { b: 16, bpm: 140 }], sigs: [{ bar: 5, beats: 3 }, { bar: 9, beats: 7, unit: 8 }] };
  const map = L.tempoMap(L.tempoOf({ tempo }));
  for (const [start, end] of [[0, 30], [1.3, 20], [L.timeAt(map, 16), L.timeAt(map, 40)]]) {
    const bytes = writeTempoSmf({ name: 'Song', tempo, start, end });
    const smf = parseSmf(bytes);
    assert.equal(smf.format, 1);
    assert.equal(smf.tracks.length, 1);
    assert.equal(smf.tracks[0].name, 'Song');
    assert.equal(smf.tracks[0].events.length, 0, 'no notes');
    const b0 = L.beatAt(map, start), b1 = L.beatAt(map, end);
    // The file lasts as long as the audio.
    assert.ok(Math.abs(fileSeconds(smf, smf.tracks[0].end) - (end - start)) < 0.002, `${start}..${end}: lasts ${fileSeconds(smf, smf.tracks[0].end)}`);
    // Every bar line in the range falls in the file where the audio has it (within a millisecond).
    let worst = 0;
    for (let bar = 0; L.barBeatOf(map, bar) < b1; bar++) {
      const b = L.barBeatOf(map, bar);
      if (b < b0) continue;
      const tk = Math.round((b - b0) * PPQ);
      worst = Math.max(worst, Math.abs(fileSeconds(smf, tk) - (L.timeAt(map, b) - start)));
    }
    assert.ok(worst < 0.001, `${start}..${end}: bars off by up to ${(worst * 1000).toFixed(3)} ms`);
    // The meter in force at the start at tick 0, then each change in the range where its bar is.
    const want = [{ tick: 0, ...(({ num, unit }) => ({ num, den: unit }))(L.barAt(map, b0 + 1e-9)) }];
    for (const g of tempo.sigs) {
      const b = L.barBeatOf(map, g.bar - 1);
      if (b > b0 && b < b1) want.push({ tick: Math.round((b - b0) * PPQ), num: g.beats, den: g.unit || 4 });
    }
    assert.deepEqual(smf.sigs, want, `${start}..${end}: meters`);
  }
  // From bar one, the file reads back as the song's own tempo map (the ramp and all).
  const whole = parseSmf(writeTempoSmf({ name: 'Song', tempo: { ...tempo, startOffset: 0 }, start: 0, end: 40 }));
  const back = fileTempo(whole.tempos.map((e) => ({ b: e.tick / whole.ppq, uspq: e.uspq })));
  assert.deepEqual(back, [{ b: 0, bpm: 120 }, { b: 8, bpm: 120, ramp: true }, { b: 16, bpm: 140 }]);
  assert.equal(tempoFileName('Demo song'), 'Demo song tempo.mid');
});
