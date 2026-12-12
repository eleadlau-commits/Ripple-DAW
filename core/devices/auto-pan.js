// Auto Pan (engine src/kinds/auto_pan.rs, code 22): two LFOs move the left and right levels.
// The reference device module (docs/devices.md): everything the page knows of it is here, its
// kind (saved key, engine code, settings, the engine's float layout, automatable parameters),
// its card and its factory presets, registered by one line in core/devices/index.js.

import { registerDevice, kp, num, clamp, pick, LFO_SHAPES, lfoAt } from './registry.js';

// ---- Settings: the saved fields, each held to its range (off, at its defaults, when new) ----

export function autoPanOf(x) {
  return {
    on: !!x?.on,
    amount: clamp(num(x?.amount, 0.5), 0, 1),
    shape: pick(LFO_SHAPES, x?.shape, 'sine'),
    sync: x?.sync !== false,
    rate: clamp(num(x?.rate, 1), 0.01, 40),
    beats: clamp(num(x?.beats, 1), 1 / 32, 16),
    phase: clamp(num(x?.phase, 180), 0, 360),
    offset: clamp(num(x?.offset, 0), 0, 360),
    push: clamp(num(x?.push, 0), 0, 1),
    invert: !!x?.invert,
  };
}

// ---- Its picture as numbers (the engine's arithmetic, so the card shows what it will do) ----

// The wave pushed towards a square (auto_pan.rs pushed).
export function pushed(w, push) {
  if (push <= 0) return w;
  const k = 1 + 24 * push * push;
  return Math.tanh(k * w) / Math.tanh(k);
}
// One side's level for a wave value w and an amount, along the sine law (auto_pan.rs side_gain).
export const sideGain = (w, amount) => Math.sin((Math.PI / 2) * (1 - amount * 0.5 * (1 - w)));
// Both sides' levels at a phase (cycles) of the LFO.
export function autoPanGains(s, phase) {
  const base = phase + s.offset / 360;
  return [base, base + s.phase / 360].map((p) => {
    const w = pushed(lfoAt(s.shape, p), s.push);
    return sideGain(s.invert ? -w : w, s.amount);
  });
}

// ---- Its card ----

const pct = (v) => `${Math.round(v * 100)}%`;
const deg = (v) => `${Math.round(v)}°`;
const SHAPE_NAMES = { sine: 'Sine', triangle: 'Triangle', sawUp: 'Saw up', sawDown: 'Saw down', square: 'Square', random: 'Random' };

// The card: made once per devices panel from the panel's kit (app/web/lite/devices.js
// cardKit: h, device, fxKit, scope, grid, line, group, buttons, card, on, ...), then called
// with the device's settings, live(field, value) (heard at once) and commit(title, field,
// value) (one undo step).
function card({ device, fxKit, scope, grid, line, group, buttons, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Auto Pan', 'autopan', x.on, () => commit('Auto Pan on/off', 'on', !x.on));
    const pic = scope('autopan-wave', 200, 56);
    pic.title = 'The left (bright) and right (faint) levels over two cycles';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      const y = (v) => H - 3 - v * (H - 6);
      line(g, W, (fx) => autoPanGains(s, 2 * fx)[1], y, on(s, '#3b6c8f'), 1.5);
      line(g, W, (fx) => autoPanGains(s, 2 * fx)[0], y, on(s, '#5ee3a1'));
    };
    const { num: knob, choice, flag, rate } = fxKit(x, live, commit, 'Auto Pan', draw);
    const lfo = group('LFO',
      knob('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      rate('Rate', 'rate', 'beats', x.sync),
      choice('Shape', 'shape', LFO_SHAPES, SHAPE_NAMES, 'The LFO’s wave'),
      knob('Push', 'push', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value'), flag('Invert', 'invert', 'Turn the wave upside down')),
    );
    const stereo = group('Stereo',
      knob('Phase', 'phase', { min: 0, max: 360, step: 0.5, reset: 180, show: deg }),
      knob('Offset', 'offset', { min: 0, max: 360, step: 0.5, reset: 0, show: deg }),
    );
    lay(d, pic, lfo, stereo);
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'autoPan',
  about: 'Moves the sound between left and right with two LFOs, one for each side. Amount sets how deep it goes, and Sync puts the rate on the song’s beat. Phase sets how far apart the two sides move: at 0 both move together, which makes a tremolo. Push squares the wave off for a harder switch.',
  kind: {
    code: 22, name: 'Auto Pan', role: 'audio', settings: (x) => autoPanOf(x),
    // The engine's numbers, in AutoPanSettings::from_floats order ([field, list] sends a
    // choice as its index in the list).
    layout: ['on', 'amount', ['shape', LFO_SHAPES], 'sync', 'rate', 'beats', 'phase', 'offset', 'push', 'invert'],
    params: [kp('amount', 'Auto Pan amount', 0, 1), kp('rate', 'Auto Pan rate', 0.01, 40, 'Hz', true), kp('phase', 'Auto Pan phase', 0, 360, '°'), kp('offset', 'Auto Pan offset', 0, 360, '°'), kp('push', 'Auto Pan shape', 0, 1)],
  },
  card,
  // What scripts/check-lite.cjs looks for: its card's class, and settings that change the
  // level of a kick loop by more than 3 dB.
  check: { card: 'autopan', heard: { amount: 1, sync: false, rate: 0.01, offset: 270, phase: 0 } },
  // Factory presets: [name, settings over the defaults].
  presets: [
    ['Eighth Note Pan', { beats: 0.5, amount: 0.8 }],
    ['Slow Wide Pan', { sync: false, rate: 0.25, amount: 1 }],
    ['Tremolo Sixteenths', { beats: 0.25, phase: 0, shape: 'square', push: 0.3, amount: 0.7 }],
    ['Random Pan', { beats: 0.25, shape: 'random', amount: 0.6 }],
  ],
});
