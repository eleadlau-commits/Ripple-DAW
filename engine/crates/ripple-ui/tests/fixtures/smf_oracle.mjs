// node engine/crates/ripple-ui/tests/fixtures/smf_oracle.mjs > engine/crates/ripple-ui/tests/fixtures/smf_oracle.json
// The page's smf.js (the spec) on a few songs and files: what ripple-ui's port (src/midifile/smf.rs)
// must give byte for byte (tests/n7d_smf.rs).
import * as S from '../../../../../app/web/lite/smf.js';
import * as L from '../../../../../core/lite.js';

const hex = (b) => Buffer.from(b).toString('hex');
const writes = [
  { name: 'Song', tempo: { bpm: 97, beats: 4, points: [{ b: 16, bpm: 133.5 }], sigs: [{ bar: 5, beats: 3 }, { bar: 7, beats: 4 }] },
    tracks: [{ name: 'Keys', channel: 0, notes: [{ p: 60, t: 0, d: 0.5, v: 100 }, { p: 67, t: 17.25, d: 2, v: 1 }, { p: 72, t: 17.25, d: 0.125, v: 127 }], cc: { cc74: [[0, 10], [0.5, 90]], press: [[1, 50]], bend: [[2, -300], [3, 4000]] } },
      { name: 'Drums é', channel: 9, notes: [{ p: 36, t: 3, d: 0.25, v: 110 }] }] },
  { name: 'Ramp', tempo: { bpm: 90, beats: 4, ramp: true, points: [{ b: 16, bpm: 140 }, { b: 24, bpm: 140, ramp: true }, { b: 40, bpm: 100 }] },
    tracks: [{ name: 'x', channel: 0, notes: [{ p: 60, t: 0, d: 1, v: 99 }, { p: 62, t: 44, d: 4, v: 80 }] }] },
  { name: 'Odd', tempo: { bpm: 120, beats: 7, unit: 8, sigs: [{ bar: 3, beats: 5, unit: 16 }, { bar: 4, beats: 3 }], startOffset: 0.3 },
    tracks: [{ name: 'Keys', channel: 0, notes: [{ p: 60, t: 0, d: 0.5, v: 100 }, { p: 60, t: 3.5, d: 0.5, v: 100 }] }] },
];
const out = { writes: [], reads: [], exports: [] };
for (const w of writes) {
  const tempo = L.tempoOf({ tempo: w.tempo });
  const bytes = S.writeSmf({ name: w.name, tempo, tracks: w.tracks });
  out.writes.push({ input: w, bytes: hex(bytes) });
  out.reads.push({ bytes: hex(bytes), song: S.smfToSong(S.parseSmf(bytes), 'file') });
}
// A clip, a track and the song of a room.
const room = { title: 'Demo', tempo: { bpm: 120, beats: 4, points: [{ b: 8, bpm: 90, ramp: true }, { b: 16, bpm: 140 }] } };
const clips = [
  { id: 'x', lane: 1, at: 2, len: 2, offset: 1, name: 'Hook', notes: [{ p: 60, t: 0, d: 1, v: 100 }, { p: 62, t: 1, d: 8, v: 100 }, { p: 64, t: 4, d: 1, v: 100 }], cc: { cc1: [[1, 0], [3, 127]] } },
  { id: 'y', lane: 1, at: 6, len: 4, offset: 0, name: '', notes: [{ p: 48, t: 0.5, d: 1, v: 70 }], cc: {} },
  { id: 'z', lane: 3, at: 9, len: 3, offset: 0, name: 'Kick', notes: [{ p: 36, t: 0, d: 0.25, v: 120 }, { p: 36, t: 1, d: 0.25, v: 110 }], cc: {} },
];
const tracks = [{ name: 'A' }, { name: 'Lead' }, { name: 'C' }, { name: 'Beat', instrumentKind: 'drums' }];
for (const what of [{ kind: 'song' }, { kind: 'track', lane: 1 }, { kind: 'track', lane: 3 }, { kind: 'clip', clip: clips[0] }, { kind: 'clip', clip: clips[2] }]) {
  const data = S.midiExport(what, { room, clips: L.midiClipsOf({ rooms: [{ id: 'r', ...room, midi: clips }] }, 'r'), tracks });
  out.exports.push({ what: what.kind === 'clip' ? { kind: 'clip', id: what.clip.id } : what, name: data.name, bytes: hex(S.writeSmf(data)) });
}
out.room = room;
out.clips = clips;
out.tracks = tracks;
console.log(JSON.stringify(out));
