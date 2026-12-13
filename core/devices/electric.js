// Electric (engine electric.rs, instrument code 7; its parameters' holder 103): a physically
// modelled electric piano (hammer, tine, tone bar, pickup, damper), after Live's Electric. Its
// settings live in core/sound4.js (electricOf, electricFloats, ELECTRIC_LAYOUT); its card is
// app/web/lite/devices4.js electricDevice.
import { registerInstrument } from './registry.js';
import generated from './generated/electric.js';

export default registerInstrument({
  ...generated,
  order: 5,
  presetId: 'fpe',
  presetTags: 'electric piano preset',
});
