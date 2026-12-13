// node --test app/web/lite/bounce.test.mjs (build the wasm first: scripts/build-web.sh)
// The bounce family (bounce.js): the rules as plain functions, and each command null-tested:
// the song renders the same after a bounce as it did live.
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
import { renderWith, transientsWith } from './warp.js';
import { WASM_ENV } from './wasmenv.js';
import {
  bounceName, bounceFile, mergeSpans, layoutSegments, spanWarp, mixRenders, placeInTake, bypassedChain, mixerOf,
  bounceRefusal, newTrackSources, pasteTargetOf, onlyClips, bounceInPlace, bounceToNewTrack, pasteBounced, lostSends,
} from './bounce.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
const warpWasm = new WebAssembly.Instance(new WebAssembly.Module(wasm), WASM_ENV).exports;

// An engine with no audio: decoding is the WAV parser, every message is dropped (freeze.test.mjs's).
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
    warpRender: async (_id, l, r, opts) => renderWith(warpWasm, l, r, opts),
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

const addAudio = (song, lane, at, seconds, seed, text = `clip ${lane}`) => {
  const n = Math.round(seconds * 48000);
  const id = M.newId('m');
  song.files[id] = { mime: 'audio/wav', data: toBase64(wavFloat32(noise(n, 0.5, seed), noise(n, 0.5, seed + 1))) };
  return M.makeItem(song.world, song.roomId, { kind: 'memo', media: id, mime: 'audio/wav', seconds, takeName: 'Take 1', text, at, lane });
};

// Track 0 "Bass": two clips with a gap, an EQ, a saturator and a delay (a tail into the gap),
// turned down and panned; track 1 "Pad": one clip, plain.
async function twoTracks() {
  const song = new Song(fakeEngine());
  song.newSong('Bounce');
  addAudio(song, 0, 0.25, 0.5, 1, 'Riff A');
  addAudio(song, 0, 2, 0.5, 3, 'Riff B');
  addAudio(song, 1, 0, 1.5, 5, 'Pad');
  L.insertDevice(song.world, song.roomId, 0, 'eq');
  L.insertDevice(song.world, song.roomId, 0, 'saturator');
  L.insertDevice(song.world, song.roomId, 0, 'delay');
  L.setTrack(song.world, song.roomId, 0, { gain: 0.6, pan: 0.3, name: 'Bass' });
  L.setTrack(song.world, song.roomId, 1, { name: 'Pad' });
  song.keepQuiet(); // the setup, made on the copy, in Rust too (commands look only at the room first)
  await song.syncNow();
  return song;
}

// The whole song (or only `lanes` heard), rendered from `start` to `end` seconds.
async function mix(song, start = 0, end = 4, lanes = null) {
  const job = await song.renderJob(start, end);
  if (lanes) job.tracks = job.tracks.map((t) => ({ ...t, mute: t.mute || !lanes.includes(t.lane) }));
  return render(wasm, job);
}
const worst = (a, b) => {
  let w = 0;
  for (let i = 0; i < a.left.length; i++) w = Math.max(w, Math.abs(a.left[i] - b.left[i]), Math.abs(a.right[i] - b.right[i]));
  return w;
};
const loud = (r) => r.left.some((x) => Math.abs(x) > 0.02);

// ---- The rules ----

test('names and file names', () => {
  assert.equal(bounceName('Bass'), 'Bass (Bounce)');
  assert.equal(bounceName(''), '(Bounce)');
  assert.equal(bounceFile('Bass: Low/Sub'), 'Bass  Low Sub (Bounce).wav');
});

test('the layout: spans merge, tails stay on their clip up to the next, sound before the first starts it', () => {
  assert.deepEqual(mergeSpans([{ at: 2, len: 1, name: 'b' }, { at: 0, len: 1, name: 'a' }, { at: 0.5, len: 1, name: 'c' }]), [{ at: 0, end: 1.5, name: 'a' }, { at: 2, end: 3, name: 'b' }]);
  const rate = 100;
  const left = new Float32Array(500);
  left.fill(0.5, 50, 100); // the first clip, 0.5..1 s
  left.fill(0.1, 100, 130); // its tail, to 1.3 s
  left.fill(0.5, 200, 300); // the second clip, 2..3 s
  left.fill(0.2, 300, 450); // a tail to the render's end
  left[10] = 0.3; // something before the first clip
  const segs = layoutSegments([{ at: 0.5, len: 0.5, name: 'A' }, { at: 2, len: 1, name: 'B' }], { start: 0, left, rate });
  assert.equal(segs.length, 2);
  assert.ok(Math.abs(segs[0].at - 0.1) < 1e-9, 'starts where the sound does');
  assert.ok(Math.abs(segs[0].end - 1.31) < 1e-9, `the tail and 10 ms (${segs[0].end})`);
  assert.ok(Math.abs(segs[1].end - 4.51) < 1e-9, `${segs[1].end}`);
  // A quiet gap keeps the layout as it was.
  const quiet = new Float32Array(500).fill(0.5, 50, 100);
  assert.deepEqual(layoutSegments([{ at: 0.5, len: 0.5, name: 'A' }], { start: 0, left: quiet, rate }).map((s) => [s.at, s.end]), [[0.5, 1]]);
  // A render that starts later: times on the time scale.
  assert.deepEqual(layoutSegments([{ at: 10.5, len: 0.5 }], { start: 10, left: quiet, rate }).map((s) => [s.at, s.end]), [[10.5, 11]]);
});

test('a bounce follows the tempo: under a tempo map its beats are those of where it was played', () => {
  assert.deepEqual(spanWarp(L.tempoOf({ tempo: { bpm: 124 } }), 3, 5), { bpm: 124 });
  const tempo = L.tempoOf({ tempo: { bpm: 120, points: [{ b: 8, bpm: 90 }] } });
  const w = spanWarp(tempo, 2, 6);
  const tm = L.tempoMap(tempo);
  for (const s of [0, 1, 2, 3, 5.5]) assert.ok(Math.abs(L.warpBeat({ ...w, on: true }, s) - (L.beatAt(tm, 2 + s) - L.beatAt(tm, 2))) < 1e-3, `${s} s`);
});

test('mixing renders and placing one in a take', () => {
  const a = { left: Float32Array.of(1, 2, 3), right: Float32Array.of(0, 0, 1) };
  const b = { left: Float32Array.of(1, 1), right: Float32Array.of(1, 1) };
  assert.deepEqual([...mixRenders([a, b]).left], [2, 3, 3]);
  assert.deepEqual([...placeInTake(a, 2, 4).left], [0, 0, 1, 2]);
  assert.deepEqual([...placeInTake(a, -1, 4).left], [2, 3, 0, 0]);
});

test('a bounced track keeps its audio effects switched off, and its mixer goes to a new track', () => {
  const w = M.emptyWorld();
  const r = M.makeRoom(w, { title: 'x' });
  L.setTrack(w, r.id, 0, { instrument: L.synthOf(null), name: 'Keys', gain: 0.5, pan: -0.2, sends: [0.3], automation: { gain: [[0, 0.5], [1, 0.7]], sendA: [[0, 0.1]] } });
  L.insertDevice(w, r.id, 0, 'eq');
  L.addMidiFx(w, r.id, 0, 'midiArp');
  L.setPlugin(w, r.id, 0, 0, { slot: 0, path: 'C:/a.vst3', name: 'A' });
  const t = L.tracksOf(w, r.id)[0];
  const c = bypassedChain(t);
  assert.ok(c.devices.length >= 2 && c.devices.every((d) => d.on === false), 'every one off');
  assert.ok(!c.devices.some((d) => L.isInstrumentKind(d.kind) || L.isMidiFx(d.kind)), 'no instrument or MIDI effect');
  assert.deepEqual(c.plugins.map((p) => p.slot), [0]);
  // As the song keeps it (an audio track of off devices).
  L.setTrack(w, r.id, 0, { instrument: null, midiChain: [], ...c });
  const after = L.tracksOf(w, r.id)[0];
  assert.ok(L.flatDevices(after.devices).some((d) => d.kind === 'eq' && d.on === false), 'the EQ is kept, off');
  assert.equal(after.instrument, null);
  const m = mixerOf(t);
  assert.equal(m.name, 'Keys (Bounce)');
  assert.equal(m.gain, 0.5);
  assert.deepEqual(Object.keys(m.automation).sort(), ['gain', 'sendA']);
});

test('refusals, sources and paste targets', () => {
  const tracks = [
    { lane: 0, name: 'Bus', group: true, frozen: { media: 'm' } },
    { lane: 1, name: 'In bus', output: 0 },
    { lane: 2, name: 'Keys', instrument: {} },
    { lane: 3, name: 'Audio' },
  ];
  assert.match(bounceRefusal(tracks, 1), /inside Bus, which is frozen/);
  assert.match(bounceRefusal(tracks, 0, 'new'), /frozen: unfreeze it first/);
  assert.equal(bounceRefusal(tracks, 0, 'place'), null);
  assert.equal(bounceRefusal(tracks, 3), null);
  assert.match(bounceRefusal(tracks, 9), /no track/);
  // A time selection over a group and its track: the group, once.
  const s = newTrackSources(tracks, { range: { start: 1, end: 3, lanes: new Set([0, 1, 3]) } });
  assert.deepEqual(s.map((x) => [x.lane, x.start, x.end, x.ids]), [[0, 1, 3, null], [3, 1, 3, null]]);
  // Clips: by track, with a tail.
  const c = newTrackSources(tracks, { clips: [{ id: 'a', lane: 3, at: 1, len: 1 }, { id: 'b', lane: 3, at: 4, len: 1 }, { id: 'c', lane: 2, at: 0, len: 2 }] });
  assert.deepEqual(c.map((x) => [x.lane, x.start, x.end, [...x.ids]]), [[2, 0, 6, ['c']], [3, 1, 9, ['a', 'b']]]);
  assert.deepEqual(pasteTargetOf(tracks[3]), { to: 'audio' });
  assert.deepEqual(pasteTargetOf(tracks[2]), { to: 'convert' });
  assert.match(pasteTargetOf(tracks[2], { hasClips: true }).why, /audio track, an empty MIDI track or a take lane/);
  assert.match(pasteTargetOf(tracks[0]).why, /frozen/);
  assert.match(pasteTargetOf({ name: 'G', group: true }).why, /group/);
});

test('a bounce of clips hears only those clips', () => {
  const w = M.emptyWorld();
  const r = M.makeRoom(w, { title: 'x' });
  const a = M.makeItem(w, r.id, { kind: 'memo', media: 'm1', seconds: 1, at: 0, lane: 0 });
  const b = M.makeItem(w, r.id, { kind: 'memo', media: 'm2', seconds: 1, at: 2, lane: 0 });
  const o = M.makeItem(w, r.id, { kind: 'memo', media: 'm3', seconds: 1, at: 2, lane: 1 });
  const x = onlyClips(w, r.id, new Set([0]), new Set([a.id]));
  assert.equal(M.itemOf(x, b.id).at, null);
  assert.equal(M.itemOf(x, a.id).at, 0);
  assert.equal(M.itemOf(x, o.id).at, 2, 'other tracks play on');
  assert.equal(M.itemOf(w, b.id).at, 2, 'the song is untouched');
});

// ---- The commands, null-tested against the live render ----

test('Bounce Track in Place: the song sounds the same; clips on the layout, devices kept off, one undo step', async () => {
  const song = await twoTracks();
  const live = await mix(song);
  assert.ok(loud(live));
  const undos = song.undos.length;
  const made = await bounceInPlace(song, 0);
  assert.equal(song.undos.length, undos + 1);
  assert.equal(song.undos.at(-1).label, 'Bounce track in place');
  assert.equal(made.length, 2, 'one clip per clip of the layout');
  assert.deepEqual(made.map((i) => i.text), ['Riff A (Bounce)', 'Riff B (Bounce)']);
  const clips = song.audioClips().filter((c) => c.lane === 0).sort((a, b) => a.at - b.at);
  assert.ok(Math.abs(clips[0].at - 0.25) < 1e-3, `${clips[0].at}`);
  assert.ok(clips[0].at + clips[0].len > 0.75, 'the delay\'s tail stays on its clip');
  assert.ok(clips[0].at + clips[0].len <= 2 + 1e-6, 'up to the next');
  const t = song.tracks()[0];
  assert.equal(t.frozen, null);
  assert.equal(t.gain, 0.6, 'its fader stays');
  assert.ok(L.flatDevices(t.devices).filter((d) => ['eq', 'saturator', 'delay'].includes(d.kind)).length >= 3);
  assert.ok(t.devices.every((d) => d.on === false), 'its devices are off');
  const after = await mix(song);
  assert.ok(worst(live, after) < 1e-4, `bounced against live: ${worst(live, after)}`);
  song.undo();
  assert.equal(song.audioClips().filter((c) => c.lane === 0).length, 2);
  assert.ok(song.tracks()[0].devices.some((d) => d.kind === 'delay' && d.on !== false), 'undo brings the chain back');
});

test('Bounce Track in Place on an instrument track and on a frozen track', async () => {
  const song = new Song(fakeEngine());
  song.newSong('Keys');
  L.setTrack(song.world, song.roomId, 0, { instrument: L.synthOf(null), name: 'Keys' });
  L.addMidiClip(song.world, song.roomId, { lane: 0, at: 0.5, len: 1, name: 'Chords', notes: [{ p: 60, t: 0, d: 0.5, v: 110 }, { p: 64, t: 0.5, d: 0.5, v: 90 }] });
  addAudio(song, 1, 0, 2, 9);
  song.keepQuiet(); // the setup, made on the copy, in Rust too (commands look only at the room first)
  await song.syncNow();
  const live = await mix(song);
  assert.ok(loud(await mix(song, 0, 4, [0])), 'the synth sounds');
  const made = await bounceInPlace(song, 0);
  assert.deepEqual(made.map((i) => i.text), ['Chords (Bounce)']);
  assert.equal(song.tracks()[0].instrument, null, 'an audio track now');
  assert.equal(song.midiClips().length, 0);
  assert.ok(worst(live, await mix(song)) < 1e-4);

  // A frozen track: flattened as it is.
  const s2 = await twoTracks();
  const { freezeTrack } = await import('./freeze.js');
  await freezeTrack(s2, 1);
  const live2 = await mix(s2);
  const m2 = await bounceInPlace(s2, 1);
  assert.equal(m2.length, 1);
  assert.equal(s2.tracks()[1].frozen, null);
  assert.ok(worst(live2, await mix(s2)) < 1e-4);
});

test('lostSends: the tracks of a group whose sends go with them when it is bounced in place', () => {
  const tracks = [
    { lane: 0, name: 'Bus', group: true, sends: [0.5] },
    { lane: 1, name: 'Keys', output: 0, sends: [0.4] },
    { lane: 2, name: 'Bass', output: 0, sends: [0] },
    { lane: 3, name: 'Vox', sends: [0.7] },
  ];
  assert.deepEqual(lostSends(tracks, 0), ['Keys'], 'its own sends stay; a track outside it is not its');
  assert.deepEqual(lostSends(tracks, 3), [], 'a track bounced in place keeps its sends');
});

test('Bounce Group in Place: the group becomes an audio track playing its bus', async () => {
  const song = await twoTracks();
  const g = L.groupTracks(song.world, song.roomId, [0, 1], 'Band');
  L.insertDevice(song.world, song.roomId, g, 'saturator');
  song.keepQuiet(); // the setup, made on the copy, in Rust too (commands look only at the room first)
  await song.syncNow();
  const live = await mix(song);
  const made = await bounceInPlace(song, g);
  assert.equal(song.undos.at(-1).label, 'Bounce group in place');
  assert.ok(made.length >= 1);
  const t = song.tracks()[g];
  assert.equal(t.group, false);
  assert.equal(t.name, 'Band');
  assert.ok(t.devices.some((d) => d.kind === 'saturator' && d.on === false), 'its devices kept, off');
  assert.ok(!song.tracks().some((x) => x.name === 'Bass'), 'its tracks are gone');
  assert.ok(worst(live, await mix(song)) < 1e-4, `${worst(live, await mix(song))}`);
});

test('Bounce to New Track: clips selected, the original switched off, the song the same', async () => {
  const song = await twoTracks();
  const live = await mix(song);
  const clips = song.audioClips().filter((c) => c.lane === 0);
  const lanes = await bounceToNewTrack(song, newTrackSources(song.tracks(), { clips }));
  assert.deepEqual(lanes, [1]);
  assert.equal(song.undos.at(-1).label, 'Bounce to new track');
  const tracks = song.tracks();
  assert.equal(tracks[0].active, false, 'the original is kept, switched off');
  assert.equal(tracks[1].name, 'Bass (Bounce)');
  assert.equal(tracks[1].gain, 0.6);
  assert.equal(tracks[1].pan, 0.3);
  assert.equal(tracks[1].color, tracks[0].color);
  assert.equal(tracks[2].name, 'Pad', 'the track below moved down');
  assert.deepEqual(song.audioClips().filter((c) => c.lane === 1).map((c) => c.name).sort(), ['Riff A (Bounce)', 'Riff B (Bounce)']);
  assert.ok(worst(live, await mix(song)) < 1e-4, `${worst(live, await mix(song))}`);
});

test('Bounce Group to New Track over a time selection; one clip of the selection', async () => {
  const song = await twoTracks();
  const g = L.groupTracks(song.world, song.roomId, [0, 1], 'Band');
  addAudio(song, 3, 0, 3, 11, 'Outside');
  song.keepQuiet(); // the setup, made on the copy, in Rust too (commands look only at the room first)
  await song.syncNow();
  const live = await mix(song, 0.2, 2.6);
  const lanes = await bounceToNewTrack(song, newTrackSources(song.tracks(), { range: { start: 0.2, end: 2.6, lanes: new Set([g, g + 1]) } }));
  assert.equal(song.undos.at(-1).label, 'Bounce group to new track');
  assert.deepEqual(lanes, [3], 'after the group\'s tracks');
  const t = song.tracks()[3];
  assert.equal(t.name, 'Band (Bounce)');
  assert.equal(t.output ?? null, null, 'not inside the group');
  assert.equal(song.tracks()[g].active, false);
  const cs = song.audioClips().filter((c) => c.lane === 3);
  assert.equal(cs.length, 1);
  assert.ok(Math.abs(cs[0].at - 0.2) < 1e-6 && Math.abs(cs[0].len - 2.4) < 2e-3, JSON.stringify(cs[0]));
  // Over the selection the song sounds as it did (the outside track plays on).
  assert.ok(worst(live, await mix(song, 0.2, 2.6)) < 1e-4, `${worst(live, await mix(song, 0.2, 2.6))}`);
});

test('Paste Bounced Audio: the copied clip as it sounds now, on an audio track or an empty MIDI track', async () => {
  const song = await twoTracks();
  const a = song.audioClips().find((c) => c.name === 'Riff A');
  // Its sound live, alone, on its own track as the paste target will play it (same fader).
  L.setTrack(song.world, song.roomId, 5, { gain: 0.6, pan: 0.3 });
  L.setTrack(song.world, song.roomId, 6, { gain: 0.6, pan: 0.3, instrument: L.synthOf(null) });
  song.keepQuiet(); // the setup, made on the copy, in Rust too (commands look only at the room first)
  await song.syncNow();
  const solo = onlyClips(song.world, song.roomId, new Set([0]), new Set([a.id]));
  const s = Object.assign(Object.create(Object.getPrototypeOf(song)), song, { world: solo });
  const live = await mix(s, 0.25, 2, [0]);
  const made = await pasteBounced(song, { copied: { ids: [a.id] }, lane: 5, at: 3.25 });
  assert.equal(song.undos.at(-1).label, 'Paste bounced audio');
  assert.equal(made.length, 1);
  assert.equal(made[0].text, 'Riff A (Bounce)');
  const pasted = await mix(song, 3.25, 5, [5]);
  assert.ok(loud(pasted));
  assert.ok(worst(live, pasted) < 1e-4, `pasted against live: ${worst(live, pasted)}`);
  // An empty MIDI track becomes an audio track.
  await pasteBounced(song, { copied: { ids: [a.id] }, lane: 6, at: 3.25 });
  assert.equal(song.tracks()[6].instrument, null);
  // A MIDI track with clips refuses; what was copied and is gone refuses.
  L.setTrack(song.world, song.roomId, 7, { instrument: L.synthOf(null) });
  L.addMidiClip(song.world, song.roomId, { lane: 7, at: 0, len: 1 });
  await assert.rejects(pasteBounced(song, { copied: { ids: [a.id] }, lane: 7, at: 0 }), /empty MIDI track/);
  await assert.rejects(pasteBounced(song, { copied: { ids: ['gone'] }, lane: 5, at: 0 }), /Copy clips first/);
});

test('Paste Bounced Audio onto a take lane: a new take, as long as the others, the bounce where it was pasted', async () => {
  const song = await twoTracks();
  const takes = [];
  for (let k = 0; k < 2; k++) {
    const id = M.newId('m');
    const n = 4 * 48000;
    song.files[id] = { mime: 'audio/wav', data: toBase64(wavFloat32(noise(n, 0.2, 20 + k), noise(n, 0.2, 30 + k))) };
    takes.push({ media: id, mime: 'audio/wav', seconds: 4 });
  }
  const item = L.addTakeGroup(song.world, song.roomId, { lane: 4, at: 1, takes });
  song.keepQuiet(); // the setup, made on the copy, in Rust too (commands look only at the room first)
  await song.syncNow();
  const a = song.audioClips().find((c) => c.name === 'Riff A');
  const take = await pasteBounced(song, { copied: { ids: [a.id] }, lane: 4, at: 2, takeGroup: item.id });
  assert.equal(take.name, 'Take 3 (Bounce)');
  const g = L.takeGroupOf(song.world, song.roomId, item.id);
  assert.equal(g.takes.length, 3);
  assert.ok(Math.abs(g.takes[2].seconds - 4) < 2e-3);
  assert.equal(M.itemOf(song.world, item.id).active, g.takes[1].id, 'the comp still plays what it did');
});
