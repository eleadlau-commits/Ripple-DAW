// Analog (engine analog.rs, instrument code 6; its parameters' holder 102): two oscillators
// and noise into two multimode filters, two envelopes and two LFOs, after Live's Analog. Its
// settings live in core/sound4.js (analogOf, analogFloats, ANALOG_LAYOUT); its card is
// app/web/lite/devices4.js analogDevice.
import { registerInstrument } from './registry.js';
import generated from './generated/analog.js';

export default registerInstrument({
  ...generated,
  order: 4,
  presetId: 'fpa',
  presetTags: 'analog synth preset',
});
