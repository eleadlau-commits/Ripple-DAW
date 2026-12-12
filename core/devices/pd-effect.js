// Patch Effect (engine src/kinds/pd_effect.rs, code 95): a Pure Data patch as an audio effect,
// as Max for Live's audio devices. The patch hears the track through [adc~ 1 2] and plays
// through [dac~ 1 2]; its [r param-NAME] receivers are the device's parameters. It plays in the
// desktop app (libpd, a Pd instance per device); the browser passes its sound through. Its card
// is app/web/lite/pd-card.js.
//
//   pdEffect { patch: { name, text }, p1..p16 (0..1) }  (core/devices/pd-patch.js)
import { registerDevice } from './registry.js';
import { HASH_FIELDS, PARAM_FIELDS, PATCH_PARAMS, patchSettingsOf, hashFloats, factory, patchParamName } from './pd-patch.js';

const DEFAULT = factory('gain');

export const pdEffectOf = (x) => ({ on: x?.on !== false, ...patchSettingsOf(x, DEFAULT.patch) });

export default registerDevice({
  key: 'pdEffect',
  kind: {
    code: 95, name: 'Patch Effect', role: 'audio', settings: (x) => pdEffectOf(x),
    // On, the patch's number (filled in by floats), each parameter's position.
    layout: ['on', ...HASH_FIELDS, ...PARAM_FIELDS],
    params: PATCH_PARAMS,
    paramName: patchParamName,
    floats: (d, _ctx, v) => { v.splice(1, 4, ...hashFloats(d.patch?.text)); return v; },
  },
  // The browser passes the sound through, so check-lite only adds it, shows its card and takes
  // it away (no `heard`).
  check: { card: 'pdpatch' },
  presets: [['Tremolo', factory('tremolo')], ['Low Pass', factory('lowpass')], ['Gain', DEFAULT]],
});
