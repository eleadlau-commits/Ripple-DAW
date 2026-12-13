// A rack's macros (Live 13's): as many as the rack shows (− and +, 1 to 32; songs from before
// show their 8), each a knob with Map. Drag a macro by its grip onto another to reorder them.
// While a macro's Map is on, its mappings are listed under the macros, each with its range
// (Min, Max) and its curve (a power or an S-curve, drawn beside it), and a click on another
// macro's knob makes this macro modulate it (core/lite.js mapMacro, modulatedMacros).

import * as L from '../../../core/lite.js';

// kit: { h, param, command } (command: song.command, the device commands of docs/song.md); ck: the device kit (withAuto, live); mapping: { get(), set(v) } with
// { lane, rack, macro, chained }; chained: a rack of chains (racks-ui.js) or an Audio Effect Rack.
export function macroPanel(kit, ck, mapping, t, r, { chained = false, render } = {}) {
  const { h, param, command } = kit;
  const box = h('div', 'macro-panel');
  const count = L.macroCountOf(r);
  const now = mapping.get();
  const on = now?.rack === r.id ? now.macro : null;
  const mods = L.modulatedMacros(r);

  // − 8 +: how many macros show.
  const head = h('div', 'dev-buttons macro-head');
  const less = h('button', 'dev-btn macro-less', '−');
  less.title = 'Show one macro fewer (a hidden macro keeps its mappings)';
  less.dataset.macroCount = '-1';
  less.disabled = count <= 1;
  less.onclick = (e) => { e.stopPropagation(); command('Fewer macros', { cmd: 'setMacroCount', lane: t.lane, rack: r.id, count: count - 1 }); };
  const more = h('button', 'dev-btn macro-more', '+');
  more.title = `Show one macro more (up to ${L.MACROS})`;
  more.dataset.macroCount = '1';
  more.disabled = count >= L.MACROS;
  more.onclick = (e) => { e.stopPropagation(); command('More macros', { cmd: 'setMacroCount', lane: t.lane, rack: r.id, count: count + 1 }); };
  const n = h('small', 'dev-note macro-count', `${count} macro${count === 1 ? '' : 's'}`);
  head.append(less, n, more);
  box.append(head);

  const row = h('div', 'params rack-macros');
  row.dataset.count = count;
  let dragFrom = null;
  for (let i = 0; i < count; i++) {
    const m = r.macros[i];
    const set = (v) => r.macros.map((x, j) => (j === i ? { ...x, value: v } : x));
    const cell = h('div', 'rack-macro');
    cell.dataset.macroCell = i;
    const k = ck.withAuto(r, () => param(m.name, {
      get: () => m.value, set: (v) => ck.live(r.id, 'macros', set(v)), commit: (v) => command(m.name, { cmd: 'setMacro', lane: t.lane, rack: r.id, macro: i, changes: { value: v } }),
      min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${Math.round(v * 100)}%`, field: `macro${i}`,
    }));
    const knobEl = k.querySelector('.knob');
    knobEl.dataset.macro = i;
    // Moved by another macro: the knob says so, with where it is now.
    const by = r.macros.findIndex((x, j) => j !== i && x.maps.some((p) => p.device === r.id && L.macroIndexOf(p.field) === i));
    if (by >= 0) {
      knobEl.classList.add('macro-mapped', 'macro-modulated');
      knobEl.dataset.mappedBy = by;
      knobEl.title = `${r.macros[by].name} modulates this (now ${Math.round(mods[i] * 100)}%)`;
    }
    const tools = h('div', 'macro-tools');
    const grip = h('span', 'macro-grip', '⠿');
    grip.draggable = true;
    grip.dataset.macroGrip = i;
    grip.title = `Drag ${m.name} onto another macro to move it there`;
    grip.onpointerdown = (e) => e.stopPropagation();
    grip.ondragstart = (e) => { dragFrom = i; e.dataTransfer.setData('text/plain', `macro:${i}`); e.dataTransfer.effectAllowed = 'move'; };
    grip.ondragend = () => { dragFrom = null; };
    cell.ondragover = (e) => { if (dragFrom != null && dragFrom !== i) { e.preventDefault(); cell.classList.add('drop'); } };
    cell.ondragleave = () => cell.classList.remove('drop');
    cell.ondrop = (e) => {
      e.preventDefault();
      cell.classList.remove('drop');
      const from = dragFrom ?? Number((e.dataTransfer.getData('text/plain').match(/^macro:(\d+)$/) || [])[1]);
      dragFrom = null;
      if (!Number.isInteger(from) || from === i) return;
      // Its Map follows it.
      if (on === from) mapping.set({ ...now, macro: i });
      command('Move macro', { cmd: 'moveMacro', lane: t.lane, rack: r.id, from, to: i });
    };
    const map = h('button', `toggle macro-map${on === i ? ' on' : ''}${m.maps.length ? ' mapped' : ''}`, m.maps.length ? `Map ${m.maps.length}` : 'Map');
    map.dataset.macroMap = i;
    map.title = on === i
      ? 'Click knobs inside the rack (a plug-in’s too), or another macro to modulate it; click Map again when done'
      : `Map this macro to parameters inside the rack or to another macro${m.maps.length ? ` (moves ${m.maps.map((p) => mapName(t, r, p)).join(', ')})` : ''}`;
    map.onpointerdown = (e) => e.stopPropagation();
    map.onclick = (e) => { e.stopPropagation(); mapping.set(on === i ? null : { lane: t.lane, rack: r.id, macro: i, chained }); render(); };
    tools.append(grip, map);
    cell.append(k, tools);
    row.append(cell);
  }
  // While mapping: a click on another macro's knob makes this one modulate it (again: undoes it).
  if (on != null) {
    row.addEventListener('pointerdown', (e) => {
      const kn = e.target.closest?.('.knob[data-macro]');
      const k = kn ? Number(kn.dataset.macro) : null;
      if (k == null || k === on) return;
      e.preventDefault();
      e.stopPropagation();
      const has = r.macros[on].maps.some((p) => p.device === r.id && L.macroIndexOf(p.field) === k);
      const field = `macro${k}`;
      command(has ? 'Unmap macro' : 'Modulate macro', { cmd: has ? 'unmapMacro' : 'mapMacro', lane: t.lane, rack: r.id, macro: on, device: r.id, field, ...(has ? {} : { range: { min: 0, max: 0.5 } }) });
    }, true);
  }
  box.append(row);
  if (on != null && r.macros[on]) box.append(mapList(kit, t, r, on));
  return box;
}

// What a mapping moves, by name.
function mapName(t, r, p) {
  if (p.device === r.id) return `${r.macros[L.macroIndexOf(p.field)]?.name ?? p.field} (modulation)`;
  return L.autoName(t, L.devKey(p.device, p.field));
}

// The range a mapping's Min and Max cover: the parameter's own, 0..1 for a plug-in's, -1..1 for
// a modulation (it adds to its macro).
function rangeOf(r, p) {
  if (p.device === r.id) return { min: -1, max: 1, log: false };
  if (/^param:\d+$/.test(p.field)) return { min: 0, max: 1, log: false };
  const k = L.kindParams(L.kindOfId(p.device)).find((x) => x.field === p.field);
  return k ? { min: k.min, max: k.max, log: !!k.log } : { min: Math.min(p.min, p.max), max: Math.max(p.min, p.max), log: false };
}

// A small drawing of a mapping's curve (macro across, the parameter up).
function curveSvg(p) {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 40 24');
  svg.setAttribute('class', 'macro-curve');
  const path = document.createElementNS(ns, 'path');
  const pts = Array.from({ length: 21 }, (_, i) => { const x = i / 20; return `${(x * 38 + 1).toFixed(1)},${(23 - L.macroCurve(x, p.curve, p.shape) * 22).toFixed(1)}`; });
  path.setAttribute('d', `M${pts.join(' L')}`);
  svg.append(path);
  return svg;
}

// Macro `mi`'s mappings: Min, Max, Curve, its shape, and ×.
function mapList(kit, t, r, mi) {
  const { h, param, command } = kit;
  const m = r.macros[mi];
  const box = h('div', 'macro-maps');
  box.dataset.macroMaps = mi;
  if (!m.maps.length) {
    box.append(h('small', 'dev-note', `${m.name}: click knobs inside the rack to map them, or another macro to modulate it`));
    return box;
  }
  const fmt = (v) => (Math.abs(v) >= 100 ? String(Math.round(v)) : (+v.toFixed(2)).toString());
  for (const p of m.maps) {
    const line = h('div', 'params macro-map-row');
    line.dataset.mapDevice = p.device;
    line.dataset.mapField = p.field;
    const set = (label, changes) => command(label, { cmd: 'setMacroMap', lane: t.lane, rack: r.id, macro: mi, device: p.device, field: p.field, changes });
    const g = rangeOf(r, p);
    const span = g.max - g.min || 1;
    const name = h('span', 'macro-map-name', mapName(t, r, p));
    const end = (label, k) => {
      const el = param(label, { get: () => p[k], set: () => {}, commit: (v) => set(`Map ${label.toLowerCase()}`, { [k]: v }), min: g.min, max: g.max, step: span / 400, log: g.log && g.min > 0, reset: k === 'min' ? g.min : g.max, show: fmt });
      el.querySelector('.knob').dataset.mapEnd = k;
      return el;
    };
    const curve = param('Curve', {
      get: () => p.curve ?? 0, set: () => {}, commit: (v) => set('Map curve', { curve: Math.round(v * 100) / 100 }),
      min: -1, max: 1, step: 0.005, reset: 0, show: (v) => (Math.abs(v) < 0.005 ? 'Linear' : `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`),
    });
    curve.querySelector('.knob').dataset.mapCurve = '';
    const shape = h('button', `dev-btn macro-shape${p.shape === 's' ? ' on' : ''}`, p.shape === 's' ? 'S' : 'Pow');
    shape.dataset.mapShape = p.shape === 's' ? 's' : 'power';
    shape.title = p.shape === 's' ? 'An S-curve (the bend on both halves): click for a power curve' : 'A power curve: click for an S-curve';
    shape.onclick = (e) => { e.stopPropagation(); set('Map shape', { shape: p.shape === 's' ? null : 's' }); };
    const x = h('button', 'dev-btn macro-unmap', '×');
    x.title = `Stop ${m.name} moving ${mapName(t, r, p)}`;
    x.onclick = (e) => { e.stopPropagation(); command('Unmap macro', { cmd: 'unmapMacro', lane: t.lane, rack: r.id, macro: mi, device: p.device, field: p.field }); };
    line.append(name, end('Min', 'min'), end('Max', 'max'), curve, curveSvg(p), shape, x);
    box.append(line);
  }
  return box;
}
