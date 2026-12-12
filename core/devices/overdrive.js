// Overdrive (engine src/kinds/overdrive.rs, code 68): a pedal-style distortion. A band pass
// picks the part of the sound that breaks up (Freq and Width), Drive pushes it into a diode-like
// soft clipper, Tone opens or darkens it, Dynamics brings back the input's own rise and fall.
// Its kind, card and factory presets (docs/devices.md), registered by one line in index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Overdrive") for its
// controls; Yeh, Abel and Smith, DAFx-07 for the clipper. See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';
import { cardOf, drawCurve, pct, db, hz } from './kit6.js';

export function overdriveOf(x) {
  return {
    on: x?.on !== false,
    freq: clamp(num(x?.freq, 1000), 50, 20000),
    width: clamp(num(x?.width, 6), 0.5, 9),
    drive: clamp(num(x?.drive, 0.5), 0, 1),
    tone: clamp(num(x?.tone, 0.5), 0, 1),
    dynamics: clamp(num(x?.dynamics, 0.5), 0, 1),
    output: clamp(num(x?.output, 0), -36, 12),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

const clip = (v) => Math.tanh(v + 0.12) - Math.tanh(0.12);
// The level the make-up is matched at (overdrive.rs MAKEUP_REF).
export const MAKEUP_REF = 0.3;

// The make-up gain after the clipper (overdrive.rs makeup_gain): a peak of MAKEUP_REF comes back
// out at its own level, so Output 0 dB is about as loud as the dry sound at any drive.
export function overdriveMakeup(drive) {
  const g = 10 ** ((46 * clamp(drive, 0, 1)) / 20);
  return MAKEUP_REF / clip(g * MAKEUP_REF);
}

// The clipper's curve at the drive's gain (overdrive.rs clip and drive_gain; tanh for its
// fast_tanh), its make-up included: what comes out for -1..1 in.
export function overdriveCurve(drive, u) {
  const g = 10 ** ((46 * clamp(drive, 0, 1)) / 20);
  return clip(u * g) * overdriveMakeup(drive);
}

function card(kit) {
  return cardOf(kit, 'Overdrive', 'overdrive', (x, k) => [
    kit.group('Band', k.num('Freq', 'freq', { min: 50, max: 20000, step: 0.02, reset: 1000, show: hz, log: true }),
      k.num('Width', 'width', { min: 0.5, max: 9, step: 0.01, reset: 6, show: (v) => `${v.toFixed(1)} oct` })),
    kit.group('Drive', k.num('Drive', 'drive', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      k.num('Tone', 'tone', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      k.num('Dynamics', 'dynamics', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      k.num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct })),
  ], {
    title: 'What comes out (up) for what goes in (across), at this drive',
    // Its shape, scaled to fill the picture (the make-up keeps the level).
    draw: (c, s, kt) => {
      const top = Math.max(Math.abs(overdriveCurve(s.drive, 1)), Math.abs(overdriveCurve(s.drive, -1)));
      drawCurve(c, kt, (fx) => 0.5 + (0.48 * overdriveCurve(s.drive, 2 * fx - 1)) / top, kt.on(s, '#ff7a45'), true);
    },
  });
}

export default registerDevice({
  key: 'overdrive',
  about: 'A pedal-style distortion. A band pass picks the part of the sound that breaks up (Freq and Width), and Drive pushes it into a soft clipper. Tone opens or darkens it, and Dynamics brings back the rise and fall of what you played.',
  kind: {
    code: 68, name: 'Overdrive', role: 'audio', settings: (x) => overdriveOf(x),
    // OverdriveSettings::from_floats order.
    layout: ['on', 'freq', 'width', 'drive', 'tone', 'dynamics', 'output', 'mix'],
    params: [
      kp('freq', 'Overdrive freq', 50, 20000, 'Hz', true), kp('width', 'Overdrive width', 0.5, 9), kp('drive', 'Overdrive drive', 0, 1),
      kp('tone', 'Overdrive tone', 0, 1), kp('dynamics', 'Overdrive dynamics', 0, 1), kp('mix', 'Overdrive dry/wet', 0, 1),
    ],
  },
  card,
  check: { card: 'overdrive', heard: { drive: 1, output: -24 } },
  presets: [
    ['Screamer', { freq: 900, width: 3, drive: 0.6, tone: 0.55, dynamics: 0.3 }],
    ['Bass Grit', { freq: 300, width: 5, drive: 0.4, tone: 0.35, mix: 0.6 }],
    ['Fuzzy Lead', { drive: 1, dynamics: 0, tone: 0.7, output: -6 }],
    ['Edge of Breakup', { drive: 0.25, dynamics: 0.9 }],
    ['Telephone Crunch', { freq: 1800, width: 1, drive: 0.7 }],
  ],
});
