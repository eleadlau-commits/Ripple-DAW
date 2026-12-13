// A simulated Push 2 (User port) and Launchpad Pro MK3 against the controller surface, end to end
// through the hub the app uses (surfaces/index.js → surface.js, with the app's host,
// surface-app.js, on a real song): it plays a scale, steps a pattern into a clip, moves a
// parameter and a track's volume by encoder deltas, plays a Custom Layout, and its LED messages
// are checked byte for byte. The desktop app's own pad path is ripple-native's sim_surface.rs.
// node --test app/web/lite/surface-sim.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { createSurfaces, surfaceFor } from './surfaces/index.js';
import { createSurfaceHost } from './surface-app.js';
import { createSurface, encoderDelta } from './surface.js';
import { pressOf, LAYOUTS, lpIndex, createDriver, dimmed } from './surface-hw.js';
import { pushMode, pushPaletteEntry, PUSH_REAPPLY } from './surface-push.js';
import { stepPad, pressStep, laneView, velocityLevel, stepNow } from './surface-steps.js';

const OUT = 'MIDIOUT2 (Ableton Push 2)';
const IN = 'MIDIIN2 (Ableton Push 2)';

// A song with an instrument on track 0 (armed) and a Drum Rack-ish track 1, as the app has it.
function app() {
  const world = M.emptyWorld();
  const room = M.makeRoom(world, { title: 'Surface' }, 1000);
  L.setTrack(world, room.id, 0, { instrument: L.synthOf(null) });
  L.setTrack(world, room.id, 1, { instrument: L.synthOf(null) });
  const song = {
    world, roomId: room.id,
    get room() { return M.roomOf(world, room.id); },
    tempo: () => L.tempoOf(M.roomOf(world, room.id)),
    labels: [],
    change: async (label, fn) => { song.labels.push(label); return fn(world, room.id); },
    tracks: () => L.tracksOf(world, room.id),
    // (song.js runs Rust's setTrack; the same edit in JS stands in for it here.)
    setTrack: (label, lane, c) => song.change(label, (w, r) => L.setTrack(w, r, lane, c)),
  };
  const ui = { tracks: L.tracksOf(world, room.id), armed: new Set([0]), lane: 0, playing: false, recording: null, metronome: false };
  let pos = 0;
  const engine = { position: () => pos };
  const ran = [];
  const host = createSurfaceHost({ song, ui, change: song.change, engine, commands: { run: (id) => ran.push(id) }, selectLane: (l) => { ui.lane = l; } });
  const played = [], sent = [], toasts = [], log = [];
  const values = new Map();
  const control = { get: (t) => values.get(t) ?? 0.5, set: (t, v) => values.set(t, v), settle() {} };
  const device = () => ({ id: '0:eq', name: 'EQ Eight', params: Array.from({ length: 10 }, (_, i) => ({ name: `P${i + 1}`, target: `track:0:dev:eq:p${i}` })) });
  let outs = [OUT, 'Ableton Push 2'];
  const hub = createSurfaces({
    session: { gridCells: () => ({ cols: [0, 1, 2], scenes: ['s1', 's2'], cell: (lane) => ({ state: lane === 0 ? 'playing' : 'full', color: '#ff7ac6' }), scene: () => 'scene' }), setBox() {}, launchSlotOf: (l, id) => played.push(['slot', l, id]), launchSceneOf: (id) => played.push(['scene', id]),
      stopTrackOf: (l) => played.push(['stop', l]), stopAllClips: () => played.push(['stopAll']), clearSlotOf: (l, id) => played.push(['clear', l, id]), selectSlotOf: (l, id) => played.push(['selectSlot', l, id]) },
    send: (d, m) => { sent.push([d, m]); log.push([d, m]); },
    toast: (t) => toasts.push(t),
    notes: { on: (p, v) => played.push(['on', p, v]), off: (p) => played.push(['off', p]), pressure: (p, v) => played.push(['pressure', p, v]), scale: () => ({ root: 0, steps: L.SCALES.major.steps }), color: () => '#46d1e0' },
    device, control,
    outputs: () => outs,
    steps: host.steps, layouts: host.layouts, mixer: host.mixer, transport: host.transport, fast: host.fast,
  });
  const press = (type, number, value = 1) => hub.handle({ type, number, value, device: IN });
  const cc = (n) => { press('cc', n, 1); press('cc', n, 0); };
  return { world, room, song, ui, hub, host, press, cc, played, sent, log, toasts, values, ran, setPos: (p) => { pos = p; }, setOuts: (o) => { outs = o; } };
}

test('Push 2 goes into User mode on its User port, and plays a C major scale on its bottom row', () => {
  const a = app();
  a.hub.refresh();
  assert.deepEqual(a.sent[0], [OUT, pushMode(1)], 'User mode: F0 00 21 1D 01 01 0A 01 F7');
  assert.deepEqual(a.sent[0][1], [0xf0, 0x00, 0x21, 0x1d, 0x01, 0x01, 0x0a, 0x01, 0xf7]);
  assert.deepEqual(a.sent[1], [OUT, [0xfa]], 'a Start, so its LED animations run');
  assert.ok(!a.sent.some((m) => m[0] === 'Ableton Push 2'), 'nothing to the Live port');
  assert.equal(a.hub.state.device, OUT);
  assert.equal(a.hub.state.surface.id, 'push-2');
  // The input's own name is what the desktop app mustn't play.
  assert.ok(a.hub.taken().some((m) => m.device === IN && m.type === 'note' && m.number === 36));
  assert.ok(a.hub.taken().some((m) => m.device === IN && m.type === 'cc' && m.number === 71));

  a.cc(50); // Note
  assert.equal(a.hub.state.mode, 'note');
  a.sent.length = 0;
  for (let n = 36; n <= 43; n++) { a.press('note', n, 100 / 127); a.press('note', n, 0); }
  assert.deepEqual(a.played.filter((p) => p[0] === 'on').map((p) => p[1]), [48, 50, 52, 53, 55, 57, 59, 60]);
  assert.ok(a.played.filter((p) => p[0] === 'on').every((p) => p[2] === 100));
  // The second row is a fourth up (three steps), the scale going on; chromatic is a semitone
  // a column.
  a.press('note', 44, 1); a.press('note', 44, 0);
  assert.deepEqual(a.played.at(-2), ['on', 53, 127]);
  a.cc(58); // Scale: chromatic
  a.press('note', 37, 1); a.press('note', 37, 0);
  assert.deepEqual(a.played.at(-2), ['on', 49, 127]);
  a.cc(58);
  // Octave up.
  a.cc(55);
  a.press('note', 36, 1);
  assert.deepEqual(a.played.at(-1), ['on', 60, 127]);

  // The LEDs: a pressed pad green, through a palette entry Ripple wrote (SysEx 03h, then 05h),
  // then a note-on with that entry's index on channel 0.
  a.hub.refresh();
  const green = a.log.find((m) => m[1][6] === 0x03 && m[1][8] === 0 && m[1][10] === 127 && m[1][12] === 0);
  assert.ok(green, 'a palette entry for green');
  const idx = green[1][7];
  assert.deepEqual(green[1], pushPaletteEntry(idx, [0, 255, 0]));
  assert.deepEqual(green[1].slice(8, 16), [0, 0, 127, 1, 0, 0, 127, 1], '255 as 7 low bits and a high bit');
  assert.ok(a.log.some((m) => m[1].join() === PUSH_REAPPLY.join()), 'the palette reapplied');
  assert.ok(a.sent.some((m) => m[1][0] === 0x90 && m[1][1] === 36 && m[1][2] === idx), 'pad 36 lit green');
  // The root (C) pads in the track's colour, others of the scale grey.
  const blue = a.log.find((m) => m[1][6] === 0x03 && m[1].slice(8, 14).join() === [0x46, 0, 0x51, 1, 0x60, 1].join());
  assert.ok(blue, 'the track colour #46d1e0 written to the palette');
  assert.ok(a.log.some((m) => m[1][0] === 0x90 && m[1][1] === 43 && m[1][2] === blue[1][7]), 'pad 43 (C) the root colour');
  // Only changes are sent.
  a.sent.length = 0;
  a.hub.refresh();
  assert.deepEqual(a.sent, []);
  a.press('note', 36, 0);
  assert.deepEqual(a.played.at(-1), ['off', 60]);
  assert.ok(a.sent.some((m) => m[1][0] === 0x90 && m[1][1] === 36 && m[1][2] !== idx), 'released: back to its own colour');
});

test('Push 2 steps a 16-step drum pattern into the armed track\'s clip, one undo step a press', async () => {
  const a = app();
  a.hub.refresh();
  a.cc(50); // Note
  a.cc(31); // Layout: drum
  a.cc(31); // Layout: steps
  assert.equal(a.hub.state.mode, 'steps');
  // The kick (the lower left drum pad, note 36) is the drum; steps 1, 5, 9 and 13: the top row's
  // pads 92 and 96 (steps 0 and 4), the second row's 84 and 88 (steps 8 and 12).
  a.press('note', 36, 1); a.press('note', 36, 0);
  assert.deepEqual(a.played.slice(-2), [['on', 36, 127], ['off', 36]], 'the drum pad plays its drum');
  for (const n of [92, 96, 84, 88]) { a.press('note', n, 1); a.press('note', n, 0); }
  await new Promise((r) => setTimeout(r, 0));
  let clips = L.midiClipsOf(a.world, a.room.id);
  assert.equal(clips.length, 1, 'a clip made at the playhead');
  assert.equal(clips[0].lane, 0);
  assert.deepEqual(clips[0].seq.lanes.find((l) => l.p === 36).hits.map((h) => h.s), [0, 4, 8, 12]);
  assert.deepEqual(clips[0].notes.map((n) => [n.p, n.t]), [[36, 0], [36, 1], [36, 2], [36, 3]], 'four on the floor');
  assert.equal(a.song.labels.filter((l) => l === 'Step (controller)').length, 4, 'one undo step a press');
  // The snare (second drum pad: 37 → pitch 37) at a lower velocity (the lower right pads).
  a.press('note', 41, 1); a.press('note', 41, 0); // velocity level 1 (bottom row, 2nd of the right block)
  a.press('note', 37, 1); a.press('note', 37, 0);
  a.press('note', 93, 1);
  await new Promise((r) => setTimeout(r, 0));
  clips = L.midiClipsOf(a.world, a.room.id);
  const snare = clips[0].notes.filter((n) => n.p === 37);
  assert.deepEqual(snare.map((n) => [n.t, n.v]), [[0.25, velocityLevel(1)]]);
  // Pressing a step again turns it off.
  a.press('note', 36, 1); a.press('note', 36, 0);
  a.press('note', 96, 1);
  await new Promise((r) => setTimeout(r, 0));
  clips = L.midiClipsOf(a.world, a.room.id);
  assert.deepEqual(clips[0].notes.filter((n) => n.p === 36).map((n) => n.t), [0, 2, 3]);
  // The lights: the steps that are on lit, those past the 16th dark, the playhead white.
  a.ui.playing = true;
  a.setPos(48000); // one second: beat 2 at 120 bpm
  a.sent.length = 0;
  const lights = a.hub.grid.lights();
  assert.equal(lights.get('n92')[0] !== '#141414' && lights.get('n92')[0] !== '#303030', true, 'step 1 on');
  assert.equal(lights.get('n76')[0], null, 'step 17: past the lane\'s 16');
  assert.equal(lights.get('n84')[0], '#ffffff', 'step 9 is playing (beat 2)');
  assert.equal(stepNow(2, 16), 8);
});

test('Push 2 track buttons: Mute, Solo, Stop Clip, Delete, Select and Master', async () => {
  const a = app();
  a.hub.refresh();
  const B = { mute: 60, solo: 61, stopClip: 29, delete: 118, select: 48, master: 28, shift: 49, lower1: 21 };
  const tick = () => new Promise((r) => setTimeout(r, 0));
  const track = (lane) => L.tracksOf(a.world, a.room.id)[lane];
  // Tapped: the selected track (0).
  a.cc(B.mute); await tick();
  assert.equal(track(0).mute, true, 'Mute: the selected track');
  assert.ok(a.song.labels.includes('Mute (controller)'), 'one undo step');
  a.cc(B.mute); await tick();
  assert.equal(track(0).mute, false, 'again: unmuted');
  a.cc(B.solo); await tick();
  assert.equal(track(0).solo, true, 'Solo: the selected track');
  // Held with a lower button: that track, and the selected one is left alone.
  a.press('cc', B.mute, 1); a.cc(B.lower1); a.press('cc', B.mute, 0); await tick();
  assert.equal(track(1).mute, true, 'Mute held + lower button 2: track 2');
  assert.equal(track(0).mute, false, 'the selected track is left alone');
  assert.equal(a.ui.lane, 0, 'and not selected away');
  // Held, its LED lights; let go, it dims.
  a.press('cc', B.solo, 1);
  assert.equal(a.hub.grid.lights().get(`c${B.solo}`)[0], '#ffffff');
  a.press('cc', B.solo, 0); await tick();
  assert.notEqual(a.hub.grid.lights().get(`c${B.solo}`)[0], '#ffffff');
  assert.equal(track(0).solo, false, 'Solo tapped again: off');
  // Stop Clip: the selected track's; with Shift every clip; held with a Session pad, its track.
  a.cc(B.stopClip);
  assert.deepEqual(a.played.at(-1), ['stop', 0]);
  a.press('cc', B.shift, 1); a.cc(B.stopClip); a.press('cc', B.shift, 0);
  assert.deepEqual(a.played.at(-1), ['stopAll']);
  assert.equal(a.hub.state.mode, 'session');
  a.press('cc', B.stopClip, 1); a.press('note', 92 + 1, 1); a.press('note', 93, 0); a.press('cc', B.stopClip, 0);
  assert.deepEqual(a.played.at(-1), ['stop', 1], 'Stop Clip held + the top row\'s second pad: track 2');
  // Delete held + a Session pad clears its slot (not launching it); Select held picks it.
  a.press('cc', B.delete, 1); a.press('note', 92, 1); a.press('note', 92, 0); a.press('cc', B.delete, 0);
  assert.deepEqual(a.played.at(-1), ['clear', 0, 's1']);
  a.press('cc', B.select, 1); a.press('note', 84, 1); a.press('note', 84, 0); a.press('cc', B.select, 0);
  assert.deepEqual(a.played.at(-1), ['selectSlot', 0, 's2']);
  assert.ok(!a.played.some((p) => p[0] === 'slot'), 'no pad launched its slot');
  // Delete tapped: the picked device (the app's command).
  a.cc(B.delete);
  assert.equal(a.ran.at(-1), 'device-delete');
  // Master: the master (the app's command).
  a.cc(B.master);
  assert.equal(a.ran.at(-1), 'master');
  // Delete held in Steps: a step that is on goes off; one that is off stays off.
  a.cc(50); a.cc(31); a.cc(31);
  assert.equal(a.hub.state.mode, 'steps');
  a.press('note', 92, 1); await tick();
  let clip = L.midiClipsOf(a.world, a.room.id)[0];
  assert.deepEqual(clip.seq.lanes.find((l) => l.p === 36).hits.map((h) => h.s), [0]);
  a.press('cc', B.delete, 1); a.press('note', 92, 1); a.press('note', 96, 1); a.press('cc', B.delete, 0); await tick();
  clip = L.midiClipsOf(a.world, a.room.id)[0];
  assert.deepEqual(clip.seq.lanes.find((l) => l.p === 36).hits, [], 'step 1 off, step 5 not turned on');
  assert.equal(a.ran.filter((r) => r === 'device-delete').length, 1, 'Delete used on steps deletes no device');
});

test('Push 2 pad pressure (polyphonic aftertouch) presses the note its pad holds', () => {
  const a = app();
  a.hub.refresh();
  a.cc(50); // Note: the bottom row is C major from C3 (48)
  a.press('note', 37, 100 / 127);
  assert.deepEqual(a.played.at(-1), ['on', 50, 100]);
  assert.equal(a.hub.handle({ type: 'pressure', number: 37, value: 0.5, device: IN }), true, 'the surface takes it');
  assert.deepEqual(a.played.at(-1), ['pressure', 50, 0.5], 'to the note the pad plays, not the pad\'s number');
  a.press('note', 37, 0);
  a.hub.handle({ type: 'pressure', number: 37, value: 0.9, device: IN });
  assert.deepEqual(a.played.at(-1), ['off', 50], 'a pad let go presses nothing');
  assert.deepEqual(pressOf(LAYOUTS.push, 'pressure', 36), { kind: 'pressure', col: 0, row: 7 });
  assert.equal(pressOf(LAYOUTS.push, 'pressure', 20), null, 'not a pad');
});

test('Push 2 encoders: Device moves the selected device eight a bank, Mix the box\'s tracks', () => {
  const a = app();
  a.hub.refresh();
  // Two's complement: 3 is three steps right, 125 three left.
  a.press('cc', 71, 3 / 127);
  assert.ok(Math.abs(a.values.get('track:0:dev:eq:p0') - (0.5 + 3 / 128)) < 1e-9);
  a.press('cc', 71, 125 / 127);
  assert.ok(Math.abs(a.values.get('track:0:dev:eq:p0') - 0.5) < 1e-9);
  assert.equal(encoderDelta(127), -1 / 128);
  // Bank 2 by the display's second upper button: encoder 1 is P9.
  a.cc(103);
  a.press('cc', 71, 1 / 127);
  assert.ok(Math.abs(a.values.get('track:0:dev:eq:p8') - (0.5 + 1 / 128)) < 1e-9);
  assert.match(a.toasts.at(-1), /EQ Eight \(bank 2 of 2\): P9, P10/);
  // Mix: volume of the box's tracks; Mix again is pan; the upper buttons lit for the pages.
  a.cc(112);
  a.press('cc', 72, 10 / 127);
  assert.ok(Math.abs(a.values.get('track:1:gain') - (0.5 + 10 / 128)) < 1e-9);
  a.cc(112);
  a.press('cc', 73, 120 / 127);
  assert.ok(Math.abs(a.values.get('track:2:pan') - (0.5 - 8 / 128)) < 1e-9);
  const lights = a.hub.grid.lights();
  assert.deepEqual(lights.get('c103'), ['#ffffff'], 'Pan, the page shown');
  assert.deepEqual(lights.get('c102'), ['#262626']);
  assert.deepEqual(lights.get('c112'), ['#ffffff'], 'Mix lit');
  // The lower buttons select tracks.
  a.cc(22);
  assert.equal(a.ui.lane, 2);
  // White-LED buttons get a brightness (Mix: 127), RGB ones a palette index.
  a.sent.length = 0;
  a.hub.refresh();
  // Transport.
  a.cc(85); a.cc(86); a.cc(119);
  assert.deepEqual(a.ran, ['play', 'record', 'undo']);
});

test('a Custom Layout plays its own notes; Launchpad Pro MK3 lights in RGB', () => {
  const a = app();
  const lay = L.addSurfaceLayout(a.world, a.room.id, { name: 'Fingers', pads: L.padsFromRows([[], [], [], [], [], [], [], [36, 38, 42, 46, 60, 64, 67, 72]]) });
  assert.ok(lay);
  a.hub.refresh();
  a.cc(50);
  a.cc(31); a.cc(31); a.cc(31); // note → drum → steps → custom
  assert.equal(a.hub.state.mode, 'custom');
  a.press('note', 36, 1);
  a.press('note', 40, 1);
  a.press('note', 44, 1); // the row above: empty, plays nothing
  assert.deepEqual(a.played.filter((p) => p[0] === 'on').map((p) => p[1]).slice(-2), [36, 60]);
  assert.equal(a.hub.grid.lights().get('n44')[0], null);

  // A Launchpad Pro MK3 on its own: programmer mode, Session lights in RGB SysEx (03h, type 3).
  const sent = [];
  const lp = createSurfaces({
    session: { gridCells: () => ({ cols: [0], scenes: ['s1'], cell: () => ({ state: 'full', color: '#ff7ac6' }), scene: () => 'scene' }), setBox() {} },
    send: (d, m) => sent.push(m),
    outputs: () => ['LPProMK3 MIDI'],
  });
  lp.refresh();
  assert.deepEqual(sent[0], [240, 0, 32, 41, 2, 14, 14, 1, 247]);
  const sysex = sent.filter((m) => m[0] === 0xf0 && m[6] === 0x03);
  assert.ok(sysex.length);
  // Pad (0, 0) is note 81 in programmer layout: #ff7ac6 as 0..127.
  const specs = sysex.flatMap((m) => { const o = []; for (let i = 7; i + 4 < m.length; i += 5) o.push(m.slice(i, i + 5)); return o; });
  assert.deepEqual(specs.find((s) => s[1] === 81), [3, 81, 127, 61, 99]);
  assert.ok(sysex.every((m) => m.at(-1) === 0xf7));
});

test('hardware: layouts, drivers, steps arithmetic', () => {
  assert.deepEqual(pressOf(LAYOUTS.push, 'note', 36), { kind: 'pad', col: 0, row: 7 });
  assert.deepEqual(pressOf(LAYOUTS.push, 'note', 99), { kind: 'pad', col: 7, row: 0 });
  assert.deepEqual(pressOf(LAYOUTS.push, 'cc', 43), { kind: 'scene', row: 0 });
  assert.deepEqual(pressOf(LAYOUTS.push, 'cc', 36), { kind: 'scene', row: 7 });
  assert.deepEqual(pressOf(LAYOUTS.push, 'cc', 78), { kind: 'encoder', i: 7 });
  assert.deepEqual(pressOf(LAYOUTS.push, 'note', 3), { kind: 'touch', i: 3 });
  assert.deepEqual(pressOf(LAYOUTS.push, 'cc', 112), { kind: 'button', name: 'mix' });
  assert.deepEqual(pressOf(LAYOUTS.programmer, 'note', 11), { kind: 'pad', col: 0, row: 7 });
  assert.deepEqual(pressOf(LAYOUTS.programmer, 'cc', 98), { kind: 'button', name: 'custom' });
  assert.equal(lpIndex('#00ff00'), 21);
  assert.equal(lpIndex(null), 0);
  assert.equal(lpIndex('#262626'), 1);
  assert.equal(lpIndex(dimmed('#00ff00', 0.3)), 23, 'a dim hue: its dim shade');
  assert.equal(surfaceFor('Ableton Push 3 (User Port)').id, 'push-3');
  // Push 3: only documented default entries, no SysEx.
  const d3 = createDriver(surfaceFor('Ableton Push 3 (User Port)'));
  const shown = new Map();
  const out = d3.diff(new Map([['n36', ['#00ff00', 0]], ['n37', ['#ff0000', 2]], ['c60', ['#ffffff', 0]]]), shown);
  assert.deepEqual(out, [[0x90, 36, 126], [0x90, 37, 0], [0x98, 37, 127], [0xb0, 60, 122]]);
  assert.deepEqual(d3.diff(new Map([['n36', ['#00ff00', 0]]]), shown), []);
  // Steps: the pads' halves.
  assert.deepEqual(stepPad(0, 0), { kind: 'step', s: 0 });
  assert.deepEqual(stepPad(7, 3), { kind: 'step', s: 31 });
  assert.deepEqual(stepPad(0, 7), { kind: 'drum', i: 0 });
  assert.deepEqual(stepPad(3, 4), { kind: 'drum', i: 15 });
  assert.deepEqual(stepPad(4, 7), { kind: 'velocity', i: 0 });
  assert.equal(velocityLevel(15), 127);
  let seq = pressStep(null, 40, 3, 90);
  assert.equal(seq.mode, 'drum');
  assert.deepEqual(laneView(seq, 40).hits, new Map([[3, 90]]));
  assert.equal(pressStep(seq, 40, 16, 90), null, 'past the lane');
  seq = pressStep(seq, 40, 3, 90);
  assert.equal(laneView(seq, 40).hits.size, 0);
  // A grid surface without a host still works (no encoders, no steps).
  const g = createSurface({ session: { gridCells: () => null }, send() {} });
  g.setDevice('Launchpad X', surfaceFor('Launchpad X'));
  assert.equal(g.handle({ type: 'cc', number: 71, value: 1, device: 'Launchpad X' }), false);
});
