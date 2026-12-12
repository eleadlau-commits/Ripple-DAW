// CV Shaper (engine src/kinds/cv_shaper.rs, code 115): a drawn shape (the Shaper modulator's
// breakpoints) sent to an interface output as a control voltage, `offset + level × shape`
// (bipolar or not). It runs free (on the song's beat when synced), starts again at each note the
// track plays (Retrigger) or plays once per note and holds its end (One Shot): a multi-stage
// envelope for a modular voice. Its value drives its mappings as the Shaper's does. As Max for
// Live's CV Shaper (CV Tools, studied through Ableton's public pages only).
//
//   cvShaper { the Shaper's fields (sync, rate, beats, amount, offset, smooth, points, maps),
//     trigger, level (V), cvOffset (V), bipolar, out }
import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { shaperOf, shaperAt, MOD_BEATS, SHAPER_POINTS } from '../sound4.js';
import { channelOf, channelPick, volts, pct, desktopNote, reading, boardSlot, lay, rateKnob } from './cv-card.js';

export const CV_TRIGGERS = ['free', 'retrigger', 'oneShot'];
const TRIGGER_NAMES = { free: 'Free', retrigger: 'Retrigger', oneShot: 'One Shot' };

export function cvShaperOf(x) {
  return {
    ...shaperOf(x), on: x?.on !== false,
    trigger: pick(CV_TRIGGERS, x?.trigger, 'free'),
    level: clamp(num(x?.level, 5), 0, 10), cvOffset: clamp(num(x?.cvOffset, 0), -10, 10),
    bipolar: !!x?.bipolar, out: channelOf(x?.out),
  };
}

// Its volts at `phase` (0..1) of the shape (cv_shaper.rs shaper_volts, without smoothing).
export function cvShaperVolts(s, phase) {
  const p = s.trigger === 'oneShot' ? phase : (((phase + s.offset) % 1) + 1) % 1;
  const y = clamp(0.5 + s.amount * (shaperAt(s.points, p) - 0.5), 0, 1);
  return s.cvOffset + s.level * (s.bipolar ? 2 * y - 1 : y);
}

function card(kit) {
  return (x, live, commit, t) => {
    const d = kit.device('CV Shaper', 'cv-shaper', x.on, () => commit('CV Shaper on/off', 'on', !x.on));
    const pic = kit.scope('cv-shaper-edit', 220, 72);
    pic.title = 'Its shape: click to add a point, drag to move one, double-click to take one away';
    let pts = x.points;
    const draw = (s = x, list = pts) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height, r = devicePixelRatio;
      kit.grid(g, W, H, false);
      const y = (v) => H - 4 * r - v * (H - 8 * r);
      kit.line(g, W, (fx) => shaperAt(list, fx), y, s.on ? '#ffb547' : '#5b6070');
      g.fillStyle = s.on ? '#e8eaf0' : '#5b6070';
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
    pic.onpointerup = () => { if (drag < 0) return; drag = -1; commit('CV Shaper shape', 'points', pts); };
    pic.ondblclick = (e) => {
      e.stopPropagation();
      const i = hit(at(e));
      if (i >= 0 && pts.length > 2) commit('CV Shaper shape', 'points', pts.filter((_, j) => j !== i));
    };
    const { num: knob, choice, flag } = kit.fxKit(x, live, commit, 'CV Shaper', (s) => draw(s));
    const shape = kit.group('Shape',
      choice('Trigger', 'trigger', CV_TRIGGERS, TRIGGER_NAMES, 'Free: runs on its own; Retrigger: starts again at each note; One Shot: plays once per note and holds its end'),
      rateKnob(kit, knob, x, live, commit, 'CV Shaper', MOD_BEATS),
      knob('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      knob('Phase', 'offset', { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${Math.round(v * 360)}°` }),
      knob('Smooth', 'smooth', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      kit.buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value'), flag('Bipolar', 'bipolar', 'The shape’s middle is the offset')));
    const out = kit.group('CV',
      knob('Level', 'level', { min: 0, max: 10, step: 0.01, reset: 5, show: volts }),
      knob('Offset', 'cvOffset', { min: -10, max: 10, step: 0.01, reset: 0, show: volts }),
      channelPick(kit, 'Out', 'out', x.out, 'Out', (v) => commit('CV Shaper out', 'out', v)),
      reading(kit, boardSlot(x.id), (w) => volts(w[0])));
    lay(kit, d, pic, shape, out, desktopNote(kit), kit.mapList(x, commit, t, 'CV Shaper'));
    draw();
    return d;
  };
}

export default registerDevice({
  key: 'cvShaper',
  about: 'A shape you draw, sent to an interface output as a control voltage. It runs free, starts again with each note, or plays once per note and holds its end, which makes a multi-stage envelope for a modular voice. Desktop app only.',
  kind: {
    code: 115, name: 'CV Shaper', role: 'audio', modulator: true, settings: (x) => cvShaperOf(x),
    // CvShaperSettings::from_floats order: the Shaper's (on, sync, rate, beats, amount, offset,
    // point count, smooth, 16 points as x, y), then trigger, level, offset, bipolar, out and
    // the board slot.
    layout: ['on', 'sync', 'rate', 'beats', 'amount', 'offset', 'count', 'smooth', ['trigger', CV_TRIGGERS], 'level', 'cvOffset', 'bipolar', 'out'],
    params: [kp('rate', 'CV Shaper rate', 0.01, 40, 'Hz', true), kp('amount', 'CV Shaper amount', 0, 1), kp('offset', 'CV Shaper phase', 0, 1), kp('smooth', 'CV Shaper smooth', 0, 1)],
    floats: (d, _ctx, v) => [
      ...v.slice(0, 6), d.points.length, d.smooth, ...d.points.flatMap((p) => [p.x, p.y]),
      ...new Array(2 * (SHAPER_POINTS - d.points.length)).fill(0), ...v.slice(8), boardSlot(d.id),
    ],
  },
  card,
  check: { card: 'cv-shaper' },
  presets: [
    ['AD Envelope', { trigger: 'oneShot', sync: false, rate: 2, points: [{ x: 0, y: 0 }, { x: 0.05, y: 1 }, { x: 1, y: 0 }], out: 3 }],
    ['Bar Ramp', { trigger: 'free', sync: true, beats: 4, points: [{ x: 0, y: 0 }, { x: 1, y: 1 }], out: 3 }],
    ['Stepped Sequence', { trigger: 'free', sync: true, beats: 4, points: [{ x: 0, y: 0 }, { x: 0.25, y: 0 }, { x: 0.251, y: 0.5 }, { x: 0.5, y: 0.5 }, { x: 0.501, y: 0.25 }, { x: 0.75, y: 0.25 }, { x: 0.751, y: 1 }, { x: 1, y: 1 }], out: 3 }],
    ['Swell Per Note', { trigger: 'retrigger', sync: true, beats: 1, points: [{ x: 0, y: 0 }, { x: 1, y: 1 }], out: 3 }],
  ],
});
