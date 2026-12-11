// The CPU meters on the page (Live's CPU meter, Performance Impact and per-device load): the
// engine measures (engine/crates/ripple-engine/src/cpu.rs) and the status carries the readings
// as shares of the audio's deadline (1 = all the time a block lasts). status.cpu, from
// engine.js readStatus or native.js: { load, tracks, inst, returns, master, watch, row }.

// A row of loads for the watched lane (ripple_engine::cpu::ROW): the lane, its instrument, each
// device slot (64), each VST3 insert slot (4).
export const CPU_SLOTS = 64;
export const CPU_INSERTS = 4;
export const CPU_ROW = 2 + CPU_SLOTS + CPU_INSERTS;
export const rowDevice = (slot) => 2 + slot;
export const rowInsert = (slot) => 2 + CPU_SLOTS + slot;

// A load as a percentage for a label: '<1%' for anything that costs next to nothing.
export function cpuText(v) {
  if (!(v > 0)) return '0%';
  if (v < 0.01) return '<1%';
  return `${Math.round(v * 100)}%`;
}

// How hot a load is: 0 calm, 1 busy (past half the deadline), 2 near the edge (past 85%).
export function cpuLevel(v) {
  return v >= 0.85 ? 2 : v >= 0.5 ? 1 : 0;
}

// Performance Impact as lit bars out of IMPACT_BARS: a track's share of the deadline, each bar
// about doubling the last (0.5%, 2%, 5%, 10%, 20%).
export const IMPACT_STEPS = [0.005, 0.02, 0.05, 0.1, 0.2];
export function impactBars(v) {
  let n = 0;
  for (const s of IMPACT_STEPS) if (v >= s) n++;
  return n;
}

// One element of the meter, kept so a frame only touches what changed.
function el(tag, cls) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  return e;
}

// The top bar's CPU meter: a short bar and the percentage.
export function cpuMeter(root) {
  root.replaceChildren();
  const bar = el('i');
  const text = el('span', 'cpu-text');
  root.append(el('small', 'cpu-label'), bar, text);
  root.firstChild.textContent = 'CPU';
  let shown = '';
  let level = -1;
  return (status) => {
    const v = status?.cpu?.load || 0;
    const t = cpuText(v);
    const fill = Math.min(1, v).toFixed(3);
    if (bar.style.getPropertyValue('--load') !== fill) bar.style.setProperty('--load', fill);
    if (t !== shown) {
      shown = t;
      text.textContent = t;
      root.dataset.load = v.toFixed(4);
      root.title = `CPU: the audio engine takes ${t} of the time each block of audio lasts. Over 100% the sound drops out.`;
    }
    const l = cpuLevel(v);
    if (l !== level) {
      level = l;
      root.classList.toggle('busy', l === 1);
      root.classList.toggle('hot', l === 2);
    }
  };
}

// A strip's Performance Impact: IMPACT_BARS small bars. Returns { el, set(v) }.
export function impactMeter() {
  const root = el('div', 'impact');
  for (let i = 0; i < IMPACT_STEPS.length; i++) root.append(el('i'));
  let lit = -1;
  let text = '';
  return {
    el: root,
    set(v) {
      const n = impactBars(v);
      if (n !== lit) {
        lit = n;
        root.dataset.bars = String(n);
        [...root.children].forEach((b, i) => b.classList.toggle('on', i < n));
      }
      const t = cpuText(v);
      if (t !== text) {
        text = t;
        root.dataset.load = v.toFixed(4);
        root.title = `Performance Impact: ${t} of the audio deadline`;
      }
    },
  };
}

const PLUG_ROWS = '.plugins .plug-slot[data-slot]';
const plugLoaded = (row) => row.querySelector('.plug-name')?.textContent !== 'Empty';
// What cards and loaded plug-in slots `root` shows, in one string.
function signature(root) {
  let s = '';
  for (const c of root.querySelectorAll('.device[data-device]')) s += `${c.dataset.device},`;
  for (const r of root.querySelectorAll(PLUG_ROWS)) s += `p${r.dataset.slot}${plugLoaded(r) ? '+' : '-'},`;
  return s;
}

// The device cards' loads in their titles (devices.js): finds each card under `root` once
// (`kinds.slotOf(id)` its engine slot; `kinds.instrument(kind)` and `kinds.midi(kind)` sort
// them) and returns update(cpu, lane), which writes each card's reading when it changed. A
// top-level instrument (or Instrument or Drum Rack) reads the lane's instrument, a plug-in its
// insert slot, an audio device or Audio Effect Rack its slot; MIDI effects aren't timed.
export function cardMeters(root, kinds) {
  const targets = [];
  let missing = false;
  for (const old of root.querySelectorAll('.dev-cpu')) old.remove();
  const add = (host, at) => {
    const span = el('span', 'dev-cpu');
    host.append(span);
    targets.push({ span, at, text: null });
  };
  for (const card of root.querySelectorAll('.device[data-device]')) {
    const head = card.querySelector(':scope > .dev-head');
    if (!head) continue;
    const kind = card.dataset.kind;
    const top = !card.parentElement?.closest('.device');
    if (kind === 'plugin') { add(head, rowInsert(Number(card.dataset.slot))); continue; }
    if (kinds.midi(kind)) continue;
    if (kinds.instrument(kind)) { if (top) add(head, 1); continue; }
    const slot = kinds.slotOf(card.dataset.device);
    if (slot == null) missing = true; // not sent to the engine yet: looked for again next frame
    else if (slot < CPU_SLOTS) add(head, rowDevice(slot));
  }
  // The desktop app's plug-in slots (an instrument's -1, then the inserts), where one is loaded.
  for (const row of root.querySelectorAll(PLUG_ROWS)) {
    if (!plugLoaded(row)) continue;
    const slot = Number(row.dataset.slot);
    add(row, slot < 0 ? 1 : rowInsert(slot));
  }
  const sig = signature(root);
  return {
    get size() { return targets.length; },
    // Still the cards it found: none replaced, added or taken away, no plug-in loaded or removed.
    get live() { return !missing && targets.every((t) => t.span.isConnected) && signature(root) === sig; },
    update(cpu, lane) {
      const ours = cpu?.row && cpu.watch === lane;
      for (const t of targets) {
        const v = ours ? cpu.row[t.at] || 0 : null;
        const text = v == null ? '' : cpuText(v);
        if (text === t.text) continue;
        t.text = text;
        t.span.textContent = text;
        t.span.dataset.load = v == null ? '' : v.toFixed(4);
        t.span.title = v == null ? '' : `CPU: ${text} of the audio deadline`;
        t.span.classList.toggle('busy', v != null && v >= 0.1);
      }
    },
  };
}
