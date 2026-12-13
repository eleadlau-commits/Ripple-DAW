// node --test app/web/lite/freeze.test.mjs (build the wasm first: scripts/build-web.sh)
// Freeze renders a track through the export's engine and plays the recording in place of its
// clips, instrument and devices: what the song sounds like must not change.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { toBase64 } from '../../../core/bundle.js';
import { Song } from './song.js';
import { setUp } from './songsetup.mjs';
import { render } from './render.js';
import { wavFloat32 } from './wav.js';
import { parseWav } from './wavetables.js';
import { freezeTrack, unfreezeTrack, flattenTrack, frozenName } from './freeze.js';
import { renderWith, transientsWith } from './warp.js';
import { warpOf, engineClips } from './song.js';
import { WASM_ENV } from './wasmenv.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
const warpWasm = new WebAssembly.Instance(new WebAssembly.Module(wasm), WASM_ENV).exports;

// An engine with no audio: decoding is the WAV parser, every message is dropped.
function fakeEngine() {
  let next = 1;
  const buffer = (left, right) => ({ numberOfChannels: 2, length: left.length, duration: left.length / 48000, getChannelData: (c) => (c ? right : left) });
  const own = {
    wasm,
    native: false,
    timing: undefined,
    pluginAutomation: undefined,
    decode: async (bytes) => { const w = parseWav(bytes); return buffer(w.channels[0], w.channels[1] || w.channels[0]); },
    addSample: async () => next++,
    bufferOf: async (l, r) => buffer(l, r),
    // The page's warp renders (warp.js), here and not in workers.
    warpRender: async (_id, l, r, opts) => renderWith(warpWasm, l, r, opts),
    // The page's transient detector (warp.js), as the workers run it.
    transients: async (_id, l, r) => transientsWith(warpWasm, l, r),
    stretch: async (l, r, factor) => { const { stretchWith } = await import('./warp.js'); return stretchWith(warpWasm, l, r, factor); },
  };
  return new Proxy(own, { get: (t, k) => (k in t ? t[k] : () => undefined) });
}

function noise(n, amp, seed) {
  let x = seed;
  const out = new Float32Array(n);
  for (let i = 0; i < n; i++) { x = (x * 1664525 + 1013904223) >>> 0; out[i] = ((x / 2 ** 32) - 0.5) * amp; }
  return out;
}

async function songWithTwoTracks() {
  const song = new Song(fakeEngine());
  song.newSong('Freeze');
  const add = (lane, at, l, r) => {
    const id = M.newId('m');
    song.files[id] = { mime: 'audio/wav', data: toBase64(wavFloat32(l, r)) };
    setUp(song, (w, r) => M.makeItem(w, r, { kind: 'memo', media: id, mime: 'audio/wav', seconds: l.length / 48000, takeName: 'Take 1', text: `clip ${lane}`, at, lane }));
  };
  add(0, 0.25, noise(48000, 0.6, 1), noise(48000, 0.6, 2));
  add(1, 0, noise(96000, 0.3, 3), noise(96000, 0.3, 4));
  // Track 0: devices that colour it (an EQ and a saturator), off the centre and turned down.
  setUp(song, (w, r) => L.insertDevice(w, r, 0, 'eq'));
  setUp(song, (w, r) => L.insertDevice(w, r, 0, 'saturator'));
  setUp(song, (w, r) => L.setTrack(w, r, 0, { gain: 0.6, pan: 0.3, name: 'Bass' }));
  await song.syncNow();
  return song;
}

// The song with only `lane` heard, as a render job.
async function soloRender(song, lane, end = 2) {
  const job = await song.renderJob(0, end);
  job.tracks = job.tracks.map((t) => ({ ...t, mute: t.lane !== lane }));
  return render(wasm, job);
}

test('a frozen track sounds as it did live, through its fader and pan', async () => {
  const song = await songWithTwoTracks();
  const live = await soloRender(song, 0);
  assert.ok(live.left.some((x) => Math.abs(x) > 0.05), 'the track sounds');
  // Its devices change it (so the frozen render must have run them).
  const dryJob = await song.renderJob(0, 2);
  dryJob.tracks = dryJob.tracks.map((t) => ({ ...t, mute: t.lane !== 0, devicesMsg: { units: [], order: [], racks: [] } }));
  const dry = render(wasm, dryJob);
  assert.ok(dry.left.some((x, i) => Math.abs(x - live.left[i]) > 1e-3), 'the devices colour it');
  const frozen = await freezeTrack(song, 0);
  assert.ok(frozen?.media, 'frozen');
  const t = song.tracks()[0];
  assert.deepEqual(t.frozen, frozen);
  assert.ok(song.files[frozen.media], 'the recording is kept with the song');
  assert.ok(song.usedMedia().has(frozen.media), 'and saved with it');
  // What the engine plays now: one clip, no devices.
  const job = await song.renderJob(0, 2);
  assert.equal(job.clips.filter((c) => c.track === 0).length, 1);
  assert.equal(job.tracks[0].devicesMsg.units?.length ?? 0, 0, 'the chain is bypassed');
  const played = await soloRender(song, 0);
  let worst = 0;
  for (let i = 0; i < live.left.length; i++) worst = Math.max(worst, Math.abs(live.left[i] - played.left[i]), Math.abs(live.right[i] - played.right[i]));
  assert.ok(worst < 1e-5, `frozen against live: ${worst}`);
  // The other track is untouched.
  const other = await soloRender(song, 1);
  assert.ok(other.left.some((x) => Math.abs(x) > 0.05));
});

test('unfreeze brings the chain back; flatten makes the recording a clip', async () => {
  const song = await songWithTwoTracks();
  const before = await song.renderJob(0, 2);
  await freezeTrack(song, 0);
  assert.equal(song.undos.at(-1).label, 'Freeze track');
  await unfreezeTrack(song, 0);
  const after = await song.renderJob(0, 2);
  assert.deepEqual(after.tracks, before.tracks);
  assert.equal(after.clips.length, before.clips.length);
  assert.equal(song.tracks()[0].frozen, null);

  const live = await soloRender(song, 0);
  await flattenTrack(song, 0);
  const t = song.tracks()[0];
  assert.equal(t.frozen, null);
  assert.equal(L.flatDevices(t.devices).length, 0, 'its devices are gone');
  const clips = song.audioClips().filter((c) => c.lane === 0);
  assert.equal(clips.length, 1);
  assert.equal(clips[0].at, 0);
  assert.ok(song.bin().length >= 1, 'the old recording went to the bin');
  const flat = await soloRender(song, 0);
  let worst = 0;
  for (let i = 0; i < live.left.length; i++) worst = Math.max(worst, Math.abs(live.left[i] - flat.left[i]));
  assert.ok(worst < 1e-5, `flattened against live: ${worst}`);
});

test('empty tracks and groups are not frozen; names are safe for the Frozen folder', async () => {
  const song = await songWithTwoTracks();
  assert.equal(await freezeTrack(song, 5), null, 'nothing on it');
  setUp(song, (w, r) => L.setTrack(w, r, 6, { group: true }));
  assert.equal(L.canFreeze(song.tracks()[6]), true, 'a group can be frozen (M21)');
  assert.equal(await freezeTrack(song, 6), null, 'an empty group has nothing to freeze');
  assert.equal(frozenName({ name: 'Bass: Low/Sub', lane: 0 }), 'Bass  Low Sub (frozen).wav');
  assert.deepEqual(L.freezeSpan([{ lane: 0, at: 1, len: 2 }, { lane: 1, at: 0, len: 9 }], 0, 4), [0, 7]);
});

// ---- M19: frozen audio follows the tempo, frozen tracks refuse edits, Session slots freeze ----

// An instrument track (lane 0) with a MIDI clip at `at` seconds and, if asked, a MIDI slot.
async function instrumentSong({ at = 1, slot = false, arrangement = true } = {}) {
  const song = new Song(fakeEngine());
  song.newSong('Freeze');
  setUp(song, (w, r) => L.setTrack(w, r, 0, { instrument: L.synthOf(null), name: 'Keys' }));
  if (arrangement) setUp(song, (w, r) => L.addMidiClip(w, r, { lane: 0, at, len: 1, notes: [{ p: 60, t: 0, d: 0.5, v: 110 }] }));
  if (slot) {
    const sc = L.sessionOf(song.room).scenes[0].id;
    setUp(song, (w, r) => L.setSlot(w, r, 0, sc, { kind: 'midi', name: 'Riff', notes: [{ p: 64, t: 0, d: 1, v: 110 }], loop: 4 }));
  }
  await song.syncNow();
  return song;
}

// The first moment (s) the track's render rises above `level`.
const onset = (r, level = 0.01) => { const i = r.left.findIndex((x) => Math.abs(x) > level); return i < 0 ? null : i / 48000; };

test('a frozen track follows the tempo: half the tempo, twice as late (F1)', async () => {
  const song = await instrumentSong({ at: 1 });
  const live = await soloRender(song, 0, 4);
  assert.ok(Math.abs(onset(live) - 1) < 0.01, `live at ${onset(live)}`);
  const f = await freezeTrack(song, 0);
  assert.equal(f.warp.bpm, 120, 'it keeps the tempo it was rendered at');
  const frozen = await soloRender(song, 0, 4);
  assert.ok(Math.abs(onset(frozen) - 1) < 0.01, `frozen at ${onset(frozen)}`);
  // At that tempo it plays the recording itself (no warp).
  let c = song.playedAudioClips().find((x) => x.frozen);
  assert.equal(warpOf(c, engineClips([c])[0], song.tempo()), null);
  await song.command('Tempo', { cmd: 'setTempo', changes: { bpm: 60 } });
  assert.ok(Math.abs(song.midiClips()[0].at - 2) < 1e-6, 'the MIDI clip moved to 2 s');
  c = song.playedAudioClips().find((x) => x.frozen);
  const k = warpOf(c, engineClips([c])[0], song.tempo());
  assert.equal(k.mode, 2, 'the engine warps it as it plays (Complex), placed by beats');
  assert.ok(Math.abs(c.len - 2 * f.len) < 1e-3, 'twice as long');
  const slow = await soloRender(song, 0, 6);
  assert.ok(Math.abs(onset(slow) - 2) < 0.02, `frozen at 60 bpm sounds at ${onset(slow)}`);
  // And Unfreeze sounds where the frozen track did.
  await unfreezeTrack(song, 0);
  const back = await soloRender(song, 0, 6);
  assert.ok(Math.abs(onset(back) - onset(slow)) < 0.02);
});

test('a freeze under a tempo map keeps its beats', () => {
  const tempo = L.tempoOf({ tempo: { bpm: 120, points: [{ b: 8, bpm: 90 }] } });
  const w = L.frozenWarp(tempo, 10);
  assert.ok(w.markers.length >= 2);
  const tm = L.tempoMap(tempo);
  for (const s of [0, 2, 4, 7, 9.5]) assert.ok(Math.abs(L.warpBeat({ ...w, on: true }, s) - L.beatAt(tm, s)) < 1e-3, `${s} s`);
  // Played under the same map it is the recording itself; under a steady 90 it moves.
  const room = { tempo };
  const f = { media: 'm', at: 0, len: 10, warp: w };
  assert.equal(L.frozenClipOf(0, f, room).map, undefined);
  assert.ok(L.frozenClipOf(0, f, { tempo: { bpm: 90 } }).map);
});

test('an edit on a frozen track is refused and nothing changes (F2)', async () => {
  const song = await songWithTwoTracks();
  await freezeTrack(song, 0);
  let told = null;
  song.onFrozenEdit = (lane) => { told = lane; };
  const clip = song.audioClips().find((c) => c.lane === 0);
  const undos = song.undos.length;
  // Move it.
  assert.equal(await song.command('Move clip', { cmd: 'moveClip', id: clip.id, ...{ at: clip.at + 1.5, lane: 0 } }), null);
  assert.equal(told, 0, 'the page is told (it offers Unfreeze)');
  assert.equal(song.audioClips().find((c) => c.id === clip.id).at, clip.at, 'the clip stayed');
  assert.equal(song.undos.length, undos, 'no undo step');
  // Delete it, move another clip onto it, change its devices: all refused.
  told = null;
  await song.command('Delete clips', { cmd: 'removeClip', id: clip.id });
  assert.equal(told, 0);
  assert.ok(song.audioClips().some((c) => c.id === clip.id));
  told = null;
  const other = song.audioClips().find((c) => c.lane === 1);
  await song.command('Move clip', { cmd: 'moveClip', id: other.id, ...{ at: 3, lane: 0 } });
  assert.equal(told, 0);
  assert.equal(song.audioClips().find((c) => c.id === other.id).lane, 1);
  told = null;
  await song.command('Device', { cmd: 'insertDevice', lane: 0, kind: 'reverb' });
  assert.equal(told, 0);
  // Live changes (a controller on a device) too.
  told = null;
  song.live('Knob', { cmd: 'setStaticValue', lane: 0, key: 'saturatorDrive', value: 30 });
  song.settle();
  assert.equal(told, 0);
  // What plays after its fader can change: volume, name, mute; a tempo change; other tracks.
  told = null;
  await song.setTrack('Volume', 0, { gain: 0.2, name: 'Low', mute: true });
  await song.command('Tempo', { cmd: 'setTempo', changes: { bpm: 97 } });
  await song.command('Move clip', { cmd: 'moveClip', id: other.id, ...{ at: 1 } });
  assert.equal(told, null);
  assert.equal(song.tracks()[0].gain, 0.2);
  // Unfrozen, it edits again.
  await unfreezeTrack(song, 0);
  await song.command('Move clip', { cmd: 'moveClip', id: clip.id, ...{ at: clip.at + 1.5, lane: 0 } });
  assert.equal(told, null);
  assert.ok(Math.abs(song.audioClips().find((c) => c.id === clip.id).at - clip.at - 1.5) < 1e-6);
});

test('a frozen track\'s Session slots sound, and a Session-only track freezes (F3)', async () => {
  for (const arrangement of [true, false]) {
    const song = await instrumentSong({ slot: true, arrangement });
    const sc = L.sessionOf(song.room).scenes[0].id;
    const slot = L.sessionOf(song.room).slots[0][sc];
    const before = await song.sessionClip(slot, { lane: 0, frame: 0 });
    assert.ok(before.midi, 'live, the slot plays notes');
    const f = await freezeTrack(song, 0);
    assert.ok(f, arrangement ? 'frozen' : 'a Session-only track freezes');
    assert.equal(!!f.media, arrangement);
    assert.ok(f.slots?.[sc], 'the slot was rendered');
    // What the engine launches now: the slot's frozen recording, a loop long.
    const c = await song.sessionClip(slot, { lane: 0, frame: 0 });
    assert.ok(c.audio, 'it plays audio now');
    assert.equal(c.len, 4 * 0.5 * 48000);
    const a = await song.media(f.slots[sc].media);
    const top = a.buffer.getChannelData(0).reduce((m, x) => Math.max(m, Math.abs(x)), 0);
    assert.ok(top > 0.02, `the frozen slot sounds: peak ${top}`);
    // At half the tempo the loop is twice as long and so is its audio.
    await song.command('Tempo', { cmd: 'setTempo', changes: { bpm: 60 } });
    const slow = await song.sessionClip(slot, { lane: 0, frame: 0 });
    assert.equal(slow.len, 4 * 48000);
    assert.ok(Math.abs(slow.audio.len - 4 * 48000) < 2);
    // Editing the slot is refused; Unfreeze plays notes again.
    let told = null;
    song.onFrozenEdit = (lane) => { told = lane; };
    await song.command('Notes', { cmd: 'updateSlot', lane: 0, scene: sc, changes: { notes: [] } });
    assert.equal(told, 0);
    await unfreezeTrack(song, 0);
    assert.ok((await song.sessionClip(slot, { lane: 0, frame: 0 })).midi);
  }
});

test('flattening a Session-only track makes its frozen slots audio slots', async () => {
  const song = await instrumentSong({ slot: true, arrangement: false });
  const sc = L.sessionOf(song.room).scenes[0].id;
  assert.ok(await flattenTrack(song, 0));
  const t = song.tracks()[0];
  assert.equal(t.instrument, null);
  const s = L.sessionOf(song.room).slots[0][sc];
  assert.equal(s.kind, 'audio');
  assert.ok(s.warp.on && s.warp.bpm === 120);
  assert.ok(song.usedMedia().has(s.media));
});

// ---- M21: frozen audio in Complex on its exact hits, groups freeze, tracks switch off ----

test('frozen audio at half the tempo starts its notes within 0.5 ms of the live track (bug 8)', async () => {
  const song = await instrumentSong({ at: 4 });
  setUp(song, (w, r) => L.addMidiClip(w, r, { lane: 0, at: 6, len: 1, notes: [{ p: 67, t: 0, d: 0.25, v: 100 }, { p: 72, t: 0.5, d: 0.25, v: 90 }] }));
  await song.syncNow();
  const f = await freezeTrack(song, 0);
  // Its hits are where its notes start, exactly (not where a detector heard them).
  for (const s of [4, 6, 6.25]) assert.ok(f.hits.some((h) => Math.abs(h - s) < 1e-4), `a hit at ${s} s: ${f.hits}`);
  await song.command('Tempo', { cmd: 'setTempo', changes: { bpm: 60 } });
  const c = song.playedAudioClips().find((x) => x.frozen);
  assert.equal(L.warpMode(c.warp), 'complex');
  const frozen = await soloRender(song, 0, 16);
  await unfreezeTrack(song, 0);
  const live = await soloRender(song, 0, 16);
  // Each note's onset (the first frame above a level, in a window around it), frozen against live.
  const onsetIn = (r, from, to, level) => { for (let i = Math.round(from * 48000); i < to * 48000; i++) if (Math.abs(r.left[i]) > level) return i / 48000; return null; };
  for (const [from, to] of [[7.5, 8.5], [11.5, 12.25], [12.25, 13]]) {
    for (const level of [0.005, 0.02]) {
      const a = onsetIn(frozen, from, to, level), b = onsetIn(live, from, to, level);
      assert.ok(a != null && b != null, `sounds near ${from} s`);
      assert.ok(Math.abs(a - b) < 0.0005, `onset near ${from} s at ${level}: frozen ${a}, live ${b} (${((a - b) * 1000).toFixed(2)} ms)`);
    }
  }
  // No smear before the first attack (the vocoder's frames stop short of a hit).
  let pre = 0;
  for (let i = Math.round(7.9 * 48000); i < Math.round(7.999 * 48000); i++) pre = Math.max(pre, Math.abs(frozen.left[i]));
  assert.ok(pre < 1e-3, `before the attack: ${pre}`);
});

test('freezeHits: exact notes and clip starts, and the detector\'s other hits', () => {
  const lanes = new Set([1, 2]);
  const hits = L.freezeHits({
    midi: [{ lane: 1, at: 2, len: 1, notes: [{ t: 0 }, { t: 0.5 }, { t: 1.5 }] }, { lane: 0, at: 0, len: 4, notes: [{ t: 0 }] }],
    audio: [{ lane: 2, at: 3.25, len: 1 }],
    lanes, found: [2.004, 2.9, 3.26, 9], seconds: 5,
  });
  assert.deepEqual(hits, [2, 2.5, 2.9, 3.25]);
  assert.deepEqual(L.frozenOf({ media: 'm', at: 0, len: 3, hits: [2, 1, 1, 7, -1] }).hits, [1, 2]);
});

// A group (lane 2) of an instrument track (3) and an audio track (4), with a device of its own
// and turned down; track 0 plays outside it.
async function groupSong() {
  const song = await songWithTwoTracks();
  const id = M.newId('m');
  song.files[id] = { mime: 'audio/wav', data: toBase64(wavFloat32(noise(48000, 0.3, 7), noise(48000, 0.3, 8))) };
  const g = setUp(song, (world, roomId) => {
    L.setTrack(world, roomId, 3, { instrument: L.synthOf(null), name: 'Keys' });
    L.addMidiClip(world, roomId, { lane: 3, at: 0.5, len: 1, notes: [{ p: 60, t: 0, d: 0.5, v: 110 }] });
    M.makeItem(world, roomId, { kind: 'memo', media: id, mime: 'audio/wav', seconds: 1, takeName: 'Take 1', text: 'noise', at: 0.2, lane: 4 });
    const g = L.groupTracks(world, roomId, [3, 4], 'Bus');
    L.insertDevice(world, roomId, g, 'saturator');
    L.setTrack(world, roomId, g, { gain: 0.7, pan: -0.2 });
    return g;
  });
  assert.equal(g, 3);
  await song.syncNow();
  return { song, g, members: [4, 5] };
}

// The song with only a group and its tracks heard.
async function groupRender(song, g, end = 3) {
  const lanes = new Set([g, ...L.groupMembers(song.tracks(), g)]);
  const job = await song.renderJob(0, end);
  job.tracks = job.tracks.map((t) => ({ ...t, mute: !lanes.has(t.lane) }));
  return render(wasm, job);
}

test('a frozen group sounds as the live group did, and its tracks rest', async () => {
  const { song, g, members } = await groupSong();
  const live = await groupRender(song, g);
  assert.ok(live.left.some((x) => Math.abs(x) > 0.05), 'the group sounds');
  const f = await freezeTrack(song, g);
  assert.ok(f?.media, 'frozen');
  const job = await song.renderJob(0, 3);
  for (const l of members) {
    assert.equal(job.tracks.find((t) => t.lane === l).active, false, `track ${l} rests`);
    assert.equal(job.clips.filter((c) => c.track === l).length, 0);
    assert.equal((job.midi || []).filter((c) => c.track === l).length, 0);
  }
  assert.equal(job.clips.filter((c) => c.track === g).length, 1, 'the group plays its recording');
  assert.equal(job.tracks.find((t) => t.lane === g).devicesMsg.units?.length ?? 0, 0, 'its devices are bypassed');
  const played = await groupRender(song, g);
  let worst = 0;
  for (let i = 0; i < live.left.length; i++) worst = Math.max(worst, Math.abs(live.left[i] - played.left[i]), Math.abs(live.right[i] - played.right[i]));
  assert.ok(worst < 1e-5, `frozen group against live: ${worst}`);
  // Its tracks can't be edited, nor frozen on their own; after its fader it can.
  let told = null;
  song.onFrozenEdit = (lane) => { told = lane; };
  await song.setTrack('Notes', members[0], { gain: 0.1 });
  assert.equal(told, g, 'a track\'s fader is inside the group\'s sound');
  assert.equal(L.canFreeze(song.tracks()[members[0]], song.tracks()), false);
  told = null;
  await song.setTrack('Rename', members[0], { name: 'Pad' });
  await song.setTrack('Volume', g, { gain: 0.5 });
  assert.equal(told, null);
  // Unfreeze: everything plays again.
  await unfreezeTrack(song, g);
  const back = await song.renderJob(0, 3);
  for (const l of members) assert.notEqual(back.tracks.find((t) => t.lane === l).active, false);
});

test('flattening a group makes it an audio track playing its bus, its tracks gone', async () => {
  const { song, g } = await groupSong();
  const live = await groupRender(song, g);
  const before = song.tracks().length;
  assert.ok(await flattenTrack(song, g));
  const t = song.tracks()[g];
  assert.equal(t.group, false);
  assert.equal(t.frozen, null);
  assert.equal(L.flatDevices(t.devices).length, 0);
  assert.ok(song.tracks().length <= before);
  assert.equal(L.groupMembers(song.tracks(), g).length, 0);
  const clips = song.audioClips().filter((c) => c.lane === g);
  assert.equal(clips.length, 1);
  assert.equal(L.warpMode(clips[0].warp), 'complex');
  const job = await song.renderJob(0, 3);
  job.tracks = job.tracks.map((x) => ({ ...x, mute: x.lane !== g }));
  const flat = render(wasm, job);
  let worst = 0;
  for (let i = 0; i < live.left.length; i++) worst = Math.max(worst, Math.abs(live.left[i] - flat.left[i]));
  assert.ok(worst < 1e-5, `flattened against live: ${worst}`);
});

test('a group whose tracks have Session clips is not frozen, and says why', async () => {
  const { song, g, members } = await groupSong();
  const sc = L.sessionOf(song.room).scenes[0].id;
  setUp(song, (w, r) => L.setSlot(w, r, members[0], sc, { kind: 'midi', name: 'Riff', notes: [{ p: 64, t: 0, d: 1, v: 110 }], loop: 4 }));
  assert.match(L.groupFreezeBlock(song.world, song.roomId, g), /Keys has Session clips/);
  assert.equal(await freezeTrack(song, g), null);
});

test('a switched-off track is skipped by the engine and the song sounds as without it', async () => {
  const song = await songWithTwoTracks();
  const without = await soloRender(song, 1);
  await song.setTrack('Deactivate', 0, { active: false });
  assert.equal(song.tracks()[0].active, false);
  assert.equal(M.roomOf(song.world, song.roomId).tracks.find((t) => t.lane === 0).active, false, 'saved');
  const job = await song.renderJob(0, 2);
  assert.equal(job.tracks[0].active, false);
  const out = render(wasm, job);
  let worst = 0;
  for (let i = 0; i < out.left.length; i++) worst = Math.max(worst, Math.abs(out.left[i] - without.left[i]));
  assert.ok(worst < 1e-6, `the song without it: ${worst}`);
  // Switching it off is not an edit of its sound: a frozen track can be switched off.
  await freezeTrack(song, 1);
  let told = null;
  song.onFrozenEdit = (lane) => { told = lane; };
  await song.setTrack('Deactivate', 1, { active: false });
  assert.equal(told, null);
  // A group switched off takes its tracks with it.
  const { song: s2, g, members } = await groupSong();
  await s2.setTrack('Deactivate', g, { active: false });
  const resting = L.restingLanes(s2.tracks());
  assert.deepEqual([...resting].sort(), [g, ...members].sort());
  const silent = await groupRender(s2, g);
  assert.ok(silent.left.every((x) => x === 0), 'the group and its tracks are silent');
});

// ---- M22: a frozen group's tracks still feed the returns (M21 referee bug 1) ----

// The referee's repro: a synth track (lane 0) with one note at 0.5 s, grouped (group 0, synth
// 1), a reverb return, the synth sending to it.
async function sendingGroup() {
  const song = new Song(fakeEngine());
  song.newSong('Group sends');
  const g = setUp(song, (world, roomId) => {
    L.setTrack(world, roomId, 0, { instrument: L.synthOf(null), name: 'Synth' });
    L.addMidiClip(world, roomId, { lane: 0, at: 0.5, len: 1, notes: [{ p: 60, t: 0, d: 0.5, v: 110 }] });
    const g = L.groupTracks(world, roomId, [0], 'Bus');
    L.addReturn(world, roomId, 'reverb');
    L.setTrack(world, roomId, 1, { sends: [1] });
    return g;
  });
  await song.syncNow();
  return { song, g, member: 1 };
}

const sound = async (song) => render(wasm, await song.renderJob(0, 5));
const peak = (x, from = 0) => { let m = 0; for (let i = Math.round(from * 48000); i < x.left.length; i++) m = Math.max(m, Math.abs(x.left[i]), Math.abs(x.right[i])); return m; };

test('a frozen group with a send sounds as live: its tracks feed the returns (M21 bug 1)', async () => {
  const { song, g, member } = await sendingGroup();
  assert.equal(g, 0);
  const live = await sound(song);
  assert.ok(peak(live, 2.5) > 1e-4, `the reverb's tail is heard live: ${peak(live, 2.5)}`);
  const f = await freezeTrack(song, g);
  assert.ok(f?.media, 'frozen');
  const m = song.tracks()[member];
  assert.ok(m.frozen?.sends && m.frozen.media, 'the sending track is frozen with its group, for its sends');
  assert.equal(L.sendsOnly(m), true);
  const job = await song.renderJob(0, 5);
  const jt = job.tracks.find((t) => t.lane === member);
  assert.notEqual(jt.active, false, 'it plays (its recording, into its sends)');
  assert.equal((job.midi || []).filter((c) => c.track === member).length, 0, 'not its notes');
  assert.equal(job.clips.filter((c) => c.track === member).length, 1, 'its recording');
  assert.ok(!jt.instrument, 'its instrument is bypassed');
  const frozen = render(wasm, job);
  let worst = 0, tail = 0;
  for (let i = 0; i < live.left.length; i++) {
    const d = Math.max(Math.abs(live.left[i] - frozen.left[i]), Math.abs(live.right[i] - frozen.right[i]));
    worst = Math.max(worst, d);
    if (i >= 2.5 * 48000) tail = Math.max(tail, d);
  }
  assert.ok(Math.abs(peak(live) - peak(frozen)) < 1e-4, `peak: live ${peak(live)}, frozen ${peak(frozen)}`);
  assert.ok(tail < 1e-5, `the tail within 1e-5 of live: ${tail} (live tail ${peak(live, 2.5)}, frozen ${peak(frozen, 2.5)})`);
  assert.ok(worst < 1e-4, `frozen against live: ${worst}`);
  // Its sends stay live: turned down, the return goes quiet.
  let told = null;
  song.onFrozenEdit = (lane) => { told = lane; };
  await song.setTrack('Send', member, { sends: [0] });
  assert.equal(told, null, 'its send is not an edit of the recording');
  assert.ok(peak(await sound(song), 2.5) < 1e-6, 'no send, no tail');
  // It unfreezes and flattens with its group only; the group's unfreeze takes it back.
  assert.equal(await unfreezeTrack(song, member), false);
  assert.equal(await flattenTrack(song, member), null);
  await unfreezeTrack(song, g);
  assert.equal(song.tracks()[member].frozen, null);
  assert.equal(L.sendsOnly(song.tracks()[member]), false);
  // Undo brings the freeze back, both tracks; redo of the unfreeze takes it again.
  await song.undo();
  assert.ok(song.tracks()[g].frozen && song.tracks()[member].frozen?.sends);
});

test('a frozen group\'s track that sent nothing keeps its sends locked (none of it is recorded)', async () => {
  const { song, g } = await groupSong();
  await freezeTrack(song, g);
  assert.ok([4, 5].every((l) => !song.tracks()[l].frozen), 'no recording without a send');
  let told = null;
  song.onFrozenEdit = (lane) => { told = lane; };
  await song.setTrack('Send', 4, { sends: [0.5] });
  assert.equal(told, g, 'refused: the group would have to be frozen again');
  assert.deepEqual(song.tracks()[4].sends.filter((v) => v > 0), []);
});

test('frozenOf keeps a group track\'s `sends` mark only with a recording', () => {
  assert.equal(L.frozenOf({ media: 'm', at: 0, len: 1, sends: true }).sends, true);
  assert.equal(L.frozenOf({ media: 'm', at: 0, len: 1 }).sends, undefined);
  assert.equal(L.frozenOf({ media: 'm', at: 0, len: 1, sends: 1 }).sends, undefined);
  assert.equal(L.sendsUsed({ sends: [0, 0.2] }), true);
  assert.equal(L.sendsUsed({ sends: [0], automation: { sendB: [[0, 1]] } }), true);
  assert.equal(L.sendsUsed({ sends: [0], automation: { gain: [[0, 1]] } }), false);
});

test('a track that plays hardware is refused in the browser and freezes in real time on the desktop (M23 bug 2)', async () => {
  const song = await songWithTwoTracks();
  // Track 0 plays a hardware synth (External Instrument, its defaults); track 1 sends through an
  // External Audio Effect, switched off at first.
  setUp(song, (w, r) => L.setTrack(w, r, 0, { instrument: L.synthOf(null) }));
  setUp(song, (w, r) => L.setInstrument(w, r, 0, 'externalInstrument'));
  setUp(song, (w, r) => L.addMidiClip(w, r, { lane: 0, at: 0, len: 1 }));
  setUp(song, (w, r) => L.insertDevice(w, r, 1, 'externalFx'));
  const fx = song.tracks()[1].devices.find((d) => d.kind === 'externalFx');
  setUp(song, (w, r) => L.setDevice(w, r, 1, fx.id, { ...fx, on: false }));
  await song.syncNow();
  const tracks = song.tracks();
  assert.equal(L.playsHardware(tracks[0]), true);
  assert.equal(L.playsHardware(tracks[1]), false, 'an effect switched off plays nothing');
  assert.equal(L.freezeRefusal(tracks[0], tracks, { desktop: false }), L.HARDWARE_REFUSAL);
  assert.equal(L.canFreeze(tracks[0], tracks, { desktop: false }), false);
  assert.equal(L.canFreeze(tracks[0], tracks), true, 'the desktop app renders it in real time');
  assert.equal(L.canFreeze(tracks[1], tracks, { desktop: false }), true);
  await assert.rejects(freezeTrack(song, 0), { message: 'This track plays hardware: render it in the desktop app' });
  assert.ok(!song.tracks()[0].frozen, 'nothing frozen');
  // The export's choice: the whole mix hears it, track 1's stem alone doesn't.
  assert.equal(L.rendersHardware(song.room, song.tracks()), true);
  assert.equal(L.rendersHardware(song.room, song.tracks(), [1]), false);
  // CV In counts only reading an input.
  setUp(song, (w, r) => L.insertDevice(w, r, 1, 'cvIn'));
  await song.syncNow();
  assert.equal(L.playsHardware(song.tracks()[1]), false);
  const cv = song.tracks()[1].devices.find((d) => d.kind === 'cvIn');
  setUp(song, (w, r) => L.setDevice(w, r, 1, cv.id, { ...cv, input: 3 }));
  await song.syncNow();
  assert.equal(L.rendersHardware(song.room, song.tracks(), [1]), true);
  // Deactivated, it makes no sound, so nothing to refuse.
  setUp(song, (w, r) => L.setTrack(w, r, 1, { active: false }));
  await song.syncNow();
  assert.equal(L.rendersHardware(song.room, song.tracks(), [1]), false);

  // In the desktop app the render goes through the interface in real time.
  const asked = [];
  song.engine = new Proxy({
    native: true,
    renderKeep: async (messages, start, frames, progress, stems, opts) => { asked.push({ stems, opts }); progress(1); return frames; },
    stem: async () => ({ left: new Float32Array(48000).fill(0.1), right: new Float32Array(48000).fill(0.1) }),
    transients: async () => [],
    addSample: async () => 7,
    bufferOf: async (l, r) => ({ numberOfChannels: 2, length: l.length, duration: l.length / 48000, getChannelData: (c) => (c ? r : l) }),
  }, { get: (t, k) => (k in t ? t[k] : () => undefined) });
  globalThis.fetch ??= async () => ({ ok: true });
  const f = await freezeTrack(song, 0);
  assert.ok(f?.media, 'frozen');
  assert.deepEqual(asked.map((a) => a.opts), [{ realtime: true }]);
});
