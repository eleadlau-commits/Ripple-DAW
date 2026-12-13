// Racks of chains' cards (core/lite.js "Racks of chains"): the Instrument Rack (chains of an
// instrument and its effects, played by key, velocity and chain-select zones), the Drum Rack
// (a pad per note, each a chain with its own instrument, effects, choke group and sends to the
// rack's returns) and the MIDI Effect Rack (parallel MIDI effect chains, merged). Each has up to
// 32 macros (macros-ui.js) with Map, Randomize and variations (Live 12's macro snapshots), and a
// chain's devices show beside its list (drag a device, or drop a browser row, into them). An
// Instrument or MIDI Effect Rack can play Round Robin (each note to the next chain in turn).

import * as L from '../../../core/lite.js';
import { macroPanel } from './macros-ui.js';
import { swapButtons } from './swap.js';
import { KITS, loadKit } from './drumpads.js';

// kit: devices.js's pieces (h, device, param, toggle, change, engine, song, ui, render, root,
// addDeviceButton(t, into), instrumentCard(t, d, lane, into, ck), midiCards(t, devices, ck,
// into), pluginCard(t, d, into, ck), sampleDrop, loadButton, holdNote, waveform, saveButton,
// mapping: { get(), set(v) }, setPadEls(list), fmt: { db, pct, ms, panText }).
export function rackCards(kit) {
  const { h, device, param, toggle, change, engine, song, root, render, addDeviceButton, mapping, fmt } = kit;
  const selChain = new Map(); // `${lane}:${rack}` → the chain whose devices show
  const zoneTab = new Map(); // `${lane}:${rack}` → 'key' | 'vel' | 'sel'
  const bankAt = new Map(); // `${lane}:${rack}` → a Drum Rack's first note shown (rows of 4)
  const selNote = new Map(); // `${lane}:${rack}` → a Drum Rack's selected pad (note)
  const keyOf = (t, r) => `${t.lane}:${r.id}`;
  const noteText = (v) => L.noteName(Math.round(v));
  const panShow = (v) => (Math.abs(v) < 0.005 ? 'C' : `${Math.round(Math.abs(v) * 50)}${v < 0 ? 'L' : 'R'}`);

  // A click on a knob while a rack of chains' Map is on maps it (again: unmaps it): any knob of
  // a device inside the rack (a plug-in's parameters too) that says which device it moves.
  root.addEventListener('pointerdown', (e) => {
    const m = mapping.get();
    if (!m?.chained) return;
    const k = e.target.closest?.('.knob[data-field][data-dev]');
    if (!k || k.dataset.dev === m.rack || !k.closest('.chain-rack .rack-chain-devices, .chain-rack .drum-pad-chain')) return;
    e.preventDefault();
    e.stopPropagation();
    const t = song.tracks()[m.lane];
    const r = t && L.findDevice(t.devices, m.rack);
    if (!r) return;
    const has = r.macros[m.macro].maps.some((p) => p.device === k.dataset.dev && p.field === k.dataset.field);
    const { dev, field } = k.dataset;
    song.command(has ? 'Unmap macro' : 'Map macro', { cmd: has ? 'unmapMacro' : 'mapMacro', lane: m.lane, rack: m.rack, macro: m.macro, device: dev, field });
  }, true);

  // ---- Macros, Randomize, variations, the chain selector ----

  function macros(t, r, ck) {
    const box = h('div', 'rack-macro-area');
    box.append(macroPanel({ h, param, command: song.command.bind(song) }, ck, mapping, t, r, { chained: true, render }));
    // Randomize the mapped macros; store, recall and delete variations.
    const tools = h('div', 'dev-buttons rack-vars');
    const rand = h('button', 'dev-btn rack-rand', 'Rand');
    rand.title = 'Randomize the macros that move something';
    rand.onclick = (e) => { e.stopPropagation(); song.command('Randomize macros', { cmd: 'randomizeMacros', lane: t.lane, rack: r.id, random: Array.from({ length: L.MACROS }, () => Math.random()) }); };
    const store = h('button', 'dev-btn rack-store', 'Store');
    store.title = 'Store the macros’ values as a variation';
    store.disabled = r.variations.length >= L.MAX_VARIATIONS;
    store.onclick = (e) => { e.stopPropagation(); song.command('Store variation', { cmd: 'storeVariation', lane: t.lane, rack: r.id }); };
    tools.append(rand, store);
    r.variations.forEach((v, i) => {
      const chip = h('span', 'rack-var');
      const b = h('button', 'dev-btn rack-var-recall', v.name);
      b.dataset.variation = i;
      b.title = `Recall ${v.name} (${v.values.slice(0, L.macroCountOf(r)).map((x) => Math.round(x * 100)).join(' · ')})`;
      b.onclick = (e) => { e.stopPropagation(); song.command(`Recall ${v.name}`, { cmd: 'recallVariation', lane: t.lane, rack: r.id, index: i }); };
      const x = h('button', 'dev-btn rack-var-delete', '×');
      x.title = `Delete ${v.name}`;
      x.onclick = (e) => { e.stopPropagation(); song.command('Delete variation', { cmd: 'deleteVariation', lane: t.lane, rack: r.id, index: i }); };
      chip.append(b, x);
      tools.append(chip);
    });
    box.append(tools);
    return box;
  }

  // The parameters a macro moves say so.
  function markMapped(el, r) {
    for (const [mi, m] of r.macros.entries()) {
      for (const p of m.maps) {
        if (p.device === r.id) continue; // a modulation of another macro: macros-ui.js marks it
        const k = el.querySelector(`.knob[data-dev="${CSS.escape(p.device)}"][data-field="${CSS.escape(p.field)}"]`);
        if (k) { k.classList.add('macro-mapped'); k.title = `${m.name} moves this (${p.min} to ${p.max})`; k.dataset.mappedBy = mi; }
      }
    }
  }

  // ---- Chains with zones (Instrument and MIDI Effect Racks) ----

  // One zone bar over 0..127: drag inside to move it, near an end to move that end, with Shift
  // to set that end's fade. `live(z)` while dragging, `commit(z)` when let go.
  function zoneBar(z, which, selector, live, commit) {
    const bar = h('div', `zone-bar zone-${which}`);
    const fill = h('div', 'zone-fill');
    const draw = (q) => {
      const a = (q.lo / 128) * 100, b = ((q.hi + 1) / 128) * 100;
      const fl = (q.fadeLo / 128) * 100, fh = (q.fadeHi / 128) * 100;
      fill.style.left = `${a}%`;
      fill.style.width = `${b - a}%`;
      const w = b - a || 1;
      fill.style.background = `linear-gradient(90deg, rgba(125,140,255,0.15) 0%, rgba(125,140,255,0.8) ${(fl / w) * 100}%, rgba(125,140,255,0.8) ${100 - (fh / w) * 100}%, rgba(125,140,255,0.15) 100%)`;
    };
    draw(z);
    bar.append(fill);
    if (selector != null) {
      const mark = h('div', 'zone-selector');
      mark.style.left = `${((selector + 0.5) / 128) * 100}%`;
      bar.append(mark);
    }
    bar.title = `${which === 'key' ? `${noteText(z.lo)} to ${noteText(z.hi)}` : `${z.lo} to ${z.hi}`}${z.fadeLo || z.fadeHi ? `, fades ${z.fadeLo}/${z.fadeHi}` : ''}: drag to move it, near an end to move that end (Shift: its fade)`;
    bar.onpointerdown = (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      bar.setPointerCapture(e.pointerId);
      const rect = bar.getBoundingClientRect();
      const at = (x) => Math.max(0, Math.min(127, Math.floor(((x - rect.left) / rect.width) * 128)));
      const v0 = at(e.clientX);
      const near = Math.max(2, Math.round((z.hi - z.lo) / 6));
      const mode = Math.abs(v0 - z.lo) <= near && v0 <= (z.lo + z.hi) / 2 ? 'lo' : Math.abs(v0 - z.hi) <= near ? 'hi' : 'move';
      const fade = e.shiftKey && mode !== 'move';
      let q = z;
      bar.onpointermove = (m) => {
        const v = at(m.clientX), d = v - v0;
        if (fade && mode === 'lo') q = L.zoneRangeOf({ ...z, fadeLo: Math.max(0, v - z.lo) });
        else if (fade) q = L.zoneRangeOf({ ...z, fadeHi: Math.max(0, z.hi - v) });
        else if (mode === 'lo') q = L.zoneRangeOf({ ...z, lo: Math.min(v, z.hi) });
        else if (mode === 'hi') q = L.zoneRangeOf({ ...z, hi: Math.max(v, z.lo) });
        else { const s = Math.max(-z.lo, Math.min(127 - z.hi, d)); q = L.zoneRangeOf({ ...z, lo: z.lo + s, hi: z.hi + s }); }
        draw(q);
        live(q);
      };
      bar.onpointerup = () => { bar.onpointermove = bar.onpointerup = null; if (q !== z) commit(q); };
    };
    return bar;
  }

  function chainList(t, r, ck, sel) {
    const midi = r.kind === 'midiRack';
    const key = keyOf(t, r);
    const tab = zoneTab.get(key) || 'key';
    const box = h('div', 'chain-list');
    // Which zones the bars show: key, velocity or chain select.
    const tabs = h('div', 'dev-buttons zone-tabs');
    for (const [k, text, hint] of [['key', 'Key', 'Key zones: the notes each chain plays'], ['vel', 'Vel', 'Velocity zones: how hard a note must be for each chain'], ['sel', 'Chain', 'Chain-select zones: the chains the Chain Selector picks']]) {
      const b = toggle(text, tab === k, hint, () => { zoneTab.set(key, k); render(); });
      b.classList.add('text');
      b.dataset.zoneTab = k;
      tabs.append(b);
    }
    // Round Robin (Live 13): each note to the next chain in turn, the selector left out.
    const rr = toggle('RR', !!r.roundRobin, r.roundRobin ? 'Round Robin: each note goes to the next chain in turn that takes it (click for the chain selector)' : 'Round Robin: play each note on the next chain in turn, in place of the chain selector', () => song.command('Round Robin', { cmd: 'setDevice', lane: t.lane, id: r.id, changes: { roundRobin: !r.roundRobin } }));
    rr.classList.add('text', 'rack-round-robin');
    rr.dataset.roundRobin = r.roundRobin ? 'on' : 'off';
    tabs.append(rr);
    box.append(tabs);
    const live = (ci, changes) => ck.live(r.id, 'chains', r.chains.map((c, j) => (j === ci ? { ...c, ...changes } : c)));
    const set = (ci, label, changes) => song.command(label, { cmd: 'setRackChain', lane: t.lane, rack: r.id, index: ci, changes });
    r.chains.forEach((c, ci) => {
      const row = h('div', `chain-row${ci === sel ? ' sel' : ''}${c.mute ? ' muted' : ''}`);
      row.dataset.chain = ci;
      const name = h('span', 'chain-name', c.name);
      const inst = L.chainInstrument(c);
      name.title = `${c.name}${inst ? ` · ${L.deviceName(inst)}` : ''}: click to show its devices, double-click to rename`;
      name.ondblclick = (e) => {
        e.stopPropagation();
        const n = window.prompt('Chain name', c.name);
        if (n && n.trim()) set(ci, 'Rename chain', { name: n.trim().slice(0, 40) });
      };
      row.onclick = () => { if (selChain.get(key) !== ci) { selChain.set(key, ci); render(); } };
      const mute = toggle('M', !c.mute, c.mute ? 'This chain is muted: click to hear it' : 'Mute this chain', () => set(ci, 'Chain mute', { mute: !c.mute }));
      mute.classList.add('text', 'rack-mute');
      const solo = toggle('S', c.solo, 'Solo this chain', () => set(ci, 'Chain solo', { solo: !c.solo }));
      solo.classList.add('text', 'rack-solo');
      const z = c[tab];
      const bar = zoneBar(z, tab, tab === 'sel' ? r.selector : null, (q) => live(ci, { [tab]: q }), (q) => set(ci, 'Zone', { [tab]: q }));
      row.append(name, bar, mute, solo);
      if (!midi) {
        row.append(param('Vol', {
          get: () => L.toDb(Math.max(1e-4, c.volume)), set: (v) => live(ci, { volume: L.fromDb(v) }), commit: (v) => set(ci, 'Chain volume', { volume: L.fromDb(v) }),
          min: -70, max: 6, step: 0.1, reset: 0, show: (v) => (v <= -70 ? '-inf' : fmt.db(v)),
        }), param('Pan', {
          get: () => c.pan, set: (v) => live(ci, { pan: v }), commit: (v) => set(ci, 'Chain pan', { pan: v }), min: -1, max: 1, step: 0.01, reset: 0, show: panShow,
        }));
      }
      if (r.chains.length > 1) {
        const x = h('button', 'dev-btn rack-chain-remove', '×');
        x.title = `Remove ${c.name} and its devices`;
        x.onclick = (e) => { e.stopPropagation(); selChain.set(key, Math.max(0, ci - 1)); song.command('Remove chain', { cmd: 'removeRackChain', lane: t.lane, rack: r.id, index: ci }); };
        row.append(x);
      }
      box.append(row);
    });
    const max = midi ? L.MIDI_CHAINS : L.INST_CHAINS;
    const foot = h('div', 'dev-buttons');
    if (r.chains.length < max) {
      const add = h('button', 'dev-btn rack-add-chain', '+ Chain');
      add.title = `Add a chain (up to ${max})${midi ? '' : ' with a Synth'}`;
      add.onclick = (e) => {
        e.stopPropagation();
        selChain.set(key, r.chains.length);
        const chain = { cmd: 'addRackChain', lane: t.lane, rack: r.id };
        song.command('Add chain', midi ? chain : [chain, { cmd: 'insertDevice', lane: t.lane, kind: 'synth', into: { rack: r.id, chain: r.chains.length } }]);
      };
      foot.append(add);
    }
    box.append(foot);
    // The selected chain's zone, to the number.
    const c = r.chains[sel];
    if (c) {
      const z = c[tab];
      const show = tab === 'key' ? noteText : (v) => String(Math.round(v));
      const zp = (label, k) => param(label, {
        get: () => z[k], set: (v) => live(sel, { [tab]: L.zoneRangeOf({ ...z, [k]: Math.round(v) }) }), commit: (v) => set(sel, 'Zone', { [tab]: L.zoneRangeOf({ ...z, [k]: Math.round(v) }) }),
        min: 0, max: 127, step: 0.15, reset: k === 'hi' ? 127 : 0, show: k.startsWith('fade') ? (v) => String(Math.round(v)) : show,
      });
      const knobs = h('div', 'params zone-knobs');
      knobs.append(zp('Low', 'lo'), zp('High', 'hi'), zp('Fade in', 'fadeLo'), zp('Fade out', 'fadeHi'));
      for (const [i, el] of [...knobs.children].entries()) el.querySelector('.knob').dataset.zone = ['lo', 'hi', 'fadeLo', 'fadeHi'][i];
      // The chain selector picks chains by their chain-select zones.
      knobs.append(ck.withAuto(r, () => param('Chain Select', {
        get: () => r.selector, set: (v) => ck.live(r.id, 'selector', Math.round(v)), commit: (v) => song.command('Chain Selector', { cmd: 'setDevice', lane: t.lane, id: r.id, changes: { selector: Math.round(v) } }),
        min: 0, max: 127, step: 0.15, reset: 0, show: (v) => String(Math.round(v)), field: 'selector',
      })));
      box.append(knobs);
    }
    return box;
  }

  // A chain's devices in a row (its instrument first), with "+" at the end.
  function chainDevices(t, r, ck, ci) {
    const c = L.subChains(r)[ci];
    const into = { rack: r.id, chain: ci };
    const devs = h('div', 'rack-chain-devices');
    devs.dataset.rack = r.id;
    devs.dataset.chain = ci;
    if (!c) return devs;
    if (r.kind === 'midiRack') devs.append(...kit.midiCards(t, c.devices, ck, into));
    else {
      const ret = r.kind === 'drumRack' && ci >= r.chains.length;
      if (!ret) devs.append(chainPlugin(t, r, c, ci));
      if (!ret && !L.chainInstrument(c) && !c.plugin) devs.append(h('small', 'dev-note chain-empty', 'No instrument: add one with + or drop one from the browser'));
      for (const d of c.devices) {
        if (L.isPlainInstrument(d.kind)) devs.append(kit.instrumentCard(t, d, L.chainLane(t.lane, ci), into, ck));
        else if (d.kind === 'plugin') devs.append(kit.pluginCard(t, d, into, ck));
        else devs.append(ck.card(d, into));
      }
    }
    devs.append(addDeviceButton(t, into));
    return devs;
  }

  // A chain's VST3 instrument (desktop app): its name, Edit (its own window), × to take it out;
  // or "VST3" to pick one, which then plays the chain in place of a built-in instrument.
  let pickingFor = null; // `${lane}:${rack}:${chain}` whose list of plug-ins is open
  let installed = null; // engine.plugins(), read once
  function chainPlugin(t, r, c, ci) {
    const lane = L.chainLane(t.lane, ci), key = `${lane}:-1`, pk = `${t.lane}:${r.id}:${ci}`;
    const box = h('div', 'chain-plugin');
    box.dataset.chain = ci;
    if (c.plugin) {
      const p = c.plugin;
      const name = h('span', 'plug-name', p.name);
      name.title = engine.native ? `${p.name}: a VST3 instrument playing this chain` : 'VST3 plug-ins play in Ripple Workspace for Windows; it stays in the song here';
      const err = song.pluginErrors?.get(key);
      if (err) { name.classList.add('error'); name.title = err; }
      box.append(h('small', null, 'VST3'), name);
      if (song.pluginCrashed?.has(key)) {
        const re = h('button', 'dev-btn plug-restart', 'Restart');
        re.title = `${p.name} crashed and is bypassed: load it again with its last settings`;
        re.onclick = (e) => { e.stopPropagation(); song.reloadPlugin(lane, -1); };
        box.append(re);
      }
      if (song.pluginEditors?.has(key)) {
        const ed = h('button', 'dev-btn plug-edit', 'Edit');
        ed.title = `Open ${p.name}'s window`;
        ed.onclick = (e) => { e.stopPropagation(); engine.editor(lane, -1); };
        box.append(ed);
      }
      const x = h('button', 'dev-btn plug-remove', '×');
      x.title = `Remove ${p.name}`;
      x.onclick = (e) => { e.stopPropagation(); song.command('Remove plug-in', { cmd: 'setChainPlugin', lane: t.lane, rack: r.id, index: ci, plugin: null }); };
      box.append(x);
      return box;
    }
    if (!engine.native) return box;
    const add = h('button', 'dev-btn plug-add chain-plug-add', 'VST3');
    add.title = 'Play this chain with a VST3 instrument';
    add.onclick = (e) => { e.stopPropagation(); pickingFor = pickingFor === pk ? null : pk; render(); };
    box.append(add);
    if (pickingFor === pk) {
      const list = h('div', 'plug-picker');
      if (!installed) {
        list.append(h('small', null, 'Looking for plug-ins…'));
        engine.plugins().then((l) => { installed = l || []; render(); }).catch(() => { installed = []; render(); });
      } else {
        const fits = installed.filter((p) => !p.error && p.instrument);
        if (!fits.length) list.append(h('small', null, 'No VST3 instruments installed.'));
        for (const p of fits) {
          const b = h('button', 'plug-choice', p.name);
          b.title = `${p.vendor || ''} · ${p.categories || ''}\n${p.path}`;
          b.onclick = (e) => { e.stopPropagation(); pickingFor = null; song.command('Add plug-in', { cmd: 'setChainPlugin', lane: t.lane, rack: r.id, index: ci, plugin: { path: p.path, cid: p.cid, name: p.name } }); };
          list.append(b);
        }
      }
      box.append(list);
    }
    return box;
  }

  // An Instrument Rack or a MIDI Effect Rack: macros, the chain list with its zones, and the
  // selected chain's devices.
  function zonedRack(t, r, ck) {
    const key = keyOf(t, r);
    const sel = Math.min(selChain.get(key) ?? 0, Math.max(0, r.chains.length - 1));
    const el = device(r.name, `chain-rack ${r.kind === 'midiRack' ? 'midi-rack' : 'inst-rack'}`, r.on, () => song.command('Rack on/off', { cmd: 'setDevice', lane: t.lane, id: r.id, changes: { on: !r.on } }));
    // Live's layout: the macros on the left, the chains, then the selected chain's devices.
    const body = h('div', 'chain-rack-body');
    body.append(macros(t, r, ck), chainList(t, r, ck, sel), chainDevices(t, r, ck, sel));
    el.append(body);
    if (mapping.get()?.rack === r.id) el.classList.add('mapping');
    markMapped(el, r);
    return el;
  }

  // ---- The Drum Rack ----

  function drumRack(t, r, ck) {
    const key = keyOf(t, r);
    const first = bankAt.get(key) ?? L.FIRST_PAD;
    const note = selNote.get(key) ?? first;
    const el = device(r.name, 'chain-rack drum-rack', r.on, () => song.command('Rack on/off', { cmd: 'setDevice', lane: t.lane, id: r.id, changes: { on: !r.on } }));
    const body = h('div', 'chain-rack-body');
    body.append(macros(t, r, ck));
    // The pads: 16 notes at a time (Live's layout: the lowest bottom left), rows of four up and
    // down the 128 notes.
    const left = h('div', 'drum-pads');
    const grid = h('div', 'pad-grid');
    const els = [];
    for (let row = 3; row >= 0; row--) {
      for (let col = 0; col < 4; col++) {
        const n = first + row * 4 + col;
        if (n > 127) { grid.append(h('span')); continue; }
        const ci = r.chains.findIndex((c) => c.note === n);
        const c = r.chains[ci];
        const b = h('button', `pad${n === note ? ' sel' : ''}${c ? ' full' : ''}${c?.mute ? ' muted' : ''}`);
        b.dataset.note = n;
        b.append(h('span', 'pad-name', c ? c.name : ''), h('small', 'pad-note', L.noteName(n)));
        b.title = `${c ? c.name : 'Empty'} (${L.noteName(n)}): click to hear it and show its chain; drop audio or a clip to load it`;
        kit.holdNote(b, t.lane, () => n, () => { if ((selNote.get(key) ?? first) !== n) { selNote.set(key, n); render(); } });
        kit.sampleDrop(b, (m) => { selNote.set(key, n); song.command('Load pad', { cmd: 'setDrumPad', lane: t.lane, rack: r.id, note: n, changes: { media: m.media, name: m.name, start: m.start ?? 0, end: m.end ?? 1 } }); }, null);
        if (ci >= 0 && ci < 32) els[ci] = b;
        grid.append(b);
      }
    }
    kit.setPadEls(els);
    const nav = h('div', 'dev-buttons drum-bank');
    const up = h('button', 'dev-btn drum-bank-up', '▲');
    up.title = 'Show the pads above';
    up.disabled = first >= 112;
    up.onclick = (e) => { e.stopPropagation(); bankAt.set(key, Math.min(112, first + 16)); render(); };
    const down = h('button', 'dev-btn drum-bank-down', '▼');
    down.title = 'Show the pads below';
    down.disabled = first <= 0;
    down.onclick = (e) => { e.stopPropagation(); bankAt.set(key, Math.max(0, first - 16)); render(); };
    nav.append(up, h('small', 'dev-note', `${L.noteName(first)}–${L.noteName(Math.min(127, first + 15))}`), down);
    left.append(grid, nav);
    body.append(left);
    body.append(r.chains.length ? padChain(t, r, ck, note) : emptyRack(t), drumReturns(t, r, ck));
    el.append(body);
    if (mapping.get()?.rack === r.id) el.classList.add('mapping');
    markMapped(el, r);
    return el;
  }

  // An empty rack: a kit in one click (each sound on its pad), or samples dropped on the pads.
  function emptyRack(t) {
    const box = h('div', 'drum-pad-chain drum-empty');
    box.append(h('small', 'dev-note', 'Empty rack. Load a kit, or drop samples on the pads.'));
    const row = h('div', 'dev-buttons');
    for (const p of KITS) {
      const b = h('button', 'dev-btn drum-load-kit', p.name);
      b.dataset.kit = p.name;
      b.title = `Load ${p.name}: a sound on each pad`;
      b.onclick = (e) => { e.stopPropagation(); loadKit(song, change, t.lane, p); };
      row.append(b);
    }
    box.append(row);
    return box;
  }

  // The selected pad's chain: its level, pan, mute, solo, choke group and sends, and devices.
  function padChain(t, r, ck, note) {
    const box = h('div', 'drum-pad-chain');
    const ci = r.chains.findIndex((c) => c.note === note);
    const c = r.chains[ci];
    if (!c) {
      box.append(h('small', 'dev-note', `${L.noteName(note)} is empty: drop a sample on it, or`));
      const add = h('button', 'dev-btn drum-pad-add', '+ Pad chain');
      add.title = 'Give this pad a chain with a Drum Sampler';
      add.onclick = (e) => { e.stopPropagation(); song.command('Add pad', { cmd: 'setDrumPad', lane: t.lane, rack: r.id, note, changes: {} }); };
      box.append(add, kit.loadButton('Load…', 'Load an audio file onto this pad', (m) => song.command('Load pad', { cmd: 'setDrumPad', lane: t.lane, rack: r.id, note, changes: { media: m.media, name: m.name, start: m.start ?? 0, end: m.end ?? 1 } })));
      return box;
    }
    const live = (changes) => ck.live(r.id, 'chains', r.chains.map((x, j) => (j === ci ? { ...x, ...changes } : x)));
    const set = (label, changes) => song.command(label, { cmd: 'setRackChain', lane: t.lane, rack: r.id, index: ci, changes });
    const head = h('div', 'params drum-chain-head');
    const name = h('b', 'chain-name', `${L.noteName(note)} ${c.name}`);
    name.title = 'Double-click to rename';
    name.ondblclick = (e) => { e.stopPropagation(); const n = window.prompt('Pad name', c.name); if (n && n.trim()) set('Rename pad', { name: n.trim().slice(0, 40) }); };
    const mute = toggle('M', !c.mute, c.mute ? 'This pad is muted' : 'Mute this pad', () => set('Pad mute', { mute: !c.mute }));
    mute.classList.add('text', 'rack-mute');
    const solo = toggle('S', c.solo, 'Solo this pad', () => set('Pad solo', { solo: !c.solo }));
    solo.classList.add('text', 'rack-solo');
    // The pad's sample swapped for similar ones (its name follows), as its Drum Sampler's ‹ › do.
    const ds = L.chainInstrument(c);
    if (ds?.kind === 'drumSampler' && ds.media) {
      head.append(name, swapButtons({ key: `ds:${t.lane}:${ds.id}`, media: ds.media, name: ds.name }, (m) => song.command('Load pad', { cmd: 'setDrumPad', lane: t.lane, rack: r.id, note, changes: { media: m.media, name: m.name, start: 0, end: 1 } })));
    } else head.append(name);
    head.append(mute, solo,
      param('Vol', { get: () => L.toDb(Math.max(1e-4, c.volume)), set: (v) => live({ volume: L.fromDb(v) }), commit: (v) => set('Pad volume', { volume: L.fromDb(v) }), min: -70, max: 6, step: 0.1, reset: 0, show: (v) => (v <= -70 ? '-inf' : fmt.db(v)) }),
      param('Pan', { get: () => c.pan, set: (v) => live({ pan: v }), commit: (v) => set('Pad pan', { pan: v }), min: -1, max: 1, step: 0.01, reset: 0, show: panShow }),
      param('Choke', { get: () => c.choke, set: () => {}, commit: (v) => set('Choke group', { choke: Math.round(v) }), min: 0, max: 16, step: 0.08, reset: 0, show: (v) => (Math.round(v) ? `Group ${Math.round(v)}` : 'None') }),
    );
    head.lastChild.querySelector('.knob').dataset.choke = '';
    r.returns.forEach((ret, ri) => {
      const sends = (v) => c.sends.map((s, j) => (j === ri ? v : s));
      const k = param(`→ ${ret.name}`, {
        get: () => (c.sends[ri] > 0 ? L.toDb(c.sends[ri]) : -70), set: (v) => live({ sends: sends(v <= -70 ? 0 : L.fromDb(v)) }), commit: (v) => set('Pad send', { sends: sends(v <= -70 ? 0 : L.fromDb(v)) }),
        min: -70, max: 0, step: 0.25, reset: -70, show: (v) => (v <= -70 ? '-inf' : fmt.db(v)),
      });
      k.querySelector('.knob').dataset.send = ri;
      head.append(k);
    });
    const x = h('button', 'dev-btn rack-chain-remove', '×');
    x.title = `Take ${c.name}'s chain away`;
    x.onclick = (e) => { e.stopPropagation(); song.command('Remove pad', { cmd: 'removeRackChain', lane: t.lane, rack: r.id, index: ci }); };
    head.append(x);
    box.append(head, chainDevices(t, r, ck, ci));
    return box;
  }

  // The Drum Rack's return chains: what the pads send them, then out with the rest.
  function drumReturns(t, r, ck) {
    const box = h('div', 'drum-returns');
    r.returns.forEach((ret, ri) => {
      const row = h('div', 'rack-chain drum-return');
      row.dataset.ret = ri;
      const head = h('div', 'rack-chain-head');
      const set = (label, changes) => song.command(label, { cmd: 'setDrumReturn', lane: t.lane, rack: r.id, index: ri, changes });
      const live = (changes) => ck.live(r.id, 'returns', r.returns.map((x, j) => (j === ri ? { ...x, ...changes } : x)));
      head.append(h('span', 'rack-chain-name', ret.name),
        param('Vol', { get: () => L.toDb(Math.max(1e-4, ret.volume)), set: (v) => live({ volume: L.fromDb(v) }), commit: (v) => set('Return volume', { volume: L.fromDb(v) }), min: -70, max: 6, step: 0.1, reset: 0, show: (v) => (v <= -70 ? '-inf' : fmt.db(v)) }),
        param('Pan', { get: () => ret.pan, set: (v) => live({ pan: v }), commit: (v) => set('Return pan', { pan: v }), min: -1, max: 1, step: 0.01, reset: 0, show: panShow }));
      const mute = toggle('M', !ret.mute, 'Mute this return', () => set('Return mute', { mute: !ret.mute }));
      mute.classList.add('text', 'rack-mute');
      const x = h('button', 'dev-btn rack-chain-remove', '×');
      x.title = `Remove ${ret.name} (the pads' sends to it go too)`;
      x.onclick = (e) => { e.stopPropagation(); song.command('Remove return', { cmd: 'removeDrumReturn', lane: t.lane, rack: r.id, index: ri }); };
      head.append(mute, x);
      row.append(head, chainDevices(t, r, ck, r.chains.length + ri));
      box.append(row);
    });
    if (r.returns.length < L.DRUM_RETURNS) {
      const add = h('button', 'dev-btn drum-add-return', '+ Return');
      add.title = `Add a return chain the pads can send to (up to ${L.DRUM_RETURNS})`;
      add.onclick = (e) => { e.stopPropagation(); song.command('Add return', { cmd: 'addDrumReturn', lane: t.lane, rack: r.id }); };
      box.append(add);
    }
    return box;
  }

  // ---- A Drum Sampler (a pad chain's instrument) ----

  function drumSampler(t, d, lane) {
    const p = L.padOf(d);
    const sampleId = async (q) => (q.media ? (await song.media(q.media))?.sample ?? null : null);
    const withValue = (path, v) => { const [a, b] = path.split('.'); return b ? { ...p, [a]: { ...p[a], [b]: v } } : { ...p, [a]: v }; };
    const live = async (next) => engine.pad(lane, 0, await sampleId(next), L.padOf(next));
    const commit = (label, changes) => song.command(label, { cmd: 'setInstrumentDevice', lane: t.lane, id: d.id, changes: { pad: changes } });
    const pp = (label, path, o) => param(label, {
      get: () => path.split('.').reduce((o2, k) => o2[k], p), set: (v) => live(withValue(path, v)),
      commit: (v) => { const [a, b] = path.split('.'); commit('Drum Sampler', b ? { [a]: { [b]: v } } : { [a]: v }); }, ...o,
    });
    const el = device('Drum Sampler', 'drum-sampler', d.on, () => song.command('Drum Sampler on/off', { cmd: 'setDevice', lane: t.lane, id: d.id, changes: { on: !d.on } }));
    const head = h('div', 'pad-head');
    const label = h('span', 'smp-name', p.media ? p.name || 'Sample' : 'No sample');
    head.append(label);
    const load = (m) => commit('Load pad', { media: m.media, name: m.name, start: m.start ?? 0, end: m.end ?? 1 });
    // Swap to similar (swap.js): ‹ › load the samples most like this one.
    if (p.media) head.append(swapButtons({ key: `ds:${t.lane}:${d.id}`, media: p.media, name: p.name }, load));
    const moved = {};
    if (p.media) {
      head.append(kit.waveform(p.media, 150, 26, [{ key: 'start', value: p.start, color: '#e8eaf0' }, { key: 'end', value: p.end, color: '#e8eaf0' }], null,
        (k, v) => { moved[k] = v; live({ ...p, ...moved }); }, (k, v) => commit('Pad start/end', { [k]: v })));
    }
    head.append(kit.loadButton('Load…', 'Load an audio file into this Drum Sampler', load));
    el.append(head);
    kit.sampleDrop(el, load, null);
    const row = h('div', 'params');
    const shot = toggle(p.oneShot ? 'One-shot' : 'Gate', p.oneShot, 'One-shot plays the whole sample; Gate stops it when the note ends', () => commit('Pad mode', { oneShot: !p.oneShot }));
    shot.classList.add('text');
    row.append(
      pp('Volume', 'gain', { min: -48, max: 12, step: 0.2, reset: 0, show: fmt.db }),
      pp('Pan', 'pan', { min: -1, max: 1, step: 0.01, reset: 0, show: panShow }),
      pp('Tune', 'tune', { min: -48, max: 48, step: 0.05, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} st` }),
      pp('Attack', 'amp.attack', { min: 0.1, max: 2000, step: 0.03, reset: 0.1, show: fmt.ms, log: true }),
      pp('Decay', 'amp.decay', { min: 1, max: 20000, step: 0.03, reset: 1000, show: fmt.ms, log: true }),
      pp('Sustain', 'amp.sustain', { min: 0, max: 1, step: 0.005, reset: 1, show: fmt.pct }),
      pp('Release', 'amp.release', { min: 1, max: 5000, step: 0.03, reset: 60, show: fmt.ms, log: true }),
      pp('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.6, show: fmt.pct }),
      shot,
    );
    el.append(row);
    return el;
  }

  return {
    card: (t, r, ck) => (r.kind === 'drumRack' ? drumRack(t, r, ck) : zonedRack(t, r, ck)),
    drumSampler,
  };
}
