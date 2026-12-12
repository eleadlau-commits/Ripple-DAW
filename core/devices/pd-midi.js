// Patch MIDI Effect (engine src/kinds/pd_midi.rs, code 39): a Pure Data patch among the MIDI
// effects, as Max for Live's MIDI devices: notes and controllers go in through [notein],
// [ctlin], [bendin], [touchin] and [polytouchin], and what it sends out of [noteout], [ctlout],
// ... plays on. Its [r param-NAME] receivers are its parameters. It plays in the desktop app;
// the browser passes the notes through. Its card is app/web/lite/pd-card.js.
//
//   pdMidi { patch: { name, text }, p1..p16 (0..1) }  (core/devices/pd-patch.js)
import { registerDevice } from './registry.js';
import { HASH_FIELDS, PARAM_FIELDS, PATCH_PARAMS, patchSettingsOf, hashFloats, factory, patchParamName } from './pd-patch.js';

const DEFAULT = factory('transpose');

export const pdMidiOf = (x) => ({ on: x?.on !== false, ...patchSettingsOf(x, DEFAULT.patch) });

export default registerDevice({
  key: 'pdMidi',
  kind: {
    code: 39, name: 'Patch MIDI Effect', role: 'midi', settings: (x) => pdMidiOf(x),
    layout: ['on', ...HASH_FIELDS, ...PARAM_FIELDS],
    params: PATCH_PARAMS,
    paramName: patchParamName,
    floats: (d, _ctx, v) => { v.splice(1, 4, ...hashFloats(d.patch?.text)); return v; },
  },
  presets: [['Octave Doubler', factory('octaves')], ['Transpose', DEFAULT]],
});
