// The device panel along the bottom, like Ableton's detail view: the selected track's EQ,
// compressor and sends (with the selected audio clip's warp settings first), or a return track's
// chain (its reverb or delay, and any other device or plug-in) when a return is selected.
// Every value is a number box you drag (knob.js): it sounds while you drag, and letting go makes
// one undo step. Shift+Tab shows or hides the panel.

import { knob, dbText, panText } from './knob.js';
import { eqDb, freqAt, xOfFreq, filterDb, lfoAt, bandsAt } from './eqcurve.js';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';
import { midiFxCards } from './midifx-ui.js';

const hz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(f >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const pct = (v) => `${Math.round(v * 100)}%`;
const sendText = (g) => (g <= 0 ? '-inf' : dbText(L.toDb(g)));

const WARP_NAMES = { beats: 'Beats', tones: 'Tones', complex: 'Complex', repitch: 'Re-Pitch' };

// Delay times, in beats of the song's tempo, as note lengths.
export const DELAY_TIMES = [
  [0.25, '1/16'], [0.5, '1/8'], [0.75, '1/8 dotted'], [1, '1/4'], [1.5, '1/4 dotted'],
  [2, '1/2'], [3, '1/2 dotted'], [4, '1 bar'],
];
// Synced LFO lengths, in beats, as note values (T triplet, . dotted).
export const LFO_TIMES = [
  [0.125, '1/32'], [0.25, '1/16'], [1 / 3, '1/8T'], [0.5, '1/8'], [2 / 3, '1/4T'], [0.75, '1/8.'],
  [1, '1/4'], [1.5, '1/4.'], [2, '1/2'], [4, '1 bar'], [8, '2 bars'], [16, '4 bars'],
];
const nearest = (list, beats) => list.reduce((best, [b], i) => (Math.abs(b - beats) < Math.abs(list[best][0] - beats) ? i : best), 0);
const SHAPE_NAMES = { sine: 'Sine', triangle: 'Triangle', sawUp: 'Saw up', sawDown: 'Saw down', square: 'Square', random: 'Random' };
const TYPE_NAMES = { lowpass: 'Low pass', highpass: 'High pass', bandpass: 'Band pass', notch: 'Notch' };
const timeIndex = (beats) => DELAY_TIMES.reduce((best, [b], i) => (Math.abs(b - beats) < Math.abs(DELAY_TIMES[best][0] - beats) ? i : best), 0);

function h(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

export function createDevices({ root, song, engine, change, ui }) {
  let grMeter = null;

  // While a track's device is being built: the track and the device, so its knobs know what
  // automation can move them.
  let autoCtx = null;

  // A labelled number box. opts as knob.js takes them; opts.field names the device setting it
  // shows, for automation (right-click: show its automation; automated: shows it's locked).
  function param(label, opts) {
    const box = h('label', 'param');
    box.append(h('small', null, label));
    const k = h('span', 'knob');
    k.title = `${label}: drag up or down (Shift: finer), double-click to reset`;
    knob(k, opts);
    box.append(k);
    const a = autoCtx && opts.field && L.AUTOMATABLE.find((x) => x.device === autoCtx.device && x.field === opts.field);
    if (a) {
      const t = autoCtx.track;
      k.dataset.map = `track:${t.lane}:${a.key}`; // MIDI mapping (midimap.js)
      const show = () => window.dispatchEvent(new CustomEvent('ripple:show-automation', { detail: { lane: t.lane, key: a.key } }));
      k.oncontextmenu = (e) => { e.preventDefault(); e.stopPropagation(); show(); };
      if (t.automation[a.key]) {
        k.classList.add('auto');
        k.title = `${label} is automated: moving it overrides the automation (right-click shows its lane)`;
      } else {
        k.title += '; right-click to automate it';
      }
    }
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
      const label = h('span', 'plug-name', p ? p.name : slot === -1 ? `Instrument: ${{ sampler: 'Sampler', drums: 'Drum Rack' }[t.instrumentKind] || 'built-in synth'}` : 'Empty');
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
      const el = param(q.name.slice(0, 14), {
        get: () => q.value,
        set: (v) => { engine.param(t.lane, slot, q.id, v); },
        commit: (v) => { q.value = v; song.dirty = true; engine.param(t.lane, slot, q.id, v).then((r) => { q.text = r?.text; }); },
        min: 0, max: 1, step: q.steps > 0 ? 1 / q.steps : 0.005, reset: q.default,
        show: (v) => (Math.abs(v - q.value) < 1e-9 && q.text ? q.text : `${Math.round(v * 100)}%`),
      });
      plugAuto(el.querySelector('.knob'), t, slot, q);
      box.append(el);
    }
    return box;
  }

  // A plug-in knob's automation: right-click shows its lane (remembering the parameter's name
  // and value for it); an automated knob says so and is moved in the lane.
  function plugAuto(k, t, slot, q) {
    const key = L.plugKey(slot, q.id);
    k.dataset.map = `track:${t.lane}:${key}`; // MIDI mapping (midimap.js)
    const show = () => {
      const p = t.plugins.find((x) => x.slot === slot);
      if (p?.names?.[q.id] !== q.name) change('Automate plug-in parameter', (w, r) => L.nameParam(w, r, t.lane, slot, q.id, q.name, q.value));
      window.dispatchEvent(new CustomEvent('ripple:show-automation', { detail: { lane: t.lane, key } }));
    };
    k.oncontextmenu = (e) => { e.preventDefault(); e.stopPropagation(); show(); };
    if (t.automation[key]) {
      k.classList.add('auto');
      k.title = `${q.name} is automated: moving it overrides the automation (right-click shows its lane)`;
    } else {
      k.title += '; right-click to automate it';
    }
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
    // Warp mode (Ableton's): Beats slices at the hits, Tones and Complex keep the pitch,
    // Re-Pitch is varispeed. Beats' envelope fades each slice.
    const mode = L.warpMode(c.warp);
    const modeBox = h('label', 'param');
    modeBox.append(h('small', null, 'Mode'));
    const mb = h('button', 'wave', WARP_NAMES[mode]);
    mb.dataset.warpMode = mode;
    mb.title = 'Warp mode: Beats (drums, loops), Tones (one voice), Complex (whole mixes), Re-Pitch (like a tape). Click for the next';
    mb.onclick = (e) => {
      e.stopPropagation();
      const next = L.WARP_MODES[(L.WARP_MODES.indexOf(mode) + 1) % L.WARP_MODES.length];
      change('Warp mode', (w) => L.setWarp(w, c.id, { mode: next }));
    };
    modeBox.append(mb);
    row.append(modeBox);
    if (mode === 'beats') {
      row.append(param('Envelope', {
        get: () => c.warp.envelope ?? 100, set: () => {}, commit: (v) => change('Transient envelope', (w) => L.setWarp(w, c.id, { envelope: Math.round(v) })),
        min: 0, max: 100, step: 1, reset: 100, show: (v) => `${Math.round(v)}`,
      }));
    }
    const n = c.warp.markers?.length || 0;
    const clear = h('button', 'dev-btn', n ? `Clear ${n} marker${n > 1 ? 's' : ''}` : 'No markers');
    clear.title = 'Warp markers: double-click the waveform (or a transient) to add one, drag its handle to stretch, Delete to remove; Alt+I adds one at the playhead';
    clear.disabled = !n;
    clear.onclick = (e) => { e.stopPropagation(); change('Clear warp markers', (w) => L.setWarp(w, c.id, { markers: [] })); };
    const more = h('div', 'dev-buttons');
    more.append(clear);
    row.append(more);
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
    const whole = (part) => part === 'sends' || part === 'sendsPre';
    const live = (part, k, v) => engine.fx(t.lane, { ...t, [part]: whole(part) ? v : { ...t[part], [k]: v } });
    const commit = (label, part, k, v) => change(label, (w, r) => L.setTrack(w, r, t.lane, { [part]: whole(part) ? v : { [k]: v } }));
    const out = [];
    const returns = L.returnsOf(song.room);

    const name = h('div', 'dev-track');
    const sw = h('span', 'swatch');
    sw.style.background = t.color;
    name.append(sw, h('span', 'name', t.ret ? `${t.key} ${t.name}` : t.name));
    if (t.ret) {
      name.classList.add('ret');
      name.append(h('small', 'dev-note', `Return ${t.key}: what the tracks send it, then to the master`));
      const x = h('button', 'dev-btn remove-return', 'Remove');
      x.title = `Take return ${t.key} away (the sends to it go too; Ctrl+Z brings it back)`;
      x.onclick = (e) => { e.stopPropagation(); ui.ret = null; change('Remove return', (w, r) => L.removeReturn(w, r, t.index)); };
      name.append(x);
      out.push(name);
    }
    // Where its sound goes: the master, or a group (one that wouldn't make a loop).
    const groups = ui.tracks.filter((g) => g.group && g.lane !== t.lane && L.canRoute(ui.tracks, t.lane, { output: g.lane }));
    if (t.ret) { /* a return goes to the master */ } else if (groups.length || t.output != null) {
      const to = routeSelect('Audio to', [[null, 'Master'], ...groups.map((g) => [g.lane, g.name])], t.output,
        (v) => change('Audio to', (w, r) => L.setTrack(w, r, t.lane, { output: v })));
      to.classList.add('audio-to');
      name.append(to);
    }
    if (t.ret) { /* pushed above */ } else if (t.group) name.append(h('small', 'dev-note', `Group of ${ui.tracks.filter((x) => x.output === t.lane).length}`));
    else name.append(instrumentPicker(t));
    if (!t.ret) out.push(name);

    padEls = null;
    // The MIDI effects, before the instrument.
    if (t.instrument && !t.ret && !t.group) {
      const liveMidi = (key, k, v) => {
        const next = { ...t, [key]: { ...t[key], [k]: v } };
        engine.fx(t.lane, { ...next, midifx: L.midiFxFloats(next, L.clipScaleOf(song.world, song.roomId, t.lane)) });
      };
      const withAuto = (key, fn) => { autoCtx = { track: t, device: key }; try { return fn(); } finally { autoCtx = null; } };
      out.push(...midiFxCards(t, { h, param, device, toggle, withAuto }, liveMidi, commit, change));
    }
    if (t.instrument && !t.plugins.some((p) => p.slot === -1)) {
      if (t.instrumentKind === 'sampler') out.push(samplerDevice(t));
      else if (t.instrumentKind === 'drums') out.push(drumDevice(t));
      else out.push(synthDevice(t));
    }

    // The chain, in the order it runs: drag a device's title to move it, × takes it out.
    grMeter = null;
    const make = {
      plugins: () => pluginsDevice(t),
      eq: () => eqDevice(t.eq, t.color, (k, v) => live('eq', k, v), (label, k, v) => commit(label, 'eq', k, v)),
      comp: () => {
        const comp = compDevice('Compressor', t.comp, (k, v) => live('comp', k, v), (label, k, v) => commit(label, 'comp', k, v));
        grMeter = comp.gr;
        comp.el.querySelector('.params').append(sidechainSelect(t, 'comp'));
        return comp.el;
      },
      saturator: () => saturatorDevice(t.saturator, (k, v) => live('saturator', k, v), (label, k, v) => commit(label, 'saturator', k, v)),
      gate: () => {
        const el = gateDevice(t.gate, (k, v) => live('gate', k, v), (label, k, v) => commit(label, 'gate', k, v));
        el.querySelector('.params').append(sidechainSelect(t, 'gate'));
        return el;
      },
      utility: () => utilityDevice(t.utility, (k, v) => live('utility', k, v), (label, k, v) => commit(label, 'utility', k, v)),
      ...Object.fromEntries(Object.entries(EFFECT_CARDS).map(([key, card]) => [key, () => card(t[key], (k, v) => live(key, k, v), (label, k, v) => commit(label, key, k, v), t)])),
    };
    const chain = t.chain.map((key) => {
      // A return's settings aren't automated (yet): its knobs are plain.
      autoCtx = t.ret ? null : { track: t, device: key };
      const el = make[key]();
      autoCtx = null;
      el.dataset.device = key;
      chainControls(t, el, key);
      return el;
    });
    out.push(...chain, addDeviceButton(t));

    // One knob per return it can feed (a return feeds only those after it), each after the
    // fader or, with Pre, before it.
    const targets = returns.filter((r) => !t.ret || r.index > t.index);
    if (targets.length) {
      const sends = device('Sends', 'sends');
      const srow = h('div', 'params');
      for (const r of targets) {
        const i = r.index;
        const set = (v) => t.sends.map((s, j) => (j === i ? L.fromDb(v) : s));
        const cell = h('div', 'send');
        const box = param(`${r.key} ${r.name}`, {
          get: () => (t.sends[i] > 0 ? L.toDb(t.sends[i]) : -70), set: (v) => live('sends', null, set(v)),
          commit: (v) => commit('Send', 'sends', null, set(v)), min: -70, max: 0, step: 0.25, reset: -70, toParam: L.fromDb,
          show: (v) => sendText(L.fromDb(v)),
        });
        const sendKey = L.AUTOMATABLE.find((x) => x.send === i)?.key;
        if (sendKey) box.querySelector('.knob').dataset.map = `track:${t.lane}:${sendKey}`;
        // A track's send is automatable: right-click shows its lane; automated, the lane moves it.
        const a = !t.ret && L.AUTOMATABLE.find((x) => x.send === i);
        if (a) {
          const k = box.querySelector('.knob');
          const show = () => window.dispatchEvent(new CustomEvent('ripple:show-automation', { detail: { lane: t.lane, key: a.key } }));
          k.oncontextmenu = (e) => { e.preventDefault(); e.stopPropagation(); show(); };
          if (t.automation[a.key]) {
            k.classList.add('auto');
            k.title = `Send ${r.key} is automated: moving it overrides the automation (right-click shows its lane)`;
          }
        }
        cell.append(box);
        const pre = h('button', `toggle send-pre${t.sendsPre[i] ? ' on' : ''}`, 'Pre');
        pre.title = t.sendsPre[i] ? `Send ${r.key} is taken before the fader: click to take it after` : `Send ${r.key} is taken after the fader: click to take it before (the fader and mute don't change it)`;
        pre.onpointerdown = (e) => e.stopPropagation();
        pre.onclick = () => commit('Send pre/post', 'sendsPre', null, t.sendsPre.map((p, j) => (j === i ? !p : p)));
        cell.append(pre);
        srow.append(cell);
      }
      sends.append(srow);
      out.push(sends);
    }
    return out;
  }

  // A labelled select of [value, text] choices (value null for "none").
  function routeSelect(label, choices, value, onChange) {
    const box = h('label', 'param route');
    box.append(h('small', null, label));
    const sel = h('select');
    choices.forEach(([v, text], i) => { const o = new Option(text, String(i)); o.selected = v === value; sel.append(o); });
    sel.onpointerdown = (e) => e.stopPropagation();
    sel.onkeydown = (e) => e.stopPropagation();
    sel.onchange = () => { onChange(choices[Number(sel.value)][0]); sel.blur(); };
    box.append(sel);
    return box;
  }

  // A compressor's or gate's sidechain: which track it listens to.
  function sidechainSelect(t, k) {
    const choices = [[null, 'Itself'], ...ui.tracks.filter((x) => x.lane !== t.lane && L.canRoute(ui.tracks, t.lane, { sidechain: { [k]: x.lane } })).map((x) => [x.lane, `${x.lane + 1} ${x.name}`])];
    const box = routeSelect('Sidechain', choices, t.sidechain[k], (v) => change('Sidechain', (w, r) => L.setTrack(w, r, t.lane, { sidechain: { [k]: v } })));
    box.title = 'What it listens to: its own sound, or another track’s (ducking under a kick, say)';
    if (t.sidechain[k] != null) {
      // Where it listens on that track: after its fader (the default), or before the fader and
      // mute, so a muted "ghost" track can still key it.
      const pk = `${k}Pre`;
      const pre = h('button', 'toggle sc-pre' + (t.sidechain[pk] ? ' on' : ''), 'Pre');
      pre.title = 'Listen before that track’s fader and mute (a muted ghost kick still ducks)';
      pre.onpointerdown = (e) => e.stopPropagation();
      pre.onclick = () => change('Sidechain', (w, r) => L.setTrack(w, r, t.lane, { sidechain: { [pk]: !t.sidechain[pk] } }));
      box.append(pre);
    }
    return box;
  }

  // Saves the device's (or instrument's) settings as a preset in the browser (browser.js).
  function saveButton(kind, lane) {
    const b = h('button', 'dev-btn dev-save', 'Save');
    b.title = 'Save these settings as a preset (in the browser, Ctrl+Alt+B)';
    b.onpointerdown = (e) => e.stopPropagation();
    b.onclick = (e) => { e.stopPropagation(); window.dispatchEvent(new CustomEvent('ripple:save-preset', { detail: { kind, lane } })); };
    return b;
  }

  // A device's place in its track's chain: its title drags it along the chain, × removes it.
  function chainControls(t, el, key) {
    const head = el.querySelector('.dev-head');
    if (key !== 'plugins' && L.DEVICE_SETTINGS[key]) head.append(saveButton(key, t.lane));
    const title = head.querySelector('.dev-title');
    title.classList.add('grab');
    title.title = 'Drag to move this device along the chain';
    title.onpointerdown = (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      const devs = [...root.querySelectorAll('.device[data-device]')];
      const from = devs.indexOf(el);
      let to = from;
      const mark = h('div', 'chain-mark');
      el.classList.add('moving');
      const place = (x) => {
        // The gap nearest the pointer, between devices of this chain.
        let best = 0, bestD = Infinity;
        devs.forEach((d, i) => {
          const r = d.getBoundingClientRect();
          for (const [gap, gx] of [[i, r.left], [i + 1, r.right]]) {
            const dist = Math.abs(x - gx);
            if (dist < bestD) { bestD = dist; best = gap; }
          }
        });
        to = best > from ? best - 1 : best;
        const ref = devs[best] || devs[devs.length - 1];
        const r = ref.getBoundingClientRect(), pr = root.getBoundingClientRect();
        mark.style.left = `${(best < devs.length ? r.left - 4 : r.right + 2) - pr.left + root.scrollLeft}px`;
        if (!mark.isConnected) root.append(mark);
      };
      const move = (ev) => place(ev.clientX);
      const up = () => {
        window.removeEventListener('pointermove', move);
        window.removeEventListener('pointerup', up);
        mark.remove();
        el.classList.remove('moving');
        if (to !== from) change('Move device', (w, r) => L.moveDevice(w, r, t.lane, key, to));
      };
      window.addEventListener('pointermove', move);
      window.addEventListener('pointerup', up);
    };
    if (key !== 'plugins') {
      const x = h('button', 'dev-btn dev-remove', '×');
      x.title = `Remove the ${L.DEVICES.find((d) => d.key === key).name.toLowerCase()} from this ${t.ret ? 'return' : 'track'}`;
      x.onclick = (e) => { e.stopPropagation(); change('Remove device', (w, r) => L.removeDevice(w, r, t.lane, key)); };
      head.append(x);
    }
  }

  // "+": the devices this track doesn't have yet.
  let adding = false;
  function addDeviceButton(t) {
    const box = h('div', 'add-device');
    const missing = L.DEVICES.filter((d) => !t.chain.includes(d.key));
    // An instrument track takes MIDI effects too (they go before its instrument).
    const midiMissing = t.instrument && !t.ret && !t.group ? L.MIDI_FX.filter((d) => !t.midiChain.includes(d.key)) : [];
    if (!missing.length && !midiMissing.length) return box;
    const b = h('button', 'dev-btn add-device-btn', '+');
    b.title = 'Add a device to this track';
    b.onclick = (e) => { e.stopPropagation(); adding = !adding; render(); };
    box.append(b);
    if (adding) {
      const menu = h('div', 'add-device-menu');
      for (const d of missing) {
        const c = h('button', 'plug-choice', d.name);
        c.dataset.add = d.key;
        c.onclick = (e) => { e.stopPropagation(); adding = false; change(`Add ${d.name}`, (w, r) => L.addDevice(w, r, t.lane, d.key)); };
        menu.append(c);
      }
      if (midiMissing.length) menu.append(h('small', 'dev-note', 'MIDI effects'));
      for (const d of midiMissing) {
        const c = h('button', 'plug-choice', d.name);
        c.dataset.addMidi = d.key;
        c.onclick = (e) => { e.stopPropagation(); adding = false; change(`Add ${d.name}`, (w, r) => L.addMidiFx(w, r, t.lane, d.key)); };
        menu.append(c);
      }
      box.append(menu);
    }
    return box;
  }

  // ---- Saturator, gate, utility ----

  function saturatorDevice(x, live, commit) {
    const sp = (label, k, o) => param(label, { get: () => x[k], set: (v) => { live(k, v); draw({ ...x, [k]: v }); }, commit: (v) => commit('Saturator', k, v), field: k, ...o });
    const d = device('Saturator', 'saturator', x.on, () => commit('Saturator on/off', 'on', !x.on));
    const canvas = h('canvas', 'sat-curve');
    canvas.width = 72 * devicePixelRatio;
    canvas.height = 72 * devicePixelRatio;
    const row = h('div', 'params');
    const curve = h('label', 'param');
    curve.append(h('small', null, 'Curve'));
    const cb = h('button', 'wave', x.curve);
    cb.title = 'Curve: warm (smooth, analogue), soft (gentle, then flat), hard (clipping). Click for the next';
    cb.onclick = (e) => { e.stopPropagation(); commit('Saturator curve', 'curve', L.CURVES[(L.CURVES.indexOf(x.curve) + 1) % L.CURVES.length]); };
    curve.append(cb);
    row.append(
      curve,
      sp('Drive', 'drive', { min: 0, max: 36, step: 0.1, reset: 6, show: db }),
      sp('Tone', 'tone', { min: -12, max: 12, step: 0.1, reset: 0, show: db }),
      sp('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      sp('Output', 'output', { min: -24, max: 12, step: 0.1, reset: 0, show: db }),
    );
    const body = h('div', 'plug-body');
    body.append(canvas, row);
    d.append(body);
    // The curve at this drive, levelled as the engine levels it (a -12 dB peak stays put).
    const shape = { warm: Math.tanh, soft: (v) => (Math.abs(v) >= 1 ? Math.sign(v) : 1.5 * (v - v ** 3 / 3)), hard: (v) => Math.max(-1, Math.min(1, v)) };
    const draw = (s) => {
      const g = canvas.getContext('2d');
      const W = canvas.width, H = canvas.height;
      const f = shape[s.curve] || Math.tanh, drive = 10 ** (s.drive / 20);
      const makeup = 0.25 / Math.max(1e-6, Math.abs(f(0.25 * drive)));
      g.clearRect(0, 0, W, H);
      g.strokeStyle = '#22262f';
      g.lineWidth = 1;
      g.beginPath(); g.moveTo(0, H / 2); g.lineTo(W, H / 2); g.moveTo(W / 2, 0); g.lineTo(W / 2, H); g.stroke();
      g.strokeStyle = s.on ? '#ffb547' : '#5b6070';
      g.lineWidth = 2 * devicePixelRatio;
      g.beginPath();
      for (let px = 0; px <= W; px += 2) {
        const v = (px / W) * 2 - 1;
        const y = Math.max(-1, Math.min(1, s.mix * makeup * f(v * drive) + (1 - s.mix) * v));
        const py = H / 2 - y * (H / 2 - 2);
        if (px === 0) g.moveTo(px, py); else g.lineTo(px, py);
      }
      g.stroke();
    };
    draw(x);
    return d;
  }

  function gateDevice(x, live, commit) {
    const gp = (label, k, o) => param(label, { get: () => x[k], set: (v) => live(k, v), commit: (v) => commit('Gate', k, v), field: k, ...o });
    const d = device('Gate', 'gate', x.on, () => commit('Gate on/off', 'on', !x.on));
    const row = h('div', 'params');
    row.append(
      gp('Threshold', 'threshold', { min: -80, max: 0, step: 0.2, reset: -40, show: db }),
      gp('Return', 'return', { min: 0, max: 24, step: 0.1, reset: 3, show: db }),
      gp('Floor', 'range', { min: -80, max: 0, step: 0.2, reset: -80, show: (v) => (v <= -80 ? '-inf' : db(v)) }),
      gp('Attack', 'attack', { min: 0.02, max: 100, step: 0.03, reset: 0.5, show: ms, log: true }),
      gp('Hold', 'hold', { min: 0, max: 1000, step: 0.5, reset: 20, show: ms }),
      gp('Release', 'release', { min: 1, max: 3000, step: 0.03, reset: 100, show: ms, log: true }),
    );
    d.append(row);
    return d;
  }

  function utilityDevice(x, live, commit) {
    const up = (label, k, o) => param(label, { get: () => x[k], set: (v) => live(k, v), commit: (v) => commit('Utility', k, v), field: k, ...o });
    const d = device('Utility', 'utility', x.on, () => commit('Utility on/off', 'on', !x.on));
    const row = h('div', 'params');
    const flag = (text, k, title) => {
      const b = toggle(text, x[k], title, () => commit('Utility', k, !x[k]));
      b.classList.add('text');
      return b;
    };
    const flags = h('div', 'dev-buttons');
    flags.append(
      flag('Mono', 'mono', 'Sum to mono'),
      flag('Ø L', 'invertLeft', 'Flip the left channel’s phase'),
      flag('Ø R', 'invertRight', 'Flip the right channel’s phase'),
    );
    row.append(
      up('Gain', 'gain', { min: -36, max: 36, step: 0.1, reset: 0, show: db }),
      up('Width', 'width', { min: 0, max: 4, step: 0.005, reset: 1, show: pct }),
      up('Bass mono', 'bassMono', { min: 0, max: 500, step: 1, reset: 0, show: (v) => (v <= 0 ? 'Off' : hz(v)) }),
      flags,
    );
    d.append(row);
    return d;
  }

  // ---- Auto Filter, Chorus, Phaser, Reverb, Delay, Multiband ----

  // A card's controls: `fx(x, live, commit, title)` gives a number box for setting k (redrawing
  // the card's pictures as it moves), a button that steps through choices, and a switch.
  function fxKit(x, live, commit, title, redraw = () => {}) {
    const num = (label, k, o) => param(label, {
      get: () => x[k], set: (v) => { live(k, v); redraw({ ...x, [k]: v }); }, commit: (v) => commit(title, k, v), field: k, ...o,
    });
    const choice = (label, k, list, names, hint) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const b = h('button', 'wave', names[x[k]] ?? String(x[k]));
      b.dataset.choice = k;
      b.title = `${hint}. Click for the next`;
      b.onclick = (e) => { e.stopPropagation(); commit(`${title} ${label.toLowerCase()}`, k, list[(list.indexOf(x[k]) + 1) % list.length]); };
      box.append(b);
      return box;
    };
    const flag = (text, k, hint) => {
      const b = toggle(text, x[k], hint, () => commit(title, k, !x[k]));
      b.classList.add('text');
      b.dataset.flag = k;
      return b;
    };
    // A rate: Hz, or a note value of the tempo when synced (no automation then).
    const rate = (label, hzKey, beatsKey, synced, o) => (synced
      ? param(label, {
        get: () => nearest(LFO_TIMES, x[beatsKey]), set: (v) => live(beatsKey, LFO_TIMES[Math.round(v)][0]),
        commit: (v) => commit(title, beatsKey, LFO_TIMES[Math.round(v)][0]), min: 0, max: LFO_TIMES.length - 1, step: 0.05,
        reset: nearest(LFO_TIMES, 1), show: (v) => LFO_TIMES[Math.round(v)][1],
      })
      : num(label, hzKey, { min: 0.01, max: 40, step: 0.02, reset: 1, show: (v) => `${v < 10 ? v.toFixed(2) : v.toFixed(1)} Hz`, log: true, ...o }));
    return { num, choice, flag, rate };
  }

  // A small dark canvas, sized for the screen.
  function scope(cls, w, hgt) {
    const c = h('canvas', `fx-scope ${cls}`);
    c.width = w * devicePixelRatio;
    c.height = hgt * devicePixelRatio;
    c.style.width = `${w}px`;
    c.style.height = `${hgt}px`;
    return c;
  }
  const grid = (g, W, H, freqs = true) => {
    g.clearRect(0, 0, W, H);
    g.strokeStyle = '#22262f';
    g.lineWidth = 1;
    if (freqs) for (const f of [100, 1000, 10000]) { const px = xOfFreq(f) * W; g.beginPath(); g.moveTo(px, 0); g.lineTo(px, H); g.stroke(); }
    g.beginPath(); g.moveTo(0, H / 2); g.lineTo(W, H / 2); g.stroke();
  };
  const line = (g, W, f, y, color, width = 2) => {
    g.strokeStyle = color;
    g.lineWidth = width * devicePixelRatio;
    g.beginPath();
    for (let px = 0; px <= W; px += 2) { const py = y(f(px / W)); if (px === 0) g.moveTo(px, py); else g.lineTo(px, py); }
    g.stroke();
  };

  // The LFO's wave over two cycles: the left channel solid, the right (its stereo offset) faint.
  function drawLfo(canvas, shape, stereo, amount, on) {
    const g = canvas.getContext('2d');
    const W = canvas.width, H = canvas.height;
    grid(g, W, H, false);
    // Its shape at full height; dim while it moves nothing.
    const y = (v) => H / 2 - v * (H / 2 - 3);
    if (stereo > 0) line(g, W, (x) => lfoAt(shape, 2 * x + stereo / 360), y, '#3b4a5c', 1.5);
    line(g, W, (x) => lfoAt(shape, 2 * x), y, on && amount > 0 ? '#c58cff' : '#5b6070');
  }

  const EFFECT_CARDS = {
    autoFilter(x, live, commit) {
      const d = device('Auto Filter', 'autofilter', x.on, () => commit('Auto Filter on/off', 'on', !x.on));
      const curve = scope('filter-curve', 200, 72);
      const wave = scope('lfo-wave', 200, 40);
      curve.title = 'The filter’s response; the shaded band is where the LFO and envelope sweep it';
      wave.title = 'The LFO’s wave (the right channel faint, when it runs ahead)';
      const draw = (s) => {
        const g = curve.getContext('2d');
        const W = curve.width, H = curve.height;
        grid(g, W, H);
        const y = (db) => H * 0.42 - (db / 24) * (H * 0.42);
        // The sweep: as far as the LFO and envelope reach, in octaves.
        const reach = s.lfoAmount * 4 + Math.abs(s.envAmount) * 4;
        if (reach > 0) {
          const lo = xOfFreq(Math.max(20, s.cutoff / 2 ** (s.lfoAmount * 4 + Math.max(0, -s.envAmount) * 4))) * W;
          const hi = xOfFreq(Math.min(20000, s.cutoff * 2 ** (s.lfoAmount * 4 + Math.max(0, s.envAmount) * 4))) * W;
          g.fillStyle = 'rgba(197, 140, 255, 0.10)';
          g.fillRect(lo, 0, hi - lo, H);
        }
        line(g, W, (fx) => Math.max(-30, filterDb(s.type, s.cutoff, s.resonance, freqAt(fx))), y, s.on ? '#c58cff' : '#5b6070');
        drawLfo(wave, s.lfoShape, s.lfoStereo, s.lfoAmount, s.on);
      };
      const { num, choice, flag, rate } = fxKit(x, live, commit, 'Auto Filter', draw);
      const row = h('div', 'params');
      const sync = h('div', 'dev-buttons');
      sync.append(flag('Sync', 'lfoSync', 'Follow the song’s tempo: the rate is a note value'));
      row.append(
        choice('Type', 'type', L.FILTER_TYPES, TYPE_NAMES, 'Low pass, high pass, band pass or notch'),
        num('Freq', 'cutoff', { min: 20, max: 20000, step: 0.02, reset: 2000, show: hz, log: true }),
        num('Res', 'resonance', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
        num('Drive', 'drive', { min: 0, max: 24, step: 0.1, reset: 0, show: db }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('LFO', 'lfoAmount', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        rate('Rate', 'lfoRate', 'lfoBeats', x.lfoSync),
        choice('Shape', 'lfoShape', L.LFO_SHAPES, SHAPE_NAMES, 'The LFO’s wave'),
        num('Stereo', 'lfoStereo', { min: 0, max: 360, step: 1, reset: 0, show: (v) => `${Math.round(v)}°` }),
        sync,
        num('Envelope', 'envAmount', { min: -1, max: 1, step: 0.005, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%` }),
        num('Attack', 'envAttack', { min: 0.1, max: 1000, step: 0.03, reset: 5, show: ms, log: true }),
        num('Release', 'envRelease', { min: 1, max: 3000, step: 0.03, reset: 200, show: ms, log: true }),
      );
      const pics = h('div', 'fx-pics');
      pics.append(curve, wave);
      const body = h('div', 'plug-body');
      body.append(pics, row);
      d.append(body);
      draw(x);
      return d;
    },

    chorus(x, live, commit) {
      const d = device('Chorus', 'chorus', x.on, () => commit('Chorus on/off', 'on', !x.on));
      const { num, flag } = fxKit(x, live, commit, 'Chorus');
      const row = h('div', 'params');
      const mode = h('div', 'dev-buttons');
      mode.append(flag('Ensemble', 'ensemble', 'Three voices a side, 120° apart: thicker, like a string ensemble'));
      row.append(
        num('Rate', 'rate', { min: 0.01, max: 20, step: 0.02, reset: 0.8, show: (v) => `${v.toFixed(2)} Hz`, log: true }),
        num('Depth', 'depth', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Feedback', 'feedback', { min: -0.9, max: 0.9, step: 0.005, reset: 0, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        mode,
      );
      d.append(row);
      return d;
    },

    phaser(x, live, commit) {
      const d = device('Phaser', 'phaser', x.on, () => commit('Phaser on/off', 'on', !x.on));
      const { num, flag, rate } = fxKit(x, live, commit, 'Phaser');
      const row = h('div', 'params');
      const sync = h('div', 'dev-buttons');
      sync.append(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value'));
      row.append(
        param('Poles', {
          get: () => x.poles, set: (v) => live('poles', 2 * Math.round(v / 2)), commit: (v) => commit('Phaser', 'poles', 2 * Math.round(v / 2)),
          min: 2, max: 12, step: 0.05, reset: 4, show: (v) => String(2 * Math.round(v / 2)),
        }),
        num('Freq', 'freq', { min: 20, max: 18000, step: 0.02, reset: 800, show: hz, log: true }),
        rate('Rate', 'rate', 'beats', x.sync, { reset: 0.5 }),
        sync,
        num('Depth', 'depth', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
        num('Feedback', 'feedback', { min: -0.95, max: 0.95, step: 0.005, reset: 0.3, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      );
      d.append(row);
      return d;
    },

    // The reverb and delay are the same on a track and a return; a return's start all wet.
    reverb(x, live, commit, t) {
      const d = device('Reverb', 'reverb-fx', x.on, () => commit('Reverb on/off', 'on', !x.on));
      const { num } = fxKit(x, live, commit, 'Reverb');
      const row = h('div', 'params');
      row.append(
        num('Size', 'size', { min: 0, max: 1, step: 0.005, reset: 0.7, show: pct }),
        num('Damping', 'damp', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
        num('Width', 'width', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Pre-delay', 'predelay', { min: 0, max: 200, step: 0.5, reset: 20, show: ms }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: t?.ret ? 1 : 0.3, show: pct }),
      );
      d.append(row);
      return d;
    },

    delay(x, live, commit, t) {
      const d = device('Delay', 'delay-fx', x.on, () => commit('Delay on/off', 'on', !x.on));
      const { num, flag } = fxKit(x, live, commit, 'Delay');
      const row = h('div', 'params');
      const flags = h('div', 'dev-buttons');
      flags.append(
        flag('Sync', 'sync', 'Follow the song’s tempo: the time is a note value'),
        flag('Ping-pong', 'pingPong', 'Echoes cross from side to side'),
      );
      row.append(
        x.sync
          ? param('Time', {
            get: () => timeIndex(x.beats), set: (v) => live('beats', DELAY_TIMES[Math.round(v)][0]),
            commit: (v) => commit('Delay', 'beats', DELAY_TIMES[Math.round(v)][0]), min: 0, max: DELAY_TIMES.length - 1, step: 0.05,
            reset: 2, show: (v) => DELAY_TIMES[Math.round(v)][1],
          })
          : num('Time', 'time', { min: 1, max: 4000, step: 0.02, reset: 375, show: ms, log: true }),
        num('Feedback', 'feedback', { min: 0, max: 0.95, step: 0.005, reset: 0.35, show: pct }),
        num('Tone', 'tone', { min: 200, max: 20000, step: 0.02, reset: 6000, show: (v) => (v >= 20000 ? 'Open' : hz(v)), log: true }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: t?.ret ? 1 : 0.3, show: pct }),
        flags,
      );
      d.append(row);
      return d;
    },

    multiband(x, live, commit) {
      const d = device('Multiband', 'multiband', x.on, () => commit('Multiband on/off', 'on', !x.on));
      const curve = scope('band-curve', 250, 60);
      curve.title = 'The three bands and their gains';
      const colors = ['#ff9f5a', '#ffd166', '#46d1e0'];
      const draw = (s) => {
        const g = curve.getContext('2d');
        const W = curve.width, H = curve.height;
        grid(g, W, H);
        const y = (dbv) => H / 2 - (dbv / 24) * (H / 2 - 2);
        L.BANDS.forEach((b, i) => {
          const gain = s[`${b}Gain`];
          line(g, W, (fx) => Math.max(-24, 20 * Math.log10(Math.max(1e-4, bandsAt(s.lowFreq, s.highFreq, freqAt(fx))[i])) + gain), y, s.on ? colors[i] : '#5b6070', 1.5);
        });
      };
      const { num } = fxKit(x, live, commit, 'Multiband', draw);
      const top = h('div', 'params');
      top.append(
        num('Low/Mid', 'lowFreq', { min: 30, max: 2000, step: 0.02, reset: 200, show: hz, log: true }),
        num('Mid/High', 'highFreq', { min: 400, max: 16000, step: 0.02, reset: 2500, show: hz, log: true }),
        num('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Output', 'output', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
      );
      const left = h('div', 'fx-pics');
      left.append(curve, top);
      // A table: a row per band, a column per setting (named once, at the top).
      const table = h('div', 'mb-table');
      const cols = [
        ['Above', 'Above', { min: -60, max: 0, step: 0.2, reset: -18, show: db }],
        ['Ratio', 'Ratio', { min: 1, max: 100, step: 0.01, reset: 3, show: (v) => (v >= 100 ? 'inf:1' : `${v.toFixed(1)}:1`), log: true }],
        ['Below', 'Below', { min: -80, max: 0, step: 0.2, reset: -40, show: db }],
        ['Up', 'Up', { min: 1, max: 10, step: 0.01, reset: 1, show: (v) => (v <= 1.001 ? 'Off' : `1:${v.toFixed(1)}`), log: true }],
        ['Attack', 'Attack', { min: 0.1, max: 300, step: 0.03, show: ms, log: true }],
        ['Release', 'Release', { min: 5, max: 3000, step: 0.03, show: ms, log: true }],
        ['Gain', 'Gain', { min: -24, max: 24, step: 0.1, reset: 0, show: db }],
      ];
      table.append(h('span'), ...cols.map(([label]) => h('small', null, label)));
      const defaults = L.multibandOf(null);
      L.BANDS.forEach((b, i) => {
        const name = h('small', 'mb-band', b[0].toUpperCase() + b.slice(1));
        name.style.color = colors[i];
        table.append(name);
        for (const [label, suffix, o] of cols) {
          const k = `${b}${suffix}`;
          const el = num(`${name.textContent} ${label.toLowerCase()}`, k, { reset: defaults[k], ...o });
          el.querySelector('small').remove(); // the column says it
          el.title = `${name.textContent} band: ${label.toLowerCase()}`;
          table.append(el);
        }
      });
      const body = h('div', 'plug-body');
      body.append(left, table);
      d.append(body);
      draw(x);
      return d;
    },
  };

  // An EQ: its settings, a live preview and an undo step per change, and its curve in `color`.
  function eqDevice(e0, color, live, commit) {
    const eqParam = (label, k, o) => param(label, { get: () => e0[k], set: (v) => { live(k, v); drawEq({ ...e0, [k]: v }); }, commit: (v) => commit('EQ', k, v), field: k, ...o });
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
    const compParam = (label, k, o) => param(label, { get: () => c0[k], set: (v) => live(k, v), commit: (v) => commit(title, k, v), field: k, ...o });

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
    const live = (path, v) => engine.instrument(t.lane, L.synthOf(at(path, v)), t.instrumentKind);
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
    d.querySelector('.dev-head').append(saveButton('synth', t.lane));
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

  // ---- What plays the track: audio, the synth, the Sampler, the Drum Rack or a VST3 ----

  function instrumentPicker(t) {
    const box = h('div', 'inst-pick');
    box.setAttribute('role', 'radiogroup');
    box.title = 'What this track plays (Ctrl+Alt+I switches audio and instrument)';
    const vst = t.plugins.find((p) => p.slot === -1);
    const now = !t.instrument ? 'audio' : vst ? 'vst3' : t.instrumentKind;
    const choices = [['audio', 'Audio'], ['synth', 'Synth'], ['sampler', 'Sampler'], ['drums', 'Drum Rack'], ['vst3', 'VST3']];
    for (const [k, text] of choices) {
      const b = h('button', `inst-choice${now === k ? ' on' : ''}`, text);
      b.dataset.kind = k;
      b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', String(now === k));
      if (k === 'vst3' && !engine.native) {
        b.disabled = true;
        b.title = 'VST3 instruments play in Ripple Workspace for Windows';
      }
      b.onpointerdown = (e) => e.stopPropagation();
      b.onclick = (e) => {
        e.stopPropagation();
        if (k === now) return;
        if (k === 'vst3') {
          // An instrument track with its instrument slot open for a plug-in.
          picking = `${t.lane}:-1`;
          if (!t.instrument) change('Instrument track', (w, r) => L.setInstrument(w, r, t.lane, 'synth'));
          else render();
          return;
        }
        const label = { audio: 'Audio track', synth: 'Synth', sampler: 'Sampler', drums: 'Drum Rack' }[k];
        change(label, (w, r) => {
          if (vst) L.setPlugin(w, r, t.lane, -1, null);
          return L.setInstrument(w, r, t.lane, k === 'audio' ? null : k);
        });
      };
      box.append(b);
    }
    return box;
  }

  // ---- Samples for the Sampler and the pads ----

  // Where a sample can come from: a dropped audio file, a recording from the bin, or an
  // arrangement clip dragged here (app.js sends 'ripple:clip-drop'). `load` gets
  // { media, name, start?, end? } (start and end: shares of the file, from a clip's trim).
  // `at`: { lane, pad? } the Sampler's or the pad's, for a row dragged from the browser.
  function sampleDrop(el, load, at) {
    el.dataset.sampleDrop = '';
    el.addEventListener('dragover', (e) => { e.preventDefault(); e.stopPropagation(); e.dataTransfer.dropEffect = 'copy'; el.classList.add('drop-hot'); });
    el.addEventListener('dragleave', () => el.classList.remove('drop-hot'));
    el.addEventListener('drop', async (e) => {
      e.preventDefault();
      e.stopPropagation();
      el.classList.remove('drop-hot');
      const row = e.dataTransfer.getData('text/x-ripple-browser');
      if (row) { window.dispatchEvent(new CustomEvent('ripple:browser-sample', { detail: { id: row, ...at } })); return; }
      const id = e.dataTransfer.getData('text/x-ripple-item');
      if (id) {
        const item = song.bin().find((i) => i.id === id);
        const take = item ? M.activeTake(item) : null;
        const media = take?.media;
        if (media) load({ media, name: (item.text || take?.name || 'Recording').slice(0, 80) });
        return;
      }
      const file = [...e.dataTransfer.files].find((f) => /^audio\//.test(f.type) || /\.(wav|aiff?|flac|mp3|ogg|m4a)$/i.test(f.name));
      if (!file) return;
      try { load(await song.addSampleFile(file)); } catch (err) { window.dispatchEvent(new CustomEvent('ripple:toast', { detail: err.message })); }
    });
    el.addEventListener('ripple:clip-drop', (e) => {
      const c = e.detail.clip;
      if (!c?.media) return;
      // The clip's trim, as shares of its recording (a warped clip's times are stretched).
      const raw = c.length / (c.stretch || 1);
      const start = raw > 0 ? c.offset / (c.stretch || 1) / raw : 0;
      const end = raw > 0 ? (c.offset + c.len) / (c.stretch || 1) / raw : 1;
      load({ media: c.media, name: c.name, start, end });
    });
  }

  // A file picker for a sample.
  function loadButton(text, title, load) {
    const b = h('button', 'dev-btn', text);
    b.title = title;
    b.onclick = (e) => {
      e.stopPropagation();
      const input = document.createElement('input');
      input.type = 'file';
      input.accept = 'audio/*,.wav,.aif,.aiff,.flac,.mp3';
      input.onchange = async () => {
        const f = input.files?.[0];
        if (!f) return;
        try { load(await song.addSampleFile(f)); } catch (err) { window.dispatchEvent(new CustomEvent('ripple:toast', { detail: err.message })); }
      };
      input.click();
    };
    return b;
  }

  // A waveform with draggable markers: marks = [{ key, value (0..1), color, label }], and a
  // shaded `region` [key, key] between two of them (the loop). onMove(key, v) while dragging,
  // onDone(key, v) on release.
  function waveform(media, w, hgt, marks, region, onMove, onDone) {
    const c = h('canvas', 'wave-view');
    c.width = w * devicePixelRatio;
    c.height = hgt * devicePixelRatio;
    c.style.width = `${w}px`;
    c.style.height = `${hgt}px`;
    let peaks = null;
    const vals = Object.fromEntries(marks.map((m) => [m.key, m.value]));
    const draw = () => {
      const g = c.getContext('2d');
      const W = c.width, H = c.height, dpr = devicePixelRatio;
      g.clearRect(0, 0, W, H);
      if (region && vals[region[0]] != null) {
        g.fillStyle = 'rgba(255, 181, 71, 0.12)';
        g.fillRect(vals[region[0]] * W, 0, (vals[region[1]] - vals[region[0]]) * W, H);
      }
      // Outside start..end is dimmed.
      const a = (vals.start ?? 0) * W, b = (vals.end ?? 1) * W;
      if (peaks) {
        for (let x = 0; x < W; x += dpr) {
          const i = Math.floor((x / W) * peaks.length);
          const v = peaks[Math.min(peaks.length - 1, i)] * (H / 2 - 2);
          g.fillStyle = x >= a && x <= b ? '#46d1e0' : '#2a3a44';
          g.fillRect(x, H / 2 - v, dpr, Math.max(dpr, 2 * v));
        }
      } else {
        g.fillStyle = '#5b6070';
        g.font = `${11 * dpr}px system-ui, sans-serif`;
        g.textAlign = 'center';
        g.fillText(media ? 'Loading…' : 'Drop audio or drag a clip here', W / 2, H / 2 + 4 * dpr);
      }
      for (const m of media ? marks : []) {
        const x = Math.round(vals[m.key] * (W - dpr));
        g.fillStyle = m.color;
        g.fillRect(x, 0, 1.5 * dpr, H);
        // A tab to grab, at the top for start/end, the bottom for the loop's.
        const top = !m.bottom;
        g.beginPath();
        g.moveTo(x, top ? 0 : H);
        g.lineTo(x + (m.key.endsWith('nd') || m.key === 'end' ? -7 : 7) * dpr, top ? 0 : H);
        g.lineTo(x, top ? 8 * dpr : H - 8 * dpr);
        g.fill();
      }
    };
    if (media) song.media(media).then((a) => { peaks = a?.peaks || null; draw(); });
    draw();
    c.onpointerdown = (e) => {
      e.stopPropagation();
      if (!media) return;
      const r = c.getBoundingClientRect();
      const at = (ev) => Math.max(0, Math.min(1, (ev.clientX - r.left) / r.width));
      const x0 = at(e);
      // The nearest marker within 8 px, the loop's ones by the lower half.
      const lower = e.clientY - r.top > r.height / 2;
      let best = null, bd = 8 / r.width;
      for (const m of marks) {
        const d = Math.abs(vals[m.key] - x0) - (!!m.bottom === lower ? 0.5 / r.width : 0);
        if (d < bd) { bd = d; best = m.key; }
      }
      if (!best) return;
      c.setPointerCapture(e.pointerId);
      const lo = { end: 'start', loopEnd: 'loopStart' }[best], hi = { start: 'end', loopStart: 'loopEnd' }[best];
      c.onpointermove = (ev) => {
        let v = at(ev);
        if (lo) v = Math.max(v, vals[lo] + 0.001);
        if (hi) v = Math.min(v, vals[hi] - 0.001);
        vals[best] = v;
        draw();
        onMove(best, v);
      };
      c.onpointerup = () => {
        c.onpointermove = c.onpointerup = null;
        onDone(best, vals[best]);
      };
    };
    c.title = 'Drag the markers: start and end at the top, the loop’s at the bottom';
    return c;
  }

  const semis = (v) => `${Math.round(v) > 0 ? '+' : ''}${Math.round(v)} st`;
  const cents = (v) => `${v > 0 ? '+' : ''}${Math.round(v)} ct`;
  const octs = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} oct`;

  // Holds a note while the pointer is down: the audition.
  function holdNote(el, lane, pitch, then) {
    el.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      el.setPointerCapture?.(e.pointerId);
      engine.audition(lane, pitch(), 0.9);
      el.classList.add('held');
      const up = () => { el.classList.remove('held'); engine.audition(lane, pitch(), 0); el.removeEventListener('pointerup', up); el.removeEventListener('pointercancel', up); then?.(); };
      el.addEventListener('pointerup', up);
      el.addEventListener('pointercancel', up);
    });
  }

  // ---- The Sampler ----

  function samplerDevice(t) {
    const x = t.sampler;
    const withValue = (path, v) => {
      const [a, b] = path.split('.');
      return b ? { ...x, [a]: { ...x[a], [b]: v } } : { ...x, [a]: v };
    };
    const get = (path) => path.split('.').reduce((o, k) => o[k], x);
    const sampleId = async () => (x.media ? (await song.media(x.media))?.sample ?? null : null);
    const live = async (next) => engine.sampler(t.lane, await sampleId(), L.samplerOf(next));
    const commit = (label, changes) => change(label, (w, r) => L.setTrack(w, r, t.lane, { sampler: changes }));
    const sp = (label, path, o) => param(label, {
      get: () => get(path), set: (v) => live(withValue(path, v)),
      commit: (v) => { const [a, b] = path.split('.'); commit('Sampler', b ? { [a]: { [b]: v } } : { [a]: v }); }, ...o,
    });
    const load = (m) => commit('Load sample', { media: m.media, name: m.name, start: m.start ?? 0, end: m.end ?? 1, loopStart: 0, loopEnd: 1 });

    const d = device('Sampler', 'sampler');
    const head = d.querySelector('.dev-head');
    const name = h('span', 'smp-name', x.media ? x.name || 'Sample' : 'No sample');
    name.title = x.media ? `${x.name}: drop another file or clip to replace it` : 'Drop an audio file, a recording from the bin, or drag a clip from the arrangement';
    const play = h('button', 'dev-btn smp-play', '▶');
    play.title = 'Hold to hear it at its root note';
    holdNote(play, t.lane, () => x.root);
    head.append(name, play, loadButton('Load…', 'Load an audio file', load), saveButton('sampler', t.lane));

    const body = h('div', 'smp-body');
    const left = h('div', 'smp-left');
    const marks = [
      { key: 'start', value: x.start, color: '#e8eaf0' },
      { key: 'end', value: x.end, color: '#e8eaf0' },
      ...(x.loop && !x.oneShot ? [{ key: 'loopStart', value: x.loopStart, color: '#ffb547', bottom: true }, { key: 'loopEnd', value: x.loopEnd, color: '#ffb547', bottom: true }] : []),
    ];
    const moved = {};
    const wave = waveform(x.media, 300, 78, marks, x.loop && !x.oneShot ? ['loopStart', 'loopEnd'] : null,
      (k, v) => { moved[k] = v; live({ ...x, ...moved }); },
      (k, v) => commit(k.startsWith('loop') ? 'Loop' : 'Sample start/end', { [k]: v }));
    left.append(wave);
    const flags = h('div', 'dev-buttons smp-flags');
    const flag = (text, on, title, fn) => { const b = toggle(text, on, title, fn); b.classList.add('text'); return b; };
    const mode = flag(x.oneShot ? 'One-shot' : 'Gate', x.oneShot, 'One-shot plays the whole sample; Gate stops it when the note ends', () => commit('Sampler mode', { oneShot: !x.oneShot }));
    mode.dataset.flag = 'mode';
    const loop = flag('Loop', x.loop && !x.oneShot, x.oneShot ? 'Loops in Gate mode' : 'Loop while the note is held', () => commit('Loop', { loop: !x.loop, oneShot: false }));
    loop.dataset.flag = 'loop';
    const filt = flag({ off: 'Filter off', lowpass: 'Low-pass', highpass: 'High-pass' }[x.filter], x.filter !== 'off', 'Filter: off, low-pass or high-pass. Click for the next',
      () => commit('Filter', { filter: L.FILTERS[(L.FILTERS.indexOf(x.filter) + 1) % L.FILTERS.length] }));
    filt.dataset.flag = 'filter';
    flags.append(mode, loop, filt);
    left.append(flags);
    sampleDrop(left, load, { lane: t.lane });

    const row = h('div', 'params');
    row.append(
      sp('Root', 'root', { min: 0, max: 127, step: 0.15, reset: 60, show: (v) => L.noteName(Math.round(v)) }),
      sp('Transpose', 'transpose', { min: -48, max: 48, step: 0.1, reset: 0, show: semis }),
      sp('Fine', 'fine', { min: -100, max: 100, step: 0.5, reset: 0, show: cents }),
      sp('Volume', 'gain', { min: -48, max: 12, step: 0.2, reset: 0, show: db }),
      sp('Pan', 'pan', { min: -1, max: 1, step: 0.01, reset: 0, show: (v) => panText(v * 50), horizontal: true }),
      sp('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      sp('Attack', 'amp.attack', { min: 0.1, max: 10000, step: 0.03, reset: 1, show: ms, log: true }),
      sp('Decay', 'amp.decay', { min: 1, max: 20000, step: 0.03, reset: 500, show: ms, log: true }),
      sp('Sustain', 'amp.sustain', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      sp('Release', 'amp.release', { min: 1, max: 20000, step: 0.03, reset: 200, show: ms, log: true }),
    );
    if (x.filter !== 'off') {
      row.append(
        sp('Cutoff', 'cutoff', { min: 20, max: 20000, step: 0.02, reset: 8000, show: hz, log: true }),
        sp('Resonance', 'resonance', { min: 0, max: 0.98, step: 0.005, reset: 0.2, show: pct }),
        sp('Filter env', 'filterEnv', { min: -8, max: 8, step: 0.02, reset: 0, show: octs }),
        sp('Env decay', 'filterAmp.decay', { min: 1, max: 20000, step: 0.03, reset: 400, show: ms, log: true }),
      );
    }
    body.append(left, row);
    d.append(body);
    return d;
  }

  // ---- The Drum Rack ----

  const selPads = new Map(); // lane → the pad whose settings show
  let padEls = null; // the shown rack's pad buttons, for lighting them
  let padsSeen = -1;
  let lit = { lane: -1, bits: 0, at: 0 }; // the last pads lit, so a redraw keeps them lit

  function drumDevice(t) {
    const pads = t.drums.pads;
    const sel = selPads.get(t.lane) ?? 0;
    const p = pads[sel];
    const loadPad = (i) => (m) => {
      selPads.set(t.lane, i);
      change('Load pad', (w, r) => L.setPad(w, r, t.lane, i, { media: m.media, name: m.name, start: m.start ?? 0, end: m.end ?? 1 }));
    };
    const d = device('Drum Rack', 'drums');
    d.querySelector('.dev-head').append(saveButton('drums', t.lane));
    const body = h('div', 'drum-body');
    const grid = h('div', 'pad-grid');
    padEls = [];
    // Ableton's layout: the first pad (C1) bottom left, rows going up.
    for (let row = 3; row >= 0; row--) {
      for (let col = 0; col < 4; col++) {
        const i = row * 4 + col;
        const q = pads[i];
        const note = L.FIRST_PAD + i;
        const recent = lit.lane === t.lane && lit.bits & (1 << i) && performance.now() - lit.at < 400;
        const b = h('button', `pad${i === sel ? ' sel' : ''}${q.media ? ' full' : ''}${recent ? ' hit' : ''}`);
        b.dataset.pad = i;
        b.append(h('span', 'pad-name', q.media ? q.name || 'Sample' : ''), h('small', 'pad-note', L.noteName(note)));
        b.title = `${q.media ? q.name : 'Empty'} (${L.noteName(note)}): click to hear it and show its settings; drop audio or a clip to load it`;
        holdNote(b, t.lane, () => note, () => { if ((selPads.get(t.lane) ?? 0) !== i) { selPads.set(t.lane, i); render(); } });
        sampleDrop(b, loadPad(i), { lane: t.lane, pad: i });
        padEls[i] = b;
        grid.append(b);
      }
    }
    body.append(grid);

    // The selected pad: its note, name and start/end on one line, its settings below.
    const side = h('div', 'pad-side');
    const sampleId = async (q) => (q.media ? (await song.media(q.media))?.sample ?? null : null);
    const withValue = (path, v) => {
      const [a, b] = path.split('.');
      return b ? { ...p, [a]: { ...p[a], [b]: v } } : { ...p, [a]: v };
    };
    const live = async (next) => engine.pad(t.lane, sel, await sampleId(next), L.padOf(next));
    const commit = (label, changes) => change(label, (w, r) => L.setPad(w, r, t.lane, sel, changes));
    const pp = (label, path, o) => param(label, {
      get: () => path.split('.').reduce((o2, k) => o2[k], p), set: (v) => live(withValue(path, v)),
      commit: (v) => { const [a, b] = path.split('.'); commit('Pad', b ? { [a]: { [b]: v } } : { [a]: v }); }, ...o,
    });
    const head = h('div', 'pad-head');
    const label = h('span', 'smp-name', p.media ? p.name || 'Sample' : 'Empty pad');
    label.title = p.media ? p.name : 'Drop audio or a clip on a pad to load it';
    head.append(h('b', null, `${L.noteName(L.FIRST_PAD + sel)}`), label);
    const moved = {};
    if (p.media) {
      head.append(waveform(p.media, 150, 26, [{ key: 'start', value: p.start, color: '#e8eaf0' }, { key: 'end', value: p.end, color: '#e8eaf0' }], null,
        (k, v) => { moved[k] = v; live({ ...p, ...moved }); }, (k, v) => commit('Pad start/end', { [k]: v })));
    }
    head.append(loadButton('Load…', 'Load an audio file onto this pad', loadPad(sel)));
    if (p.media) {
      const x = h('button', 'dev-btn', '×');
      x.title = 'Empty this pad';
      x.onclick = (e) => { e.stopPropagation(); change('Clear pad', (w, r) => L.setPad(w, r, t.lane, sel, { media: null, name: '' })); };
      head.append(x);
    }
    side.append(head);
    const row = h('div', 'params');
    const shot = toggle(p.oneShot ? 'One-shot' : 'Gate', p.oneShot, 'One-shot plays the whole sample; Gate stops it when the note ends', () => commit('Pad mode', { oneShot: !p.oneShot }));
    shot.classList.add('text');
    row.append(
      pp('Volume', 'gain', { min: -48, max: 12, step: 0.2, reset: 0, show: db }),
      pp('Pan', 'pan', { min: -1, max: 1, step: 0.01, reset: 0, show: (v) => panText(v * 50), horizontal: true }),
      pp('Tune', 'tune', { min: -48, max: 48, step: 0.05, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${v.toFixed(Math.abs(v - Math.round(v)) < 0.01 ? 0 : 2)} st` }),
      pp('Attack', 'amp.attack', { min: 0.1, max: 2000, step: 0.03, reset: 0.1, show: ms, log: true }),
      pp('Decay', 'amp.decay', { min: 1, max: 20000, step: 0.03, reset: 1000, show: ms, log: true }),
      pp('Sustain', 'amp.sustain', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      pp('Release', 'amp.release', { min: 1, max: 5000, step: 0.03, reset: 60, show: ms, log: true }),
      pp('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      pp('Choke', 'choke', { min: 0, max: 16, step: 0.08, reset: 0, show: (v) => (Math.round(v) ? `Group ${Math.round(v)}` : 'None') }),
      shot,
    );
    side.append(row);
    body.append(side);
    d.append(body);
    return d;
  }

  // Lights the pads the engine says played since the last status.
  function lightPads(status) {
    if (status.padsAt === padsSeen) return;
    padsSeen = status.padsAt;
    status.padsRead = true;
    const bits = status.pads?.[ui.lane] || 0;
    if (!bits) return;
    // Kept even while the panel is being rebuilt, so the new one lights them.
    lit = { lane: ui.lane, bits, at: performance.now() };
    if (window.ripple) window.ripple.padsLit = lit; // for the browser test
    if (!padEls) return;
    for (let i = 0; i < padEls.length; i++) {
      if (!(bits & (1 << i)) || !padEls[i]) continue;
      const el = padEls[i];
      el.classList.remove('hit');
      void el.offsetWidth; // start the flash again
      el.classList.add('hit');
    }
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
    out.push(spectrumDevice());
    return out;
  }

  // ---- The spectrum of what leaves ----

  let specCanvas = null, specShown = null, specBusy = false;
  function spectrumDevice() {
    const d = device('Spectrum', 'spectrum');
    specCanvas = h('canvas', 'spec');
    specCanvas.width = 420 * devicePixelRatio;
    specCanvas.height = 120 * devicePixelRatio;
    specCanvas.title = 'The master output, 20 Hz to 20 kHz, -90 to 0 dB';
    d.append(specCanvas);
    specShown = null;
    return d;
  }

  const SPEC_LO = -90;
  function drawSpectrum(bands) {
    const c = specCanvas;
    if (!c?.isConnected) return;
    // Rises at once, falls back gently, as a meter does.
    if (!specShown || specShown.length !== bands.length) specShown = Float32Array.from(bands, () => SPEC_LO);
    for (let i = 0; i < bands.length; i++) specShown[i] = Math.max(bands[i], specShown[i] - 1.5);
    const g = c.getContext('2d');
    const W = c.width, H = c.height, n = specShown.length;
    g.clearRect(0, 0, W, H);
    g.strokeStyle = '#22262f';
    g.lineWidth = 1;
    // Grid: 100 Hz, 1 kHz, 10 kHz across (20 Hz..20 kHz is three decades); every 20 dB down.
    for (const f of [100, 1000, 10000]) { const x = (Math.log10(f / 20) / 3) * W; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, H); g.stroke(); }
    for (let db = -20; db > SPEC_LO; db -= 20) { const y = (db / SPEC_LO) * H; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); }
    const y = (v) => Math.min(H, Math.max(0, (Math.max(SPEC_LO, v) / SPEC_LO) * H));
    g.beginPath();
    g.moveTo(0, H);
    for (let i = 0; i < n; i++) g.lineTo(((i + 0.5) / n) * W, y(specShown[i]));
    g.lineTo(W, H);
    g.closePath();
    g.fillStyle = 'rgba(70, 209, 224, 0.18)';
    g.fill();
    g.beginPath();
    for (let i = 0; i < n; i++) g[i ? 'lineTo' : 'moveTo'](((i + 0.5) / n) * W, y(specShown[i]));
    g.strokeStyle = '#46d1e0';
    g.lineWidth = 1.5 * devicePixelRatio;
    g.stroke();
  }

  let shown = '';
  const shownKey = () => (ui.master ? 'master' : ui.ret != null ? `ret${ui.ret}` : `${ui.lane}|${ui.sel?.size === 1 ? [...ui.sel][0] : ''}`);
  function render() {
    root.replaceChildren();
    padEls = null;
    shown = shownKey();
    masterGr = limiterGr = null;
    if (!song.room) return;
    if (ui.master) {
      root.append(...masterDevices(), h('div', 'spacer'));
      return;
    }
    if (ui.ret != null) {
      const r = L.returnsOf(song.room)[ui.ret];
      if (r) { root.append(...trackFx(r), h('div', 'spacer')); return; }
      ui.ret = null;
      shown = shownKey();
    }
    const t = ui.tracks[ui.lane];
    if (!t) return;
    const c = selectedClip();
    if (c) root.append(clipDevice(c));
    root.append(...trackFx(t), h('div', 'spacer'));
  }

  // Called every frame: follows the selected track however it was selected, and moves the meters.
  let specIdle = 0;
  function meter(status) {
    // Not while a clip is dragged: it may be on its way to a Sampler or a pad here.
    if (shown !== shownKey() && ui.drag?.kind !== 'move') render();
    lightPads(status);
    if (grMeter) grMeter.style.transform = `scaleX(${Math.min(1, (ui.ret != null ? 0 : status.reductions?.[ui.lane] || 0) / 24)})`;
    // Only while there's sound, plus a second to fall to silence: no FFT for a quiet song.
    const sounding = (status.master?.[0] || 0) + (status.master?.[1] || 0) > 0;
    specIdle = sounding ? 0 : specIdle + 1;
    const wanted = !!ui.master && specIdle < 60;
    engine.showSpectrum?.(wanted);
    if (wanted && specCanvas && !specBusy) {
      specBusy = true;
      engine.spectrum().then((b) => { specBusy = false; if (b) drawSpectrum(b); }, () => { specBusy = false; });
    }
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

  // A plug-in moved one of its parameters itself (its own window): its knob here follows.
  function pluginValue(lane, slot, id, value) {
    const q = params.get(`${lane}:${slot}`)?.find((x) => x.id === id);
    if (!q || q.value === value) return;
    q.value = value;
    q.text = null;
    const k = root.querySelector(`[data-map="track:${lane}:${L.plugKey(slot, id)}"]`);
    if (k) k.textContent = `${Math.round(value * 100)}%`;
  }

  return { render, meter, pluginValue, selectedPad: (lane) => selPads.get(lane) ?? 0 };
}
