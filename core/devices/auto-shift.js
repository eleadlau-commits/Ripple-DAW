// Auto Shift (engine src/kinds/auto_shift.rs, code 90): pitch correction. It follows the pitch
// of a voice or a lead line (YIN), finds the nearest note of a scale and moves the sound there,
// at once (the hard, stepped effect) or over a retune time; Amount sets how much, Transpose and
// Fine move the result, Vibrato adds its own. Shifting is Shifter's pitch engine. MIDI (M22)
// aims it at the notes held on another track (the track's MIDI From) instead of the scale;
// Formant moves the voice's resonances and Keep holds them where they were as the pitch
// moves (linear prediction). Its kind, card and factory presets (docs/devices.md), registered
// by one line in index.js.
//
// Sources (published; no code copied): A. de Cheveigné and H. Kawahara, "YIN, a fundamental
// frequency estimator for speech and music", JASA 111(4), 2002; Verhelst and Roelands, WSOLA,
// ICASSP 1993; Makhoul, "Linear prediction: a tutorial review", Proc. IEEE 63(4), 1975 (the
// formants). See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp, pick } from './registry.js';

// In the engine's order (auto_shift.rs SCALES), with each scale's notes from the root.
export const AUTO_SHIFT_SCALES = ['chromatic', 'major', 'minor', 'harmonicMinor', 'melodicMinor', 'dorian', 'phrygian', 'lydian', 'mixolydian', 'majorPentatonic', 'minorPentatonic', 'blues'];
export const SCALE_STEPS = {
  chromatic: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], major: [0, 2, 4, 5, 7, 9, 11], minor: [0, 2, 3, 5, 7, 8, 10],
  harmonicMinor: [0, 2, 3, 5, 7, 8, 11], melodicMinor: [0, 2, 3, 5, 7, 9, 11], dorian: [0, 2, 3, 5, 7, 9, 10],
  phrygian: [0, 1, 3, 5, 7, 8, 10], lydian: [0, 2, 4, 6, 7, 9, 11], mixolydian: [0, 2, 4, 5, 7, 9, 10],
  majorPentatonic: [0, 2, 4, 7, 9], minorPentatonic: [0, 3, 5, 7, 10], blues: [0, 3, 5, 6, 7, 10],
};
const SCALE_NAMES = {
  chromatic: 'Chromatic', major: 'Major', minor: 'Minor', harmonicMinor: 'Harmonic Minor', melodicMinor: 'Melodic Minor',
  dorian: 'Dorian', phrygian: 'Phrygian', lydian: 'Lydian', mixolydian: 'Mixolydian', majorPentatonic: 'Major Pentatonic',
  minorPentatonic: 'Minor Pentatonic', blues: 'Blues',
};
const NOTES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];

// ---- Settings ----

export function autoShiftOf(x) {
  const low = clamp(num(x?.low, 70), 50, 500);
  return {
    on: x?.on !== false,
    root: clamp(Math.round(num(x?.root, 0)), 0, 11),
    scale: pick(AUTO_SHIFT_SCALES, x?.scale, 'chromatic'),
    retune: clamp(num(x?.retune, 20), 0, 500),
    amount: clamp(num(x?.amount, 1), 0, 1),
    semis: clamp(Math.round(num(x?.semis, 0)), -12, 12),
    cents: clamp(num(x?.cents, 0), -50, 50),
    vibrato: clamp(num(x?.vibrato, 0), 0, 1),
    vibratoRate: clamp(num(x?.vibratoRate, 5.5), 0.5, 12),
    low,
    high: clamp(num(x?.high, 1000), low * 1.5, 1500),
    mix: clamp(num(x?.mix, 1), 0, 1),
    midi: !!x?.midi,
    formant: clamp(num(x?.formant, 0), -12, 12),
    keep: !!x?.keep,
  };
}

// ---- Its picture as numbers ----

// The scale note nearest `note` (fractional MIDI; a tie goes down), as auto_shift.rs
// nearest_in_scale.
export function nearestInScale(note, root, scale) {
  const steps = SCALE_STEPS[scale] || SCALE_STEPS.chromatic;
  const centre = Math.round(note);
  let best = centre, gap = Infinity;
  for (let d = -6; d <= 6; d++) {
    const p = centre + d;
    if (!steps.includes((((p - root) % 12) + 12) % 12)) continue;
    const g = Math.abs(p - note);
    if (g < gap - 1e-6) { gap = g; best = p; }
  }
  return best;
}

// ---- Its card ----

const pct = (v) => `${Math.round(v * 100)}%`;
const ms = (v) => (v <= 0 ? 'Instant' : `${Math.round(v)} ms`);
const hz = (f) => `${Math.round(f)} Hz`;

function card({ h, device, fxKit, scope, group, buttons, card: lay, param, on, midiFromSelect }) {
  return (x, live, commit, t) => {
    const d = device('Auto Shift', 'auto-shift', x.on, () => commit('Auto Shift on/off', 'on', !x.on));
    const pic = scope('auto-shift-keys', 168, 40);
    pic.title = 'The notes it corrects to (lit), the root marked';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height, r = devicePixelRatio;
      g.clearRect(0, 0, W, H);
      const w = W / 12;
      const steps = SCALE_STEPS[s.scale];
      for (let k = 0; k < 12; k++) {
        const inScale = steps.includes((k - s.root + 12) % 12);
        const black = [1, 3, 6, 8, 10].includes(k);
        g.fillStyle = inScale ? on(s, '#9b8cff') : black ? '#1b1e26' : '#2a2f3a';
        g.fillRect(k * w + r, black ? 2 * r : 2 * r, w - 2 * r, H - 4 * r);
        if (k === s.root) { g.fillStyle = '#e8eaf0'; g.fillRect(k * w + w / 2 - 2 * r, H - 8 * r, 4 * r, 4 * r); }
      }
    };
    const { num: knob, flag } = fxKit(x, live, commit, 'Auto Shift', draw);
    const scaleBox = h('label', 'param');
    scaleBox.append(h('small', null, 'Scale'));
    const sel = h('select');
    sel.dataset.autoShiftScale = '';
    for (const s of AUTO_SHIFT_SCALES) { const o = h('option', '', SCALE_NAMES[s]); o.value = s; o.selected = s === x.scale; sel.append(o); }
    sel.onpointerdown = (e) => e.stopPropagation();
    sel.onkeydown = (e) => e.stopPropagation();
    sel.onchange = () => { commit('Auto Shift scale', 'scale', sel.value); sel.blur(); };
    scaleBox.append(sel);
    const tune = group('Scale',
      param('Root', { get: () => x.root, set: (v) => { live('root', Math.round(v)); draw({ ...x, root: Math.round(v) }); }, commit: (v) => commit('Auto Shift root', 'root', Math.round(v)), field: 'root', min: 0, max: 11, step: 0.05, reset: 0, show: (v) => NOTES[Math.round(v)] }),
      scaleBox,
      knob('Retune', 'retune', { min: 0, max: 500, step: 1, reset: 20, show: ms }),
      knob('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
    );
    const pitch = group('Pitch',
      knob('Transpose', 'semis', { min: -12, max: 12, step: 0.05, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v)} st` }),
      knob('Fine', 'cents', { min: -50, max: 50, step: 0.1, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v)} ct` }),
      knob('Vibrato', 'vibrato', { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${v.toFixed(2)} st` }),
      knob('Rate', 'vibratoRate', { min: 0.5, max: 12, step: 0.01, reset: 5.5, show: (v) => `${v.toFixed(1)} Hz` }),
      knob('Low', 'low', { min: 50, max: 500, step: 0.02, reset: 70, show: hz, log: true }),
      knob('High', 'high', { min: 75, max: 1500, step: 0.02, reset: 1000, show: hz, log: true }),
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
    );
    const voice = group('Voice',
      knob('Formant', 'formant', { min: -12, max: 12, step: 0.05, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} st` }),
      buttons(flag('Keep', 'keep', 'Keep the voice’s formants where they were as the pitch moves (no chipmunk)'),
        flag('MIDI', 'midi', 'Follow the notes held on another track (pick it in Notes from) instead of the scale')),
      x.midi ? midiFromSelect?.(t) : null,
    );
    lay(d, pic, tune, pitch, voice);
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'autoShift',
  about: 'Pitch correction for voices and lead lines. It follows the pitch, finds the nearest note of a scale and moves the sound there, at once for the hard stepped effect or over a retune time. It can follow the notes held on another track instead of a scale, and Formant keeps the voice’s character when it moves.',
  kind: {
    code: 90, name: 'Auto Shift', role: 'audio', settings: (x) => autoShiftOf(x),
    // AutoShiftSettings::from_floats order; the scale goes as its index.
    layout: ['on', 'root', ['scale', AUTO_SHIFT_SCALES], 'retune', 'amount', 'semis', 'cents', 'vibrato', 'vibratoRate', 'low', 'high', 'mix', 'midi', 'formant', 'keep'],
    params: [
      kp('amount', 'Auto Shift amount', 0, 1), kp('retune', 'Auto Shift retune', 0, 500, 'ms'), kp('semis', 'Auto Shift transpose', -12, 12, 'st'),
      kp('vibrato', 'Auto Shift vibrato', 0, 1, 'st'), kp('mix', 'Auto Shift dry/wet', 0, 1), kp('formant', 'Auto Shift formant', -12, 12, 'st'),
    ],
  },
  card,
  check: { card: 'auto-shift' },
  presets: [
    ['Hard Tune', { retune: 0, scale: 'major' }],
    ['Natural Correction', { retune: 80, amount: 0.8, scale: 'chromatic' }],
    ['Minor Robot', { retune: 0, scale: 'minorPentatonic', root: 9 }],
    ['Octave Down Voice', { semis: -12, amount: 0.5 }],
    ['Wide Vibrato', { retune: 40, vibrato: 0.5, vibratoRate: 5 }],
    ['Natural Octave Down', { semis: -12, keep: true }],
    ['Played Harmony', { midi: true, retune: 0 }],
  ],
});
