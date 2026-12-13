// CV LFO (engine src/kinds/cv_lfo.rs, code 114): the LFO modulator's seven waves, free in hertz
// or on the song's beat, sent to an interface output as a control voltage, `offset + level ×
// wave` (the wave bipolar -1..1 or unipolar 0..1). Its value also drives its mappings as the
// LFO's does. As Max for Live's CV LFO (CV Tools, studied through Ableton's public pages only).
//
//   cvLfo { the LFO's fields (wave, sync, rate, beats, amount, offset (phase), jitter, smooth,
//     invert, maps), level (V, 0..10), cvOffset (V), bipolar, out (output 1.., 0 none) }
import { registerDevice, num } from './registry.js';
import generated, { settingsOf } from './generated/cvLfo.js';
import { lfoOf, modLfoAt, LFO_WAVES, MOD_BEATS } from '../sound4.js';
import { channelPick, volts, pct, desktopNote, reading, boardSlot, lay, rateKnob, voltPicture } from './cv-card.js';

// The modulator's own settings and mappings (sound4.js lfoOf, shared with the legacy one), then
// the manifest's fields.
export const cvLfoOf = (x) => ({ ...lfoOf(x), ...settingsOf(x) });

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
      reading(kit, boardSlot(x), (w) => volts(w[0])));
    lay(kit, d, pic, wave, out, desktopNote(kit), kit.mapList(x, commit, t, 'CV LFO'));
    draw(x);
    return d;
  };
}

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => cvLfoOf(x),
    floats: (d, _ctx, v) => [...v, boardSlot(d)],
  },
  card,
});
