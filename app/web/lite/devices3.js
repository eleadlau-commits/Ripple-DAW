// Round three devices' cards: Auto Pan, Beat Repeat, Grain Delay, Amp, Cabinet, Corpus, Spectral
// Resonator and Spectral Time (spread into devices.js EFFECT_CARDS). Built from devices.js's own
// pieces (kit) like devices2.js, so they look and behave like the rest: every value is a number
// box you drag, which sounds while you drag and makes one undo step when let go. Each card has a
// picture of what it does, worked out by fx3curves.js from the engine's own arithmetic.

import * as L from '../../../core/lite.js';
import { freqAt } from './eqcurve.js';
import {
  autoPanGains, repeatSlices, repeatTriggers, stackDb, cabinetSections, cabinetDb, corpusModes, corpusT60,
  resonatorPartials, spectralDelayAt,
} from './fx3curves.js';

const hz = (f) => (Math.abs(f) >= 1000 ? `${(f / 1000).toFixed(Math.abs(f) >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const pct = (v) => `${Math.round(v * 100)}%`;
const st = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} st`;
const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;
const deg = (v) => `${Math.round(v)}°`;
const NOTE = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const noteName = (n) => { const r = Math.round(n); const c = Math.round((n - r) * 100); return `${NOTE[((r % 12) + 12) % 12]}${Math.floor(r / 12) - 2}${c ? ` ${c > 0 ? '+' : ''}${c}c` : ''}`; };
// A length in sixteenths: bars, beats or sixteenths, whichever is whole.
const sixteenths = (v) => { const n = Math.round(v); return n % 16 === 0 ? `${n / 16} bar${n > 16 ? 's' : ''}` : n % 4 === 0 ? `${n / 4} beat${n > 4 ? 's' : ''}` : `${n}/16`; };
const offsetShow = (v) => `${Math.round(v)}/16`;

// Note values in beats (T triplet, . dotted), per control.
export const REPEAT_INTERVALS = [[0.125, '1/32'], [0.25, '1/16'], [0.5, '1/8'], [1, '1/4'], [2, '1/2'], [4, '1 bar'], [8, '2 bars'], [16, '4 bars']];
export const REPEAT_GRIDS = [[0.125, '1/32'], [1 / 6, '1/16T'], [0.25, '1/16'], [1 / 3, '1/8T'], [0.5, '1/8'], [2 / 3, '1/4T'], [1, '1/4'], [2, '1/2'], [4, '1 bar']];
export const GRAIN_TIMES = [[0.125, '1/32'], [1 / 6, '1/16T'], [0.25, '1/16'], [1 / 3, '1/8T'], [0.375, '1/16.'], [0.5, '1/8'], [2 / 3, '1/4T'], [0.75, '1/8.'], [1, '1/4'], [1.5, '1/4.'], [2, '1/2']];
export const SPECTRAL_TIMES = [...GRAIN_TIMES, [3, '1/2.'], [4, '1 bar']];
export const FREEZE_TIMES = [[0.25, '1/16'], [0.5, '1/8'], [1, '1/4'], [2, '1/2'], [4, '1 bar'], [8, '2 bars'], [16, '4 bars']];
const nearest = (list, beats) => list.reduce((best, [b], i) => (Math.abs(b - beats) < Math.abs(list[best][0] - beats) ? i : best), 0);

const SHAPE_NAMES = { sine: 'Sine', triangle: 'Triangle', sawUp: 'Saw up', sawDown: 'Saw down', square: 'Square', random: 'Random' };
const MIX_NAMES = { mix: 'Mix', insert: 'Insert', gate: 'Gate' };
const MODEL_NAMES = { clean: 'Clean', boost: 'Boost', blues: 'Blues', rock: 'Rock', lead: 'Lead', heavy: 'Heavy', bass: 'Bass' };
const SPEAKER_NAMES = { '1x12': '1x12', '2x12': '2x12', '4x12': '4x12', '4x10': '4x10', '4x10bass': '4x10 Bass' };
const MIC_NAMES = { dynamic: 'Dynamic', condenser: 'Condenser' };
const POSITION_NAMES = { near: 'Near on-axis', offAxis: 'Near off-axis', far: 'Far' };
const BODY_NAMES = { beam: 'Beam', marimba: 'Marimba', string: 'String', membrane: 'Membrane', plate: 'Plate', pipe: 'Pipe', tube: 'Tube' };
const RATIO_NAMES = { membrane: 'Tension', plate: 'Ratio', pipe: 'Opening' };

export function soundCards3(kit) {
  const { h, device, fxKit, param, scope, grid, line, xOfFreq } = kit;
  const group = (title, ...els) => {
    const g = h('div', 'params');
    if (title) g.append(h('small', 'dev-group', title));
    g.append(...els.filter(Boolean));
    return g;
  };
  const buttons = (...els) => { const b = h('div', 'dev-buttons'); b.append(...els); return b; };
  // A note value from a list (synced times), as one knob over the list.
  const steps = (x, live, commit, title, label, key, list, reset) => param(label, {
    get: () => nearest(list, x[key]), set: (v) => live(key, list[Math.round(v)][0]),
    commit: (v) => commit(title, key, list[Math.round(v)][0]), min: 0, max: list.length - 1, step: 0.05,
    reset: nearest(list, reset), show: (v) => list[Math.round(v)][1],
  });
  // A held button: on while pressed (heard at once, no undo step), off when let go.
  const hold = (text, key, live, hint) => {
    const b = h('button', 'dev-on text hold', text);
    b.title = hint;
    b.dataset.hold = key;
    const up = () => { b.classList.remove('on'); live(key, false); };
    b.onpointerdown = (e) => { e.stopPropagation(); b.setPointerCapture?.(e.pointerId); b.classList.add('on'); live(key, true); };
    b.onpointerup = up;
    b.onpointercancel = up;
    b.onclick = (e) => e.stopPropagation();
    return b;
  };
  const card = (d, pic, first, ...rest) => {
    const pics = h('div', 'fx-pics');
    pics.append(pic, first);
    const body = h('div', 'plug-body');
    body.append(pics, ...rest);
    d.append(body);
    return d;
  };
  // A frequency picture's curve in dB, ±range.
  const dbY = (H, range) => (v) => H / 2 - (Math.max(-range, Math.min(range, v)) / range) * (H / 2 - 3);
  const on = (s, a, b = '#5b6070') => (s.on ? a : b);

  return {
    // Auto Pan: the left and right levels over two cycles.
    autoPan(x, live, commit) {
      const d = device('Auto Pan', 'autopan', x.on, () => commit('Auto Pan on/off', 'on', !x.on));
      const pic = scope('autopan-wave', 200, 56);
      pic.title = 'The left (bright) and right (faint) levels over two cycles';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H, false);
        const y = (v) => H - 3 - v * (H - 6);
        line(g, W, (fx) => autoPanGains(s, 2 * fx)[1], y, on(s, '#3b6c8f'), 1.5);
        line(g, W, (fx) => autoPanGains(s, 2 * fx)[0], y, on(s, '#5ee3a1'));
      };
      const { num, choice, flag, rate } = fxKit(x, live, commit, 'Auto Pan', draw);
      const lfo = group('LFO',
        num('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        rate('Rate', 'rate', 'beats', x.sync),
        choice('Shape', 'shape', L.LFO_SHAPES, SHAPE_NAMES, 'The LFO’s wave'),
        num('Push', 'push', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value'), flag('Invert', 'invert', 'Turn the wave upside down')),
      );
      const stereo = group('Stereo',
        num('Phase', 'phase', { min: 0, max: 360, step: 0.5, reset: 180, show: deg }),
        num('Offset', 'offset', { min: 0, max: 360, step: 0.5, reset: 0, show: deg }),
      );
      card(d, pic, lfo, stereo);
      draw(x);
      return d;
    },

    // Beat Repeat: a span of the song with its triggers, and one trigger's slices.
    beatRepeat(x, live, commit) {
      const d = device('Beat Repeat', 'beatrepeat', x.on, () => commit('Beat Repeat on/off', 'on', !x.on));
      const pic = scope('repeat-slices', 220, 60);
      pic.title = 'Above: where it may trigger in a bar (or the interval). Below: one trigger’s slices, quieter and lower as they repeat';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height, r = devicePixelRatio;
        grid(g, W, H, false);
        const span = Math.max(4, s.interval);
        g.fillStyle = on(s, '#c58cff');
        for (const b of repeatTriggers(s, span)) g.fillRect((b / span) * W - r, 2 * r, 2 * r, H / 2 - 6 * r);
        const sl = repeatSlices(s);
        const total = s.gate / 4;
        sl.forEach((p, k) => {
          const x0 = (p.at / total) * W, w = Math.max(r, (p.len / total) * W - r);
          const hgt = p.gain * (H / 2 - 4 * r);
          // Lower repeats are drawn cooler.
          const t = Math.min(1, -p.semis / 24);
          g.fillStyle = s.on ? (k === 0 && s.mixMode === 'mix' ? '#3b4a5c' : `rgb(${Math.round(94 + 60 * (1 - t))}, ${Math.round(227 - 80 * t)}, ${Math.round(161 + 90 * t)})`) : '#5b6070';
          g.fillRect(x0, H - 2 * r - hgt, w, hgt);
        });
      };
      const { num, choice, flag } = fxKit(x, live, commit, 'Beat Repeat', draw);
      const st8 = (label, key, list, reset) => steps(x, (k, v) => { live(k, v); draw({ ...x, [k]: v }); }, commit, 'Beat Repeat', label, key, list, reset);
      const timing = group('Timing',
        st8('Interval', 'interval', REPEAT_INTERVALS, 4),
        num('Offset', 'offset', { min: 0, max: 15, step: 0.05, reset: 8, show: offsetShow }),
        num('Gate', 'gate', { min: 1, max: 64, step: 0.1, reset: 8, show: sixteenths }),
        num('Chance', 'chance', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        buttons(hold('Repeat', 'repeat', live, 'Hold to repeat now, whatever the interval and chance')),
      );
      const slices = group('Slices',
        st8('Grid', 'grid', REPEAT_GRIDS, 0.25),
        num('Variation', 'variation', { min: 0, max: 10, step: 0.02, reset: 0, show: (v) => v.toFixed(1) }),
        buttons(flag('Auto', 'auto', 'Vary the grid on every slice, not once per trigger')),
        num('Pitch', 'pitch', { min: -48, max: 0, step: 0.1, reset: 0, show: st }),
        num('Pitch decay', 'pitchDecay', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      );
      const out = group('Output',
        buttons(flag('Filter', 'filter', 'A band-pass on the repeats')),
        num('Freq', 'freq', { min: 50, max: 18000, step: 0.02, reset: 1000, show: hz, log: true }),
        num('Width', 'width', { min: 0.5, max: 9, step: 0.01, reset: 5, show: (v) => `${v.toFixed(1)} oct` }),
        num('Volume', 'volume', { min: -36, max: 6, step: 0.1, reset: 0, show: db }),
        num('Decay', 'decay', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        choice('Mix', 'mixMode', L.REPEAT_MIXES, MIX_NAMES, 'Mix: over the sound. Insert: in place of it while repeating. Gate: only the repeats'),
      );
      card(d, pic, timing, slices, out);
      draw(x);
      return d;
    },

    // Grain Delay: where the grains read (time and spray) and at what pitch.
    grainDelay(x, live, commit) {
      const d = device('Grain Delay', 'graindelay', x.on, () => commit('Grain Delay on/off', 'on', !x.on));
      const pic = scope('grain-cloud', 200, 64);
      pic.title = 'The grains: when they read (across, up to 2.5 s) and their pitch (up and down, +12 to -36 st)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height, r = devicePixelRatio;
        grid(g, W, H, false);
        const t0 = s.sync ? s.beats * 0.5 : s.time / 1000; // a beat as 0.5 s for the picture
        const xOf = (sec) => Math.min(1, sec / 2.5) * W;
        const yOf = (semis) => ((12 - semis) / 48) * H;
        g.fillStyle = s.on ? 'rgba(70, 209, 224, 0.12)' : 'rgba(91, 96, 112, 0.12)';
        const spread = 12 * s.random;
        g.fillRect(xOf(t0), yOf(Math.min(12, s.pitch + spread)), Math.max(r, xOf(t0 + s.spray / 1000) - xOf(t0)), Math.max(r, yOf(Math.max(-36, s.pitch - spread)) - yOf(Math.min(12, s.pitch + spread))));
        // Grains as dots: a fixed scatter, as many as a fifth of a second makes.
        let seed = 7;
        const rnd = () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
        g.fillStyle = on(s, '#46d1e0');
        const n = Math.min(60, Math.max(3, Math.round(s.freq / 3)));
        for (let i = 0; i < n; i++) {
          const px = xOf(t0 + (s.spray / 1000) * rnd());
          const py = yOf(Math.max(-36, Math.min(12, s.pitch + spread * (2 * rnd() - 1))));
          g.beginPath(); g.arc(px, py, 2 * r, 0, 2 * Math.PI); g.fill();
        }
      };
      const { num, flag } = fxKit(x, live, commit, 'Grain Delay', draw);
      const time = group('Delay',
        x.sync ? steps(x, (k, v) => { live(k, v); draw({ ...x, [k]: v }); }, commit, 'Grain Delay', 'Time', 'beats', GRAIN_TIMES, 0.5)
          : num('Time', 'time', { min: 1, max: 2000, step: 0.02, reset: 100, show: ms, log: true }),
        buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the time is a note value')),
        num('Feedback', 'feedback', { min: 0, max: 0.95, step: 0.005, reset: 0.3, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      );
      const grains = group('Grains',
        num('Frequency', 'freq', { min: 1, max: 150, step: 0.02, reset: 60, show: (v) => `${v < 10 ? v.toFixed(1) : Math.round(v)} Hz`, log: true }),
        num('Spray', 'spray', { min: 0, max: 500, step: 0.5, reset: 20, show: ms }),
        num('Pitch', 'pitch', { min: -36, max: 12, step: 0.05, reset: 0, show: st }),
        num('Random', 'random', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      );
      card(d, pic, time, grains);
      draw(x);
      return d;
    },

    // Amp: the tone stack's response for the model and knobs.
    amp(x, live, commit) {
      const d = device('Amp', 'amp', x.on, () => commit('Amp on/off', 'on', !x.on));
      const pic = scope('amp-stack', 200, 64);
      pic.title = 'The tone stack: what bass, middle and treble do (±18 dB)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H);
        line(g, W, (fx) => stackDb(s.model, s.bass, s.middle, s.treble, freqAt(fx)), dbY(H, 18), on(s, '#ffb547'));
      };
      const { num, choice } = fxKit(x, live, commit, 'Amp', draw);
      const amp = group('Amp',
        choice('Model', 'model', L.AMP_MODELS, MODEL_NAMES, 'The amp: how many gain stages, how hard, which tone stack'),
        num('Gain', 'gain', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Volume', 'volume', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      );
      const tone = group('Tone',
        num('Bass', 'bass', { min: 0, max: 1, step: 0.005, reset: 0.5, show: (v) => (v * 10).toFixed(1) }),
        num('Middle', 'middle', { min: 0, max: 1, step: 0.005, reset: 0.5, show: (v) => (v * 10).toFixed(1) }),
        num('Treble', 'treble', { min: 0, max: 1, step: 0.005, reset: 0.5, show: (v) => (v * 10).toFixed(1) }),
        num('Presence', 'presence', { min: 0, max: 1, step: 0.005, reset: 0.5, show: (v) => (v * 10).toFixed(1) }),
      );
      card(d, pic, amp, tone);
      draw(x);
      return d;
    },

    // Cabinet: the speaker and microphone's response.
    cabinet(x, live, commit) {
      const d = device('Cabinet', 'cabinet', x.on, () => commit('Cabinet on/off', 'on', !x.on));
      const pic = scope('cab-curve', 200, 64);
      pic.title = 'The cabinet and microphone’s response (±24 dB)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H);
        const secs = cabinetSections(s);
        const ref = cabinetDb(s, 1000, secs);
        line(g, W, (fx) => cabinetDb(s, freqAt(fx), secs) - ref, dbY(H, 24), on(s, '#ff7a90'));
      };
      const { num, choice } = fxKit(x, live, commit, 'Cabinet', draw);
      const cab = group('Cabinet',
        choice('Speaker', 'speaker', L.CABINET_SPEAKERS, SPEAKER_NAMES, 'The cabinet: its speakers'),
        choice('Mic', 'mic', L.CABINET_MICS, MIC_NAMES, 'A dynamic (a presence peak) or a condenser (an open top)'),
        choice('Position', 'position', L.CABINET_POSITIONS, POSITION_NAMES, 'Close on the cone, close off its axis (darker), or across the room'),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      );
      card(d, pic, cab);
      draw(x);
      return d;
    },

    // Corpus: the body's modes on a frequency scale.
    corpus(x, live, commit) {
      const d = device('Corpus', 'corpus', x.on, () => commit('Corpus on/off', 'on', !x.on));
      const pic = scope('corpus-modes', 200, 64);
      pic.title = 'The body’s modes: where they ring and how loud, as struck and heard (left pickup)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height, r = devicePixelRatio;
        grid(g, W, H);
        g.fillStyle = on(s, '#7d8cff');
        for (const m of corpusModes(s)) {
          const px = xOfFreq(Math.min(20000, Math.max(20, m.freq))) * W;
          const hgt = Math.max(r, m.level * (H - 6 * r));
          g.fillRect(px - r, H - 2 * r - hgt, 2 * r, hgt);
        }
      };
      const { num, choice } = fxKit(x, live, commit, 'Corpus', draw);
      const body = group('Body',
        choice('Body', 'body', L.CORPUS_BODIES, BODY_NAMES, 'What resonates'),
        num('Tune', 'freq', { min: 20, max: 4000, step: 0.02, reset: 220, show: hz, log: true }),
        num('Fine', 'fine', { min: -50, max: 50, step: 0.2, reset: 0, show: (v) => `${Math.round(v)} ct` }),
        num('Decay', 'decay', { min: 0, max: 1, step: 0.005, reset: 0.5, show: (v) => ms(corpusT60(v) * 1000) }),
        num('Material', 'material', { min: 0, max: 1, step: 0.005, reset: 0.3, show: (v) => (v < 0.15 ? 'Metal' : v > 0.75 ? 'Wood' : pct(v)) }),
        RATIO_NAMES[x.body] ? num(RATIO_NAMES[x.body], 'ratio', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }) : null,
        num('Inharm', 'inharmonic', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      );
      const strike = group('Strike',
        num('Hit', 'hit', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
        num('Listen L', 'listenL', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
        num('Listen R', 'listenR', { min: 0, max: 1, step: 0.005, reset: 0.7, show: pct }),
        num('Bright', 'brightness', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      );
      const io = group('Input and output',
        num('Filter', 'filterFreq', { min: 50, max: 16000, step: 0.02, reset: 1000, show: hz, log: true }),
        num('Width', 'filterWidth', { min: 0.5, max: 10, step: 0.01, reset: 10, show: (v) => (v >= 9.99 ? 'Open' : `${v.toFixed(1)} oct`) }),
        num('Bleed', 'bleed', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Gain', 'gain', { min: -36, max: 24, step: 0.1, reset: L.CORPUS_GAIN, show: db }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      );
      card(d, pic, body, strike, io);
      draw(x);
      return d;
    },

    // Spectral Resonator: the comb of partials.
    spectralResonator(x, live, commit) {
      const d = device('Spectral Resonator', 'spectralresonator', x.on, () => commit('Spectral Resonator on/off', 'on', !x.on));
      const pic = scope('resonator-comb', 200, 64);
      pic.title = 'The partials the sound resonates at (every unison voice)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height, r = devicePixelRatio;
        grid(g, W, H);
        g.fillStyle = on(s, '#5ee3a1');
        for (const p of resonatorPartials(s)) {
          const px = xOfFreq(Math.min(20000, p.freq)) * W;
          const hgt = Math.max(r, p.level * (H - 6 * r));
          g.fillRect(px - 0.5 * r, H - 2 * r - hgt, r, hgt);
        }
      };
      const { num } = fxKit(x, live, commit, 'Spectral Resonator', draw);
      const tune = group('Pitch',
        num('Pitch', 'pitch', { min: 24, max: 108, step: 0.05, reset: 48, show: noteName }),
        num('Harmonics', 'harmonics', { min: 1, max: 64, step: 0.1, reset: 24, show: (v) => String(Math.round(v)) }),
        num('Stretch', 'stretch', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
        num('Shift', 'shift', { min: -24, max: 24, step: 0.05, reset: 0, show: st }),
      );
      const color = group('Sound',
        num('Decay', 'decay', { min: 10, max: 20000, step: 0.03, reset: 800, show: ms, log: true }),
        num('Tilt', 'tilt', { min: -1, max: 1, step: 0.005, reset: -0.3, show: signed }),
        num('Sharp', 'sharpness', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
        num('Unison', 'unison', { min: 1, max: 4, step: 0.03, reset: 1, show: (v) => String(Math.round(v)) }),
        num('Detune', 'detune', { min: 0, max: 50, step: 0.1, reset: 12, show: (v) => `${Math.round(v)} ct` }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      );
      card(d, pic, tune, color);
      draw(x);
      return d;
    },

    // Spectral Time: each frequency's delay (left bright, right faint), and the freezer.
    spectralTime(x, live, commit) {
      const d = device('Spectral Time', 'spectraltime', x.on, () => commit('Spectral Time on/off', 'on', !x.on));
      const pic = scope('spectral-delay', 200, 64);
      pic.title = 'Each frequency’s delay (up to 2 s): left bright, right faint; gaps are masked off';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H);
        const sec = s.sync ? s.beats * 0.5 : s.time / 1000;
        const y = (v) => H - 3 - Math.min(1, v / 2) * (H - 6);
        if (s.delay) {
          line(g, W, (fx) => spectralDelayAt(s, sec, freqAt(fx), 1), y, on(s, '#3b6c8f'), 1.5);
          line(g, W, (fx) => spectralDelayAt(s, sec, freqAt(fx), 0), y, on(s, '#46d1e0'));
        }
        if (s.freeze) {
          g.fillStyle = s.on ? 'rgba(201, 208, 255, 0.18)' : 'rgba(91, 96, 112, 0.18)';
          g.fillRect(0, 0, W, H);
        }
      };
      const { num, flag } = fxKit(x, live, commit, 'Spectral Time', draw);
      const sync = (k, v) => { live(k, v); draw({ ...x, [k]: v }); };
      const freezer = group('Freezer',
        buttons(flag('Freeze', 'freeze', 'Hold the spectrum as it is now'), flag('Retrigger', 'retrigger', 'Freeze again on the beat while the song plays')),
        steps(x, sync, commit, 'Spectral Time', 'Every', 'freezeBeats', FREEZE_TIMES, 1),
        num('Fade', 'fade', { min: 0, max: 2000, step: 0.5, reset: 100, show: ms }),
      );
      const delay = group('Delay',
        buttons(flag('Delay', 'delay', 'The spectral delay on or off'), flag('Sync', 'sync', 'Follow the song’s tempo: the time is a note value')),
        x.sync ? steps(x, sync, commit, 'Spectral Time', 'Time', 'beats', SPECTRAL_TIMES, 0.5)
          : num('Time', 'time', { min: 20, max: 2000, step: 0.02, reset: 300, show: ms, log: true }),
        num('Feedback', 'feedback', { min: 0, max: 0.95, step: 0.005, reset: 0.5, show: pct }),
        num('Tilt', 'tilt', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
        num('Spray', 'spray', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Mask', 'mask', { min: -1, max: 1, step: 0.005, reset: 0, show: (v) => (Math.abs(v) < 0.005 ? 'All' : v > 0 ? `Highs ${pct(1 - v)}` : `Lows ${pct(1 + v)}`) }),
        num('Shift', 'shift', { min: -1000, max: 1000, step: 1, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v)} Hz` }),
        num('Stereo', 'stereo', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      );
      const out = group('Mix',
        num('Delay mix', 'delayMix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      );
      card(d, pic, freezer, delay, out);
      draw(x);
      return d;
    },
  };
}
