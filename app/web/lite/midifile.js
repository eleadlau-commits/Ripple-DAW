// MIDI files in the song (smf.js does the bytes): Import a MIDI file (or drop one on the
// timeline) adds its parts as MIDI tracks with the file's tempo map and time signatures, in
// one undoable change; Export writes the selected MIDI clip, the selected track or the whole
// song as a type 1 file with the tempo map.

import * as L from '../../../core/lite.js';
import { parseSmf, smfToSong, writeSmf, midiExport } from './smf.js';

export const isMidiFile = (f) => /\.(mid|midi|smf|kar|rmi)$/i.test(f?.name || '') || /midi/.test(f?.type || '');

// Lanes for `count` new parts from `lane` on: tracks with nothing on them (no clips, not a
// group), as many as the song can still have. [lane]. (The oracle of ripple-song's importMidi,
// core/tests/song-place.test.js; the page asks Rust.)
export function freeLanes(tracks, clips, lane, count) {
  const used = new Set(clips.map((c) => c.lane));
  const out = [];
  for (let l = Math.max(0, lane); l < L.MAX_TRACKS && out.length < count; l++) {
    if (!used.has(l) && !tracks[l]?.group) out.push(l);
  }
  return out;
}

// Imports a MIDI file's bytes into the song (`song` song.js). Resolves with { tracks, notes,
// tempo (whether the file's tempo map came in), warnings }.
export async function importMidi(song, bytes, fileName, lane = 0) {
  const name = String(fileName || 'MIDI').replace(/\.[a-z0-9]+$/i, '').slice(0, 60) || 'MIDI';
  const file = smfToSong(parseSmf(bytes), name);
  if (!file.tracks.length) throw new Error(`${fileName} has no notes`);
  // The tempo map, the free tracks, their names and the clips in Rust (importMidi: smf.js's
  // partClip and freeLanes, there); each track then given the synth if it has no instrument
  // (a track's own instrument isn't a Rust command yet), in the same step.
  const parts = file.tracks.map((p) => ({ name: p.name, notes: p.notes, cc: p.cc, first: p.first, last: p.last }));
  const made = await song.commandAnd('Import MIDI file', { cmd: 'importMidi', lane, tempo: file.tempo || null, parts }, (w, r, res) => {
    for (const l of res?.lanes || []) if (!L.tracksOf(w, r)[l]?.instrument) L.setTrack(w, r, l, { instrument: L.synthOf(null) });
  });
  const placed = made?.placed || 0;
  const warnings = [...file.warnings];
  if (placed < file.tracks.length) warnings.push(`${file.tracks.length - placed} parts left out: the song has ${L.MAX_TRACKS} tracks at most`);
  return { tracks: placed, notes: file.notes, tempo: !!file.tempo, warnings };
}

// The bytes and file name for exporting `what` ({ kind: 'clip', id } | { kind: 'track', lane }
// | { kind: 'song' }), or null when there is no MIDI there.
export function exportMidi(song, tracks, what) {
  const clips = L.midiClipsOf(song.world, song.roomId);
  const w = what.kind === 'clip' ? { kind: 'clip', clip: clips.find((c) => c.id === what.id) } : what;
  if (w.kind === 'clip' && !w.clip) return null;
  const data = midiExport(w, { room: song.room, clips, tracks });
  if (!data) return null;
  const name = `${data.name}`.replace(/[\\/:*?"<>|\x00-\x1f]+/g, ' ').replace(/\s+/g, ' ').trim() || 'MIDI';
  return { name: `${name}.mid`, bytes: writeSmf(data), tracks: data.tracks.length };
}
