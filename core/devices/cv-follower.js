// CV Envelope Follower (engine src/kinds/cv_follower.rs, code 116): how loud the track is,
// followed every frame (rise and fall, as the Envelope Follower modulator), sent to an interface
// output as `offset + level × envelope`. The sound passes on untouched; its value also drives
// its mappings. As Max for Live's CV Envelope Follower (CV Tools, studied through Ableton's
// public pages only).
//
//   cvEnvFollower { the Envelope Follower's fields (gain dB, rise, fall ms, amount, invert,
//     maps), level (V), cvOffset (V), out }
import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf } from './generated/cvEnvFollower.js';
import { envFollowerOf } from '../sound4.js';
import { channelPick, volts, ms, pct, desktopNote, reading, boardSlot, lay } from './cv-card.js';

// The modulator's own settings and mappings (sound4.js envFollowerOf, shared with the legacy one), then
// the manifest's fields.
export const cvFollowerOf = (x) => ({ ...envFollowerOf(x), ...settingsOf(x) });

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
      reading(kit, boardSlot(x), (w) => volts(w[0])));
    lay(kit, d, follow, out, desktopNote(kit), kit.mapList(x, commit, t, 'CV Envelope Follower'));
    return d;
  };
}

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => cvFollowerOf(x),
    floats: (d, _ctx, v) => [...v, boardSlot(d)],
  },
  card,
});
