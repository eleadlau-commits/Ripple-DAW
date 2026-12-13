// CV In (engine src/kinds/cv_in.rs, code 117): a control voltage from an interface input moves
// Ripple's parameters. Scaled, offset and smoothed, it is read across a range (0..range, or
// ±range when bipolar) as a modulator's value, which its mappings carry to any parameter on the
// track. The sound passes on untouched. As Max for Live's CV In (CV Tools, studied through
// Ableton's public pages only).
//
//   cvIn { input (1.., 0 none), gain (-2..2), offset (V), smooth (ms), bipolar, range (V), maps }
import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf } from './generated/cvIn.js';
import { modMapsOf } from '../sound4.js';
import { channelPick, volts, ms, desktopNote, reading, boardSlot, lay } from './cv-card.js';

// The manifest's fields, and the modulator's mappings (the page's own list).
export const cvInOf = (x) => ({ ...settingsOf(x), maps: modMapsOf(x?.maps) });

// The value 0..1 a voltage stands for (cv_in.rs in_value).
export function cvInValue(s, v) {
  return clamp(s.bipolar ? 0.5 + (0.5 * v) / s.range : v / s.range, 0, 1);
}

function card(kit) {
  return (x, live, commit, t) => {
    const d = kit.device('CV In', 'cv-in', x.on, () => commit('CV In on/off', 'on', !x.on));
    const { num: knob, flag } = kit.fxKit(x, live, commit, 'CV In');
    const main = kit.group('In',
      channelPick(kit, 'Input', 'input', x.input, 'In', (v) => commit('CV In input', 'input', v)),
      knob('Gain', 'gain', { min: -2, max: 2, step: 0.005, reset: 1, show: (v) => `${Math.round(v * 100)}%` }),
      knob('Offset', 'offset', { min: -10, max: 10, step: 0.01, reset: 0, show: volts }),
      knob('Smooth', 'smooth', { min: 0, max: 2000, step: 0.03, reset: 0, show: ms, log: true }),
      knob('Range', 'range', { min: 0.1, max: 10, step: 0.01, reset: 5, show: volts }),
      kit.buttons(flag('Bipolar', 'bipolar', '±Range across the mappings, 0 V in the middle')),
      reading(kit, boardSlot(x), (w) => `${volts(w[0])} · ${Math.round(cvInValue(x, w[0]) * 100)}%`));
    lay(kit, d, main, desktopNote(kit, 'It hears a DC-coupled interface’s input in the desktop app; here it holds its offset.'), kit.mapList(x, commit, t, 'CV In'));
    return d;
  };
}

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => cvInOf(x),
    floats: (d, _ctx, v) => [...v, boardSlot(d)],
  },
  card,
});
