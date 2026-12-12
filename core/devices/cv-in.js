// CV In (engine src/kinds/cv_in.rs, code 117): a control voltage from an interface input moves
// Ripple's parameters. Scaled, offset and smoothed, it is read across a range (0..range, or
// ±range when bipolar) as a modulator's value, which its mappings carry to any parameter on the
// track. The sound passes on untouched. As Max for Live's CV In (CV Tools, studied through
// Ableton's public pages only).
//
//   cvIn { input (1.., 0 none), gain (-2..2), offset (V), smooth (ms), bipolar, range (V), maps }
import { registerDevice, kp, num, clamp } from './registry.js';
import { modMapsOf } from '../sound4.js';
import { channelOf, channelPick, volts, ms, desktopNote, reading, boardSlot, lay } from './cv-card.js';

export function cvInOf(x) {
  return {
    on: x?.on !== false, input: channelOf(x?.input),
    gain: clamp(num(x?.gain, 1), -2, 2), offset: clamp(num(x?.offset, 0), -10, 10),
    smooth: clamp(num(x?.smooth, 0), 0, 2000), bipolar: !!x?.bipolar, range: clamp(num(x?.range, 5), 0.1, 10),
    maps: modMapsOf(x?.maps),
  };
}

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
      reading(kit, boardSlot(x.id), (w) => `${volts(w[0])} · ${Math.round(cvInValue(x, w[0]) * 100)}%`));
    lay(kit, d, main, desktopNote(kit, 'It hears a DC-coupled interface’s input in the desktop app; here it holds its offset.'), kit.mapList(x, commit, t, 'CV In'));
    return d;
  };
}

export default registerDevice({
  key: 'cvIn',
  about: 'Reads a control voltage from an interface input and uses it to move Ripple’s controls. Scale, offset and smoothing shape it, and its mappings carry it to any parameter on the track. The sound passes on untouched. Desktop app only.',
  kind: {
    code: 117, name: 'CV In', role: 'audio', modulator: true, settings: (x) => cvInOf(x),
    // CvInSettings::from_floats order; the board slot last.
    layout: ['on', 'input', 'gain', 'offset', 'smooth', 'bipolar', 'range'],
    params: [kp('gain', 'CV In gain', -2, 2), kp('offset', 'CV In offset', -10, 10, 'V'), kp('smooth', 'CV In smooth', 0, 2000, 'ms'), kp('range', 'CV In range', 0.1, 10, 'V')],
    floats: (d, _ctx, v) => [...v, boardSlot(d.id)],
  },
  card,
  check: { card: 'cv-in' },
  presets: [
    ['Unipolar 0 to 5 V', { input: 1, range: 5 }],
    ['Bipolar ±5 V', { input: 1, range: 5, bipolar: true }],
    ['Smoothed 0 to 10 V', { input: 1, range: 10, smooth: 50 }],
  ],
});
