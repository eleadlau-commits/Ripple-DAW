// Device slots in the mixer (Live 13's): under each strip's name, the devices of its chain, one
// row each, as in the device view's order. Click one to show it in the devices panel; drag one
// up or down to move it in the chain (one undo step); a plug-in opens its window; right-click or
// Alt-click opens the browser on it (Contextual Browsing: browser.js contextual). An empty
// strip's "No devices" slot opens the browser into the empty chain the same way, or on a click.
//
// The rules are pure (slotEntries, slotMove) and tested (mixslots.test.mjs).

import * as L from '../../../core/lite.js';

// The rows a chain shows: [{ id, kind, name, on, plugin (its slot, or null), fixed }]. MIDI
// effects and the instrument are fixed (they play before the audio effects and stay there); the
// audio effects, racks and plug-ins move among themselves.
export function slotEntries(t) {
  return (t?.devices || []).map((d) => {
    const plugin = d.kind === 'plugin' ? d.slot : null;
    const p = plugin != null ? (t.plugins || []).find((x) => x.slot === plugin) : null;
    return {
      id: d.id,
      kind: d.kind,
      name: p ? p.name : plugin != null ? `Plug-in ${plugin + 1}` : L.deviceName(d),
      on: d.on !== false,
      plugin,
      fixed: L.isMidiKind(d.kind) || L.isInstrumentKind(d.kind) || plugin === -1,
    };
  });
}

// Where a row dragged to before row `to` (0..rows, rows: the end) lands as placeDevice takes it,
// or null when it can't go there (a fixed row, a place among the fixed rows) or doesn't move.
export function slotMove(entries, id, to) {
  const from = entries.findIndex((e) => e.id === id);
  if (from < 0 || entries[from].fixed) return null;
  const firstFree = entries.reduce((n, e, i) => (e.fixed ? i + 1 : n), 0);
  const at = Math.max(firstFree, Math.min(entries.length, to));
  const index = from < at ? at - 1 : at;
  return index === from ? null : index;
}

function h(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

// What Contextual Browsing opens on (contextual.js has the shape): the slot's device in its
// place (the track's own instrument as the instrument), or, with no entry, the empty chain.
export function slotTarget(owner, lane, e) {
  if (!e) return { lane, id: null, index: 0, side: 'audio', name: 'Empty slot' };
  const inst = L.topInstrument(owner?.devices)?.id === e.id;
  return { lane, id: inst ? null : e.id, kind: e.kind, inst, name: e.name };
}

// The slots of the chain on `lane` (a track, RETURN_LANE + r or MASTER_LANE), as an element.
// owner: the track, return or master as core/lite.js gives it. actions: { showDevice(lane, id),
// openContextual(target) }.
export function deviceSlots({ owner, lane, change, engine, song, actions = {} }) {
  const box = h('div', 'mix-slots');
  const entries = slotEntries(owner);
  box.dataset.lane = lane;
  if (!entries.length) {
    const none = h('div', 'mix-slot empty', 'No devices');
    none.title = 'Drop a device here from the browser, or add one in the devices panel; click, right-click or Alt-click to browse for one';
    const browse = (ev) => { ev.preventDefault(); ev.stopPropagation(); actions.openContextual?.(slotTarget(owner, lane, null)); };
    none.oncontextmenu = browse;
    none.onpointerdown = (ev) => { if (ev.button === 0) browse(ev); };
    box.append(none);
    return box;
  }
  const rows = entries.map((e) => {
    const row = h('div', `mix-slot${e.on ? '' : ' off'}${e.fixed ? ' fixed' : ''}${e.plugin != null ? ' plug' : ''}`);
    row.append(h('span', 'n', e.name));
    row.dataset.device = e.id;
    row.title = `${e.name}: click to show it${e.plugin != null ? ', double-click to open its window' : ''}${e.fixed ? '' : ', drag to move it in the chain'}; right-click or Alt-click to browse for it`;
    return row;
  });
  box.append(...rows);
  const contextual = (e) => actions.openContextual?.(slotTarget(owner, lane, e));
  rows.forEach((row, i) => {
    const e = entries[i];
    row.oncontextmenu = (ev) => { ev.preventDefault(); ev.stopPropagation(); contextual(e); };
    row.ondblclick = (ev) => {
      ev.stopPropagation();
      if (e.plugin != null && song?.pluginEditors?.has(`${lane}:${e.plugin}`)) engine.editor?.(lane, e.plugin);
    };
    row.onpointerdown = (ev) => {
      if (ev.button !== 0) return;
      ev.stopPropagation();
      if (ev.altKey) { ev.preventDefault(); contextual(e); return; }
      const y0 = ev.clientY;
      let dragging = false, to = null;
      const rects = rows.map((r) => r.getBoundingClientRect());
      const move = (m) => {
        if (e.fixed) return;
        if (!dragging && Math.abs(m.clientY - y0) < 4) return;
        dragging = true;
        row.classList.add('moving');
        to = rects.findIndex((r) => m.clientY < r.top + r.height / 2);
        if (to < 0) to = rows.length;
        rows.forEach((r, j) => { r.classList.toggle('drop-before', j === to); r.classList.toggle('drop-after', to === rows.length && j === rows.length - 1); });
      };
      const up = () => {
        window.removeEventListener('pointermove', move);
        window.removeEventListener('pointerup', up);
        rows.forEach((r) => r.classList.remove('moving', 'drop-before', 'drop-after'));
        if (!dragging) { actions.showDevice?.(lane, e.id); return; }
        const index = to == null ? null : slotMove(entries, e.id, to);
        if (index != null) song.command('Move device', { cmd: 'placeDevice', lane, id: e.id, index });
      };
      window.addEventListener('pointermove', move);
      window.addEventListener('pointerup', up);
    };
  });
  return box;
}
