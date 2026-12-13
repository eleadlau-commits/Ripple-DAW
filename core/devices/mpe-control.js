// MPE Control (engine src/kinds/mpe_control.rs, MIDI code 43): reshapes each note's own
// expression (MPE pressure, slide and bend) on its way to the instrument: a curve and a range
// for pressure and for slide, a scale for bend. It is also a modulator: the Source dimension of
// the latest note moves the parameters it is mapped to and can send a CC. Its kind, card and
// factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "MPE Control" section of Ableton's public Live 12 manual (no code).

import { registerDevice } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/mpeControl.js';
import { modMapsOf } from '../sound4.js';
import { cardOf, drawCurve, pct, ms, ccName, signed } from './kit6.js';
import { expressionShape } from './expression-control.js';

export const MPE_SOURCES = LISTS.source;
const SOURCE_NAMES = { pressure: 'Pressure', slide: 'Slide', bend: 'Bend' };

// The manifest's fields, and the modulator's mappings (the page's own list).
export const mpeControlOf = (x) => ({ ...settingsOf(x), maps: modMapsOf(x?.maps) });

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
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => mpeControlOf(x),
  },
  card,
});
