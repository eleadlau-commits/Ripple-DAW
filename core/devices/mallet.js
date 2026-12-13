// Mallet (engine src/kinds/modal.rs, instrument code 13; its parameters' holder 121): a mallet
// and noise striking a bank of modes, after Mutable Instruments Rings. Its settings live in
// core/drumsynth.js; its card is app/web/lite/drumsynth-ui.js.
import { registerInstrument } from './registry.js';
import generated from './generated/mallet.js';

export default registerInstrument({
  ...generated,
  order: 7,
  presetId: 'fpm',
  presetTags: 'mallet preset',
});
