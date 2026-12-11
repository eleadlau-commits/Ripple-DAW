// The page's device registry: every kind of device a track's chain can hold, by its key (the
// saved `kind`). The built-in kinds are written into DEVICE_KINDS by core/lite.js; a device
// in a module of its own (core/devices/<name>.js, listed in core/devices/index.js) registers
// itself here with registerDevice, so adding one edits no shared table. See docs/devices.md.
//
// A leaf module: it imports nothing, so a device module can import it (and core/lite.js
// import the devices) without a cycle.

// key -> { code, name, role, settings(x, wet), layout, params?, floats?(x, ctx, v) }: what
// core/lite.js DEVICE_KINDS always held (core/lite.js re-exports this same object).
export const DEVICE_KINDS = {};
// key -> the module's whole entry: { key, kind, card?(kit), presets?: [[name, settings]],
// check?: { card, heard } } (docs/devices.md).
export const DEVICE_MODULES = {};

// Registers one device module's entry; returns it. Its key and its engine code must be new
// (the engine's ripple_engine::kinds lists the same code: songs save the key, the engine
// reads the code, and neither ever changes once released).
export function registerDevice(m) {
  if (typeof m?.key !== 'string' || !m.kind) throw new Error('A device needs a key and a kind');
  if (DEVICE_KINDS[m.key]) throw new Error(`Device ${m.key} is registered twice`);
  const same = Object.entries(DEVICE_KINDS).find(([, k]) => m.kind.code != null && k.code === m.kind.code);
  if (same) throw new Error(`Device ${m.key} has ${same[0]}'s code ${m.kind.code}`);
  DEVICE_KINDS[m.key] = m.kind;
  DEVICE_MODULES[m.key] = m;
  return m;
}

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
