// The device registry as ripple-song (Rust) asks it (docs/song.md, "Devices"): the song's device
// commands (engine/crates/ripple-song/src/devices.rs) make every decision about a chain (where a
// device goes, its id, racks, chains, macros, what an edit takes with it, the track fields
// written from the devices) in Rust; what each *kind* of device holds is the registry's, read
// here:
//
// - `deviceSchema()`: data, handed to Rust once when the song module loads (song-wasm.js): each
//   kind's role and parameters (a manifest device's are its manifest's, core/devices/generated),
//   the legacy per-kind track fields, the instruments' fields, the track's saved fields in order.
// - `deviceHook(req)`: a kind's settings made valid ({ what: 'settings', kind, value, wet }),
//   an instrument's settings ('instrument'), a pad's ('pad'), a rack's split ('split',
//   'splitNames', 'splitName'). Rust calls it while a command runs.
//
// When every kind has a manifest (C2a), the native app answers both from the manifests alone.
import * as L from './lite.js';
import * as TS from './tension.js';
import * as S4 from './sound4.js';

const roleOf = (k) => L.DEVICE_KINDS[k].role;

export function deviceSchema() {
  const kinds = {};
  for (const key of Object.keys(L.DEVICE_KINDS)) {
    kinds[key] = {
      role: roleOf(key),
      keyed: L.KEYED_KINDS.includes(key),
      params: L.kindParams(key).map((p) => [p.field, p.min, p.max, !!p.log]),
      ...(S4.isModulator(key) ? { modulator: true } : {}),
    };
  }
  const instruments = L.INSTRUMENT_KINDS.map((k) => ({ key: k, field: L.INSTRUMENTS[k].field, deep: L.INSTRUMENTS[k].deep || [], rack: !!L.INSTRUMENTS[k].rack, media: !!L.INSTRUMENTS[k].media }));
  const instFields = instruments.map((i) => i.field).filter((f) => f !== 'instrument');
  const midiFx = L.MIDI_FX.map((d) => d.key);
  return {
    kinds,
    // The plain instruments a chain or track holds (lite.js INSTRUMENT_DEVICES), in order.
    plain: L.INSTRUMENT_DEVICES,
    // lite.js DEVICE_SETTINGS (legacyOf's order), DEVICES' keys (chainOf), MIDI_FX (midiChainOf).
    legacy: Object.keys(L.DEVICE_SETTINGS),
    deviceKeys: L.DEVICES.map((d) => d.key),
    midiFx,
    effectKeys: L.EFFECT_KEYS,
    instruments,
    // setTrack's saved fields, in the order it writes them.
    trackKeys: ['name', 'color', 'gain', 'pan', 'mute', 'solo', 'active', 'sends', 'sendsPre', 'eq', 'comp', 'saturator', 'gate', 'utility', ...L.EFFECT_KEYS, 'chain', 'group', 'folded', 'output', 'extOut', 'sidechain', 'input', 'midiFrom', 'midiTo', 'xfade', 'monitor', 'instrument', 'instrumentKind', ...instFields, 'plugins', 'automation', 'takeLanes', 'frozen', 'midiChain', ...midiFx, 'devices'],
    // Automation keys from before devices[] (eqMid...): [key, kind, field].
    automatable: L.AUTOMATABLE.filter((a) => a.device).map((a) => [a.key, a.device, a.field]),
    // Every automation key a track knows by name (automationOf's order).
    autoKeys: L.AUTOMATABLE.map((a) => a.key),
    returnKeys: L.RETURN_KEYS,
  };
}

export function deviceHook(req) {
  const { what, kind, value, wet } = req;
  switch (what) {
    case 'settings': return L.DEVICE_KINDS[kind]?.settings(value ?? null, !!wet) ?? null;
    case 'instrument': return L.INSTRUMENTS[kind]?.of(value ?? null) ?? null;
    case 'pad': return L.padOf(value ?? null);
    case 'split': return TS.splitOf(value ?? null);
    case 'splitNames': return TS.splitNames(value ?? null);
    case 'splitName': return TS.SPLIT_NAME.test(value);
    default: throw new Error(`no such device question: ${what}`);
  }
}
