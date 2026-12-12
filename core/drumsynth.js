// Drum Synth, Mallet and Modal Resonator (engine drumsynth.rs and modal.rs): the saved fields,
// held to range, the numbers each device sends the engine, the knobs each drum voice shows, and
// the factory presets.
//
//   drumSynth   { voice: DRUM_VOICES, model (an index of DRUM_MODELS[voice]), tune (semitones -36..36), tone, decay, a, b,
//               c (0..1, named per voice in DRUM_KNOBS), velocity, key (0..1), gain (dB) }
//   mallet      { body: MODAL_BODIES, inharmonicity -1..1, material, brightness, decay,
//               position, spread (0..1), modes (4..64), mallet, stiffness, malletNoise, noise,
//               noiseColor, noiseAttack, noiseDecay, release, sympathetic (0..1), tune
//               (semitones -48..48), gain (dB) }
//   modalFx     { on, note (12..108), body, inharmonicity, material, brightness, decay,
//               position, spread, modes, mix (0..1), gain (dB) }

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);
const pick = (list, v, d) => (list.includes(v) ? v : d);

export const DRUM_VOICES = ['kick', 'snare', 'hihat', 'clap', 'tom', 'cymbal', 'perc', 'rim', 'fx'];
export const DRUM_VOICE_NAMES = { kick: 'Kick', snare: 'Snare', hihat: 'Hi-Hat', clap: 'Clap', tom: 'Tom', cymbal: 'Cymbal', perc: 'Percussion', rim: 'Rimshot', fx: 'FX' };
// The voices in the picker's order (Live 13's nine sound types; DRUM_VOICES keeps the saved
// order, so new ones went last).
export const DRUM_VOICE_ORDER = ['kick', 'snare', 'rim', 'hihat', 'clap', 'tom', 'perc', 'cymbal', 'fx'];
// Each voice's models (drum_synth.rs DrumKind::models; saved as an index, so new ones go last):
// 42 engines in all (M25: 18 more, kinds/drum_synth/more.rs).
export const DRUM_MODELS = {
  kick: ['Analog', 'Synthetic', 'FM', 'Vintage'], snare: ['Analog', 'Synthetic', 'Noise', 'Acoustic', 'Modal'],
  hihat: ['Square', 'Ring', 'Noise', 'Digital', 'Spark'], clap: ['Analog', 'Bright', 'Scrape', 'Bounce'],
  tom: ['Analog', 'Synthetic', 'Modal'], cymbal: ['Square', 'Ring', 'FM', 'Digital'],
  perc: ['Cowbell', 'Rim', 'Clave', 'Conga', 'Shaker', 'Clang', 'Zap', 'Bongo', 'Timpani', 'Simple'],
  rim: ['Analog', 'Modal'], fx: ['FM', 'Liquid', 'Metallic', 'Laser', 'Noise'],
};
// What a, b and c do on each voice and model (null: the knob is not used there).
export const DRUM_KNOBS = {
  kick: [['Attack FM', 'Self FM', null], ['Dirt', 'FM Amount', 'FM Decay'], ['Ratio', 'FM Amount', 'Pitch Env'], ['Thump', 'Sweep', null]],
  snare: [['Snappy', null, null], ['Snappy', 'FM', null], ['Snappy', 'Body', null], ['Wires', 'Tension', 'Ring'], ['Snappy', 'Damp', null]],
  hihat: [['Noise', null, null], ['Noise', null, null], ['Ring', null, null], ['Crush', 'Rate', null], ['Density', 'Grit', null]],
  clap: [['Spread', 'Tail', 'Claps'], ['Spread', 'Tail', 'Claps'], ['Rate', 'Speed Up', 'Grit'], ['Bounce', 'Scatter', null]],
  tom: [['Bend', 'Skin', null], ['Bend', 'Skin', null], ['Bend', 'Skin', null]],
  cymbal: [['Noise', null, null], ['Noise', null, null], ['Noise', null, null], ['Crush', 'Rate', null]],
  perc: [['Ratio', 'Focus', null], ['Ring', 'Drive', null], [null, null, null], ['Bend', 'Slap', null], ['Attack', 'Grain', null], ['Ratio', 'Ring', null], ['Sweep', 'Speed', null], ['Bend', 'Slap', null], ['Pedal', 'Mallet', null], ['Bend', 'Noise', null]],
  rim: [['Ring', 'Drive', null], ['Shell', 'Click', null]],
  fx: [['Ratio', 'Depth', 'Vibrato'], ['Rise', 'Bubbles', null], ['Inharmonic', 'Growl', null], ['Sweep', 'Speed', 'Ring'], ['Sweep', 'Resonance', null]],
};
// Each voice's starting point (drumsynth.rs DrumSettings::for_kind).
const DRUM_DEFAULTS = {
  kick: { tone: 0.4, a: 0.6, b: 0.3 },
  snare: { tone: 0.4, a: 0.6, b: 0.3 },
  hihat: { tone: 0.7, decay: 0.3, a: 0.2 },
  clap: { a: 0.4, b: 0.5, c: 0.6 },
  tom: { tone: 0.35, a: 0.4, b: 0.2 },
  cymbal: { model: 1, tone: 0.75, decay: 0.6, a: 0.3 },
  perc: { decay: 0.3 },
  rim: { tone: 0.6, decay: 0.2, a: 0.6 },
  fx: { decay: 0.4, a: 0.3, c: 0 },
};

export function drumSynthOf(x) {
  const voice = pick(DRUM_VOICES, x?.voice, 'kick');
  const d = { model: 0, tune: 0, tone: 0.5, decay: 0.5, a: 0.5, b: 0.5, c: 0.5, velocity: 0.7, key: 0, gain: -7, ...DRUM_DEFAULTS[voice] };
  const u = (k) => clamp(num(x?.[k], d[k]), 0, 1);
  return {
    voice,
    model: clamp(Math.round(num(x?.model, d.model)), 0, DRUM_MODELS[voice].length - 1),
    tune: clamp(num(x?.tune, d.tune), -36, 36),
    tone: u('tone'), decay: u('decay'), a: u('a'), b: u('b'), c: u('c'),
    velocity: u('velocity'), key: u('key'),
    gain: clamp(num(x?.gain, d.gain), -60, 12),
  };
}
// drumsynth.rs DrumSettings::from_floats.
export const drumSynthFloats = (s) => [DRUM_VOICES.indexOf(s.voice), s.model, s.tune, s.tone, s.decay, s.a, s.b, s.c, s.velocity, s.key, s.gain];
// The engine's numbers as the device kind's layout (core/lite.js DEVICE_KINDS.drumSynth): the
// parameters' holder takes the same numbers (ripple_engine::kinds::drum_synth::PARAMS).
export const DRUM_SYNTH_LAYOUT = [['voice', DRUM_VOICES], 'model', 'tune', 'tone', 'decay', 'a', 'b', 'c', 'velocity', 'key', 'gain'];
// What automation, macros, clip envelopes and knob surfaces move: [field, name, min, max, unit].
// A, B and C are the voice's own knobs (DRUM_KNOBS names them on the card).
export const DRUM_SYNTH_PARAMS = [
  ['tune', 'Drum Synth tune', -36, 36, 'st'], ['tone', 'Drum Synth tone', 0, 1], ['decay', 'Drum Synth decay', 0, 1],
  ['a', 'Drum Synth knob A', 0, 1], ['b', 'Drum Synth knob B', 0, 1], ['c', 'Drum Synth knob C', 0, 1],
  ['velocity', 'Drum Synth velocity', 0, 1], ['key', 'Drum Synth key track', 0, 1], ['gain', 'Drum Synth volume', -60, 12, 'dB'],
];

export const MODAL_BODIES = ['string', 'beam', 'marimba', 'membrane', 'plate', 'pipe'];
export const MODAL_BODY_NAMES = { string: 'String', beam: 'Beam', marimba: 'Marimba', membrane: 'Membrane', plate: 'Plate', pipe: 'Pipe' };
const BANK = { body: 'marimba', inharmonicity: 0, material: 0.3, brightness: 0.6, decay: 0.5, position: 0.3, spread: 0.4, modes: 32 };
function bankOf(x, d) {
  const u = (k) => clamp(num(x?.[k], d[k]), 0, 1);
  return {
    body: pick(MODAL_BODIES, x?.body, d.body),
    inharmonicity: clamp(num(x?.inharmonicity, d.inharmonicity), -1, 1),
    material: u('material'), brightness: u('brightness'), decay: u('decay'), position: u('position'), spread: u('spread'),
    modes: Math.round(clamp(num(x?.modes, d.modes), 4, 64)),
  };
}
const bankFloats = (s) => [MODAL_BODIES.indexOf(s.body), s.inharmonicity, s.material, s.brightness, s.decay, s.position, s.spread, s.modes];

const MALLET = { mallet: 1, stiffness: 0.5, malletNoise: 0.1, noise: 0, noiseColor: 0.5, noiseAttack: 0.1, noiseDecay: 0.3, release: 0.6, sympathetic: 0 };
export function malletOf(x) {
  const out = bankOf(x, BANK);
  for (const [k, d] of Object.entries(MALLET)) out[k] = clamp(num(x?.[k], d), 0, 1);
  out.tune = clamp(num(x?.tune, 0), -48, 48);
  out.gain = clamp(num(x?.gain, -6), -60, 12);
  return out;
}
// modal.rs MalletSettings::from_floats.
export const malletFloats = (s) => [...bankFloats(s), ...Object.keys(MALLET).map((k) => s[k]), s.tune, s.gain];
// The engine's numbers as the device kind's layout (core/lite.js DEVICE_KINDS.mallet; the
// parameters' holder ripple_engine::kinds::modal::MALLET_PARAMS takes the same numbers).
export const MALLET_LAYOUT = [['body', MODAL_BODIES], 'inharmonicity', 'material', 'brightness', 'decay', 'position', 'spread', 'modes', ...Object.keys(MALLET), 'tune', 'gain'];
const MALLET_NAMES = { mallet: 'mallet level', stiffness: 'stiffness', malletNoise: 'mallet noise', noise: 'noise level', noiseColor: 'noise color', noiseAttack: 'noise attack', noiseDecay: 'noise decay', release: 'release', sympathetic: 'sympathetic' };
// What automation, macros, clip envelopes and knob surfaces move: [field, name, min, max, unit].
export const MALLET_KIND_PARAMS = [
  ['inharmonicity', 'Mallet inharmonicity', -1, 1], ['material', 'Mallet material', 0, 1], ['brightness', 'Mallet brightness', 0, 1],
  ['decay', 'Mallet decay', 0, 1], ['position', 'Mallet position', 0, 1], ['spread', 'Mallet spread', 0, 1],
  ...Object.keys(MALLET).map((k) => [k, `Mallet ${MALLET_NAMES[k]}`, 0, 1]),
  ['tune', 'Mallet tune', -48, 48, 'st'], ['gain', 'Mallet volume', -60, 12, 'dB'],
];
// The instruments the engine plays as registered instruments (ripple_engine::kinds): the
// page's kind -> its engine code (rl_instrument_kind, rl_synth3), settings maker and numbers.
export const DS_INSTRUMENTS = {
  drumSynth: { code: 12, of: (x) => drumSynthOf(x), floats: (s) => drumSynthFloats(s) },
  mallet: { code: 13, of: (x) => malletOf(x), floats: (s) => malletFloats(s) },
};

export function modalFxOf(x) {
  return {
    on: !!x?.on,
    note: clamp(num(x?.note, 48), 12, 108),
    ...bankOf(x, { ...BANK, body: 'string', decay: 0.45 }),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
    gain: clamp(num(x?.gain, 0), -60, 24),
  };
}
// modal.rs ModalFxSettings::from_floats (the device registry sends these by MODAL_FX_LAYOUT).
export const MODAL_FX_LAYOUT = ['on', 'note', ['body', MODAL_BODIES], 'inharmonicity', 'material', 'brightness', 'decay', 'position', 'spread', 'modes', 'mix', 'gain'];
export const modalFxFloats = (s) => [s.on ? 1 : 0, s.note, ...bankFloats(s), s.mix, s.gain];

// ---- The pictures' arithmetic (modal.rs base_ratio, stretched_ratio and tune) ----

const MEMBRANE = [1, 1.5933, 2.1355, 2.2954, 2.6531, 2.9173, 3.1555, 3.5001, 3.5985, 3.6475, 4.0589, 4.1317, 4.2304, 4.601, 4.6101, 4.8319];
const PLATE = [1, 2.5, 4, 5, 6.5, 8.5, 9, 10, 12.5, 13, 14.5, 16, 17, 18.5, 20, 20.5];
// Mode k's frequency over the fundamental (k from 0; the first 16 of the tables).
export function modeRatio(body, k, inharmonicity = 0) {
  const beam = (j) => ((2 * j + 1) / 3) ** 2;
  const r = {
    string: k + 1,
    beam: beam(k + 1) / beam(1),
    marimba: [1, 4, 10][k] ?? (10 * beam(k)) / beam(3),
    membrane: MEMBRANE[Math.min(k, 15)],
    plate: PLATE[Math.min(k, 15)],
    pipe: 2 * k + 1,
  }[body] ?? k + 1;
  const b = inharmonicity * Math.abs(inharmonicity) * 0.02;
  return r * Math.sqrt(Math.max(0.25, 1 + b * (k + 1) ** 2));
}
// Mode k's level before the strike (position and brightness), as modal.rs tune sets it.
export const modeLevel = (s, k) => Math.abs(Math.cos(Math.PI * s.position * k)) * modeRatio(s.body, k, s.inharmonicity) ** (-(1 - s.brightness) * 1.5);
// A body's T60 for its decay, seconds (modal.rs BankSettings::t60).
export const bankSeconds = (decay) => 0.03 * 1000 ** decay;

// Draws a body's modes as bars on a log-ratio line (up to 16 times the fundamental), odd and
// even modes in two shades: the cards' picture.
export function drawModes(pic, s, grid, colors = ['#5ee3a1', '#3b8f6c']) {
  const g = pic.getContext('2d');
  const W = pic.width, H = pic.height, r = globalThis.devicePixelRatio || 1;
  grid(g, W, H, false);
  for (let k = 0; k < Math.min(s.modes, 32); k++) {
    const ratio = modeRatio(s.body, k, s.inharmonicity);
    if (ratio > 16) break;
    const px = (Math.log2(ratio) / 4) * (W - 4 * r) + 2 * r;
    const hgt = Math.max(r, modeLevel(s, k) * (H - 6 * r));
    g.fillStyle = colors[k % 2];
    g.fillRect(px - r, H - 2 * r - hgt, 2 * r, hgt);
  }
}

// Factory presets: [name, settings]. A Drum Synth kit puts one voice on each pad of a Drum Rack.
export const FACTORY_DRUM_SYNTH = [
  ['808 Kick', { voice: 'kick', model: 0, tune: -2, tone: 0.3, decay: 0.75, a: 0.5, b: 0.2 }],
  ['909 Kick', { voice: 'kick', model: 1, tone: 0.55, decay: 0.45, a: 0.3, b: 0.7, c: 0.3 }],
  ['Sub Boom', { voice: 'kick', model: 0, tune: -5, tone: 0.1, decay: 0.95, a: 0.2, b: 0 }],
  ['Dirty Kick', { voice: 'kick', model: 1, tone: 0.7, decay: 0.35, a: 0.9, b: 0.9, c: 0.15 }],
  ['808 Snare', { voice: 'snare', model: 0, tone: 0.45, decay: 0.4, a: 0.65 }],
  ['909 Snare', { voice: 'snare', model: 1, tone: 0.5, decay: 0.45, a: 0.7, b: 0.4 }],
  ['Rim Snare', { voice: 'snare', model: 0, tune: 7, tone: 0.9, decay: 0.15, a: 0.2 }],
  ['Closed Hat', { voice: 'hihat', model: 0, tone: 0.75, decay: 0.2, a: 0.15 }],
  ['Open Hat', { voice: 'hihat', model: 0, tone: 0.7, decay: 0.7, a: 0.2 }],
  ['Ring Hat', { voice: 'hihat', model: 1, tone: 0.8, decay: 0.35, a: 0.3 }],
  ['808 Clap', { voice: 'clap', model: 0, tone: 0.45, decay: 0.45, a: 0.4, b: 0.5, c: 0.6 }],
  ['Tight Clap', { voice: 'clap', model: 1, tone: 0.6, decay: 0.2, a: 0.2, b: 0.3, c: 0.4 }],
  ['Low Tom', { voice: 'tom', model: 0, tune: -5, decay: 0.6, a: 0.5, b: 0.2 }],
  ['High Tom', { voice: 'tom', model: 0, tune: 5, decay: 0.5, a: 0.5, b: 0.2 }],
  ['Synth Tom', { voice: 'tom', model: 1, decay: 0.55, a: 0.8, b: 0.1 }],
  ['Crash', { voice: 'cymbal', model: 1, tone: 0.8, decay: 0.8, a: 0.35 }],
  ['Ride', { voice: 'cymbal', model: 0, tune: 5, tone: 0.85, decay: 0.75, a: 0.1 }],
  ['Cowbell', { voice: 'perc', model: 0, decay: 0.3, a: 0.5, b: 0.4 }],
  ['Rimshot', { voice: 'perc', model: 1, tone: 0.6, decay: 0.2, a: 0.6, b: 0.5 }],
  // M22: the new models (a Drum Synth of Live 13's breadth: 24 engines).
  ['FM Kick', { voice: 'kick', model: 2, tone: 0.4, decay: 0.55, a: 0.15, b: 0.5, c: 0.5 }],
  ['Boom FM', { voice: 'kick', model: 2, tune: -3, tone: 0.1, decay: 0.85, a: 0.3, b: 0.2, c: 0.3 }],
  ['Noise Snare', { voice: 'snare', model: 2, tone: 0.55, decay: 0.45, a: 0.7, b: 0.5 }],
  ['Brush Snare', { voice: 'snare', model: 2, tone: 0.35, decay: 0.6, a: 0.9, b: 0.15 }],
  ['Noise Hat', { voice: 'hihat', model: 2, tone: 0.6, decay: 0.15, a: 0.2 }],
  ['Open Noise Hat', { voice: 'hihat', model: 2, tone: 0.55, decay: 0.55, a: 0.35 }],
  ['Modal Tom', { voice: 'tom', model: 2, tone: 0.5, decay: 0.6, a: 0.4, b: 0.2 }],
  ['Hand Drum', { voice: 'tom', model: 2, tune: 7, tone: 0.8, decay: 0.4, a: 0.2, b: 0.4 }],
  ['FM Crash', { voice: 'cymbal', model: 2, tone: 0.5, decay: 0.8, a: 0.3 }],
  ['FM Ride', { voice: 'cymbal', model: 2, tune: -5, tone: 0.7, decay: 0.7, a: 0.05 }],
  ['Clave', { voice: 'perc', model: 2, tone: 0.7, decay: 0.3 }],
  ['Conga', { voice: 'perc', model: 3, decay: 0.45, a: 0.5, b: 0.3 }],
  ['Low Conga', { voice: 'perc', model: 3, tune: -5, decay: 0.55, a: 0.4, b: 0.2 }],
  ['Shaker', { voice: 'perc', model: 4, tone: 0.6, decay: 0.25, a: 0.3, b: 0.5 }],
  ['Clang', { voice: 'perc', model: 5, tone: 0.6, decay: 0.45, a: 0.4, b: 0.5 }],
  ['Laser Zap', { voice: 'perc', model: 6, tone: 0.2, decay: 0.3, a: 0.6, b: 0.4 }],
  // M25: Live 13's nine sound types and the new models; more variety on the old ones.
  ['Vintage Kick', { voice: 'kick', model: 3, tone: 0.35, decay: 0.45, a: 0.4, b: 0.3 }],
  ['Vintage Kick Short', { voice: 'kick', model: 3, tone: 0.5, decay: 0.2, a: 0.6, b: 0.2 }],
  ['Vintage Kick Boom', { voice: 'kick', model: 3, tune: -3, tone: 0.25, decay: 0.8, a: 0.3, b: 0.5 }],
  ['Vintage Kick Warm', { voice: 'kick', model: 3, tone: 0.15, decay: 0.55, a: 0.2, b: 0.1 }],
  ['Analog Kick Long', { voice: 'kick', model: 0, tune: -3, tone: 0.25, decay: 0.9, a: 0.4, b: 0.15 }],
  ['Analog Kick Short', { voice: 'kick', model: 0, tone: 0.45, decay: 0.3, a: 0.6, b: 0.3 }],
  ['Analog Kick Pillow', { voice: 'kick', model: 0, tone: 0.1, decay: 0.6, a: 0.2, b: 0.1 }],
  ['Analog Bass Kick', { voice: 'kick', model: 0, tune: -7, key: 1, tone: 0.2, decay: 0.95, a: 0.3, b: 0.05 }],
  ['Punchy Kick', { voice: 'kick', model: 1, tone: 0.6, decay: 0.5, a: 0.5, b: 0.8, c: 0.5 }],
  ['Clicky Kick', { voice: 'kick', model: 1, tone: 0.9, decay: 0.35, a: 0.2, b: 0.6, c: 0.2 }],
  ['Huge Kick', { voice: 'kick', model: 1, tune: -4, tone: 0.45, decay: 0.8, a: 0.6, b: 0.9, c: 0.6 }],
  ['Soft Kick', { voice: 'kick', model: 1, tone: 0.2, decay: 0.4, a: 0.1, b: 0.3, c: 0.2 }],
  ['Stone Kick', { voice: 'kick', model: 1, tone: 0.75, decay: 0.25, a: 1, b: 1, c: 0.1 }],
  ['Driven Bass Kick', { voice: 'kick', model: 1, tune: -5, key: 1, decay: 0.9, a: 0.8, b: 0.7, c: 0.4 }],
  ['Acoustic Snare', { voice: 'snare', model: 3, tone: 0.5, decay: 0.45, a: 0.7, b: 0.5, c: 0.5 }],
  ['Acoustic Snare Fat', { voice: 'snare', model: 3, tune: -3, tone: 0.35, decay: 0.6, a: 0.6, b: 0.3, c: 0.7 }],
  ['Acoustic Snare Tight', { voice: 'snare', model: 3, tune: 4, tone: 0.6, decay: 0.3, a: 0.8, b: 0.9, c: 0.4 }],
  ['Acoustic Snare Ringing', { voice: 'snare', model: 3, tone: 0.5, decay: 0.7, a: 0.4, b: 0.4, c: 0.95 }],
  ['Snare No Wires', { voice: 'snare', model: 3, tone: 0.4, decay: 0.5, a: 0, b: 0.5, c: 0.8 }],
  ['Modal Snare', { voice: 'snare', model: 4, tone: 0.6, decay: 0.4, a: 0.5, b: 0.3 }],
  ['Modal Snare High', { voice: 'snare', model: 4, tune: 7, tone: 0.75, decay: 0.3, a: 0.6, b: 0.5 }],
  ['Modal Snare Damped', { voice: 'snare', model: 4, tone: 0.5, decay: 0.35, a: 0.4, b: 0.9 }],
  ['Snappy Snare', { voice: 'snare', model: 1, tone: 0.6, decay: 0.4, a: 0.95, b: 0.3 }],
  ['Static Snare', { voice: 'snare', model: 2, tone: 0.8, decay: 0.35, a: 1, b: 0.1 }],
  ['Rim Bright', { voice: 'rim', model: 0, tone: 0.8, decay: 0.15, a: 0.7, b: 0.6 }],
  ['Rim Dampened', { voice: 'rim', model: 0, tone: 0.45, decay: 0.05, a: 0.4, b: 0.3 }],
  ['Rim Hollow', { voice: 'rim', model: 0, tune: -5, tone: 0.5, decay: 0.35, a: 0.9, b: 0.2 }],
  ['Stick Rim', { voice: 'rim', model: 1, tone: 0.7, decay: 0.25, a: 0.5, b: 0.6 }],
  ['Woody Rim', { voice: 'rim', model: 1, tune: -4, tone: 0.45, decay: 0.35, a: 0.8, b: 0.3 }],
  ['Side Stick', { voice: 'rim', model: 1, tune: 3, tone: 0.8, decay: 0.15, a: 0.3, b: 0.8 }],
  ['Closed Hat Tight', { voice: 'hihat', model: 0, tone: 0.8, decay: 0.12, a: 0.1 }],
  ['Closed Hat Dark', { voice: 'hihat', model: 0, tone: 0.5, decay: 0.2, a: 0.15 }],
  ['Closed Hat Soft', { voice: 'hihat', model: 1, tone: 0.6, decay: 0.15, a: 0.4 }],
  ['Closed Hat Needle', { voice: 'hihat', model: 2, tone: 0.95, decay: 0.08, a: 0.5 }],
  ['Open Hat Sizzle', { voice: 'hihat', model: 1, tone: 0.85, decay: 0.6, a: 0.5 }],
  ['Open Hat Dark', { voice: 'hihat', model: 0, tone: 0.45, decay: 0.65, a: 0.25 }],
  ['Open Hat Shake', { voice: 'hihat', model: 2, tone: 0.7, decay: 0.45, a: 0.1 }],
  ['Digital Hat', { voice: 'hihat', model: 3, tone: 0.6, decay: 0.2, a: 0.5, b: 0.4 }],
  ['Digital Hat Crushed', { voice: 'hihat', model: 3, tone: 0.5, decay: 0.25, a: 0.9, b: 0.8 }],
  ['Digital Hat Warm', { voice: 'hihat', model: 3, tone: 0.3, decay: 0.15, a: 0.3, b: 0.6 }],
  ['Digital Open Hat', { voice: 'hihat', model: 3, tone: 0.6, decay: 0.6, a: 0.4, b: 0.3 }],
  ['Spark Hat', { voice: 'hihat', model: 4, tone: 0.7, decay: 0.3, a: 0.7, b: 0.2 }],
  ['Spark Grit', { voice: 'hihat', model: 4, tone: 0.5, decay: 0.15, a: 0.4, b: 0.8 }],
  ['Spark Crackle', { voice: 'hihat', model: 4, tone: 0.6, decay: 0.6, a: 0.3, b: 0.5 }],
  ['Clap Loose', { voice: 'clap', model: 0, tone: 0.45, decay: 0.55, a: 0.9, b: 0.6, c: 0.8 }],
  ['Clap Bright', { voice: 'clap', model: 1, tone: 0.75, decay: 0.3, a: 0.4, b: 0.4, c: 0.6 }],
  ['Clap Long', { voice: 'clap', model: 0, tone: 0.5, decay: 0.85, a: 0.5, b: 0.8, c: 0.6 }],
  ['Clap Warm Short', { voice: 'clap', model: 0, tone: 0.3, decay: 0.15, a: 0.3, b: 0.3, c: 0.5 }],
  ['Guiro', { voice: 'clap', model: 2, tone: 0.5, decay: 0.4, a: 0.5, b: 0.5, c: 0.3 }],
  ['Guiro Short', { voice: 'clap', model: 2, tone: 0.55, decay: 0.15, a: 0.7, b: 0.6, c: 0.2 }],
  ['Guiro Long', { voice: 'clap', model: 2, tone: 0.45, decay: 0.8, a: 0.4, b: 0.4, c: 0.4 }],
  ['Marbles', { voice: 'clap', model: 3, tone: 0.6, decay: 0.4, a: 0.7, b: 0.3 }],
  ['Woodpecker', { voice: 'clap', model: 3, tune: -5, tone: 0.3, decay: 0.2, a: 0.9, b: 0.1 }],
  ['Spinning Coin', { voice: 'clap', model: 3, tune: 7, tone: 0.8, decay: 0.6, a: 0.92, b: 0.6 }],
  ['Mid Tom', { voice: 'tom', model: 0, decay: 0.55, a: 0.5, b: 0.2 }],
  ['Floor Tom', { voice: 'tom', model: 0, tune: -9, decay: 0.75, a: 0.4, b: 0.3 }],
  ['Tight Tom', { voice: 'tom', model: 1, tune: 3, decay: 0.35, a: 0.6, b: 0.2 }],
  ['Gritty Tom', { voice: 'tom', model: 1, tune: -4, decay: 0.5, a: 1, b: 0.6 }],
  ['Noisy Tom', { voice: 'tom', model: 0, decay: 0.5, a: 0.5, b: 0.9 }],
  ['Rumbling Tom', { voice: 'tom', model: 2, tune: -3, tone: 0.7, decay: 0.7, a: 0.8, b: 0.5 }],
  ['Bongo', { voice: 'perc', model: 7, tone: 0.6, decay: 0.3, a: 0.4, b: 0.4 }],
  ['Bongo Heavy', { voice: 'perc', model: 7, tune: -4, tone: 0.45, decay: 0.45, a: 0.6, b: 0.6 }],
  ['Bongo Smooth', { voice: 'perc', model: 7, tone: 0.35, decay: 0.35, a: 0.2, b: 0.1 }],
  ['Timpani', { voice: 'perc', model: 8, tone: 0.5, decay: 0.7, a: 0.5, b: 0.4 }],
  ['Timpani Hard', { voice: 'perc', model: 8, tune: 5, tone: 0.3, decay: 0.6, a: 0.5, b: 0.8 }],
  ['Timpani Glide', { voice: 'perc', model: 8, tone: 0.5, decay: 0.8, a: 0.9, b: 0.5 }],
  ['Simple Drum', { voice: 'perc', model: 9, tone: 0.3, decay: 0.35, a: 0.5, b: 0.3 }],
  ['Simple Hand Drum', { voice: 'perc', model: 9, tune: 5, tone: 0.2, decay: 0.25, a: 0.3, b: 0.6 }],
  ['Simple Noise Drum', { voice: 'perc', model: 9, tone: 0.5, decay: 0.3, a: 0.2, b: 1 }],
  ['Perc Block', { voice: 'perc', model: 9, tune: 12, tone: 0.6, decay: 0.12, a: 0.1, b: 0.2 }],
  ['Cowbell Short', { voice: 'perc', model: 0, decay: 0.15, a: 0.5, b: 0.4 }],
  ['Cowbell Long', { voice: 'perc', model: 0, decay: 0.6, a: 0.5, b: 0.5 }],
  ['Shaker Long', { voice: 'perc', model: 4, tone: 0.5, decay: 0.5, a: 0.6, b: 0.4 }],
  ['Crash Bright', { voice: 'cymbal', model: 1, tone: 0.95, decay: 0.75, a: 0.4 }],
  ['China', { voice: 'cymbal', model: 0, tune: -3, tone: 0.7, decay: 0.55, a: 0.6 }],
  ['Ride Long', { voice: 'cymbal', model: 0, tune: 5, tone: 0.85, decay: 0.95, a: 0.05 }],
  ['Digital Cymbal', { voice: 'cymbal', model: 3, tone: 0.6, decay: 0.6, a: 0.4, b: 0.4 }],
  ['Trash Lid', { voice: 'cymbal', model: 3, tone: 0.4, decay: 0.45, a: 0.85, b: 0.75 }],
  ['Digital Ride', { voice: 'cymbal', model: 3, tune: 4, tone: 0.8, decay: 0.8, a: 0.3, b: 0.2 }],
  ['FM Plink', { voice: 'fx', model: 0, tone: 0.6, decay: 0.3, a: 0.4, b: 0.6, c: 0 }],
  ['FM Bass Thud', { voice: 'fx', model: 0, tune: -12, tone: 0.4, decay: 0.45, a: 0.1, b: 0.5, c: 0 }],
  ['FM Robot', { voice: 'fx', model: 0, tune: 5, tone: 0.8, decay: 0.5, a: 0.85, b: 0.9, c: 0.3 }],
  ['FM Wobble Tone', { voice: 'fx', model: 0, tone: 0.5, decay: 0.7, a: 0.3, b: 0.3, c: 0.8 }],
  ['Drip', { voice: 'fx', model: 1, tone: 0.3, decay: 0.25, a: 0.5, b: 0 }],
  ['Drips', { voice: 'fx', model: 1, tone: 0.5, decay: 0.3, a: 0.6, b: 0.75 }],
  ['Liquid Glide', { voice: 'fx', model: 1, tune: -5, tone: 0.4, decay: 0.6, a: 0.9, b: 0.25 }],
  ['Metal Halo', { voice: 'fx', model: 2, tone: 0.5, decay: 0.85, a: 0.2, b: 0 }],
  ['Metal Growl', { voice: 'fx', model: 2, tune: -7, tone: 0.6, decay: 0.6, a: 0.7, b: 0.9 }],
  ['Metal Hand Drum', { voice: 'fx', model: 2, tune: -12, tone: 0.3, decay: 0.35, a: 0.4, b: 0.2 }],
  ['Laser', { voice: 'fx', model: 3, tone: 0.3, decay: 0.3, a: 0.6, b: 0.3, c: 0 }],
  ['Laser Ring', { voice: 'fx', model: 3, tone: 0.5, decay: 0.4, a: 0.8, b: 0.5, c: 0.8 }],
  ['Blaster', { voice: 'fx', model: 3, tune: -12, tone: 0.9, decay: 0.25, a: 1, b: 0.1, c: 0.3 }],
  ['Noise Sweep Down', { voice: 'fx', model: 4, tone: 0.2, decay: 0.6, a: 0.1, b: 0.5 }],
  ['Noise Riser', { voice: 'fx', model: 4, tune: -12, tone: 0.3, decay: 0.8, a: 0.95, b: 0.6 }],
  ['Wind Burst', { voice: 'fx', model: 4, tone: 0.6, decay: 0.45, a: 0.4, b: 0.1 }],
];
// The Drum Synth Kit: pad note (C1 = 36 up, General MIDI places) to a FACTORY_DRUM_SYNTH name.
export const DRUM_SYNTH_KIT = [[36, '808 Kick'], [37, 'Rimshot'], [38, '808 Snare'], [39, '808 Clap'], [41, 'Low Tom'], [42, 'Closed Hat'], [45, 'High Tom'], [46, 'Open Hat'], [49, 'Crash'], [51, 'Ride'], [56, 'Cowbell']];

export const FACTORY_MALLET = [
  ['Marimba', { body: 'marimba', material: 0.2, brightness: 0.5, decay: 0.45, position: 0.25, stiffness: 0.45 }],
  ['Vibraphone', { body: 'marimba', material: 0.85, brightness: 0.55, decay: 0.75, position: 0.2, stiffness: 0.35, release: 0.8 }],
  ['Glass Beam', { body: 'beam', material: 0.95, brightness: 0.8, decay: 0.7, inharmonicity: 0.15, stiffness: 0.8 }],
  ['Steel Drum', { body: 'membrane', material: 0.7, brightness: 0.6, decay: 0.5, inharmonicity: -0.2, position: 0.4 }],
  ['Kalimba', { body: 'beam', material: 0.5, brightness: 0.45, decay: 0.5, position: 0.1, stiffness: 0.6 }],
  ['Bowed Plate', { body: 'plate', material: 0.9, brightness: 0.7, decay: 0.85, mallet: 0, noise: 1, noiseColor: 0.6, noiseAttack: 0.5, noiseDecay: 0.9, release: 0.5 }],
  ['Sympathetic Harp', { body: 'string', material: 0.5, brightness: 0.6, decay: 0.7, position: 0.15, sympathetic: 0.6, release: 0.9 }],
  ['Tubular Bell', { body: 'pipe', material: 1, brightness: 0.7, decay: 0.9, inharmonicity: 0.3, stiffness: 0.9 }],
];
export const FACTORY_MODAL_FX = [
  ['String Body', { body: 'string', note: 48, decay: 0.5, mix: 0.4 }],
  ['Metal Plate', { body: 'plate', note: 43, material: 0.9, decay: 0.7, mix: 0.35 }],
  ['Drum Shell', { body: 'membrane', note: 40, material: 0.3, decay: 0.35, mix: 0.3 }],
  ['Tuned Pipes', { body: 'pipe', note: 55, material: 0.6, decay: 0.6, brightness: 0.4, mix: 0.5 }],
];
