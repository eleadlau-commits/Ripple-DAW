// MIDI mapping, as Ableton's MIDI map mode: Ctrl+Alt+K (or MIDI in the top bar) lights every
// control a controller can move: track volumes, pans and sends, mute, solo and arm, the devices'
// knobs and plug-in parameters, the master volume, the transport, Session slots and scene
// launch. Click one, then move a knob or press a key on the controller: the mapping is saved
// with the song (core/lite.js midiMap) and listed in the mapping table, where its range can be
// changed or it can be taken away (Delete takes away the selected control's mappings).
//
// Out of map mode a mapped CC (or pitch bend) moves its control along its range, smoothly (it
// glides to each new value over a few milliseconds, frame by frame), and the move is one undo
// step once the controller rests. Each mapping keeps the device and channel it was learnt from,
// and has a takeover mode for a knob that doesn't match its control (None: jump; Pick-up: wait
// until the knob reaches it; Value scaling: close in on it), or reads a relative encoder (two's
// complement, sign-magnitude, binary offset). A key, or a CC past half way, presses a button.
// A mapped message moves its control only: it isn't played (in the desktop app either:
// midiMapped tells the app which device, channel and number).
//
// The maths of mappings is in core/lite.js; how a control is read, moved and pressed is the
// app's (`control`, app.js).

import * as L from '../../../core/lite.js';
import { eachDoc, queryAll } from './docs.js';

const GLIDE_S = 0.02; // the glide's time constant
const SETTLE_MS = 500; // a controller resting this long has made its undo step

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

// The positions a glide visits: from `cur` towards `goal` over `dt` seconds.
export function glide(cur, goal, dt) {
  const next = cur + (goal - cur) * (1 - Math.exp(-dt / GLIDE_S));
  return Math.abs(goal - next) < 0.005 ? goal : next;
}

// control: { get(target) → position 0..1 or null, set(target, position, last) (`last`: the
// glide's final step), press(target),
// settle(), text(target, position) → what it reads as, connect() (opens MIDI inputs),
// mapped(ccs, notes) (tells the desktop app) }.
export function createMidiMap({ song, change, root, control, toast = () => {}, onMode = () => {} }) {
  const st = { on: false, sel: null };
  const glides = new Map(); // target → { cur, goal }
  const down = new Map(); // a CC mapped to a button: whether it was past half way
  const heard = new Map(); // a mapping's message → the controller's last value (takeover)
  let raf = 0, last = 0, settleTimer = 0;

  const maps = () => (song.room ? L.midiMapOf(song.room) : []);

  // ---- Messages ----

  // One message from a controller: { type: 'cc' | 'note' | 'bend', channel, number, value
  // (0..1; a bend's -1..1), device? (its name) }. Returns true if mapping took it (it then
  // isn't played).
  function handle({ type, channel, number, value, device }) {
    if (type === 'bend') { number = 0; value = (value + 1) / 2; }
    if (st.on && st.sel) {
      // A bend is learnt once it moves away from its centre (a note once it is pressed).
      if (type === 'cc' || (type === 'bend' && Math.abs(value - 0.5) > 0.05) || (type === 'note' && value > 0)) learn(st.sel, type, channel, number, device);
      return true;
    }
    const list = maps().filter((m) => L.mapHears(m, type, channel, number, device));
    for (const m of list) apply(m, type, value, device);
    return list.length > 0;
  }

  let learning = null;
  async function learn(target, type, channel, number, device) {
    const sig = `${target}|${type}|${channel}|${number}|${device}`;
    if (learning === sig) return; // a knob turning sends many: one mapping
    learning = sig;
    const made = await song.command('MIDI map', { cmd: 'addMapping', mapping: { type, channel, number, target, ...(device ? { device } : {}) } });
    if (made) toast(`${L.messageName(made)}${made.device ? ` (${made.device})` : ''} → ${L.targetName(target, song.room)}`);
  }

  function apply(m, type, value, device) {
    if (L.targetKind(m.target) === 'button') {
      if (type === 'note') { if (value > 0) control.press(m.target); return; }
      const key = `${m.number}|${m.channel}|${m.target}`;
      const was = down.get(key) || false;
      const now = value >= 0.5;
      down.set(key, now);
      if (now && !was) control.press(m.target);
      return;
    }
    if (type === 'note') {
      // A key flips a continuous control between its range's ends.
      if (value <= 0) return;
      const cur = glides.get(m.target)?.goal ?? control.get(m.target) ?? m.min;
      move(m.target, Math.abs(cur - m.max) < Math.abs(cur - m.min) ? m.min : m.max);
      return;
    }
    // Takeover and relative encoders: where the control goes, from where it is now.
    const key = `${m.type}|${m.number}|${m.channel}|${device ?? ''}|${m.target}`;
    const prev = heard.has(key) ? heard.get(key) : null;
    heard.set(key, value);
    const cur = glides.get(m.target)?.goal ?? control.get(m.target);
    const pos = L.takeoverPosition(m, value, prev, cur);
    if (pos != null) move(m.target, pos);
  }

  // Glides a continuous control to `pos`.
  function move(target, pos) {
    const g = glides.get(target);
    if (g) g.goal = pos;
    else glides.set(target, { cur: control.get(target) ?? pos, goal: pos });
    clearTimeout(settleTimer);
    if (!raf) { last = performance.now(); raf = requestAnimationFrame(frame); }
  }

  function frame(now) {
    const dt = Math.min(0.1, Math.max(0.001, (now - last) / 1000));
    last = now;
    for (const [target, g] of glides) {
      g.cur = glide(g.cur, g.goal, dt);
      control.set(target, g.cur, g.cur === g.goal); // the last step: the page catches up
      if (g.cur === g.goal) glides.delete(target);
    }
    if (glides.size) raf = requestAnimationFrame(frame);
    else {
      raf = 0;
      settleTimer = setTimeout(() => control.settle(), SETTLE_MS);
    }
  }

  // ---- Map mode ----

  function setOn(on) {
    st.on = on;
    if (!on) st.sel = null;
    document.body.classList.toggle('midi-map', on);
    root.hidden = !on;
    if (on) control.connect();
    decorate();
    render();
    onMode(on);
  }

  function select(target) {
    st.sel = target;
    learning = null;
    decorate();
    render();
  }

  // Marks every mappable control: lit in map mode, the selected one picked out, and each
  // mapped one labelled with what moves it.
  function decorate() {
    const by = new Map();
    for (const m of maps()) by.set(m.target, [...(by.get(m.target) || []), L.messageName(m)]);
    for (const e of queryAll('[data-map]')) {
      const names = by.get(e.dataset.map);
      if (names) e.dataset.mapped = names.join(', ');
      else delete e.dataset.mapped;
      e.classList.toggle('map-sel', st.on && e.dataset.map === st.sel);
    }
  }

  // In map mode a press on a control picks it (and does nothing else); a press anywhere else
  // but the mapping table lets it go.
  const swallow = (e) => {
    if (!st.on) return;
    const t = e.target.closest?.('[data-map]');
    if (t) { e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation(); }
    return t;
  };
  // (In every window: a panel in its own window maps as here, docs.js.)
  eachDoc((doc) => {
    doc.addEventListener('pointerdown', (e) => {
      if (!st.on) return;
      const t = swallow(e);
      if (t) select(t.dataset.map);
      else if (!root.contains(e.target) && !e.target.closest?.('#midimap-btn')) select(null);
    }, true);
    for (const type of ['click', 'dblclick', 'contextmenu', 'pointerup']) doc.addEventListener(type, swallow, true);
  });

  // While the mode is on, controls drawn again (a panel opening, a song change) are marked too.
  let pending = false;
  new MutationObserver(() => {
    if (!st.on || pending) return;
    pending = true;
    requestAnimationFrame(() => { pending = false; decorate(); });
  }).observe(document.body, { childList: true, subtree: true });

  // Keys in map mode: Delete takes the selected control's mappings away, Esc leaves.
  function key(e) {
    if (!st.on) return false;
    if (e.key === 'Escape') { setOn(false); return true; }
    if ((e.key === 'Delete' || e.key === 'Backspace') && st.sel) {
      const target = st.sel;
      song.command('Remove MIDI mapping', { cmd: 'unmapTarget', target });
      return true;
    }
    return false;
  }

  // ---- The mapping table ----

  function render() {
    if (!st.on) return;
    const list = maps();
    const head = el('div', 'mm-head');
    head.append(el('span', 'mm-title', 'MIDI Mappings'), el('span', 'mm-hint', st.sel ? `Move a knob or press a key to map ${L.targetName(st.sel, song.room)}` : 'Click a control, then move a knob or press a key on your controller'));
    const close = el('button', 'ghost small', 'Done');
    close.title = 'Leave MIDI map mode (Esc)';
    close.onclick = () => setOn(false);
    head.append(close);
    const table = el('div', 'mm-table');
    if (!list.length) table.append(el('div', 'mm-empty', 'No mappings yet.'));
    else {
      const row = (cls, ...cells) => { const r = el('div', `mm-row ${cls}`); r.append(...cells); return r; };
      table.append(row('mm-cols', el('span', null, 'Message'), el('span', null, 'Control'), el('span', null, 'Min'), el('span', null, 'Max'), el('span', null, 'Takeover'), el('span')));
      list.forEach((m, i) => {
        const continuous = L.targetKind(m.target) === 'continuous';
        const range = (k) => {
          if (!continuous) return el('span', 'mm-na', '—');
          const box = el('label', 'mm-range');
          const input = el('input');
          input.type = 'number';
          input.min = '0';
          input.max = '100';
          input.step = '1';
          input.value = String(Math.round(m[k] * 100));
          input.title = `Where ${k === 'min' ? '0' : '127'} puts it, % of its travel`;
          input.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') input.blur(); };
          input.onchange = () => {
            const v = Math.max(0, Math.min(100, Number(input.value) || 0)) / 100;
            song.command('MIDI map range', { cmd: 'updateMapping', index: i, changes: { [k]: v } });
          };
          box.append(input, el('small', null, control.text(m.target, m[k]) || '%'));
          return box;
        };
        const x = el('button', 'mm-del', '×');
        x.title = 'Remove this mapping';
        x.onclick = () => song.command('Remove MIDI mapping', { cmd: 'updateMapping', index: i, changes: null });
        // Takeover (or a relative encoder's kind, for a CC): a select each.
        const mode = el('span', 'mm-mode');
        if (continuous && m.type !== 'note') {
          const pick = (options, value, title, set) => {
            const sel = el('select');
            for (const [k, name] of Object.entries(options)) sel.append(new Option(name, k));
            sel.value = value;
            sel.title = title;
            sel.onkeydown = (e) => e.stopPropagation();
            sel.onchange = () => { song.command('MIDI map mode', { cmd: 'updateMapping', index: i, changes: set(sel.value) }); sel.blur(); };
            return sel;
          };
          if (!m.encoder) mode.append(pick(L.TAKEOVERS, m.takeover || 'none', 'Takeover: what a knob that doesn\'t match the control does', (v) => ({ takeover: v })));
          if (m.type === 'cc') mode.append(pick(L.ENCODERS, m.encoder || 'abs', 'Absolute knob or fader, or a relative encoder', (v) => ({ encoder: v })));
        } else mode.append(el('span', 'mm-na', '—'));
        const msg = el('span', 'mm-msg', L.messageName(m));
        if (m.device) msg.title = m.device;
        const r = row(m.target === st.sel ? 'sel' : '', msg, el('span', 'mm-target', L.targetName(m.target, song.room)), range('min'), range('max'), mode, x);
        r.onpointerdown = (e) => { if (!e.target.closest('input, button')) select(m.target); };
        table.append(r);
      });
    }
    root.replaceChildren(head, table);
  }

  // After every song change: the table and the marks follow, and the desktop app learns which
  // notes and CCs are mapped.
  function refresh() {
    const list = maps();
    // Each mapping's device, channel and number: the desktop app swallows exactly those.
    control.mapped([...new Set(list.filter((m) => m.type === 'cc').map((m) => m.number))], [...new Set(list.filter((m) => m.type === 'note').map((m) => m.number))],
      list.map((m) => ({ type: m.type, channel: m.channel, number: m.number, ...(m.device ? { device: m.device } : {}) })));
    if (!st.on) return;
    decorate();
    render();
  }

  return {
    handle,
    key,
    refresh,
    decorate: () => { if (st.on) decorate(); },
    control, // how controls are read and moved (the surfaces' encoders move devices with it)
    setOn,
    toggle: () => setOn(!st.on),
    get on() { return st.on; },
    get selected() { return st.sel; },
    select,
  };
}
