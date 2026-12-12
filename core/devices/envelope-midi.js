// Envelope MIDI (engine src/kinds/envelope_midi.rs, MIDI code 45): a MIDI modulator with an
// ADSR envelope that the notes start and let go. Its value moves the parameters it is mapped to
// and can send a CC; Velocity scales it by how hard a note is played, Retrigger starts it again
// at each new note (else only from silence). The notes pass through. Its kind, card and factory
// presets (docs/devices.md), registered by one line in index.js.
//
// Sources: the "Envelope MIDI" section of Ableton's public Live 12 manual (no code).

import { registerDevice, kp, num, clamp } from './registry.js';
import { modMapsOf } from '../sound4.js';
import { cardOf, pct, ms, ccName } from './kit6.js';

export function envelopeMidiOf(x) {
  return {
    on: x?.on !== false,
    attack: clamp(num(x?.attack, 10), 0, 20000),
    decay: clamp(num(x?.decay, 300), 1, 20000),
    sustain: clamp(num(x?.sustain, 0.5), 0, 1),
    release: clamp(num(x?.release, 400), 1, 20000),
    velocity: clamp(num(x?.velocity, 0), 0, 1),
    retrigger: x?.retrigger !== false,
    cc: Math.round(clamp(num(x?.cc, 0), 0, 127)),
    maps: modMapsOf(x?.maps),
  };
}

// The envelope at `t` ms after a note starts, held for `hold` ms (envelope_midi.rs's Adsr: a
// straight attack, then decay and release falling as exponentials, to within 1% over their time: e^-4.6).
export function envelopeAt(s, t, hold) {
  const stage = (u) => {
    if (u < s.attack) return s.attack > 0 ? u / s.attack : 1;
    return s.sustain + (1 - s.sustain) * Math.exp((-4.6 * (u - s.attack)) / s.decay);
  };
  if (t <= hold) return stage(t);
  return stage(hold) * Math.exp((-4.6 * (t - hold)) / s.release);
}

function card(kit) {
  const time = { min: 0, max: 20000, step: 0.03, show: ms, log: true };
  return cardOf(kit, 'Envelope MIDI', 'envelope-midi', (x, k, { commit, t }) => [
    kit.group('Envelope', k.num('Attack', 'attack', { ...time, min: 0.1, reset: 10 }),
      k.num('Decay', 'decay', { ...time, min: 1, reset: 300 }),
      k.num('Sustain', 'sustain', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      k.num('Release', 'release', { ...time, min: 1, reset: 400 }),
      k.num('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('CC', 'cc', { min: 0, max: 127, step: 0.1, reset: 0, show: ccName }),
      kit.buttons(k.flag('Retrigger', 'retrigger', 'Start again at each new note, not only from silence'))),
    kit.mapList(x, commit, t, 'Envelope MIDI'),
  ], {
    title: 'Its shape for a note held half the picture',
    draw: (c, s, kt) => {
      const g = c.getContext('2d');
      const W = c.width, H = c.height, r = devicePixelRatio;
      const total = 2 * (s.attack + s.decay) + s.release;
      const hold = s.attack + s.decay;
      kt.grid(g, W, H, false);
      kt.line(g, W, (fx) => envelopeAt(s, fx * total, hold), (v) => H - 3 * r - v * (H - 6 * r), kt.on(s, '#5fe0a8'));
    },
  });
}

export default registerDevice({
  key: 'envelopeMidi',
  about: 'An ADSR envelope that the notes start and release, used to move other controls. Map it to any parameter on the track, or send it as a CC. Velocity scales it by how hard a note is played, and Retrigger starts it again on every note. The notes pass through.',
  kind: {
    code: 45, name: 'Envelope MIDI', role: 'midi', modulator: true, settings: (x) => envelopeMidiOf(x),
    // EnvSettings::from_floats order.
    layout: ['on', 'attack', 'decay', 'sustain', 'release', 'velocity', 'retrigger', 'cc'],
    params: [
      kp('attack', 'Envelope MIDI attack', 0, 20000, 'ms', true), kp('decay', 'Envelope MIDI decay', 1, 20000, 'ms', true),
      kp('sustain', 'Envelope MIDI sustain', 0, 1), kp('release', 'Envelope MIDI release', 1, 20000, 'ms', true),
    ],
  },
  card,
  check: { card: 'envelope-midi' },
  presets: [
    ['Pluck', { attack: 1, decay: 200, sustain: 0, release: 150 }],
    ['Swell', { attack: 800, decay: 500, sustain: 1, release: 1200 }],
    ['Velocity Pluck', { attack: 1, decay: 350, sustain: 0.1, velocity: 1 }],
    ['Slow Fade', { attack: 2000, sustain: 1, release: 4000 }],
  ],
});
