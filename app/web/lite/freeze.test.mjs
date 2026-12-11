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

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));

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
