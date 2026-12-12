// Mallet (engine src/kinds/modal.rs, instrument code 13; its parameters' holder 121): a mallet
// and noise striking a bank of modes, after Mutable Instruments Rings. Its settings live in
// core/drumsynth.js; its card is app/web/lite/drumsynth-ui.js.
import { registerInstrument, kp } from './registry.js';
import * as DS from '../drumsynth.js';

export default registerInstrument({
  key: 'mallet', name: 'Mallet', code: 13, order: 7,
  about: 'A mallet and a burst of noise strike a bank of resonating modes: a string, a beam, a marimba bar, a membrane, a plate or a pipe. Material and Brightness shape the tone, Decay how long it rings. Good for bells, marimbas and tuned percussion.',
  of: (x) => DS.malletOf(x),
  floats: (s) => DS.malletFloats(s),
  device: { code: 121, layout: DS.MALLET_LAYOUT, params: DS.MALLET_KIND_PARAMS.map(([f, name, min, max, unit]) => kp(f, name, min, max, unit)) },
  tags: 'instrument mallet modal physical model marimba vibraphone bell', presetId: 'fpm', presetTags: 'mallet preset',
});
