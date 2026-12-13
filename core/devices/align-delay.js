// Align Delay (engine src/kinds/align_delay.rs, code 70): delays the left and right apart, in
// milliseconds, samples or as a distance (metres or feet, the speed of sound following the
// temperature), to line up sources that arrive at different times. Its kind, card and factory
// presets (docs/devices.md), registered by one line in index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Align Delay"); the
// speed of sound in dry air, 331.3 √(1 + T/273.15) m/s. See THIRD_PARTY.md.

import { registerDevice } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/alignDelay.js';
import { cardOf } from './kit6.js';

export const ALIGN_MODES = LISTS.mode;
const MODE_NAMES = { time: 'Time', samples: 'Samples', distance: 'Distance' };
const FEET = 0.3048;

export const alignDelayOf = settingsOf;

// The speed of sound (m/s) and each side's delay in frames (align_delay.rs frames).
export const soundSpeed = (c) => 331.3 * Math.sqrt(Math.max(0, 1 + c / 273.15));
export function alignFrames(s) {
  const f = (side) => {
    if (s.mode === 'samples') return s[`${side}Samples`];
    if (s.mode === 'distance') return (s[`${side}Dist`] / soundSpeed(s.celsius)) * 48000;
    return s[`${side}Ms`] * 48;
  };
  const l = Math.min(48000, f('left'));
  return [l, s.link ? l : Math.min(48000, f('right'))];
}

function card(kit) {
  return cardOf(kit, 'Align Delay', 'align-delay', (x, k, { commit }) => {
    const side = (label, s) => {
      const key = `${s}${x.mode === 'time' ? 'Ms' : x.mode === 'samples' ? 'Samples' : 'Dist'}`;
      if (x.mode === 'time') return k.num(label, key, { min: 0, max: 1000, step: 0.01, reset: 0, show: (v) => `${v.toFixed(2)} ms` });
      if (x.mode === 'samples') return k.num(label, key, { min: 0, max: 48000, step: 1, reset: 0, show: (v) => `${Math.round(v)} smp` });
      return k.num(label, key, { min: 0, max: 300, step: 0.005, reset: 0, show: (v) => (x.feet ? `${(v / FEET).toFixed(2)} ft` : `${v.toFixed(2)} m`) });
    };
    const [l, r] = alignFrames(x);
    const info = kit.h('small', 'dev-note', `L ${(l / 48).toFixed(2)} ms · R ${(r / 48).toFixed(2)} ms`);
    return [
      kit.group('Mode', k.choice('Mode', 'mode', ALIGN_MODES, MODE_NAMES, 'Delay by time, by samples, or by a distance at the air’s temperature'),
        kit.buttons(k.flag('Link', 'link', 'The right side follows the left'), ...(x.mode === 'distance' ? [k.flag('Feet', 'feet', 'Show distances in feet')] : []))),
      kit.group('Delay', side('Left', 'left'), x.link ? null : side('Right', 'right'),
        x.mode === 'distance' ? k.num('Temp', 'celsius', { min: -20, max: 50, step: 0.1, reset: 20, show: (v) => `${v.toFixed(1)} °C` }) : null, info),
    ];
  });
}

export default registerDevice({
  ...generated,
  card,
});
