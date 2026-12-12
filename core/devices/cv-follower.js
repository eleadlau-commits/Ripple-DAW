// CV Envelope Follower (engine src/kinds/cv_follower.rs, code 116): how loud the track is,
// followed every frame (rise and fall, as the Envelope Follower modulator), sent to an interface
// output as `offset + level × envelope`. The sound passes on untouched; its value also drives
// its mappings. As Max for Live's CV Envelope Follower (CV Tools, studied through Ableton's
// public pages only).
//
//   cvEnvFollower { the Envelope Follower's fields (gain dB, rise, fall ms, amount, invert,
//     maps), level (V), cvOffset (V), out }
import { registerDevice, kp, num, clamp } from './registry.js';
import { envFollowerOf } from '../sound4.js';
import { channelOf, channelPick, volts, ms, pct, desktopNote, reading, boardSlot, lay } from './cv-card.js';

export function cvFollowerOf(x) {
  return {
    ...envFollowerOf(x), on: x?.on !== false,
    level: clamp(num(x?.level, 5), 0, 10), cvOffset: clamp(num(x?.cvOffset, 0), -10, 10), out: channelOf(x?.out),
  };
}

// The voltage for a level heard (linear, before its gain; cv_follower.rs).
export function cvFollowerVolts(s, level) {
  const x = clamp(level * 10 ** (s.gain / 20), 0, 1) * s.amount;
  return s.cvOffset + s.level * (s.invert ? 1 - x : x);
}

function card(kit) {
  return (x, live, commit, t) => {
    const d = kit.device('CV Envelope Follower', 'cv-follower', x.on, () => commit('CV Envelope Follower on/off', 'on', !x.on));
    const { num: knob, flag } = kit.fxKit(x, live, commit, 'CV Envelope Follower');
    const follow = kit.group('Follow',
      knob('Gain', 'gain', { min: -24, max: 24, step: 0.1, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB` }),
      knob('Rise', 'rise', { min: 0.1, max: 1000, step: 0.03, reset: 10, show: ms, log: true }),
      knob('Fall', 'fall', { min: 1, max: 5000, step: 0.03, reset: 200, show: ms, log: true }),
      knob('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      kit.buttons(flag('Invert', 'invert', 'Louder moves the voltage down from the top')));
    const out = kit.group('CV',
      knob('Level', 'level', { min: 0, max: 10, step: 0.01, reset: 5, show: volts }),
      knob('Offset', 'cvOffset', { min: -10, max: 10, step: 0.01, reset: 0, show: volts }),
      channelPick(kit, 'Out', 'out', x.out, 'Out', (v) => commit('CV Envelope Follower out', 'out', v)),
      reading(kit, boardSlot(x.id), (w) => volts(w[0])));
    lay(kit, d, follow, out, desktopNote(kit), kit.mapList(x, commit, t, 'CV Envelope Follower'));
    return d;
  };
}

export default registerDevice({
  key: 'cvEnvFollower',
  about: 'Follows how loud the track is and sends it to an interface output as a control voltage. Rise and Fall set how quickly it follows. The sound passes on untouched, and the value can also move mapped controls. Desktop app only.',
  kind: {
    code: 116, name: 'CV Envelope Follower', role: 'audio', modulator: true, settings: (x) => cvFollowerOf(x),
    // CvFollowerSettings::from_floats order; the board slot last.
    layout: ['on', 'gain', 'rise', 'fall', 'amount', 'invert', 'level', 'cvOffset', 'out'],
    params: [
      kp('gain', 'CV Envelope Follower gain', -24, 24, 'dB'), kp('rise', 'CV Envelope Follower rise', 0.1, 1000, 'ms', true),
      kp('fall', 'CV Envelope Follower fall', 1, 5000, 'ms', true), kp('level', 'CV Envelope Follower level', 0, 10, 'V'),
      kp('cvOffset', 'CV Envelope Follower offset', -10, 10, 'V'),
    ],
    floats: (d, _ctx, v) => [...v, boardSlot(d.id)],
  },
  card,
  check: { card: 'cv-follower' },
  presets: [
    ['Drum Follower', { rise: 1, fall: 80, gain: 6, out: 3 }],
    ['Slow Swell', { rise: 300, fall: 1500, out: 3 }],
    ['Ducking CV', { invert: true, rise: 5, fall: 250, out: 3 }],
  ],
});
