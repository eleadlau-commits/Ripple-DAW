// FET Compressor (engine src/kinds/fet_comp.rs, code 124): a fast, aggressive peak compressor
// of the field-effect-transistor kind, of Ripple's own design: input drives into a fixed
// threshold, output sets the level, attack 20 µs to 0.8 ms, a program-dependent release,
// ratios 4 to 20 and Crush (a steep curve that overshoots), a little colour and a dry/wet mix.
// One of the five Classic dynamics and EQ devices (these model no named product). Its kind,
// card and factory presets (docs/devices.md).
//
// Sources (published; no code copied): Giannoulis, Massberg and Reiss, "Digital dynamic range
// compressor design" (JAES 2012); Reiss and McPherson, Audio Effects, ch. 6. See THIRD_PARTY.md.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/fetComp.js';
import { gainReduction, drawTransfer, fmtDb as db, fmtPct as pct, fmtMs as ms } from './classic-math.js';

// fet_comp.rs RATIOS (sent as their index), THRESHOLD_DB.
export const FET_RATIOS = LISTS.ratio;
const RATIO_VALUES = [4, 8, 12, 20, 30];
export const FET_THRESHOLD = -18;

// ---- Settings ----

export const fetCompOf = settingsOf;

// ---- Its picture as numbers (fet_comp.rs) ----

export const fetAttackMs = (a) => 0.02 * 40 ** clamp(a, 0, 1);
export const fetReleaseMs = (r) => 50 * 22 ** clamp(r, 0, 1);
// The gain change for a level going into the cell (fet_curve).
export function fetCurve(xDb, ratio) {
  const i = Math.max(0, FET_RATIOS.indexOf(ratio));
  const gr = gainReduction(xDb, FET_THRESHOLD, RATIO_VALUES[i], 4);
  return ratio === 'crush' ? 1.2 * gr : gr;
}

// ---- Its card ----

const RATIO_NAMES = { 4: '4:1', 8: '8:1', 12: '12:1', 20: '20:1', crush: 'Crush' };

function card(kit) {
  const { device, fxKit, scope, group, card: lay, on } = kit;
  return (x, live, commit) => {
    const d = device('FET Compressor', 'fet-comp', x.on, () => commit('FET Compressor on/off', 'on', !x.on));
    const pic = scope('fet-comp-curve', 96, 72);
    pic.title = 'Out (up) for in (across), -60..0 dB, the input gain included';
    const draw = (s) => drawTransfer(kit, pic, (v) => fetCurve(v + s.input, s.ratio) + s.input + s.output, on(s, '#ff8f6b'));
    const { num: knob, choice } = fxKit(x, live, commit, 'FET Compressor', draw);
    const main = group('FET Compressor',
      knob('Input', 'input', { min: -24, max: 36, step: 0.1, reset: 0, show: db }),
      knob('Output', 'output', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
      choice('Ratio', 'ratio', FET_RATIOS, RATIO_NAMES, 'How hard it holds peaks; Crush overshoots for an aggressive, breathing sound'),
    );
    const time = group('Time',
      knob('Attack', 'attack', { min: 0, max: 1, step: 0.005, reset: 0.3, show: (v) => ms(fetAttackMs(v)) }),
      knob('Release', 'release', { min: 0, max: 1, step: 0.005, reset: 0.4, show: (v) => ms(fetReleaseMs(v)) }),
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
    );
    lay(d, pic, main, time);
    draw(x);
    return d;
  };
}

export default registerDevice({
  ...generated,
  card,
});
