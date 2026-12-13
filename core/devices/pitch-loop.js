// PitchLoop89 (engine src/kinds/pitch_loop.rs, code 76): two pitch-shifting delays, left and
// right, after the classic digital delays that could transpose their loop. Each voice has its
// own time, pitch and feedback; Cross feeds each into the other, Flutter wobbles the tape,
// Lo-Fi darkens and crushes, Freeze holds the loop. Its kind, card and factory presets
// (docs/devices.md), registered by one line in index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("PitchLoop89",
// Creative Extensions); Zölzer (ed.), *DAFX*, ch. 6 (delay-line pitch shifting). See
// THIRD_PARTY.md.

import { registerDevice, clamp } from './registry.js';
import generated, { settingsOf } from './generated/pitchLoop89.js';
import { cardOf, timeKnob, pct, ms, st } from './kit6.js';

export const pitchLoopOf = settingsOf;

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
  ...generated,
  card,
});
