// Analog (engine analog.rs, instrument code 6; its parameters' holder 102): two oscillators
// and noise into two multimode filters, two envelopes and two LFOs, after Live's Analog. Its
// settings live in core/sound4.js (analogOf, analogFloats, ANALOG_LAYOUT); its card is
// app/web/lite/devices4.js analogDevice.
import { registerInstrument, kp } from './registry.js';
import * as S4 from '../sound4.js';

const adsr = (p, label) => [
  kp(`${p}.attack`, `${label} attack`, 0.1, 20000, 'ms', true), kp(`${p}.decay`, `${label} decay`, 1, 20000, 'ms', true),
  kp(`${p}.sustain`, `${label} sustain`, 0, 1), kp(`${p}.release`, `${label} release`, 1, 20000, 'ms', true),
];

export default registerInstrument({
  key: 'analog', name: 'Analog', code: 6, order: 4,
  about: 'A subtractive synth: two oscillators and noise into two multimode filters, with two envelopes and two LFOs. The filters run in series, in parallel or split between the oscillators, and each can be driven. It plays polyphonic or mono with glide.',
  of: (x) => S4.analogOf(x),
  floats: (s) => S4.analogFloats(s),
  device: {
    code: 102,
    layout: S4.ANALOG_LAYOUT,
    params: [
      ...[0, 1].flatMap((i) => [
        kp(`osc.${i}.detune`, `Analog osc ${i + 1} detune`, -100, 100, 'ct'), kp(`osc.${i}.width`, `Analog osc ${i + 1} width`, 0.05, 0.95),
        kp(`osc.${i}.level`, `Analog osc ${i + 1} level`, 0, 1),
      ]),
      kp('noise', 'Analog noise', 0, 1), kp('noiseColor', 'Analog noise color', 0, 1),
      ...[0, 1].flatMap((i) => [
        kp(`filter.${i}.cutoff`, `Analog filter ${i + 1} cutoff`, 20, 20000, 'Hz', true), kp(`filter.${i}.res`, `Analog filter ${i + 1} resonance`, 0, 1),
        kp(`filter.${i}.drive`, `Analog filter ${i + 1} drive`, 0, 1), kp(`filter.${i}.env`, `Analog filter ${i + 1} envelope`, -8, 8, 'oct'),
      ]),
      ...adsr('filterEnv', 'Analog filter env'), ...adsr('amp', 'Analog amp'),
      ...[0, 1].flatMap((i) => [kp(`lfo.${i}.rate`, `Analog LFO ${i + 1} rate`, 0.01, 40, 'Hz', true), kp(`lfo.${i}.amount`, `Analog LFO ${i + 1} amount`, 0, 1)]),
      kp('glide', 'Analog glide', 0, 5000, 'ms'), kp('gain', 'Analog volume', -60, 12, 'dB'),
    ],
  },
  tags: 'instrument synth analog subtractive', presetId: 'fpa', presetTags: 'analog synth preset',
});
