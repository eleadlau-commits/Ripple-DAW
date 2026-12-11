// Meld (engine src/kinds/meld.rs, instrument code 14; its parameters' holder 108): two macro
// oscillators, each one of five engines (analog, FM, fold, harmonic, noise) with two macro knobs,
// mixed into a resonant low pass with its own envelope, after Live 12's Meld as its manual
// describes it.
//
//   meld { a, b: { engine: MELD_ENGINES, macro1, macro2, level (0..1), tune st (-24..24),
//        fine ct (-100..100) }, cutoff Hz (20..20,000), resonance 0..1, filterEnv oct (-8..8),
//        key 0..1, attack, decay ms, sustain 0..1, release ms, fAttack, fDecay ms, velocity 0..1,
//        gain dB }
import { registerInstrument, kp, num, clamp, pick } from './registry.js';

export const MELD_ENGINES = ['analog', 'fm', 'fold', 'harmonic', 'noise'];
export const MELD_ENGINE_NAMES = { analog: 'Analog', fm: 'FM', fold: 'Fold', harmonic: 'Harmonic', noise: 'Noise' };
// What each engine's two macros do (the knobs' labels).
export const MELD_MACROS = {
  analog: ['Shape', 'Width'], fm: ['Ratio', 'Amount'], fold: ['Drive', 'Offset'],
  harmonic: ['Tilt', 'Odd/Even'], noise: ['Spread', 'Focus'],
};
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
  };
}

const OSC_FIELDS = ['macro1', 'macro2', 'tune', 'fine', 'level'];
const REST = ['cutoff', 'resonance', 'filterEnv', 'key', 'attack', 'decay', 'sustain', 'release', 'fAttack', 'fDecay', 'velocity', 'gain'];
// meld.rs MeldSettings::from_floats, and the same numbers as the device kind's layout.
export const MELD_LAYOUT = [...['a', 'b'].flatMap((o) => [[`${o}.engine`, MELD_ENGINES], ...OSC_FIELDS.map((k) => `${o}.${k}`)]), ...REST];
export const meldFloats = (s) => [
  ...['a', 'b'].flatMap((o) => [MELD_ENGINES.indexOf(s[o].engine), ...OSC_FIELDS.map((k) => s[o][k])]),
  ...REST.map((k) => s[k]),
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
export function meldWave(o, p) {
  const { macro1: m1, macro2: m2 } = o;
  switch (o.engine) {
    case 'analog': {
      // 0.5 (saw(p) - saw(p + w)): -w, then 1 - w for the last w of the cycle.
      const saw = 2 * p - 1, w = 0.5 - 0.45 * m2;
      return saw + m1 * ((p >= 1 - w ? 1 - w : -w) - saw);
    }
    case 'fm': return sinT(p + m2 * 0.8 * sinT(p * fmRatio(m1)));
    case 'fold': return sinT(0.25 * (sinT(p) * (1 + 8 * m1) + 2 * m2));
    case 'harmonic': return 2 * harmonicLevels(m1, m2).reduce((s, l, k) => s + l * sinT(p * (k + 1)), 0);
    default: return Math.sin(p * 911.7 + Math.sin(p * 77.1) * 9) * (0.4 + 0.6 * (1 - m1));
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

// The card: each oscillator's engine, its wave and its knobs (the macros named for the engine),
// then the filter and the envelopes.
function card({ h, device, scope, group, kitFor, head }) {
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
        const y = H / 2 - meldWave(s[o], x / W) * H * 0.4;
        x ? g.lineTo(x, y) : g.moveTo(x, y);
      }
      g.stroke();
      g.globalAlpha = 1;
    });
    const { x, num: knob, choice } = kitFor(t, 'meld', meldOf, 'Meld', draw);
    const osc = (o, i) => {
      const names = MELD_MACROS[x[o].engine];
      const d0 = i ? OSC_B : OSC_A;
      const g = group(`Oscillator ${i + 1}`,
        pics[i],
        choice('Engine', `${o}.engine`, MELD_ENGINES, MELD_ENGINE_NAMES, 'Analog: saw to pulse. FM: a sine bent by another. Fold: a sine folded back on itself. Harmonic: eight partials. Noise: noise tuned to the note'),
        knob(names[0], `${o}.macro1`, { min: 0, max: 1, step: 0.005, reset: d0.macro1, show: pct }),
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
    const body = h('div', 'plug-body');
    body.append(osc('a', 0), osc('b', 1), filter, amp);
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
];

export default registerInstrument({
  key: 'meld', name: 'Meld', code: 14, order: 12,
  of: (x) => meldOf(x),
  floats: (s) => meldFloats(s),
  deep: ['a', 'b'],
  device: { code: 108, layout: MELD_LAYOUT, params: MELD_PARAMS },
  card,
  presets: MELD_PRESETS,
  tags: 'instrument meld synth macro oscillator fm fold wavefolder harmonic additive noise', presetId: 'fpmd', presetTags: 'meld synth preset',
});
