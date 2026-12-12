// Tape (engine src/kinds/tape.rs, code 93): tape saturation ported from Airwindows "Tape" by
// Chris Johnson (MIT licence; see THIRD_PARTY.md): drive ("Slam") into the Spiral curve, the
// head bump, a soft clip; Ripple adds the output gain and the dry/wet mix. Its kind, card and
// factory presets (docs/devices.md), registered by one line in index.js.

import { registerDevice, kp, num, clamp } from './registry.js';

export const TAPE_FLOATS = 5;

// ---- Settings ----

export function tapeOf(x) {
  return {
    on: x?.on !== false,
    slam: clamp(num(x?.slam, 0), -12, 12),
    bump: clamp(num(x?.bump, 0.5), 0, 1),
    output: clamp(num(x?.output, 0), -24, 12),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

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
  key: 'tape',
  about: 'Tape saturation, ported from Airwindows Tape. Slam drives the sound into a gentle tape curve with a low-end head bump and a soft clip at the top. Output sets the level and Dry/Wet blends in the clean sound.',
  kind: {
    code: 93, name: 'Tape', role: 'audio', settings: (x) => tapeOf(x),
    // TapeSettings::from_floats order.
    layout: ['on', 'slam', 'bump', 'output', 'mix'],
    params: [kp('slam', 'Tape slam', -12, 12, 'dB'), kp('bump', 'Tape head bump', 0, 1), kp('output', 'Tape output', -24, 12, 'dB'), kp('mix', 'Tape dry/wet', 0, 1)],
  },
  card,
  check: { card: 'tape', heard: { output: -12 } },
  presets: [
    ['Gentle Glue', { slam: 2, bump: 0.3 }],
    ['Slammed', { slam: 9, bump: 0.6, output: -4 }],
    ['Low Bump', { bump: 1 }],
    ['Parallel Tape', { slam: 8, mix: 0.5 }],
  ],
});
