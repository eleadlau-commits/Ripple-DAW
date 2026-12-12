// The Drum Synth and Mallet instruments' cards (core/drumsynth.js; engine
// src/kinds/drum_synth.rs, modal.rs; the Modal Resonator effect's card is in its device module,
// core/devices/modal-fx.js). Built from devices.js's pieces (kit) like
// devices4.js: every value is a number box you drag, heard while dragging, one undo step when
// let go. The Drum Synth's three voice knobs take their names from the voice and model chosen
// (DRUM_KNOBS); the ones a model does not use are hidden.

import * as D from '../../../core/drumsynth.js';
import { bankKnobs } from '../../../core/devices/modal-fx.js';

const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const pct = (v) => `${Math.round(v * 100)}%`;
const semis = (v) => `${v > 0 ? '+' : ''}${Math.round(v)} st`;

export function drumSynthCards(kit) {
  const { h, device, param, scope, grid, line, engine, change, saveButton, setInst, laneOf } = kit;
  const group = (title, ...els) => {
    const g = h('div', 'params');
    if (title) g.append(h('small', 'dev-group', title));
    g.append(...els.filter(Boolean));
    return g;
  };
  const head = (d, t, kind) => d.querySelector('.dev-head').append(saveButton(kind, t.lane, t.__dev ?? null));
  function instKit(t, kind, of, title, redraw) {
    const x = of(t[kind]);
    const live = (next) => { engine.synth3?.(laneOf(t), kind, of(next)); redraw(of(next)); };
    const commit = (next) => change(title, (w, r) => setInst(w, r, t, { [kind]: next }));
    const num = (label, k, o) => param(label, { get: () => x[k], set: (v) => live({ ...x, [k]: o.whole ? Math.round(v) : v }), commit: (v) => commit({ ...x, [k]: o.whole ? Math.round(v) : v }), field: k, ...o });
    const choice = (label, k, list, names, hint, apply = (v) => ({ ...x, [k]: v })) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const b = h('button', 'wave', names[x[k]] ?? String(x[k]));
      b.dataset.choice = k;
      b.title = `${hint}. Click for the next`;
      b.onclick = (e) => { e.stopPropagation(); commit(apply(list[(list.indexOf(x[k]) + 1) % list.length])); };
      box.append(b);
      return box;
    };
    // A drop-down (Live 13's Drum Synth picks its sound type and model from menus).
    const menu = (label, k, list, names, hint, apply = (v) => ({ ...x, [k]: v })) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const sel = h('select', 'wt-select');
      sel.dataset.choice = k;
      sel.title = hint;
      for (const v of list) {
        const o = h('option', null, names[v] ?? String(v));
        o.value = String(v);
        o.selected = v === x[k];
        sel.append(o);
      }
      sel.onclick = (e) => e.stopPropagation();
      sel.onchange = () => { const v = list.find((w) => String(w) === sel.value); if (v != null) commit(apply(v)); };
      box.append(sel);
      return box;
    };
    return { x, num, choice, menu };
  }
  function drumSynthDevice(t) {
    const d = device('Drum Synth', 'drumSynth');
    head(d, t, 'drumSynth');
    const pic = scope('drumsynth-env', 120, 56);
    pic.title = 'The hit’s level over its first second (decay)';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      const long = s.voice === 'cymbal' || (s.voice === 'perc' && s.model === 8) ? 4 : 1;
      const tau = (0.02 + 0.6 * s.decay * s.decay) * long;
      line(g, W, (fx) => Math.exp(-fx / tau), (v) => H - 3 - v * (H - 6), '#ff7a59');
    };
    const { x, num, menu } = instKit(t, 'drumSynth', D.drumSynthOf, 'Drum Synth', draw);
    const knobs = D.DRUM_KNOBS[x.voice][x.model] || [null, null, null];
    const voice = group('Voice',
      menu('Voice', 'voice', D.DRUM_VOICE_ORDER, D.DRUM_VOICE_NAMES, 'The kind of drum', (v) => D.drumSynthOf({ voice: v, tune: x.tune, velocity: x.velocity, key: x.key, gain: x.gain })),
      menu('Model', 'model', D.DRUM_MODELS[x.voice].map((_, i) => i), D.DRUM_MODELS[x.voice], 'How it is made'),
      num('Tune', 'tune', { min: -36, max: 36, step: 0.1, reset: 0, show: semis }),
    );
    const shape = group('Sound',
      num('Tone', 'tone', { min: 0, max: 1, step: 0.005, reset: D.drumSynthOf({ voice: x.voice }).tone, show: pct }),
      num('Decay', 'decay', { min: 0, max: 1, step: 0.005, reset: D.drumSynthOf({ voice: x.voice }).decay, show: pct }),
      ...['a', 'b', 'c'].map((k, i) => (knobs[i] ? num(knobs[i], k, { min: 0, max: 1, step: 0.005, reset: D.drumSynthOf({ voice: x.voice })[k], show: pct }) : null)),
    );
    const play = group('Playing',
      num('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.7, show: pct }),
      num('Key track', 'key', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      num('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: D.drumSynthOf(null).gain, show: db }),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, voice);
    const body = h('div', 'plug-body');
    body.append(pics, shape, play);
    d.append(body);
    draw(x);
    return d;
  }

  function malletDevice(t) {
    const d = device('Mallet', 'mallet');
    head(d, t, 'mallet');
    const pic = scope('mallet-modes', 160, 56);
    pic.title = 'The body’s modes and their levels (odd left, even right)';
    const draw = (s) => D.drawModes(pic, s, grid);
    const { x, num, choice } = instKit(t, 'mallet', D.malletOf, 'Mallet', draw);
    const exc = group('Mallet',
      num('Level', 'mallet', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      num('Stiffness', 'stiffness', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Noise', 'malletNoise', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
    );
    const noise = group('Noise',
      num('Level', 'noise', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      num('Color', 'noiseColor', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Attack', 'noiseAttack', { min: 0, max: 1, step: 0.005, reset: 0.1, show: pct }),
      num('Decay', 'noiseDecay', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
    );
    const res = group('Resonator', ...bankKnobs(num, choice));
    const out = group('Voice',
      num('Release', 'release', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      num('Sympathetic', 'sympathetic', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      num('Tune', 'tune', { min: -48, max: 48, step: 0.1, reset: 0, show: semis }),
      num('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -6, show: db }),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, exc);
    const body = h('div', 'plug-body');
    body.append(pics, noise, res, out);
    d.append(body);
    draw(x);
    return d;
  }

  return { drumSynthDevice, malletDevice };
}
