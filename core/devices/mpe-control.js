// MPE Control (engine src/kinds/mpe_control.rs, MIDI code 43): reshapes each note's own
// expression (MPE pressure, slide and bend) on its way to the instrument: a curve and a range
// for pressure and for slide, a scale for bend. It is also a modulator: the Source dimension of
// the latest note moves the parameters it is mapped to and can send a CC. Its kind, card and
// factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "MPE Control" section of Ableton's public Live 12 manual (no code).

import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { modMapsOf } from '../sound4.js';
import { cardOf, drawCurve, pct, ms, ccName, signed } from './kit6.js';
import { expressionShape } from './expression-control.js';

export const MPE_SOURCES = ['pressure', 'slide', 'bend'];
const SOURCE_NAMES = { pressure: 'Pressure', slide: 'Slide', bend: 'Bend' };

export function mpeControlOf(x) {
  const unit = (v, d) => clamp(num(v, d), 0, 1);
  return {
    on: x?.on !== false,
    pressCurve: clamp(num(x?.pressCurve, 0), -1, 1),
    pressMin: unit(x?.pressMin, 0),
    pressMax: unit(x?.pressMax, 1),
    slideCurve: clamp(num(x?.slideCurve, 0), -1, 1),
    slideMin: unit(x?.slideMin, 0),
    slideMax: unit(x?.slideMax, 1),
    bend: clamp(num(x?.bend, 1), -2, 2),
    source: pick(MPE_SOURCES, x?.source, 'slide'),
    smooth: clamp(num(x?.smooth, 10), 0, 2000),
    cc: Math.round(clamp(num(x?.cc, 0), 0, 127)),
    maps: modMapsOf(x?.maps),
  };
}

function card(kit) {
  return cardOf(kit, 'MPE Control', 'mpe-control', (x, k, { commit, t }) => [
    kit.group('Pressure', k.num('Curve', 'pressCurve', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      k.num('Min', 'pressMin', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('Max', 'pressMax', { min: 0, max: 1, step: 0.005, reset: 1, show: pct })),
    kit.group('Slide', k.num('Curve', 'slideCurve', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      k.num('Min', 'slideMin', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('Max', 'slideMax', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      k.num('Bend', 'bend', { min: -2, max: 2, step: 0.005, reset: 1, show: (v) => `×${v.toFixed(2)}` })),
    kit.group('Modulator', k.choice('Source', 'source', MPE_SOURCES, SOURCE_NAMES, 'Which of the latest note’s expression moves what it is mapped to'),
      k.num('Smooth', 'smooth', { min: 0, max: 2000, step: 0.03, reset: 10, show: ms }),
      k.num('CC', 'cc', { min: 0, max: 127, step: 0.1, reset: 0, show: ccName })),
    kit.mapList(x, commit, t, 'MPE Control'),
  ], {
    title: 'Pressure (solid) and slide (faint) out for in',
    draw: (c, s, kt) => {
      drawCurve(c, kt, (fx) => expressionShape(fx, s.pressCurve, s.pressMin, s.pressMax), kt.on(s, '#5fe0a8'));
      const H = c.height, r = devicePixelRatio;
      kt.line(c.getContext('2d'), c.width, (fx) => expressionShape(fx, s.slideCurve, s.slideMin, s.slideMax), (v) => H - 3 * r - v * (H - 6 * r), kt.on(s, '#3b6f5c'), 1.5);
    },
  });
}

export default registerDevice({
  key: 'mpeControl',
  about: 'Reshapes each note’s own expression on its way to the instrument: a curve and a range for MPE pressure and slide, and a scale for each note’s bend. It is also a modulator: the latest note’s expression can move mapped controls or send a CC.',
  kind: {
    code: 43, name: 'MPE Control', role: 'midi', modulator: true, settings: (x) => mpeControlOf(x),
    // MpeSettings::from_floats order.
    layout: ['on', 'pressCurve', 'pressMin', 'pressMax', 'slideCurve', 'slideMin', 'slideMax', 'bend', ['source', MPE_SOURCES], 'smooth', 'cc'],
    params: [
      kp('pressCurve', 'MPE Control pressure curve', -1, 1), kp('pressMin', 'MPE Control pressure min', 0, 1), kp('pressMax', 'MPE Control pressure max', 0, 1),
      kp('slideCurve', 'MPE Control slide curve', -1, 1), kp('slideMin', 'MPE Control slide min', 0, 1), kp('slideMax', 'MPE Control slide max', 0, 1),
      kp('bend', 'MPE Control bend', -2, 2),
    ],
  },
  card,
  check: { card: 'mpe-control' },
  presets: [
    ['Gentle Pressure', { pressCurve: -0.5 }],
    ['Slide Half Range', { slideMin: 0.25, slideMax: 0.75 }],
    ['No Bend', { bend: 0 }],
    ['Inverted Slide', { slideMin: 1, slideMax: 0 }],
  ],
});
