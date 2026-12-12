// Expression Control (engine src/kinds/expression_control.rs, MIDI code 44): a MIDI modulator
// that turns what you play (Velocity, Mod Wheel, Pitch Bend, Pressure, Key, a Random value per
// note, Slide, Expression or Sustain) into a value, shaped by a curve and held within Min and
// Max, that moves the parameters it is mapped to and can send a CC. The notes pass through. Its
// kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "Expression Control" section of Ableton's public Live 12 manual (no code).

import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { modMapsOf } from '../sound4.js';
import { cardOf, drawCurve, pct, ms, ccName, signed } from './kit6.js';

export const EXPRESSION_SOURCES = ['velocity', 'modwheel', 'bend', 'pressure', 'key', 'random', 'slide', 'expression', 'sustain'];
const SOURCE_NAMES = {
  velocity: 'Velocity', modwheel: 'Mod Wheel', bend: 'Pitch Bend', pressure: 'Pressure', key: 'Key',
  random: 'Random', slide: 'Slide', expression: 'Expression', sustain: 'Sustain',
};

export function expressionControlOf(x) {
  return {
    on: x?.on !== false,
    source: pick(EXPRESSION_SOURCES, x?.source, 'velocity'),
    curve: clamp(num(x?.curve, 0), -1, 1),
    min: clamp(num(x?.min, 0), 0, 1),
    max: clamp(num(x?.max, 1), 0, 1),
    smooth: clamp(num(x?.smooth, 20), 0, 2000),
    cc: Math.round(clamp(num(x?.cc, 0), 0, 127)),
    maps: modMapsOf(x?.maps),
  };
}

// A source's 0..1 shaped by `curve` and held to min..max (expression_control.rs shape).
export function expressionShape(v, curve, min, max) {
  const y = clamp(v, 0, 1) ** (2 ** (-2 * clamp(curve, -1, 1)));
  return min + (max - min) * y;
}

function card(kit) {
  return cardOf(kit, 'Expression Control', 'expression-control', (x, k, { commit, t }) => [
    kit.group('Expression', k.choice('Source', 'source', EXPRESSION_SOURCES, SOURCE_NAMES, 'What it follows'),
      k.num('Curve', 'curve', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      k.num('Min', 'min', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('Max', 'max', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      k.num('Smooth', 'smooth', { min: 0, max: 2000, step: 0.03, reset: 20, show: ms }),
      k.num('CC', 'cc', { min: 0, max: 127, step: 0.1, reset: 0, show: ccName })),
    kit.mapList(x, commit, t, 'Expression Control'),
  ], {
    title: 'What it sends (up) for its source (across)',
    draw: (c, s, kt) => drawCurve(c, kt, (fx) => expressionShape(fx, s.curve, s.min, s.max), kt.on(s, '#5fe0a8')),
  });
}

export default registerDevice({
  key: 'expressionControl',
  about: 'Turns what you play into a value that moves other controls: velocity, mod wheel, pitch bend, pressure, the key, a random value per note, slide, expression or sustain. A curve shapes it and Min and Max hold it in range. It can also send a CC; the notes pass through.',
  kind: {
    code: 44, name: 'Expression Control', role: 'midi', modulator: true, settings: (x) => expressionControlOf(x),
    // ExprSettings::from_floats order.
    layout: ['on', ['source', EXPRESSION_SOURCES], 'curve', 'min', 'max', 'smooth', 'cc'],
    params: [kp('curve', 'Expression Control curve', -1, 1), kp('min', 'Expression Control min', 0, 1), kp('max', 'Expression Control max', 0, 1)],
  },
  card,
  check: { card: 'expression-control' },
  presets: [
    ['Velocity to Brightness', { source: 'velocity', curve: 0.3 }],
    ['Mod Wheel Soft', { source: 'modwheel', curve: -0.4, smooth: 60 }],
    ['Random Per Note', { source: 'random', min: 0.2, max: 0.8 }],
    ['Key Tracking', { source: 'key' }],
  ],
});
