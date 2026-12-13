// Tape (engine src/kinds/tape.rs, code 93): tape saturation ported from Airwindows "Tape" by
// Chris Johnson (MIT licence; see THIRD_PARTY.md): drive ("Slam") into the Spiral curve, the
// head bump, a soft clip; Ripple adds the output gain and the dry/wet mix. Its kind, card and
// factory presets (docs/devices.md), registered by one line in index.js.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf } from './generated/tape.js';

export const TAPE_FLOATS = 5;

// ---- Settings ----

export const tapeOf = settingsOf;

// ---- Its picture as numbers ----

// Tape's Spiral curve with the drive (tape.rs spiral, after Airwindows Tape).
export function tapeCurve(slam, x) {
  const u = clamp(x * 10 ** (slam / 20), -1.2533141373155, 1.2533141373155);
  const a = Math.abs(u);
  return a === 0 ? 0 : Math.sin(u * a) / a;
}

// ---- Its card ----

const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const pct = (v) => `${Math.round(v * 100)}%`;

function card({ device, fxKit, scope, grid, line, group, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Tape', 'tape', x.on, () => commit('Tape on/off', 'on', !x.on));
    const pic = scope('tape-curve', 120, 72);
    pic.title = 'The tape’s saturation (Airwindows’ Spiral) at this drive';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      line(g, W, (fx) => tapeCurve(s.slam, 2 * fx - 1), (v) => H / 2 - v * (H / 2 - 3), on(s, '#d9a066'));
    };
    const { num: knob } = fxKit(x, live, commit, 'Tape', draw);
    const main = group('Tape',
      knob('Slam', 'slam', { min: -12, max: 12, step: 0.1, reset: 0, show: db }),
      knob('Bump', 'bump', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      knob('Output', 'output', { min: -24, max: 12, step: 0.1, reset: 0, show: db }),
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
    );
    lay(d, pic, main);
    draw(x);
    return d;
  };
}

export default registerDevice({
  ...generated,
  card,
});
