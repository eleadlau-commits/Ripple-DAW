// CC Control (engine src/kinds/cc_control.rs, MIDI code 40): sends MIDI controller values to the
// instrument from knobs that can be automated: Mod Wheel, Pitch Bend, Pressure, Expression,
// Sustain, and eight controllers of your choosing. It sends a value only when it changes. Its
// kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "CC Control" section of Ableton's public Live 12 manual (no code).

import { registerDevice, kp, num, clamp } from './registry.js';
import { cardOf, pct, signed, ccName } from './kit6.js';

export const CC_SLOTS = 8;

export function ccControlOf(x) {
  const out = {
    on: x?.on !== false,
    modwheel: clamp(num(x?.modwheel, 0), 0, 1),
    bend: clamp(num(x?.bend, 0), -1, 1),
    pressure: clamp(num(x?.pressure, 0), 0, 1),
    expression: clamp(num(x?.expression, 1), 0, 1),
    sustain: !!x?.sustain,
  };
  for (let i = 0; i < CC_SLOTS; i += 1) {
    out[`cc${i}`] = Math.round(clamp(num(x?.[`cc${i}`], 0), 0, 127));
    out[`value${i}`] = clamp(num(x?.[`value${i}`], 0), 0, 1);
  }
  return out;
}

// The 0..127 a value is sent as.
export const ccValue = (v) => Math.round(clamp(v, 0, 1) * 127);

function card(kit) {
  return cardOf(kit, 'CC Control', 'cc-control', (x, k) => [
    kit.group('Controllers', k.num('Mod Wheel', 'modwheel', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('Pitch Bend', 'bend', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      k.num('Pressure', 'pressure', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('Expression', 'expression', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      kit.buttons(k.flag('Sustain', 'sustain', 'Hold the sustain pedal down (CC 64)'))),
    kit.group('Custom', ...Array.from({ length: CC_SLOTS }, (_, i) => [
      k.num(`CC ${i + 1}`, `cc${i}`, { min: 0, max: 127, step: 0.1, reset: 0, show: ccName }),
      k.num('Value', `value${i}`, { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${ccValue(v)}` }),
    ]).flat()),
  ]);
}

const LAYOUT = ['on', 'modwheel', 'bend', 'pressure', 'expression', 'sustain'];
for (let i = 0; i < CC_SLOTS; i += 1) LAYOUT.push(`cc${i}`, `value${i}`);

export default registerDevice({
  key: 'ccControl',
  about: 'Sends MIDI controller values to the instrument from knobs you can automate: Mod Wheel, Pitch Bend, Pressure, Expression, Sustain and eight controllers of your choosing. It sends a value only when it changes.',
  kind: {
    code: 40, name: 'CC Control', role: 'midi', settings: (x) => ccControlOf(x),
    // CcSettings::from_floats order: the five, then eight (controller, value).
    layout: LAYOUT,
    params: [
      kp('modwheel', 'CC Control mod wheel', 0, 1), kp('bend', 'CC Control pitch bend', -1, 1), kp('pressure', 'CC Control pressure', 0, 1),
      kp('expression', 'CC Control expression', 0, 1),
      ...Array.from({ length: CC_SLOTS }, (_, i) => kp(`value${i}`, `CC Control custom ${i + 1}`, 0, 1)),
    ],
  },
  card,
  check: { card: 'cc-control' },
  presets: [
    ['Mod Wheel Half', { modwheel: 0.5 }],
    ['Brightness and Resonance', { cc0: 74, value0: 0.7, cc1: 71, value1: 0.3 }],
    ['Sustain Down', { sustain: true }],
  ],
});
