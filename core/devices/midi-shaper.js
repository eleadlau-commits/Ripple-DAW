// MIDI Shaper (engine src/kinds/midi_shaper.rs, MIDI code 38): a MIDI effect that draws a shape
// over time, as Live 12's MIDI modulator of that name. Its breakpoints, rate, amount, phase and
// smoothing are the Shaper modulator's; it can run free, start again at each note (Retrigger) or
// play once per note (One Shot). Like a modulator, its value moves the parameters it is mapped
// to (any device on the track, a plug-in's parameters), and it can also send a MIDI CC to the
// instrument. The notes pass through. Its kind, card and factory presets (docs/devices.md),
// registered by one line in index.js.

import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { shaperOf, shaperAt, modMapsOf, MOD_BEATS, SHAPER_POINTS } from '../sound4.js';

export const SHAPER_TRIGGERS = ['free', 'retrigger', 'oneShot'];

// ---- Settings: the Shaper's { on, sync, rate, beats, amount, offset, smooth, points, maps },
// and trigger and cc (0: none, else the controller it sends) ----

export function midiShaperOf(x) {
  return {
    ...shaperOf(x),
    trigger: pick(SHAPER_TRIGGERS, x?.trigger, 'retrigger'),
    cc: clamp(Math.round(num(x?.cc, 0)), 0, 127),
    maps: modMapsOf(x?.maps),
  };
}

// Its value 0..1 at `phase` of a cycle (midi_shaper.rs shaper_value, without smoothing).
export function midiShaperValue(s, phase) {
  const y = shaperAt(s.points, (((phase + s.offset) % 1) + 1) % 1);
  return clamp(0.5 + s.amount * (y - 0.5), 0, 1);
}

// ---- Its card ----

const pct = (v) => `${Math.round(v * 100)}%`;
const TRIGGER_NAMES = { free: 'Free', retrigger: 'Retrigger', oneShot: 'One Shot' };
const nearest = (list, beats) => list.reduce((best, [b], i) => (Math.abs(b - beats) < Math.abs(list[best][0] - beats) ? i : best), 0);

function card({ device, fxKit, scope, grid, line, group, buttons, card: lay, on, param, mapList }) {
  return (x, live, commit, t) => {
    const d = device('MIDI Shaper', 'midi-shaper', x.on, () => commit('MIDI Shaper on/off', 'on', !x.on));
    const pic = scope('midi-shaper-edit', 220, 72);
    pic.title = 'Its shape over one cycle: click to add a point, drag to move one, double-click to take one away';
    let pts = x.points;
    const draw = (s = x, list = pts) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height, r = devicePixelRatio;
      grid(g, W, H, false);
      const y = (v) => H - 4 * r - v * (H - 8 * r);
      line(g, W, (fx) => midiShaperValue({ ...s, points: list }, fx - s.offset), y, on(s, '#5fe0a8'));
      g.fillStyle = on(s, '#e8eaf0');
      for (const p of list) g.fillRect(p.x * W - 2.5 * r, y(p.y) - 2.5 * r, 5 * r, 5 * r);
    };
    const at = (e) => {
      const b = pic.getBoundingClientRect();
      return { x: clamp((e.clientX - b.left) / b.width, 0, 1), y: clamp(1 - (e.clientY - b.top) / b.height, 0, 1) };
    };
    const hit = (q) => pts.findIndex((p) => Math.abs(p.x - q.x) < 0.04 && Math.abs(p.y - q.y) < 0.12);
    let drag = -1;
    pic.onpointerdown = (e) => {
      e.stopPropagation();
      const q = at(e);
      drag = hit(q);
      if (drag < 0) {
        if (pts.length >= SHAPER_POINTS) return;
        pts = [...pts, q].sort((a, b) => a.x - b.x);
        drag = pts.indexOf(q);
      }
      pic.setPointerCapture?.(e.pointerId);
      draw();
    };
    pic.onpointermove = (e) => {
      if (drag < 0) return;
      const q = at(e);
      const lo = drag > 0 ? pts[drag - 1].x : 0, hi = drag < pts.length - 1 ? pts[drag + 1].x : 1;
      pts = pts.map((p, i) => (i === drag ? { x: clamp(q.x, lo, hi), y: q.y } : p));
      live('points', pts);
      draw();
    };
    pic.onpointerup = () => { if (drag < 0) return; drag = -1; commit('MIDI Shaper shape', 'points', pts); };
    pic.ondblclick = (e) => {
      e.stopPropagation();
      const i = hit(at(e));
      if (i >= 0 && pts.length > 2) commit('MIDI Shaper shape', 'points', pts.filter((_, j) => j !== i));
    };
    const { num: knob, flag, choice } = fxKit(x, live, commit, 'MIDI Shaper', (s) => draw(s));
    const rate = x.sync
      ? param('Rate', {
        get: () => nearest(MOD_BEATS, x.beats), set: (v) => live('beats', MOD_BEATS[Math.round(v)][0]),
        commit: (v) => commit('MIDI Shaper', 'beats', MOD_BEATS[Math.round(v)][0]), min: 0, max: MOD_BEATS.length - 1, step: 0.05,
        reset: nearest(MOD_BEATS, 4), show: (v) => MOD_BEATS[Math.round(v)][1],
      })
      : knob('Rate', 'rate', { min: 0.01, max: 40, step: 0.02, reset: 1, show: (v) => `${v < 10 ? v.toFixed(2) : v.toFixed(1)} Hz`, log: true });
    const row = group('MIDI Shaper',
      choice('Trigger', 'trigger', SHAPER_TRIGGERS, TRIGGER_NAMES, 'Free: runs on its own; Retrigger: starts again at each note; One Shot: plays once per note and holds its end'),
      rate,
      knob('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      knob('Phase', 'offset', { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${Math.round(v * 360)}°` }),
      knob('Smooth', 'smooth', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      knob('CC', 'cc', { min: 0, max: 127, step: 0.1, reset: 0, show: (v) => (Math.round(v) ? `CC ${Math.round(v)}` : 'Off') }),
      buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value')),
    );
    lay(d, pic, row, mapList(x, commit, t, 'MIDI Shaper'));
    draw();
    return d;
  };
}

export default registerDevice({
  key: 'midiShaper',
  about: 'A MIDI effect that draws a shape over time and uses it to move other controls. It runs free, starts again with each note, or plays once per note. Map it to any parameter on the track, or send it to the instrument as a MIDI CC. The notes pass through.',
  kind: {
    code: 38, name: 'MIDI Shaper', role: 'midi', modulator: true, settings: (x) => midiShaperOf(x),
    // MidiShaperSettings::from_floats order: the Shaper's (on, sync, rate, beats, amount,
    // offset, point count, smooth, 16 points as x, y), then trigger and CC.
    layout: ['on', 'sync', 'rate', 'beats', 'amount', 'offset', 'count', 'smooth', ['trigger', SHAPER_TRIGGERS], 'cc'],
    params: [kp('rate', 'MIDI Shaper rate', 0.01, 40, 'Hz', true), kp('amount', 'MIDI Shaper amount', 0, 1), kp('offset', 'MIDI Shaper phase', 0, 1)],
    floats: (x, ctx, v) => [
      ...v.slice(0, 6), x.points.length, x.smooth, ...x.points.flatMap((p) => [p.x, p.y]),
      ...new Array(2 * (SHAPER_POINTS - x.points.length)).fill(0), v[8], v[9],
    ],
  },
  card,
  check: { card: 'midi-shaper' },
  presets: [
    ['Swell Per Note', { trigger: 'oneShot', sync: true, beats: 1, points: [{ x: 0, y: 0 }, { x: 1, y: 1 }] }],
    ['Filter Pluck', { trigger: 'oneShot', sync: true, beats: 0.25, points: [{ x: 0, y: 1 }, { x: 0.3, y: 0.3 }, { x: 1, y: 0 }] }],
    ['Bar Ramp', { trigger: 'free', sync: true, beats: 4, points: [{ x: 0, y: 0 }, { x: 1, y: 1 }] }],
    ['Mod Wheel Wobble', { trigger: 'retrigger', sync: true, beats: 0.5, cc: 1, points: [{ x: 0, y: 0 }, { x: 0.5, y: 1 }, { x: 1, y: 0 }] }],
    ['Gate Steps', { trigger: 'free', sync: true, beats: 1, points: [{ x: 0, y: 1 }, { x: 0.25, y: 1 }, { x: 0.26, y: 0 }, { x: 0.5, y: 0 }, { x: 0.51, y: 1 }, { x: 0.75, y: 1 }, { x: 0.76, y: 0 }, { x: 1, y: 0 }] }],
  ],
});
