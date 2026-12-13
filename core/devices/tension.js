// Tension (engine src/kinds/tension.rs, instrument code 8; its parameters' holder 105): a
// physically modelled string, bowed, struck or plucked. Its settings live in core/tension.js;
// its card is app/web/lite/devices-tension.js.
import { registerInstrument } from './registry.js';
import generated from './generated/tension.js';

export default registerInstrument({
  ...generated,
  order: 9,
  presetId: 'fpt',
  presetTags: 'tension string preset',
});
