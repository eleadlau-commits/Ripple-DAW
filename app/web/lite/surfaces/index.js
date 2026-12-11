// Control surfaces: a small API so a controller is added as data, not code. A surface is
//   { id, name, kind: 'grid' | 'encoders', match: RegExp on the MIDI port's name,
//     port?: RegExp (which of its outputs takes the SysEx and lights),
//     init?: [bytes...] sent to it when its output appears, exit?: [...] when it is let go,
//     grid?: { layout: 'programmer', modes } (grid.js plays it: session box, note, drum),
//     encoders?: { channel, ccs: [8 CCs], mode: 'absolute' | 'relative' | 'relative-offset',
//                  feedback (sends values back to LED rings) },
//     bank?: { prev, next: { type: 'cc' | 'note', channel, number } } }
// The models: launchpad.js (Launchpad X, Mini MK3, Pro MK3, by Novation's published SysEx) and
// encoders.js (knob controllers with factory layouts). Anything else that looks like a grid
// (grid.js looksLikeGrid) still plays the session box, with no SysEx.
//
// createSurfaces is the hub the app talks to: every note and CC is offered to it first (as the
// grid was), it sends each surface's init when its output shows up, plays grid surfaces with
// grid.js and knob surfaces with devices.js, and says which messages it takes (so the desktop
// app doesn't play them).

import { LAUNCHPADS } from './launchpad.js';
import { ENCODER_SURFACES } from './encoders.js';
import { createGrid, gridPress, looksLikeGrid, MODE_CC } from '../grid.js';
import { createDeviceControl } from './devices.js';

export const SURFACES = [...LAUNCHPADS, ...ENCODER_SURFACES];

// The surface a port's name is, or null.
export function surfaceFor(name, list = SURFACES) {
  return (name && list.find((s) => s.match.test(name))) || null;
}

// Whether `name` is the port of `surface` that takes its SysEx and lights.
export const isLightPort = (surface, name) => !surface.port || surface.port.test(name);

// A port's name without In/Out, so an input and its output match ("Launchpad X LPX MIDI In"
// and "... Out" on a Mac; Windows names both alike).
export const portBase = (name) => String(name || '').replace(/\b(in|out|input|output)\b/gi, '').replace(/\s+/g, ' ').trim().toLowerCase();

// session (session.js), send(device, bytes), toast(text), notes ({ on, off, scale, color },
// grid.js), device() and control (devices.js), outputs() → the MIDI outputs' names, onTaken()
// (what taken() says has changed).
export function createSurfaces({ session, send, toast = () => {}, notes = null, device = () => null, control = null, outputs = () => [], onTaken = () => {} }) {
  const grid = createGrid({ session, send, toast, notes });
  const knobs = control ? createDeviceControl({ device, control, send, toast }) : null;
  const inited = new Set(); // output names that have had their init
  let outKey = '', takenKey = '';

  // New outputs: each surface's init (a Launchpad goes into programmer mode), and the first
  // grid becomes the grid's port.
  function scan() {
    const names = outputs() || [];
    const key = names.join('\n');
    if (key === outKey) return;
    outKey = key;
    for (const n of [...inited]) if (!names.includes(n)) inited.delete(n);
    for (const name of names) {
      const s = surfaceFor(name);
      if (!s || !isLightPort(s, name) || inited.has(name)) continue;
      inited.add(name);
      if (!grid.state.on && s.kind === 'grid') continue;
      for (const msg of s.init || []) send(name, msg);
      if (s.kind === 'grid' && !grid.state.device) {
        grid.setDevice(name);
        toast(`${s.name}: programmer mode, the session box shows in Session View`);
      }
    }
  }

  function handle(m) {
    if (!m.device) return false;
    const s = surfaceFor(m.device);
    if (s?.kind === 'encoders') return knobs ? knobs.handle(s, m) : false;
    const dev = grid.state.device;
    if (dev && m.device !== dev && portBase(m.device) === portBase(dev)) m = { ...m, device: dev };
    return grid.handle(m);
  }

  // The messages the surfaces take from `device` (for the desktop app's mapped list).
  function taken() {
    const out = [];
    const dev = grid.state.device;
    if (dev) {
      for (let n = 0; n < 100; n++) {
        if (gridPress('note', n)) out.push({ type: 'note', number: n, channel: -1, device: dev });
        if (gridPress('cc', n) || Object.values(MODE_CC).includes(n)) out.push({ type: 'cc', number: n, channel: -1, device: dev });
      }
    }
    for (const [name, s] of knobs?.state.seen || []) {
      for (const cc of s.encoders.ccs) out.push({ type: 'cc', number: cc, channel: s.encoders.channel, device: name });
      for (const b of [s.bank?.prev, s.bank?.next]) if (b) out.push({ type: b.type, number: b.number, channel: b.channel, device: name });
    }
    return out;
  }

  return {
    grid,
    knobs,
    state: grid.state,
    handle,
    taken,
    refresh() {
      scan();
      grid.refresh();
      knobs?.refresh();
      const key = `${grid.state.device}|${[...(knobs?.state.seen.keys() || [])].join('|')}`;
      if (key !== takenKey) { takenKey = key; onTaken(); }
    },
    move: (dir, page) => grid.move(dir, page),
    setMode: (mode) => grid.setMode(mode),
    setDevice: (name) => grid.setDevice(name),
    setOn(on) {
      const dev = grid.state.device;
      const s = surfaceFor(dev);
      if (!on && dev) for (const msg of s?.exit || []) send(dev, msg);
      if (on) { inited.clear(); outKey = ''; }
      grid.setOn(on);
    },
  };
}

export { looksLikeGrid };
