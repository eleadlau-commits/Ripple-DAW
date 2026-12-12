// The page's device registry: every kind of device a track's chain can hold, by its key (the
// saved `kind`). The built-in kinds are written into DEVICE_KINDS by core/lite.js; a device
// in a module of its own (core/devices/<name>.js, listed in core/devices/index.js) registers
// itself here with registerDevice, so adding one edits no shared table. See docs/devices.md.
//
// A leaf module: it imports nothing, so a device module can import it (and core/lite.js
// import the devices) without a cycle.

// key -> { code, name, role, settings(x, wet), layout, params?, floats?(x, ctx, v),
// paramName?(device, field) }: what core/lite.js DEVICE_KINDS always held (core/lite.js
// re-exports this same object). paramName names a parameter after what the device holds (a
// patch device's parameters are its patch's), or null for the kind's own name.
export const DEVICE_KINDS = {};
// key -> the module's whole entry: { key, kind, card?(kit), presets?: [[name, settings]],
// check?: { card, heard } } (docs/devices.md).
export const DEVICE_MODULES = {};

// Registers one device module's entry; returns it. Its key and its engine code must be new
// (the engine's ripple_engine::kinds lists the same code: songs save the key, the engine
// reads the code, and neither ever changes once released).
export function registerDevice(m) {
  if (typeof m?.key !== 'string' || !m.kind) throw new Error('A device needs a key and a kind');
  addKind(m.key, m.kind);
  DEVICE_MODULES[m.key] = m;
  return m;
}
function addKind(key, kind) {
  if (DEVICE_KINDS[key]) throw new Error(`Device ${key} is registered twice`);
  const same = Object.entries(DEVICE_KINDS).find(([, k]) => kind.code != null && k.code === kind.code);
  if (same) throw new Error(`Device ${key} has ${same[0]}'s code ${kind.code}`);
  DEVICE_KINDS[key] = kind;
}

// ---- Instruments ----
//
// key -> an instrument's entry: what plays an instrument track's notes (its `instrumentKind`)
// and, but for the Drum Rack, an instrument device a rack's chain can hold. core/lite.js
// registers the six it was born with (synth, sampler, drums, wavetable, drift, fm); every other
// is a module of its own (core/devices/<name>.js) with one line in core/devices/index.js.
//
//   { key            the saved instrumentKind and device kind: never rename it
//     name           what the picker, the browser and the card call it
//     code           the engine's instrument code (ripple_engine::kinds: rl_instrument_kind,
//                    rl_synth3, rl_instrument_sample; the desktop's Msg::Instrument takes the key)
//     field?         the track's settings field (default: the key)
//     of(x)          its settings, every saved value held to its range
//     deep?          its nested objects that a change merges into rather than replaces (['amp'])
//     floats?(s)     the numbers rl_synth3 sends (a registered engine instrument; the six
//                    first kinds have messages of their own)
//     media?         true when its settings' `media` is a sample of the song it plays
//                    (rl_instrument_sample)
//     device?        { code, layout, params }: its parameters' holder (ripple_engine::chain::
//                    KindInfo::instrument_params: the settings' numbers in from_floats order as
//                    `layout`, what automation, macros, clip envelopes and knob surfaces move
//                    as `params`; paramName? and floats? as a device kind's); the device kind
//                    is registered from it
//     order          its place in the instrument picker and the browser
//     short?         the picker's label when it differs from `name`
//     tags?          the browser's search words
//     card?(kit)     its card maker, as a device module's (devices.js cardKit): (t) => element,
//                    t the track (or a proxy of it for an instrument in a rack's chain)
//     presets?       [[name, settings over the defaults]]: the browser and Preset > Load
//     check?         { heard: settings that make it sound for check-lite }
//     desktop?       true when it plays only in the desktop app (silent in the browser) }
export const INSTRUMENTS = {};

// Registers one instrument; returns it. Its key and its engine code must be new.
export function registerInstrument(m) {
  if (typeof m?.key !== 'string' || typeof m.of !== 'function' || !Number.isInteger(m.code)) throw new Error('An instrument needs a key, a code and a settings maker');
  if (INSTRUMENTS[m.key]) throw new Error(`Instrument ${m.key} is registered twice`);
  const same = Object.values(INSTRUMENTS).find((i) => i.code === m.code);
  if (same) throw new Error(`Instrument ${m.key} has ${same.key}'s code ${m.code}`);
  const entry = { field: m.key, deep: [], order: 100 + m.code, ...m };
  INSTRUMENTS[m.key] = entry;
  // Its device kind (an instrument in a rack's chain, its parameters' holder), as the kinds
  // core/lite.js writes for the first six.
  if (m.device) addKind(m.key, {
    code: m.device.code ?? null, name: m.name, role: 'instrument',
    settings: (x) => ({ on: x?.on !== false, ...m.of(x) }),
    layout: m.device.layout || [], ...(m.device.params ? { params: m.device.params } : {}),
    ...(m.device.paramName ? { paramName: m.device.paramName } : {}),
    ...(m.device.floats ? { floats: m.device.floats } : {}),
  });
  return entry;
}
// The instruments' keys in picker order.
export const instrumentKeys = () => Object.values(INSTRUMENTS).sort((a, b) => a.order - b.order).map((i) => i.key);
// An instrument's settings in their engine numbers, or null for one with messages of its own.
export const instrumentFloats = (key, s) => {
  const i = INSTRUMENTS[key];
  return i?.floats ? i.floats(i.of(s)) : null;
};

// ---- Small pieces every settings maker uses ----

export const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
export const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);
export const share = (v, d) => clamp(num(v, d), 0, 1);
export const pick = (list, v, d) => (list.includes(v) ? v : d);
// An automatable parameter of a kind (a kind's `params`): what automation, macros, clip
// envelopes, modulators and knob surfaces can move.
export const kp = (field, name, min, max, unit = '', log = false) => ({ field, name, min, max, unit, log });

// The LFO waves the engine's effects::Shape knows (the Auto Filter's and Auto Pan's).
export const LFO_SHAPES = ['sine', 'triangle', 'sawUp', 'sawDown', 'square', 'random'];
// An LFO's wave at `phase` (cycles), -1..1, as the engine's Shape::at. Random draws a fixed
// staircase (the real one is new each cycle).
export function lfoAt(shape, phase) {
  const p = phase - Math.floor(phase);
  switch (shape) {
    case 'triangle': return 1 - 4 * Math.abs(p - 0.5);
    case 'sawUp': return 2 * p - 1;
    case 'sawDown': return 1 - 2 * p;
    case 'square': return p < 0.5 ? 1 : -1;
    case 'random': return [0.6, -0.3, 0.9, -0.8][Math.floor(phase * 4) & 3];
    default: return Math.sin(2 * Math.PI * p);
  }
}
