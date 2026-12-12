// Control surfaces: a small API so a controller is added as data, not code. A surface is
//   { id, name, kind: 'grid' | 'encoders', match: RegExp on the MIDI port's name,
//     port?: RegExp (which of its outputs takes the SysEx and lights),
//     init?: [bytes...] sent to it when its output appears, exit?: [...] when it is let go,
//     grid?: { layout: 'programmer' | 'push', encoders? } (surface.js plays it: session box,
//            note, drum, steps, custom layouts; Push's encoders: device and mixer),
//     rgb?: { kind: 'mk3' | 'pro' | 'push' | 'push-default', model? } (how its lights take any
//           colour, surface-hw.js),
//     encoders?: { channel, ccs: [8 CCs], mode: 'absolute' | 'relative' | 'relative-offset',
//                  feedback (sends values back to LED rings) },
//     bank?: { prev, next: { type: 'cc' | 'note', channel, number } } }
// The models: launchpad.js (Launchpad X, Mini MK3, Pro MK3 and the first Pro, by Novation's
// published SysEx), ../surface-push.js (Push 2 and 3 in User mode, by Ableton's published MIDI
// interface) and encoders.js (knob controllers with factory layouts). Anything else that looks
// like a grid (grid.js looksLikeGrid) still plays as a programmer-layout grid, with no SysEx.
//
// createSurfaces is the hub the app talks to: every note and CC is offered to it first (as the
// grid was), it sends each surface's init when its output shows up, plays grid surfaces with
// surface.js and knob surfaces with devices.js, and says which messages it takes (so the desktop
// app doesn't play them).

import { LAUNCHPADS } from './launchpad.js';
import { ENCODER_SURFACES } from './encoders.js';
import { PUSHES } from '../surface-push.js';
import { looksLikeGrid } from '../grid.js';
import { createSurface } from '../surface.js';
import { layoutOf, layoutMessages } from '../surface-hw.js';
import { createDeviceControl } from './devices.js';
import { createPushDepth } from '../surface-depth.js';
import { createPushDisplay } from '../push-display.js';

export const SURFACES = [...PUSHES, ...LAUNCHPADS, ...ENCODER_SURFACES];

// The notes the desktop app played from a grid's pads come back named so (ripple-native
// surface.rs), to be recorded as a keyboard's are: they are not the grid's presses.
export const PADS = / \(pads\)$/;

// The surface a port's name is, or null.
export function surfaceFor(name, list = SURFACES) {
  return (name && list.find((s) => s.match.test(name))) || null;
}

// Whether `name` is the port of `surface` that takes its SysEx and lights.
export const isLightPort = (surface, name) => !surface.port || surface.port.test(name);

// A port's name without In/Out, so an input and its output match ("Launchpad X LPX MIDI In"
// and "... Out" on a Mac; Windows names both alike, but "MIDIIN2 (...)" and "MIDIOUT2 (...)").
export const portBase = (name) => String(name || '').replace(/midi(in|out)(\d)/gi, 'midi$2').replace(/\b(in|out|input|output)\b/gi, '').replace(/\s+/g, ' ').trim().toLowerCase();

// session (session.js), send(device, bytes), toast(text), device() and control (devices.js),
// outputs() → the MIDI outputs' names, onTaken() (what taken() says has changed); and for the
// grid (surface.js): notes, steps, layouts, mixer, transport, fast; and Push's own buttons and
// touch strip (surface-depth.js): depth (surface-app.js's actions), now(), timers.
export function createSurfaces({ session, send, toast = () => {}, notes = null, device = () => null, control = null, outputs = () => [], onTaken = () => {}, steps = null, layouts = () => [], mixer = null, transport = null, fast = null, depth: actions = {}, now, timers, displayCanvas }) {
  // Push depth sees each message before surface.js, and plays the pads' notes (note repeat).
  let grid = null;
  const ref = { get state() { return grid.state; }, get layout() { return grid.layout; }, padTable: () => grid.padTable(), lights: () => grid.lights() };
  const depth = createPushDepth({ grid: ref, session, send, toast, notes, fast, actions, ...(now ? { now } : {}), ...(timers ? { timers } : {}) });
  grid = createSurface({ session, send, toast, notes: depth.notes, steps, layouts, mixer, device, control, transport, fast: depth.fast });
  const display = createPushDisplay({ grid, depth, device, control, mixer, clip: () => actions.clip?.() ?? null, out: actions.displayOut || null, ...(displayCanvas !== undefined ? { canvas: displayCanvas } : {}), ...(now ? { now } : {}) });
  const knobs = control ? createDeviceControl({ device, control, send, toast }) : null;
  const inited = new Set(); // output names that have had their init
  let outKey = '', takenKey = '';

  // New outputs: each surface's init (a Launchpad goes into programmer mode, a Push into User
  // mode), and the first grid becomes the grid's port.
  function scan() {
    const names = outputs() || [];
    const key = names.join('\n');
    if (key === outKey) return;
    outKey = key;
    for (const n of [...inited]) if (!names.includes(n)) inited.delete(n);
    if (grid.state.device && !names.includes(grid.state.device) && surfaceFor(grid.state.device)) grid.setDevice(null);
    for (const name of names) {
      const s = surfaceFor(name);
      if (!s || !isLightPort(s, name) || inited.has(name)) continue;
      inited.add(name);
      if (!grid.state.on && s.kind === 'grid') continue;
      for (const msg of s.init || []) send(name, msg);
      if (s.kind === 'grid' && !grid.state.device) {
        grid.setDevice(name, s);
        toast(`${s.name}: ${s.id.startsWith('push') ? 'User mode' : 'programmer mode'}, the session box shows in Session View`);
      }
    }
  }

  function handle(m) {
    if (!m.device || PADS.test(m.device)) return false;
    const s = surfaceFor(m.device);
    if (s?.kind === 'encoders') return knobs ? knobs.handle(s, m) : false;
    const dev = grid.state.device;
    // A grid heard before its output was seen (or one with no SysEx) becomes the grid.
    if (!dev && grid.state.on && !PADS.test(m.device) && (s ? isLightPort(s, m.device) : looksLikeGrid(m.device))) {
      grid.setDevice(m.device, s);
      toast(`Grid controller: ${m.device} (the session box shows in Session View)`);
    }
    const now = grid.state.device;
    if (now && m.device !== now && portBase(m.device) === portBase(now)) m = { ...m, device: now };
    return depth.handle(m) || grid.handle(m);
  }

  // The messages the surfaces take from `device` (for the desktop app's mapped list).
  function taken() {
    const out = [];
    const dev = grid.state.device;
    if (dev) {
      // The input's own name too, where it differs from the output's ("MIDIIN2 (...)").
      const names = [dev, dev.replace(/midiout(\d)/i, 'MIDIIN$1')].filter((n, i, a) => a.indexOf(n) === i);
      const own = [...layoutMessages(layoutOf(grid.state.surface)), ...depth.taken()];
      for (const name of names) for (const m of own) out.push({ ...m, channel: -1, device: name });
    }
    for (const [name, s] of knobs?.state.seen || []) {
      for (const cc of s.encoders.ccs) out.push({ type: 'cc', number: cc, channel: s.encoders.channel, device: name });
      for (const b of [s.bank?.prev, s.bank?.next]) if (b) out.push({ type: b.type, number: b.number, channel: b.channel, device: name });
    }
    return out;
  }

  return {
    grid,
    depth,
    display,
    knobs,
    state: grid.state,
    handle,
    taken,
    refresh() {
      scan();
      grid.refresh();
      depth.refresh();
      display.frame();
      knobs?.refresh();
      const key = `${grid.state.device}|${depth.state.strip}|${[...(knobs?.state.seen.keys() || [])].join('|')}`;
      if (key !== takenKey) { takenKey = key; onTaken(); }
    },
    move: (dir, page) => grid.move(dir, page),
    setMode: (mode) => grid.setMode(mode),
    setDevice: (name) => grid.setDevice(name, surfaceFor(name)),
    setOn(on) {
      const dev = grid.state.device;
      const s = surfaceFor(dev);
      if (!on && dev) for (const msg of s?.exit || []) send(dev, msg);
      if (on) { inited.clear(); outKey = ''; }
      if (!on) depth.reset();
      grid.setOn(on);
    },
  };
}

export { looksLikeGrid };
