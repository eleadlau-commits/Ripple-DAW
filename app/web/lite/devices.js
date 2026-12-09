// The device panel along the bottom, like Ableton's detail view: the selected track's EQ,
// compressor and sends on the left (with the selected audio clip's warp settings first), the two return tracks (A reverb, B delay) on the right.
// Every value is a number box you drag (knob.js): it sounds while you drag, and letting go makes
// one undo step. Shift+Tab shows or hides the panel.

import { knob, dbText, panText } from './knob.js';
import { eqDb, freqAt, xOfFreq } from './eqcurve.js';
import * as L from '../../../core/lite.js';

const hz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(f >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const pct = (v) => `${Math.round(v * 100)}%`;
const sendText = (g) => (g <= 0 ? '-inf' : dbText(L.toDb(g)));

// Delay times, in beats of the song's tempo, as note lengths.
export const DELAY_TIMES = [
  [0.25, '1/16'], [0.5, '1/8'], [0.75, '1/8 dotted'], [1, '1/4'], [1.5, '1/4 dotted'],
  [2, '1/2'], [3, '1/2 dotted'], [4, '1 bar'],
];
const timeIndex = (beats) => DELAY_TIMES.reduce((best, [b], i) => (Math.abs(b - beats) < Math.abs(DELAY_TIMES[best][0] - beats) ? i : best), 0);

function h(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

export function createDevices({ root, song, engine, change, ui }) {
  let grMeter = null;
  const retMeters = [];

  // A labelled number box. opts as knob.js takes them.
  function param(label, opts) {
    const box = h('label', 'param');
    box.append(h('small', null, label));
    const k = h('span', 'knob');
    k.title = `${label}: drag up or down (Shift: finer), double-click to reset`;
    knob(k, opts);
    box.append(k);
    return box;
  }

  function toggle(text, on, title, onClick) {
    const b = h('button', `dev-on${on ? ' on' : ''}`, text);
    b.title = title;
    b.onclick = (e) => { e.stopPropagation(); onClick(); };
    return b;
  }

  function device(title, cls, on, onToggle) {
    const d = h('div', `device ${cls}${on === false ? ' off' : ''}`);
    const head = h('div', 'dev-head');
    if (on != null) head.append(toggle('', on, `${title} on or off`, onToggle));
    head.append(h('span', 'dev-title', title));
    d.append(head);
    return d;
  }

  // ---- VST3 plug-ins (desktop app) ----

  const params = new Map(); // `${lane}:${slot}` → the plug-in's parameters, once read
  let open = null; // the slot whose parameters show: `${lane}:${slot}`
  let picking = null; // the slot the plug-in list is open for

  // The plug-ins a track holds, one row per slot; the open one shows its parameters as knobs.
  function pluginsDevice(t) {
    const native = !!engine.native;
    const d = device('Plug-ins', 'plugins');
    if (!native) {
      d.append(h('small', 'dev-note', t.plugins.length ? 'Plug-ins play in the desktop app; they stay in the song here.' : 'VST3 plug-ins work in Ripple Workspace for Windows.'));
    }
    const slots = [...(t.instrument ? [-1] : []), ...Array.from({ length: L.INSERTS }, (_, i) => i)];
    const list = h('div', 'plug-slots');
    for (const slot of slots) {
      const p = t.plugins.find((x) => x.slot === slot);
      const key = `${t.lane}:${slot}`;
      const row = h('div', `plug-slot${open === key ? ' open' : ''}`);
      row.dataset.slot = slot;
      const label = h('span', 'plug-name', p ? p.name : slot === -1 ? 'Instrument: built-in synth' : 'Empty');
      const err = song.pluginErrors?.get(key);
      if (p) label.title = p.name;
      if (err) { label.classList.add('error'); label.title = err; }
      row.append(h('small', null, slot === -1 ? 'Inst' : String(slot + 1)), label);
      if (p) {
        label.onclick = (e) => { e.stopPropagation(); open = open === key ? null : key; render(); };
        if (song.pluginEditors?.has(key)) {
          const ed = h('button', 'dev-btn plug-edit', 'Edit');
          ed.title = `Open ${p.name}'s window`;
          ed.onclick = (e) => { e.stopPropagation(); engine.editor(t.lane, slot); };
          row.append(ed);
        }
        const x = h('button', 'dev-btn plug-remove', '×');
        x.title = `Remove ${p.name}`;
        x.onclick = (e) => { e.stopPropagation(); if (open === key) open = null; params.delete(key); change('Remove plug-in', (w, r) => L.setPlugin(w, r, t.lane, slot, null)); };
        row.append(x);
      } else if (native) {
        const add = h('button', 'dev-btn plug-add', '+');
        add.title = slot === -1 ? 'Play this track with a VST3 instrument' : 'Add a VST3 effect';
        add.onclick = (e) => { e.stopPropagation(); picking = picking === key ? null : key; render(); };
        row.append(add);
      }
      list.append(row);
      if (picking === key) list.append(picker(t, slot));
    }
    // Slots on the left, the open plug-in's parameters beside them.
    const body = h('div', 'plug-body');
    body.append(list);
    if (open && open.startsWith(`${t.lane}:`) && native) body.append(paramKnobs(t, Number(open.split(':')[1])));
    d.append(body);
    return d;
  }

  let available = null; // engine.plugins(), read once
  function picker(t, slot) {
    const box = h('div', 'plug-picker');
    if (!available) {
      box.append(h('small', null, 'Looking for plug-ins…'));
      engine.plugins().then((l) => { available = l; render(); });
      return box;
    }
    const fits = available.filter((p) => !p.error && (slot === -1 ? p.instrument : !p.instrument));
    if (!fits.length) box.append(h('small', null, slot === -1 ? 'No VST3 instruments installed.' : 'No VST3 effects installed.'));
    for (const p of fits) {
      const b = h('button', 'plug-choice', p.name);
      b.title = `${p.vendor} · ${p.categories}\n${p.path}`;
      b.onclick = (e) => {
        e.stopPropagation();
        picking = null;
        open = `${t.lane}:${slot}`;
        change('Add plug-in', (w, r) => L.setPlugin(w, r, t.lane, slot, { path: p.path, cid: p.cid, name: p.name, instrument: p.instrument }));
      };
      box.append(b);
    }
    return box;
  }

  function paramKnobs(t, slot) {
    const key = `${t.lane}:${slot}`;
    const box = h('div', 'params plug-params');
    const list = params.get(key);
    if (!list) {
      box.append(h('small', null, 'Reading parameters…'));
      engine.params(t.lane, slot).then((l) => { params.set(key, l || []); render(); });
      return box;
    }
    if (!list.length) box.append(h('small', null, 'This plug-in shows no parameters.'));
    for (const q of list.slice(0, 16)) {
      box.append(param(q.name.slice(0, 14), {
        get: () => q.value,
        set: (v) => { engine.param(t.lane, slot, q.id, v); },
        commit: (v) => { q.value = v; song.dirty = true; engine.param(t.lane, slot, q.id, v).then((r) => { q.text = r?.text; }); },
        min: 0, max: 1, step: q.steps > 0 ? 1 / q.steps : 0.005, reset: q.default,
        show: (v) => (Math.abs(v - q.value) < 1e-9 && q.text ? q.text : `${Math.round(v * 100)}%`),
      }));
    }
    return box;
  }

  // ---- The selected audio clip ----

  // Warp: the clip follows the song's tempo, at the same pitch. Its tempo is the one it was
  // recorded at; Detect finds it from the beat, and "Song tempo" makes the song follow the clip.
  function clipDevice(c) {
    const d = device('Clip', 'clip', c.warp.on, () => change(c.warp.on ? 'Warp off' : 'Warp on', (w) => L.setWarp(w, c.id, { on: !c.warp.on })));
    d.title = `${c.name}: warp ${c.warp.on ? 'on' : 'off'} (Ctrl+Alt+W)`;
    d.append(h('div', 'dev-clip-name', c.name));
    const row = h('div', 'params');
    row.append(param('Tempo', {
      get: () => c.warp.bpm, set: () => {}, commit: (v) => change('Clip tempo', (w) => L.setWarp(w, c.id, { bpm: Math.round(v * 100) / 100 })),
      min: 20, max: 999, step: 0.5, reset: song.tempo().bpm, show: (v) => `${v.toFixed(2)} bpm`,
    }));
    const detect = h('button', 'dev-btn', 'Detect');
    detect.title = 'Find the clip’s tempo from its beat and warp it';
    detect.onclick = async (e) => {
      e.stopPropagation();
      detect.disabled = true;
      detect.textContent = '…';
      const bpm = await song.detectTempo(c);
      if (bpm) change('Detect tempo', (w) => L.setWarp(w, c.id, { on: true, bpm }));
      else { detect.textContent = 'No beat'; detect.disabled = false; }
    };
    const follow = h('button', 'dev-btn', 'Song tempo');
    follow.title = 'Set the song’s tempo to this clip’s';
    follow.onclick = (e) => { e.stopPropagation(); change('Tempo from clip', (w, r) => { L.setWarp(w, c.id, { on: true }); L.setTempo(w, r, { bpm: c.warp.bpm }); }); };
    const buttons = h('div', 'dev-buttons');
    buttons.append(detect, follow);
    row.append(buttons);
    d.append(row);
    return d;
  }

  // The one audio clip selected, if exactly one is.
  function selectedClip() {
    if (ui.sel?.size !== 1) return null;
    const [id] = ui.sel;
    return song.audioClips().find((c) => c.id === id) || null;
  }

  // ---- The selected track ----

  function trackFx(t) {
    // Live: what you hear while dragging. Commit: one undo step.
    const live = (part, k, v) => engine.fx(t.lane, { ...t, [part]: part === 'sends' ? v : { ...t[part], [k]: v } });
    const commit = (label, part, k, v) => change(label, (w, r) => L.setTrack(w, r, t.lane, { [part]: part === 'sends' ? v : { [k]: v } }));
    const out = [];

    const name = h('div', 'dev-track');
    const sw = h('span', 'swatch');
    sw.style.background = t.color;
    name.append(sw, h('span', 'name', t.name));
    out.push(name);

    if (t.instrument) out.push(synthDevice(t));
    out.push(pluginsDevice(t));

    out.push(eqDevice(t.eq, t.color, (k, v) => live('eq', k, v), (label, k, v) => commit(label, 'eq', k, v)));
    const comp = compDevice('Compressor', t.comp, (k, v) => live('comp', k, v), (label, k, v) => commit(label, 'comp', k, v));
    grMeter = comp.gr;
    out.push(comp.el);

    const sends = device('Sends', 'sends');
    const srow = h('div', 'params');
    L.RETURNS.forEach((r, i) => {
      const set = (v) => t.sends.map((s, j) => (j === i ? L.fromDb(v) : s));
      srow.append(param(`${r.key} ${r.name}`, {
        get: () => (t.sends[i] > 0 ? L.toDb(t.sends[i]) : -70), set: (v) => live('sends', null, set(v)),
        commit: (v) => commit('Send', 'sends', null, set(v)), min: -70, max: 0, step: 0.25, reset: -70,
        show: (v) => sendText(L.fromDb(v)),
      }));
    });
    sends.append(srow);
    out.push(sends);
    return out;
  }

  // An EQ: its settings, a live preview and an undo step per change, and its curve in `color`.
  function eqDevice(e0, color, live, commit) {
    const eqParam = (label, k, o) => param(label, { get: () => e0[k], set: (v) => { live(k, v); drawEq({ ...e0, [k]: v }); }, commit: (v) => commit('EQ', k, v), ...o });
    const eq = device('EQ', 'eq', e0.on, () => commit('EQ on/off', 'on', !e0.on));
    const canvas = h('canvas', 'eq-curve');
    canvas.width = 240 * devicePixelRatio;
    canvas.height = 72 * devicePixelRatio;
    eq.append(canvas);
    const row = h('div', 'params');
    row.append(
      eqParam('Low cut', 'cut', { min: 0, max: 1000, step: 2, reset: 0, show: (v) => (v <= 0 ? 'Off' : hz(v)) }),
      eqParam('Low', 'low', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
      eqParam('Mid', 'mid', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
      eqParam('Mid freq', 'midFreq', { min: 50, max: 18000, step: 0.02, reset: 1000, show: hz, log: true }),
      eqParam('Width', 'midQ', { min: 0.1, max: 18, step: 0.02, reset: 0.9, show: (v) => `Q ${v.toFixed(2)}`, log: true }),
      eqParam('High', 'high', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
    );
    eq.append(row);
    const drawEq = (e) => {
      const g = canvas.getContext('2d');
      const W = canvas.width, H = canvas.height;
      g.clearRect(0, 0, W, H);
      g.strokeStyle = '#22262f';
      g.lineWidth = 1;
      for (const f of [100, 1000, 10000]) { const x = xOfFreq(f) * W; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, H); g.stroke(); }
      g.beginPath(); g.moveTo(0, H / 2); g.lineTo(W, H / 2); g.stroke();
      g.strokeStyle = e.on ? color : '#5b6070';
      g.lineWidth = 2 * devicePixelRatio;
      g.beginPath();
      for (let x = 0; x <= W; x += 2) {
        const y = H / 2 - (eqDb({ ...e, on: true }, freqAt(x / W)) / 24) * (H / 2);
        if (x === 0) g.moveTo(x, y); else g.lineTo(x, y);
      }
      g.stroke();
    };
    drawEq(e0);
    return eq;
  }

  // A compressor: its settings, a live preview and an undo step per change; .gr is its meter.
  function compDevice(title, c0, live, commit) {
    const compParam = (label, k, o) => param(label, { get: () => c0[k], set: (v) => live(k, v), commit: (v) => commit(title, k, v), ...o });

    const comp = device(title, 'comp', c0.on, () => commit(`${title} on/off`, 'on', !c0.on));
    const crow = h('div', 'params');
    crow.append(
      compParam('Threshold', 'threshold', { min: -60, max: 0, step: 0.2, reset: -18, show: db }),
      compParam('Ratio', 'ratio', { min: 1, max: 100, step: 0.01, reset: 4, show: (v) => (v >= 100 ? 'inf : 1' : `${v.toFixed(1)} : 1`), log: true }),
      compParam('Attack', 'attack', { min: 0.1, max: 300, step: 0.03, reset: 10, show: ms, log: true }),
      compParam('Release', 'release', { min: 5, max: 3000, step: 0.03, reset: 120, show: ms, log: true }),
      compParam('Knee', 'knee', { min: 0, max: 24, step: 0.1, reset: 6, show: db }),
      compParam('Makeup', 'makeup', { min: -12, max: 36, step: 0.1, reset: 0, show: db }),
    );
    comp.append(crow);
    const gr = h('div', 'gr');
    gr.title = 'Gain reduction';
    gr.append(h('i'));
    comp.append(gr);
    return { el: comp, gr: gr.firstChild };
  }

  // ---- The built-in synth (instrument tracks) ----

  function synthDevice(t) {
    const x = t.instrument;
    const at = (path, v) => {
      // A copy of the settings with one value changed; path is 'cutoff' or 'amp.attack'.
      const [a, b] = path.split('.');
      return b ? { ...x, [a]: { ...x[a], [b]: v } } : { ...x, [a]: v };
    };
    const get = (path) => path.split('.').reduce((o, k) => o[k], x);
    const live = (path, v) => engine.instrument(t.lane, L.synthOf(at(path, v)));
    const commit = (path, v) => {
      const [a, b] = path.split('.');
      change('Synth', (w, r) => L.setTrack(w, r, t.lane, { instrument: b ? { [a]: { ...x[a], [b]: v } } : { [a]: v } }));
    };
    const sp = (label, path, o) => param(label, { get: () => get(path), set: (v) => live(path, v), commit: (v) => commit(path, v), ...o });
    const wave = (label, path) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const b = h('button', 'wave', get(path));
      b.title = `${label}: click for the next wave`;
      b.onclick = (e) => {
        e.stopPropagation();
        const next = L.WAVES[(L.WAVES.indexOf(get(path)) + 1) % L.WAVES.length];
        commit(path, next);
      };
      box.append(b);
      return box;
    };
    const d = device('Synth', 'synth');
    const row = h('div', 'params');
    row.append(
      wave('Osc 1', 'osc1'),
      wave('Osc 2', 'osc2'),
      sp('Osc 2 pitch', 'semis', { min: -24, max: 24, step: 0.1, reset: 0, show: (v) => `${Math.round(v) > 0 ? '+' : ''}${Math.round(v)} st` }),
      sp('Detune', 'cents', { min: -100, max: 100, step: 0.5, reset: 7, show: (v) => `${Math.round(v)} ct` }),
      sp('Osc 2', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      sp('Sub', 'sub', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      sp('Cutoff', 'cutoff', { min: 20, max: 20000, step: 0.02, reset: 2400, show: hz, log: true }),
      sp('Resonance', 'resonance', { min: 0, max: 0.98, step: 0.005, reset: 0.2, show: pct }),
      sp('Filter env', 'filterEnv', { min: -8, max: 8, step: 0.02, reset: 2, show: (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} oct` }),
      sp('Attack', 'amp.attack', { min: 0.1, max: 10000, step: 0.03, reset: 3, show: ms, log: true }),
      sp('Decay', 'amp.decay', { min: 1, max: 20000, step: 0.03, reset: 300, show: ms, log: true }),
      sp('Sustain', 'amp.sustain', { min: 0, max: 1, step: 0.005, reset: 0.7, show: pct }),
      sp('Release', 'amp.release', { min: 1, max: 20000, step: 0.03, reset: 250, show: ms, log: true }),
      sp('Volume', 'gain', { min: -48, max: 12, step: 0.2, reset: -12, show: db }),
    );
    d.append(row);
    return d;
  }

  // ---- Returns ----

  function returnDevice(r, i, list) {
    const part = i === 0 ? 'reverb' : 'delay';
    const liveList = (changes) => list.map((x, j) => (j === i ? { ...x, ...changes } : x));
    const live = (k, v) => engine.returns(liveList({ [part]: { ...r[part], [k]: v } }));
    const commit = (label, changes) => change(label, (w, room) => L.setReturn(w, room, i, changes));
    const p = (label, k, o) => param(label, { get: () => r[part][k], set: (v) => live(k, v), commit: (v) => commit(r.name, { [part]: { [k]: v } }), ...o });
    const d = device(`${r.key} ${r.name}`, `ret ${part}`);
    d.querySelector('.dev-head').append(toggle('M', r.mute, `Mute return ${r.key}`, () => commit('Mute return', { mute: !r.mute })));
    d.querySelector('.dev-head .dev-on').classList.add('mute');
    const row = h('div', 'params');
    row.append(param('Volume', {
      get: () => L.toDb(r.gain), set: (v) => engine.returns(liveList({ gain: L.fromDb(v) })),
      commit: (v) => commit('Return volume', { gain: L.fromDb(v) }), min: -70, max: 6, step: 0.25, reset: 0, show: dbText,
    }), param('Pan', {
      get: () => r.pan * 50, set: (v) => engine.returns(liveList({ pan: v / 50 })),
      commit: (v) => commit('Return pan', { pan: Math.round(v) / 50 }), min: -50, max: 50, step: 0.5, reset: 0, show: panText, horizontal: true,
    }));
    if (part === 'reverb') {
      row.append(
        p('Size', 'size', { min: 0, max: 1, step: 0.005, reset: 0.7, show: pct }),
        p('Damping', 'damp', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
        p('Pre-delay', 'predelay', { min: 0, max: 200, step: 0.5, reset: 20, show: ms }),
        p('Width', 'width', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      );
    } else {
      row.append(
        param('Time', {
          get: () => timeIndex(r.delay.beats), set: (v) => live('beats', DELAY_TIMES[Math.round(v)][0]),
          commit: (v) => commit('Delay time', { delay: { beats: DELAY_TIMES[Math.round(v)][0] } }),
          min: 0, max: DELAY_TIMES.length - 1, step: 0.06, reset: 2, show: (v) => DELAY_TIMES[Math.round(v)][1],
        }),
        p('Feedback', 'feedback', { min: 0, max: 0.95, step: 0.005, reset: 0.35, show: pct }),
        p('Tone', 'tone', { min: 200, max: 20000, step: 0.02, reset: 6000, show: (v) => (v >= 20000 ? 'Open' : hz(v)), log: true }),
      );
      const pp = toggle('Ping-pong', r.delay.pingPong, 'Echoes alternate left and right', () => commit('Ping-pong', { delay: { pingPong: !r.delay.pingPong } }));
      pp.classList.add('text');
      row.append(pp);
    }
    d.append(row);
    const m = h('div', 'meter');
    m.append(h('i'));
    d.append(m);
    retMeters[i] = m.firstChild;
    return d;
  }

  // ---- The master: EQ, glue compressor, limiter, and the loudness of what leaves ----

  const loudEls = {};
  let masterGr = null, limiterGr = null;
  let peakHold = 0, wasPlaying = false;
  const lufsText = (v) => (Number.isFinite(v) ? `${v.toFixed(1)} LUFS` : '-inf');

  function masterDevices() {
    const m = L.masterOf(song.room);
    const live = (part, k, v) => engine.masterFx({ ...m, [part]: { ...m[part], [k]: v } });
    const commit = (part) => (label, k, v) => change(label, (w, r) => L.setMaster(w, r, { [part]: { [k]: v } }));
    const out = [];
    const name = h('div', 'dev-track master');
    name.append(h('span', 'name', 'Master'));
    name.title = 'The master chain: EQ, glue compressor, limiter, then the master fader (top right). Ctrl+M, or pick a track to go back.';
    out.push(name);
    out.push(eqDevice(m.eq, '#46d1e0', (k, v) => live('eq', k, v), commit('eq')));
    const glue = compDevice('Glue compressor', m.comp, (k, v) => live('comp', k, v), commit('comp'));
    masterGr = glue.gr;
    out.push(glue.el);

    const lim = device('Limiter', 'limiter', m.limiter.on, () => commit('limiter')('Limiter on/off', 'on', !m.limiter.on));
    const lp = (label, k, o) => param(label, { get: () => m.limiter[k], set: (v) => live('limiter', k, v), commit: (v) => commit('limiter')('Limiter', k, v), ...o });
    const lrow = h('div', 'params');
    lrow.append(
      lp('Gain', 'gain', { min: 0, max: 24, step: 0.05, reset: 0, show: db }),
      lp('Ceiling', 'ceiling', { min: -12, max: 0, step: 0.02, reset: -1, show: db }),
      lp('Release', 'release', { min: 1, max: 1000, step: 0.03, reset: 100, show: ms, log: true }),
    );
    lim.append(lrow);
    const lgr = h('div', 'gr');
    lgr.title = 'Gain reduction';
    lgr.append(h('i'));
    lim.append(lgr);
    limiterGr = lgr.firstChild;
    out.push(lim);

    const loud = device('Loudness', 'loudness');
    const reset = h('button', 'dev-btn', 'Reset');
    reset.title = 'Start the integrated loudness again (playing from the start does too)';
    reset.onclick = (e) => { e.stopPropagation(); engine.resetLoudness(); peakHold = 0; };
    loud.querySelector('.dev-head').append(reset);
    const grid = h('div', 'loud-grid');
    for (const [k, label, title] of [
      ['m', 'Momentary', 'The last 0.4 s'], ['s', 'Short-term', 'The last 3 s'],
      ['i', 'Integrated', 'Since play started: what streaming services measure (most aim for -14 LUFS)'], ['p', 'Peak', 'The loudest sample since play started'],
    ]) {
      const cell = h('div', 'loud');
      cell.title = title;
      cell.append(h('small', null, label));
      loudEls[k] = h('b', null, '-inf');
      cell.append(loudEls[k]);
      grid.append(cell);
    }
    loud.append(grid);
    out.push(loud);
    return out;
  }

  let shown = '';
  const shownKey = () => (ui.master ? 'master' : `${ui.lane}|${ui.sel?.size === 1 ? [...ui.sel][0] : ''}`);
  function render() {
    root.replaceChildren();
    shown = shownKey();
    masterGr = limiterGr = null;
    if (!song.room) return;
    if (ui.master) {
      root.append(...masterDevices(), h('div', 'spacer'));
      const list = L.returnsOf(song.room);
      list.forEach((r, i) => root.append(returnDevice(r, i, list)));
      return;
    }
    const t = ui.tracks[ui.lane];
    if (!t) return;
    const c = selectedClip();
    if (c) root.append(clipDevice(c));
    root.append(...trackFx(t), h('div', 'spacer'));
    const list = L.returnsOf(song.room);
    list.forEach((r, i) => root.append(returnDevice(r, i, list)));
  }

  // Called every frame: follows the selected track however it was selected, and moves the meters.
  function meter(status) {
    if (shown !== shownKey()) render();
    if (grMeter) grMeter.style.transform = `scaleX(${Math.min(1, (status.reductions?.[ui.lane] || 0) / 24)})`;
    retMeters.forEach((m, i) => { if (m) m.style.transform = `scaleX(${Math.min(1, (status.returns?.[i] || 0) * 1.4)})`; });
    if (ui.master) {
      const r = status.masterReductions || [0, 0];
      if (masterGr) masterGr.style.transform = `scaleX(${Math.min(1, r[0] / 24)})`;
      if (limiterGr) limiterGr.style.transform = `scaleX(${Math.min(1, r[1] / 24)})`;
      const [mo, st, it] = status.loudness || [];
      if (status.playing && !wasPlaying) peakHold = 0; // as the engine resets loudness on play
      wasPlaying = status.playing;
      peakHold = Math.max(peakHold, ...(status.master || [0, 0]));
      if (loudEls.m) {
        loudEls.m.textContent = lufsText(mo);
        loudEls.s.textContent = lufsText(st);
        loudEls.i.textContent = lufsText(it);
        loudEls.p.textContent = peakHold > 0 ? dbText(Math.max(-70, L.toDb(peakHold))) : '-inf';
        loudEls.p.classList.toggle('over', peakHold > 0.999);
      }
    }
  }

  return { render, meter };
}
