// Push depth (surface-depth.js, push-display.js) through the hub the app uses, on a real song with
// the app's host (surface-app.js): the touch strip, note repeat with its rates, Duplicate,
// Quantize and Fixed Length, their lights byte for byte, and the display's picture and frame
// format. The USB side of the display is ripple-native's push_display.rs and sim_surface.rs.
// node --test app/web/lite/surface-depth.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { createSurfaces } from './surfaces/index.js';
import { createSurfaceHost } from './surface-app.js';
import { Song } from './song.js';
import { setUp } from './songsetup.mjs';

const quiet = () => new Proxy({ native: false, timing: undefined, pluginAutomation: undefined }, { get: (t, k) => (k in t ? t[k] : () => undefined) });
import { nextHit, bendToMod, FIXED_BARS } from './surface-depth.js';
import { REPEAT_RATES, pushStripConfig, STRIP_CONFIG, push3Colours, PUSHES } from './surface-push.js';
import { displayModel, to565, pack, unpack, base64, createPushDisplay } from './push-display.js';

const OUT = 'MIDIOUT2 (Ableton Push 2)';
const RATE = 48000;

function app({ armed = [0], push = OUT } = {}) {
  // The page's song (song.js on ripple-song): the surface's edits are its commands.
  const song = new Song(quiet());
  song.newSong('Depth');
  const room = { id: song.roomId };
  setUp(song, (w, r) => L.setTrack(w, r, 0, { instrument: L.synthOf(null) }));
  setUp(song, (w, r) => L.setTrack(w, r, 1, { instrument: L.synthOf(null) }));
  Object.defineProperty(song, 'labels', { get: () => song.undos.map((u) => u.label) });
  const world = song.world;
  const ui = { tracks: L.tracksOf(world, room.id), armed: new Set(armed), lane: 0, playing: false, recording: null, metronome: false };
  let pos = 0, wall = 0;
  const controls = [], fastSets = [], launched = [], frames = [];
  const engine = { position: () => pos, control: (lane, kind, number, value) => controls.push([lane, kind, number, value]) };
  // The session: slots from the song, a playing state per lane, its record length.
  const sesState = new Map();
  let recBars = 0;
  const session = {
    state: sesState,
    sel: { lane: 0, scene: 0, col: 'track' },
    get recLength() { return { bars: recBars, takes: true }; },
    setRecLength(b) { recBars = b; },
    launchSlotOf: (lane, scene) => launched.push([lane, scene]),
    launchSceneOf() {},
    setBox() {},
    gridCells() {
      const ses = L.sessionOf(song.room);
      const cols = [0, 1, 2];
      return {
        cols,
        scenes: ses.scenes.map((s) => s.id),
        cell: (lane, id) => (sesState.get(lane)?.playing?.scene === id ? { state: 'playing' } : ses.slots[lane]?.[id] ? { state: 'full', color: '#ff7ac6' } : { state: 'empty' }),
        scene: () => 'scene',
      };
    },
  };
  const toasts = [];
  const host = createSurfaceHost({ song, ui, engine, session, toast: (t) => toasts.push(t), clock: () => wall, quantizeSettings: () => ({ grid: 0.25, amount: 100 }) });
  const played = [], sent = [];
  let fastOn = false;
  const fast = { active: () => fastOn, tracks: () => [0], set: (d, pairs, tracks) => fastSets.push([d, pairs.length, tracks]) };
  const ticks = [];
  const timers = { every: (fn) => { ticks.push(fn); return ticks.length; }, stop: (id) => { ticks[id - 1] = null; } };
  const values = new Map();
  const control = { get: (t) => values.get(t) ?? 0.5, set: (t, v) => values.set(t, v), settle() {} };
  const device = () => ({ id: '0:eq', name: 'EQ Eight', params: Array.from({ length: 10 }, (_, i) => ({ name: `P${i + 1}`, target: `track:0:dev:eq:p${i}` })) });
  const hub = createSurfaces({
    session,
    send: (d, m) => sent.push(m),
    toast: (t) => toasts.push(t),
    notes: { on: (p, v) => played.push(['on', p, v]), off: (p) => played.push(['off', p]), scale: () => ({ root: 0, steps: L.SCALES.major.steps }), color: () => '#46d1e0' },
    device, control,
    outputs: () => [push],
    steps: host.steps, layouts: host.layouts, mixer: host.mixer, transport: host.transport, fast,
    depth: { ...host.depth, displayOut: (d) => frames.push(d) },
    now: () => wall, timers, displayCanvas: () => null,
  });
  const msg = (type, number, value = 1) => hub.handle({ type, number, value, device: push.replace('MIDIOUT2', 'MIDIIN2') });
  const cc = (n) => { msg('cc', n, 1); msg('cc', n, 0); };
  hub.refresh();
  const tick = () => { for (const f of ticks) f?.(); };
  return { get world() { return song.world; }, room, song, ui, hub, host, session, sesState, msg, cc, played, sent, toasts, controls, fastSets, launched, frames, values, tick, ticks,
    setPos: (p) => { pos = p; }, setWall: (w) => { wall = w; }, setFast: (on) => { fastOn = on; }, recBars: () => recBars };
}

test('the touch strip: note 12 is taken, bends the selected track when nothing is armed, and Shift + touch makes it the mod wheel', () => {
  const a = app({ armed: [] });
  assert.equal(a.msg('note', 12, 1), true, 'touching the strip plays no note');
  assert.equal(a.msg('bend', 0, 0.5), true);
  assert.deepEqual(a.controls.at(-1), [0, 1, 0, 0.5], 'pitch bend on the selected instrument track');
  assert.ok(a.hub.taken().some((m) => m.type === 'note' && m.number === 12 && m.device === OUT), 'the desktop app leaves the strip\'s touch alone');
  a.sent.length = 0;
  a.msg('cc', 49, 1); // Shift
  a.msg('note', 12, 1);
  a.msg('cc', 49, 0);
  assert.equal(a.hub.depth.state.strip, 'mod');
  assert.deepEqual(a.sent[0], pushStripConfig('mod'));
  assert.deepEqual(a.sent[0], [0xf0, 0, 0x21, 0x1d, 1, 1, 0x17, 0x0c, 0xf7], "the manual's mod-wheel configuration");
  assert.equal(STRIP_CONFIG.bend, 0x68, "the manual's default");
  a.msg('cc', 1, 0.25);
  assert.deepEqual(a.controls.at(-1), [0, 0, 1, 0.25], 'the mod wheel (CC 1)');
  // Armed: the strip plays as a keyboard's controller (not taken: midi-input plays and records it).
  const b = app({ armed: [0] });
  assert.equal(b.msg('bend', 0, -0.25), false);
  assert.equal(b.controls.length, 0);
  assert.equal(bendToMod(-1), 0);
  assert.equal(bendToMod(0), 0.5);
});

test('Push 3 has no documented strip configuration: in modulation its bend becomes the mod wheel, and its bend is taken', () => {
  const a = app({ armed: [0], push: 'MIDIOUT2 (Ableton Push 3)' });
  assert.equal(a.hub.state.surface.id, 'push-3');
  a.hub.depth.setStrip('mod');
  assert.ok(!a.sent.some((m) => m[6] === 0x17), 'no SysEx to Push 3');
  assert.equal(a.msg('bend', 0, 0), true);
  assert.deepEqual(a.controls.at(-1), [0, 0, 1, 0.5], 'the centre is half the mod wheel, on the armed track');
  assert.ok(a.hub.taken().some((m) => m.type === 'bend'));
});

test('note repeat: Repeat on, the scene buttons pick the rate, a held pad repeats on the grid with half-step notes', () => {
  const a = app();
  a.cc(50); // Note mode
  a.cc(56); // Repeat
  assert.equal(a.hub.depth.state.repeat, true);
  assert.equal(REPEAT_RATES[a.hub.depth.state.rate].name, '1/16');
  // The scene buttons: CC 38 is 1/8 (Push 2's map labels them).
  a.msg('cc', 38, 1);
  assert.equal(REPEAT_RATES[a.hub.depth.state.rate].name, '1/8');
  assert.match(a.toasts.at(-1), /Repeat 1\/8/);
  // Stopped: a free-running beat at 120 bpm (0.25 s a half beat).
  a.setWall(10); // beat 20
  a.played.length = 0;
  a.msg('note', 36, 0.8); // C3
  assert.deepEqual(a.played, [['on', 48, 102]], 'the press plays at once');
  a.setWall(10.124); a.tick();
  assert.deepEqual(a.played.at(-1), ['on', 48, 102], 'nothing before the half step');
  a.setWall(10.126); a.tick();
  assert.deepEqual(a.played.at(-1), ['off', 48], 'off at half a step (1/8: a quarter beat)');
  a.setWall(10.25); a.tick();
  assert.deepEqual(a.played.slice(-1), [['on', 48, 102]], 'again on the next eighth');
  a.setWall(10.5); a.tick();
  assert.equal(a.played.filter((x) => x[0] === 'on').length, 3);
  a.msg('note', 36, 0);
  assert.deepEqual(a.played.at(-1), ['off', 48], 'the release ends it');
  assert.equal(a.hub.depth.held.size, 0);
  assert.equal(nextHit(20.1, 0.5), 20.5);
  // Its lights: Repeat white, the 1/8 scene button green, the other rates dark (default entries).
  a.sent.length = 0;
  a.hub.refresh();
  assert.ok(a.sent.some((m) => m[0] === 0xb0 && m[1] === 56 && m[2] === 127), 'Repeat lit');
  assert.ok(a.sent.some((m) => m[0] === 0xb0 && m[1] === 38 && m[2] === 126), '1/8 in green (entry 126)');
  assert.ok(a.sent.some((m) => m[0] === 0xb0 && m[1] === 40 && m[2] === 124), '1/16 dark grey (entry 124)');
  // Off again: no more repeats; a pad plays once.
  a.cc(56);
  assert.equal(a.hub.depth.state.repeat, false);
  a.played.length = 0;
  a.msg('note', 36, 0.8);
  a.setWall(11); a.tick();
  a.msg('note', 36, 0);
  assert.deepEqual(a.played, [['on', 48, 102], ['off', 48]]);
  // Back in Session the scene buttons launch scenes again (the rates' lights are put out).
  a.cc(51);
  a.hub.refresh();
  assert.notEqual(a.sent.filter((m) => m[0] === 0xb0 && m[1] === 38).at(-1)[2], 126, 'the scene button shows its scene again');
});

test('note repeat follows the song while it plays, and Repeat held is on only while held', () => {
  const a = app();
  a.cc(50);
  a.ui.playing = true;
  a.setPos(RATE * 10.1); // 120 bpm: beat 20.2
  a.msg('cc', 56, 1);
  a.msg('note', 37, 1); // D3
  a.setPos(RATE * 10.124); a.tick();
  assert.equal(a.played.filter((x) => x[0] === 'on').length, 1);
  a.setPos(RATE * 10.125); a.tick(); // beat 20.25: the next sixteenth
  assert.equal(a.played.filter((x) => x[0] === 'on').length, 2, 'on the song\'s sixteenth');
  // Held for more than half a second: off when let go.
  a.setWall(0.2);
  a.msg('cc', 56, 0);
  assert.equal(a.hub.depth.state.repeat, true, 'a quick press stays on');
  a.cc(56);
  a.setWall(2);
  a.msg('cc', 56, 1);
  a.setWall(3);
  a.msg('cc', 56, 0);
  assert.equal(a.hub.depth.state.repeat, false, 'held: momentary');
});

test('the desktop app steps aside while Repeat is on, and gets the pad table back after', () => {
  const a = app();
  a.setFast(true);
  a.cc(50);
  a.hub.refresh();
  const before = a.fastSets.at(-1);
  assert.equal(before[1], 64, 'the pads play natively');
  a.cc(56);
  assert.deepEqual(a.fastSets.at(-1), [OUT, 0, []], 'none while repeating');
  a.played.length = 0;
  a.msg('note', 36, 1);
  assert.equal(a.played[0][0], 'on', 'the page plays (and repeats) the pad');
  a.msg('note', 36, 0);
  a.cc(56);
  assert.equal(a.fastSets.at(-1)[1], 64, 'the table again');
});

test('Duplicate: alone it copies the playing slot into the next empty one below and plays it; held, a clip to a slot or a scene', async () => {
  const a = app();
  const ses = L.sessionOf(a.song.room);
  const [s1, s2, s3] = ses.scenes.map((s) => s.id);
  setUp(a.song, (w, r) => L.setSlot(w, r, 0, s1, { kind: 'midi', name: 'Riff', notes: [{ p: 60, t: 0.27, d: 0.5, v: 100 }], loop: 4 }));
  setUp(a.song, (w, r) => L.setSlot(w, r, 0, s2, { kind: 'midi', name: 'Other', notes: [], loop: 4 }));
  a.sesState.set(0, { playing: { scene: s1, at: 0 } });
  a.cc(50); // a pad mode
  a.cc(88);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(L.sessionSlot(a.song.room, 0, s3)?.name, 'Riff', 'into the next empty slot');
  assert.deepEqual(a.launched.at(-1), [0, s3], 'and it plays');
  assert.equal(a.song.labels.at(-1), 'Duplicate clip (controller)');
  // Session: hold Duplicate, press a clip (track 1 of scene 1), then an empty slot (track 2... a
  // MIDI clip goes on an instrument track: track 1, scene 4).
  a.cc(51);
  a.msg('cc', 88, 1);
  a.msg('note', 92, 1); // top row, first pad: track 0, scene 1
  assert.match(a.toasts.at(-1), /now press where it goes/);
  a.msg('note', 92 - 24 + 1, 1); // fourth row, second pad: track 1, scene 4
  a.msg('cc', 88, 0);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(L.sessionSlot(a.song.room, 1, ses.scenes[3].id)?.name, 'Riff');
  // Duplicate + a scene button copies the scene (the top one: CC 43).
  const n = L.sessionOf(a.song.room).scenes.length;
  a.msg('cc', 88, 1);
  a.msg('cc', 43, 1);
  a.msg('cc', 88, 0);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(L.sessionOf(a.song.room).scenes.length, n + 1);
  assert.equal(a.song.labels.at(-1), 'Duplicate scene');
});

test('Duplicate in the arrangement puts the copy right after the clip; Quantize quantises the target clip', async () => {
  const a = app();
  const c = setUp(a.song, (w, r) => L.addMidiClip(w, r, { lane: 0, at: 0, len: 2, notes: [{ p: 60, t: 0.27, d: 0.25, v: 100 }, { p: 62, t: 1.02, d: 0.25, v: 100 }] }));
  a.setPos(RATE * 0.5);
  a.cc(50);
  a.cc(88);
  await new Promise((r) => setTimeout(r, 0));
  const clips = L.midiClipsOf(a.world, a.room.id);
  assert.equal(clips.length, 2);
  assert.equal(clips[1].at, 2, 'after itself');
  a.cc(116);
  await new Promise((r) => setTimeout(r, 0));
  const q = L.midiClipsOf(a.world, a.room.id).find((x) => x.id === c.id);
  assert.deepEqual(q.notes.map((x) => x.t), [0.25, 1]);
  assert.equal(a.song.labels.at(-1), 'Quantize (controller)');
  a.cc(116);
  await new Promise((r) => setTimeout(r, 0));
  assert.match(a.toasts.at(-1), /already on the grid/);
});

test('Quantize held in Session quantises the pressed slot; Fixed Length toggles and its lower buttons pick the bars', async () => {
  const a = app();
  const s1 = L.sessionOf(a.song.room).scenes[0].id;
  setUp(a.song, (w, r) => L.setSlot(w, r, 0, s1, { kind: 'midi', name: 'Riff', notes: [{ p: 60, t: 0.9, d: 0.5, v: 100 }], loop: 4 }));
  a.msg('cc', 116, 1);
  a.msg('note', 92, 1);
  a.msg('cc', 116, 0);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(L.sessionSlot(a.song.room, 0, s1).notes[0].t, 1);
  // Fixed Length: a press turns it on at 1 bar, again off; held + the third lower button: 4 bars.
  a.cc(90);
  assert.equal(a.recBars(), 1);
  a.sent.length = 0;
  a.hub.refresh();
  assert.ok(a.sent.some((m) => m[1] === 90 && m[2] === 127), 'lit while on');
  a.cc(90);
  assert.equal(a.recBars(), 0);
  a.msg('cc', 90, 1);
  const model = a.hub.display.state;
  a.hub.refresh();
  assert.equal(a.hub.depth.state.held.has('fixedLength'), true);
  a.msg('cc', 22, 1);
  a.msg('cc', 22, 0);
  a.msg('cc', 90, 0);
  assert.equal(a.recBars(), FIXED_BARS[2]);
  assert.equal(a.ui.lane, 0, 'the lower button picked a length, not a track');
  assert.ok(model);
});

test('the display: the device bank, the mixer and the clip, as data; its frame as 16-bit runs', () => {
  const a = app();
  a.cc(50);
  const st = a.hub.state;
  const m = displayModel({ st, depth: a.hub.depth.state, device: () => ({ id: 'd', name: 'EQ Eight', params: Array.from({ length: 10 }, (_, i) => ({ name: `P${i + 1}`, target: `t${i}` })) }), control: { get: () => 0.25 }, mixer: a.host.mixer, clip: () => ({ name: 'Riff', color: '#ff0000', notes: [{ p: 60, t: 0, d: 1 }], len: 4, at: 1.3 }) });
  assert.equal(m.head, 'EQ Eight · bank 1 of 2');
  assert.deepEqual(m.upper, ['Bank 1', 'Bank 2']);
  assert.equal(m.cells.length, 8);
  assert.deepEqual([m.cells[0].name, m.cells[0].text], ['P1', '25']);
  assert.equal(m.clip.at, 1.25, 'the playhead by sixteenths');
  assert.match(m.mode, /^Note · in key · Strip: bend$/);
  assert.equal(m.lower[0].name, a.ui.tracks[0].name);
  // Mix mode: the box's tracks' volume.
  a.cc(112);
  const mix = displayModel({ st, depth: a.hub.depth.state, control: { get: () => 0.5 }, mixer: a.host.mixer });
  assert.equal(mix.head, 'Mixer · Volume');
  assert.equal(mix.cells[0].name, a.ui.tracks[0].name);
  a.cc(112);
  const pan = displayModel({ st, control: { get: () => 0.5 }, mixer: a.host.mixer });
  assert.equal(pan.cells[0].text, 'C');
  // Pixels: the manual's 16 bits (red low, blue high), packed as runs and back.
  const px = to565(Uint8Array.from([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 0, 0, 0, 255]));
  assert.deepEqual([...px], [0x001f, 0x07e0, 0xf800, 0]);
  const frame = new Uint16Array(960 * 160);
  frame.fill(0x1234, 100, 2000);
  const runs = pack(frame);
  assert.equal(runs.length, 5 * 4, 'black, the colour, then black in runs of 65,535 at most');
  assert.deepEqual([...runs.slice(0, 4)], [100, 0, 0, 0]);
  assert.deepEqual(unpack(runs), frame);
  assert.equal(base64(Uint8Array.from([1, 2, 3])), 'AQID');
});

test('the display sends a frame only when it changes, and goes dark when the Push goes', () => {
  // A stand-in canvas: getImageData gives black pixels.
  const canvas = () => ({ width: 0, height: 0, getContext: () => ({ fillRect() {}, fillText() {}, measureText: () => ({ width: 10 }), getImageData: (x, y, w, h) => ({ data: new Uint8Array(w * h * 4) }) }) });
  const out = [];
  const grid = { state: { device: OUT, surface: PUSHES[0], box: { track: 0, scene: 0 }, enc: 'device', mode: 'note', inKey: true, bank: 0, mix: 0 } };
  let t = 10;
  const d = createPushDisplay({ grid, out: (x) => out.push(x), canvas, now: () => t });
  assert.equal(d.frame(), true);
  assert.equal(out.length, 1);
  assert.equal(d.state.last.length, 4 * 3, 'a black frame is three runs of 65535, 65535 and 22530 pixels');
  t = 11;
  assert.equal(d.frame(), false, 'nothing changed');
  grid.state.mode = 'drum';
  // A change soon after a frame waits for the next fifteenth of a second.
  t = 11;
  d.state.at = 10.99;
  assert.equal(d.frame(), false, '15 frames a second at most');
  t = 11.07;
  assert.equal(d.frame(), true);
  assert.equal(out.length, 2);
  grid.state.device = null;
  d.frame();
  assert.equal(out.at(-1), '', 'dark');
});

test('Push 3 with full colours writes palette entries as Push 2 does; off, the documented defaults', () => {
  push3Colours(true);
  const a = app({ push: 'MIDIOUT2 (Ableton Push 3)' });
  a.cc(50);
  assert.ok(a.sent.some((m) => m[0] === 0xf0 && m[6] === 0x03), 'palette entries');
  push3Colours(false);
  const b = app({ push: 'MIDIOUT2 (Ableton Push 3)' });
  b.cc(50);
  assert.ok(!b.sent.some((m) => m[0] === 0xf0 && m[6] === 0x03));
  assert.ok(b.sent.filter((m) => m[0] === 0x90).every((m) => [0, 122, 123, 124, 125, 126, 127].includes(m[2])));
});
