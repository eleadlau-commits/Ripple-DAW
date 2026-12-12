// Patch Effect (engine src/kinds/pd_effect.rs, code 95): a Pure Data patch as an audio effect,
// as Max for Live's audio devices. The patch hears the track through [adc~ 1 2] and plays
// through [dac~ 1 2]; its [r param-NAME] receivers are the device's parameters. It plays in the
// desktop app (libpd, a Pd instance per device) and in the browser (libpd as a module of its
// own, loaded when a song needs it: app/web/lite/pd-bridge.js). Its card is
// app/web/lite/pd-card.js; its presets include the bundled library (pd-library.js).
//
//   pdEffect { patch: { name, text }, p1..p16 (0..1) }  (core/devices/pd-patch.js)
import { registerDevice } from './registry.js';
import { HASH_FIELDS, PARAM_FIELDS, PATCH_PARAMS, patchSettingsOf, hashFloats, factory, patchParamName, withPatch } from './pd-patch.js';
import { libraryFor } from './pd-library.js';

// The bundled library's patches of this kind, as presets (app/web/patches).
const libraryPresets = (kind) => libraryFor(kind).map((p) => [p.name, withPatch(p.file, p.text)]);

const DEFAULT = factory('gain');

export const pdEffectOf = (x) => ({ on: x?.on !== false, ...patchSettingsOf(x, DEFAULT.patch) });

export default registerDevice({
  key: 'pdEffect',
  about: 'A Pure Data patch as an audio effect. The patch hears the track and plays back what it makes, and its param receivers become the device’s knobs. Pick one from the bundled library or load your own .pd file. Its Patch tab shows the patch, and Edit patch changes its boxes and wires in the app; in the desktop app, Edit in Pd opens it in Pure Data.',
  kind: {
    code: 95, name: 'Patch Effect', role: 'audio', settings: (x) => pdEffectOf(x),
    // On, the patch's number (filled in by floats), each parameter's position.
    layout: ['on', ...HASH_FIELDS, ...PARAM_FIELDS],
    params: PATCH_PARAMS,
    paramName: patchParamName,
    floats: (d, _ctx, v) => { v.splice(1, 4, ...hashFloats(d.patch)); return v; },
  },
  // check-lite adds it, shows its card and takes it away here; its own block hears the patch.
  check: { card: 'pdpatch' },
  presets: [['Tremolo', factory('tremolo')], ['Low Pass', factory('lowpass')], ['Gain', DEFAULT], ...libraryPresets('pdEffect')],
});
