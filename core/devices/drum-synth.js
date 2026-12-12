// Drum Synth (engine src/kinds/drum_synth.rs, instrument code 12; its parameters' holder 120):
// synthesized drum voices after Mutable Instruments Plaits. Its settings live in
// core/drumsynth.js; its card is app/web/lite/drumsynth-ui.js.
import { registerInstrument, kp } from './registry.js';
import * as DS from '../drumsynth.js';

export default registerInstrument({
  key: 'drumSynth', name: 'Drum Synth', code: 12, order: 6,
  about: 'Synthesized drums with no samples: nine kinds of drum (kick, snare, rimshot, hi-hat, clap, tom, percussion, cymbal and FX) and 42 models, from classic drum machines to acoustic and physical ones. Tune, Tone and Decay work on every voice; three more knobs change with the model. Velocity, the pitch wheel and MPE play it: a note’s slide brightens it. Put one on each pad of a Drum Rack to build a kit.',
  of: (x) => DS.drumSynthOf(x),
  floats: (s) => DS.drumSynthFloats(s),
  device: { code: 120, layout: DS.DRUM_SYNTH_LAYOUT, params: DS.DRUM_SYNTH_PARAMS.map(([f, name, min, max, unit]) => kp(f, name, min, max, unit)) },
  tags: 'instrument drum synth kick snare rim rimshot hihat clap tom cymbal perc percussion fx 808 909 bongo timpani guiro marbles laser drip', presetId: 'fpds', presetTags: (p) => `drum synth preset ${p.settings.voice} ${DS.DRUM_VOICE_NAMES[p.settings.voice] || ''}`.toLowerCase(),
  // The browser files the presets by sound type, in the picker's order.
  presetFolders: DS.DRUM_VOICE_ORDER.map((v) => [v, DS.DRUM_VOICE_NAMES[v]]),
  presetFolder: (p) => p.settings.voice,
});
