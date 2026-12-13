// Patch Effect (engine src/kinds/pd_effect.rs, code 95): a Pure Data patch as an audio effect,
// as Max for Live's audio devices. The patch hears the track through [adc~ 1 2] and plays
// through [dac~ 1 2]; its [r param-NAME] receivers are the device's parameters. It plays in the
// desktop app (libpd, a Pd instance per device) and in the browser (libpd as a module of its
// own, loaded when a song needs it: app/web/lite/pd-bridge.js). Its card is
// app/web/lite/pd-card.js; its presets include the bundled library (pd-library.js).
//
//   pdEffect { patch: { name, text }, p1..p16 (0..1) }  (core/devices/pd-patch.js)
import { registerDevice } from './registry.js';
import generated from './generated/pdEffect.js';
import { patchSettingsOf, hashFloats, factory, patchParamName, withPatch } from './pd-patch.js';
import { libraryFor } from './pd-library.js';

// The bundled library's patches of this kind, as presets (app/web/patches).
const libraryPresets = (kind) => libraryFor(kind).map((p) => [p.name, withPatch(p.file, p.text)]);

const DEFAULT = factory('gain');

export const pdEffectOf = (x) => ({ on: x?.on !== false, ...patchSettingsOf(x, DEFAULT.patch) });

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    settings: (x) => pdEffectOf(x),
    paramName: patchParamName,
    floats: (d, _ctx, v) => { v.splice(1, 4, ...hashFloats(d.patch)); return v; },
  },
  presets: [['Tremolo', factory('tremolo')], ['Low Pass', factory('lowpass')], ['Gain', DEFAULT], ...libraryPresets('pdEffect')],
});
