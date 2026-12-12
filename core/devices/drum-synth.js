// Drum Synth (engine src/kinds/drum_synth.rs, instrument code 12; its parameters' holder 120):
// synthesized drum voices after Mutable Instruments Plaits. Its settings live in
// core/drumsynth.js; its card is app/web/lite/drumsynth-ui.js.
import { registerInstrument, kp } from './registry.js';
import * as DS from '../drumsynth.js';

export default registerInstrument({
  key: 'drumSynth', name: 'Drum Synth', code: 12, order: 6,
  about: 'Synthesized drums with no samples: kick, snare, hi-hat, clap, tom, cymbal and percussion, each with a few models. Tune, Tone and Decay work on every voice; three more knobs change their meaning with the voice and model. Put one on each pad of a Drum Rack to build a kit.',
  of: (x) => DS.drumSynthOf(x),
  floats: (s) => DS.drumSynthFloats(s),
  device: { code: 120, layout: DS.DRUM_SYNTH_LAYOUT, params: DS.DRUM_SYNTH_PARAMS.map(([f, name, min, max, unit]) => kp(f, name, min, max, unit)) },
  tags: 'instrument drum synth kick snare hihat clap tom cymbal perc 808 909', presetId: 'fpds', presetTags: (p) => `drum synth preset ${p.settings.voice}`,
});
