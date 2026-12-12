// Seeded random songs and edits for the robustness tests (fuzz.test.js, app/web/lite/props.test.mjs):
// a small, fast RNG, a library of edits a person can make (each through core/lite.js, as the
// page makes them), and a rich song built from them to fuzz.
import * as M from '../model.js';
import * as L from '../lite.js';
import { DEVICE_KINDS } from '../devices/index.js';

// Mulberry32: the same numbers for the same seed, everywhere.
export function rng(seed) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  next.int = (n) => Math.floor(next() * n);
  next.pick = (list) => list[Math.floor(next() * list.length)];
  next.range = (lo, hi) => lo + next() * (hi - lo);
  return next;
}

const kinds = (role) => Object.keys(DEVICE_KINDS).filter((k) => DEVICE_KINDS[k].role === role && k !== 'plugin');
export const AUDIO_DEVICES = ['eq', 'comp', 'reverb', 'delay', 'saturator', 'gate', 'utility', 'chorus', 'rack', ...kinds('audio').slice(0, 40)]
  .filter((k, i, a) => DEVICE_KINDS[k] && a.indexOf(k) === i);
export const INSTRUMENTS = L.INSTRUMENT_KINDS;
export const MIDI_DEVICES = kinds('midi');

// A short silent WAV's file (the song keeps its files as base64).
export const SILENCE = { mime: 'audio/wav', data: 'UklGRjQAAABXQVZFZm10IBAAAAABAAEAgLsAAAB3AQACABAAZGF0YRAAAAAAAAAAAAAAAAAAAAAAAAAA' };

const lanesOf = (w, r) => L.tracksOf(w, r).length;
const anyLane = (w, r, R) => R.int(Math.max(1, lanesOf(w, r)));
const devicesOf = (w, r, lane) => L.ownerOf(w, r, lane)?.devices || [];
const flat = (list) => list.flatMap((d) => [d, ...(d.chains || []).flatMap((c) => flat(c.devices || []))]);
const notes = (R) => Array.from({ length: 1 + R.int(6) }, () => ({ p: 36 + R.int(48), t: R.int(16) / 4, d: 0.25 + R.int(4) / 4, v: 1 + R.int(127) }));
const midiIds = (w, r) => (M.roomOf(w, r)?.midi || []).map((c) => c.id);
const audioIds = (w, r) => L.clipsOf(w, r).map((c) => c.id);
const scenes = (w, r) => L.sessionOf(M.roomOf(w, r)).scenes;

// Each edit: [name, (w, roomId, R) => …], made as one undo step. Some do nothing in some songs
// (an edit with nothing to work on): that is a step that leaves the song as it was.
export const EDITS = [
  ['insert audio track', (w, r, R) => L.insertTrack(w, r, anyLane(w, r, R), {})],
  ['insert MIDI track', (w, r, R) => L.insertTrack(w, r, anyLane(w, r, R), { midi: true })],
  ['delete track', (w, r, R) => lanesOf(w, r) > 2 && L.deleteTracks(w, r, [anyLane(w, r, R)])],
  ['move tracks', (w, r, R) => L.moveTracks(w, r, [anyLane(w, r, R)], anyLane(w, r, R))],
  ['group tracks', (w, r, R) => { const a = anyLane(w, r, R); return L.groupTracks(w, r, [a, a + 1]); }],
  ['ungroup', (w, r, R) => { const g = L.tracksOf(w, r).findIndex((t) => t.group); return g >= 0 && L.ungroup(w, r, g); }],
  ['gain', (w, r, R) => L.setTrack(w, r, anyLane(w, r, R), { gain: R.range(0, 1.5) })],
  ['pan', (w, r, R) => L.setTrack(w, r, anyLane(w, r, R), { pan: R.range(-1, 1) })],
  ['mute', (w, r, R) => L.setTrack(w, r, anyLane(w, r, R), { mute: R() < 0.5 })],
  ['solo', (w, r, R) => L.setTrack(w, r, anyLane(w, r, R), { solo: R() < 0.3 })],
  ['arm', (w, r, R) => L.setTrack(w, r, anyLane(w, r, R), { arm: R() < 0.5 })],
  ['rename track', (w, r, R) => L.setTrack(w, r, anyLane(w, r, R), { name: `T${R.int(99)}` })],
  ['send', (w, r, R) => L.setTrack(w, r, anyLane(w, r, R), { sends: [R(), R()] })],
  ['deactivate', (w, r, R) => L.setTrack(w, r, anyLane(w, r, R), { active: R() < 0.7 })],
  ['instrument', (w, r, R) => L.setInstrument(w, r, anyLane(w, r, R), R.pick(INSTRUMENTS))],
  ['add device', (w, r, R) => L.insertDevice(w, r, anyLane(w, r, R), R.pick(AUDIO_DEVICES), {})],
  ['add MIDI effect', (w, r, R) => MIDI_DEVICES.length && L.insertDevice(w, r, anyLane(w, r, R), R.pick(MIDI_DEVICES), { index: 0 })],
  ['remove device', (w, r, R) => { const lane = anyLane(w, r, R); const d = R.pick(devicesOf(w, r, lane)); return d && L.deleteDevice(w, r, lane, d.id); }],
  ['move device', (w, r, R) => { const lane = anyLane(w, r, R); const d = R.pick(devicesOf(w, r, lane)); return d && L.placeDevice(w, r, lane, d.id, R.int(4)); }],
  ['duplicate device', (w, r, R) => { const lane = anyLane(w, r, R); const d = R.pick(devicesOf(w, r, lane)); return d && L.duplicateDevice(w, r, lane, d.id); }],
  ['device off', (w, r, R) => { const lane = anyLane(w, r, R); const d = R.pick(flat(devicesOf(w, r, lane))); return d && L.setDevice(w, r, lane, d.id, { on: R() < 0.5 }); }],
  ['rack chain', (w, r, R) => { const lane = anyLane(w, r, R); const d = flat(devicesOf(w, r, lane)).find((x) => L.isRackKind(x.kind)); return d && L.addRackChain(w, r, lane, d.id); }],
  ['macro', (w, r, R) => { const lane = anyLane(w, r, R); const d = flat(devicesOf(w, r, lane)).find((x) => L.isRackKind(x.kind)); return d && L.setMacro(w, r, lane, d.id, R.int(8), { value: R() }); }],
  ['automation', (w, r, R) => L.setAutomation(w, r, anyLane(w, r, R), R.pick(['gain', 'pan']), [[0, R()], [R.range(1, 8), R()], [R.range(9, 20), R()]])],
  ['clear automation', (w, r, R) => L.setAutomation(w, r, anyLane(w, r, R), 'gain', [])],
  ['add MIDI clip', (w, r, R) => L.addMidiClip(w, r, { lane: anyLane(w, r, R), at: R.int(16), len: 1 + R.int(8), notes: notes(R) })],
  ['edit notes', (w, r, R) => { const id = R.pick(midiIds(w, r)); return id && L.updateMidi(w, id, { notes: notes(R) }); }],
  ['move MIDI clip', (w, r, R) => { const id = R.pick(midiIds(w, r)); return id && L.updateMidi(w, id, { at: R.int(20), lane: anyLane(w, r, R) }); }],
  ['remove MIDI clip', (w, r, R) => { const id = R.pick(midiIds(w, r)); return id && L.removeClip(w, id); }],
  ['add audio clip', (w, r, R) => M.makeItem(w, r, { kind: 'memo', media: 'm-fuzz', mime: 'audio/wav', seconds: 2, takeName: 'Take 1', text: 'Clip', at: R.int(20), lane: anyLane(w, r, R) })],
  ['move clip', (w, r, R) => { const id = R.pick(audioIds(w, r)); return id && L.moveClip(w, id, { at: R.range(0, 20), lane: anyLane(w, r, R) }); }],
  ['copy clip', (w, r, R) => { const id = R.pick(audioIds(w, r)); return id && L.copyClip(w, id, { at: R.range(0, 20) }); }],
  ['split clip', (w, r, R) => { const c = R.pick(L.clipsOf(w, r)); return c && L.splitClip(w, c.id, c.at + R.range(0, 3)); }],
  ['trim clip', (w, r, R) => { const id = R.pick(audioIds(w, r)); return id && L.trimClip(w, id, { start: R.range(0, 0.5), end: R.range(0.6, 2) }); }],
  ['fade clip', (w, r, R) => { const id = R.pick(audioIds(w, r)); return id && L.fadeClip(w, id, { fadeIn: R.range(0, 0.3), fadeOut: R.range(0, 0.3) }); }],
  ['warp', (w, r, R) => { const id = R.pick(audioIds(w, r)); return id && L.setWarp(w, id, { on: R() < 0.7, bpm: R.range(70, 160), mode: R.pick(['beats', 'tones', 'repitch', 'complex']) }); }],
  ['delete clip', (w, r, R) => { const id = R.pick(audioIds(w, r)); return id && L.removeClip(w, id); }],
  ['tempo', (w, r, R) => L.setTempo(w, r, { bpm: R.range(60, 180) })],
  ['tempo point', (w, r, R) => L.addTempoPoint(w, r, 1 + R.int(32), R.range(60, 180), R() < 0.5)],
  ['time signature', (w, r, R) => L.setTimeSig(w, r, 2 + R.int(8), R.pick([3, 4, 5, 7]), R.pick([4, 8]))],
  ['loop', (w, r, R) => { const a = R.range(0, 10); return L.setLoop(w, r, { start: a, end: a + R.range(1, 8), on: R() < 0.5 }); }],
  ['master', (w, r, R) => L.setMaster(w, r, { gain: R.range(0, 2) })],
  ['add return', (w, r, R) => L.addReturn(w, r, R.pick(['reverb', 'delay']))],
  ['remove return', (w, r, R) => L.returnsOf(M.roomOf(w, r)).length > 1 && L.removeReturn(w, r, R.int(L.returnsOf(M.roomOf(w, r)).length))],
  ['return gain', (w, r, R) => L.setReturn(w, r, 0, { gain: R(), mute: R() < 0.2 })],
  ['section', (w, r, R) => L.addSection(w, r, R.range(0, 30), R.pick(['Verse', 'Chorus', 'Bridge']))],
  ['add scene', (w, r, R) => L.addScene(w, r, { name: `S${R.int(9)}` })],
  ['delete scene', (w, r, R) => { const s = scenes(w, r); return s.length > 1 && L.deleteScene(w, r, R.pick(s).id); }],
  ['duplicate scene', (w, r, R) => L.duplicateScene(w, r, R.pick(scenes(w, r)).id)],
  ['session MIDI slot', (w, r, R) => L.setSlot(w, r, anyLane(w, r, R), R.pick(scenes(w, r)).id, { kind: 'midi', len: 4, notes: notes(R), name: 'Loop' })],
  ['session audio slot', (w, r, R) => L.setSlot(w, r, anyLane(w, r, R), R.pick(scenes(w, r)).id, { kind: 'audio', media: 'm-fuzz', seconds: 2, name: 'Loop' })],
  ['clear slot', (w, r, R) => L.clearSlot(w, r, anyLane(w, r, R), R.pick(scenes(w, r)).id)],
  ['clip to slot', (w, r, R) => { const id = R.pick(audioIds(w, r)); return id && L.clipToSlot(w, r, id, anyLane(w, r, R), R.pick(scenes(w, r)).id); }],
  ['quantise', (w, r, R) => L.setSessionQuant(w, r, R.pick(['none', '1/4', '1 bar', '2 bars']))],
  ['groove', (w, r, R) => L.setGroovePool(w, r, { amount: R() })],
  ['mapping', (w, r, R) => L.addMapping(w, r, { type: 'cc', channel: -1, number: R.int(128), target: `track:${anyLane(w, r, R)}:gain`, min: 0, max: 1 })],
  ['rename song', (w, r, R) => { M.roomOf(w, r).title = `Song ${R.int(1000)}`; }],
];

// Makes edit `e` on the world (as Song.change would), returning what it returned or the error.
export function applyEdit(w, roomId, [, fn], R) {
  return fn(w, roomId, R);
}

// A song with a bit of everything, from `count` random edits by `seed` (every edit that throws
// is a bug: the caller's test says so). Returns { world, roomId, files }.
export function richSong(seed = 1, count = 200) {
  const R = rng(seed);
  const world = M.emptyWorld();
  const room = M.makeRoom(world, { title: 'Fuzz' });
  // A start that reaches every part: instruments, racks, MIDI, audio, scenes, returns, a map.
  L.insertTrack(world, room.id, 0, { midi: true });
  L.insertTrack(world, room.id, 1, {});
  L.setInstrument(world, room.id, 0, 'instrumentRack');
  L.insertDevice(world, room.id, 1, 'rack', {});
  M.makeItem(world, room.id, { kind: 'memo', media: 'm-fuzz', mime: 'audio/wav', seconds: 2, takeName: 'Take 1', text: 'Clip', at: 1, lane: 1 });
  L.addMidiClip(world, room.id, { lane: 0, at: 0, len: 4, notes: notes(R) });
  for (let i = 0; i < count; i++) applyEdit(world, room.id, R.pick(EDITS), R);
  return { world, roomId: room.id, files: { 'm-fuzz': SILENCE } };
}
