// What the CV set's modules (core/devices/cv-*.js, engine src/kinds/cv_*.rs) and the MIDI
// Monitor share: the interface channels a device names, the board slot each device shows its
// readings on (the engine's cv_io.rs board, read back with engine.cvBoard), the pieces of their
// cards (a channel picker, a reading, the note that CV needs the desktop app), and CV Clock In's
// tempo following. A leaf module: it imports only the registry, so the modules load in node.
//
// Voltages: the engine writes volts / 10 (cv_io.rs VOLTS_FULL_SCALE: 1.0 is 10 V on a DC-coupled
// interface such as an ES-8). Channels are 1-based (0: none); outputs 1/2 are the main pair.

import { num, clamp } from './registry.js';

export const VOLTS_FULL_SCALE = 10;
export const CHANNELS = 32; // ripple_engine::external::CHANNELS
export const BOARD_SLOTS = 32; // cv_io.rs BOARD_SLOTS
export const BOARD_WORDS = 256;
// The pulses a quarter note the clocks offer (cv_clock.rs PPQN).
export const PPQN = [1, 2, 4, 8, 12, 16, 24, 48];

export const channelOf = (v, d = 0) => clamp(Math.round(num(v, d)), 0, CHANNELS);
export const volts = (v) => `${v > 0 ? '+' : ''}${v.toFixed(2)} V`;
export const voltsKnob = (lo = -10, hi = 10) => ({ min: lo, max: hi, step: 0.01, show: volts });
export const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
export const pct = (v) => `${Math.round(v * 100)}%`;
const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
// A note's name as Live writes it (C3 = 60).
export const noteName = (n) => `${NOTE_NAMES[((Math.round(n) % 12) + 12) % 12]}${Math.floor(Math.round(n) / 12) - 2}`;

// ---- Board slots: one per device that shows a reading, by its song-unique key ----
//
// A device's key is its uid (core/lite.js uidsFix: unique across the song), or its id where it
// has none yet; ids alone are unique only within a track, so two tracks' MIDI Monitors would
// share a slot.

const slots = new Map(); // key -> 1..BOARD_SLOTS
const SAVED = 'saved:'; // a slot an instrument's saved settings name, held for it (reserveSlot)
// A device's key: its uid, else its id (a device object, or the key itself as a string).
export const slotKey = (x) => (x && typeof x === 'object' ? x.uid || x.id || '' : x || '');
// The slot device `x` (a device, or its key) reads (and its numbers name), taken the first time
// it is asked for; 0 when all are taken. Slots stay with their device while the page lives.
// Readings take them from the top down; a slot to keep in settings (`saved`: CV Instrument's)
// from the bottom up, so a saved one and a reading given out before it was seen rarely meet.
export function boardSlot(x, saved = false) {
  const id = slotKey(x);
  if (!id) return 0;
  if (slots.has(id)) return slots.get(id);
  const used = new Set(slots.values());
  for (let k = 0; k < BOARD_SLOTS; k++) {
    const s = saved ? 1 + k : BOARD_SLOTS - k;
    if (!used.has(s)) { slots.set(id, s); return s; }
  }
  return 0;
}
// A slot saved in an instrument's settings (CV Instrument's), held so that no other device is
// handed it, before its card claims it (the engine reads it as soon as the song plays).
export function reserveSlot(slot) {
  if (!(slot > 0)) return;
  for (const s of slots.values()) if (s === slot) return;
  slots.set(`${SAVED}${slot}`, slot);
}
// A slot an instrument keeps in its settings (CV Instrument's), claimed by its key so no other
// device takes it. False (nothing changes) when another device has it already: a copy that
// saved the same slot, which then takes a slot of its own (boardSlot) when it next needs one.
export function claimSlot(x, slot) {
  const id = slotKey(x);
  if (!id || !(slot > 0)) return false;
  for (const [k, s] of slots) if (s === slot && k !== id && !k.startsWith(SAVED)) return false;
  slots.delete(`${SAVED}${slot}`);
  slots.set(id, slot);
  return true;
}

// ---- Pure readings of a board slot (the engine writes them; tested in node) ----

// MIDI Monitor's entries, newest first: { kind, number, value, channel, beat, ms }
// (midi_monitor.rs: word 0 the count, then WORDS words an entry, ENTRIES in a ring).
export const MONITOR_WORDS = 6;
export const MONITOR_ENTRIES = Math.floor((BOARD_WORDS - 1) / MONITOR_WORDS);
export const MONITOR_KINDS = ['Note Off', 'Note On', 'CC', 'Pitch Bend', 'Pressure', 'Note Bend', 'Slide', 'Note Pressure'];
export function monitorEntries(words, limit = MONITOR_ENTRIES) {
  if (!words) return [];
  const count = Math.round(words[0] || 0);
  const n = Math.min(count, MONITOR_ENTRIES, limit);
  const out = [];
  for (let k = 0; k < n; k++) {
    const i = (((count - 1 - k) % MONITOR_ENTRIES) + MONITOR_ENTRIES) % MONITOR_ENTRIES;
    const b = 1 + MONITOR_WORDS * i;
    out.push({ kind: Math.round(words[b]), number: Math.round(words[b + 1]), value: words[b + 2], channel: Math.round(words[b + 3]), beat: words[b + 4], ms: words[b + 5] });
  }
  return out;
}
// One entry as the Monitor lists it: [time, what, number, value].
export function monitorLine(e) {
  const kind = MONITOR_KINDS[e.kind] ?? '?';
  const s = e.ms / 1000;
  const time = `${Math.floor(s / 60)}:${(s % 60).toFixed(3).padStart(6, '0')}`;
  const bar = Math.floor(e.beat / 4) + 1, beat = Math.floor(e.beat % 4) + 1, six = Math.floor((e.beat % 1) * 4) + 1;
  const pos = `${bar}.${beat}.${six}`;
  const what = e.channel > 0 ? `${kind} ch ${e.channel}` : kind;
  const number = e.kind <= 1 || e.kind >= 5 ? noteName(e.number) : e.kind === 2 ? `CC ${e.number}` : '';
  const value = e.kind <= 1 ? `${Math.round(e.value * 127)}` : e.kind === 3 ? e.value.toFixed(3) : e.kind === 5 ? `${e.value.toFixed(2)} st` : `${Math.round(e.value * 127)}`;
  return [`${time}  ${pos}`, what, number, value];
}

// CV Instrument's calibration on its board (cv_instrument.rs report): the pitch volts now, its
// state (0 idle, 1 running, 2 done, 3 failed), progress, the fit (a, b, cents) and the Hz heard
// at each point, and the run it belongs to.
export const CAL_POINTS = 11;
export const CAL_FIRST = -2;
export function calibrationOf(words) {
  if (!words) return null;
  return {
    volts: words[0], state: Math.round(words[1]), progress: words[2], a: words[3], b: words[4],
    cents: Array.from(words.slice(5, 5 + CAL_POINTS)), heard: Array.from(words.slice(5 + CAL_POINTS, 5 + 2 * CAL_POINTS)),
    run: words[5 + 2 * CAL_POINTS],
  };
}

// ---- Card pieces (each takes the card kit) ----

// Whether CV reaches an interface here (the desktop app); the browser only moves mappings.
export const onDesktop = (kit) => !!kit.engine?.native;

// A channel picker: `label`, its value (0: none), the choices' word ('Out' or 'In'), and what a
// pick does. Data attribute data-cv-channel names the field for tests.
export function channelPick(kit, label, field, value, word, pick, hint) {
  const box = kit.h('label', 'param cv-channel');
  box.append(kit.h('small', null, label));
  const sel = kit.h('select', 'cv-select');
  sel.dataset.cvChannel = field;
  sel.title = hint || `The interface’s ${word === 'Out' ? 'output' : 'input'} channel`;
  for (let c = 0; c <= 16; c++) {
    const o = kit.h('option', null, c ? `${word} ${c}` : 'None');
    o.value = String(c);
    if (c === value) o.selected = true;
    sel.append(o);
  }
  sel.onclick = (e) => e.stopPropagation();
  sel.onchange = () => pick(Number(sel.value));
  box.append(sel);
  return box;
}

// The browser's note: CV goes out only in the desktop app (null there).
export function desktopNote(kit, what = 'Its voltages reach a DC-coupled interface in the desktop app; here it only moves what it is mapped to.') {
  if (onDesktop(kit)) return null;
  const n = kit.h('div', 'cv-note', what);
  n.dataset.cvNote = '';
  return n;
}

// Calls fn about 15 times a second while `el` is on the page.
export function poll(el, fn) {
  let seen = false, last = 0;
  const tick = (now) => {
    if (el.isConnected) seen = true;
    else if (seen) return;
    if (now - last > 66) { last = now; fn(); }
    requestAnimationFrame(tick);
  };
  if (typeof requestAnimationFrame === 'function') requestAnimationFrame(tick);
}

// A reading (text) a device's board slot updates: `show(words)` gives its text.
export function reading(kit, slot, show, cls = 'cv-reading') {
  const el = kit.h('span', cls, '–');
  el.dataset.cvReading = '';
  if (slot > 0 && kit.engine?.cvBoard) {
    poll(el, () => kit.engine.cvBoard(slot).then((w) => { if (w) el.textContent = show(w); }));
  }
  return el;
}

// ---- CV Clock In: the song follows the tempo it hears ----
//
// Each Clock In that follows (on, with an input) is checked ten times a second for the tempo on
// its board slot; while one hears a clock the song's tempo follows it (song.followTempo, as MIDI
// clock and the Tempo Follower do), and when none does any more the following ends as one undo
// step (song.endFollow). Started by the first Clock In card; runs while the page lives.
let follower = null;
export function followClocks(kit) {
  if (follower || typeof setInterval !== 'function' || !kit.song || !kit.engine?.cvBoard) return;
  let following = false;
  follower = setInterval(async () => {
    const song = kit.song;
    const devices = (song.tracks?.() || []).flatMap((t) => (kit.L?.flatDevices ? kit.L.flatDevices(t.devices || []) : t.devices || []));
    const clocks = devices.filter((d) => d.kind === 'cvClockIn' && d.on && d.follow && d.input > 0);
    let bpm = 0;
    for (const d of clocks) {
      const w = await kit.engine.cvBoard(boardSlot(d));
      if (w && w[0] >= 20 && w[0] <= 999) { bpm = Math.round(w[0] * 100) / 100; break; }
    }
    if (bpm > 0) { song.followTempo(bpm, 'Tempo (CV Clock In)'); following = true; } else if (following) { following = false; song.endFollow?.(); }
  }, 100);
}

// The card's body (kit.card) from its groups, leaving out the ones that are null.
export function lay(kit, d, ...els) {
  const [first, second, ...rest] = els.filter(Boolean);
  return kit.card(d, first, second || kit.h('div'), ...rest);
}

// A modulator's rate: Hz, or a note value (`beats`, of `list` [[beats, name]]) when synced.
export function rateKnob(kit, knob, x, live, commit, title, list) {
  const nearest = (beats) => list.reduce((best, [b], i) => (Math.abs(b - beats) < Math.abs(list[best][0] - beats) ? i : best), 0);
  if (x.sync) {
    return kit.param('Rate', {
      get: () => nearest(x.beats), set: (v) => live('beats', list[Math.round(v)][0]),
      commit: (v) => commit(title, 'beats', list[Math.round(v)][0]), min: 0, max: list.length - 1, step: 0.05,
      reset: nearest(1), show: (v) => list[Math.round(v)][1],
    });
  }
  return knob('Rate', 'rate', { min: 0.01, max: 40, step: 0.02, reset: 1, show: (v) => `${v < 10 ? v.toFixed(2) : v.toFixed(1)} Hz`, log: true });
}

// A picture of a voltage over one cycle (`f(phase)` in volts, -10..10).
export function voltPicture(kit, cls, f, color = '#ffb547') {
  const pic = kit.scope(cls, 200, 64);
  const draw = (s) => {
    const g = pic.getContext('2d');
    const W = pic.width, H = pic.height;
    kit.grid(g, W, H, false);
    kit.line(g, W, (p) => f(s, p), (v) => H / 2 - (Math.max(-10, Math.min(10, v)) / 10) * (H / 2 - 3), s.on === false ? '#5b6070' : color);
  };
  return { pic, draw };
}
