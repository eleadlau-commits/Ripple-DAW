// Patch MIDI Effect (engine src/kinds/pd_midi.rs, code 39): a Pure Data patch among the MIDI
// effects, as Max for Live's MIDI devices: notes and controllers go in through [notein],
// [ctlin], [bendin], [touchin] and [polytouchin], and what it sends out of [noteout], [ctlout],
// ... plays on. Its [r param-NAME] receivers are its parameters. It plays in the desktop app and
// in the browser (Pd as a module of its own). Its card is app/web/lite/pd-card.js.
//
//   pdMidi { patch: { name, text }, p1..p16 (0..1) }  (core/devices/pd-patch.js)
import { registerDevice } from './registry.js';
import { HASH_FIELDS, PARAM_FIELDS, PATCH_PARAMS, patchSettingsOf, hashFloats, factory, patchParamName, withPatch } from './pd-patch.js';
import { libraryFor } from './pd-library.js';

// The bundled library's patches of this kind, as presets (app/web/patches).
const libraryPresets = (kind) => libraryFor(kind).map((p) => [p.name, withPatch(p.file, p.text)]);

const DEFAULT = factory('transpose');

export const pdMidiOf = (x) => ({ on: x?.on !== false, ...patchSettingsOf(x, DEFAULT.patch) });

export default registerDevice({
  key: 'pdMidi',
  about: 'A Pure Data patch among the MIDI effects. Notes and controllers go into the patch, and what it sends out plays on to the instrument. Its param receivers become the device’s knobs. It plays in the browser and the desktop app.',
  kind: {
    code: 39, name: 'Patch MIDI Effect', role: 'midi', settings: (x) => pdMidiOf(x),
    layout: ['on', ...HASH_FIELDS, ...PARAM_FIELDS],
    params: PATCH_PARAMS,
    paramName: patchParamName,
    floats: (d, _ctx, v) => { v.splice(1, 4, ...hashFloats(d.patch?.text)); return v; },
  },
  presets: [['Octave Doubler', factory('octaves')], ['Transpose', DEFAULT], ...libraryPresets('pdMidi')],
});
