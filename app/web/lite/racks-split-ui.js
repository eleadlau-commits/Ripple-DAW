// Multiband and Mid-Side Racks (core/tension.js splitOf; engine splitter.rs): an Audio Effect
// Rack's layout strip. Parallel (its chains all hear the rack's input), 2, 3 or 4 frequency bands
// (Linkwitz-Riley crossovers, or linear-phase ones: the bands sum back flat), or mid and side. Each band is the chain
// at its place; the crossovers are knobs, heard while dragged, one undo step when let go, and
// the strip under them shows where the bands meet on a log frequency scale.

import * as L from '../../../core/lite.js';

export const SPLIT_LAYOUTS = [
  ['parallel', 'Parallel', null, 'Every chain hears the rack’s input; they are summed'],
  ['bands2', '2 Bands', { kind: 'bands', bands: 2 }, 'Split into a low and a high band, a chain each (Linkwitz-Riley crossovers: the bands sum back flat)'],
  ['bands3', '3 Bands', { kind: 'bands', bands: 3 }, 'Split into low, mid and high bands, a chain each'],
  ['bands4', '4 Bands', { kind: 'bands', bands: 4 }, 'Split into four bands, a chain each'],
  ['midSide', 'Mid/Side', { kind: 'midSide' }, 'Split into mid (what both sides share) and side (where they differ), a chain each; summed back to left and right'],
];

// Which layout a rack's split is.
export const layoutOf = (split) => (!split ? 'parallel' : split.kind === 'midSide' ? 'midSide' : `bands${split.bands}`);

// Where a frequency sits across the strip, 0..1 (20 Hz to 20 kHz, log).
export const splitX = (f) => Math.log(Math.min(20000, Math.max(20, f)) / 20) / Math.log(1000);

const hz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(f >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);

export function splitStrip({ h, param, command, kit }, t, r) {
  const wrap = h('div', 'params rack-split');
  wrap.dataset.split = layoutOf(r.split);
  wrap.append(h('small', 'dev-group', 'Split'));
  const row = h('div', 'dev-buttons rack-split-layouts');
  const now = layoutOf(r.split);
  for (const [key, text, split, hint] of SPLIT_LAYOUTS) {
    const b = h('button', `dev-on text${now === key ? ' on' : ''}`, text);
    b.dataset.splitLayout = key;
    b.title = hint;
    b.onpointerdown = (e) => e.stopPropagation();
    b.onclick = (e) => {
      e.stopPropagation();
      if (key !== now) command(split ? `${text} Rack` : 'Parallel Rack', { cmd: 'setRackSplit', lane: t.lane, rack: r.id, split });
    };
    row.append(b);
  }
  wrap.append(row);
  const s = r.split;
  if (s?.kind !== 'bands') return wrap;
  // The crossovers, each held between its neighbours (splitOf keeps a third of an octave).
  const knobs = h('div', 'rack-split-knobs');
  const strip = h('div', 'rack-split-bands');
  const drawStrip = (x) => {
    strip.replaceChildren();
    const names = L.splitNames(x);
    const edges = [0, ...x.crossovers.slice(0, x.bands - 1).map(splitX), 1];
    names.forEach((name, k) => {
      const seg = h('span', `rack-split-band band${k}`, name);
      seg.style.flexGrow = String(Math.max(0.02, edges[k + 1] - edges[k]));
      seg.title = name;
      strip.append(seg);
    });
  };
  for (let k = 0; k < s.bands - 1; k++) {
    const with_ = (v) => L.splitOf({ ...s, crossovers: s.crossovers.map((f, j) => (j === k ? v : f)) });
    const knob = param(`Crossover ${k + 1}`, {
      get: () => s.crossovers[k],
      set: (v) => { const x = with_(v); kit.live(r.id, 'split', x); drawStrip(x); },
      commit: (v) => command('Crossover', { cmd: 'setRackSplit', lane: t.lane, rack: r.id, split: { crossovers: with_(v).crossovers } }),
      min: 20, max: 20000, step: 0.02, log: true, reset: L.SPLIT_DEFAULTS[k], show: hz,
    });
    knob.dataset.crossover = k;
    knobs.append(knob);
  }
  drawStrip(s);
  // Linear phase (Live 13's): FIR crossovers whose bands carry no phase shift, only a delay
  // (about 45 ms, which delay compensation makes up).
  const lin = h('button', `dev-on text${s.linear ? ' on' : ''}`, 'Linear Phase');
  lin.dataset.splitLinear = '1';
  lin.title = 'Linear-phase crossovers: the bands keep the sound’s shape exactly (no phase shift) at the cost of about 45 ms of latency, made up by delay compensation';
  lin.onpointerdown = (e) => e.stopPropagation();
  lin.onclick = (e) => {
    e.stopPropagation();
    command(s.linear ? 'Minimum-Phase Crossovers' : 'Linear-Phase Crossovers', { cmd: 'setRackSplit', lane: t.lane, rack: r.id, split: { linear: !s.linear } });
  };
  const opts = h('div', 'dev-buttons rack-split-options');
  opts.append(lin);
  wrap.append(knobs, strip, opts);
  return wrap;
}
