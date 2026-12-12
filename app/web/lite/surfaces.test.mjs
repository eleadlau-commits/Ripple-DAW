// Control surfaces round two. node --test app/web/lite/surfaces.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { SURFACES, surfaceFor, createSurfaces, portBase } from './surfaces/index.js';
import { programmerMode, LAUNCHPADS } from './surfaces/launchpad.js';
import { notePad, drumPad, noteRole, padNote, MODE_CC } from './grid.js';
import { createSurface } from './surface.js';
import { bankOf, knobPosition, createDeviceControl } from './surfaces/devices.js';

test("programmer mode SysEx is Novation's, byte for byte", () => {
  // Programmer's reference manuals: F0h 00h 20h 29h 02h <model> 0Eh <mode> F7h.
  assert.deepEqual(surfaceFor('LPX MIDI').init, [[0xf0, 0x00, 0x20, 0x29, 0x02, 0x0c, 0x0e, 0x01, 0xf7]]);
  assert.deepEqual(surfaceFor('Launchpad X').init[0], [240, 0, 32, 41, 2, 12, 14, 1, 247]);
  assert.deepEqual(surfaceFor('LPMiniMK3 MIDI').init[0], [240, 0, 32, 41, 2, 13, 14, 1, 247]);
  assert.deepEqual(surfaceFor('Launchpad Mini MK3 LPMiniMK3 MIDI Out').init[0], [240, 0, 32, 41, 2, 13, 14, 1, 247]);
  assert.deepEqual(surfaceFor('LPProMK3 MIDI').init[0], [240, 0, 32, 41, 2, 14, 14, 1, 247]);
  assert.deepEqual(surfaceFor('LPX MIDI').exit[0], [240, 0, 32, 41, 2, 12, 14, 0, 247], 'back to Live mode');
  assert.deepEqual(programmerMode(0x0d, false), [0xf0, 0, 0x20, 0x29, 2, 0x0d, 0x0e, 0, 0xf7]);
  assert.equal(LAUNCHPADS.length, 4);
  assert.equal(surfaceFor('LPProMK3 MIDI').id, 'launchpad-pro-mk3');
  assert.equal(surfaceFor('MIDIIN2 (Launchpad Pro)').id, 'launchpad-pro');
  assert.deepEqual(surfaceFor('Launchpad Pro').init[0], [240, 0, 32, 41, 2, 16, 44, 3, 247], 'the first Pro: programmer layout');
  // The port the lights go to, not the DAW or DIN ones.
  const lpx = surfaceFor('LPX MIDI');
  assert.ok(lpx.port.test('LPX MIDI'));
  assert.ok(!lpx.port.test('MIDIOUT2 (LPX MIDI)'));
  assert.ok(!lpx.port.test('LPProMK3 DAW'));
  assert.equal(surfaceFor('Keystation 49'), null);
  assert.equal(surfaceFor('MIDI Fighter Twister').kind, 'encoders');
  assert.ok(SURFACES.every((s) => s.id && s.name && s.match instanceof RegExp && ['grid', 'encoders'].includes(s.kind)));
  assert.equal(portBase('Launchpad X LPX MIDI In'), portBase('Launchpad X LPX MIDI Out'));
});

test('note mode: in key a step a column and a fourth a row, or chromatic', () => {
  const cMajor = { root: 0, steps: [0, 2, 4, 5, 7, 9, 11], octave: 4 };
  assert.equal(notePad(0, 7, cMajor), 48, 'bottom left: the root');
  assert.deepEqual([1, 2, 3, 6, 7].map((c) => notePad(c, 7, cMajor)), [50, 52, 53, 59, 60]);
  assert.equal(notePad(0, 6, cMajor), 53, 'a row up: three steps (a fourth)');
  assert.equal(notePad(0, 0, cMajor), 48 + 36, 'the top row: 21 steps, three octaves');
  const aMinor = { root: 9, steps: [0, 2, 3, 5, 7, 8, 10], octave: 3 };
  assert.equal(notePad(0, 7, aMinor), 45);
  assert.equal(notePad(2, 7, aMinor), 48, 'C, the minor third');
  const chroma = { ...cMajor, inKey: false };
  assert.equal(notePad(3, 7, chroma), 51);
  assert.equal(notePad(0, 6, chroma), 53, 'a fourth a row');
  assert.equal(noteRole(60, cMajor), 'root');
  assert.equal(noteRole(64, cMajor), 'scale');
  assert.equal(noteRole(61, cMajor), 'out');
  assert.equal(noteRole(57, aMinor), 'root');
});

test("drum mode: Novation's four 4 × 4 blocks from 36", () => {
  assert.equal(drumPad(0, 7), 36, 'lower left block');
  assert.equal(drumPad(3, 4), 51);
  assert.equal(drumPad(4, 7), 52, 'lower right block');
  assert.equal(drumPad(7, 4), 67);
  assert.equal(drumPad(0, 3), 68, 'upper left');
  assert.equal(drumPad(7, 0), 99, 'upper right');
  assert.equal(drumPad(0, 7, 16), 52);
  const all = new Set();
  for (let r = 0; r < 8; r++) for (let c = 0; c < 8; c++) all.add(drumPad(c, r));
  assert.equal(all.size, 64);
});

test('the grid switches modes and plays the pads as notes', () => {
  const played = [], sent = [];
  const session = { gridCells: () => ({ cols: [0], scenes: ['s1'], cell: () => ({ state: 'empty' }), scene: () => 'scene' }), setBox() {}, launchSlotOf() { played.push('slot'); } };
  const g = createSurface({ session, send: (d, m) => sent.push(m), notes: { on: (p, v) => played.push(['on', p, v]), off: (p) => played.push(['off', p]), scale: () => ({ root: 0, steps: [0, 2, 4, 5, 7, 9, 11] }) } });
  g.setDevice('LPX MIDI', surfaceFor('LPX MIDI'));
  const msg = (type, number, value) => g.handle({ type, number, value, device: 'LPX MIDI' });
  assert.ok(msg('cc', MODE_CC.note, 1));
  assert.equal(g.state.mode, 'note');
  msg('note', padNote(1, 7), 100 / 127);
  msg('note', padNote(1, 7), 0);
  assert.deepEqual(played, [['on', 50, 100], ['off', 50]]);
  msg('cc', 91, 1); // up an octave
  msg('note', padNote(0, 7), 1);
  assert.deepEqual(played.at(-1), ['on', 60, 127]);
  msg('cc', MODE_CC.drum, 1);
  assert.deepEqual(played.at(-1), ['off', 60], 'held notes end with the mode');
  msg('note', padNote(4, 7), 1);
  assert.deepEqual(played.at(-1), ['on', 52, 127]);
  // The lights (Launchpad X: RGB SysEx, 03h <led> r g b): the pressed pad green, the mode
  // button lit.
  const rgb = (led) => sent.filter((m) => m[0] === 0xf0 && m[6] === 0x03).flatMap((m) => { const o = []; for (let i = 7; i + 4 < m.length; i += 5) if (m[i + 1] === led) o.push(m.slice(i + 2, i + 5)); return o; });
  assert.deepEqual(rgb(padNote(4, 7)).at(-1), [0, 127, 0]);
  assert.deepEqual(rgb(MODE_CC.drum).at(-1), [0, 127, 0]);
  msg('cc', MODE_CC.session, 1);
  msg('note', padNote(0, 0), 1);
  assert.equal(played.at(-1), 'slot', 'back to the session box');
});

test('a Launchpad goes into programmer mode when its output appears, and out when let go', () => {
  const sent = [];
  let outs = ['Synth'];
  const session = { gridCells: () => null, setBox() {} };
  const hub = createSurfaces({ session, send: (d, m) => sent.push([d, m]), outputs: () => outs });
  hub.refresh();
  assert.deepEqual(sent, []);
  outs = ['Synth', 'LPX MIDI', 'MIDIOUT2 (LPX MIDI)'];
  hub.refresh();
  hub.refresh();
  assert.deepEqual(sent[0], ['LPX MIDI', [240, 0, 32, 41, 2, 12, 14, 1, 247]], 'to the lights port');
  assert.equal(sent.filter((m) => m[1][6] === 14).length, 1, 'once');
  assert.ok(sent.every((m) => m[0] === 'LPX MIDI'), 'its lights there too');
  assert.equal(hub.state.device, 'LPX MIDI');
  assert.ok(hub.taken().some((m) => m.type === 'cc' && m.number === MODE_CC.note));
  hub.setOn(false);
  assert.deepEqual(sent.at(-1), ['LPX MIDI', [240, 0, 32, 41, 2, 12, 14, 0, 247]]);
});

test('knobs control the selected device eight parameters a bank, with ring feedback', () => {
  assert.deepEqual(bankOf([1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 1), { bank: 1, banks: 2, params: [9, 10] });
  assert.equal(bankOf([1], 5).bank, 0);
  assert.equal(knobPosition('absolute', 127, 0.2), 1);
  assert.ok(Math.abs(knobPosition('relative', 1, 0.5) - (0.5 + 1 / 127)) < 1e-12);
  assert.ok(Math.abs(knobPosition('relative', 127, 0.5) - (0.5 - 1 / 127)) < 1e-12);
  assert.ok(Math.abs(knobPosition('relative-offset', 62, 0.5) - (0.5 - 2 / 127)) < 1e-12);
  const values = new Map();
  const params = Array.from({ length: 11 }, (_, i) => ({ name: `P${i + 1}`, target: `track:0:dev:eq:p${i}` }));
  const control = { get: (t) => values.get(t) ?? 0.5, set: (t, v) => values.set(t, v), settle() {} };
  const sent = [], toasts = [];
  const dc = createDeviceControl({ device: () => ({ id: 'eq', name: 'EQ Eight', params }), control, send: (d, m) => sent.push([d, m]), toast: (t) => toasts.push(t) });
  const twister = surfaceFor('Midi Fighter Twister');
  assert.ok(dc.handle(twister, { type: 'cc', channel: 0, number: 2, value: 1, device: 'Midi Fighter Twister' }));
  assert.equal(values.get('track:0:dev:eq:p2'), 1);
  dc.refresh();
  assert.equal(sent.length, 7, 'the other seven rings; the turned one shows already');
  assert.deepEqual(sent[0], ['Midi Fighter Twister', [0xb0, 0, 64]]);
  // Next bank: knob 1 is P9.
  dc.handle(twister, { type: 'cc', channel: 1, number: 15, value: 1, device: 'Midi Fighter Twister' });
  assert.match(toasts.at(-1), /EQ Eight: P9 to P11 \(bank 2 of 2\)/);
  dc.handle(twister, { type: 'cc', channel: 0, number: 0, value: 0, device: 'Midi Fighter Twister' });
  assert.equal(values.get('track:0:dev:eq:p8'), 0);
  // A knob past the bank's last parameter does nothing (but is the surface's).
  assert.ok(dc.handle(twister, { type: 'cc', channel: 0, number: 5, value: 1, device: 'Midi Fighter Twister' }));
  assert.equal(dc.handle(twister, { type: 'cc', channel: 0, number: 60, value: 1, device: 'Midi Fighter Twister' }), false);
});
