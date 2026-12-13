// CV Utility (engine src/kinds/cv_utility.rs, code 113): two control voltages, A and B, each
// from an interface input (or none: its offset alone, a level to automate), scaled and offset,
// then combined (Mix, Add, Multiply, Min, Max, A − B), slewed (Rise, Fall) and quantised to
// semitones if asked; A's result goes to Out A, B alone to Out B, and the result is also a
// modulator's value (±5 V across its mappings). As Max for Live's CV Utility (CV Tools, studied
// through Ableton's public pages only). Card pieces: cv-card.js.
//
//   cvUtility { inA, inB (input 1.., 0 none), gainA, gainB (-2..2), offsetA, offsetB (V),
//     mode, mix (0..1), rise, fall (ms), outA, outB (output 1.., 0 none), quantize, maps }
import { registerDevice, num } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/cvUtility.js';
import { channelPick, volts, ms, pct, desktopNote, reading, boardSlot, lay, VOLTS_FULL_SCALE } from './cv-card.js';
import { modMapsOf } from '../sound4.js';

export const CV_MODES = LISTS.mode;
const MODE_NAMES = { mix: 'Mix', add: 'A + B', multiply: 'A × B', min: 'Min', max: 'Max', difference: 'A − B' };

// The manifest's fields, and the modulator's mappings (the page's own list).
export const cvUtilityOf = (x) => ({ ...settingsOf(x), maps: modMapsOf(x?.maps) });

// A and B (volts) combined (cv_utility.rs combine), and quantised (quantize_volts).
export function cvCombine(mode, mix, a, b) {
  switch (mode) {
    case 'add': return a + b;
    case 'multiply': return (a * b) / VOLTS_FULL_SCALE;
    case 'min': return Math.min(a, b);
    case 'max': return Math.max(a, b);
    case 'difference': return a - b;
    default: return a + (b - a) * mix;
  }
}
export const quantizeVolts = (v) => Math.round(v * 12) / 12;

function card(kit) {
  return (x, live, commit, t) => {
    const d = kit.device('CV Utility', 'cv-utility', x.on, () => commit('CV Utility on/off', 'on', !x.on));
    const { num: knob, choice, flag } = kit.fxKit(x, live, commit, 'CV Utility');
    const gain = { min: -2, max: 2, step: 0.005, reset: 1, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%` };
    const off = (r) => ({ min: -10, max: 10, step: 0.01, reset: r, show: volts });
    const chan = (label, f, word) => channelPick(kit, label, f, x[f], word, (v) => commit(`CV Utility ${label}`, f, v));
    const slot = boardSlot(x);
    const now = reading(kit, slot, (w) => `A ${volts(w[0])} · B ${volts(w[1])}`);
    const a = kit.group('A', chan('In', 'inA', 'In'), knob('Gain', 'gainA', gain), knob('Offset', 'offsetA', off(0)));
    const b = kit.group('B', chan('In', 'inB', 'In'), knob('Gain', 'gainB', gain), knob('Offset', 'offsetB', off(0)));
    const mix = kit.group('Combine',
      choice('Mode', 'mode', CV_MODES, MODE_NAMES, 'How A and B make Out A'),
      x.mode === 'mix' ? knob('Mix', 'mix', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }) : null,
      knob('Rise', 'rise', { min: 0, max: 5000, step: 0.03, reset: 0, show: ms, log: true }),
      knob('Fall', 'fall', { min: 0, max: 5000, step: 0.03, reset: 0, show: ms, log: true }),
      kit.buttons(flag('Quantize', 'quantize', 'To the nearest semitone at 1 V an octave')));
    const outs = kit.group('Out', chan('Out A', 'outA', 'Out'), chan('Out B', 'outB', 'Out'), now);
    lay(kit, d, a, b, mix, outs, desktopNote(kit), kit.mapList(x, commit, t, 'CV Utility'));
    return d;
  };
}

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => cvUtilityOf(x),
    floats: (d, _ctx, v) => [...v, boardSlot(d)],
  },
  card,
});
