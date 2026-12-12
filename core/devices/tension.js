// Tension (engine src/kinds/tension.rs, instrument code 8; its parameters' holder 105): a
// physically modelled string, bowed, struck or plucked. Its settings live in core/tension.js;
// its card is app/web/lite/devices-tension.js.
import { registerInstrument, kp } from './registry.js';
import * as TS from '../tension.js';

export default registerInstrument({
  key: 'tension', name: 'Tension', code: 8, order: 9,
  about: 'A modelled string that is bowed, struck by a hammer or plucked. The exciter, the string’s damping and stiffness, and a body (guitar, violin, cello or piano) shape the sound. Vibrato and sympathetic strings add life, and MPE pressure and slide can play into the string.',
  of: (x) => TS.tensionOf(x),
  floats: (s) => TS.tensionFloats(s),
  device: { code: 105, layout: TS.TENSION_LAYOUT, params: TS.TENSION_PARAMS.map(([f, name, min, max, unit]) => kp(f, name, min, max, unit)) },
  tags: 'instrument tension string strings bowed plucked hammered physical model cello violin guitar', presetId: 'fpt', presetTags: 'tension string preset',
});
