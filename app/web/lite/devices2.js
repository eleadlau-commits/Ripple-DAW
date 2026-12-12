// Round two devices' cards: Echo, Drum Buss, Roar, Shifter, Vocoder and Hybrid Reverb (effects,
// spread into devices.js EFFECT_CARDS), and the Drift and FM synths (instruments). Each card is
// built from devices.js's own pieces (kit), so they look and behave like the rest: every value
// is a number box you drag, which sounds while you drag and makes one undo step when let go.

import * as L from '../../../core/lite.js';

const hz = (f) => (Math.abs(f) >= 1000 ? `${(f / 1000).toFixed(Math.abs(f) >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const pct = (v) => `${Math.round(v * 100)}%`;
const st = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} st`;
const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;
const NOTE = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const noteName = (n) => `${NOTE[Math.round(n) % 12]}${Math.floor(Math.round(n) / 12) - 2}`;

// Echo times in beats, as note values (T triplet, . dotted).
export const ECHO_TIMES = [
  [1 / 16, '1/64'], [1 / 8, '1/32'], [1 / 6, '1/16T'], [0.25, '1/16'], [1 / 3, '1/8T'], [0.375, '1/16.'], [0.5, '1/8'],
  [2 / 3, '1/4T'], [0.75, '1/8.'], [1, '1/4'], [1.5, '1/4.'], [2, '1/2'], [3, '1/2.'], [4, '1 bar'], [8, '2 bars'],
];
const nearest = (list, beats) => list.reduce((best, [b], i) => (Math.abs(b - beats) < Math.abs(list[best][0] - beats) ? i : best), 0);

// The shape of each Roar curve (a picture; the engine's are band-limited and levelled).
const ROAR_CURVES = {
  soft: Math.tanh,
  tube: (v) => Math.tanh(v + 0.25 * v * v) - Math.tanh(0.25 * v * v) * 0.5,
  diode: (v) => (v > 0 ? 1 - Math.exp(-v) : 0.3 * Math.tanh(v)),
  hard: (v) => Math.max(-1, Math.min(1, v)),
  fold: (v) => Math.sin(v),
  triFold: (v) => { const p = (((v + 1) / 4) % 1 + 1) % 1; return 4 * Math.abs(p - 0.5) - 1; },
  rectify: (v) => Math.tanh(Math.abs(v)),
  fractal: (v) => Math.tanh(v) * 0.6 + 0.2 * Math.sin(2.2 * v) + 0.06 * Math.sin(9.1 * v),
  crush: (v) => Math.round(Math.tanh(v) * 6) / 6,
};
const ROAR_SHAPE_NAMES = { soft: 'Soft', tube: 'Tube', diode: 'Diode', hard: 'Hard', fold: 'Fold', triFold: 'Tri fold', rectify: 'Rectify', fractal: 'Fractal', crush: 'Crush' };
const ROAR_ROUTING_NAMES = { single: 'Single', serial: 'Serial', parallel: 'Parallel', midSide: 'Mid/Side', multiband: 'Multiband' };
const ROAR_FILTER_NAMES = { off: 'Off', lowpass: 'Low pass', bandpass: 'Band pass', highpass: 'High pass', notch: 'Notch' };

// Per FM algorithm: who modulates whom ([from, to] operator numbers) and who is heard (the
// engine's fm.rs MODULATORS and CARRIERS).
export const FM_WIRING = [
  { mods: [[4, 3], [3, 2], [2, 1]], out: [1] },
  { mods: [[3, 2], [4, 2], [2, 1]], out: [1] },
  { mods: [[3, 2], [2, 1], [4, 1]], out: [1] },
  { mods: [[4, 3], [3, 1], [2, 1]], out: [1] },
  { mods: [[2, 1], [4, 3]], out: [1, 3] },
  { mods: [[4, 1], [4, 2], [4, 3]], out: [1, 2, 3] },
  { mods: [[4, 3]], out: [1, 2, 3] },
  { mods: [], out: [1, 2, 3, 4] },
  { mods: [[4, 3], [3, 2]], out: [1, 2] },
  { mods: [[2, 1], [3, 1], [4, 1]], out: [1] },
  { mods: [[4, 2], [4, 3], [2, 1], [3, 1]], out: [1] },
];

export function soundCards(kit) {
  const { h, device, fxKit, param, scope, grid, line, sidechainSelect, xOfFreq } = kit;
  const group = (title, ...els) => {
    const g = h('div', 'params');
    if (title) g.append(h('small', 'dev-group', title));
    g.append(...els);
    return g;
  };
  const buttons = (...els) => { const b = h('div', 'dev-buttons'); b.append(...els); return b; };
  // A note-value time (synced) or milliseconds.
  const timeParam = (x, live, commit, title, label, beatsKey, msKey, synced) => (synced
    ? param(label, {
      get: () => nearest(ECHO_TIMES, x[beatsKey]), set: (v) => live(beatsKey, ECHO_TIMES[Math.round(v)][0]),
      commit: (v) => commit(title, beatsKey, ECHO_TIMES[Math.round(v)][0]), min: 0, max: ECHO_TIMES.length - 1, step: 0.05,
      reset: nearest(ECHO_TIMES, 0.75), show: (v) => ECHO_TIMES[Math.round(v)][1],
    })
    : param(label, { get: () => x[msKey], set: (v) => live(msKey, v), commit: (v) => commit(title, msKey, v), min: 1, max: 5000, step: 0.02, reset: 375, show: ms, log: true }));

  return {
    // Echo: a tape-style delay (two times, filters in the loop, wow and flutter, noise, a
    // reverb in or after the loop, ducking under the dry sound).
    echo(x, live, commit) {
      const d = device('Echo', 'echo', x.on, () => commit('Echo on/off', 'on', !x.on));
      const pic = scope('echo-taps', 200, 56);
      pic.title = 'The echoes as they fade: left above, right below';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H, false);
        const beat = 0.5; // seconds a beat, for the picture
        const tL = s.sync ? s.beatsL * beat : s.timeL / 1000;
        const tR = s.link ? tL : s.sync ? s.beatsR * beat : s.timeR / 1000;
        const span = Math.max(tL, tR) * 8;
        g.fillStyle = s.on ? '#5ee3a1' : '#5b6070';
        [[tL, -1], [tR, 1]].forEach(([t, side], c) => {
          let a = 1;
          for (let k = 1; k <= 12 && a > 0.02; k++) {
            const at = (s.mode === 'pingPong' ? (2 * k - 1 + c) * t / 2 : k * t) / span;
            if (at > 1) break;
            const hgt = a * (H / 2 - 3);
            g.fillRect(at * W - 1.5 * devicePixelRatio, side < 0 ? H / 2 - hgt : H / 2, 3 * devicePixelRatio, hgt);
            a *= Math.min(1, s.feedback);
          }
        });
      };
      const { num, choice, flag } = fxKit(x, live, commit, 'Echo', draw);
      const times = group('Time',
        timeParam(x, live, commit, 'Echo', x.link ? 'Time' : 'Left', 'beatsL', 'timeL', x.sync),
        ...(x.link ? [] : [timeParam(x, live, commit, 'Echo', 'Right', 'beatsR', 'timeR', x.sync)]),
        num('Feedback', 'feedback', { min: 0, max: 1.1, step: 0.005, reset: 0.45, show: pct }),
        choice('Mode', 'mode', L.ECHO_MODES, { stereo: 'Stereo', pingPong: 'Ping-pong', midSide: 'Mid/Side' }, 'Stereo, ping-pong, or mid and side'),
        buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the times are note values'), flag('Link', 'link', 'One time for both sides')),
      );
      const filter = group('Filter',
        num('High pass', 'highPass', { min: 20, max: 4000, step: 0.02, reset: 80, show: hz, log: true }),
        num('Low pass', 'lowPass', { min: 200, max: 20000, step: 0.02, reset: 8000, show: hz, log: true }),
        num('Res', 'resonance', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
      );
      const tape = group('Character',
        num('Wow', 'wow', { min: 0, max: 1, step: 0.005, reset: 0.15, show: pct }),
        num('Flutter', 'flutter', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
        num('Rate', 'rate', { min: 0.05, max: 10, step: 0.02, reset: 0.6, show: (v) => `${v.toFixed(2)} Hz`, log: true }),
        num('Noise', 'noise', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Input', 'input', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
      );
      const space = group('Space',
        num('Reverb', 'reverb', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Decay', 'decay', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        buttons(flag('In loop', 'reverbLoop', 'The reverb sits inside the feedback loop: each echo gets more diffuse')),
        num('Duck', 'duck', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Duck rel', 'duckRelease', { min: 10, max: 3000, step: 0.03, reset: 250, show: ms, log: true }),
      );
      const out = group('Output',
        num('Width', 'width', { min: 0, max: 2, step: 0.005, reset: 1, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.35, show: pct }),
        num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      );
      const body = h('div', 'plug-body');
      const pics = h('div', 'fx-pics');
      pics.append(pic, times);
      body.append(pics, filter, tape, space, out);
      d.append(body);
      draw(x);
      return d;
    },

    // Drum Buss: drive, crunch, damping, transient shaping and a tuned low-end "boom".
    drumBuss(x, live, commit) {
      const d = device('Drum Buss', 'drumbuss', x.on, () => commit('Drum Buss on/off', 'on', !x.on));
      const { num, choice, flag } = fxKit(x, live, commit, 'Drum Buss');
      const row = h('div', 'params');
      row.append(
        num('Trim', 'trim', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
        buttons(flag('Comp', 'comp', 'A fixed compressor that pulls the kit together')),
        num('Drive', 'drive', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
        choice('Type', 'driveType', L.DRUM_BUSS_DRIVES, { soft: 'Soft', medium: 'Medium', hard: 'Hard' }, 'How the drive clips: soft, medium or hard'),
        num('Crunch', 'crunch', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Damp', 'damp', { min: 500, max: 20000, step: 0.02, reset: 20000, show: (v) => (v >= 20000 ? 'Open' : hz(v)), log: true }),
        num('Transients', 'transients', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
        num('Boom', 'boom', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Freq', 'boomFreq', { min: 30, max: 120, step: 0.1, reset: 55, show: hz }),
        num('Decay', 'boomDecay', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      );
      d.append(row);
      return d;
    },

    // Roar: up to three shaping stages, each with a curve and a filter, wired in series, in
    // parallel, mid and side, or across three bands; feedback around them.
    roar(x, live, commit) {
      const d = device('Roar', 'roar', x.on, () => commit('Roar on/off', 'on', !x.on));
      const pic = scope('roar-curve', 120, 80);
      pic.title = 'The first stage’s curve at its drive';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H, false);
        const f = ROAR_CURVES[s.shape1] || Math.tanh, drive = 10 ** (s.drive1 / 20);
        line(g, W, (px) => { const v = (px * 2 - 1); return Math.max(-1, Math.min(1, f(v * drive + s.bias1) - f(s.bias1))); }, (y) => H / 2 - y * (H / 2 - 2), s.on ? '#ff6b6b' : '#5b6070');
      };
      const { num, choice, flag } = fxKit(x, live, commit, 'Roar', draw);
      const stages = x.routing === 'single' ? 1 : 3;
      const top = group(null,
        choice('Routing', 'routing', L.ROAR_ROUTINGS, ROAR_ROUTING_NAMES, 'How the stages are wired'),
        num('Input', 'input', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
        choice('Quality', 'oversample', [1, 2, 4], { 1: '1x', 2: '2x', 4: '4x' }, 'Oversampling: less aliasing, more CPU'),
      );
      const pics = h('div', 'fx-pics');
      pics.append(pic, top);
      const body = h('div', 'plug-body');
      body.append(pics);
      for (let n = 1; n <= stages; n++) {
        const label = x.routing === 'midSide' ? ['Mid', 'Side', 'Both'][n - 1] : x.routing === 'multiband' ? ['Low', 'Mid', 'High'][n - 1] : `Stage ${n}`;
        body.append(group(label,
          ...(stages > 1 ? [buttons(flag('On', `on${n}`, `${label} on or off`))] : []),
          choice('Shape', `shape${n}`, L.ROAR_SHAPES, ROAR_SHAPE_NAMES, 'The curve the sound goes through'),
          num('Drive', `drive${n}`, { min: -12, max: 48, step: 0.1, reset: [12, 6, 3][n - 1], show: db }),
          num('Bias', `bias${n}`, { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
          choice('Filter', `filter${n}`, L.ROAR_FILTERS, ROAR_FILTER_NAMES, 'A filter after the curve'),
          num('Freq', `freq${n}`, { min: 20, max: 20000, step: 0.02, reset: 2000, show: hz, log: true }),
          num('Res', `res${n}`, { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
          num('Level', `level${n}`, { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
        ));
      }
      body.append(group('Feedback',
        num('Amount', 'feedback', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        timeParam(x, live, commit, 'Roar', 'Time', 'fbBeats', 'fbTime', x.fbSync),
        num('Tone', 'fbFreq', { min: 20, max: 20000, step: 0.02, reset: 1000, show: hz, log: true }),
        buttons(flag('Sync', 'fbSync', 'The feedback time is a note value of the tempo')),
      ));
      body.append(group('Output',
        ...(x.routing === 'multiband' ? [
          num('Low/Mid', 'lowFreq', { min: 30, max: 2000, step: 0.02, reset: 200, show: hz, log: true }),
          num('Mid/High', 'highFreq', { min: 400, max: 16000, step: 0.02, reset: 2500, show: hz, log: true }),
        ] : []),
        num('Comp', 'comp', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      ));
      d.append(body);
      draw(x);
      return d;
    },

    // Shifter: pitch (grains), frequency (single sideband) or ring modulation.
    shifter(x, live, commit) {
      const d = device('Shifter', 'shifter', x.on, () => commit('Shifter on/off', 'on', !x.on));
      const { num, choice, flag } = fxKit(x, live, commit, 'Shifter');
      const row = h('div', 'params');
      const pitch = x.mode === 'pitch';
      row.append(
        choice('Mode', 'mode', L.SHIFTER_MODES, { pitch: 'Pitch', frequency: 'Freq', ring: 'Ring' }, 'Shift the pitch (keeps harmonics in tune), shift every frequency by the same Hz, or ring modulate'),
        ...(pitch ? [
          num('Pitch', 'pitch', { min: -24, max: 24, step: 0.05, reset: 7, show: st }),
          num('Fine', 'fine', { min: -50, max: 50, step: 0.2, reset: 0, show: (v) => `${Math.round(v)} ct` }),
          num('Window', 'window', { min: 10, max: 100, step: 0.2, reset: 50, show: ms }),
        ] : [
          num('Freq', 'freq', { min: -5000, max: 5000, step: 0.5, reset: 100, show: hz }),
          buttons(flag('Wide', 'wide', 'The right side shifts the other way')),
        ]),
        num('Feedback', 'feedback', { min: 0, max: 0.95, step: 0.005, reset: 0, show: pct }),
        num('LFO', 'lfoAmount', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Rate', 'lfoRate', { min: 0.01, max: 20, step: 0.02, reset: 0.5, show: (v) => `${v.toFixed(2)} Hz`, log: true }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      );
      d.append(row);
      return d;
    },

    // Vocoder: the track's sound shapes a carrier across 8 to 40 bands.
    vocoder(x, live, commit, t) {
      const d = device('Vocoder', 'vocoder', x.on, () => commit('Vocoder on/off', 'on', !x.on));
      const pic = scope('vocoder-bands', 200, 40);
      pic.title = 'Where the bands sit';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H);
        g.fillStyle = s.on ? '#46d1e0' : '#5b6070';
        const shift = 2 ** (s.formant / 12);
        for (let i = 0; i < s.bands; i++) {
          const f = s.low * (s.high / s.low) ** (i / Math.max(1, s.bands - 1)) * shift;
          g.fillRect(xOfFreq(Math.min(20000, f)) * W - devicePixelRatio, 4, 2 * devicePixelRatio, H - 8);
        }
      };
      const { num, choice, flag } = fxKit(x, live, commit, 'Vocoder', draw);
      const carrier = group('Carrier',
        choice('Carrier', 'carrier', L.VOCODER_CARRIERS, { noise: 'Noise', saw: 'Saw', external: 'Track', modulator: 'Itself', tracking: 'Pitch Track' }, 'What gets shaped: noise, a saw, another track (pick it below), the sound itself, or a saw that follows the sound’s own pitch'),
        ...(x.carrier === 'saw' ? [num('Pitch', 'pitch', { min: 12, max: 108, step: 0.1, reset: 48, show: noteName })] : []),
        ...(x.carrier === 'tracking' ? [
          num('Low', 'trackLow', { min: 50, max: 500, step: 0.02, reset: 70, show: hz, log: true }),
          num('High', 'trackHigh', { min: 75, max: 1500, step: 0.02, reset: 800, show: hz, log: true }),
        ] : []),
        ...(x.carrier === 'external' && t && !t.ret && !t.master ? [sidechainSelect(t, x, true)] : []),
        num('Unvoiced', 'unvoiced', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Sens.', 'sensitivity', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        buttons(flag('Enhance', 'enhance', 'Even out the carrier’s own spectrum, so a dull or uneven carrier still speaks clearly')),
      );
      const bands = group('Bands',
        param('Bands', { get: () => x.bands, set: (v) => live('bands', Math.round(v)), commit: (v) => commit('Vocoder', 'bands', Math.round(v)), min: 8, max: 40, step: 0.1, reset: 20, show: (v) => String(Math.round(v)) }),
        num('Low', 'low', { min: 20, max: 2000, step: 0.02, reset: 80, show: hz, log: true }),
        num('High', 'high', { min: 1000, max: 18000, step: 0.02, reset: 12000, show: hz, log: true }),
        num('Width', 'bandwidth', { min: 0.25, max: 3, step: 0.01, reset: 1, show: (v) => `${v.toFixed(2)}x` }),
        num('Formant', 'formant', { min: -12, max: 12, step: 0.05, reset: 0, show: st }),
      );
      const env = group('Envelope',
        num('Attack', 'attack', { min: 0.1, max: 300, step: 0.03, reset: 3, show: ms, log: true }),
        num('Release', 'release', { min: 1, max: 3000, step: 0.03, reset: 80, show: ms, log: true }),
        num('Depth', 'depth', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Output', 'output', { min: -36, max: 24, step: 0.1, reset: 0, show: db }),
      );
      const pics = h('div', 'fx-pics');
      pics.append(pic, carrier);
      const body = h('div', 'plug-body');
      body.append(pics, bands, env);
      d.append(body);
      draw(x);
      return d;
    },

    // Hybrid Reverb: a convolution reverb blended with the algorithmic one. The impulse
    // response is remade when its kind, decay, size or damping change, so those are set when
    // let go (no sound while dragging them).
    hybrid(x, live, commit, t) {
      const d = device('Hybrid Reverb', 'hybrid', x.on, () => commit('Hybrid Reverb on/off', 'on', !x.on));
      const pic = scope('hybrid-ir', 200, 48);
      pic.title = 'The impulse response’s envelope (bright: highs, dim: lows)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H, false);
        const span = 6;
        const pre = s.predelay / 1000;
        const gated = s.space === 'gated';
        const env = (sec, damp) => {
          const tt = sec - pre;
          if (tt < 0) return 0;
          if (gated) return tt < s.decay * 0.25 ? 0.8 : Math.max(0, 0.8 - (tt - s.decay * 0.25) * 40);
          return 10 ** ((-3 * tt) / (s.decay * damp));
        };
        const y = (v) => H - 2 - v * (H - 6);
        line(g, W, (fx) => env(fx * span, 1), y, s.on ? '#7d8cff' : '#5b6070', 1.5);
        line(g, W, (fx) => env(fx * span, 1 - 0.7 * s.damp), y, s.on ? '#c9d0ff' : '#5b6070', 1.5);
      };
      const { num, choice } = fxKit(x, live, commit, 'Hybrid Reverb', draw);
      // Impulse response settings: drawn while dragging, sent when let go.
      const ir = (label, k, o) => param(label, { get: () => x[k], set: (v) => draw({ ...x, [k]: v }), commit: (v) => commit('Hybrid Reverb', k, v), ...o });
      const space = group('Impulse',
        choice('Space', 'space', L.HYBRID_KINDS, { hall: 'Hall', room: 'Room', plate: 'Plate', chamber: 'Chamber', cathedral: 'Cathedral', gated: 'Gated' }, 'The kind of space the impulse response is made from'),
        ir('Decay', 'decay', { min: 0.2, max: 6, step: 0.01, reset: 2.5, show: (v) => `${v.toFixed(2)} s`, log: true }),
        ir('Size', 'size', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
        ir('Damping', 'damp', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
      );
      const rest = group('Mix',
        num('Pre-delay', 'predelay', { min: 0, max: 300, step: 0.5, reset: 10, show: ms }),
        num('Width', 'width', { min: 0, max: 1.5, step: 0.005, reset: 1, show: pct }),
        num('Low cut', 'lowCut', { min: 20, max: 2000, step: 0.02, reset: 80, show: hz, log: true }),
        num('High cut', 'highCut', { min: 1000, max: 20000, step: 0.02, reset: 16000, show: hz, log: true }),
        num('Blend', 'blend', { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => (v <= 0 ? 'Conv' : v >= 1 ? 'Algo' : `${Math.round((1 - v) * 100)}/${Math.round(v * 100)}`) }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: t?.ret ? 1 : 0.3, show: pct }),
        num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      );
      const pics = h('div', 'fx-pics');
      pics.append(pic, space);
      const body = h('div', 'plug-body');
      body.append(pics, rest);
      d.append(body);
      draw(x);
      return d;
    },
  };
}

// The Drift and FM synths' cards. kit as soundCards's, plus engine, change and saveButton.
export function synthCards(kit) {
  const { h, device, param, scope, grid, line, engine, change, saveButton, setInst, laneOf } = kit;
  const get = (x, path) => path.split('.').reduce((o, k) => o[k], x);
  const setPath = (x, path, v) => {
    const [k, ...rest] = path.split('.');
    if (!rest.length) return { ...x, [k]: v };
    if (Array.isArray(x[k])) { const a = x[k].slice(); a[Number(rest[0])] = rest.length > 1 ? setPath(a[Number(rest[0])], rest.slice(1).join('.'), v) : v; return { ...x, [k]: a }; }
    return { ...x, [k]: setPath(x[k], rest.join('.'), v) };
  };
  // A card's number boxes and choice buttons over settings `x` of track `t` (kind 'drift' or
  // 'fm', settings made by `of`).
  function kitFor(t, kind, of, title, redraw = () => {}) {
    const x = t[kind];
    const live = (next) => { engine.synth2(laneOf(t), kind, of(next)); redraw(next); };
    const commit = (next) => change(title, (w, r) => setInst(w, r, t, { [kind]: next }));
    const num = (label, path, o) => param(label, { get: () => get(x, path), set: (v) => live(setPath(x, path, o.whole ? Math.round(v) : v)), commit: (v) => commit(setPath(x, path, o.whole ? Math.round(v) : v)), field: path, ...o });
    const choice = (label, path, list, names, hint) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const v = get(x, path);
      const b = h('button', 'wave', names?.[v] ?? String(v));
      b.dataset.choice = path;
      b.title = `${hint}. Click for the next`;
      b.onclick = (e) => { e.stopPropagation(); commit(setPath(x, path, list[(list.indexOf(v) + 1) % list.length])); };
      box.append(b);
      return box;
    };
    const flag = (text, path, hint) => {
      const b = h('button', `dev-on text${get(x, path) ? ' on' : ''}`, text);
      b.title = hint;
      b.onclick = (e) => { e.stopPropagation(); commit(setPath(x, path, !get(x, path))); };
      return b;
    };
    const adsr = (prefix, label) => [
      num(`${label} A`, `${prefix}.attack`, { min: 0.1, max: 10000, step: 0.03, reset: 2, show: ms, log: true }),
      num(`${label} D`, `${prefix}.decay`, { min: 1, max: 20000, step: 0.03, reset: 400, show: ms, log: true }),
      num(`${label} S`, `${prefix}.sustain`, { min: 0, max: 1, step: 0.005, reset: 0.7, show: pct }),
      num(`${label} R`, `${prefix}.release`, { min: 1, max: 20000, step: 0.03, reset: 250, show: ms, log: true }),
    ];
    return { x, num, choice, flag, adsr };
  }
  const group = (title, ...els) => {
    const g = h('div', 'params');
    if (title) g.append(h('small', 'dev-group', title));
    g.append(...els);
    return g;
  };
  const buttons = (...els) => { const b = h('div', 'dev-buttons'); b.append(...els); return b; };
  const oct = (v) => `${Math.round(v) > 0 ? '+' : ''}${Math.round(v)} oct`;

  function driftDevice(t) {
    const pic = scope('drift-wave', 120, 56);
    pic.title = 'Oscillator 1 at its shape';
    const wave = (s, p) => {
      const k = s.shape;
      switch (s.osc1) {
        case 'sine': return Math.sin(2 * Math.PI * (p + k * 0.25 * Math.sin(2 * Math.PI * p)));
        case 'triangle': { const v = 1 - 4 * Math.abs(p - 0.5); return Math.max(-1, Math.min(1, v * (1 + 2 * k))); }
        case 'shark': return p < 0.5 ? Math.sin(Math.PI * p * 2) ** (1 + 3 * k) : -((1 - 4 * Math.abs(p - 0.75)) ** 2);
        case 'saw': return 2 * ((p * (1 + k)) % 1) - 1;
        case 'pulse': return p < 0.5 - 0.45 * k ? 1 : -1;
        default: return Math.tanh((2 * p - 1) * (1 + 6 * k));
      }
    };
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      line(g, W, (fx) => wave(s, (fx * 2) % 1), (v) => H / 2 - v * (H / 2 - 3), '#ffb547');
    };
    const { x, num, choice, flag, adsr } = kitFor(t, 'drift', L.driftOf, 'Drift', draw);
    const d = device('Drift', 'drift');
    d.querySelector('.dev-head').append(saveButton('drift', t.lane, t.__dev ?? null));
    const osc = group('Oscillators',
      choice('Osc 1', 'osc1', L.DRIFT_WAVES, { sine: 'Sine', triangle: 'Triangle', shark: 'Shark', saw: 'Saw', pulse: 'Pulse', saturated: 'Saturated' }, 'Oscillator 1’s wave'),
      num('Shape', 'shape', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      num('Oct 1', 'oct1', { min: -3, max: 3, step: 0.02, reset: 0, show: oct, whole: true }),
      num('Level 1', 'level1', { min: 0, max: 1, step: 0.005, reset: 0.8, show: pct }),
      choice('Osc 2', 'osc2', L.DRIFT_WAVES2, { sine: 'Sine', triangle: 'Triangle', saw: 'Saw', square: 'Square' }, 'Oscillator 2’s wave'),
      num('Oct 2', 'oct2', { min: -3, max: 3, step: 0.02, reset: 0, show: oct, whole: true }),
      num('Detune', 'detune', { min: -12, max: 12, step: 0.01, reset: 0.07, show: st }),
      num('Level 2', 'level2', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Noise', 'noise', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
    );
    const filter = group('Filter',
      num('Cutoff', 'cutoff', { min: 20, max: 20000, step: 0.02, reset: 2400, show: hz, log: true }),
      num('Res', 'resonance', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
      buttons(flag('24 dB', 'ladder', 'A 24 dB ladder low pass (off: 12 dB)')),
      num('High pass', 'hp', { min: 10, max: 2000, step: 0.02, reset: 10, show: hz, log: true }),
      num('Key', 'key', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Env 2', 'envAmount', { min: -1, max: 1, step: 0.005, reset: 0.3, show: signed }),
      num('Drift', 'drift', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
    );
    const envs = group('Envelopes', ...adsr('amp', 'Amp'), ...adsr('env2', 'Env 2'));
    const mods = group('Modulation',
      num('LFO rate', 'lfoRate', { min: 0.01, max: 40, step: 0.02, reset: 2, show: (v) => `${v.toFixed(2)} Hz`, log: true }),
      choice('LFO shape', 'lfoShape', L.DRIFT_LFO_SHAPES, null, 'The LFO’s wave'),
      num('LFO', 'lfoAmount', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      choice('LFO to', 'lfoDest', L.DRIFT_LFO_DESTS, null, 'What the LFO moves'),
      choice('Source', 'modSource', L.DRIFT_MOD_SOURCES, { env2: 'Env 2', lfo: 'LFO', velocity: 'Velocity', modwheel: 'Mod wheel', pressure: 'Pressure' }, 'The modulation slot’s source'),
      choice('To', 'modDest', L.DRIFT_MOD_DESTS, { osc2: 'Osc 2' }, 'The modulation slot’s destination'),
      num('Amount', 'modAmount', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
    );
    const voice = group('Voice',
      choice('Mode', 'mode', L.DRIFT_MODES, { poly: 'Poly', mono: 'Mono', stereo: 'Stereo' }, 'Poly, mono (with glide) or stereo (two voices a note, spread)'),
      num('Glide', 'glide', { min: 0, max: 5000, step: 0.03, reset: 0, show: ms }),
      num('Spread', 'spread', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      num('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -12, show: db }),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, osc);
    const body = h('div', 'plug-body');
    body.append(pics, filter, envs, mods, voice);
    d.append(body);
    draw(x);
    return d;
  }

  function fmDevice(t) {
    const pic = scope('fm-algo', 120, 72);
    pic.title = 'The algorithm: who modulates whom (lines), who is heard (bright)';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      const wiring = FM_WIRING[s.algorithm];
      // Operators in rows by depth: carriers at the bottom.
      const depth = [0, 0, 0, 0, 0];
      for (let pass = 0; pass < 4; pass++) for (const [from, to] of wiring.mods) depth[from] = Math.max(depth[from], depth[to] + 1);
      const rows = Math.max(...depth) + 1;
      const pos = {};
      for (let r = 0; r < rows; r++) {
        const ops = [1, 2, 3, 4].filter((o) => depth[o] === r);
        ops.forEach((o, i) => { pos[o] = [((i + 1) / (ops.length + 1)) * W, H - ((r + 0.5) / rows) * H]; });
      }
      g.strokeStyle = '#5b6070';
      g.lineWidth = 1.5 * devicePixelRatio;
      for (const [from, to] of wiring.mods) { g.beginPath(); g.moveTo(...pos[from]); g.lineTo(...pos[to]); g.stroke(); }
      g.font = `${10 * devicePixelRatio}px sans-serif`;
      g.textAlign = 'center';
      g.textBaseline = 'middle';
      for (const o of [1, 2, 3, 4]) {
        const [px, py] = pos[o];
        const heard = wiring.out.includes(o);
        g.fillStyle = s.ops[o - 1].level > 0 ? (heard ? '#ffb547' : '#46d1e0') : '#2b303b';
        g.fillRect(px - 8 * devicePixelRatio, py - 7 * devicePixelRatio, 16 * devicePixelRatio, 14 * devicePixelRatio);
        g.fillStyle = '#101216';
        g.fillText(String(o), px, py);
      }
    };
    const { x, num, choice, flag, adsr } = kitFor(t, 'fm', L.fmOf, 'FM', draw);
    const d = device('FM', 'fm');
    d.querySelector('.dev-head').append(saveButton('fm', t.lane, t.__dev ?? null));
    const top = group('Algorithm',
      num('Algorithm', 'algorithm', { min: 0, max: L.FM_ALGORITHMS - 1, step: 0.05, reset: 0, show: (v) => String(Math.round(v) + 1), whole: true }),
      num('Feedback', 'feedback', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      num('Vibrato', 'vibrato', { min: 0, max: 2, step: 0.005, reset: 0, show: st }),
      num('Rate', 'lfoRate', { min: 0.01, max: 40, step: 0.02, reset: 5, show: (v) => `${v.toFixed(2)} Hz`, log: true }),
      num('Glide', 'glide', { min: 0, max: 5000, step: 0.03, reset: 0, show: ms }),
      num('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -12, show: db }),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, top);
    const body = h('div', 'plug-body');
    body.append(pics);
    x.ops.forEach((op, i) => {
      const p = `ops.${i}`;
      body.append(group(`Operator ${i + 1}`,
        ...(op.fixed
          ? [num('Freq', `${p}.freq`, { min: 1, max: 20000, step: 0.02, reset: 440, show: hz, log: true })]
          : [num('Ratio', `${p}.ratio`, { min: 0.5, max: 48, step: 0.01, reset: [1, 1, 2, 3][i], show: (v) => `x${v < 10 ? v.toFixed(2) : v.toFixed(1)}`, log: true }),
            num('Fine', `${p}.fine`, { min: -1000, max: 1000, step: 1, reset: 0, show: (v) => `${Math.round(v)}` })]),
        buttons(flag('Fixed', `${p}.fixed`, 'A fixed frequency in place of a ratio of the note')),
        num('Level', `${p}.level`, { min: 0, max: 1, step: 0.005, reset: [1, 0.35, 0, 0][i], show: pct }),
        ...adsr(`${p}.amp`, 'Env'),
        num('Velocity', `${p}.velocity`, { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      ));
    });
    body.append(group('Filter',
      choice('Filter', 'filter', L.FM_FILTERS, { off: 'Off', lowpass: 'Low pass', highpass: 'High pass', bandpass: 'Band pass' }, 'A filter after the operators'),
      num('Cutoff', 'cutoff', { min: 20, max: 20000, step: 0.02, reset: 8000, show: hz, log: true }),
      num('Res', 'resonance', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
      num('Env', 'filterEnv', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      ...adsr('filterAmp', 'Filter'),
    ));
    d.append(body);
    draw(x);
    return d;
  }

  return { driftDevice, fmDevice };
}
