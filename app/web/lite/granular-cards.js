// The Granulator's card (core/granular.js; engine src/kinds/granulator.rs): its sample's name
// and a Load button (the file is kept in the song as the standard setup's 48 kHz 32-bit float
// WAV, as the Hybrid Reverb's impulse responses are), a picture of one grain's window, and its
// controls. Built from devices.js's instrument pieces (kit2), as devices4.js's Analog: every
// value is a number box you drag, heard while dragging, one undo step when let go.
//
//   granulatorCards(kit).granulatorDevice(t): t is the track, or (with __dev and engineLane)
//   a proxy of it for a Granulator in a rack's chain.

import * as G from '../../../core/granular.js';

const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const pct = (v) => `${Math.round(v * 100)}%`;
const semis = (v) => `${v > 0 ? '+' : ''}${v.toFixed(Math.abs(v) < 10 ? 1 : 0)} st`;
const NOTE = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const noteName = (n) => { const r = Math.round(n); return `${NOTE[((r % 12) + 12) % 12]}${Math.floor(r / 12) - 2}`; };

export const GRAIN_MODE_NAMES = { classic: 'Classic', cloud: 'Cloud' };

export function granulatorCards(kit) {
  const { h, device, param, scope, grid, line, engine, change, saveButton, setInst, laneOf, song } = kit;
  const group = (title, ...els) => {
    const g = h('div', 'params');
    if (title) g.append(h('small', 'dev-group', title));
    g.append(...els.filter(Boolean));
    return g;
  };
  const buttons = (...els) => { const b = h('div', 'dev-buttons'); b.append(...els); return b; };
  const card = (d, pic, first, ...rest) => {
    const pics = h('div', 'fx-pics');
    pics.append(pic, first);
    const body = h('div', 'plug-body');
    body.append(pics, ...rest);
    d.append(body);
    return d;
  };

  // A file picker that keeps the file as the standard setup's WAV (song.addIrFile converts any
  // audio the browser reads to 48 kHz 32-bit float).
  function loadButton(text, title, load) {
    const b = h('button', 'dev-btn', text);
    b.title = title;
    b.dataset.granularLoad = '';
    b.onclick = (e) => {
      e.stopPropagation();
      const input = document.createElement('input');
      input.type = 'file';
      input.accept = 'audio/*,.wav,.aif,.aiff,.flac,.mp3';
      input.onchange = async () => {
        const f = input.files?.[0];
        if (!f) return;
        try { load(await song.addIrFile(f)); } catch (err) { window.dispatchEvent(new CustomEvent('ripple:toast', { detail: err.message })); }
      };
      input.click();
    };
    return b;
  }

  function granulatorDevice(t) {
    const x = G.granulatorOf(t.granulator);
    const live = (next) => engine.synth3?.(laneOf(t), 'granulator', G.granulatorOf(next));
    const commit = (title, next) => change(title, (w, r) => setInst(w, r, t, { granulator: next }));
    return granulatorCard(x, live, commit, [saveButton('granulator', t.lane, t.__dev ?? null)]);
  }

  // The Granulator: the sample's name and a Load button, its window, and its controls.
  // `live(next)` plays the settings while dragging; `commit(title, next)` is one undo step.
  function granulatorCard(x, live, commit, headExtras = []) {
    const d = device('Granulator', 'granulator');
    const top = d.querySelector('.dev-head');
    const name = h('span', 'smp-name', x.media ? x.name || 'Sample' : 'No sample');
    name.dataset.granularSample = '';
    top?.append(name, loadButton('Load…', 'Load an audio file to cut grains from (kept in the project as 48 kHz float WAV)',
      (m) => commit('Load sample', { ...x, media: m.media, name: m.name })), ...headExtras);
    const pic = scope('granulator-window', 120, 56);
    pic.title = 'One grain’s window (Shape) and how many overlap (Density × Size)';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      const overlap = Math.min(32, (s.density * s.size) / 1000);
      g.fillStyle = 'rgba(70, 209, 224, 0.15)';
      g.fillRect(0, H - 4, Math.min(1, overlap / 32) * W, 4);
      line(g, W, (fx) => G.grainWindow(s.shape, fx < 0.5 ? 2 * fx : 2 - 2 * fx), (v) => H - 6 - v * (H - 10), '#46d1e0');
    };
    const path = (o, p, v) => {
      const [a, b] = p.split('.');
      return b ? { ...o, [a]: { ...o[a], [b]: v } } : { ...o, [a]: v };
    };
    const get = (o, p) => p.split('.').reduce((v, k) => v?.[k], o);
    const num = (label, p, o) => param(label, {
      get: () => get(x, p),
      set: (v) => { const next = path(x, p, o.whole ? Math.round(v) : v); live(next); draw(next); },
      commit: (v) => commit(`Granulator ${label.toLowerCase()}`, path(x, p, o.whole ? Math.round(v) : v)),
      field: p, ...o,
    });
    const choice = (label, p, list, names, hint) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const b = h('button', 'wave', names[x[p]] ?? String(x[p]));
      b.dataset.choice = p;
      b.title = `${hint}. Click for the next`;
      b.onclick = (e) => { e.stopPropagation(); commit(`Granulator ${label.toLowerCase()}`, path(x, p, list[(list.indexOf(x[p]) + 1) % list.length])); };
      box.append(b);
      return box;
    };
    const flag = (text, p, hint) => {
      const b = h('button', `dev-on text${x[p] ? ' on' : ''}`, text);
      b.title = hint;
      b.dataset.flag = p;
      b.onclick = (e) => { e.stopPropagation(); commit(`Granulator ${text.toLowerCase()}`, path(x, p, !x[p])); };
      return b;
    };
    const grains = group('Grains',
      choice('Mode', 'mode', G.GRAIN_MODES, GRAIN_MODE_NAMES, 'Classic: grains at a steady rate. Cloud: at random, as many on average'),
      num('Position', 'position', { min: 0, max: 1, step: 0.001, reset: 0.25, show: pct }),
      num('Spray', 'spray', { min: 0, max: 2000, step: 0.02, reset: 20, show: ms, log: true }),
      num('Size', 'size', { min: 5, max: 1000, step: 0.02, reset: 80, show: ms, log: true }),
      num('Density', 'density', { min: 1, max: 200, step: 0.02, reset: 30, show: (v) => `${v < 10 ? v.toFixed(1) : Math.round(v)} /s`, log: true }),
      num('Shape', 'shape', { min: 0, max: 1, step: 0.005, reset: 0.75, show: pct }),
    );
    const motion = group('Pitch and motion',
      num('Pitch', 'pitch', { min: -48, max: 48, step: 0.05, reset: 0, show: semis }),
      num('Variation', 'variation', { min: 0, max: 24, step: 0.02, reset: 0, show: semis }),
      num('Scan', 'scan', { min: -4, max: 4, step: 0.005, reset: 0, show: (v) => `${v.toFixed(2)}x` }),
      num('Spread', 'spread', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
      num('Reverse', 'reverse', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      num('Root', 'root', { min: 0, max: 127, step: 0.1, whole: true, reset: 60, show: noteName }),
      buttons(flag('Freeze', 'freeze', 'Hold the scan where it is: the cloud stays on one moment of the sample')),
    );
    const amp = group('Amp',
      num('Attack', 'amp.attack', { min: 0, max: 20000, step: 0.03, reset: 10, show: ms, log: true }),
      num('Decay', 'amp.decay', { min: 1, max: 20000, step: 0.03, reset: 300, show: ms, log: true }),
      num('Sustain', 'amp.sustain', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      num('Release', 'amp.release', { min: 1, max: 20000, step: 0.03, reset: 400, show: ms, log: true }),
      num('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -6, show: db }),
    );
    card(d, pic, grains, motion, amp);
    draw(x);
    return d;
  }

  return { granulatorDevice };
}
