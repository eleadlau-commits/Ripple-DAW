// Collision (engine src/kinds/collision.rs, instrument code 11; its parameters' holder 107): a
// mallet and a noise exciter striking two modal resonators (core/drumsynth.js's bodies: string,
// beam, marimba, membrane, plate, pipe), coupled in parallel (both struck) or in series (the
// first drives the second), after Ableton Collision's structure.
//
//   collision { a, b: { body: MODAL_BODIES, inharmonicity -1..1, material, brightness, decay,
//             position, spread (0..1), modes (4..64) }, tuneA, tuneB (st -48..48),
//             structure: COLLISION_STRUCTURES, mix 0..1 (a .. b), mallet, stiffness, malletNoise,
//             noise, noiseColor, noiseAttack, noiseDecay, release (0..1), tune st, gain dB }
import { registerInstrument, kp, num, clamp, pick } from './registry.js';
import * as D from '../drumsynth.js';

export const COLLISION_STRUCTURES = ['parallel', 'series'];
export const COLLISION_STRUCTURE_NAMES = { parallel: '1 + 2', series: '1 > 2' };
const BANK_A = { body: 'beam', inharmonicity: 0, material: 0.3, brightness: 0.6, decay: 0.5, position: 0.3, spread: 0.4, modes: 32 };
const BANK_B = { ...BANK_A, body: 'membrane', decay: 0.35, material: 0.5, position: 0.2 };
const EXCITE = { mallet: 1, stiffness: 0.5, malletNoise: 0.1, noise: 0, noiseColor: 0.5, noiseAttack: 0.1, noiseDecay: 0.3, release: 0.6 };

function bankOf(x, d) {
  const u = (k) => clamp(num(x?.[k], d[k]), 0, 1);
  return {
    body: pick(D.MODAL_BODIES, x?.body, d.body),
    inharmonicity: clamp(num(x?.inharmonicity, d.inharmonicity), -1, 1),
    material: u('material'), brightness: u('brightness'), decay: u('decay'), position: u('position'), spread: u('spread'),
    modes: Math.round(clamp(num(x?.modes, d.modes), 4, 64)),
  };
}

export function collisionOf(x) {
  const out = {
    a: bankOf(x?.a, BANK_A),
    b: bankOf(x?.b, BANK_B),
    tuneA: clamp(num(x?.tuneA, 0), -48, 48),
    tuneB: clamp(num(x?.tuneB, 0), -48, 48),
    structure: pick(COLLISION_STRUCTURES, x?.structure, 'parallel'),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
  };
  for (const [k, d] of Object.entries(EXCITE)) out[k] = clamp(num(x?.[k], d), 0, 1);
  out.tune = clamp(num(x?.tune, 0), -48, 48);
  out.gain = clamp(num(x?.gain, -6), -60, 12);
  return out;
}

const BANK_FIELDS = ['inharmonicity', 'material', 'brightness', 'decay', 'position', 'spread', 'modes'];
// collision.rs CollisionSettings::from_floats, and the same numbers as the device kind's layout.
export const COLLISION_LAYOUT = [
  ...['a', 'b'].flatMap((r) => [[`${r}.body`, D.MODAL_BODIES], ...BANK_FIELDS.map((k) => `${r}.${k}`)]),
  'tuneA', 'tuneB', ['structure', COLLISION_STRUCTURES], 'mix', ...Object.keys(EXCITE), 'tune', 'gain',
];
const bankFloats = (b) => [D.MODAL_BODIES.indexOf(b.body), ...BANK_FIELDS.map((k) => b[k])];
export const collisionFloats = (s) => [
  ...bankFloats(s.a), ...bankFloats(s.b), s.tuneA, s.tuneB, COLLISION_STRUCTURES.indexOf(s.structure), s.mix,
  ...Object.keys(EXCITE).map((k) => s[k]), s.tune, s.gain,
];
const EXCITE_NAMES = { mallet: 'mallet level', stiffness: 'stiffness', malletNoise: 'mallet noise', noise: 'noise level', noiseColor: 'noise color', noiseAttack: 'noise attack', noiseDecay: 'noise decay', release: 'release' };
export const COLLISION_PARAMS = [
  ...['a', 'b'].flatMap((r, i) => [
    kp(`${r}.inharmonicity`, `Collision ${i + 1} inharmonicity`, -1, 1), kp(`${r}.material`, `Collision ${i + 1} material`, 0, 1),
    kp(`${r}.brightness`, `Collision ${i + 1} brightness`, 0, 1), kp(`${r}.decay`, `Collision ${i + 1} decay`, 0, 1),
    kp(`${r}.position`, `Collision ${i + 1} position`, 0, 1), kp(`${r}.spread`, `Collision ${i + 1} spread`, 0, 1),
  ]),
  kp('tuneA', 'Collision 1 tune', -48, 48, 'st'), kp('tuneB', 'Collision 2 tune', -48, 48, 'st'), kp('mix', 'Collision mix', 0, 1),
  ...Object.keys(EXCITE).map((k) => kp(k, `Collision ${EXCITE_NAMES[k]}`, 0, 1)),
  kp('tune', 'Collision tune', -48, 48, 'st'), kp('gain', 'Collision volume', -60, 12, 'dB'),
];

const pct = (v) => `${Math.round(v * 100)}%`;
const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const semis = (v) => `${v > 0 ? '+' : ''}${v.toFixed(Math.abs(v) < 10 ? 1 : 0)} st`;
const secs = (v) => { const s = D.bankSeconds(v); return s >= 1 ? `${s.toFixed(1)} s` : `${Math.round(s * 1000)} ms`; };

// The card: each resonator's modes as a picture with its knobs, the structure and the mix, the
// exciters.
function card({ h, device, scope, grid, group, kitFor, head }) {
  return function collisionDevice(t) {
    const d = device('Collision', 'collision');
    head(d, t, 'collision');
    const pics = ['a', 'b'].map((r, i) => {
      const pic = scope(`collision-modes-${r}`, 120, 48);
      pic.title = `Resonator ${i + 1}’s modes and their levels`;
      return pic;
    });
    const draw = (s) => {
      D.drawModes(pics[0], s.a, grid, ['#ffb547', '#b07a2a']);
      D.drawModes(pics[1], s.b, grid, ['#46d1e0', '#2b8a95']);
    };
    const { x, num: knob, choice } = kitFor(t, 'collision', collisionOf, 'Collision', draw);
    const res = (r, i) => group(`Resonator ${i + 1}`,
      pics[i],
      choice('Body', `${r}.body`, D.MODAL_BODIES, D.MODAL_BODY_NAMES, 'What rings: string, beam, marimba bar, membrane, plate or pipe'),
      knob('Tune', i ? 'tuneB' : 'tuneA', { min: -48, max: 48, step: 0.1, reset: 0, show: semis }),
      knob('Inharm', `${r}.inharmonicity`, { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      knob('Material', `${r}.material`, { min: 0, max: 1, step: 0.005, reset: (i ? BANK_B : BANK_A).material, show: (v) => (v < 0.35 ? `Wood ${pct(v)}` : v > 0.65 ? `Metal ${pct(v)}` : pct(v)) }),
      knob('Brightness', `${r}.brightness`, { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      knob('Decay', `${r}.decay`, { min: 0, max: 1, step: 0.005, reset: (i ? BANK_B : BANK_A).decay, show: secs }),
      knob('Position', `${r}.position`, { min: 0, max: 1, step: 0.005, reset: (i ? BANK_B : BANK_A).position, show: pct }),
      knob('Spread', `${r}.spread`, { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
      knob('Modes', `${r}.modes`, { min: 4, max: 64, step: 0.2, whole: true, reset: 32, show: (v) => String(Math.round(v)) }),
    );
    const both = group('Structure',
      choice('Coupling', 'structure', COLLISION_STRUCTURES, COLLISION_STRUCTURE_NAMES, '1 + 2: both struck, side by side. 1 > 2: the first rings into the second'),
      knob('Mix', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: (v) => `${Math.round((1 - v) * 100)}/${Math.round(v * 100)}` }),
      knob('Release', 'release', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      knob('Tune', 'tune', { min: -48, max: 48, step: 0.1, reset: 0, show: semis }),
      knob('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -6, show: db }),
    );
    const excite = group('Mallet and noise',
      knob('Mallet', 'mallet', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      knob('Stiffness', 'stiffness', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      knob('Mallet noise', 'malletNoise', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
      knob('Noise', 'noise', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      knob('Color', 'noiseColor', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      knob('Attack', 'noiseAttack', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
      knob('Decay', 'noiseDecay', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
    );
    const body = h('div', 'plug-body');
    body.append(res('a', 0), res('b', 1), both, excite);
    d.append(body);
    draw(x);
    return d;
  };
}

export const COLLISION_PRESETS = [
  ['Tuned Drum', {}],
  ['Bell Tree', { a: { body: 'plate', material: 0.9, decay: 0.8, brightness: 0.8 }, b: { body: 'beam', material: 0.9, decay: 0.75 }, tuneB: 19, mix: 0.4, stiffness: 0.8 }],
  ['Kalimba Box', { a: { body: 'beam', material: 0.6, decay: 0.45, position: 0.15 }, b: { body: 'pipe', material: 0.2, decay: 0.3, modes: 12 }, structure: 'series', mix: 0.55, stiffness: 0.7 }],
  ['Glass Pad', { a: { body: 'string', material: 0.85, decay: 0.85, brightness: 0.4 }, b: { body: 'plate', material: 0.8, decay: 0.85 }, tuneB: 12, mallet: 0.2, noise: 0.6, noiseAttack: 0.6, noiseDecay: 0.8, release: 0.85, mix: 0.45 }],
  ['Wood Block Pair', { a: { body: 'marimba', material: 0.05, decay: 0.2, brightness: 0.8 }, b: { body: 'membrane', material: 0.1, decay: 0.15 }, tuneB: -5, stiffness: 0.9, mix: 0.4 }],
  ['Steel Pan', { a: { body: 'membrane', material: 0.75, decay: 0.6, inharmonicity: -0.2 }, b: { body: 'string', material: 0.7, decay: 0.5 }, structure: 'series', tuneB: 12, mix: 0.6 }],
];

export default registerInstrument({
  key: 'collision', name: 'Collision', code: 11, order: 11,
  about: 'A mallet and a noise source strike two modelled resonators: a string, beam, marimba bar, membrane, plate or pipe. The two can sound side by side, or the first can drive the second. Good for mallets, bells and metallic percussion.',
  of: (x) => collisionOf(x),
  floats: (s) => collisionFloats(s),
  deep: ['a', 'b'],
  device: { code: 107, layout: COLLISION_LAYOUT, params: COLLISION_PARAMS },
  card,
  presets: COLLISION_PRESETS,
  tags: 'instrument collision modal physical model mallet resonator marimba bell drum percussion', presetId: 'fpc', presetTags: 'collision modal preset',
});
