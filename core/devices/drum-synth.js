// Drum Synth (engine src/kinds/drum_synth.rs, instrument code 12; its parameters' holder 120):
// synthesized drum voices after Mutable Instruments Plaits. Its settings live in
// core/drumsynth.js; its card is app/web/lite/drumsynth-ui.js.
import { registerInstrument } from './registry.js';
import generated from './generated/drumSynth.js';
import * as DS from '../drumsynth.js';

export default registerInstrument({
  ...generated,
  order: 6,
  of: (x) => DS.drumSynthOf(x),
  presetId: 'fpds',
  presetTags: (p) => `drum synth preset ${p.settings.voice} ${DS.DRUM_VOICE_NAMES[p.settings.voice] || ''}`.toLowerCase(),
  // The browser files the presets by sound type, in the picker's order.
  presetFolders: DS.DRUM_VOICE_ORDER.map((v) => [v, DS.DRUM_VOICE_NAMES[v]]),
  presetFolder: (p) => p.settings.voice,
});
