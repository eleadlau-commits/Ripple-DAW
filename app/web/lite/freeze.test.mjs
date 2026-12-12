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
import { render } from './render.js';
import { wavFloat32 } from './wav.js';
import { parseWav } from './wavetables.js';
import { freezeTrack, unfreezeTrack, flattenTrack, frozenName } from './freeze.js';
import { renderWith } from './warp.js';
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
    M.makeItem(song.world, song.roomId, { kind: 'memo', media: id, mime: 'audio/wav', seconds: l.length / 48000, takeName: 'Take 1', text: `clip ${lane}`, at, lane });
  };
  add(0, 0.25, noise(48000, 0.6, 1), noise(48000, 0.6, 2));
  add(1, 0, noise(96000, 0.3, 3), noise(96000, 0.3, 4));
  // Track 0: devices that colour it (an EQ and a saturator), off the centre and turned down.
  L.insertDevice(song.world, song.roomId, 0, 'eq');
  L.insertDevice(song.world, song.roomId, 0, 'saturator');
  L.setTrack(song.world, song.roomId, 0, { gain: 0.6, pan: 0.3, name: 'Bass' });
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

test('groups and empty tracks are not frozen; names are safe for the Frozen folder', async () => {
  const song = await songWithTwoTracks();
  assert.equal(await freezeTrack(song, 5), null, 'nothing on it');
  L.setTrack(song.world, song.roomId, 6, { group: true });
  assert.equal(L.canFreeze(song.tracks()[6]), false);
  assert.equal(frozenName({ name: 'Bass: Low/Sub', lane: 0 }), 'Bass  Low Sub (frozen).wav');
  assert.deepEqual(L.freezeSpan([{ lane: 0, at: 1, len: 2 }, { lane: 1, at: 0, len: 9 }], 0, 4), [0, 7]);
});

// ---- M19: frozen audio follows the tempo, frozen tracks refuse edits, Session slots freeze ----

// An instrument track (lane 0) with a MIDI clip at `at` seconds and, if asked, a MIDI slot.
async function instrumentSong({ at = 1, slot = false, arrangement = true } = {}) {
  const song = new Song(fakeEngine());
  song.newSong('Freeze');
  L.setTrack(song.world, song.roomId, 0, { instrument: L.synthOf(null), name: 'Keys' });
  if (arrangement) L.addMidiClip(song.world, song.roomId, { lane: 0, at, len: 1, notes: [{ p: 60, t: 0, d: 0.5, v: 110 }] });
  if (slot) {
    const sc = L.sessionOf(song.room).scenes[0].id;
    L.setSlot(song.world, song.roomId, 0, sc, { kind: 'midi', name: 'Riff', notes: [{ p: 64, t: 0, d: 1, v: 110 }], loop: 4 });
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
  await song.change('Tempo', (w, r) => L.setTempo(w, r, { bpm: 60 }));
  assert.ok(Math.abs(song.midiClips()[0].at - 2) < 1e-6, 'the MIDI clip moved to 2 s');
  c = song.playedAudioClips().find((x) => x.frozen);
  const k = warpOf(c, engineClips([c])[0], song.tempo());
  assert.equal(k.mode, 1, 'the engine warps it as it plays (Tones), placed by beats');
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
  assert.equal(await song.change('Move clip', (w) => L.moveClip(w, clip.id, { at: clip.at + 1.5, lane: 0 })), null);
  assert.equal(told, 0, 'the page is told (it offers Unfreeze)');
  assert.equal(song.audioClips().find((c) => c.id === clip.id).at, clip.at, 'the clip stayed');
  assert.equal(song.undos.length, undos, 'no undo step');
  // Delete it, move another clip onto it, change its devices: all refused.
  told = null;
  await song.change('Delete clips', (w) => L.removeClip(w, clip.id));
  assert.equal(told, 0);
  assert.ok(song.audioClips().some((c) => c.id === clip.id));
  told = null;
  const other = song.audioClips().find((c) => c.lane === 1);
  await song.change('Move clip', (w) => L.moveClip(w, other.id, { at: 3, lane: 0 }));
  assert.equal(told, 0);
  assert.equal(song.audioClips().find((c) => c.id === other.id).lane, 1);
  told = null;
  await song.change('Device', (w, r) => L.insertDevice(w, r, 0, 'reverb'));
  assert.equal(told, 0);
  // Live changes (a controller on a device) too.
  told = null;
  song.live('Knob', (w, r) => L.setTrack(w, r, 0, { saturator: { ...song.tracks()[0].saturator, drive: 30 } }));
  assert.equal(told, 0);
  // What plays after its fader can change: volume, name, mute; a tempo change; other tracks.
  told = null;
  await song.change('Volume', (w, r) => L.setTrack(w, r, 0, { gain: 0.2, name: 'Low', mute: true }));
  await song.change('Tempo', (w, r) => L.setTempo(w, r, { bpm: 97 }));
  await song.change('Move clip', (w) => L.moveClip(w, other.id, { at: 1 }));
  assert.equal(told, null);
  assert.equal(song.tracks()[0].gain, 0.2);
  // Unfrozen, it edits again.
  await unfreezeTrack(song, 0);
  await song.change('Move clip', (w) => L.moveClip(w, clip.id, { at: clip.at + 1.5, lane: 0 }));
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
    await song.change('Tempo', (w, r) => L.setTempo(w, r, { bpm: 60 }));
    const slow = await song.sessionClip(slot, { lane: 0, frame: 0 });
    assert.equal(slow.len, 4 * 48000);
    assert.ok(Math.abs(slow.audio.len - 4 * 48000) < 2);
    // Editing the slot is refused; Unfreeze plays notes again.
    let told = null;
    song.onFrozenEdit = (lane) => { told = lane; };
    await song.change('Notes', (w, r) => L.updateSlot(w, r, 0, sc, { notes: [] }));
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
