// Meld (engine src/kinds/meld.rs, instrument code 14; its parameters' holder 108): two macro
// oscillators, each one of seventeen engines with two macro knobs, mixed into a resonant low
// pass with its own envelope, with a scale the oscillators keep to and a four-slot modulation
// matrix that MPE (pressure, slide, a note's own bend) drives, after Live 12's Meld as its manual
// describes it.
//
//   meld { a, b: { engine: MELD_ENGINES, macro1, macro2, level (0..1), tune st (-24..24),
//        fine ct (-100..100) }, cutoff Hz (20..20,000), resonance 0..1, filterEnv oct (-8..8),
//        key 0..1, attack, decay ms, sustain 0..1, release ms, fAttack, fDecay ms, velocity 0..1,
//        gain dB, scale { on, root 0..11, mode: MELD_SCALES }, lfo { rate Hz 0.01..40,
//        shape: MELD_LFO_SHAPES }, mods: four { source: MELD_SOURCES, target: MELD_TARGETS,
//        amount -1..1 } }
import { registerInstrument, kp, num, clamp, pick } from './registry.js';

// Saved by name, sent by index: new engines go at the end (meld.rs Engine::ALL).
export const MELD_ENGINES = ['analog', 'fm', 'fold', 'harmonic', 'noise', 'swarm', 'sync', 'pd', 'formant', 'chord', 'string', 'modal', 'particle', 'bit', 'ring', 'sub', 'shapes'];
export const MELD_ENGINE_NAMES = {
  analog: 'Analog', fm: 'FM', fold: 'Fold', harmonic: 'Harmonic', noise: 'Noise', swarm: 'Swarm', sync: 'Sync',
  pd: 'Phase Dist', formant: 'Formant', chord: 'Chord', string: 'String', modal: 'Modal', particle: 'Particle',
  bit: 'Bit', ring: 'Ring', sub: 'Sub', shapes: 'Shapes',
};
// The engine menu's groups, as Meld's own menu sorts them.
export const MELD_ENGINE_GROUPS = [
  ['Classic', ['analog', 'sub', 'shapes', 'swarm', 'sync']],
  ['Bent', ['fm', 'ring', 'pd', 'fold', 'bit']],
  ['Spectral', ['harmonic', 'formant', 'chord']],
  ['Physical', ['string', 'modal', 'particle', 'noise']],
];
// What each engine's two macros do (the knobs' labels).
export const MELD_MACROS = {
  analog: ['Shape', 'Width'], fm: ['Ratio', 'Amount'], fold: ['Drive', 'Offset'],
  harmonic: ['Tilt', 'Odd/Even'], noise: ['Spread', 'Focus'], swarm: ['Detune', 'Swarm'],
  sync: ['Sync', 'Window'], pd: ['Bend', 'Resonance'], formant: ['Vowel', 'Size'],
  chord: ['Chord', 'Wave'], string: ['Bright', 'Ring'], modal: ['Bell', 'Ring'],
  particle: ['Density', 'Focus'], bit: ['Bits', 'Rate'], ring: ['Ratio', 'Amount'],
  sub: ['Sub', 'Width'], shapes: ['Shape', 'Skew'],
};
// What a matrix slot listens to and moves (meld.rs Source::ALL, Target::ALL).
export const MELD_SOURCES = ['none', 'velocity', 'key', 'pressure', 'slide', 'bend', 'wheel', 'lfo', 'filterEnv', 'random'];
export const MELD_SOURCE_NAMES = { none: 'None', velocity: 'Velocity', key: 'Key', pressure: 'Pressure (MPE)', slide: 'Slide (MPE)', bend: 'Note bend (MPE)', wheel: 'Mod wheel', lfo: 'LFO', filterEnv: 'Filter env', random: 'Random' };
export const MELD_TARGETS = ['none', 'a.macro1', 'a.macro2', 'b.macro1', 'b.macro2', 'a.level', 'b.level', 'cutoff', 'resonance', 'pitch', 'b.pitch', 'amp'];
export const MELD_TARGET_NAMES = { none: 'None', 'a.macro1': 'Osc 1 macro 1', 'a.macro2': 'Osc 1 macro 2', 'b.macro1': 'Osc 2 macro 1', 'b.macro2': 'Osc 2 macro 2', 'a.level': 'Osc 1 level', 'b.level': 'Osc 2 level', cutoff: 'Cutoff', resonance: 'Resonance', pitch: 'Pitch', 'b.pitch': 'Osc 2 pitch', amp: 'Level' };
export const MELD_LFO_SHAPES = ['sine', 'triangle', 'saw', 'square', 'random'];
export const MELD_LFO_NAMES = { sine: 'Sine', triangle: 'Triangle', saw: 'Saw', square: 'Square', random: 'Random' };
// The scales (meld.rs SCALES, the same keys and steps as core/lite.js SCALES).
export const MELD_SCALES = {
  major: [0, 2, 4, 5, 7, 9, 11], minor: [0, 2, 3, 5, 7, 8, 10], dorian: [0, 2, 3, 5, 7, 9, 10],
  phrygian: [0, 1, 3, 5, 7, 8, 10], lydian: [0, 2, 4, 6, 7, 9, 11], mixolydian: [0, 2, 4, 5, 7, 9, 10],
  locrian: [0, 1, 3, 5, 6, 8, 10], 'harmonic-minor': [0, 2, 3, 5, 7, 8, 11], 'melodic-minor': [0, 2, 3, 5, 7, 9, 11],
  'major-pentatonic': [0, 2, 4, 7, 9], 'minor-pentatonic': [0, 3, 5, 7, 10], blues: [0, 3, 5, 6, 7, 10],
  'whole-tone': [0, 2, 4, 6, 8, 10], diminished: [0, 1, 3, 4, 6, 7, 9, 10],
};
export const MELD_SCALE_MODES = Object.keys(MELD_SCALES);
export const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const ROOTS = NOTE_NAMES.map((_, i) => i);
const MODS = [
  { source: 'slide', target: 'cutoff', amount: 0.5 },
  { source: 'pressure', target: 'a.macro2', amount: 0.3 },
  { source: 'none', target: 'none', amount: 0 },
  { source: 'none', target: 'none', amount: 0 },
];
const OSC_A = { engine: 'analog', macro1: 0.3, macro2: 0.5, tune: 0, fine: 0, level: 0.8 };
const OSC_B = { engine: 'harmonic', macro1: 0.5, macro2: 0.3, tune: 12, fine: 4, level: 0.4 };

function oscOf(x, d) {
  return {
    engine: pick(MELD_ENGINES, x?.engine, d.engine),
    macro1: clamp(num(x?.macro1, d.macro1), 0, 1),
    macro2: clamp(num(x?.macro2, d.macro2), 0, 1),
    tune: clamp(num(x?.tune, d.tune), -24, 24),
    fine: clamp(num(x?.fine, d.fine), -100, 100),
    level: clamp(num(x?.level, d.level), 0, 1),
  };
}

export function meldOf(x) {
  return {
    a: oscOf(x?.a, OSC_A),
    b: oscOf(x?.b, OSC_B),
    cutoff: clamp(num(x?.cutoff, 2500), 20, 20000),
    resonance: clamp(num(x?.resonance, 0.2), 0, 1),
    filterEnv: clamp(num(x?.filterEnv, 2), -8, 8),
    key: clamp(num(x?.key, 0.5), 0, 1),
    attack: clamp(num(x?.attack, 5), 0.1, 20000),
    decay: clamp(num(x?.decay, 400), 1, 20000),
    sustain: clamp(num(x?.sustain, 0.7), 0, 1),
    release: clamp(num(x?.release, 400), 1, 20000),
    fAttack: clamp(num(x?.fAttack, 2), 0.1, 20000),
    fDecay: clamp(num(x?.fDecay, 400), 1, 20000),
    velocity: clamp(num(x?.velocity, 0.5), 0, 1),
    gain: clamp(num(x?.gain, -12), -60, 12),
    scale: {
      on: !!x?.scale?.on,
      root: Math.round(clamp(num(x?.scale?.root, 0), 0, 11)),
      mode: pick(MELD_SCALE_MODES, x?.scale?.mode, 'major'),
    },
    lfo: { rate: clamp(num(x?.lfo?.rate, 4), 0.01, 40), shape: pick(MELD_LFO_SHAPES, x?.lfo?.shape, 'sine') },
    mods: MODS.map((d, i) => {
      const m = Array.isArray(x?.mods) ? x.mods[i] : null;
      return { source: pick(MELD_SOURCES, m?.source, d.source), target: pick(MELD_TARGETS, m?.target, d.target), amount: clamp(num(m?.amount, d.amount), -1, 1) };
    }),
  };
}

const OSC_FIELDS = ['macro1', 'macro2', 'tune', 'fine', 'level'];
const REST = ['cutoff', 'resonance', 'filterEnv', 'key', 'attack', 'decay', 'sustain', 'release', 'fAttack', 'fDecay', 'velocity', 'gain'];
// meld.rs MeldSettings::from_floats, and the same numbers as the device kind's layout.
export const MELD_LAYOUT = [
  ...['a', 'b'].flatMap((o) => [[`${o}.engine`, MELD_ENGINES], ...OSC_FIELDS.map((k) => `${o}.${k}`)]), ...REST,
  'scale.on', 'scale.root', ['scale.mode', MELD_SCALE_MODES], 'lfo.rate', ['lfo.shape', MELD_LFO_SHAPES],
  ...[0, 1, 2, 3].flatMap((i) => [[`mods.${i}.source`, MELD_SOURCES], [`mods.${i}.target`, MELD_TARGETS], `mods.${i}.amount`]),
];
export const meldFloats = (s) => [
  ...['a', 'b'].flatMap((o) => [MELD_ENGINES.indexOf(s[o].engine), ...OSC_FIELDS.map((k) => s[o][k])]),
  ...REST.map((k) => s[k]),
  s.scale.on ? 1 : 0, s.scale.root, MELD_SCALE_MODES.indexOf(s.scale.mode), s.lfo.rate, MELD_LFO_SHAPES.indexOf(s.lfo.shape),
  ...s.mods.flatMap((m) => [MELD_SOURCES.indexOf(m.source), MELD_TARGETS.indexOf(m.target), m.amount]),
];
export const MELD_PARAMS = [
  ...['a', 'b'].flatMap((o, i) => [
    kp(`${o}.macro1`, `Meld osc ${i + 1} macro 1`, 0, 1), kp(`${o}.macro2`, `Meld osc ${i + 1} macro 2`, 0, 1),
    kp(`${o}.tune`, `Meld osc ${i + 1} tune`, -24, 24, 'st'), kp(`${o}.fine`, `Meld osc ${i + 1} fine`, -100, 100, 'ct'),
    kp(`${o}.level`, `Meld osc ${i + 1} level`, 0, 1),
  ]),
  kp('cutoff', 'Meld cutoff', 20, 20000, 'Hz', true), kp('resonance', 'Meld resonance', 0, 1),
  kp('filterEnv', 'Meld filter envelope', -8, 8, 'oct'), kp('key', 'Meld key tracking', 0, 1),
  kp('attack', 'Meld attack', 0.1, 20000, 'ms', true), kp('decay', 'Meld decay', 1, 20000, 'ms', true),
  kp('sustain', 'Meld sustain', 0, 1), kp('release', 'Meld release', 1, 20000, 'ms', true),
  kp('fAttack', 'Meld filter attack', 0.1, 20000, 'ms', true), kp('fDecay', 'Meld filter decay', 1, 20000, 'ms', true),
  kp('velocity', 'Meld velocity', 0, 1), kp('gain', 'Meld volume', -60, 12, 'dB'),
  kp('lfo.rate', 'Meld LFO rate', 0.01, 40, 'Hz', true),
  ...[0, 1, 2, 3].map((i) => kp(`mods.${i}.amount`, `Meld mod ${i + 1} amount`, -1, 1)),
];

// One cycle of an oscillator's wave at phase p (0..1), as meld.rs draws it (without its
// band-limiting; noise as a fixed scribble): for the card's pictures.
const sinT = (x) => Math.sin(2 * Math.PI * x);
export const fmRatio = (m1) => Math.round(0.5 + 15 * m1) * 0.5;
export function harmonicLevels(m1, m2) {
  const tilt = 2 - 2 * m1;
  const a = Array.from({ length: 8 }, (_, k) => (k + 1) ** -tilt * (k % 2 ? 1 - m2 : 1));
  const sum = a.reduce((s, v) => s + v, 0);
  return a.map((v) => v / Math.max(sum, 1e-6));
}
// The scale's arithmetic (meld.rs snap, scale_step and chord_notes).
const inScale = (n, root, steps) => steps.includes((((n - root) % 12) + 12) % 12);
export function snapToScale(note, root, mode) {
  const steps = MELD_SCALES[mode] || MELD_SCALES.major;
  const base = Math.round(note);
  let best = base, far = Infinity;
  for (let d = -6; d <= 6; d++) {
    const n = base + d, gap = Math.abs(n - note);
    if (inScale(n, root, steps) && gap < far - 1e-6) { far = gap; best = n; }
  }
  return best;
}
export function scaleStep(note, steps, root, mode) {
  const sc = MELD_SCALES[mode] || MELD_SCALES.major;
  let n = snapToScale(note, root, mode);
  const dir = Math.sign(steps);
  for (let i = 0; i < Math.abs(steps); i++) { n += dir; while (!inScale(n, root, sc)) n += dir; }
  return n;
}
const CHORDS = [[0, 12, 19, 24], [0, 7, 12, 19], [0, 4, 7, 12], [0, 3, 7, 12], [0, 5, 7, 12], [0, 4, 7, 11], [0, 3, 7, 10], [0, 4, 7, 10]];
const SCALE_CHORDS = [[0, 4, 7, 11], [0, 2, 4, 7], [0, 2, 4, 6], [0, 2, 4, 8], [0, 3, 4, 7], [0, 1, 4, 7], [0, 4, 9, 11], [0, 2, 6, 8]];
export const CHORD_NAMES = ['Octaves', 'Fifth', 'Major', 'Minor', 'Sus 4', 'Major 7', 'Minor 7', 'Dominant 7'];
export const SCALE_CHORD_NAMES = ['Power', 'Triad', 'Seventh', 'Add 9', 'Sus 4', 'Sus 2', 'Spread', 'Ninth'];
// The chord engine's four notes above `note` (semitones) for macro 1, in the scale when it is on.
export function chordNotes(m1, note, scale) {
  const k = Math.min(7, Math.floor(m1 * 8));
  if (!scale?.on) return CHORDS[k];
  const base = snapToScale(note, scale.root, scale.mode);
  return SCALE_CHORDS[k].map((st) => scaleStep(base, st, scale.root, scale.mode) - note);
}

// One cycle of an oscillator's wave at phase p (0..1), as meld.rs makes it (without its
// band-limiting; noise, particles and strings as fixed scribbles): for the card's pictures.
const saw = (q) => 2 * (q - Math.floor(q)) - 1;
const sq = (q) => (q - Math.floor(q) < 0.5 ? 1 : -1);
const bendPhase = (p, knee) => (p < knee ? (0.5 * p) / knee : 0.5 + (0.5 * (p - knee)) / (1 - knee));
const FORMANTS = [[730, 1090], [530, 1840], [270, 2290], [570, 840], [300, 870]];
export function meldWave(o, p) {
  const { macro1: m1, macro2: m2 } = o;
  const scribble = Math.sin(p * 911.7 + Math.sin(p * 77.1) * 9);
  switch (o.engine) {
    case 'analog': {
      // 0.5 (saw(p) - saw(p + w)): -w, then 1 - w for the last w of the cycle.
      const w = 0.5 - 0.45 * m2;
      return saw(p) + m1 * ((p >= 1 - w ? 1 - w : -w) - saw(p));
    }
    case 'fm': return sinT(p + m2 * 0.8 * sinT(p * fmRatio(m1)));
    case 'fold': return sinT(0.25 * (sinT(p) * (1 + 8 * m1) + 2 * m2));
    case 'harmonic': return 2 * harmonicLevels(m1, m2).reduce((s, l, k) => s + l * sinT(p * (k + 1)), 0);
    case 'swarm': {
      const c = 40 * m1 * m1;
      const r = [-c, -0.45 * c, 0.5 * c, c].map((x) => 2 ** (x / 1200));
      // Drawn a few cycles in, where the detuned saws have drifted apart.
      return (saw(p) + m2 * r.reduce((s, x, k) => s + saw(p * x + (x - 1) * 40 + 0.1 * k * m1), 0)) / (1 + 2.5 * m2);
    }
    case 'sync': return saw(p * (1 + 7 * m1 * m1)) * (1 - m2 * p);
    case 'pd': {
      const bent = -sinT(bendPhase(p, 0.5 - 0.48 * m1) + 0.25);
      const res = (1 - p) * sinT(p * (1 + 15 * m1) + 0.25) - 0.5;
      return bent + m2 * (res - bent);
    }
    case 'formant': {
      const x = m1 * 4, i = Math.min(3, Math.floor(x)), t = x - i, shift = 2 ** ((m2 - 0.5) * 2);
      const f = [0, 1].map((j) => (FORMANTS[i][j] + t * (FORMANTS[i + 1][j] - FORMANTS[i][j])) * shift / 220);
      return 0.6 * (sinT(p * f[0]) * (1 - p) + 0.6 * sinT(p * f[1]) * (1 - p));
    }
    case 'chord': return 0.45 * chordNotes(m1, 60, null).reduce((s, n) => { const q = p * 2 ** (n / 12); return s + sinT(q) + m2 * (saw(q) - sinT(q)); }, 0);
    case 'string': return scribble * (0.3 + 0.7 * m1) * Math.exp(-p * (1 - m2) * 2);
    case 'modal': return [1, 0.5, 0.35, 0.25].reduce((s, l, k) => { const h = k + 1, r = h + m1 * ([1, 2.756, 5.404, 8.933][k] - h); return s + l * sinT(p * r); }, 0) / 1.6;
    case 'particle': return Math.abs(scribble) > 1 - 0.4 * m1 ? scribble : 0.1 * scribble * m2;
    case 'bit': {
      const levels = 2 ** (2 + 14 * (1 - m1)) / 2, hold = 1 / (1 + 31 * m2 * m2);
      const q = Math.floor(p * 64 * hold) / (64 * hold);
      return Math.round((1 - 4 * Math.abs(q - 0.5)) * levels) / levels;
    }
    case 'ring': return sinT(p) * (1 - m2 + m2 * sinT(p * 0.25 * 2 ** (5 * m1)));
    case 'sub': { const w = 0.5 - 0.45 * m2; return ((p < 1 - w ? 1 : -1) + m1 * sq(p / 2)) / (1 + 0.5 * m1); }
    case 'shapes': {
      const q = bendPhase(p, 0.5 - 0.4 * m2), x = m1 * 3;
      const w = [sinT(q), 1 - 4 * Math.abs(q - 0.25 - Math.floor(q - 0.25) - 0.5), saw(p), sq(p)];
      const i = Math.min(2, Math.floor(x));
      return w[i] + (x - i) * (w[i + 1] - w[i]);
    }
    default: return scribble * (0.4 + 0.6 * (1 - m1));
  }
}

const pct = (v) => `${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const hz = (v) => (v >= 1000 ? `${(v / 1000).toFixed(v >= 10000 ? 1 : 2)} kHz` : `${Math.round(v)} Hz`);
const semis = (v) => `${v > 0 ? '+' : ''}${v.toFixed(Math.abs(v) < 10 ? 1 : 0)} st`;
const cents = (v) => `${v > 0 ? '+' : ''}${Math.round(v)} ct`;
const oct = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} oct`;
const COLORS = ['#ffb547', '#46d1e0'];

// The card: each oscillator's engine (a menu in groups), its wave and its knobs (the macros
// named for the engine), the filter and the envelopes, then the scale, the LFO and the matrix.
function card({ h, device, scope, group, kitFor, head, change, setInst }) {
  const getPath = (x, path) => path.split('.').reduce((o, k) => o?.[k], x);
  const setPath = (x, path, v) => {
    const [k, ...rest] = path.split('.');
    if (!rest.length) return Array.isArray(x) ? Object.assign(x.slice(), { [k]: v }) : { ...x, [k]: v };
    const inner = setPath(x[k], rest.join('.'), v);
    return Array.isArray(x) ? Object.assign(x.slice(), { [k]: inner }) : { ...x, [k]: inner };
  };
  return function meldDevice(t) {
    const d = device('Meld', 'meld');
    head(d, t, 'meld');
    const pics = ['a', 'b'].map((o, i) => {
      const pic = scope(`meld-wave-${o}`, 120, 48);
      pic.title = `Oscillator ${i + 1}’s wave`;
      return pic;
    });
    const draw = (s) => ['a', 'b'].forEach((o, i) => {
      const pic = pics[i], g = pic.getContext('2d'), W = pic.width, H = pic.height;
      g.clearRect(0, 0, W, H);
      g.fillStyle = '#14161c';
      g.fillRect(0, 0, W, H);
      g.strokeStyle = COLORS[i];
      g.globalAlpha = 0.3 + 0.7 * s[o].level;
      g.lineWidth = 1.5;
      g.beginPath();
      for (let x = 0; x <= W; x++) {
        const y = H / 2 - Math.max(-1.2, Math.min(1.2, meldWave(s[o], x / W))) * H * 0.4;
        x ? g.lineTo(x, y) : g.moveTo(x, y);
      }
      g.stroke();
      g.globalAlpha = 1;
    });
    const { x, num: knob, choice, flag } = kitFor(t, 'meld', meldOf, 'Meld', draw);
    const commit = (path, v) => change('Meld', (w, r) => setInst(w, r, t, { meld: setPath(x, path, v) }));
    // A menu of choices (groups: [[label, keys]]), one undo step each.
    const menu = (label, path, list, names, hint, groups = null) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const sel = h('select', 'meld-select');
      sel.dataset.select = path;
      sel.title = hint;
      const opt = (k) => { const o = h('option', null, names[k] ?? String(k)); o.value = String(list.indexOf(k)); return o; };
      if (groups) for (const [g, keys] of groups) { const og = h('optgroup'); og.label = g; og.append(...keys.map(opt)); sel.append(og); }
      else sel.append(...list.map(opt));
      sel.value = String(list.indexOf(getPath(x, path)));
      sel.onchange = (e) => { e.stopPropagation(); commit(path, list[Number(sel.value)]); };
      sel.onclick = (e) => e.stopPropagation();
      box.append(sel);
      return box;
    };
    const osc = (o, i) => {
      const names = MELD_MACROS[x[o].engine];
      const d0 = i ? OSC_B : OSC_A;
      const g = group(`Oscillator ${i + 1}`,
        pics[i],
        menu('Engine', `${o}.engine`, MELD_ENGINES, MELD_ENGINE_NAMES, 'The oscillator’s engine: its two macros change with it', MELD_ENGINE_GROUPS),
        knob(names[0], `${o}.macro1`, { min: 0, max: 1, step: 0.005, reset: d0.macro1, show: x[o].engine === 'chord' ? (v) => (x.scale.on ? SCALE_CHORD_NAMES : CHORD_NAMES)[Math.min(7, Math.floor(v * 8))] : pct }),
        knob(names[1], `${o}.macro2`, { min: 0, max: 1, step: 0.005, reset: d0.macro2, show: pct }),
        knob('Tune', `${o}.tune`, { min: -24, max: 24, step: 0.1, whole: true, reset: d0.tune, show: semis }),
        knob('Fine', `${o}.fine`, { min: -100, max: 100, step: 0.5, reset: d0.fine, show: cents }),
        knob('Level', `${o}.level`, { min: 0, max: 1, step: 0.005, reset: d0.level, show: pct }),
      );
      g.style.borderLeft = `2px solid ${COLORS[i]}`;
      return g;
    };
    const filter = group('Filter',
      knob('Cutoff', 'cutoff', { min: 20, max: 20000, step: 0.03, reset: 2500, show: hz, log: true }),
      knob('Res', 'resonance', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
      knob('Env', 'filterEnv', { min: -8, max: 8, step: 0.02, reset: 2, show: oct }),
      knob('Key', 'key', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      knob('F Attack', 'fAttack', { min: 0.1, max: 20000, step: 0.03, reset: 2, show: ms, log: true }),
      knob('F Decay', 'fDecay', { min: 1, max: 20000, step: 0.03, reset: 400, show: ms, log: true }),
    );
    const amp = group('Amp',
      knob('Attack', 'attack', { min: 0.1, max: 20000, step: 0.03, reset: 5, show: ms, log: true }),
      knob('Decay', 'decay', { min: 1, max: 20000, step: 0.03, reset: 400, show: ms, log: true }),
      knob('Sustain', 'sustain', { min: 0, max: 1, step: 0.005, reset: 0.7, show: pct }),
      knob('Release', 'release', { min: 1, max: 20000, step: 0.03, reset: 400, show: ms, log: true }),
      knob('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      knob('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -12, show: db }),
    );
    const scale = group('Scale',
      flag('In key', 'scale.on', 'Keep both oscillators to the scale (and build the Chord engine’s chords from it)'),
      choice('Root', 'scale.root', ROOTS, NOTE_NAMES, 'The scale’s root'),
      menu('Scale', 'scale.mode', MELD_SCALE_MODES, Object.fromEntries(MELD_SCALE_MODES.map((k) => [k, k.split('-').map((w) => w[0].toUpperCase() + w.slice(1)).join(' ')])), 'The scale'),
    );
    const lfo = group('LFO',
      choice('Wave', 'lfo.shape', MELD_LFO_SHAPES, MELD_LFO_NAMES, 'The LFO’s wave (each note’s LFO starts with it)'),
      knob('Rate', 'lfo.rate', { min: 0.01, max: 40, step: 0.02, reset: 4, show: (v) => `${v.toFixed(2)} Hz`, log: true }),
    );
    const matrix = group('Modulation',
      ...[0, 1, 2, 3].flatMap((i) => [
        menu(`${i + 1} from`, `mods.${i}.source`, MELD_SOURCES, MELD_SOURCE_NAMES, 'What moves it: MPE pressure, slide and a note’s own bend move each note on its own'),
        menu('to', `mods.${i}.target`, MELD_TARGETS, MELD_TARGET_NAMES, 'What it moves'),
        knob('Amount', `mods.${i}.amount`, { min: -1, max: 1, step: 0.005, reset: MODS[i].amount, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%` }),
      ]),
    );
    const body = h('div', 'plug-body');
    body.append(osc('a', 0), osc('b', 1), filter, amp, scale, lfo, matrix);
    d.append(body);
    draw(x);
    return d;
  };
}

export const MELD_PRESETS = [
  ['Warm Meld', {}],
  ['FM Keys', { a: { engine: 'fm', macro1: 0.1, macro2: 0.45, level: 0.8 }, b: { engine: 'fm', macro1: 0.47, macro2: 0.2, tune: 0, fine: 6, level: 0.4 }, cutoff: 6000, filterEnv: 1, decay: 900, sustain: 0.3, release: 600 }],
  ['Folded Bass', { a: { engine: 'fold', macro1: 0.35, macro2: 0.2, level: 0.9 }, b: { engine: 'analog', macro1: 1, macro2: 0, tune: -12, fine: 0, level: 0.5 }, cutoff: 500, resonance: 0.35, filterEnv: 3, fDecay: 250, decay: 300, sustain: 0.8, release: 120 }],
  ['Organ Drawbars', { a: { engine: 'harmonic', macro1: 0.85, macro2: 0, level: 0.8 }, b: { engine: 'harmonic', macro1: 0.4, macro2: 1, tune: 12, fine: 0, level: 0.4 }, cutoff: 9000, filterEnv: 0, attack: 3, sustain: 1, release: 60 }],
  ['Breath Pad', { a: { engine: 'noise', macro1: 0.1, macro2: 0.95, level: 0.6 }, b: { engine: 'harmonic', macro1: 0.3, macro2: 0.6, tune: 0, fine: 7, level: 0.5 }, cutoff: 1800, filterEnv: 1.5, fAttack: 900, fDecay: 2500, attack: 700, decay: 1500, sustain: 0.8, release: 1800 }],
  ['Swarm Strings', { a: { engine: 'swarm', macro1: 0.55, macro2: 0.8, level: 0.8 }, b: { engine: 'swarm', macro1: 0.4, macro2: 0.6, tune: 12, fine: -5, level: 0.35 }, cutoff: 3500, filterEnv: 0.5, attack: 400, decay: 1200, sustain: 0.85, release: 1200, lfo: { rate: 0.3, shape: 'triangle' }, mods: [{ source: 'slide', target: 'cutoff', amount: 0.5 }, { source: 'lfo', target: 'a.macro1', amount: 0.15 }, { source: 'pressure', target: 'amp', amount: 0.4 }, { source: 'none', target: 'none', amount: 0 }] }],
  ['Sync Lead', { a: { engine: 'sync', macro1: 0.45, macro2: 0.3, level: 0.8 }, b: { engine: 'sub', macro1: 0.6, macro2: 0.1, tune: -12, fine: 0, level: 0.3 }, cutoff: 5000, resonance: 0.25, filterEnv: 1.5, fDecay: 600, sustain: 0.8, release: 250, mods: [{ source: 'filterEnv', target: 'a.macro1', amount: 0.4 }, { source: 'slide', target: 'a.macro1', amount: 0.4 }, { source: 'pressure', target: 'cutoff', amount: 0.4 }, { source: 'none', target: 'none', amount: 0 }] }],
  ['Vowel Choir', { a: { engine: 'formant', macro1: 0.1, macro2: 0.45, level: 0.9 }, b: { engine: 'formant', macro1: 0.6, macro2: 0.55, tune: 0, fine: 9, level: 0.5 }, cutoff: 8000, filterEnv: 0, attack: 250, sustain: 0.9, release: 900, lfo: { rate: 0.15, shape: 'sine' }, mods: [{ source: 'lfo', target: 'a.macro1', amount: 0.4 }, { source: 'slide', target: 'b.macro1', amount: 0.8 }, { source: 'pressure', target: 'amp', amount: 0.4 }, { source: 'none', target: 'none', amount: 0 }] }],
  ['In-Key Chords', { a: { engine: 'chord', macro1: 0.3, macro2: 0.4, level: 0.8 }, b: { engine: 'shapes', macro1: 0.1, macro2: 0, tune: -12, fine: 0, level: 0.4 }, scale: { on: true, root: 0, mode: 'major' }, cutoff: 3000, filterEnv: 1.5, fDecay: 800, decay: 900, sustain: 0.6, release: 700 }],
  ['Plucked String', { a: { engine: 'string', macro1: 0.6, macro2: 0.55, level: 1 }, b: { engine: 'modal', macro1: 0.15, macro2: 0.3, tune: 12, fine: 0, level: 0.2 }, cutoff: 9000, filterEnv: 0, attack: 0.5, decay: 4000, sustain: 0, release: 800, mods: [{ source: 'velocity', target: 'a.macro1', amount: 0.3 }, { source: 'slide', target: 'cutoff', amount: 0.5 }, { source: 'none', target: 'none', amount: 0 }, { source: 'none', target: 'none', amount: 0 }] }],
  ['Glass Bells', { a: { engine: 'modal', macro1: 0.85, macro2: 0.6, level: 0.9 }, b: { engine: 'ring', macro1: 0.7, macro2: 0.3, tune: 12, fine: 0, level: 0.25 }, cutoff: 12000, filterEnv: 0, attack: 0.5, decay: 3000, sustain: 0, release: 2500 }],
  ['Bit Arp', { a: { engine: 'bit', macro1: 0.7, macro2: 0.35, level: 0.8 }, b: { engine: 'pd', macro1: 0.5, macro2: 0.6, tune: 7, fine: 0, level: 0.4 }, scale: { on: true, root: 9, mode: 'minor-pentatonic' }, lfo: { rate: 6, shape: 'random' }, cutoff: 4000, decay: 200, sustain: 0.4, release: 150, mods: [{ source: 'lfo', target: 'pitch', amount: 0.5 }, { source: 'none', target: 'none', amount: 0 }, { source: 'none', target: 'none', amount: 0 }, { source: 'none', target: 'none', amount: 0 }] }],
  ['Rain Particles', { a: { engine: 'particle', macro1: 0.55, macro2: 0.9, level: 1 }, b: { engine: 'noise', macro1: 0.6, macro2: 0.7, tune: 12, fine: 0, level: 0.25 }, cutoff: 7000, filterEnv: 0, attack: 50, sustain: 0.9, release: 1500 }],
];

export default registerInstrument({
  key: 'meld', name: 'Meld', code: 14, order: 12,
  about: 'Two macro oscillators, each one of seventeen sound engines with two macro knobs, into a resonant low pass with its own envelope. A scale keeps the oscillators in key. A four-slot matrix lets MPE pressure, slide and note bend, or LFOs and envelopes, move the sound.',
  of: (x) => meldOf(x),
  floats: (s) => meldFloats(s),
  deep: ['a', 'b'],
  device: { code: 108, layout: MELD_LAYOUT, params: MELD_PARAMS },
  card,
  presets: MELD_PRESETS,
  tags: 'instrument meld synth macro oscillator fm fold wavefolder harmonic additive noise swarm supersaw sync phase distortion formant vowel chord string pluck modal bell particle bit crush ring sub shapes scale mpe matrix', presetId: 'fpmd', presetTags: 'meld synth preset',
});
