// PitchLoop89 (engine src/kinds/pitch_loop.rs, code 76): two pitch-shifting delays, left and
// right, after the classic digital delays that could transpose their loop. Each voice has its
// own time, pitch and feedback; Cross feeds each into the other, Flutter wobbles the tape,
// Lo-Fi darkens and crushes, Freeze holds the loop. Its kind, card and factory presets
// (docs/devices.md), registered by one line in index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("PitchLoop89",
// Creative Extensions); Zölzer (ed.), *DAFX*, ch. 6 (delay-line pitch shifting). See
// THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';
import { cardOf, timeKnob, pct, ms, st } from './kit6.js';

export function pitchLoopOf(x) {
  const beats = (v, d) => clamp(num(v, d), 1 / 32, 4);
  const time = (v, d) => clamp(num(v, d), 5, 2000);
  const pitch = (v, d) => clamp(num(v, d), -24, 24);
  const fb = (v, d) => clamp(num(v, d), 0, 0.98);
  return {
    on: x?.on !== false,
    sync: x?.sync !== false,
    beatsL: beats(x?.beatsL, 0.5),
    beatsR: beats(x?.beatsR, 0.75),
    msL: time(x?.msL, 250),
    msR: time(x?.msR, 375),
    pitchL: pitch(x?.pitchL, 12),
    pitchR: pitch(x?.pitchR, 7),
    feedbackL: fb(x?.feedbackL, 0.4),
    feedbackR: fb(x?.feedbackR, 0.4),
    cross: clamp(num(x?.cross, 0), 0, 0.9),
    flutter: clamp(num(x?.flutter, 0.1), 0, 1),
    lofi: clamp(num(x?.lofi, 0), 0, 1),
    freeze: !!x?.freeze,
    window: clamp(num(x?.window, 60), 20, 200),
    mix: clamp(num(x?.mix, 0.4), 0, 1),
  };
}

// The read speed for `semis` (pitch_loop.rs ratio).
export const loopRatio = (semis) => 2 ** (clamp(semis, -24, 24) / 12);

function card(kit) {
  return cardOf(kit, 'PitchLoop89', 'pitch-loop', (x, k, { live, commit }) => {
    const voice = (side, name) => kit.group(name,
      timeKnob(kit, k.num, x, live, commit, 'PitchLoop89', 'Time', `beats${side}`, `ms${side}`, x.sync, 5, 2000, side === 'L' ? 0.5 : 0.75),
      k.num('Pitch', `pitch${side}`, { min: -24, max: 24, step: 0.05, reset: side === 'L' ? 12 : 7, show: st }),
      k.num('Feedback', `feedback${side}`, { min: 0, max: 0.98, step: 0.005, reset: 0.4, show: pct }));
    return [
      voice('L', 'Left'),
      voice('R', 'Right'),
      kit.group('Character', k.num('Cross', 'cross', { min: 0, max: 0.9, step: 0.005, reset: 0, show: pct }),
        k.num('Flutter', 'flutter', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
        k.num('Lo-Fi', 'lofi', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        k.num('Window', 'window', { min: 20, max: 200, step: 0.02, reset: 60, show: ms, log: true }),
        k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
        kit.buttons(k.flag('Sync', 'sync', 'Note values of the song’s tempo'), k.flag('Freeze', 'freeze', 'Hold the loop as it is'))),
    ];
  });
}

export default registerDevice({
  key: 'pitchLoop89',
  about: 'Two pitch-shifting delays, one left and one right, after the early digital delays that could transpose their loop. Each voice has its own time, pitch and feedback. Cross feeds each into the other, Flutter wobbles the time, Lo-Fi darkens and crushes, and Freeze holds the loop.',
  kind: {
    code: 76, name: 'PitchLoop89', role: 'audio', settings: (x) => pitchLoopOf(x),
    // LoopSettings::from_floats order.
    layout: ['on', 'sync', 'beatsL', 'beatsR', 'msL', 'msR', 'pitchL', 'pitchR', 'feedbackL', 'feedbackR', 'cross', 'flutter', 'lofi', 'freeze', 'window', 'mix'],
    params: [
      kp('pitchL', 'PitchLoop89 left pitch', -24, 24, 'st'), kp('pitchR', 'PitchLoop89 right pitch', -24, 24, 'st'),
      kp('feedbackL', 'PitchLoop89 left feedback', 0, 0.98), kp('feedbackR', 'PitchLoop89 right feedback', 0, 0.98),
      kp('cross', 'PitchLoop89 cross', 0, 0.9), kp('flutter', 'PitchLoop89 flutter', 0, 1), kp('lofi', 'PitchLoop89 lo-fi', 0, 1), kp('mix', 'PitchLoop89 dry/wet', 0, 1),
    ],
  },
  card,
  check: { card: 'pitch-loop', heard: { mix: 1, msL: 2000, msR: 2000, sync: false } },
  presets: [
    ['Octave Cascade', { pitchL: 12, pitchR: 12, feedbackL: 0.6, feedbackR: 0.6 }],
    ['Falling Fifths', { pitchL: -7, pitchR: -5, feedbackL: 0.55, feedbackR: 0.5, cross: 0.3 }],
    ['Warped Tape', { pitchL: 0.3, pitchR: -0.3, flutter: 0.6, lofi: 0.5 }],
    ['Shimmer Loop', { pitchL: 12, pitchR: 19, feedbackL: 0.7, feedbackR: 0.7, mix: 0.3 }],
  ],
});
