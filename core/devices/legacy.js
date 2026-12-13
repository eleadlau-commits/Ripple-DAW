// The legacy kinds' generated modules (M29): the 53 kinds core/lite.js writes into DEVICE_KINDS
// itself (the first effects, the MIDI effects, the racks, the modulators, the built-in
// instruments' parameters' holders and effects rounds two to four) each have a manifest in
// their engine file (engine/crates/ripple-engine/src/kinds/), generated into ./generated/ by
// `cargo run -p ripple-engine --example manifests` (docs/device-sdk.md). This lists them by the
// page's key (an instrument's holder is generated under its engine name, synthParams for the
// synth). core/lite.js builds its kinds and settings makers from them, core/devices/about.js
// its paragraphs and app/web/lite/presets.js the factory presets.
//
// A leaf module: the generated modules import only ./registry.js.

import * as eq from './generated/eq.js';
import * as comp from './generated/comp.js';
import * as saturator from './generated/saturator.js';
import * as gate from './generated/gate.js';
import * as utility from './generated/utility.js';
import * as reverb from './generated/reverb.js';
import * as delay from './generated/delay.js';
import * as autoFilter from './generated/autoFilter.js';
import * as chorus from './generated/chorus.js';
import * as phaser from './generated/phaser.js';
import * as multiband from './generated/multiband.js';
import * as glue from './generated/glue.js';
import * as limiter from './generated/limiter.js';
import * as eq8 from './generated/eq8.js';
import * as redux from './generated/redux.js';
import * as midiArp from './generated/midiArp.js';
import * as midiChord from './generated/midiChord.js';
import * as midiScale from './generated/midiScale.js';
import * as midiLength from './generated/midiLength.js';
import * as midiRandom from './generated/midiRandom.js';
import * as midiVelocity from './generated/midiVelocity.js';
import * as rack from './generated/rack.js';
import * as instrumentRack from './generated/instrumentRack.js';
import * as drumRack from './generated/drumRack.js';
import * as midiRack from './generated/midiRack.js';
import * as lfo from './generated/lfo.js';
import * as envFollower from './generated/envFollower.js';
import * as shaper from './generated/shaper.js';
import * as synth from './generated/synthParams.js';
import * as sampler from './generated/samplerParams.js';
import * as wavetable from './generated/wavetableParams.js';
import * as drift from './generated/driftParams.js';
import * as fm from './generated/fmParams.js';
import * as drumSampler from './generated/drumSamplerParams.js';
import * as echo from './generated/echo.js';
import * as drumBuss from './generated/drumBuss.js';
import * as roar from './generated/roar.js';
import * as shifter from './generated/shifter.js';
import * as vocoder from './generated/vocoder.js';
import * as hybrid from './generated/hybrid.js';
import * as beatRepeat from './generated/beatRepeat.js';
import * as grainDelay from './generated/grainDelay.js';
import * as amp from './generated/amp.js';
import * as cabinet from './generated/cabinet.js';
import * as corpus from './generated/corpus.js';
import * as spectralResonator from './generated/spectralResonator.js';
import * as spectralTime from './generated/spectralTime.js';
import * as pedal from './generated/pedal.js';
import * as erosion from './generated/erosion.js';
import * as vinyl from './generated/vinyl.js';
import * as resonators from './generated/resonators.js';
import * as spectrum from './generated/spectrum.js';
import * as tuner from './generated/tuner.js';

// key -> its generated module ({ LISTS, RANGES, settingsOf, layout, params, presets?, default }).
export const LEGACY = {
  eq, comp, saturator, gate, utility, reverb, delay, autoFilter, chorus, phaser, multiband, glue,
  limiter, eq8, redux, midiArp, midiChord, midiScale, midiLength, midiRandom, midiVelocity, rack,
  instrumentRack, drumRack, midiRack, lfo, envFollower, shaper, synth, sampler, wavetable, drift,
  fm, drumSampler, echo, drumBuss, roar, shifter, vocoder, hybrid, beatRepeat, grainDelay, amp,
  cabinet, corpus, spectralResonator, spectralTime, pedal, erosion, vinyl, resonators, spectrum,
  tuner,
};
