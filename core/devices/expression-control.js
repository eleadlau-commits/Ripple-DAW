// Expression Control (engine src/kinds/expression_control.rs, MIDI code 44): a MIDI modulator
// that turns what you play (Velocity, Mod Wheel, Pitch Bend, Pressure, Key, a Random value per
// note, Slide, Expression or Sustain) into a value, shaped by a curve and held within Min and
// Max, that moves the parameters it is mapped to and can send a CC. The notes pass through. Its
// kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "Expression Control" section of Ableton's public Live 12 manual (no code).

import { registerDevice, clamp } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/expressionControl.js';
import { modMapsOf } from '../sound4.js';
import { cardOf, drawCurve, pct, ms, ccName, signed } from './kit6.js';

export const EXPRESSION_SOURCES = LISTS.source;
const SOURCE_NAMES = {
  velocity: 'Velocity', modwheel: 'Mod Wheel', bend: 'Pitch Bend', pressure: 'Pressure', key: 'Key',
  random: 'Random', slide: 'Slide', expression: 'Expression', sustain: 'Sustain',
};

// The manifest's fields, and the modulator's mappings (the page's own list).
export const expressionControlOf = (x) => ({ ...settingsOf(x), maps: modMapsOf(x?.maps) });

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
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => expressionControlOf(x),
  },
  card,
});
