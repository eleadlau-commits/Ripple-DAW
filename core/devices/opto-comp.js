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

import { registerDevice, kp, num, clamp } from './registry.js';
import { gainReduction, drawTransfer, fmtDb as db, fmtPct as pct } from './classic-math.js';

// ---- Settings ----

export function optoCompOf(x) {
  return {
    on: x?.on !== false,
    reduction: clamp(num(x?.reduction, 0), 0, 100),
    gain: clamp(num(x?.gain, 0), 0, 40),
    limit: !!x?.limit,
    emphasis: clamp(num(x?.emphasis, 0), 0, 1),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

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
  key: 'optoComp',
  about: 'A smooth, warm leveller of the optical tube kind, for vocals, bass and guitar. Peak Reduction sets how much it works and Gain makes up the level through a tube stage; Compress or Limit picks the curve. Its release is fast, then slow, and grows longer the longer it works. Emphasis makes it react more to the upper mids.',
  kind: {
    code: 125, name: 'Opto Compressor', role: 'audio', settings: (x) => optoCompOf(x),
    // OptoSettings::from_floats order.
    layout: ['on', 'reduction', 'gain', 'limit', 'emphasis', 'mix'],
    params: [
      kp('reduction', 'Opto peak reduction', 0, 100), kp('gain', 'Opto gain', 0, 40, 'dB'),
      kp('emphasis', 'Opto emphasis', 0, 1), kp('mix', 'Opto dry/wet', 0, 1),
    ],
  },
  card,
  check: { card: 'opto-comp', heard: { reduction: 100, limit: true } },
  presets: [
    ['Smooth Vocal', { reduction: 55, gain: 8 }],
    ['Bass Leveller', { reduction: 65, gain: 10 }],
    ['Guitar Sustain', { reduction: 70, gain: 12 }],
    ['Clean Guitar Even', { reduction: 40, gain: 5, emphasis: 0.3 }],
    ['Gentle Mix', { reduction: 30, gain: 3, mix: 0.7 }],
    ['De-Essy Limit', { reduction: 60, gain: 9, limit: true, emphasis: 0.8 }],
    ['Squeezed Room', { reduction: 90, gain: 18, limit: true }],
  ],
});
