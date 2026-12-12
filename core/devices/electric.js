// Electric (engine electric.rs, instrument code 7; its parameters' holder 103): a physically
// modelled electric piano (hammer, tine, tone bar, pickup, damper), after Live's Electric. Its
// settings live in core/sound4.js (electricOf, electricFloats, ELECTRIC_LAYOUT); its card is
// app/web/lite/devices4.js electricDevice.
import { registerInstrument, kp } from './registry.js';
import * as S4 from '../sound4.js';

const NAMES = {
  stiffness: 'hammer stiffness', force: 'hammer force', noise: 'hammer noise', decay: 'tine decay', color: 'tine color', bar: 'tone bar',
  barDecay: 'tone bar decay', damper: 'damper', damperNoise: 'damper noise', symmetry: 'pickup symmetry', distance: 'pickup distance',
};

export default registerInstrument({
  key: 'electric', name: 'Electric', code: 7, order: 5,
  about: 'A modelled electric piano. A hammer strikes a tine beside a tone bar, and a pickup hears them, as in the real instrument. Stiffness and Force shape the hammer, the pickup’s symmetry and distance shape its tone, and the damper sets how notes stop.',
  of: (x) => S4.electricOf(x),
  floats: (s) => S4.electricFloats(s),
  device: {
    code: 103,
    layout: S4.ELECTRIC_LAYOUT,
    params: [
      ...Object.entries(NAMES).map(([k, n]) => kp(k, `Electric ${n}`, k === 'symmetry' ? -1 : 0, 1)),
      kp('gain', 'Electric volume', -60, 12, 'dB'),
    ],
  },
  tags: 'instrument electric piano tines physical model', presetId: 'fpe', presetTags: 'electric piano preset',
});
