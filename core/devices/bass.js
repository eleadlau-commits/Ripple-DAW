// Bass (engine src/kinds/bass.rs, instrument code 17; its parameters' holder 111): a monophonic
// bass synth, after Live 12 Suite's Bass as Ableton describes it: a saw-to-square oscillator,
// a second detuned saw, a sub and noise, a resonant four-pole ladder with its own decay, accent
// (velocity over 100), glide and legato slides, drive.
//
//   bass { wave, width, sub, osc2 (0..1), detune ct (0..50), noise 0..1, octave (-2..1), cutoff
//        Hz (20..20,000), resonance, env (0..1), fDecay ms (10..5000), accent, drive (0..1), glide
//        ms (0..2000), legato, attack, decay ms, sustain 0..1, release ms, key, velocity (0..1),
//        gain dB }
import { registerInstrument } from './registry.js';
import generated, { settingsOf, layout, floatsOf, params, presets, RANGES } from './generated/bass.js';

// The defaults, for the knobs' resets.
const D = settingsOf({});

// Its settings, numbers, parameters and presets are its manifest's (engine src/kinds/bass.rs).
// Legato reads as on unless it is saved, and saved off (the page's own rule).
export function bassOf(x) {
  const s = settingsOf(x);
  s.legato = x?.legato === undefined ? true : !!x.legato;
  return s;
}
// bass.rs BassSettings::from_floats, and the same numbers as the device kind's layout.
export const BASS_LAYOUT = layout;
export const bassFloats = floatsOf;
export const BASS_PARAMS = params;

// The oscillator over two cycles (p 0..2; bass.rs bass_wave and its sub an octave down, without
// the band-limiting), for the picture.
export function bassWave(s, p) {
  const q = p % 1, saw = 2 * q - 1, w = 0.5 - 0.4 * s.width;
  const pulse = q >= 1 - w ? 1 : -1;
  const sub = p % 2 < 1 ? 1 : -1;
  return (saw + s.wave * (pulse - saw) + s.sub * sub) / (1 + s.sub);
}

const pct = (v) => `${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const hz = (v) => (v >= 1000 ? `${(v / 1000).toFixed(v >= 10000 ? 1 : 2)} kHz` : `${Math.round(v)} Hz`);

function card({ h, device, scope, grid, group, buttons, kitFor, head }) {
  return function bassDevice(t) {
    const d = device('Bass', 'bass');
    head(d, t, 'bass');
    const pic = scope('bass-wave', 120, 48);
    pic.title = 'The oscillator’s wave';
    const draw = (s) => {
      const g = pic.getContext('2d'), W = pic.width, H = pic.height;
      grid(g, W, H, false);
      g.strokeStyle = '#7ee081';
      g.lineWidth = 1.5;
      g.beginPath();
      for (let x = 0; x <= W; x++) {
        const y = H / 2 - bassWave(s, (2 * x) / W) * H * 0.38;
        x ? g.lineTo(x, y) : g.moveTo(x, y);
      }
      g.stroke();
    };
    const { x, num: knob, flag } = kitFor(t, 'bass', bassOf, 'Bass', draw);
    const k = (label, f, o = {}) => knob(label, f, { min: RANGES[f][0], max: RANGES[f][1], step: 0.005, reset: D[f], show: pct, ...o });
    const osc = group('Oscillator',
      k('Wave', 'wave', { show: (v) => (v < 0.02 ? 'Saw' : v > 0.98 ? 'Square' : pct(v)) }), k('Width', 'width'), k('Sub', 'sub'),
      k('Osc 2', 'osc2'), k('Detune', 'detune', { step: 0.2, show: (v) => `${v.toFixed(1)} ct` }), k('Noise', 'noise'),
      k('Octave', 'octave', { step: 0.05, whole: true, show: (v) => `${Math.round(v) > 0 ? '+' : ''}${Math.round(v)}` }),
    );
    const filter = group('Filter',
      k('Cutoff', 'cutoff', { step: 0.03, log: true, show: hz }), k('Res', 'resonance'), k('Env', 'env'),
      k('Decay', 'fDecay', { step: 0.03, log: true, show: ms }), k('Accent', 'accent'), k('Drive', 'drive'), k('Key', 'key'),
    );
    const amp = group('Amp',
      k('Attack', 'attack', { step: 0.03, log: true, show: ms }), k('Decay', 'decay', { step: 0.03, log: true, show: ms }),
      k('Sustain', 'sustain'), k('Release', 'release', { step: 0.03, log: true, show: ms }),
      k('Velocity', 'velocity'), k('Volume', 'gain', { step: 0.2, show: db }),
    );
    const play = group('Glide',
      k('Glide', 'glide', { step: 0.03, show: ms }),
      buttons(flag('Legato', 'legato', 'Glide only from a note still held (a slide), and play it without starting the envelopes again')),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, osc);
    const body = h('div', 'plug-body');
    body.append(pics, filter, amp, play);
    d.append(body);
    draw(x);
    return d;
  };
}

export const BASS_PRESETS = presets;

export default registerInstrument({
  ...generated,
  order: 14,
  of: (x) => bassOf(x),
  card,
  presetId: 'fpbs',
  presetTags: 'bass synth preset',
});
