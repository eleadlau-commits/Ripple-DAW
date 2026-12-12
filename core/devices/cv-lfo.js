// CV LFO (engine src/kinds/cv_lfo.rs, code 114): the LFO modulator's seven waves, free in hertz
// or on the song's beat, sent to an interface output as a control voltage, `offset + level ×
// wave` (the wave bipolar -1..1 or unipolar 0..1). Its value also drives its mappings as the
// LFO's does. As Max for Live's CV LFO (CV Tools, studied through Ableton's public pages only).
//
//   cvLfo { the LFO's fields (wave, sync, rate, beats, amount, offset (phase), jitter, smooth,
//     invert, maps), level (V, 0..10), cvOffset (V), bipolar, out (output 1.., 0 none) }
import { registerDevice, kp, num, clamp } from './registry.js';
import { lfoOf, modLfoAt, LFO_WAVES, MOD_BEATS } from '../sound4.js';
import { channelOf, channelPick, volts, pct, desktopNote, reading, boardSlot, lay, rateKnob, voltPicture } from './cv-card.js';

export function cvLfoOf(x) {
  return {
    ...lfoOf(x), on: x?.on !== false,
    level: clamp(num(x?.level, 5), 0, 10), cvOffset: clamp(num(x?.cvOffset, 0), -10, 10),
    bipolar: x?.bipolar !== false, out: channelOf(x?.out),
  };
}

// Its volts at `phase` of a cycle (cv_lfo.rs lfo_volts, without jitter or smoothing).
export function cvLfoVolts(s, phase) {
  const w = 2 * modLfoAt(s, phase) - 1;
  return s.cvOffset + s.level * (s.bipolar ? w : 0.5 + 0.5 * w);
}

const WAVE_NAMES = { sine: 'Sine', triangle: 'Triangle', sawUp: 'Saw Up', sawDown: 'Saw Down', square: 'Square', random: 'Random', smooth: 'Smooth' };

function card(kit) {
  return (x, live, commit, t) => {
    const d = kit.device('CV LFO', 'cv-lfo', x.on, () => commit('CV LFO on/off', 'on', !x.on));
    const { pic, draw } = voltPicture(kit, 'cv-lfo-pic', cvLfoVolts);
    pic.title = 'Its voltage over one cycle (±10 V)';
    const { num: knob, choice, flag } = kit.fxKit(x, live, commit, 'CV LFO', draw);
    const wave = kit.group('LFO',
      choice('Wave', 'wave', LFO_WAVES, WAVE_NAMES, 'Its wave'),
      rateKnob(kit, knob, x, live, commit, 'CV LFO', MOD_BEATS),
      knob('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      knob('Phase', 'offset', { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${Math.round(v * 360)}°` }),
      knob('Jitter', 'jitter', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      knob('Smooth', 'smooth', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      kit.buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value'), flag('Invert', 'invert', 'Upside down'), flag('Bipolar', 'bipolar', 'Swing below the offset as well as above')));
    const out = kit.group('CV',
      knob('Level', 'level', { min: 0, max: 10, step: 0.01, reset: 5, show: volts }),
      knob('Offset', 'cvOffset', { min: -10, max: 10, step: 0.01, reset: 0, show: volts }),
      channelPick(kit, 'Out', 'out', x.out, 'Out', (v) => commit('CV LFO out', 'out', v)),
      reading(kit, boardSlot(x.id), (w) => volts(w[0])));
    lay(kit, d, pic, wave, out, desktopNote(kit), kit.mapList(x, commit, t, 'CV LFO'));
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'cvLfo',
  about: 'An LFO sent to an interface output as a control voltage, to move a modular synth. It runs free in hertz or on the song’s beat, with seven waves, a level and an offset. Its value can also move mapped controls. Desktop app only.',
  kind: {
    code: 114, name: 'CV LFO', role: 'audio', modulator: true, settings: (x) => cvLfoOf(x),
    // CvLfoSettings::from_floats order (the LFO's, then level, offset, bipolar, out); the board
    // slot last.
    layout: ['on', ['wave', LFO_WAVES], 'sync', 'rate', 'beats', 'amount', 'offset', 'jitter', 'smooth', 'invert', 'level', 'cvOffset', 'bipolar', 'out'],
    params: [
      kp('rate', 'CV LFO rate', 0.01, 40, 'Hz', true), kp('amount', 'CV LFO amount', 0, 1), kp('offset', 'CV LFO phase', 0, 1),
      kp('jitter', 'CV LFO jitter', 0, 1), kp('smooth', 'CV LFO smooth', 0, 1), kp('level', 'CV LFO level', 0, 10, 'V'), kp('cvOffset', 'CV LFO offset', -10, 10, 'V'),
    ],
    floats: (d, _ctx, v) => [...v, boardSlot(d.id)],
  },
  card,
  check: { card: 'cv-lfo' },
  presets: [
    ['Slow Sine', { wave: 'sine', rate: 0.2, level: 5, out: 3 }],
    ['Synced Triangle', { wave: 'triangle', sync: true, beats: 4, level: 5, bipolar: false, out: 3 }],
    ['Sample and Hold', { wave: 'random', sync: true, beats: 0.25, level: 3, out: 3 }],
    ['Drifting Random', { wave: 'smooth', rate: 0.5, jitter: 0.5, smooth: 0.3, level: 2, out: 3 }],
  ],
});
