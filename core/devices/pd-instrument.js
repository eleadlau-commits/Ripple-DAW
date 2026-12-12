// Patch Instrument (engine src/kinds/pd_instrument.rs, instrument code 15; its parameters'
// holder 109): a Pure Data patch as a track's instrument, as Max for Live's instruments. Notes
// and controllers go in through [notein], [ctlin], [bendin], ...; it plays through [dac~ 1 2].
// Its [r param-NAME] receivers are its parameters. It plays in the desktop app; in the browser
// it is silent. Its card is app/web/lite/pd-card.js.
//
//   pdInstrument { patch: { name, text }, p1..p16 (0..1) }  (core/devices/pd-patch.js)
import { registerInstrument } from './registry.js';
import { HASH_FIELDS, PARAM_FIELDS, PATCH_PARAMS, patchSettingsOf, hashFloats, factory, patchParamName, num } from './pd-patch.js';

const DEFAULT = factory('monoSynth');

export const pdInstrumentOf = (x) => patchSettingsOf(x, DEFAULT.patch);
// The engine's numbers: the patch's number, then each parameter's position.
export const pdInstrumentFloats = (s) => [...hashFloats(s.patch?.text), ...PARAM_FIELDS.map((f) => num(s[f], 0))];

export default registerInstrument({
  key: 'pdInstrument', name: 'Patch Instrument', short: 'Patch', code: 15, order: 30,
  of: (x) => pdInstrumentOf(x),
  floats: (s) => pdInstrumentFloats(s),
  device: {
    code: 109, layout: [...HASH_FIELDS, ...PARAM_FIELDS], params: PATCH_PARAMS, paramName: patchParamName,
    // The holder's numbers start with the patch's number, as the instrument's do.
    floats: (d, ctx, v) => { v.splice(0, 4, ...hashFloats(pdInstrumentOf(d).patch?.text)); return v; },
  },
  desktop: true,
  tags: 'instrument patch pure data pd max for live synth', presetId: 'fpp', presetTags: 'patch pure data preset',
  presets: [['Mono Synth', DEFAULT]],
});
