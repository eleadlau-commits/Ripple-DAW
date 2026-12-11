// Tension's card (core/tension.js; engine kinds/tension.rs): a physical-model string. Built from
// devices4.js's instrument pieces (kitFor: number boxes heard while dragging, one undo step when
// let go; choices that step on click). The picture is the string: where the exciter and the
// pickup sit, and the harmonics they leave (tensionHarmonics).

import * as L from '../../../core/lite.js';

const pct = (v) => `${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const cents = (v) => `${v > 0 ? '+' : ''}${Math.round(v)} ct`;
const EXCITER_NAMES = { bow: 'Bow', hammer: 'Hammer', plectrum: 'Plectrum' };
const BODY_NAMES = { off: 'Off', guitar: 'Guitar', violin: 'Violin', cello: 'Cello', piano: 'Piano' };
const TUNING_NAMES = { open: 'Open (EADGBE)', fifths: 'Fifths' };

export function tensionCard(cards4, kit) {
  const { h, device, scope } = kit;
  const { kitFor, group, head } = cards4;
  return function tensionDevice(t) {
    const d = device('Tension', 'tension');
    head(d, t, 'tension');
    const pic = scope('tension-string', 160, 56);
    pic.title = 'The string: the exciter (orange) and the pickup (blue) along it from the bridge, and the harmonics they leave';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      g.clearRect(0, 0, W, H);
      g.fillStyle = '#14161c';
      g.fillRect(0, 0, W, H);
      // The harmonics, in bars.
      const hs = L.tensionHarmonics(s, 24);
      const top = Math.max(...hs, 1e-6);
      const bw = W / hs.length;
      g.fillStyle = '#46d1e0';
      hs.forEach((v, i) => {
        const bh = (H - 14) * (v / top);
        g.fillRect(i * bw + 1, H - 12 - bh, bw - 2, bh);
      });
      // The string, the exciter and the pickup.
      g.strokeStyle = '#8a90a0';
      g.beginPath();
      g.moveTo(2, H - 5);
      g.lineTo(W - 2, H - 5);
      g.stroke();
      const mark = (x, color) => { g.fillStyle = color; g.fillRect(2 + x * (W - 4) - 2, H - 9, 4, 8); };
      mark(L.tensionExciteAt(s), '#ffb547');
      mark(L.tensionPickupAt(s), '#5aa9ff');
    };
    const { x, num, choice } = kitFor(t, 'tension', L.tensionOf, 'Tension', draw);
    const exciter = group('Exciter',
      choice('Type', 'exciter', L.TENSION_EXCITERS, EXCITER_NAMES, 'What sets the string going: a bow (it sustains), a hammer or a plectrum'),
      num('Position', 'position', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
      num('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      ...(x.exciter === 'bow' ? [
        num('Pressure', 'bowPressure', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Speed', 'bowSpeed', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Attack', 'bowAttack', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
      ] : x.exciter === 'hammer' ? [
        num('Mass', 'hammerMass', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
        num('Stiffness', 'hammerStiffness', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      ] : [
        num('Protrusion', 'pickProtrusion', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Stiffness', 'pickStiffness', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      ]),
    );
    const string = group('String',
      num('Decay', 'decay', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Damping', 'damping', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
      num('Inharmonic', 'inharmonic', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
      num('Termination', 'termination', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      num('Octave', 'octave', { min: -3, max: 3, step: 0.05, whole: true, reset: 0, show: (v) => `${Math.round(v) > 0 ? '+' : ''}${Math.round(v)}` }),
      num('Fine', 'fine', { min: -100, max: 100, step: 0.5, reset: 0, show: cents }),
    );
    const pickup = group('Pickup and damper',
      num('Pickup', 'pickup', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
      num('Damper', 'damper', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Damper tone', 'damperTone', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
    );
    const body = group('Body',
      choice('Body', 'body', L.TENSION_BODIES, BODY_NAMES, 'The resonating body: a guitar, a violin, a cello, a piano’s soundboard, or none'),
      num('Size', 'bodySize', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Decay', 'bodyDecay', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
      num('Mix', 'bodyMix', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
    );
    const sym = group('Sympathetic strings',
      num('Amount', 'sympathetic', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      choice('Tuning', 'symTuning', L.TENSION_TUNINGS, TUNING_NAMES, 'How the strings that ring in sympathy are tuned'),
    );
    const vib = group('Vibrato and expression',
      num('Rate', 'vibRate', { min: 0, max: 12, step: 0.02, reset: 5, show: (v) => `${v.toFixed(2)} Hz` }),
      num('Depth', 'vibDepth', { min: 0, max: 100, step: 0.2, reset: 0, show: cents }),
      num('Delay', 'vibDelay', { min: 0, max: 2, step: 0.005, reset: 0.3, show: (v) => `${v.toFixed(2)} s` }),
      num('MPE > Pressure', 'mpePressure', { min: 0, max: 1, step: 0.005, reset: 0.7, show: pct }),
      num('MPE > Position', 'mpeSlide', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -6, show: db }),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, exciter);
    const all = h('div', 'plug-body');
    all.append(pics, string, pickup, body, sym, vib);
    d.append(all);
    draw(x);
    return d;
  };
}
