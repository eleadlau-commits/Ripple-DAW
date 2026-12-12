// Tension (engine tension.rs), a physical-model string instrument, and the Multiband and
// Mid-Side Rack layouts (engine splitter.rs): their saved fields, each held to its range, and
// the numbers the engine reads.
//
//   tension      { exciter: TENSION_EXCITERS, position, velocity, bowPressure, bowSpeed,
//                bowAttack, hammerMass, hammerStiffness, pickProtrusion, pickStiffness, decay,
//                damping, inharmonic, termination (all 0..1), octave (-3..3), fine (cents),
//                pickup, damper, damperTone (0..1), body: TENSION_BODIES, bodySize, bodyDecay,
//                bodyMix (0..1), vibRate (Hz 0..12), vibDepth (cents 0..100), vibDelay (s 0..2),
//                sympathetic (0..1), symTuning: TENSION_TUNINGS, mpePressure, mpeSlide (0..1),
//                gain (dB) }
//   a rack's     split?: { kind: SPLIT_KINDS, bands (2..4), crossovers: [Hz, in order] }
//                (absent: the chains run in parallel as before)

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);
const pick = (list, v, d) => (list.includes(v) ? v : d);

export const TENSION_EXCITERS = ['bow', 'hammer', 'plectrum'];
export const TENSION_BODIES = ['off', 'guitar', 'violin', 'cello', 'piano'];
export const TENSION_TUNINGS = ['open', 'fifths'];

// [field, default, min, max] in the engine's order (TensionSettings::from_floats); the three
// choices sit at their places as indexes.
const TENSION_FIELDS = [
  ['exciter', 'bow'],
  ['position', 0.2, 0, 1], ['velocity', 0.6, 0, 1],
  ['bowPressure', 0.5, 0, 1], ['bowSpeed', 0.5, 0, 1], ['bowAttack', 0.3, 0, 1],
  ['hammerMass', 0.4, 0, 1], ['hammerStiffness', 0.5, 0, 1],
  ['pickProtrusion', 0.5, 0, 1], ['pickStiffness', 0.5, 0, 1],
  ['decay', 0.5, 0, 1], ['damping', 0.4, 0, 1], ['inharmonic', 0.1, 0, 1], ['termination', 0.6, 0, 1],
  ['octave', 0, -3, 3], ['fine', 0, -100, 100],
  ['pickup', 0.3, 0, 1], ['damper', 0.5, 0, 1], ['damperTone', 0.5, 0, 1],
  ['body', 'guitar'],
  ['bodySize', 0.5, 0, 1], ['bodyDecay', 0.4, 0, 1], ['bodyMix', 0.4, 0, 1],
  ['vibRate', 5, 0, 12], ['vibDepth', 0, 0, 100], ['vibDelay', 0.3, 0, 2],
  ['sympathetic', 0, 0, 1],
  ['symTuning', 'open'],
  ['mpePressure', 0.7, 0, 1], ['mpeSlide', 0.5, 0, 1],
  ['gain', -6, -60, 12],
];
const CHOICES = { exciter: TENSION_EXCITERS, body: TENSION_BODIES, symTuning: TENSION_TUNINGS };
export const TENSION_FLOATS = TENSION_FIELDS.length;

export function tensionOf(x) {
  const out = {};
  for (const [k, d, lo, hi] of TENSION_FIELDS) {
    if (CHOICES[k]) out[k] = pick(CHOICES[k], x?.[k], d);
    else out[k] = clamp(num(x?.[k], d), lo, hi);
  }
  out.octave = Math.round(out.octave);
  return out;
}

// Tension's numbers for the engine.
export const tensionFloats = (s) => TENSION_FIELDS.map(([k]) => (CHOICES[k] ? CHOICES[k].indexOf(s[k]) : s[k]));
// The same numbers as its device kind's layout (its parameters' holder, code 105), and what
// automation, macros, clip envelopes and knob surfaces move: [field, name, min, max, unit].
export const TENSION_LAYOUT = TENSION_FIELDS.map(([k]) => (CHOICES[k] ? [k, CHOICES[k]] : k));
const TENSION_NAMES = {
  position: 'excite position', velocity: 'excite force', bowPressure: 'bow pressure', bowSpeed: 'bow speed', bowAttack: 'bow attack',
  hammerMass: 'hammer mass', hammerStiffness: 'hammer stiffness', pickProtrusion: 'pick protrusion', pickStiffness: 'pick stiffness',
  decay: 'decay', damping: 'damping', inharmonic: 'inharmonicity', termination: 'termination', fine: 'fine tune', pickup: 'pickup',
  damper: 'damper', damperTone: 'damper tone', bodySize: 'body size', bodyDecay: 'body decay', bodyMix: 'body mix',
  vibRate: 'vibrato rate', vibDepth: 'vibrato depth', sympathetic: 'sympathetic', gain: 'volume',
};
const TENSION_UNITS = { fine: 'ct', vibRate: 'Hz', vibDepth: 'ct', gain: 'dB' };
export const TENSION_PARAMS = TENSION_FIELDS.filter(([k]) => TENSION_NAMES[k]).map(([k, , lo, hi]) => [k, `Tension ${TENSION_NAMES[k]}`, lo, hi, TENSION_UNITS[k] || '']);

// Where the exciter and the pickup sit on the string, fractions of it from the bridge (engine
// TensionSettings::excite_at, and the pickup's reach in Tension::block).
export const tensionExciteAt = (s, slide = 0) => 0.02 + 0.48 * clamp(s.position + s.mpeSlide * slide * (1 - s.position), 0, 1);
export const tensionPickupAt = (s) => 0.01 + 0.98 * s.pickup;

// The first `count` harmonics' levels as the exciter and the pickup leave them (an ideal string:
// harmonic n is missing where either sits on one of its nodes, sin(πnx)), falling 1/n for a
// bow, 1/n^1.5 for a hammer and 1/n² for a plectrum (Smith, PASP, "Ideal plucked and struck
// strings"). For the card's picture.
export function tensionHarmonics(s, count = 24) {
  const ex = tensionExciteAt(s), pu = tensionPickupAt(s);
  const fall = { bow: 1, hammer: 1.5, plectrum: 2 }[s.exciter] ?? 1;
  return Array.from({ length: count }, (_, k) => {
    const n = k + 1;
    return Math.abs(Math.sin(Math.PI * n * ex) * Math.sin(Math.PI * n * pu)) / n ** fall;
  });
}

// ---- Multiband and Mid-Side Racks ----

export const SPLIT_KINDS = ['bands', 'midSide'];
export const MAX_SPLIT_BANDS = 4;
export const SPLIT_DEFAULTS = [250, 2500, 8000];
const THIRD = 2 ** (1 / 3);

// A rack's split, made valid: crossovers in order, each at least a third of an octave above the
// one below (as splitter.rs crossovers()). Null for none.
export function splitOf(x) {
  if (!x || !SPLIT_KINDS.includes(x.kind)) return null;
  const bands = clamp(Math.round(num(x.bands, 3)), 2, MAX_SPLIT_BANDS);
  const crossovers = [];
  let floor = 20;
  for (let k = 0; k < MAX_SPLIT_BANDS - 1; k++) {
    const f = clamp(num(x.crossovers?.[k], SPLIT_DEFAULTS[k]), floor, 20000);
    crossovers.push(f);
    floor = Math.min(20000, f * THIRD);
  }
  // Linear-phase crossovers (Live 13's, a Multiband split only): absent when off, so older
  // songs and readers see what they always did.
  return { kind: x.kind, bands, crossovers, ...(x.kind === 'bands' && x.linear ? { linear: true } : {}) };
}

// How many chains a split feeds, and their names.
export const splitBranches = (s) => (s ? (s.kind === 'midSide' ? 2 : s.bands) : 0);
export function splitNames(s) {
  if (!s) return [];
  if (s.kind === 'midSide') return ['Mid', 'Side'];
  const hz = (f) => (f >= 1000 ? `${+(f / 1000).toFixed(f >= 10000 ? 0 : 1)}k` : `${Math.round(f)}`);
  const edges = s.crossovers.slice(0, s.bands - 1);
  return Array.from({ length: s.bands }, (_, k) => (k === 0 ? `Low < ${hz(edges[0])}` : k === s.bands - 1 ? `High > ${hz(edges[k - 1])}` : `${hz(edges[k - 1])}–${hz(edges[k])}`));
}

// A chain name splitNames gives (so a rack's chains follow its split's names when it changes).
export const SPLIT_NAME = /^(Mid|Side|Low < \S+|High > \S+|\S+–\S+)$/;

// The split's numbers for the engine (ripple_engine::splitter::split_of, at the rack's
// chain::SPLIT_AT): kind (0 none, 1 bands, 2 mid and side), bands, three crossovers.
// ripple_engine::splitter::split_of's numbers: kind, bands, three crossovers, linear phase.
export const splitFloats = (s) => (s ? [1 + SPLIT_KINDS.indexOf(s.kind), s.bands, ...s.crossovers, s.linear ? 1 : 0] : [0, 0, 0, 0, 0, 0]);
// The delay linear-phase bands add (ripple_engine::linphase::LINEAR_LATENCY), frames.
export const LINEAR_LATENCY = 2175;

// ---- Factory presets (each starts from the defaults) ----

export const TENSION_PRESETS = [
  ['Cello', { exciter: 'bow', body: 'cello', bodyMix: 0.55, bodyDecay: 0.5, position: 0.15, bowPressure: 0.55, bowSpeed: 0.45, bowAttack: 0.45, damping: 0.35, termination: 0.45, vibDepth: 18, vibRate: 5.2, vibDelay: 0.35, octave: -1 }],
  ['Violin', { exciter: 'bow', body: 'violin', bodyMix: 0.5, position: 0.12, bowPressure: 0.45, bowSpeed: 0.6, bowAttack: 0.25, damping: 0.3, termination: 0.5, vibDepth: 22, vibRate: 5.8, vibDelay: 0.25 }],
  ['Bowed Bass', { exciter: 'bow', body: 'cello', bodySize: 0.85, bodyMix: 0.45, position: 0.2, bowPressure: 0.65, bowSpeed: 0.35, bowAttack: 0.5, damping: 0.5, octave: -2, gain: -4 }],
  ['Nylon Guitar', { exciter: 'plectrum', body: 'guitar', bodyMix: 0.5, position: 0.25, pickStiffness: 0.25, pickProtrusion: 0.4, decay: 0.55, damping: 0.55, termination: 0.8, pickup: 0.35, damper: 0.4 }],
  ['Steel Strings', { exciter: 'plectrum', body: 'guitar', bodySize: 0.4, bodyMix: 0.4, position: 0.18, pickStiffness: 0.8, pickProtrusion: 0.55, decay: 0.65, damping: 0.25, inharmonic: 0.25, termination: 0.9, damper: 0.35 }],
  ['Harp', { exciter: 'plectrum', body: 'piano', bodySize: 0.3, bodyMix: 0.35, position: 0.5, pickStiffness: 0.2, decay: 0.75, damping: 0.45, damper: 0, termination: 0.9 }],
  ['Sitar Drone', { exciter: 'plectrum', body: 'guitar', bodyMix: 0.3, position: 0.06, pickStiffness: 0.9, decay: 0.8, damping: 0.15, termination: 0.3, sympathetic: 0.8, symTuning: 'fifths', damper: 0.2 }],
  ['Hammered Dulcimer', { exciter: 'hammer', body: 'piano', bodySize: 0.35, bodyMix: 0.45, position: 0.12, hammerMass: 0.2, hammerStiffness: 0.8, decay: 0.75, damping: 0.25, inharmonic: 0.3, damper: 0, sympathetic: 0.3 }],
  ['String Piano', { exciter: 'hammer', body: 'piano', bodyMix: 0.5, bodyDecay: 0.6, position: 0.12, hammerMass: 0.5, hammerStiffness: 0.55, decay: 0.8, damping: 0.3, inharmonic: 0.45, damper: 0.6, termination: 0.95, gain: -8 }],
].map(([name, x]) => ({ name, settings: tensionOf(x) }));
