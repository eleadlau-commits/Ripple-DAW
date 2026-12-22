// The mixer (Ctrl+Alt+M or Alt+M), like Ableton's: every track, group, return and the master as
// a channel strip: input and output, sends (each before or after the fader), pan, the fader
// with its meter, and mute, solo and arm. And the return tracks' rows under the arrangement.
//
// Strips are built when the song changes (and the mixer is open); the meters, the faders of
// automated tracks and the selection move in the app's one animation frame, by transform only,
// so nothing is laid out again while it plays.

import { knob, knobHook, dbText, panText } from './knob.js';
import { fillChoices } from './lazyselect.js';
import { faderPos, faderDb, meterPos } from './fader.js';
import * as L from '../../../core/lite.js';
import { monitorSwitch, canMonitor } from './monitor.js';
import { interfaceInputs, inputChoices, inputKey, parseInputKey, interfaceInputName } from './inputs.js';
import { laneParams } from './retlanes.js';
import { impactMeter } from './cpumeter.js';
import { deviceSlots } from './mixslots.js';
import { mixView, sectionShown, viewKey, openMixMenu, anySolo, unsoloAll } from './mixview.js';

function h(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

// A small select of [value, text] choices (values compared as JSON), or plain text when there is
// nothing to choose.
function ioSelect(choices, value, onChange, title) {
  const sel = h('select');
  const key = JSON.stringify(value ?? null);
  fillChoices(sel, choices, (v) => JSON.stringify(v ?? null) === key);
  sel.onpointerdown = stop;
  sel.onkeydown = stop;
  sel.onchange = () => { onChange(choices[Number(sel.value)][0]); sel.blur(); };
  sel.title = title;
  return sel;
}

// Track Delay (M29 W1, as Live's mixer has it): a field under In/Out, in ms or, with the
// toggle beside it (this computer's setting, as Live's "Show Delay in Samples"), in samples.
// Enter or leaving the field sets it (Rust's setTrackDelay, one undo step); Escape puts it back;
// Up/Down step it (Shift: ten times as much). Not automatable, as in Live.
export const DELAY_UNIT_KEY = 'ripple-lite:trackDelaySamples';
export function delayInSamples(storage = globalThis.localStorage) {
  try { return storage?.getItem?.(DELAY_UNIT_KEY) === '1'; } catch { return false; }
}
function setDelayInSamples(on, storage = globalThis.localStorage) {
  try { storage?.setItem?.(DELAY_UNIT_KEY, on ? '1' : '0'); } catch { /* private mode */ }
}
// What is typed in the field (in its unit) as ms, or null when it isn't a number.
export function parseDelay(text, samples) {
  const v = Number(String(text).replace(/(ms|smp|samples?)\s*$/i, '').trim().replace(',', '.'));
  if (!Number.isFinite(v)) return null;
  return L.trackDelayOf(samples ? L.trackDelayMs(Math.round(v)) : v);
}
function delayField(ms, onSet) {
  const samples = delayInSamples();
  const box = h('span', 'io-delay-box');
  const input = h('input', 'io-delay-val');
  input.type = 'text';
  input.inputMode = 'decimal';
  input.dataset.act = 'track-delay';
  const shown = () => (samples ? String(Math.round(ms * 48)) : (Math.round(ms * 100) / 100).toFixed(2));
  input.value = shown();
  input.title = `Track Delay: heard later (+) or earlier (-) than the other tracks, ${samples ? 'in samples' : 'in milliseconds'}. Earlier is made up by delaying the others (delay compensation: up to 85 ms in the browser, 341 ms in the desktop app). Up/Down step it`;
  input.onpointerdown = stop;
  const commit = () => { const v = parseDelay(input.value, samples); if (v == null || v === L.trackDelayOf(ms)) { input.value = shown(); return; } onSet(v); };
  input.onkeydown = (e) => {
    e.stopPropagation();
    if (e.key === 'Enter') { input.onblur = null; commit(); input.blur(); } else if (e.key === 'Escape') { input.onblur = null; input.value = shown(); input.blur(); } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      const step = (samples ? 1 : 0.1) * (e.shiftKey ? 10 : 1) * (e.key === 'ArrowUp' ? 1 : -1);
      const now = Number(input.value) || 0;
      input.value = samples ? String(Math.round(now + step)) : (Math.round((now + step) * 100) / 100).toFixed(2);
    }
  };
  input.onblur = commit;
  const unit = h('button', 'io-delay-unit', samples ? 'smp' : 'ms');
  unit.dataset.act = 'track-delay-unit';
  unit.title = samples ? 'Show Track Delays in milliseconds' : 'Show Track Delays in samples';
  unit.onpointerdown = stop;
  unit.onclick = (e) => { e.stopPropagation(); setDelayInSamples(!samples); onSet(null); };
  box.append(input, unit);
  return box;
}

const sendShort = (db) => (db <= -70 ? '-inf' : db.toFixed(1));
const stop = (e) => e.stopPropagation();
// The shortest fader the strips shrink to before the mixer scrolls instead (bug 2 of the M26
// referee: the track buttons were cut off at 1280 × 800 with the device panel open).
const MIN_TRAVEL = 60;
// A send as Live 13's slider: a bar you drag left or right on the fader's law (fader.js), its
// level shown as the bar's fill. `o`: the knob's get/set/commit in dB, as for the dial.
const SEND_TOP = faderPos(0);
export function sendSlider(el, { get, set, commit }) {
  el.classList.add('slider');
  const fill = (db) => el.style.setProperty('--fill', `${Math.round((faderPos(db) / SEND_TOP) * 100)}%`);
  fill(get());
  knob(el, {
    get: () => faderPos(get()), set: (p) => { fill(faderDb(p)); set(faderDb(p)); }, commit: (p) => { fill(faderDb(p)); commit(faderDb(p)); },
    min: 0, max: SEND_TOP, step: 1 / 160, reset: 0, show: (p) => sendShort(faderDb(p)), horizontal: true, toParam: (p) => gainOf(faderDb(p)),
  });
}
// A fader's or send's dB as the gain automation writes (the bottom is silence).
const gainOf = (db) => (db <= -70 ? 0 : L.fromDb(db));
const setTransform = (el, t) => { if (el.style.transform !== t) el.style.transform = t; };
const setText = (el, t) => { if (el.textContent !== t) el.textContent = t; };

// A vertical fader with its meter beside it, `travel` pixels long. get/set/commit in dB, as
// knob.js takes them. Returns the parts the frame moves.
function fader({ get, set, commit, title, stereo, travel: TRAVEL }) {
  const box = h('div', 'fader');
  box.style.setProperty('--travel', `${TRAVEL}px`);
  const scale = h('div', 'fader-scale');
  for (const db of [6, 0, -6, -12, -24, -48]) {
    const tick = h('span', null, db > 0 ? `+${db}` : String(db));
    tick.style.top = `${(1 - faderPos(db)) * TRAVEL + 8}px`;
    scale.append(tick);
  }
  const track = h('div', 'fader-track');
  track.title = title;
  const meters = h('div', `meter-v${stereo ? ' stereo' : ''}`);
  // Each bar is the whole gradient, uncovered from the bottom: a cover above it shrinks.
  const bars = (stereo ? [0, 1] : [0]).map(() => { const bar = h('span'); const cover = h('i'); bar.append(cover); meters.append(bar); return cover; });
  const groove = h('div', 'groove');
  const zero = h('div', 'zero');
  zero.style.top = `${(1 - faderPos(0)) * TRAVEL + 8}px`;
  const thumb = h('div', 'thumb');
  track.append(groove, zero, meters, thumb);
  box.append(scale, track);
  const place = (db) => setTransform(thumb, `translateY(${Math.round((1 - faderPos(db)) * TRAVEL)}px)`);
  place(get());
  track.onpointerdown = (e) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    track.setPointerCapture(e.pointerId);
    track.classList.add('held');
    const start = faderPos(get());
    const y0 = e.clientY;
    let db = get();
    const startDb = db;
    let moved = false;
    const target = track.dataset.map; // automation recording follows it (knob.js hook)
    track.onpointermove = (m) => {
      const d = ((y0 - m.clientY) / TRAVEL) * (m.shiftKey ? 0.1 : 1);
      db = faderDb(start + d);
      place(db);
      set(db);
      moved = true;
      if (target) knobHook()?.move(target, gainOf(db));
    };
    track.onpointerup = () => {
      track.onpointermove = track.onpointerup = null;
      track.classList.remove('held');
      if (moved && target && knobHook()?.end(target)) return;
      if (db !== startDb || moved) commit(db);
    };
  };
  track.ondblclick = (e) => {
    e.stopPropagation();
    const target = track.dataset.map;
    if (target && knobHook()) { knobHook().move(target, 1); if (knobHook().end(target)) return; }
    commit(0);
  };
  return { el: box, bars, place };
}

// Cue Out (where previews and the metronome play) is this computer's setting, as the audio
// interface is: kept in localStorage, sent to the desktop app's engine once it runs.
export const CUE_KEY = 'ripple.cueOut';
export function cueOut(storage = globalThis.localStorage) {
  try { return L.extOutOf(Number(storage?.getItem?.(CUE_KEY))); } catch { return 0; }
}
function setCueOut(k, storage = globalThis.localStorage) {
  try { storage?.setItem?.(CUE_KEY, String(L.extOutOf(k))); } catch { /* private mode */ }
}
// Strips made at once; past these, as they scroll into view.
const LAZY_STRIPS = 24;

// An Out choice's interface pair ('ext:2' → 2), or 0.
const extOf = (v) => (typeof v === 'string' && v.startsWith('ext:') ? L.extOutOf(Number(v.slice(4))) : 0);

export function createMixer({ root, song, engine, change, ui, actions }) {
  let open = false;
  let cueSent = false;
  let lastOuts = 2;
  // The interface's pairs past 1/2 as Out choices (the desktop app with more than two outputs).
  const extChoices = () => (engine.native ? Array.from({ length: L.extPairsOf(engine.outputs?.()) }, (_, i) => [`ext:${i + 1}`, L.extOutName(i + 1)]) : []);
  let built = false;
  let lazy = null; // fills blank strips as they scroll near
  // What the frame moves: per strip { bars, place, vol, lane, auto, peak() } and the selection.
  let strips = [];
  let selKey = '';
  let travel = 150;
  // The mixer's height, kept as it changes: read in each render, it made every song change with
  // the mixer open lay the page out once more (it is placed absolutely: its strips never size it).
  let height = 0;
  if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => { height = root.clientHeight; }).observe(root);

  function strip(kind, o) {
    const s = h('div', `strip ${kind}`);
    // What MIDI mapping calls its controls (midimap.js).
    const map = (key) => (kind === 'master' ? (key === 'gain' ? 'master:gain' : null) : `track:${o.lane}:${key}`);
    const mapEl = (el, key) => { const m = map(key); if (m) el.dataset.map = m; };
    s.style.setProperty('--c', o.color);
    const name = h('div', 'strip-name');
    name.append(h('span', 'swatch'), h('span', 'label', o.name));
    name.title = `${o.name}: click to show its devices`;
    s.append(name);
    // Right-click: Configure Mixer (and Hide Section on a section), as Live 13.
    const view = mixView();
    const shows = (id) => sectionShown(view, id);
    const section = (el, id) => { el.dataset.section = id; el.addEventListener('contextmenu', (e) => openMixMenu(e, { section: id, sends: id === 'sends' })); return el; };
    s.oncontextmenu = (e) => openMixMenu(e);
    // Performance Impact: how much of the audio deadline it takes (cpumeter.js).
    const impact = impactMeter();
    if (shows('impact')) s.append(section(impact.el, 'impact'));
    // Its devices, a slot each (mixslots.js).
    if (o.owner && shows('slots')) s.append(section(deviceSlots({ owner: o.owner, lane: o.lane ?? L.MASTER_LANE, change, engine, song, actions }), 'slots'));
    s.onpointerdown = (e) => { if (e.button === 0) o.select(); };
    if (o.lane != null) s.dataset.lane = o.lane;

    // Input and output.
    const io = h('div', 'strip-io');
    const inRow = h('label', 'io');
    inRow.append(h('small', null, 'In'));
    if (o.inputs) {
      inRow.append(ioSelect(o.inputs, o.inputValue, o.setInput, o.inputTitle));
      inRow.classList.add('io-in');
    } else {
      inRow.append(h('span', 'io-val', o.input));
      inRow.title = o.inputTitle || o.input;
    }
    // Where on the track it listens: Pre FX, Post FX or Post Mixer (Audio From a track).
    const tapRow = o.taps ? h('label', 'io io-tap') : null;
    if (tapRow) tapRow.append(h('small', null, ''), ioSelect(o.taps, o.tap, o.setTap, 'Where on that track it listens: before its devices, after them, or after its fader'));
    const outRow = h('label', 'io');
    outRow.append(h('small', null, 'Out'));
    if (o.outputs?.length > 1 || (o.outputs && o.output != null)) {
      const sel = h('select');
      fillChoices(sel, o.outputs, (v) => v === o.output);
      sel.onpointerdown = stop;
      sel.onkeydown = stop;
      sel.onchange = () => { o.setOutput(o.outputs[Number(sel.value)][0]); sel.blur(); };
      sel.title = o.outputTitle || 'Where its sound goes: the master, or a group';
      outRow.append(sel);
    } else {
      outRow.append(h('span', 'io-val', o.outputText || 'Master'));
    }
    io.append(...[inRow, tapRow].filter(Boolean), outRow);
    // The master's Cue Out: where previews and the metronome play.
    if (o.cues) {
      const row = h('label', 'io io-cue');
      row.append(h('small', null, 'Cue'), ioSelect(o.cues, o.cue, o.setCue, 'Cue Out: where previews and the metronome play (this computer’s setting)'));
      io.append(row);
    }
    // Live's Monitor switch (In, Auto, Off) under the input.
    if (o.setMonitor) {
      const row = h('div', 'io io-monitor');
      row.append(h('small', null, ''), monitorSwitch(o.monitor, o.setMonitor));
      io.append(row);
    }
    // MIDI To: an instrument track's notes go to another track's instrument instead.
    if (o.midiTos) {
      const row = h('label', 'io io-midito');
      row.append(h('small', null, 'To'), ioSelect(o.midiTos, o.midiTo, o.setMidiTo, 'MIDI To: where its notes go (its own instrument, or another instrument track while that is armed)'));
      io.append(row);
    }
    // Track Delay.
    if (o.setDelay) {
      const row = h('label', 'io io-delay');
      row.append(h('small', null, 'Dly'), delayField(o.delay || 0, o.setDelay));
      io.append(row);
    }
    if (shows('io')) s.append(section(io, 'io'));

    // Sends: a row per return, so the rows line up across strips.
    const sends = h('div', 'strip-sends');
    for (const r of o.returns) {
      const row = h('div', 'msend');
      if (!o.sends || (o.ret && r.index <= o.index)) { row.classList.add('none'); sends.append(row); continue; }
      const i = r.index;
      row.append(h('small', null, r.key));
      const k = h('span', 'knob');
      const value = () => (o.sends[i] > 0 ? Math.max(-70, L.toDb(o.sends[i])) : -70);
      const set = (db) => o.sends.map((v, j) => (j === i ? L.fromDb(db) : v));
      if (view.sendsSliders) sendSlider(k, { get: value, set: (db) => o.liveSends(set(db)), commit: (db) => o.setSends(set(db)) });
      else {
        knob(k, {
          get: value, set: (db) => o.liveSends(set(db)), commit: (db) => o.setSends(set(db)),
          min: -70, max: 0, step: 0.25, reset: -70, show: sendShort, toParam: gainOf,
        });
      }
      k.title = `Send to ${r.key} ${r.name}: drag ${view.sendsSliders ? 'left or right' : 'up or down'}, double-click for none (right-click: dials or sliders)`;
      mapEl(k, L.AUTOMATABLE.find((x) => x.send === i)?.key);
      if (o.autoSend?.(i)) { k.classList.add('auto'); k.title = `Send ${r.key} is automated: moving it overrides the automation (Re-enable Automation plays it again)`; }
      const pre = h('button', `pre${o.sendsPre[i] ? ' on' : ''}`, 'P');
      pre.title = o.sendsPre[i] ? `Send ${r.key} before the fader (click for after)` : `Send ${r.key} after the fader (click for before)`;
      pre.onpointerdown = stop;
      pre.onclick = () => o.setSendsPre(o.sendsPre.map((p, j) => (j === i ? !p : p)));
      row.append(k, pre);
      sends.append(row);
    }
    if (shows('sends') && o.returns.length) s.append(section(sends, 'sends'));

    // Pan.
    const pan = h('span', 'knob pan');
    if (o.pan != null) {
      knob(pan, { get: () => o.pan * 50, set: (p) => o.live({ pan: p / 50 }), commit: (p) => o.set({ pan: Math.round(p) / 50 }), min: -50, max: 50, step: 0.5, reset: 0, show: panText, horizontal: true, toParam: (p) => p / 50 });
      pan.title = 'Pan: drag left or right, double-click to centre';
      mapEl(pan, 'pan');
      if (o.autoPan) pan.classList.add('auto');
    } else pan.style.visibility = 'hidden';
    s.append(pan);

    // Fader and meter.
    const f = fader({
      get: () => Math.max(-70, L.toDb(o.gain)), set: (db) => { o.live({ gain: L.fromDb(db) }); setText(vol, dbText(db)); },
      commit: (db) => o.set({ gain: L.fromDb(db) }), title: 'Volume: drag (Shift: finer), double-click for 0 dB', stereo: kind === 'master', travel,
    });
    if (o.autoGain) f.el.classList.add('auto');
    mapEl(f.el.querySelector('.fader-track'), 'gain');
    s.append(f.el);
    const vol = h('span', 'knob vol');
    knob(vol, {
      get: () => Math.max(-70, L.toDb(o.gain)), set: (db) => { o.live({ gain: L.fromDb(db) }); f.place(db); },
      commit: (db) => o.set({ gain: L.fromDb(db) }), min: -70, max: 6, step: 0.25, reset: 0, show: dbText, toParam: gainOf,
    });
    vol.title = 'Volume: drag up or down, double-click for 0 dB';
    mapEl(vol, 'gain');
    if (o.autoGain) {
      // Automated: the envelope moves it; moving it by hand overrides the automation, as Live.
      f.el.title = vol.title = 'Volume is automated: moving it overrides the automation (Re-enable Automation plays it again)';
    }
    s.append(vol);

    // Mute, solo, arm.
    const btns = h('div', 'strip-btns');
    let arm = null;
    if (o.mute != null) {
      const m = h('button', `mute${o.mute ? ' on' : ''}`, o.ret ? o.key : String(o.number));
      m.title = 'Track on or off (mute)';
      m.onpointerdown = stop;
      m.onclick = () => o.set({ mute: !o.mute });
      const so = h('button', `solo${o.solo ? ' on' : ''}`, 'S');
      so.title = 'Solo';
      so.onpointerdown = stop;
      so.onclick = () => o.set({ solo: !o.solo });
      mapEl(m, 'mute');
      mapEl(so, 'solo');
      btns.append(m, so);
      if (o.arm) {
        arm = h('button', 'arm', '●');
        arm.title = 'Arm for recording';
        arm.onpointerdown = stop;
        arm.onclick = o.arm;
        mapEl(arm, 'arm');
        btns.append(arm);
      }
    }
    // The master's Unsolo (Live 13): every solo off at once, lit while something is soloed.
    if (o.unsolo) {
      const u = h('button', `unsolo${o.soloed ? ' on' : ''}`, 'Unsolo');
      u.title = o.soloed ? 'Unsolo all: take every track’s and return’s solo off (one undo step)' : 'Unsolo all: nothing is soloed';
      u.disabled = !o.soloed;
      u.onpointerdown = stop;
      u.onclick = o.unsolo;
      btns.append(u);
    }
    s.append(btns);
    // The crossfader assignment, as Live's A and B buttons.
    if (o.setSide && shows('xfade')) {
      const xf = h('div', 'strip-xf');
      for (const side of L.XFADE_SIDES) {
        const b = h('button', `xf${o.side === side ? ' on' : ''}`, side);
        b.title = o.side === side ? `On the crossfader's ${side} side (click: neither)` : `Put it on the crossfader's ${side} side`;
        b.onpointerdown = stop;
        b.onclick = () => o.setSide(o.side === side ? null : side);
        xf.append(b);
      }
      s.append(section(xf, 'xfade'));
    }
    // The master's crossfader.
    if (o.crossfader != null && shows('xfade')) {
      const xf = h('div', 'strip-xfader');
      const range = h('input');
      Object.assign(range, { type: 'range', min: '-1', max: '1', step: '0.01', value: String(o.crossfader) });
      range.title = 'Crossfader: tracks on A fade out towards B, and B towards A (double-click: the middle)';
      range.dataset.map = 'master:crossfader';
      range.onpointerdown = stop;
      range.oninput = () => o.liveCrossfader(Number(range.value));
      range.onchange = () => o.setCrossfader(Number(range.value));
      range.ondblclick = () => { range.value = '0'; o.setCrossfader(0); };
      xf.append(h('small', null, 'A'), range, h('small', null, 'B'));
      s.append(section(xf, 'xfade'));
    }
    strips.push({ el: s, bars: f.bars, place: f.place, vol, arm, lane: o.lane, sel: o.selKey, peak: o.peak, gainAuto: o.gainAuto, impact: impact.set, cpu: o.cpu });
    return s;
  }

  // What every strip's route menus are made of, once a render (not once a strip): the tracks
  // as [lane, "n name"], the instrument tracks among them, and the groups.
  let menus = null;
  function menusOf() {
    if (menus?.tracks === ui.tracks) return menus;
    const named = ui.tracks.map((x) => [x.lane, `${x.lane + 1} ${x.name}`]);
    menus = { tracks: ui.tracks, named, instruments: named.filter((_, i) => ui.tracks[i].instrument), groups: ui.tracks.filter((g) => g.group) };
    return menus;
  }

  // W1: the extra outputs of the instrument plug-in on the track an Audio From names, as
  // choices beside its taps ("Kontakt 3-4"); the one chosen stays listed while its plug-in
  // hasn't said what it has (not loaded yet, or the browser build).
  function plugOuts(input) {
    const src = ui.tracks.find((x) => x.lane === input.from);
    const p = src?.plugins?.find((x) => x.slot === -1);
    const outs = song?.pluginBuses?.get(`${input.from}:-1`)?.outs || [];
    const ks = outs.map((_, k) => k);
    if (input.out != null && !ks.includes(input.out)) ks.push(input.out);
    return p || input.out != null ? ks.map((k) => [`out:${k}`, L.plugOutName(p?.name, outs, k)]) : [];
  }

  function trackStrip(t, returns, hidden) {
    const reach = L.routeReach(ui.tracks); // every choice from one walk of the routes
    const { named, instruments, groups: allGroups } = menusOf();
    const groups = allGroups.filter((g) => g.lane !== t.lane && reach.fits(t.lane, 'output', g.lane));
    // Only the menus this strip shows (an instrument track's MIDI From and To, another's Audio From).
    const pick = (list, kind) => list.filter(([lane]) => lane !== t.lane && reach.fits(t.lane, kind, lane));
    // The interface's inputs by name (Focusrite In 1, In 1+2...; gaps-found 7), then the rest.
    const ins = interfaceInputs(engine);
    const inChoices = inputChoices(ins);
    const own = t.input.from == null ? inputKey(L.interfaceInput(t.input)) : null;
    if (own && !inChoices.some(([k]) => k === own)) inChoices.unshift([own, interfaceInputName(t.input, ins)]);
    const audioFroms = t.group || t.instrument ? null : [...inChoices, ...pick(named, 'input'), ...returns.map((r) => [r.lane, `${r.key} ${r.name}`]), ['master', 'Resampling'], ...(engine.native || t.input.from === 'link' ? [['link', 'Link Audio']] : [])];
    const midiFroms = t.instrument ? [[null, 'All ins'], ...pick(instruments, 'midiFrom')] : null;
    const midiTos = t.instrument ? [[null, 'Own instrument'], ...pick(instruments, 'midiTo')] : null;
    const set = (label, c) => song.setTrack(label, t.lane, c);
    const s = strip(t.group ? 'group' : 'track', {
      name: t.name, color: t.color, lane: t.lane, number: t.lane + 1, owner: t,
      input: 'Its tracks',
      inputs: t.group ? null : t.instrument ? midiFroms : audioFroms,
      inputValue: t.instrument ? t.midiFrom : t.input.from == null ? own : t.input.from,
      setInput: t.instrument ? (v) => set('MIDI From', { midiFrom: v }) : (v) => {
        const i = parseInputKey(v);
        const input = i ? { from: null, out: null, channel: i.channel, stereo: i.stereo } : { from: v, out: null };
        return Promise.resolve(set('Audio From', { input })).then(() => actions.inputChanged?.(t.lane));
      },
      // Where on that track it listens, or (W1) one of its instrument plug-in's other outputs.
      taps: !t.group && !t.instrument && t.input.from != null && t.input.from !== 'master' && t.input.from !== 'link' ? [...L.TAPS, ...plugOuts(t.input)] : null,
      tap: t.input.out != null ? `out:${t.input.out}` : t.input.tap,
      setTap: (v) => (String(v).startsWith('out:') ? set('Audio From', { input: { out: Number(v.slice(4)) } }) : set('Audio From tap', { input: { tap: v, out: null } })),
      midiTos: t.instrument ? midiTos : null, midiTo: t.midiTo, setMidiTo: (v) => set('MIDI To', { midiTo: v }),
      side: t.xfade, setSide: (xfade) => set('Crossfade assign', { xfade }),
      // Track Delay through Rust (null: only the unit changed, so just draw again).
      delay: t.trackDelay, setDelay: (ms) => (ms == null ? render() : song.setTrackDelay(t.lane, ms)),
      monitor: t.monitor, setMonitor: canMonitor(t) ? (m) => actions.setMonitor(t.lane, m) : null,
      inputTitle: t.group ? 'A group plays the tracks routed to it' : t.instrument ? 'MIDI From: every MIDI input and the computer keyboard when armed, or another track’s notes too' : 'Audio From: an input of the audio interface (or a pair, stereo), another track (at a tap), a return, the master (Resampling), or Link Audio (the channel chosen in Sync); heard when armed',
      outputs: [[null, 'Master'], ...groups.map((g) => [g.lane, g.name]), ...extChoices()], output: t.extOut && t.output == null ? `ext:${t.extOut}` : t.output,
      outputTitle: 'Where its sound goes: the master, a group, or another output of the audio interface (Ext. Out)',
      setOutput: (v) => song.setTrack('Audio to', t.lane, extOf(v) ? { output: null, extOut: extOf(v) } : { output: v, extOut: 0 }),
      returns, sends: t.sends, sendsPre: t.sendsPre,
      liveSends: (sends) => engine.fx(t.lane, { ...t, sends }),
      setSends: (sends) => song.setTrack('Send', t.lane, { sends }),
      setSendsPre: (sendsPre) => song.setTrack('Send pre/post', t.lane, { sendsPre }),
      autoSend: (i) => { const a = L.AUTOMATABLE.find((x) => x.send === i); return a && t.automation[a.key]; },
      gain: t.gain, pan: t.pan, mute: t.mute, solo: t.solo, autoGain: !!t.automation.gain, autoPan: !!t.automation.pan,
      gainAuto: t.automation.gain || null,
      live: (c) => engine.track(t.lane, { ...t, ...c }),
      set: (c) => song.setTrack(c.gain != null ? 'Volume' : c.pan != null ? 'Pan' : c.mute != null ? 'Mute' : 'Solo', t.lane, c),
      arm: t.group ? null : () => actions.toggleArm(t.lane),
      select: () => actions.selectLane(t.lane), selKey: `t${t.lane}`,
      peak: (st) => st.peaks[t.lane] || 0,
      cpu: (st) => st.cpu?.tracks?.[t.lane] || 0,
    });
    if (hidden.has(t.lane)) s.hidden = true;
    const depth = L.groupsOf(ui.tracks, t.lane).length;
    if (depth) { s.classList.add('in-group'); s.style.setProperty('--group', ui.tracks[t.output].color); }
    return s;
  }

  function returnStrip(r, returns) {
    return strip('ret', {
      name: `${r.key} ${r.name}`, color: r.color, lane: r.lane, ret: true, index: r.index, key: r.key, owner: r,
      input: 'Sends', inputTitle: 'What the tracks (and earlier returns) send it', outputText: 'Master',
      outputs: extChoices().length ? [[null, 'Master'], ...extChoices()] : null, output: r.extOut ? `ext:${r.extOut}` : null,
      outputTitle: 'Where its sound goes: the master, or another output of the audio interface (Ext. Out)',
      setOutput: (v) => song.setReturn('Audio to', r.index, { extOut: extOf(v) }),
      returns, sends: r.sends, sendsPre: r.sendsPre,
      liveSends: (sends) => engine.fx(r.lane, { ...r, sends }),
      setSends: (sends) => song.setReturn('Send', r.index, { sends }),
      setSendsPre: (sendsPre) => song.setReturn('Send pre/post', r.index, { sendsPre }),
      gain: r.gain, pan: r.pan, mute: r.mute, solo: r.solo,
      live: (c) => engine.track(r.lane, { ...r, ...c }),
      set: (c) => song.setReturn(c.gain != null ? 'Return volume' : c.pan != null ? 'Return pan' : c.mute != null ? 'Mute return' : 'Solo return', r.index, c),
      side: r.xfade, setSide: (xfade) => song.setReturn('Crossfade assign', r.index, { xfade }),
      // Track Delay, as a track's (M30: Rust's setTrackDelay on the return's lane).
      delay: r.trackDelay, setDelay: (ms) => (ms == null ? render() : song.setTrackDelay(r.lane, ms)),
      select: () => actions.selectReturn(r.index), selKey: `r${r.index}`,
      peak: (st) => st.returns?.[r.index] || 0,
      cpu: (st) => st.cpu?.returns?.[r.index] || 0,
    });
  }

  function masterStrip(returns) {
    const m = L.masterOf(song.room);
    return strip('master', {
      name: 'Master', color: '#46d1e0', input: 'Mix', outputText: 'Out 1/2', returns, sends: null, owner: L.masterTrack(song.room),
      cues: extChoices().length ? [[0, '1/2'], ...extChoices().map(([v, text]) => [extOf(v), text.replace('Ext. Out ', '')])] : null,
      cue: cueOut(), setCue: (k) => { setCueOut(k); engine.cueOut?.(k); render(); },
      gain: m.gain, pan: null, mute: null,
      live: (c) => engine.master(c.gain),
      set: (c) => song.setMaster('Master volume', { gain: c.gain }),
      crossfader: m.crossfader, liveCrossfader: (v) => engine.crossfader(v),
      setCrossfader: (crossfader) => song.setMaster('Crossfader', { crossfader }),
      unsolo: () => change('Unsolo all', (w, r) => unsoloAll(w, r, (c) => song.rust(c))), soloed: anySolo(ui.tracks, returns),
      select: () => actions.showMaster(), selKey: 'm',
      peak: (st, ch) => st.master?.[ch] || 0,
      cpu: (st) => st.cpu?.master || 0,
    });
  }

  // What the strips' content past the fader took, per layout (the window's height, the view, the
  // sends, the longest chain): the fader is shortened by it once, then kept for that layout.
  const overByLayout = new Map();
  function render() {
    built = false;
    if (!open) return;
    built = true;
    const returns = song.room ? L.returnsOf(song.room) : [];
    const view = mixView();
    // The faders take the height the rest of the strip leaves (one read, when the strips are built).
    // The device slots above take up to the longest chain's rows (mixslots.js, at most 132 px).
    const chainRows = sectionShown(view, 'slots') ? Math.max(1, ...[...ui.tracks, ...returns].map((t) => t.devices?.length || 0)) : 0;
    if (!height) height = root.clientHeight;
    const sendRows = sectionShown(view, 'sends') ? returns.length : 0;
    const guess = Math.min(420, height - 300 - sendRows * 22 - (chainRows ? Math.min(136, chainRows * 19 + 6) : 0) + (sectionShown(view, 'io') ? 0 : 60));
    const layout = `${height}|${viewKey(view)}|${sendRows}|${chainRows}|${ui.tracks.length > 0}`;
    travel = Math.max(MIN_TRAVEL, guess - (overByLayout.get(layout) || 0));
    build(returns, view);
    // A strip whose content runs past its bottom (an instrument track's MIDI To row, a short
    // window) hides its buttons: measured once per layout, the faders shorten by what is over.
    if (!overByLayout.has(layout)) {
      const over = Math.max(0, ...strips.map((x) => (x.el.isConnected ? x.el.scrollHeight - x.el.clientHeight : 0)));
      overByLayout.set(layout, over);
      if (over > 0 && travel > MIN_TRAVEL) {
        travel = Math.max(MIN_TRAVEL, guess - over);
        build(returns, view);
      }
    }
    // Still over at the shortest fader (a very short window): every strip as tall as the
    // tallest one's content, and the mixer scrolls to its buttons.
    root.style.removeProperty('--strip-h');
    if (travel <= MIN_TRAVEL) root.style.setProperty('--strip-h', `${Math.max(0, ...strips.map((x) => (x.el.isConnected ? x.el.scrollHeight + x.el.offsetHeight - x.el.clientHeight : 0)))}px`);
  }

  function build(returns, view) {
    strips = [];
    selKey = '';
    const hidden = L.hiddenLanes(ui.tracks);
    const lane = h('div', 'mix-tracks');
    // Past a screenful, each track's strip is a blank of its width until it scrolls near (a
    // 500-track mixer builds what shows).
    lazy?.disconnect();
    lazy = ui.tracks.length > LAZY_STRIPS && typeof IntersectionObserver !== 'undefined' ? new IntersectionObserver((seen) => {
      for (const e of seen) {
        if (!e.isIntersecting || !e.target.isConnected) continue;
        lazy.unobserve(e.target);
        const t = ui.tracks[Number(e.target.dataset.lane)];
        if (t) { e.target.replaceWith(trackStrip(t, returns, hidden)); selKey = ''; } // the frame marks the selection on it
      }
    }, { root, rootMargin: '0px 600px' }) : null;
    for (const t of ui.tracks) {
      if (!lazy || t.lane < LAZY_STRIPS) { lane.append(trackStrip(t, returns, hidden)); continue; }
      const blank = h('div', `strip blank${t.group ? ' group' : ''}`);
      blank.dataset.lane = t.lane;
      if (hidden.has(t.lane)) blank.hidden = true;
      lane.append(blank);
      lazy.observe(blank);
    }
    const rets = h('div', 'mix-returns');
    if (sectionShown(view, 'returns') && song.room && L.returnsHidden(song.room) && returns.length) {
      // Hidden with the song (the arrangement's Hide returns): a slim button shows them again.
      rets.classList.add('hidden-returns');
      const show = h('button', 'ghost small ret-show', `Returns (${returns.length})`);
      show.title = 'The return tracks are hidden (they still play): click to show them (Ctrl+Alt+Shift+H)';
      show.onclick = () => actions.toggleReturns?.();
      rets.append(show);
    } else if (sectionShown(view, 'returns')) {
      for (const r of returns) rets.append(returnStrip(r, returns));
      if (returns.length < L.MAX_RETURNS) {
        const add = h('button', 'mix-add', '+');
        add.title = 'Add a return track (Ctrl+Alt+T)';
        add.onclick = () => actions.addReturn();
        rets.append(add);
      }
    } else rets.hidden = true;
    rets.dataset.section = 'returns';
    root.style.setProperty('--sends', String(returns.length));
    root.replaceChildren(lane, rets, h('div', 'spacer'), masterStrip(returns));
    // Still over at the shortest fader (a very short window): the mixer scrolls.
    root.classList.toggle('mix-scroll', travel <= MIN_TRAVEL);
  }

  function setOpen(on = !open) {
    open = on;
    root.hidden = !on;
    document.body.classList.toggle('mixer-open', on);
    if (on) render();
  }

  // Every frame while open: the meters, automated faders and the selection.
  function frame(status, pos) {
    // The desktop app's engine runs: it gets this computer's Cue Out once.
    if (!cueSent && engine.native && status?.audio) { cueSent = true; engine.cueOut?.(cueOut()); }
    // The interface's outputs came (or changed): the Out choices follow.
    const outs = engine.native ? engine.outputs?.() || 2 : 2;
    if (outs !== lastOuts) { lastOuts = outs; built = false; }
    if (!open) return;
    if (!built) render();
    const key = `${ui.master ? 'm' : ui.ret != null ? `r${ui.ret}` : `t${ui.lane}`}|${[...ui.armed].join()}`;
    const selChanged = key !== selKey;
    selKey = key;
    const now = key.split('|')[0];
    for (const s of strips) {
      if (selChanged) {
        s.el.classList.toggle('sel', s.sel === now);
        if (s.arm) s.arm.classList.toggle('on', ui.armed.has(s.lane));
      }
      if (s.el.hidden) continue;
      s.bars.forEach((b, ch) => setTransform(b, `scaleY(${(1 - meterPos(s.peak(status, ch))).toFixed(3)})`));
      if (s.cpu && status) s.impact(s.cpu(status));
      if (s.gainAuto && !ui.overridden?.(s.lane, 'gain') && !s.el.querySelector('.fader-track.held')) {
        const g = L.valueAt(s.gainAuto, pos);
        if (g != null) { const db = Math.max(-70, L.toDb(g)); s.place(db); setText(s.vol, dbText(db)); }
      }
    }
  }

  return { get open() { return open; }, setOpen, render, frame };
}

// Unsolo all (Live 13's button in the Main track), one undo step; false when nothing was soloed.
export function unsoloCommand(song, change) {
  if (!song.room || !anySolo(song.tracks(), L.returnsOf(song.room))) return false;
  change('Unsolo all', (w, r) => unsoloAll(w, r, (c) => song.rust?.(c)));
  return true;
}

// The automation lane's parameter picker in a return's or the master's header (automation
// mode): its mixer controls, then each device's.
function lanePicker(owner, lane, ui, onPick, returns) {
  const pick = h('select', 'auto-param');
  pick.title = 'The parameter this lane\'s automation shows';
  for (const [label, list] of laneParams(owner, lane, returns)) {
    const og = h('optgroup');
    og.label = label;
    for (const a of list) og.append(new Option(`${a.name}${owner.automation?.[a.key] ? ' •' : ''}`, a.key));
    pick.append(og);
  }
  pick.value = ui.autoKeys.get(lane) || 'gain';
  pick.onpointerdown = stop;
  pick.onkeydown = stop;
  pick.onchange = () => { ui.autoKeys.set(lane, pick.value); onPick(); pick.blur(); };
  return pick;
}

// The return tracks under the arrangement, as Ableton has them: a row each (click: its devices
// show below; M, S, volume, pan, and its meter), a button to add one, and the master's row. In
// automation mode each row grows an automation lane (retlanes.js) on the song's time scale.
export function createReturnRows({ root, song, engine, change, ui, actions, lanes = null }) {
  const meters = [];
  let selKey = '';
  const rowEls = [];
  let masterRow = null, masterMeter = null;

  // In automation mode: a lane for `lane` in the row's lane cell, and the picker in its head.
  function autoLane(row, head, laneCell, owner, lane) {
    if (!ui.auto || !lanes) return;
    row.classList.add('auto');
    head.append(lanePicker(owner, lane, ui, render, L.returnsOf(song.room).length));
    const c = document.createElement('canvas');
    laneCell.replaceChildren(c);
    lanes.attach(c, lane);
  }

  function render() {
    meters.length = 0;
    rowEls.length = 0;
    selKey = '';
    lanes?.detach();
    const list = song.room ? L.returnsOf(song.room) : [];
    // Hidden (saved with the song): no rows, the foot says so and shows them again.
    const hidden = !!song.room && L.returnsHidden(song.room) && list.length > 0;
    const rows = (hidden ? [] : list).map((r) => {
      const row = h('div', 'ret-row');
      row.style.setProperty('--c', r.color);
      row.dataset.ret = r.index;
      const head = h('div', 'ret-head');
      const name = h('span', 'name', `${r.key} ${r.name}`);
      name.title = 'Double-click to rename';
      name.ondblclick = (e) => {
        e.stopPropagation();
        const input = h('input');
        input.value = r.name;
        name.replaceChildren(input);
        input.focus();
        input.select();
        const done = (keep) => {
          input.onblur = null;
          if (keep && input.value.trim() && input.value.trim() !== r.name) song.setReturn('Rename return', r.index, { name: input.value.trim() });
          else render();
        };
        input.onkeydown = (ev) => { ev.stopPropagation(); if (ev.key === 'Enter') done(true); if (ev.key === 'Escape') done(false); };
        input.onblur = () => done(true);
      };
      const set = (label, c) => song.setReturn(label, r.index, c);
      const mute = h('button', `mute${r.mute ? ' on' : ''}`, 'M');
      mute.title = `Mute return ${r.key}`;
      mute.onpointerdown = stop;
      mute.onclick = () => set('Mute return', { mute: !r.mute });
      const solo = h('button', `solo${r.solo ? ' on' : ''}`, 'S');
      solo.title = `Solo return ${r.key} (its tracks keep feeding it)`;
      solo.onpointerdown = stop;
      solo.onclick = () => set('Solo return', { solo: !r.solo });
      const vol = h('span', 'knob vol');
      knob(vol, {
        get: () => L.toDb(r.gain), set: (db) => engine.track(r.lane, { ...r, gain: L.fromDb(db) }),
        commit: (db) => set('Return volume', { gain: L.fromDb(db) }), min: -70, max: 6, step: 0.25, reset: 0, show: dbText,
      });
      vol.title = 'Volume: drag up or down, double-click for 0 dB';
      const pan = h('span', 'knob pan');
      knob(pan, {
        get: () => r.pan * 50, set: (p) => engine.track(r.lane, { ...r, pan: p / 50 }),
        commit: (p) => set('Return pan', { pan: Math.round(p) / 50 }), min: -50, max: 50, step: 0.5, reset: 0, show: panText, horizontal: true,
      });
      pan.title = 'Pan: drag left or right, double-click to centre';
      for (const [el, key] of [[vol, 'gain'], [pan, 'pan'], [mute, 'mute'], [solo, 'solo']]) el.dataset.map = `track:${r.lane}:${key}`;
      const meter = h('div', 'meter');
      meter.append(h('i'));
      meters[r.index] = meter.firstChild;
      const knobs = h('div', 'knobs');
      knobs.append(vol, pan);
      head.append(h('span', 'swatch'), name, mute, solo, knobs, meter);
      const lane = h('div', 'ret-lane');
      lane.append(h('span', null, r.devices.map((d) => (d.kind === 'plugin' ? r.plugins.find((p) => p.slot === d.slot)?.name : L.deviceName(d))).filter(Boolean).join(' → ') || 'No devices'));
      row.append(head, lane);
      autoLane(row, head, lane, r, r.lane);
      row.onpointerdown = (e) => { if (e.button === 0) actions.selectReturn(r.index); };
      rowEls[r.index] = row;
      return row;
    });
    const foot = h('div', 'ret-foot');
    if (!hidden && list.length < L.MAX_RETURNS) {
      const add = h('button', 'ghost small ret-add', '+ Return track');
      add.title = 'Add a return track (Ctrl+Alt+T)';
      add.onclick = () => actions.addReturn();
      foot.append(add);
    }
    foot.append(h('span', 'hint', hidden ? `${list.length} return track${list.length === 1 ? '' : 's'} hidden (still playing)` : list.length ? 'Return tracks: send to them from a track’s Sends, or in the mixer (Ctrl+Alt+M)' : 'No return tracks'));
    if (list.length && actions.toggleReturns) {
      const t = h('button', 'ghost small ret-toggle', hidden ? 'Show returns' : 'Hide returns');
      t.title = `${hidden ? 'Show' : 'Hide'} the return tracks in the arrangement and the mixer, kept with the song (Ctrl+Alt+Shift+H)`;
      t.onclick = () => actions.toggleReturns();
      foot.append(t);
    }
    root.replaceChildren(...rows, foot, masterRowOf());
  }

  // The master's row, last (as Live's Main track): its volume and meter, and its lane.
  function masterRowOf() {
    const m = L.masterOf(song.room);
    const row = h('div', 'ret-row master-row');
    row.style.setProperty('--c', '#46d1e0');
    const head = h('div', 'ret-head');
    const vol = h('span', 'knob vol');
    knob(vol, {
      get: () => Math.max(-70, L.toDb(m.gain)), set: (db) => engine.master(L.fromDb(db)),
      commit: (db) => song.setMaster('Master volume', { gain: L.fromDb(db) }), min: -70, max: 6, step: 0.25, reset: 0, show: dbText, toParam: gainOf,
    });
    vol.title = 'Master volume: drag up or down, double-click for 0 dB';
    vol.dataset.map = 'master:gain';
    if (m.automation.gain) vol.classList.add('auto');
    const meter = h('div', 'meter');
    meter.append(h('i'));
    masterMeter = meter.firstChild;
    const knobs = h('div', 'knobs');
    knobs.append(vol);
    head.append(h('span', 'swatch'), h('span', 'name', 'Master'), knobs, meter);
    const lane = h('div', 'ret-lane');
    lane.append(h('span', null, m.devices.map((d) => L.deviceName(d)).join(' → ') || 'No devices'));
    row.append(head, lane);
    autoLane(row, head, lane, m, L.MASTER_LANE);
    row.onpointerdown = (e) => { if (e.button === 0) actions.showMaster(); };
    masterRow = row;
    return row;
  }

  function frame(status) {
    const key = ui.master ? 'm' : ui.ret != null ? String(ui.ret) : '';
    if (key !== selKey) {
      selKey = key;
      rowEls.forEach((el, i) => el?.classList.toggle('sel', String(i) === key));
      masterRow?.classList.toggle('sel', key === 'm');
    }
    if (masterMeter) setTransform(masterMeter, `scaleX(${Math.min(1, Math.max(status.master?.[0] || 0, status.master?.[1] || 0) * 1.4).toFixed(3)})`);
    for (let i = 0; i < meters.length; i++) if (meters[i]) setTransform(meters[i], `scaleX(${Math.min(1, (status.returns?.[i] || 0) * 1.4).toFixed(3)})`);
  }

  return { render, frame };
}
