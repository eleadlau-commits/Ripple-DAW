// Opto Compressor (engine src/kinds/opto_comp.rs, code 125): a smooth, program-dependent
// leveller of the optical kind, of Ripple's own design: Peak Reduction and Gain, Compress or
// Limit, a release that is fast then slow and lengthens the longer it has worked, an Emphasis
// that makes the detector hear the upper mids louder, and a dry/wet mix. M25: its makeup goes
// through a tube stage that adds a little second harmonic (opto_comp.rs opto_tube). One of the five
// Classic dynamics and EQ devices (these model no named product). Its kind, card and factory
// presets (docs/devices.md).
//
// Sources (published; no code copied): Giannoulis, Massberg and Reiss (JAES 2012); Reiss and
// McPherson, Audio Effects, ch. 6. See THIRD_PARTY.md.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf } from './generated/optoComp.js';
import { gainReduction, drawTransfer, fmtDb as db, fmtPct as pct } from './classic-math.js';

// ---- Settings ----

export const optoCompOf = settingsOf;

// ---- Its picture as numbers (opto_comp.rs) ----

export const optoThreshold = (r) => 6 - 0.48 * clamp(r, 0, 100);
export const optoCurve = (xDb, s) => (s.limit ? gainReduction(xDb, optoThreshold(s.reduction), 12, 4) : gainReduction(xDb, optoThreshold(s.reduction), 3, 12));

// ---- Its card ----

function card(kit) {
  const { device, fxKit, scope, group, buttons, card: lay, on } = kit;
  return (x, live, commit) => {
    const d = device('Opto Compressor', 'opto-comp', x.on, () => commit('Opto Compressor on/off', 'on', !x.on));
    const pic = scope('opto-comp-curve', 96, 72);
    pic.title = 'Out (up) for in (across), -60..0 dB, with the gain';
    const draw = (s) => drawTransfer(kit, pic, (v) => optoCurve(v, s) + s.gain, on(s, '#9fe08a'));
    const { num: knob, flag } = fxKit(x, live, commit, 'Opto Compressor', draw);
    const main = group('Opto Compressor',
      knob('Peak Reduction', 'reduction', { min: 0, max: 100, step: 0.25, reset: 0, show: (v) => `${Math.round(v)}` }),
      knob('Gain', 'gain', { min: 0, max: 40, step: 0.1, reset: 0, show: db }),
      buttons(flag('Limit', 'limit', 'Limit (about 12:1) rather than compress (about 3:1)')),
    );
    const more = group('Detector',
      knob('Emphasis', 'emphasis', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
    );
    lay(d, pic, main, more);
    draw(x);
    return d;
  };
}

export default registerDevice({
  ...generated,
  card,
});
