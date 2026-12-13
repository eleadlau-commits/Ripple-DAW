import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Night bus' }, 1000);
  const take = (media, seconds) => ({ kind: 'memo', media, seconds });
  const a = M.makeItem(w, room.id, { ...take('m1', 10), at: 2, lane: 0, text: 'Vocal' });
  const b = M.makeItem(w, room.id, { ...take('m2', 8), at: 0, lane: 9 });
  const free = M.makeItem(w, room.id, { ...take('m3', 4), at: null });
  return { w, room, a, b, free };
}

test('recordings on the time scale are clips on the track of their lane', () => {
  const { w, room, a } = song();
  const clips = L.clipsOf(w, room.id);
  assert.equal(clips.length, 2);
  const c = clips.find((x) => x.id === a.id);
  assert.equal(c.lane, 0);
  assert.equal(c.at, 2);
  assert.equal(c.len, 10);
  assert.equal(c.media, 'm1');
  assert.equal(c.name, 'Vocal');
});

test('free recordings are the bin, not clips', () => {
  const { w, room, free } = song();
  assert.deepEqual(L.binOf(w, room.id).map((i) => i.id), [free.id]);
});

test('there are at least 8 tracks, and enough for every lane in use', () => {
  const { w, room } = song();
  const tracks = L.tracksOf(w, room.id);
  assert.equal(tracks.length, 10, 'lane 9 is in use');
  assert.equal(tracks[3].name, 'Track 4');
  assert.equal(tracks[0].gain, 1);
});

test('track settings store only what differs from the defaults', () => {
  const { w, room } = song();
  L.setTrack(w, room.id, 2, { name: 'Bass', mute: true });
  L.setTrack(w, room.id, 2, { gain: 1 });
  assert.deepEqual(room.tracks, [{ lane: 2, name: 'Bass', mute: true }]);
  L.setTrack(w, room.id, 2, { name: '', mute: false });
  assert.deepEqual(room.tracks, [], 'back to defaults: nothing stored');
  assert.equal(L.setTrack(w, room.id, L.MAX_TRACKS, { mute: true }), null);
});

test('mute and solo decide which tracks sound', () => {
  const { w, room } = song();
  L.setTrack(w, room.id, 1, { solo: true });
  L.setTrack(w, room.id, 3, { solo: true, mute: true });
  const t = L.tracksOf(w, room.id);
  assert.equal(L.audible(t, 0), false);
  assert.equal(L.audible(t, 1), true);
  assert.equal(L.audible(t, 3), false);
});

test('trim and fades are clamped to the take', () => {
  const { w, room, a } = song();
  L.trimClip(w, a.id, { start: 3, end: 50 });
  L.fadeClip(w, a.id, { fadeIn: 1, fadeOut: 100 });
  const c = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  assert.equal(c.offset, 3);
  assert.equal(c.len, 7);
  assert.equal(c.fadeIn, 1);
  assert.equal(c.fadeOut, 7);
});

test('moving a clip changes only where it sits', () => {
  const { w, room, a } = song();
  L.moveClip(w, a.id, { at: 4.12345, lane: 3 });
  const c = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  assert.ok(Math.abs(c.at - 4.12345) < 1e-6, 'kept to the beat grid (a millionth of a beat), not the millisecond');
  assert.equal(c.lane, 3);
  assert.equal(c.len, 10);
});

test('tempo has defaults and limits', () => {
  const { w, room } = song();
  assert.deepEqual(L.tempoOf(room), { bpm: 120, beats: 4, startOffset: 0 });
  L.setTempo(w, room.id, { bpm: 5000, beats: 3 });
  assert.deepEqual(L.tempoOf(room), { bpm: 999, beats: 3, startOffset: 0 });
});

test("Lite's fields survive Flowstate's loader unchanged", () => {
  const { w, room, a } = song();
  L.setTrack(w, room.id, 0, { name: 'Lead' });
  L.setTempo(w, room.id, { bpm: 90 });
  L.trimClip(w, a.id, { start: 1, end: 5 });
  const back = M.mend(JSON.parse(JSON.stringify(w)));
  const r = back.rooms.find((x) => x.id === room.id);
  assert.deepEqual(r.tracks, [{ lane: 0, name: 'Lead' }]);
  assert.equal(r.tempo.bpm, 90);
  assert.deepEqual(back.items.find((x) => x.id === a.id).trim, { start: 1, end: 5 });
});

test('the song ends where its last clip ends', () => {
  const { w, room } = song();
  assert.equal(L.endOf(L.clipsOf(w, room.id)), 12);
});

test('the sample song opens: three clips on lanes 0 to 2 and one recording in the bin', async () => {
  const { readFileSync } = await import('node:fs');
  const { unpack } = await import('../bundle.js');
  const b = unpack(readFileSync(new URL('../samples/demo.briktion', import.meta.url), 'utf8'));
  const w = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  const clips = L.clipsOf(w, b.room.id);
  assert.deepEqual(clips.map((c) => c.lane).sort(), [0, 1, 2]);
  assert.equal(L.binOf(w, b.room.id).length, 1);
  for (const c of clips) assert.ok(b.files[c.media], `file for ${c.name}`);
});

test('the loop brace is off until set, and survives the loader', () => {
  const { w, room } = song();
  assert.deepEqual(L.loopOf(M.roomOf(w, room.id)), { start: 0, end: 0, on: false });
  L.setLoop(w, room.id, { start: 4, end: 2, on: true });
  assert.deepEqual(L.loopOf(M.roomOf(w, room.id)), { start: 4, end: 4, on: false }, 'an empty loop is off');
  L.setLoop(w, room.id, { end: 8, on: true });
  const back = M.mend(JSON.parse(JSON.stringify(w)));
  assert.deepEqual(L.loopOf(back.rooms.find((r) => r.id === room.id)), { start: 4, end: 8, on: true });
});

test('splitting a clip makes two that play the same audio end to end', () => {
  const { w, room, a } = song();
  L.trimClip(w, a.id, { start: 1, end: 9 }); // plays 8 s from 2 s on the time scale
  L.fadeClip(w, a.id, { fadeIn: 0.5, fadeOut: 0.25 });
  assert.equal(L.splitClip(w, a.id, 2), null, 'not at the very edge');
  const right = L.splitClip(w, a.id, 5);
  const [l, r] = [a.id, right.id].map((id) => L.clipsOf(w, room.id).find((c) => c.id === id));
  assert.deepEqual([l.at, l.offset, l.len, l.fadeIn, l.fadeOut], [2, 1, 3, 0.5, 0]);
  assert.deepEqual([r.at, r.offset, r.len, r.fadeIn, r.fadeOut], [5, 4, 5, 0, 0.25]);
  assert.equal(r.media, l.media);
  assert.equal(r.lane, l.lane);
});

test('copies get a new id and the same audio', () => {
  const { w, room, a } = song();
  const c = L.copyClip(w, a.id, { at: 20, lane: 3 });
  assert.ok(c.id !== a.id);
  const clips = L.clipsOf(w, room.id);
  assert.equal(clips.length, 3);
  const cc = clips.find((x) => x.id === c.id);
  assert.deepEqual([cc.at, cc.lane, cc.media, cc.len], [20, 3, 'm1', 10]);
});

test('dragging an edge trims without moving the audio', () => {
  const { w, room, a } = song(); // at 2, 10 s long
  L.resizeClip(w, a.id, 'start', 4);
  let c = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  assert.deepEqual([c.at, c.offset, c.len], [4, 2, 8]);
  L.resizeClip(w, a.id, 'start', -5); // can't go before the take's start
  c = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  assert.deepEqual([c.at, c.offset, c.len], [2, 0, 10]);
  L.resizeClip(w, a.id, 'end', 7);
  c = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  assert.deepEqual([c.at, c.offset, c.len], [2, 0, 5]);
  L.resizeClip(w, a.id, 'end', 50); // nor past its end
  c = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  assert.equal(c.len, 10);
});

test('master gain and decibels', () => {
  const { w, room } = song();
  assert.equal(L.masterOf(M.roomOf(w, room.id)).gain, 1);
  L.setMaster(w, room.id, { gain: 9 });
  assert.equal(L.masterOf(M.roomOf(w, room.id)).gain, 4, 'at most +12 dB');
  assert.equal(L.toDb(1), 0);
  assert.equal(Math.round(L.toDb(0.5) * 100) / 100, -6.02);
  assert.equal(L.toDb(0), -Infinity);
  assert.equal(L.fromDb(-80), 0);
  assert.ok(Math.abs(L.fromDb(6) - 1.995) < 1e-3);
});

test('track effects: EQ and compressor changes merge, sends clamp, defaults store nothing', () => {
  const { w, room } = song();
  let t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.sends, [0, 0, 0, 0, 0, 0, 0, 0]);
  assert.equal(t.eq.on, false);
  assert.equal(t.comp.ratio, 4);
  L.setTrack(w, room.id, 0, { eq: { on: true, mid: -3 } });
  L.setTrack(w, room.id, 0, { eq: { midFreq: 2500 } });
  L.setTrack(w, room.id, 0, { sends: [0.5, 7] });
  t = L.tracksOf(w, room.id)[0];
  assert.equal(t.eq.on, true);
  assert.equal(t.eq.mid, -3);
  assert.equal(t.eq.midFreq, 2500);
  assert.deepEqual(t.sends, [0.5, 1, 0, 0, 0, 0, 0, 0]);
  assert.equal(room.tracks[0].comp, undefined, 'an untouched compressor is not stored');
  L.setTrack(w, room.id, 0, { comp: { on: true, threshold: -99 } });
  assert.equal(L.tracksOf(w, room.id)[0].comp.threshold, -60);
  L.setTrack(w, room.id, 0, { eq: L.eqOf(null), comp: L.compOf(null), sends: [0, 0] });
  assert.deepEqual(room.tracks, []);
});

test('device chains: add, move and remove devices; any kind again; plug-ins kept', () => {
  const { w, room } = song();
  let t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.chain, ['plugins', 'eq', 'comp']);
  assert.equal(room.tracks?.[0]?.chain, undefined, 'the default chain is not stored');
  L.addDevice(w, room.id, 0, 'saturator');
  t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.chain, ['plugins', 'eq', 'comp', 'saturator']);
  assert.equal(t.saturator.on, true, 'a new device starts switched on');
  L.setTrack(w, room.id, 0, { saturator: { drive: 99, curve: 'nope' } });
  t = L.tracksOf(w, room.id)[0];
  assert.equal(t.saturator.drive, 36);
  assert.equal(t.saturator.curve, 'warm');
  assert.equal(t.saturator.on, true, 'settings merge');
  L.moveDevice(w, room.id, 0, 'saturator', 0);
  L.addDevice(w, room.id, 0, 'gate', 0);
  assert.deepEqual(L.tracksOf(w, room.id)[0].devices.map((d) => d.id), ['gate', 'saturator', 'eq', 'comp']);
  L.addDevice(w, room.id, 0, 'gate', 3); // a second gate
  assert.deepEqual(L.tracksOf(w, room.id)[0].devices.map((d) => d.id), ['gate', 'saturator', 'eq', 'gate-2', 'comp']);
  assert.deepEqual(L.tracksOf(w, room.id)[0].chain, ['plugins', 'gate', 'saturator', 'eq', 'comp'], 'the old field: each kind once');
  assert.equal(L.removeDevice(w, room.id, 0, 'plugins'), null, 'the plug-in slots stay');
  L.removeDevice(w, room.id, 0, 'eq');
  L.removeDevice(w, room.id, 0, 'gate');
  assert.deepEqual(L.tracksOf(w, room.id)[0].devices.map((d) => d.id), ['saturator', 'gate-2', 'comp']);
  assert.deepEqual(L.chainOf(['eq', 'eq', 'bogus']), ['plugins', 'eq']);
  const u = L.utilityOf({ width: 9, bassMono: -4, mono: 1 });
  assert.equal(u.width, 4);
  assert.equal(u.bassMono, 0);
  assert.equal(u.mono, true);
  assert.equal(L.gateOf({ threshold: 5 }).threshold, 0);
});

test('modulation, space and band devices: added on at their defaults, held to range, kept when saved', () => {
  const { w, room } = song();
  for (const key of L.EFFECT_KEYS) L.addDevice(w, room.id, 1, key);
  let t = L.tracksOf(w, room.id)[1];
  assert.deepEqual(t.chain, ['plugins', 'eq', 'comp', 'autoFilter', 'chorus', 'phaser', 'reverb', 'delay', 'multiband', 'glue', 'limiter', 'eq8', 'redux']);
  for (const key of L.EFFECT_KEYS) assert.equal(t[key].on, true, key);
  assert.equal(t.autoFilter.type, 'lowpass');
  assert.equal(t.delay.sync, true);
  assert.equal(t.multiband.midRatio, 3);
  L.setTrack(w, room.id, 1, { autoFilter: { cutoff: 99999, type: 'bogus', lfoShape: 'random' }, phaser: { poles: 7 }, multiband: { highGain: 40, lowUp: 2 } });
  t = L.tracksOf(w, room.id)[1];
  assert.equal(t.autoFilter.cutoff, 20000);
  assert.equal(t.autoFilter.type, 'lowpass');
  assert.equal(t.autoFilter.lfoShape, 'random');
  assert.equal(t.autoFilter.on, true, 'settings merge');
  assert.equal(t.phaser.poles, 4, 'an odd pole count is not one');
  assert.equal(t.multiband.highGain, 24);
  assert.equal(t.multiband.lowUp, 2);
  // Stored only where they differ from the defaults, and read back the same.
  const stored = room.tracks.find((x) => x.lane === 1);
  assert.equal(stored.multiband.lowUp, 2);
  assert.deepEqual(L.tracksOf(w, room.id)[1].multiband, t.multiband);
  assert.equal(L.tracksOf(w, room.id)[0].chorus.on, false, 'other tracks keep them off');
  assert.equal(L.delayOf({ sync: false }).sync, false);
  // A track's reverb and delay start at 30% wet; a return's (the same devices) all wet.
  assert.equal(t.reverb.mix, 0.3);
  assert.equal(L.reverbOf(null, true).mix, 1);
});

test('groups: Ctrl+G makes a group above the tracks, shifting everything below; ungroup undoes it', () => {
  const { w, room, a, b } = song(); // a on lane 0, b on lane 9
  L.setTrack(w, room.id, 2, { name: 'Bass', sidechain: { comp: 9 } });
  const midi = L.addMidiClip(w, room.id, { lane: 3, at: 0, len: 1 });
  const g = L.groupTracks(w, room.id, [3, 2]);
  assert.equal(g, 2, 'above the first picked track');
  let t = L.tracksOf(w, room.id);
  assert.equal(t[2].group, true);
  assert.equal(t[2].name, 'Group');
  assert.equal(t[3].name, 'Bass');
  assert.equal(t[3].output, 2);
  assert.equal(t[4].output, 2);
  assert.equal(t[3].sidechain.comp, 10, 'routes follow the shift');
  assert.equal(M.itemOf(w, b.id).lane, 10);
  assert.equal(M.itemOf(w, a.id).lane, 0);
  assert.equal(L.midiClipsOf(w, room.id).find((c) => c.id === midi.id).lane, 4);
  // A clip can't go onto a group track.
  L.moveClip(w, a.id, { lane: 2, at: 1 });
  assert.equal(M.itemOf(w, a.id).lane, 0);
  assert.equal(M.itemOf(w, a.id).at, 1);
  // Folding hides the group's tracks; groups nest.
  L.setTrack(w, room.id, 2, { folded: true });
  assert.deepEqual([...L.hiddenLanes(L.tracksOf(w, room.id))], [3, 4]);
  const outer = L.groupTracks(w, room.id, [2]);
  t = L.tracksOf(w, room.id);
  assert.equal(outer, 2);
  assert.equal(t[3].output, 2);
  assert.deepEqual(L.groupsOf(t, 5), [3, 2]);
  // Ungroup: the inner group's tracks go to the outer group.
  assert.ok(L.ungroup(w, room.id, 3));
  t = L.tracksOf(w, room.id);
  assert.equal(t[3].name, 'Bass');
  assert.equal(t[3].output, 2);
  assert.equal(M.itemOf(w, b.id).lane, 10);
  assert.ok(L.ungroup(w, room.id, 2));
  t = L.tracksOf(w, room.id);
  assert.equal(t[2].name, 'Bass');
  assert.equal(t[2].output, null);
  assert.equal(t[2].sidechain.comp, 9);
  assert.equal(M.itemOf(w, b.id).lane, 9);
});

test('nothing lands on a group track: new, copied, imported or from the bin', () => {
  const { w, room, a } = song(); // a on lane 0
  const g = L.groupTracks(w, room.id, [1, 2]); // group on 1, tracks 2 and 3
  assert.equal(g, 1);
  const t = L.tracksOf(w, room.id);
  assert.equal(L.clipLane(t, 1), 2, 'the group\'s first track');
  assert.equal(L.clipLane(t, 0), 0);
  assert.equal(L.addMidiClip(w, room.id, { lane: 1, at: 0, len: 1 }).lane, 2);
  assert.equal(L.copyClip(w, a.id, { lane: 1 }).lane, 2);
  const x = L.addMidiClip(w, room.id, { lane: 3, at: 2, len: 1 });
  assert.equal(L.updateMidi(w, x.id, { lane: 1 }).lane, 3);
  // From the bin onto the group: its first track.
  L.removeClip(w, a.id);
  L.moveClip(w, a.id, { lane: 1, at: 4 });
  assert.equal(M.itemOf(w, a.id).lane, 2);
});

test('grouping at MAX_TRACKS tracks is refused rather than losing the last track', () => {
  const { w, room } = song();
  L.setTrack(w, room.id, L.MAX_TRACKS - 1, { name: 'Last' });
  assert.equal(L.groupTracks(w, room.id, [5]), null);
  assert.equal(L.tracksOf(w, room.id)[L.MAX_TRACKS - 1].name, 'Last');
});

test('only the sidechain that makes a loop is let go', () => {
  const { w, room } = song();
  L.setTrack(w, room.id, 2, { group: true });
  L.setTrack(w, room.id, 3, { output: 2 });
  L.setTrack(w, room.id, 4, { sidechain: { comp: 0 } }); // fine
  L.setTrack(w, room.id, 3, { sidechain: { gate: 2 } }); // 3 feeds 2, so 3 can't listen to 2
  L.setTrack(w, room.id, 1, { sidechain: { comp: 0 } }); // fine, and before 3
  const t = L.tracksOf(w, room.id);
  assert.equal(t[3].sidechain.gate, null);
  assert.equal(t[4].sidechain.comp, 0);
  assert.equal(t[1].sidechain.comp, 0);
});

test('routes that cannot be are taken back to the master', () => {
  const { w, room } = song();
  L.setTrack(w, room.id, 1, { output: 2 }); // 2 is not a group
  L.setTrack(w, room.id, 3, { group: true, output: 4 });
  L.setTrack(w, room.id, 4, { group: true, output: 3 }); // a loop
  L.setTrack(w, room.id, 5, { sidechain: { comp: 5, gate: 60 } });
  const t = L.tracksOf(w, room.id);
  assert.equal(t[1].output, null);
  assert.ok(t[3].output == null || t[4].output == null, 'the loop is broken');
  assert.equal(t[5].sidechain.comp, null);
  assert.equal(t[5].sidechain.gate, null);
});

test('returns: A reverb and B delay, settings merged and kept in range', () => {
  const { w, room } = song();
  const [a, b] = L.returnsOf(room);
  assert.equal(a.key, 'A');
  assert.equal(a.reverb.size, 0.7);
  assert.equal(b.delay.beats, 0.75);
  assert.equal(b.delay.pingPong, true);
  L.setReturn(w, room.id, 1, { delay: { feedback: 2 } });
  L.setReturn(w, room.id, 1, { gain: 0.5, delay: { beats: 0.5 } });
  L.setReturn(w, room.id, 0, { mute: true });
  const [a2, b2] = L.returnsOf(room);
  assert.equal(b2.delay.feedback, 0.95);
  assert.equal(b2.delay.beats, 0.5);
  assert.equal(b2.gain, 0.5);
  assert.equal(a2.mute, true);
  assert.equal(room.returns[0].key, undefined, 'names are not stored');
  assert.equal(L.setReturn(w, room.id, 5, {}), null);
});

test('returns: an older song reads as A with the reverb and B with the delay, sounding the same', () => {
  const { w, room } = song();
  // As M13 saved them: two entries, no chain; and track sends of two.
  M.updateRoom(w, room.id, {
    returns: [{ gain: 0.8, pan: -0.2, mute: false, reverb: { size: 0.9, damp: 0.1, width: 1, predelay: 40 } }, { gain: 1, pan: 0, mute: true, delay: { beats: 0.5, feedback: 0.2, pingPong: false, tone: 3000 } }],
    tracks: [{ lane: 0, sends: [0.5, 0.25] }],
  });
  const [a, b, ...more] = L.returnsOf(room);
  assert.equal(more.length, 0);
  assert.deepEqual(a.chain, ['plugins', 'reverb']);
  assert.deepEqual(b.chain, ['plugins', 'delay']);
  assert.deepEqual([a.name, b.name, a.lane, b.lane], ['Reverb', 'Delay', L.RETURN_LANE, L.RETURN_LANE + 1]);
  assert.equal(a.reverb.size, 0.9);
  assert.equal(b.delay.tone, 3000);
  // They saved no switch or dry/wet: on and all wet, as they sounded; B's delay synced.
  assert.deepEqual([a.reverb.on, a.reverb.mix, b.delay.on, b.delay.mix, b.delay.sync, b.delay.pingPong], [true, 1, true, 1, true, false]);
  assert.equal(b.mute, true);
  assert.equal(a.gain, 0.8);
  const t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.sends, [0.5, 0.25, 0, 0, 0, 0, 0, 0]);
  assert.deepEqual(t.sendsPre, new Array(8).fill(false), 'older sends are after the fader');
  // Written back, the old fields are still there, with the new ones beside them.
  L.setReturn(w, room.id, 0, { pan: 0 });
  assert.equal(room.returns[0].reverb.size, 0.9);
  assert.equal(room.returns[1].delay.beats, 0.5);
  assert.deepEqual(room.returns[1].chain, ['plugins', 'delay']);
});

test('returns: add up to eight, each a track with a chain; sends go forward only', () => {
  const { w, room } = song();
  assert.equal(L.returnsOf(room).length, 2, 'a new song has A and B');
  for (let i = 2; i < L.MAX_RETURNS; i++) assert.equal(L.addReturn(w, room.id, i === 3 ? 'delay' : 'reverb'), i);
  assert.equal(L.addReturn(w, room.id), null, 'eight at most');
  const list = L.returnsOf(room);
  assert.deepEqual(list.map((r) => r.key).join(''), 'ABCDEFGH');
  assert.deepEqual(list[3].chain, ['plugins', 'delay']);
  // setTrack on a return's lane changes the return; devices add as on tracks, reverb included.
  L.setTrack(w, room.id, L.RETURN_LANE + 2, { gain: 0.5, sends: [1, 1, 1, 0.5, 0, 0, 0, 0], sendsPre: [false, false, false, true] });
  assert.ok(L.addDevice(w, room.id, L.RETURN_LANE + 2, 'eq', 0));
  assert.ok(L.addDevice(w, room.id, L.RETURN_LANE + 2, 'delay'));
  assert.ok(L.addDevice(w, room.id, L.RETURN_LANE + 2, 'chorus'), 'returns take every effect');
  assert.ok(L.addDevice(w, room.id, 0, 'reverb'), 'tracks have the same reverb');
  assert.equal(L.tracksOf(w, room.id)[0].reverb.mix, 0.3);
  const c = L.ownerOf(w, room.id, L.RETURN_LANE + 2);
  assert.deepEqual(c.chain, ['plugins', 'eq', 'reverb', 'delay', 'chorus']);
  assert.deepEqual(c.devices.map((d) => d.id), ['eq', 'reverb', 'delay', 'chorus']);
  assert.deepEqual([c.delay.on, c.delay.mix, c.chorus.on], [true, 1, true], "a return's delay arrives all wet");
  L.setTrack(w, room.id, L.RETURN_LANE + 2, { reverb: { mix: 0.4 } });
  assert.equal(L.ownerOf(w, room.id, L.RETURN_LANE + 2).reverb.mix, 0.4);
  assert.equal(L.ownerOf(w, room.id, L.RETURN_LANE + 2).reverb.size, 0.7, 'merged');
  assert.equal(room.returns[3].chorus, undefined, 'effects at their defaults are not stored');
  assert.equal(c.eq.on, true);
  assert.equal(c.gain, 0.5);
  assert.deepEqual(c.sends, [0, 0, 0, 0.5, 0, 0, 0, 0], 'only to later returns');
  assert.equal(c.sendsPre[3], true);
});

test('returns: taking one away moves the sends to later ones up a letter', () => {
  const { w, room } = song();
  L.addReturn(w, room.id);
  L.addReturn(w, room.id, 'delay');
  L.setTrack(w, room.id, 1, { sends: [0.1, 0.2, 0.3, 0.4], sendsPre: [false, true, false, true] });
  L.setAutomation(w, room.id, 1, 'sendC', [[0, 0.3], [1, 0.6]]);
  L.setAutomation(w, room.id, 1, 'sendB', [[0, 0.2]]);
  L.setReturn(w, room.id, 0, { sends: [0, 0.5, 0.7, 0.9] });
  L.setReturn(w, room.id, 2, { name: 'Plate' });
  assert.ok(L.removeReturn(w, room.id, 1));
  const list = L.returnsOf(room);
  assert.deepEqual(list.map((r) => r.name), ['Reverb', 'Plate', 'Delay']);
  const t = L.tracksOf(w, room.id)[1];
  assert.deepEqual(t.sends.slice(0, 4), [0.1, 0.3, 0.4, 0]);
  assert.deepEqual(t.sendsPre.slice(0, 4), [false, false, true, false]);
  assert.deepEqual(Object.keys(t.automation).sort(), ['sendB']);
  assert.deepEqual(t.automation.sendB, [[0, 0.3], [1, 0.6]], 'C\'s automation is now B\'s');
  assert.deepEqual(list[0].sends.slice(0, 3), [0, 0.7, 0.9]);
  assert.equal(L.removeReturn(w, room.id, 7), false);
});

test('MIDI clips: add, move, split, resize, copy and remove, notes in beats', () => {
  const { w, room } = song();
  L.setTempo(w, room.id, { bpm: 120 }); // a beat is 0.5 s
  const c = L.addMidiClip(w, room.id, { lane: 3, at: 1, len: 2, notes: [{ p: 60, t: 0, d: 1 }, { p: 64, t: 2, d: 2, v: 90 }, { p: 200, t: -1 }] }, 5);
  assert.equal(L.midiClipsOf(w, room.id).length, 1);
  assert.deepEqual(c.notes.map((n) => [n.t, n.p]), [[0, 60], [0, 127], [2, 64]], 'kept in range, sorted');
  assert.equal(L.tracksOf(w, room.id).length, 10, 'lane 9 is in use by an audio clip');
  assert.ok(L.isMidi(w, c.id));
  const v = L.midiView(c, L.tempoOf(room));
  assert.equal(v.notes.length, 3);
  assert.deepEqual(v.notes[2], { p: 64, t: 1, d: 1, v: 90 });
  L.moveClip(w, c.id, { at: 3, lane: 4 });
  assert.equal(L.midiClipsOf(w, room.id)[0].at, 3);
  const right = L.splitClip(w, c.id, 4, 6);
  assert.equal(right.offset, 2, 'one second in is two beats');
  assert.equal(right.at, 4);
  const [left] = L.midiClipsOf(w, room.id);
  assert.equal(left.len, 1);
  assert.deepEqual(L.midiView(right, L.tempoOf(room)).notes.map((n) => n.p), [64]);
  L.resizeClip(w, right.id, 'start', 3.5);
  const r2 = L.midiClipsOf(w, room.id).find((x) => x.id === right.id);
  assert.equal(r2.at, 3.5);
  assert.equal(r2.offset, 1);
  const copy = L.copyClip(w, right.id, { at: 10 }, 7);
  assert.ok(copy.id !== right.id);
  assert.equal(L.midiClipsOf(w, room.id).length, 3);
  L.removeClip(w, copy.id);
  assert.equal(L.midiClipsOf(w, room.id).length, 2);
});

test('a MIDI clip keeps its scale, checked, and only when it has one', () => {
  const { w, room } = song();
  const c = L.addMidiClip(w, room.id, { lane: 3, at: 0, len: 2 });
  assert.equal('scale' in c, false, 'no scale field until one is set');
  const s = L.updateMidi(w, c.id, { scale: { on: true, root: 14, mode: 'nope' } }).scale;
  assert.deepEqual(s, { on: true, root: 11, mode: 'major' });
  L.updateMidi(w, c.id, { scale: { on: true, root: 9, mode: 'minor' } });
  const copy = L.copyClip(w, c.id, { at: 4 }, 9);
  assert.deepEqual(copy.scale, { on: true, root: 9, mode: 'minor' }, 'copies keep it');
  assert.ok(Object.values(L.SCALES).every((x) => x.steps[0] === 0 && x.steps.every((v, i, a) => i === 0 || v > a[i - 1])));
});

test('every lane\'s clip scale at once is each lane\'s own (a sync asks for all 500)', () => {
  const { w, room } = song();
  const a = L.addMidiClip(w, room.id, { lane: 2, at: 0, len: 2 });
  const b = L.addMidiClip(w, room.id, { lane: 2, at: 4, len: 2 });
  const c = L.addMidiClip(w, room.id, { lane: 5, at: 0, len: 2 });
  L.addMidiClip(w, room.id, { lane: 1, at: 0, len: 2 });
  L.updateMidi(w, a.id, { scale: { on: false, root: 2, mode: 'minor' } });
  L.updateMidi(w, b.id, { scale: { on: true, root: 9, mode: 'minor' } });
  L.updateMidi(w, c.id, { scale: { on: true, root: 4, mode: 'dorian' } });
  const all = L.clipScalesOf(w, room.id);
  for (let lane = 0; lane < 8; lane++) assert.deepEqual(all.get(lane) ?? null, L.clipScaleOf(w, room.id, lane), `lane ${lane}`);
  assert.deepEqual([...all.keys()].sort(), [2, 5]);
});

test('instrument tracks keep the synth settings that differ', () => {
  const { w, room } = song();
  assert.equal(L.tracksOf(w, room.id)[1].instrument, null);
  L.setTrack(w, room.id, 1, { instrument: L.synthOf(null) });
  L.setTrack(w, room.id, 1, { instrument: { cutoff: 900, osc1: 'square' } });
  const t = L.tracksOf(w, room.id)[1];
  assert.equal(t.instrument.cutoff, 900);
  assert.equal(t.instrument.osc1, 'square');
  assert.equal(t.instrument.amp.release, 250);
  assert.equal(L.synthOf({ osc1: 'noise' }).osc1, 'saw');
});

test('a warped recording follows the song tempo; trims stay in its own seconds', () => {
  const { w, room, a } = song();
  L.setTempo(w, room.id, { bpm: 120 });
  L.setWarp(w, a.id, { on: true, bpm: 120 });
  let c = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  assert.equal(c.len, 10);
  assert.equal(c.stretch, 1);
  L.setTempo(w, room.id, { bpm: 60 }); // half the speed: twice as long
  c = L.clipsOf(w, room.id).find((x) => x.id === a.id);
  assert.equal(c.stretch, 2);
  assert.equal(c.len, 20);
  assert.equal(c.length, 20);
  L.resizeClip(w, a.id, 'end', c.at + 8);
  assert.deepEqual(a.trim, { start: 0, end: 4 }, 'eight seconds on the time scale are four of the recording');
  const right = L.splitClip(w, a.id, c.at + 2, 9);
  assert.deepEqual(right.trim, { start: 1, end: 4 });
  L.setWarp(w, a.id, { on: false });
  assert.equal(L.clipsOf(w, room.id).find((x) => x.id === a.id).len, 1);
  assert.equal(L.warpOf(a).bpm, 120, 'the recorded tempo is kept');
});

test('a tempo change keeps MIDI, warped clips and the loop on their bars', () => {
  const { w, room, a } = song();
  L.setTempo(w, room.id, { bpm: 120, startOffset: 0 });
  L.setWarp(w, a.id, { on: true, bpm: 120 });
  const at = a.at;
  const m = L.addMidiClip(w, room.id, { lane: 1, at: 4, len: 2 });
  L.setLoop(w, room.id, { start: 2, end: 6, on: true });
  L.setTempo(w, room.id, { bpm: 60 });
  assert.equal(a.at, at * 2);
  const mc = L.midiClipsOf(w, room.id).find((c) => c.id === m.id);
  assert.equal(mc.at, 8);
  assert.equal(mc.len, 4);
  assert.deepEqual(L.loopOf(room), { start: 4, end: 12, on: true });
});

test('VST3 plug-ins sit in a track\'s slots and keep their settings', () => {
  const { w, room } = song();
  const verb = { path: 'C:\\VST3\\Big Verb.vst3', cid: 'ab'.repeat(16), name: 'Big Verb', instrument: false };
  L.setPlugin(w, room.id, 0, 1, verb);
  L.setPlugin(w, room.id, 0, -1, { path: 'C:\\VST3\\Keys.vst3', instrument: true });
  let t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.plugins.map((p) => [p.slot, p.name]), [[-1, 'Keys'], [1, 'Big Verb']]);
  L.setPluginState(w, room.id, 0, 1, 'AAEC');
  t = L.tracksOf(w, room.id)[0];
  assert.equal(t.plugins[1].state, 'AAEC');
  // Its own opt-out of the sandbox: kept with its settings, absent (sandboxed) by default.
  assert.equal(t.plugins[1].inApp, undefined);
  L.setPlugin(w, room.id, 0, 1, { ...t.plugins[1], inApp: true });
  t = L.tracksOf(w, room.id)[0];
  assert.equal(t.plugins[1].inApp, true);
  assert.equal(t.plugins[1].state, 'AAEC', 'its settings stay');
  L.setPlugin(w, room.id, 0, 1, { ...t.plugins[1], inApp: false });
  assert.equal(L.tracksOf(w, room.id)[0].plugins[1].inApp, undefined, 'back in a sandbox');
  L.setPlugin(w, room.id, 0, 1, { ...verb, name: 'Other' }); // replaces what was there
  assert.equal(L.tracksOf(w, room.id)[0].plugins.length, 2);
  L.setPlugin(w, room.id, 0, 1, null);
  L.setPlugin(w, room.id, 0, -1, null);
  assert.deepEqual(L.tracksOf(w, room.id)[0].plugins, []);
  assert.ok(!(room.tracks || []).some((x) => x.plugins), 'nothing stored once empty');
  assert.equal(L.setPlugin(w, room.id, 0, 7, verb).plugins.length, 0, 'no such slot');
});

test('automation reaches the devices: engine numbers, ranges, lanes and set values', () => {
  const { w, room } = song();
  // The engine's numbers: 0 fader, 1 pan, 2-3 sends A and B, then DeviceParam::ALL in order
  // (22, then the 30 added with the Auto Filter and the rest), then sends C to H from 128
  // (Param::index), so older songs keep their numbers.
  const base = L.AUTOMATABLE.filter((a) => a.param < L.MORE_SENDS_AT);
  assert.deepEqual(base.map((a) => a.param), base.map((_, i) => i));
  assert.equal(base.length, 4 + 60);
  assert.equal(L.AUTOMATABLE[4].key, 'eqCut');
  assert.equal(L.AUTOMATABLE[25].key, 'utilityWidth', 'the first 22 keep their numbers');
  assert.equal(L.AUTOMATABLE[26].key, 'autoFilterCutoff');
  assert.equal(base[55].key, 'multibandOutput');
  assert.equal(base.at(-1).key, 'midiVelocityRandom', 'the MIDI effects after it');
  assert.deepEqual(['reverbSize', 'reverbDamp', 'reverbMix', 'delayTime', 'delayFeedback', 'delayTone', 'delayMix'].map((k) => L.AUTOMATABLE.find((a) => a.key === k).param), [42, 43, 44, 45, 46, 47, 48]);
  const more = L.AUTOMATABLE.filter((a) => a.param >= L.MORE_SENDS_AT);
  assert.deepEqual(more.map((a) => [a.key, a.param, a.send]), 'CDEFGH'.split('').map((k, i) => [`send${k}`, 128 + i, 2 + i]));
  // Each device parameter names a real setting of its device.
  for (const a of L.AUTOMATABLE.filter((x) => x.device)) assert.ok(a.field in (L.DEVICE_SETTINGS[a.device] || L.MIDI_FX_SETTINGS[a.device])(null), a.key);
  assert.equal(L.autoText('chorusRate', 0.8), '0.80 Hz');
  assert.equal(L.autoText('chorusMix', 0.5), '50%');
  // Every device parameter's range is the setting's own.
  for (const a of L.AUTOMATABLE.filter((x) => x.device)) {
    for (const y of [0, 0.25, 0.5, 1]) {
      const v = L.autoValue(a.key, y);
      assert.ok(v >= a.min - 1e-9 && v <= a.max + 1e-9, `${a.key} ${v}`);
      assert.ok(Math.abs(L.autoY(a.key, v) - y) < 1e-6 || (y === 0 && L.autoY(a.key, v) === 0), `${a.key} at ${y}`);
    }
  }
  L.setTrack(w, room.id, 1, { comp: { threshold: -30 } });
  L.setAutomation(w, room.id, 1, 'compThreshold', [[0, -10], [1, -99]]);
  const t = L.tracksOf(w, room.id)[1];
  assert.equal(L.staticValue(t, 'compThreshold'), -30);
  assert.deepEqual(t.automation['dev:comp:threshold'], [[0, -10], [1, -60]], 'held to the range, on the device it moves');
  assert.equal(L.resolveKey(t, 'compThreshold'), 'dev:comp:threshold');
  assert.equal(L.staticValue(t, 'dev:comp:threshold'), -30);
  assert.equal(L.autoText('eqMidFreq', 1200), '1.20 kHz');
  assert.equal(L.autoText('compRatio', 4), '4.0:1');
  // Frequencies on a log scale: 4.47 kHz sits halfway between 1 kHz and 20 kHz.
  assert.ok(Math.abs(L.autoY('eqHighFreq', Math.sqrt(1000 * 20000)) - 0.5) < 1e-9);
});

test('automation: envelopes per track, kept in bars when the tempo changes', () => {
  const { w, room } = song();
  L.setAutomation(w, room.id, 2, 'gain', [[4, 1], [0, 0], [2, 9], ['x', 1]]);
  let t = L.tracksOf(w, room.id)[2];
  assert.deepEqual(t.automation.gain, [[0, 0], [2, 4], [4, 1]], 'sorted, clamped, bad points dropped');
  assert.equal(L.valueAt(t.automation.gain, 1), 2);
  assert.equal(L.valueAt(t.automation.gain, 3), 2.5);
  assert.equal(L.valueAt(t.automation.gain, 99), 1);
  assert.equal(L.valueAt([], 1), null);
  L.setAutomation(w, room.id, 2, 'pan', [[1, -1]]);
  L.setAutomation(w, room.id, 2, 'nope', [[1, 1]]);
  assert.deepEqual(Object.keys(L.tracksOf(w, room.id)[2].automation), ['gain', 'pan']);
  // Half the tempo: twice the seconds, same bars (the song's tempo starts at 0).
  L.setTempo(w, room.id, { bpm: L.tempoOf(room).bpm / 2 });
  t = L.tracksOf(w, room.id)[2];
  assert.deepEqual(t.automation.gain.map((p) => p[0]), [0, 4, 8]);
  assert.deepEqual(t.automation.pan, [[2, -1]]);
  L.setAutomation(w, room.id, 2, 'gain', []);
  L.setAutomation(w, room.id, 2, 'pan', null);
  assert.deepEqual(L.tracksOf(w, room.id)[2].automation, {});
  assert.ok(!(room.tracks || []).some((x) => x.automation), 'nothing stored once empty');
});

test('automation lanes draw volume in dB and the rest straight', () => {
  for (const key of ['gain', 'pan', 'sendA']) {
    for (const y of [0.1, 0.5, 0.9, 1]) assert.ok(Math.abs(L.autoY(key, L.autoValue(key, y)) - y) < 1e-9, `${key} ${y}`);
  }
  assert.equal(L.autoValue('gain', 0), 0);
  assert.ok(Math.abs(L.autoY('gain', 1) - 60 / 66) < 1e-9, '0 dB');
  assert.equal(L.autoValue('pan', 0.5), 0);
  assert.equal(L.staticValue({ gain: 0.5, pan: 0, sends: [0.1, 0.2] }, 'sendB'), 0.2);
});

test('sections and lyrics on the time scale keep their bars when the tempo changes', () => {
  const { w, room } = song();
  const lyric = M.makeItem(w, room.id, { kind: 'lyric', text: 'la', anchor: { to: 'ruler', t: 10, dx: 0, dy: -90 } });
  const onTake = M.makeItem(w, room.id, { kind: 'lyric', text: 'la', anchor: { to: 'x', t: 3, dx: 0, dy: -90 } });
  const before = room.markers.map((m) => m.t);
  L.setTempo(w, room.id, { bpm: L.tempoOf(room).bpm / 2 });
  assert.deepEqual(room.markers.map((m) => m.t), before.map((t) => t * 2));
  assert.equal(M.itemOf(w, lyric.id).anchor.t, 20);
  assert.equal(M.itemOf(w, onTake.id).anchor.t, 3, 'hung on a recording: moves with it, not here');
});

test('sections: add, move past the time scale, rename, and an empty name removes', () => {
  const { w, room } = song();
  const n = L.sectionsOf(room).length;
  const s = L.addSection(w, room.id, 200, 'Bridge');
  assert.equal(s.t, 200, 'the time scale grew to reach it');
  assert.ok(room.ruler.seconds >= 200);
  L.moveSection(w, room.id, s.id, 12);
  L.renameSection(w, room.id, s.id, 'Middle 8');
  assert.deepEqual(L.sectionsOf(room).find((x) => x.id === s.id), { id: s.id, t: 12, name: 'Middle 8' });
  L.renameSection(w, room.id, s.id, '  ');
  assert.equal(L.sectionsOf(room).length, n);
});

test('the master chain: EQ, glue compressor and limiter, merged and kept in range', () => {
  const { w, room } = song();
  let m = L.masterOf(room);
  assert.equal(m.comp.ratio, 2, 'a glue compressor to start with');
  assert.deepEqual(m.limiter, { on: false, gain: 0, ceiling: -1, release: 100 });
  L.setMaster(w, room.id, { limiter: { on: true, gain: 40 } });
  L.setMaster(w, room.id, { comp: { on: true }, eq: { mid: 2 } });
  m = L.masterOf(room);
  assert.deepEqual(m.limiter, { on: true, gain: 24, ceiling: -1, release: 100 });
  assert.equal(m.comp.on, true);
  assert.equal(m.comp.threshold, -12);
  assert.equal(m.eq.mid, 2);
  L.setMaster(w, room.id, { gain: 0.5 });
  assert.equal(L.masterOf(room).limiter.on, true, 'the fader leaves the chain alone');
});

test('an export becomes the song\'s draft, which Flowstate plays and saves with the song', () => {
  const { w, room } = song();
  assert.equal(L.draftOf(room), null);
  L.setDraft(w, room.id, { media: 'm9', mime: 'audio/mpeg', seconds: 61.5, name: 'Night bus.mp3' });
  assert.deepEqual(L.draftOf(room), { media: 'm9', mime: 'audio/mpeg', seconds: 61.5, name: 'Night bus.mp3' });
  assert.ok([...M.mediaOf(w, room.id)].includes('m9'), 'its audio goes in the saved file');
});

test('a track can play the Sampler or the Drum Rack, keeping only what differs', () => {
  const { w, room } = song();
  const t0 = L.tracksOf(w, room.id)[2];
  assert.equal(t0.instrumentKind, 'synth');
  assert.equal(t0.sampler.media, null);
  assert.equal(t0.drums.pads.length, 16);
  assert.equal(t0.drums.pads[0].oneShot, true, 'pads are one-shot by default');
  L.setInstrument(w, room.id, 2, 'drums');
  L.setPad(w, room.id, 2, 3, { media: 'm9', name: 'Snare', tune: -2, choke: 1, amp: { decay: 300 } });
  let t = L.tracksOf(w, room.id)[2];
  assert.ok(t.instrument, 'an instrument track');
  assert.equal(t.instrumentKind, 'drums');
  assert.equal(t.drums.pads[3].media, 'm9');
  assert.equal(t.drums.pads[3].tune, -2);
  assert.equal(t.drums.pads[3].amp.decay, 300);
  assert.equal(t.drums.pads[3].amp.release, 60, 'the rest of its envelope kept');
  const saved = room.tracks.find((x) => x.lane === 2);
  assert.equal(saved.instrumentKind, 'drums');
  assert.equal(saved.sampler, undefined, 'an untouched sampler is not stored');
  assert.deepEqual(L.instrumentMedia(w, room.id), ['m9']);

  // The Sampler: settings merge; nonsense is brought back inside its limits.
  L.setInstrument(w, room.id, 2, 'sampler');
  L.setTrack(w, room.id, 2, { sampler: { media: 'm7', root: 48, loop: true, loopStart: 0.4, amp: { attack: 20 }, filter: 'lowpass' } });
  t = L.tracksOf(w, room.id)[2];
  assert.equal(t.instrumentKind, 'sampler');
  assert.equal(t.sampler.root, 48);
  assert.equal(t.sampler.amp.attack, 20);
  assert.equal(t.sampler.amp.release, 200);
  assert.equal(t.sampler.filter, 'lowpass');
  assert.equal(t.drums.pads[3].media, 'm9', 'the pads stay while the sampler plays');
  assert.deepEqual(L.instrumentMedia(w, room.id).sort(), ['m7', 'm9']);
  const odd = L.samplerOf({ start: 0.9, end: 0.2, root: 300, filter: 'comb', loopStart: 2 });
  assert.ok(odd.end > odd.start);
  assert.equal(odd.root, 127);
  assert.equal(odd.filter, 'off');
  assert.equal(odd.loopStart, 1);
  assert.equal(L.padOf({ choke: 40, oneShot: false }).choke, 16);
  assert.equal(L.padOf({ oneShot: false }).oneShot, false);
  assert.equal(L.setPad(w, room.id, 2, 16, {}), null);

  // An audio track again: the instrument goes, the sample settings stay for later.
  L.setInstrument(w, room.id, 2, null);
  t = L.tracksOf(w, room.id)[2];
  assert.equal(t.instrument, null);
  assert.equal(t.sampler.media, 'm7');
  assert.equal(L.noteName(36), 'C1');
  assert.equal(L.noteName(51), 'D#2');
});

// ---- Controller lanes and MIDI mapping ----

test('a MIDI clip keeps its controller lanes, valid, through copies and splits', () => {
  const { w, room } = song();
  const c = L.addMidiClip(w, room.id, { lane: 3, at: 0, len: 4, notes: [{ p: 60, t: 0, d: 1, v: 100 }] });
  L.updateMidi(w, c.id, { cc: { bend: [[2, 9000], [0, -100]], cc64: [[0, 127], [1, 127], [1, 0]], cc200: [[0, 1]], nope: [[0, 1]], cc1: [] } });
  const m = L.midiClipsOf(w, room.id)[0];
  assert.deepEqual(m.cc, { bend: [[0, -100], [2, 8191]], cc64: [[0, 127], [1, 127], [1, 0]] }, 'sorted, clamped, steps kept in order, the rest dropped');
  const copy = L.copyClip(w, c.id, { at: 8 });
  assert.deepEqual(copy.cc, m.cc, 'a copy carries them');
  const right = L.splitClip(w, c.id, 1);
  assert.deepEqual(L.midiClipsOf(w, room.id).find((x) => x.id === right.id).cc, m.cc, 'both halves keep the lanes (each plays its own part)');
  L.updateMidi(w, c.id, { cc: {} });
  assert.equal(L.midiClipsOf(w, room.id).find((x) => x.id === c.id).cc, undefined, 'no lanes, no field');
});

test('lanes are named, read between points and sent as steps', () => {
  assert.equal(L.laneInfo('bend').kind, 1);
  assert.equal(L.laneInfo('cc64').name, 'Sustain (CC 64)');
  assert.equal(L.laneInfo('cc99').name, 'CC 99');
  assert.equal(L.laneInfo('cc128'), null);
  assert.equal(L.laneInfo('x'), null);
  const p = [[1, 0], [2, 100], [3, 100], [3, 20]];
  assert.equal(L.laneValueAt(p, 0), 0);
  assert.equal(L.laneValueAt(p, 1.5), 50);
  assert.equal(L.laneValueAt(p, 3), 20, 'a step takes its later value');
  assert.equal(L.laneValueAt(p, 9), 20);
  assert.equal(L.laneValueAt([], 1), null);
  // A step lane (sustain) sends just its points, in seconds at 120 bpm.
  const steps = L.controlSteps({ cc64: [[0, 127], [1, 127], [1, 0]] }, 0, 4, 0.5);
  assert.deepEqual(steps, [[0, 0, 64, 1], [0.5, 0, 64, 1], [0.5, 0, 64, 0]]);
  // A line is sent as steps (CC 1 from 0 to 127 over a beat: one per value, at most 5 ms apart).
  const line = L.controlSteps({ cc1: [[0, 0], [1, 127]] }, 0, 4, 0.5);
  assert.ok(line.length >= 100 && line.length <= 128, `${line.length} steps`);
  assert.deepEqual(line[0], [0, 0, 1, 0]);
  assert.deepEqual(line[line.length - 1], [0.5, 0, 1, 1]);
  assert.ok(line.every((s, i) => i === 0 || s[0] >= line[i - 1][0]), 'in time order');
  // A bend is -1..1; a lane begun before the clip's offset sends its value at the start; past
  // the clip's end nothing.
  const bend = L.controlSteps({ bend: [[0, -8192], [2, -8192], [8, 8191]] }, 1, 4, 0.5);
  assert.deepEqual(bend[0], [0, 1, 0, -1]);
  assert.ok(bend.every((s) => s[0] < 2 && s[3] >= -1 && s[3] <= 1));
  // midiView hands them to the engine.
  const v = L.midiView({ id: 'x', lane: 0, at: 0, len: 2, offset: 0, name: 'M', notes: [], cc: { cc64: [[0, 127]] } }, { bpm: 120 });
  assert.deepEqual(v.controls, [[0, 0, 64, 1]]);
});

test('lanes copy with a stretch of notes and lay over others', () => {
  const cc = { cc1: [[0, 0], [4, 100]], bend: [[3, 500]] };
  const part = L.lanesIn(cc, 1, 2, 4);
  assert.deepEqual(part, { cc1: [[5, 25]] }, 'the value at its start, moved; a lane not yet begun stays out');
  const merged = L.mergeLanes({ cc1: [[0, 0], [5, 90], [6, 0]] }, { cc1: [[5, 25], [5.5, 30]] });
  assert.deepEqual(merged.cc1, [[0, 0], [5, 25], [5.5, 30], [6, 0]]);
});

test('a slot made from a clip keeps the lanes, and plays them', () => {
  const { w, room } = song();
  const c = L.addMidiClip(w, room.id, { lane: 3, at: 0, len: 2, notes: [] });
  L.updateMidi(w, c.id, { cc: { cc11: [[0, 10], [8, 90]] } });
  const x = L.slotFromClip(w, c.id);
  assert.deepEqual(x.cc.cc11[0], [0, 10]);
  const t = L.slotTiming(x, { bpm: 120 });
  assert.ok(t.controls.length > 0 && t.controls.every((s) => s[0] < t.loop));
});

test('MIDI mappings: one target per message, one controller per knob, saved valid', () => {
  const { w, room } = song();
  const add = (m) => L.addMapping(w, room.id, m);
  add({ type: 'cc', channel: 0, number: 7, target: 'track:0:gain' });
  add({ type: 'cc', channel: 0, number: 10, target: 'track:0:pan', min: 0.25, max: 0.75 });
  add({ type: 'note', channel: -1, number: 36, target: 'track:1:mute' });
  add({ type: 'note', channel: 0, number: 37, target: 'transport:play' });
  assert.equal(add({ type: 'cc', number: 1, target: 'track:0:nothing' }), null);
  assert.equal(add({ type: 'cc', number: 1, target: 'transport:fly' }), null);
  assert.equal(L.midiMapOf(w.rooms[0]).length, 4);
  // CC 7 now moves pan: its old mapping goes, and so does pan's other controller.
  add({ type: 'cc', channel: 0, number: 7, target: 'track:0:pan' });
  const list = L.midiMapOf(w.rooms[0]);
  assert.deepEqual(list.map((m) => [m.type, m.number, m.target]), [['note', 36, 'track:1:mute'], ['note', 37, 'transport:play'], ['cc', 7, 'track:0:pan']]);
  // A button can have several keys.
  add({ type: 'note', channel: 0, number: 38, target: 'track:1:mute' });
  assert.equal(L.midiMapOf(w.rooms[0]).filter((m) => m.target === 'track:1:mute').length, 2);
  L.updateMapping(w, room.id, 2, { min: 0.1, max: 2 });
  assert.deepEqual([L.midiMapOf(w.rooms[0])[2].min, L.midiMapOf(w.rooms[0])[2].max], [0.1, 1]);
  L.updateMapping(w, room.id, 0, null);
  assert.equal(L.midiMapOf(w.rooms[0]).length, 3);
  assert.ok(L.unmapTarget(w, room.id, 'track:1:mute'));
  assert.deepEqual(L.midiMapOf(w.rooms[0]).map((m) => m.target), ['transport:play', 'track:0:pan']);
  assert.equal(L.midiMapOf({ midiMap: [{ type: 'cc', number: 300, channel: 99, target: 'master:gain', min: -1 }, null, { type: 'pc' }] })[0].number, 127);
});

test('mapping targets are named, read and set', () => {
  const { w, room } = song();
  L.setTrack(w, room.id, 1, { name: 'Bass' });
  const r = w.rooms[0];
  assert.equal(L.targetName('track:1:gain', r), '2 Bass: Volume');
  assert.equal(L.targetName('track:1:eqLow', r), '2 Bass: EQ low');
  assert.equal(L.targetName('track:1:solo', r), '2 Bass: Solo');
  assert.equal(L.targetName('master:gain', r), 'Master: Volume');
  assert.equal(L.targetName('transport:record', r), 'Transport: Record');
  const scene = L.sessionOf(r).scenes[1].id;
  assert.equal(L.targetName(`scene:${scene}`, r), 'Launch Scene 2');
  assert.equal(L.targetName(`slot:1:${scene}`, r), '2 Bass: Scene 2 slot');
  assert.equal(L.targetName(`track:${L.RETURN_LANE + 1}:gain`, r), 'Return B: Volume');
  assert.equal(L.targetKind('track:1:mute'), 'button');
  assert.equal(L.targetKind('track:1:plug:0:12'), 'continuous');
  assert.equal(L.targetKind(`track:${L.MAX_TRACKS}:gain`), null);
  assert.equal(L.messageName({ type: 'cc', number: 7, channel: 0 }), 'CC 7 · Ch 1');
  assert.equal(L.messageName({ type: 'note', number: 60, channel: -1 }), 'Note C3');
  assert.ok(L.mapHears({ type: 'cc', number: 7, channel: -1 }, 'cc', 5, 7));
  assert.ok(!L.mapHears({ type: 'cc', number: 7, channel: 1 }, 'cc', 5, 7));
  assert.equal(L.mapPosition({ min: 0.2, max: 0.6 }, 0.5), 0.4);
  assert.equal(L.mapPosition({ min: 1, max: 0 }, 0.25), 0.75, 'upside down');
  // Values through the knob's own setting.
  L.setStaticValue(w, room.id, 1, 'pan', -0.5);
  L.setStaticValue(w, room.id, 1, 'sendB', 0.3);
  L.setStaticValue(w, room.id, 1, 'eqLow', 50);
  const t = L.tracksOf(w, room.id)[1];
  assert.deepEqual([t.pan, t.sends[1], t.eq.low], [-0.5, 0.3, 24]);
  assert.equal(L.setStaticValue(w, room.id, 1, 'plug:0:3', 0.5), null, 'plug-ins keep their own values');
  assert.equal(L.targetValue('pan', L.targetY('pan', 0.5)), 0.5);
});

test('mappings follow their tracks when lanes shift, and go with a removed track', () => {
  const { w, room } = song();
  L.addMapping(w, room.id, { type: 'cc', channel: 0, number: 1, target: 'track:3:gain' });
  L.addMapping(w, room.id, { type: 'cc', channel: 0, number: 2, target: 'track:1:pan' });
  L.addMapping(w, room.id, { type: 'note', channel: 0, number: 3, target: 'master:gain' });
  const g = L.groupTracks(w, room.id, [3]);
  assert.equal(g, 3);
  assert.deepEqual(L.midiMapOf(w.rooms[0]).map((m) => m.target), ['track:4:gain', 'track:1:pan', 'master:gain']);
  L.ungroup(w, room.id, g);
  assert.deepEqual(L.midiMapOf(w.rooms[0]).map((m) => m.target), ['track:3:gain', 'track:1:pan', 'master:gain']);
});

// ---- The Wavetable synth, Sampler zones and slicing ----

test('a Wavetable synth keeps its settings valid and its user tables in the song', () => {
  const { w, room } = song();
  const x = L.wavetableOf(null);
  assert.equal(x.osc.length, 2);
  assert.equal(x.osc[0].on, true);
  assert.equal(x.osc[1].on, false);
  assert.equal(x.mods.length, L.MOD_SLOTS);
  assert.equal(x.filter[0].type, 'lowpass');
  const odd = L.wavetableOf({
    osc: [{ table: 'nope', unison: 40, position: 3 }, { table: 'user', media: null }],
    filter: [{ type: 'comb', cutoff: 1e9 }],
    mods: [{ source: 'lfo1', dest: 'posA', amount: 7 }, { source: 'moon', dest: 'pan' }],
    lfo: [{ shape: 'zigzag', rate: -1 }],
  });
  assert.equal(odd.osc[0].table, 'basic');
  assert.equal(odd.osc[0].unison, L.UNISON);
  assert.equal(odd.osc[0].position, 1);
  assert.equal(odd.osc[1].table, 'basic', 'a user table needs its file');
  assert.equal(odd.filter[0].type, 'lowpass');
  assert.equal(odd.filter[0].cutoff, 20000);
  assert.deepEqual(odd.mods[0], { source: 'lfo1', dest: 'posA', amount: 1 });
  assert.equal(odd.mods[1].source, 'none');
  assert.equal(odd.lfo[0].shape, 'sine');
  assert.equal(odd.lfo[0].rate, 0.01);

  L.setInstrument(w, room.id, 4, 'wavetable');
  L.setTrack(w, room.id, 4, { wavetable: { osc: [{ table: 'user', media: 'mw', name: 'Vowels', position: 0.4 }, { on: true, table: 'fold' }] } });
  const t = L.tracksOf(w, room.id)[4];
  assert.equal(t.instrumentKind, 'wavetable');
  assert.equal(t.wavetable.osc[0].table, 'user');
  assert.equal(t.wavetable.osc[1].table, 'fold');
  assert.equal(t.wavetable.gain, -12, 'what was left out keeps its default');
  assert.ok(L.instrumentMedia(w, room.id).includes('mw'));
  const saved = room.tracks?.find((s) => s.lane === 4) ?? M.roomOf?.(w, room.id)?.tracks?.find((s) => s.lane === 4);
  if (saved) assert.equal(saved.wavetable.osc[0].media, 'mw');
});

test('Sampler zones: chromatic drops, transient and beat slices, and Slice to Drum Rack', () => {
  const { w, room } = song();
  const zones = L.chromaticZones([{ media: 'a', name: 'A' }, { media: 'b', name: 'B' }, { media: 'c', name: 'C' }], 60);
  assert.deepEqual(zones.map((z) => [z.lo, z.hi, z.root]), [[60, 60, 60], [61, 61, 61], [62, 62, 62]]);
  assert.equal(L.zoneOf({ lo: 10 }), null, 'a zone needs its sample');
  const z = L.zoneOf({ media: 'x', lo: 70, hi: 60, vlo: 0, vhi: 500, start: 0.8, end: 0.1 });
  assert.deepEqual([z.lo, z.hi, z.vlo, z.vhi], [70, 70, 1, 127]);
  assert.ok(z.end > z.start);
  // Transients 0.5 s and 1 s into a 2 s loop (and one too close to keep).
  assert.deepEqual(L.transientSlices([1.0, 0.5, 0.52], 2), [[0, 0.25], [0.25, 0.5], [0.5, 1]]);
  assert.deepEqual(L.transientSlices([0.1], 2, 0.25, 0.75), [[0.25, 0.75]], 'only within the played part');
  // Quarter notes at 120 bpm in a 2 s loop: four slices.
  assert.deepEqual(L.beatSlices(2, 120, 1), [[0, 0.25], [0.25, 0.5], [0.5, 0.75], [0.75, 1]]);
  assert.equal(L.beatSlices(100, 120, 0.25).length, L.ZONES);
  const slices = L.sliceZones('loop', 'Beat', L.beatSlices(2, 120, 1));
  assert.deepEqual(slices.map((s) => [s.lo, s.root, s.name]), [[36, 36, 'Beat 1'], [37, 37, 'Beat 2'], [38, 38, 'Beat 3'], [39, 39, 'Beat 4']]);

  L.setInstrument(w, room.id, 3, 'sampler');
  L.setTrack(w, room.id, 3, { sampler: { media: 'loop', zones: slices, loopXfade: 0.3 } });
  let t = L.tracksOf(w, room.id)[3];
  assert.equal(t.sampler.zones.length, 4);
  assert.equal(t.sampler.loopXfade, 0.3);
  assert.ok(L.instrumentMedia(w, room.id).includes('loop'));
  assert.equal(L.slicesToDrumRack(w, room.id, 5), null, 'no zones there');
  L.slicesToDrumRack(w, room.id, 3);
  t = L.tracksOf(w, room.id)[3];
  assert.equal(t.instrumentKind, 'drums');
  assert.deepEqual(t.drums.pads.slice(0, 4).map((p) => [p.media, p.start, p.end, p.oneShot]), [['loop', 0, 0.25, true], ['loop', 0.25, 0.5, true], ['loop', 0.5, 0.75, true], ['loop', 0.75, 1, true]]);
  assert.equal(t.drums.pads[4].media, null);
  assert.equal(t.sampler.zones.length, 4, 'the Sampler keeps its slices');
});

test('the new inserts: Glue, Limiter, EQ Eight and Redux held to range; Saturator quality and curves; Utility DC', () => {
  const g = L.glueOf({ ratio: 3, threshold: -90, release: -5, clip: 1 });
  assert.deepEqual([g.ratio, g.threshold, g.release, g.clip, g.mix], [4, -40, 0, true, 1]);
  assert.deepEqual(L.trackLimiterOf({ ceiling: 3, gain: 50 }), { on: false, gain: 24, ceiling: 0, release: 100 });
  const r = L.reduxOf({ bits: 40, rate: 5 });
  assert.deepEqual([r.bits, r.rate], [16, 100]);
  assert.equal(L.saturatorOf({ oversample: 3 }).oversample, 1);
  assert.equal(L.saturatorOf({ oversample: 4, curve: 'fold' }).oversample, 4);
  assert.equal(L.saturatorOf({ curve: 'tape' }).curve, 'tape');
  assert.equal(L.saturatorOf(null).oversample, 1, 'older songs: as they were');
  assert.equal(L.utilityOf({ dc: 1 }).dc, true);
  assert.equal(L.utilityOf(null).dc, false);

  const e = L.eq8Of({ bands: [{ type: 'lowCut48', freq: 100, on: true }, { type: 'zigzag', gain: 40 }] });
  assert.equal(e.bands.length, L.EQ8_BANDS);
  assert.equal(e.bands[1].type, 'lowShelf', 'an unknown type keeps the band’s own');
  assert.equal(e.bands[1].gain, 15);
  // Flat at its defaults (bells and shelves at 0 dB; the cuts off).
  for (const f of [20, 100, 1000, 10000, 20000]) assert.ok(Math.abs(L.eq8Db(L.eq8Of(null), f)) < 1e-9);
  // 48 dB an octave, as the engine (inserts.rs eq_eight_bands_shape_as_drawn).
  const cut = L.eq8Of({ bands: [{ type: 'lowCut48', freq: 100, on: true }] });
  assert.ok(Math.abs(L.eq8Db(cut, 100) + 3) < 0.3, `${L.eq8Db(cut, 100)}`);
  assert.ok(Math.abs(L.eq8Db(cut, 50) - L.eq8Db(cut, 100) + 48) < 3);
  const bell = L.eq8Of({ output: -2, bands: [{ on: false }, { on: false }, { type: 'bell', freq: 1000, gain: 6, q: 1, on: true }] });
  assert.ok(Math.abs(L.eq8Db(bell, 1000) - 4) < 0.05);
  const res = { on: true, type: 'highCut12', freq: 2000, gain: 0, q: 4 };
  assert.ok(Math.abs(L.eq8BandDb(res, 2000) - 12.04) < 0.2);

  // Added to a track, on, and kept in the song; a return keeps them only once changed.
  const { w, room } = song();
  L.addDevice(w, room.id, 2, 'eq8');
  L.setTrack(w, room.id, 2, { eq8: { bands: e.bands }, saturator: { oversample: 2 } });
  const t = L.tracksOf(w, room.id)[2];
  assert.equal(t.eq8.on, true);
  assert.equal(t.eq8.bands[0].type, 'lowCut48');
  assert.equal(t.saturator.oversample, 2);
  assert.deepEqual(t.chain.slice(-1), ['eq8']);
  const r0 = L.returnsOf(M.roomOf(w, room.id))[0];
  assert.equal(r0.glue.on, false);
});

const SOUND2 = ['echo', 'drumBuss', 'roar', 'shifter', 'vocoder', 'hybrid'];

test('round two devices: Echo, Drum Buss, Roar, Shifter, Vocoder, Hybrid Reverb are chain kinds, held to range and kept', () => {
  const { w, room } = song();
  for (const k of SOUND2) assert.ok(L.insertDevice(w, room.id, 2, k), k);
  let t = L.tracksOf(w, room.id)[2];
  for (const k of SOUND2) assert.equal(L.findDevice(t.devices, k).on, true, k);
  assert.deepEqual(SOUND2.map((k) => L.DEVICE_KINDS[k].code), [16, 17, 18, 19, 20, 21]);
  // Any number of times: a second Echo gets an id of its own.
  const second = L.insertDevice(w, room.id, 2, 'echo');
  assert.equal(second.id, 'echo-2');
  const set = { echo: { feedback: 3, mode: 'bogus', beatsL: 0 }, drumBuss: { boomFreq: 10, driveType: 'hard' },
    roar: { drive2: 99, shape3: 'crush', oversample: 3, routing: 'multiband' }, shifter: { pitch: -40, mode: 'ring' },
    vocoder: { bands: 99.4, carrier: 'external', sidechain: { from: [4000, 2] } }, hybrid: { decay: 60, space: 'plate' } };
  for (const k of SOUND2) L.setDevice(w, room.id, 2, k, set[k]);
  t = L.tracksOf(w, room.id)[2];
  const d = (id) => L.findDevice(t.devices, id);
  assert.equal(d('echo').feedback, 1.1);
  assert.equal(d('echo').mode, 'stereo');
  assert.equal(d('echo').beatsL, 1 / 64);
  assert.equal(d('echo').on, true, 'settings merge');
  assert.equal(d('echo-2').feedback, 0.45, 'the second keeps its own');
  assert.equal(d('drumBuss').boomFreq, 30);
  assert.equal(d('drumBuss').driveType, 'hard');
  assert.equal(d('roar').drive2, 48);
  assert.equal(d('roar').shape3, 'crush');
  assert.equal(d('roar').oversample, 2, 'only 1, 2 or 4');
  assert.equal(d('roar').routing, 'multiband');
  assert.equal(d('shifter').pitch, -24);
  assert.equal(d('vocoder').bands, 40);
  assert.deepEqual(d('vocoder').sidechain.from, [], 'no such track, and not itself');
  assert.equal(d('hybrid').decay, 6);
  assert.equal(d('hybrid').space, 'plate');
  assert.equal('echo' in t, false, 'no per-kind field: they live in devices[]');
  // The engine's numbers follow each kind's layout (ripple_engine::fx2's from_floats).
  const v = L.deviceFloats(d('roar'));
  assert.equal(v.length, 38);
  assert.equal(v[1], L.ROAR_ROUTINGS.indexOf('multiband'));
  assert.equal(v[4 + 8 * 2 + 1], L.ROAR_SHAPES.indexOf('crush'));
  assert.equal(L.deviceFloats(d('echo')).length, 25);
  assert.equal(L.deviceFloats(d('hybrid'))[1], L.HYBRID_KINDS.indexOf('plate'));
  assert.equal(L.deviceFloats(d('vocoder')).length, 19, 'settings, then the sidechain it hears as its carrier');
  // Automation by instance: dev:<id>:<field>, in the kind's float layout.
  assert.deepEqual(L.kindParams('hybrid').map((p) => p.field), ['predelay', 'blend', 'mix']);
  assert.equal(L.layoutIndex('echo', 'mix'), 23);
  assert.equal(L.autoName(t, L.devKey('echo-2', 'feedback')), 'Echo feedback 2');
  assert.ok(L.setAutomation(w, room.id, 2, L.devKey('echo-2', 'feedback'), [[0, 0.2], [4, 0.9]]));
  assert.equal(L.tracksOf(w, room.id)[2].automation['dev:echo-2:feedback'].length, 2);
  // On a return too.
  assert.ok(L.insertDevice(w, room.id, L.RETURN_LANE, 'hybrid'));
  assert.equal(L.findDevice(L.ownerOf(w, room.id, L.RETURN_LANE).devices, 'hybrid').on, true);
});

test('each Vocoder hears a sidechain of its own as its carrier; a loop lets it go', () => {
  const { w, room } = song();
  // A compressor keyed by track 0, then four Vocoders: they share the track's SIDECHAINS in
  // chain order, and the one past them hears none (its noise).
  L.insertDevice(w, room.id, 3, 'comp', { settings: { sidechain: { from: [0] } } });
  L.insertDevice(w, room.id, 3, 'vocoder', { settings: { carrier: 'external', sidechain: { from: [1], pre: true } } });
  L.insertDevice(w, room.id, 3, 'vocoder', { settings: { carrier: 'external', sidechain: { from: [2, 4] } } });
  L.insertDevice(w, room.id, 3, 'vocoder', { settings: { carrier: 'external', sidechain: { from: [1], pre: true } } });
  L.insertDevice(w, room.id, 3, 'vocoder', { settings: { carrier: 'external', sidechain: { from: [4] } } });
  let t = L.tracksOf(w, room.id);
  assert.deepEqual(L.sidechainsOf(t[3].devices).map((d) => d.id), ['comp-2', 'vocoder', 'vocoder-2', 'vocoder-3']);
  const r = L.routeOf(t[3]);
  assert.deepEqual(r.keys, [[0, -1, -1], [1, -1, -1], [2, 4, -1], [1, -1, -1]], 'each its own, sources summed');
  assert.deepEqual(r.keyTaps, [2, 1, 2, 1], 'pre listens before the faders');
  const m = L.devicesMessage(t[3].devices, new L.DeviceSlots());
  assert.equal('carriers' in m, false, 'no carriers of their own: the routes carry them');
  assert.deepEqual(m.units.filter((u) => u.code === 20).map((u) => u.floats[18]), [2, 3, 4, 0]);
  const slots = new L.DeviceSlots();
  const m2 = L.devicesMessage(t[3].devices, slots);
  assert.equal(m2.units.find((u) => u.slot === slots.slot('comp-2')).floats[7], 1, 'the keyed compressor hears sidechain 0');
  // A Vocoder that plays noise takes no sidechain: the last one gets it.
  L.setDevice(w, room.id, 3, 'vocoder', { carrier: 'noise' });
  t = L.tracksOf(w, room.id);
  assert.deepEqual(L.sidechainsOf(t[3].devices).map((d) => d.id), ['comp-2', 'vocoder-2', 'vocoder-3', 'vocoder-4']);
  assert.deepEqual(L.findDevice(t[3].devices, 'vocoder').sidechain.from, [1], 'it keeps what it named');
  // Loops: track 1 listening to 3 while 3 hears 1.
  assert.equal(L.canRoute(t, 1, { sidechain: { comp: 3 } }), false, 'listening both ways would loop');
  L.insertDevice(w, room.id, 1, 'vocoder', { settings: { carrier: 'external', sidechain: { from: [3] } } });
  t = L.tracksOf(w, room.id);
  const heard = [L.findDevice(t[1].devices, 'vocoder').sidechain.from, L.findDevice(t[3].devices, 'vocoder-3').sidechain.from];
  assert.equal(heard.filter((x) => x.length).length, 1, 'one of them is let go');
  // Tracks inserted above move it along.
  L.groupTracks(w, room.id, [0]);
  t = L.tracksOf(w, room.id);
  const v2 = t.flatMap((x) => L.sidechainsOf(x.devices).filter((d) => d.kind === 'vocoder').flatMap((d) => d.sidechain.from.map((s) => [x.lane, s])));
  assert.ok(v2.length >= 2 && v2.every(([lane, s]) => s !== lane && t[s]), 'they still name tracks');
  assert.ok(v2.some(([lane, s]) => s === 3 && lane === 4), 'track 2 is now 3');
  // A Vocoder saved with a carrier track of its own (before sidechains) hears it as one.
  const old = L.deviceOf({ id: 'v', kind: 'vocoder', carrier: 'external', source: 2, sourcePre: true });
  assert.deepEqual(old.sidechain, { from: [2], pre: true });
  assert.equal('source' in old, false);
});

test('Drift and FM: instrument kinds with their own settings, held to range', () => {
  const { w, room } = song();
  L.setInstrument(w, room.id, 4, 'drift');
  let t = L.tracksOf(w, room.id)[4];
  assert.equal(t.instrumentKind, 'drift');
  assert.deepEqual(t.drift, L.driftOf(null));
  L.setTrack(w, room.id, 4, { drift: { osc1: 'shark', oct1: 9, cutoff: 1, mode: 'mono', amp: { attack: 50, decay: 10, sustain: 2, release: 10 } } });
  t = L.tracksOf(w, room.id)[4];
  assert.equal(t.drift.osc1, 'shark');
  assert.equal(t.drift.oct1, 3);
  assert.equal(t.drift.cutoff, 20);
  assert.equal(t.drift.amp.sustain, 1);
  assert.equal(t.drift.level1, 0.8, 'the rest stays');
  L.setInstrument(w, room.id, 4, 'fm');
  L.setTrack(w, room.id, 4, { fm: { algorithm: 40, ops: [{ ratio: 100, level: 0.5 }] } });
  t = L.tracksOf(w, room.id)[4];
  assert.equal(t.instrumentKind, 'fm');
  assert.equal(t.fm.algorithm, L.FM_ALGORITHMS - 1);
  assert.equal(t.fm.ops[0].ratio, 48);
  assert.equal(t.fm.ops[1].level, 0.35, 'operators not given keep their defaults');
  assert.equal(t.drift.osc1, 'shark', 'Drift kept while FM plays');
});

const SOUND3 = ['autoPan', 'beatRepeat', 'grainDelay', 'amp', 'cabinet', 'corpus', 'spectralResonator', 'spectralTime'];

test('round three devices are chain kinds with engine codes 22..29, held to range and kept', () => {
  const { w, room } = song();
  for (const k of SOUND3) assert.ok(L.insertDevice(w, room.id, 2, k), k);
  let t = L.tracksOf(w, room.id)[2];
  for (const k of SOUND3) assert.equal(L.findDevice(t.devices, k).on, true, k);
  assert.deepEqual(SOUND3.map((k) => L.DEVICE_KINDS[k].code), [22, 23, 24, 25, 26, 27, 28, 29]);
  assert.ok(SOUND3.every((k) => L.AUDIO_KINDS.includes(k)));
  const set = {
    autoPan: { amount: 3, shape: 'square', beats: 0 }, beatRepeat: { offset: 7.6, gate: 200, pitch: 5, mixMode: 'gate' },
    grainDelay: { freq: 0, pitch: 40 }, amp: { model: 'heavy', gain: 2 }, cabinet: { speaker: '4x12', position: 'bogus' },
    corpus: { body: 'plate', freq: 1e6 }, spectralResonator: { harmonics: 99.6, unison: 2.4 }, spectralTime: { freeze: true, time: 1 },
  };
  for (const k of SOUND3) L.setDevice(w, room.id, 2, k, set[k]);
  t = L.tracksOf(w, room.id)[2];
  const d = (id) => L.findDevice(t.devices, id);
  assert.equal(d('autoPan').amount, 1);
  assert.equal(d('autoPan').shape, 'square');
  assert.equal(d('autoPan').beats, 1 / 32);
  assert.equal(d('beatRepeat').offset, 8);
  assert.equal(d('beatRepeat').gate, 64);
  assert.equal(d('beatRepeat').pitch, 0);
  assert.equal(d('beatRepeat').mixMode, 'gate');
  assert.equal(d('grainDelay').freq, 1);
  assert.equal(d('grainDelay').pitch, 12);
  assert.equal(d('amp').model, 'heavy');
  assert.equal(d('amp').gain, 1);
  assert.equal(d('cabinet').speaker, '4x12');
  assert.equal(d('cabinet').position, 'near');
  assert.equal(d('corpus').body, 'plate');
  assert.equal(d('corpus').freq, 4000);
  assert.equal(d('spectralResonator').harmonics, 64);
  assert.equal(d('spectralResonator').unison, 2);
  assert.equal(d('spectralTime').freeze, true);
  assert.equal(d('spectralTime').time, 20);
  // The engine's numbers follow each kind's layout (ripple_engine::fx3's from_floats).
  const lens = { autoPan: 10, beatRepeat: 17, grainDelay: 10, amp: 10, cabinet: 6, corpus: 17, spectralResonator: 11, spectralTime: 17 };
  for (const k of SOUND3) assert.equal(L.deviceFloats(d(k)).length, lens[k], k);
  assert.equal(L.deviceFloats(d('beatRepeat'))[15], L.REPEAT_MIXES.indexOf('gate'));
  assert.equal(L.deviceFloats(d('amp'))[1], L.AMP_MODELS.indexOf('heavy'));
  assert.equal(L.deviceFloats(d('cabinet'))[1], L.CABINET_SPEAKERS.indexOf('4x12'));
  assert.equal(L.deviceFloats(d('corpus'))[1], L.CORPUS_BODIES.indexOf('plate'));
  assert.equal(L.deviceFloats(d('spectralTime'))[1], 1);
  // Every automatable parameter sits in its kind's layout.
  for (const k of SOUND3) for (const p of L.kindParams(k)) assert.ok(L.layoutIndex(k, p.field) >= 0, `${k}.${p.field}`);
  assert.ok(L.setAutomation(w, room.id, 2, L.devKey('corpus', 'freq'), [[0, 100], [4, 800]]));
  assert.equal(L.autoName(t, L.devKey('spectralResonator', 'pitch')), 'Spectral Resonator pitch');
});

test('the frozen lanes read from the saved tracks are those the normalised tracks have', () => {
  const { w, room } = song();
  const want = () => new Map(L.tracksOf(w, room.id).filter((t) => t.frozen).map((t) => [t.lane, t.frozen]));
  assert.deepEqual([...L.frozenLanesOf(w, room.id)], []);
  L.setFrozen(w, room.id, 3, { media: 'f3', at: 0, len: 12.5 });
  L.setFrozen(w, room.id, 1, { media: 'f1', at: -2, len: 4 });
  // Saved by hand: a lane out of range, a bad recording, a duplicate lane (the last wins).
  room.tracks.push({ lane: L.MAX_TRACKS, frozen: { media: 'x', len: 1 } }, { lane: 5, frozen: { media: 7 } }, { lane: 3, frozen: { media: 'f3b', at: 1, len: 2 } });
  assert.deepEqual([...L.frozenLanesOf(w, room.id)], [...want()]);
  assert.deepEqual([...L.frozenLanesOf(w, room.id).keys()], [1, 3]);
  assert.equal(L.frozenLanesOf(w, 'elsewhere').size, 0);
});
