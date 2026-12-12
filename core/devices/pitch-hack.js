// Pitch Hack (engine src/kinds/pitch_hack.rs, code 73): a delay whose echoes are cut into grains,
// each transposed, sometimes jumped by an interval (Random) and sometimes played backwards
// (Reverse). Its kind, card and factory presets (docs/devices.md), registered by one line in
// index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Pitch Hack", Creative
// Extensions); Roads, *Microsound*, ch. 5. See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';
import { cardOf, timeKnob, pct, st } from './kit6.js';

export function pitchHackOf(x) {
  return {
    on: x?.on !== false,
    sync: x?.sync !== false,
    beats: clamp(num(x?.beats, 0.5), 1 / 32, 4),
    ms: clamp(num(x?.ms, 250), 10, 2000),
    transpose: clamp(num(x?.transpose, 0), -36, 36),
    interval: clamp(num(x?.interval, 12), -24, 24),
    random: clamp(num(x?.random, 0), 0, 1),
    reverse: clamp(num(x?.reverse, 0), 0, 1),
    feedback: clamp(num(x?.feedback, 0.3), 0, 0.95),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
  };
}

function card(kit) {
  return cardOf(kit, 'Pitch Hack', 'pitch-hack', (x, k, { live, commit }) => [
    kit.group('Delay', timeKnob(kit, k.num, x, live, commit, 'Pitch Hack', 'Time', 'beats', 'ms', x.sync, 10, 2000),
      kit.buttons(k.flag('Sync', 'sync', 'A note value of the song’s tempo')),
      k.num('Feedback', 'feedback', { min: 0, max: 0.95, step: 0.005, reset: 0.3, show: pct }),
      k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct })),
    kit.group('Pitch', k.num('Transpose', 'transpose', { min: -36, max: 36, step: 0.05, reset: 0, show: st }),
      k.num('Interval', 'interval', { min: -24, max: 24, step: 0.05, reset: 12, show: st }),
      k.num('Random', 'random', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      k.num('Reverse', 'reverse', { min: 0, max: 1, step: 0.005, reset: 0, show: pct })),
  ]);
}

export default registerDevice({
  key: 'pitchHack',
  about: 'A delay whose echoes are cut into grains and transposed. Random sometimes jumps an echo by an interval, and Reverse sometimes plays one backwards. Feedback turns a single note into a rising or falling trail.',
  kind: {
    code: 73, name: 'Pitch Hack', role: 'audio', settings: (x) => pitchHackOf(x),
    // PitchHackSettings::from_floats order.
    layout: ['on', 'sync', 'beats', 'ms', 'transpose', 'interval', 'random', 'reverse', 'feedback', 'mix'],
    params: [
      kp('transpose', 'Pitch Hack transpose', -36, 36, 'st'), kp('interval', 'Pitch Hack interval', -24, 24, 'st'), kp('random', 'Pitch Hack random', 0, 1),
      kp('reverse', 'Pitch Hack reverse', 0, 1), kp('feedback', 'Pitch Hack feedback', 0, 0.95), kp('mix', 'Pitch Hack dry/wet', 0, 1),
    ],
  },
  card,
  check: { card: 'pitch-hack', heard: { mix: 1, sync: false, ms: 2000 } },
  presets: [
    ['Octave Scatter', { random: 0.5, interval: 12, feedback: 0.5 }],
    ['Backwards Echo', { reverse: 1, beats: 0.75 }],
    ['Fifth Climb', { transpose: 7, feedback: 0.6 }],
    ['Glitch Grains', { sync: true, beats: 0.125, random: 0.7, reverse: 0.4, interval: -12 }],
  ],
});
