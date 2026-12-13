// The device panel along the bottom, like Ableton's detail view: the selected track's EQ,
// compressor and sends (with the selected audio clip's warp settings first), or a return track's
// chain (its reverb or delay, and any other device or plug-in) when a return is selected.
// Every value is a number box you drag (knob.js): it sounds while you drag, and letting go makes
// one undo step. Shift+Tab shows or hides the panel.

import { knob, dbText, panText } from './knob.js';
import { eachDoc } from './docs.js';
import { fillChoices } from './lazyselect.js';
import { eqDb, freqAt, xOfFreq, filterDb, lfoAt, bandsAt } from './eqcurve.js';
import * as L from '../../../core/lite.js';
import * as DS from '../../../core/drumsynth.js';
import * as M from '../../../core/model.js';
import { midiFxCards } from './midifx-ui.js';
import { builtinFrame, userFrame, framesIn, BUILTIN_FRAMES } from './wavetables.js';
import { soundCards, synthCards } from './devices2.js';
import { audioCategory, buildPopover } from './addmenu.js';
import { installSplitter } from './splitter.js';
import { installFullTitles } from './fulltitle.js';
import { rackCards } from './racks-ui.js';
import { macroPanel } from './macros-ui.js';
import { soundCards3 } from './devices3.js';
import { soundCards4, instrumentCards4, withUserIr, mapLister } from './devices4.js';
import { granulatorCards } from './granular-cards.js';
import { drumSynthCards } from './drumsynth-ui.js';
import { tensionCard } from './devices-tension.js';
import { audioHits, createGroovePanel, fillGrooveSelect } from './groovepool.js';
import { splitStrip } from './racks-split-ui.js';
import { araLanes } from './ara.js';
import { cardMeters } from './cpumeter.js';
import { openContextual, chainEndTarget } from './contextual.js';
import { swapButtons } from './swap.js';
import { desktopReason } from './desktop-only.js';
import { sandboxMode, runsInApp, isStable, LATE_SHOWN, lateText } from './sandbox-mode.js';

const hz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(f >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const pct = (v) => `${Math.round(v * 100)}%`;
const sendText = (g) => (g <= 0 ? '-inf' : dbText(L.toDb(g)));

const WARP_NAMES = { beats: 'Beats', tones: 'Tones', complex: 'Complex', repitch: 'Re-Pitch', complexpro: 'Complex Pro', texture: 'Texture' };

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
  // The panel's splitter (remembered height) and whole names on hover for cut-short labels.
  if (typeof document !== 'undefined' && root?.ownerDocument === document) { installSplitter(document); installFullTitles(document); }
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
    const c = autoCtx;
    if (c && opts.field) { k.dataset.field = opts.field; k.dataset.dev = c.id; }
    const a = c?.auto && opts.field && L.kindParams(c.kind).some((p) => p.field === opts.field) ? { key: L.devKey(c.id, opts.field) } : null;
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
  let instScroll = null; // the instrument list's track and choice, and how far it was scrolled
  let pluginsUnfolded = false; // the browser build's folded Plug-ins card, unfolded
  // Sandboxed plug-ins whose window didn't open in their sandbox: `${lane}:${slot}` → why. Its
  // card offers to run it in the app (one undo step), and its window opens once it has loaded.
  const windowFailed = new Map();
  let openOnLoad = null;
  engine.onEditorFailed = (m) => { windowFailed.set(`${m.track}:${m.slot}`, m.message); render(); };
  // Sandboxed plug-ins that came late (M26, the engine's status): `${lane}:${slot}` → [late,
  // blocks], for those at LATE_SHOWN or more and not crashed, on the lanes in `lanes`.
  function lateRows(lanes) {
    const out = new Map();
    for (const [lane, slot, late, blocks] of engine.pluginLate || []) {
      const key = `${lane}:${slot}`;
      if (late >= LATE_SHOWN && lanes.has(lane) && !song.pluginCrashed?.has(key)) out.set(key, [late, blocks]);
    }
    return out;
  }
  let lateLanes = new Set(); // the lanes whose Plug-ins card is shown
  let lateShown = null; // the late plug-ins rendered (their keys), so a new one renders the panel
  // The late plug-ins the last render drew from (keys), read when it ran: a status that comes
  // between the render and the next frame differs from it, and so renders the panel again.
  let lateRendered = new Set();

  // The plug-ins a track holds, one row per slot; the open one shows its parameters as knobs.
  function pluginsDevice(t) {
    const native = !!engine.native;
    lateLanes.add(t.lane);
    const late = native ? lateRows(new Set([t.lane])) : new Map();
    for (const key of late.keys()) lateRendered.add(key);
    // The browser build with no plug-ins in the song: folded to one line, as Live folds a device.
    if (!native && !t.plugins.length && !pluginsUnfolded) {
      const f = h('button', 'device plugins folded');
      f.append(h('span', 'dev-title', 'Plug-ins'));
      f.title = 'VST3 plug-ins work in Ripple Workspace for Windows. Click to unfold';
      f.onclick = () => { pluginsUnfolded = true; render(); };
      return f;
    }
    const d = device('Plug-ins', 'plugins');
    if (!native && !t.plugins.length) {
      const fold = h('button', 'dev-btn plug-fold', '‹');
      fold.title = 'Fold';
      fold.onclick = () => { pluginsUnfolded = false; render(); };
      d.firstChild.append(fold);
    }
    if (!native) {
      d.append(h('small', 'dev-note', t.plugins.length ? 'Plug-ins play in the desktop app; they stay in the song here.' : 'VST3 plug-ins work in Ripple Workspace for Windows.'));
    }
    const slots = [...(t.instrument ? [-1] : []), ...Array.from({ length: L.INSERTS }, (_, i) => i)];
    const list = h('div', 'plug-slots');
    // ARA (ara.js): the slot whose plug-in plays this track's clips.
    const ara = araLanes([t], song.pluginAra).get(t.lane);
    for (const slot of slots) {
      const p = t.plugins.find((x) => x.slot === slot);
      const key = `${t.lane}:${slot}`;
      const row = h('div', `plug-slot${open === key ? ' open' : ''}`);
      row.dataset.slot = slot;
      const label = h('span', 'plug-name', p ? p.name : slot === -1 ? `Instrument: ${(t.instrumentKind !== 'synth' && L.INSTRUMENTS[t.instrumentKind]?.name) || 'built-in synth'}` : 'Empty');
      const err = song.pluginErrors?.get(key);
      if (p) label.title = p.name;
      if (err) { label.classList.add('error'); label.title = err; }
      const crashed = p && song.pluginCrashed?.has(key);
      if (crashed) { row.classList.add('crashed'); label.title = `${p.name} crashed and is bypassed; the song plays on`; }
      row.append(h('small', null, slot === -1 ? 'Inst' : String(slot + 1)), label);
      if (p && song.pluginAra?.has(key)) {
        const plays = ara?.slot === slot;
        const badge = h('span', `plug-ara${plays ? ' plays' : ''}`, 'ARA');
        badge.title = plays
          ? `${p.name} plays this track's clips (ARA): edit them in its window; the edits are saved with the song. Session clips and the input pass through it`
          : `${p.name} speaks ARA, but ${t.plugins.find((x) => x.slot === ara?.slot)?.name || 'an earlier plug-in'} plays this track's clips`;
        row.append(badge);
      }
      // Crashed: a card under the slot says so and offers Restart (its last settings).
      let card = null;
      if (crashed) {
        card = h('div', 'plug-crash');
        card.dataset.slot = slot;
        card.append(h('span', null, `${p.name} crashed. It is bypassed; the song plays on.`));
        const re = h('button', 'dev-btn plug-restart', 'Restart');
        re.title = `Load ${p.name} again, with its last settings`;
        re.onclick = (e) => { e.stopPropagation(); song.reloadPlugin(t.lane, slot); };
        card.append(re);
      }
      // Its own opt-out of the sandbox (ARA plug-ins always run in the app). M26: with "plug-ins
      // marked stable run in the app" on, the mark instead (for this plug-in in every song).
      const stableMode = p && native && sandboxMode() === 'stable' && !p.inApp;
      if (stableMode && !song.pluginAra?.has(key)) {
        const on = isStable(p);
        const st = h('button', `dev-btn plug-stable${on ? ' on' : ''}`, 'Stable');
        st.title = on
          ? `${p.name} is marked stable: it runs in the app on this computer, in every song. Click to sandbox it again`
          : `Mark ${p.name} stable: it runs in the app on this computer, in every song (no sandbox cost; a crash can close the app)`;
        st.onclick = (e) => { e.stopPropagation(); song.setPluginStable?.(p, !on); };
        row.append(st);
      } else if (p && native && !song.pluginAra?.has(key)) {
        const app = h('button', `dev-btn plug-inapp${p.inApp ? ' on' : ''}`, 'In app');
        app.title = p.inApp
          ? `${p.name} runs in the app: its own window opens, but a crash can close the app. Click to sandbox it`
          : `${p.name} runs in a sandbox: a crash only bypasses it. Click to run it in the app (for its own window)`;
        app.onclick = async (e) => {
          e.stopPropagation();
          await song.keepPluginStates?.();
          song.command(p.inApp ? 'Sandbox plug-in' : 'Run plug-in in the app', { cmd: 'setPlugin', lane: t.lane, slot, plugin: { ...p, inApp: !p.inApp } });
        };
        row.append(app);
      }
      // M26: late often (its sandbox can't keep up): how often, and a way into the app.
      if (p && !card && late.has(key) && !runsInApp(p)) {
        const [n, of] = late.get(key);
        card = h('div', 'plug-crash plug-late');
        card.dataset.slot = slot;
        card.dataset.key = key;
        card.title = `${p.name}'s sandbox didn't answer in time for ${n} of ${of} blocks. Each was filled in from its own last sound, so it is rarely heard. In the app it costs nothing to reach`;
        card.append(h('span', null, lateText(n, of)));
        const stable = sandboxMode() === 'stable';
        const go = h('button', 'dev-btn plug-late-go', stable ? 'Mark stable' : 'Run in the app');
        go.title = stable
          ? `Run ${p.name} in the app on this computer, in every song (a crash can then close the app)`
          : `Run ${p.name} in the app in this song (a crash can then close the app)`;
        go.onclick = async (e) => {
          e.stopPropagation();
          if (stable) return song.setPluginStable?.(p, true);
          await song.keepPluginStates?.();
          song.command('Run plug-in in the app', { cmd: 'setPlugin', lane: t.lane, slot, plugin: { ...p, inApp: true } });
        };
        card.append(go);
      }
      if (p) {
        label.onclick = (e) => { e.stopPropagation(); open = open === key ? null : key; render(); };
        if (song.pluginEditors?.has(key)) {
          // Sandboxed or not: a sandboxed plug-in's window opens in its sandbox.
          const ed = h('button', 'dev-btn plug-edit', 'Edit');
          ed.title = `Open ${p.name}'s window`;
          ed.onclick = (e) => { e.stopPropagation(); windowFailed.delete(key); engine.editor(t.lane, slot); };
          row.append(ed);
          if (openOnLoad === key && p.inApp) { openOnLoad = null; engine.editor(t.lane, slot); }
        }
        if (windowFailed.has(key) && !p.inApp && !card) {
          card = h('div', 'plug-crash plug-nowindow');
          card.dataset.slot = slot;
          card.title = windowFailed.get(key);
          card.append(h('span', null, 'No window in its sandbox.'));
          const run = h('button', 'dev-btn plug-runapp', 'Run in the app');
          run.title = 'Run it in the app to show its window (a crash can then close the app)';
          run.onclick = async (e) => {
            e.stopPropagation();
            windowFailed.delete(key);
            openOnLoad = key;
            song.pluginEditors?.delete(key); // until the plug-in, loaded in the app, says so
            await song.keepPluginStates?.();
            song.command('Run plug-in in the app', { cmd: 'setPlugin', lane: t.lane, slot, plugin: { ...p, inApp: true } });
          };
          card.append(run);
        }
        const x = h('button', 'dev-btn plug-remove', '×');
        x.title = `Remove ${p.name}`;
        x.onclick = (e) => { e.stopPropagation(); if (open === key) open = null; params.delete(key); song.command('Remove plug-in', { cmd: 'setPlugin', lane: t.lane, slot, plugin: null }); };
        row.append(x);
      } else if (native) {
        const add = h('button', 'dev-btn plug-add', '+');
        add.title = slot === -1 ? 'Play this track with a VST3 instrument' : 'Add a VST3 effect';
        add.onclick = (e) => { e.stopPropagation(); picking = picking === key ? null : key; render(); };
        row.append(add);
      }
      list.append(row);
      if (card) list.append(card);
      const extra = p ? plugBuses(t, slot, p) : null;
      if (extra) list.append(extra);
      if (picking === key) list.append(picker(t, slot));
    }
    // Slots on the left, the open plug-in's parameters beside them.
    const body = h('div', 'plug-body');
    body.append(list);
    if (open && open.startsWith(`${t.lane}:`) && native) body.append(paramKnobs(t, Number(open.split(':')[1])));
    d.append(body);
    return d;
  }

  // W1: under a plug-in's row, its sidechain input's key (an effect's, as a compressor's
  // sidechain; the tracks it hears are kept on its entry in devices[]) or the tracks its extra
  // outputs play on (an instrument's: each track picks one in its Audio From, as in Live).
  function plugBuses(t, slot, p) {
    const buses = song.pluginBuses?.get(`${t.lane}:${slot}`);
    if (slot >= 0) {
      const d = t.devices.find((x) => x.kind === 'plugin' && x.slot === slot);
      if (!d || t.master || t.ret || (!buses?.key && !d.sidechain?.from?.length)) return null;
      const row = h('div', 'plug-key');
      row.dataset.slot = slot;
      row.title = `${p.name}'s sidechain input (${buses?.key || 'sidechain'}): the tracks it hears there, summed`;
      row.append(sidechainSelect(t, d, false, 'None'));
      return row;
    }
    if (!buses?.outs?.length) return null;
    const row = h('div', 'plug-outs');
    row.dataset.slot = slot;
    row.title = `${p.name}'s other outputs: an audio track plays one when its Audio From picks this track and the output (in the mixer)`;
    buses.outs.forEach((o, k) => {
      const takers = ui.tracks.filter((x) => x.input?.from === t.lane && x.input?.out === k).map((x) => `${x.lane + 1} ${x.name}`);
      const line = h('small', 'plug-out', `Out ${o.label}${o.name ? ` ${o.name}` : ''}: ${takers.length ? takers.join(', ') : 'not used'}`);
      line.dataset.out = k;
      row.append(line);
    });
    return row;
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
        song.command('Add plug-in', { cmd: 'setPlugin', lane: t.lane, slot, plugin: { path: p.path, cid: p.cid, name: p.name, instrument: p.instrument } });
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
      // A rack's macro can map it (Map, then this knob).
      const entry = L.allPlugins(t.devices).find((x) => x.slot === slot);
      if (entry) { el.querySelector('.knob').dataset.dev = entry.id; el.querySelector('.knob').dataset.field = `param:${q.id}`; }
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
      if (p?.names?.[q.id] !== q.name) song.command('Automate plug-in parameter', { cmd: 'nameParam', lane: t.lane, slot, param: q.id, name: q.name, value: q.value });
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
    const d = device('Clip', 'clip', c.warp.on, () => song.command(c.warp.on ? 'Warp off' : 'Warp on', { cmd: 'setWarp', id: c.id, changes: { on: !c.warp.on } }));
    d.title = `${c.name}: warp ${c.warp.on ? 'on' : 'off'} (Ctrl+Alt+W)`;
    d.append(h('div', 'dev-clip-name', c.name));
    const row = h('div', 'params');
    row.append(param('Tempo', {
      get: () => c.warp.bpm, set: () => {}, commit: (v) => song.command('Clip tempo', { cmd: 'setWarp', id: c.id, changes: { bpm: Math.round(v * 100) / 100 } }),
      min: 20, max: 999, step: 0.5, reset: song.tempo().bpm, show: (v) => `${v.toFixed(2)} bpm`,
    }));
    const detect = h('button', 'dev-btn', 'Detect');
    detect.title = 'Find the clip’s tempo from its beat and warp it';
    detect.onclick = async (e) => {
      e.stopPropagation();
      detect.disabled = true;
      detect.textContent = '…';
      const bpm = await song.detectTempo(c);
      if (bpm) song.command('Detect tempo', { cmd: 'setWarp', id: c.id, changes: { on: true, bpm } });
      else { detect.textContent = 'No beat'; detect.disabled = false; }
    };
    const follow = h('button', 'dev-btn', 'Song tempo');
    follow.title = 'Set the song’s tempo to this clip’s';
    follow.onclick = (e) => { e.stopPropagation(); song.command('Tempo from clip', [{ cmd: 'setWarp', id: c.id, changes: { on: true } }, { cmd: 'setTempo', changes: { bpm: c.warp.bpm } }]); };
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
    mb.title = 'Warp mode: Beats (drums, loops), Tones (one voice), Complex (whole mixes), Re-Pitch (like a tape), Complex Pro (keeps voices\' formants when transposed), Texture (grains: pads, noise, textures). Click for the next';
    mb.onclick = (e) => {
      e.stopPropagation();
      const next = L.WARP_MODES[(L.WARP_MODES.indexOf(mode) + 1) % L.WARP_MODES.length];
      song.command('Warp mode', { cmd: 'setWarp', id: c.id, changes: { mode: next } });
    };
    modeBox.append(mb);
    row.append(modeBox);
    if (mode === 'beats') {
      row.append(param('Envelope', {
        get: () => c.warp.envelope ?? 100, set: () => {}, commit: (v) => song.command('Transient envelope', { cmd: 'setWarp', id: c.id, changes: { envelope: Math.round(v) } }),
        min: 0, max: 100, step: 1, reset: 100, show: (v) => `${Math.round(v)}`,
      }));
    }
    // Transpose (Beats, Complex, Complex Pro: the engine shifts the pitch as it plays) and, in
    // Complex Pro, how much of the voice's formants stay where they were.
    if (mode === 'texture') {
      // Grain size (stretch.rs texture_grain: 10 ms at 0, 250 ms at 100) and flux (scatter).
      const gs = param('Grain', {
        get: () => c.warp.grain ?? 40, set: () => {}, commit: (v) => song.command('Grain size', { cmd: 'setWarp', id: c.id, changes: { grain: Math.round(v) } }),
        min: 0, max: 100, step: 1, reset: 40, show: (v) => `${Math.round(10 * 25 ** (v / 100))} ms`,
      });
      gs.dataset.warpGrain = '';
      gs.title = 'Grain size: short grains keep detail, long ones smear into a cloud';
      const fl = param('Flux', {
        get: () => c.warp.flux ?? 0, set: () => {}, commit: (v) => song.command('Flux', { cmd: 'setWarp', id: c.id, changes: { flux: Math.round(v) } }),
        min: 0, max: 100, step: 1, reset: 0, show: (v) => `${Math.round(v)}%`,
      });
      fl.dataset.warpFlux = '';
      fl.title = 'Flux: how far each grain is scattered at random';
      row.append(gs, fl);
    }
    if (mode === 'beats' || mode === 'complex' || mode === 'complexpro' || mode === 'texture') {
      const tp = param('Transpose', {
        get: () => c.warp.transpose || 0, set: () => {}, commit: (v) => song.command('Clip transpose', { cmd: 'setWarp', id: c.id, changes: { transpose: Math.round(v) } }),
        min: -48, max: 48, step: 1, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v)} st`,
      });
      tp.dataset.warpTranspose = '';
      row.append(tp);
    }
    if (mode === 'complexpro') {
      row.append(param('Formants', {
        get: () => c.warp.formants ?? 100, set: () => {}, commit: (v) => song.command('Formants', { cmd: 'setWarp', id: c.id, changes: { formants: Math.round(v) } }),
        min: 0, max: 100, step: 1, reset: 100, show: (v) => `${Math.round(v)}%`,
      }));
    }
    const n = c.warp.markers?.length || 0;
    const clear = h('button', 'dev-btn', n ? `Clear ${n} marker${n > 1 ? 's' : ''}` : 'No markers');
    clear.title = 'Warp markers: double-click the waveform (or a transient) to add one, drag its handle to stretch, Delete to remove; Alt+I adds one at the playhead';
    clear.disabled = !n;
    clear.onclick = (e) => { e.stopPropagation(); song.command('Clear warp markers', { cmd: 'setWarp', id: c.id, changes: { markers: [] } }); };
    const more = h('div', 'dev-buttons');
    more.append(clear);
    row.append(more);
    d.append(row);
    d.append(clipGroove(c));
    return d;
  }

  // Its groove (Live's groove pool on audio: it moves the clip's transients by its warping, so
  // only while warp is on), Commit (warp markers where the groove plays them) and the pool.
  function clipGroove(c) {
    const row = h('div', 'params dev-groove');
    const box = h('label', 'param');
    box.append(h('small', null, 'Groove'));
    const sel = document.createElement('select');
    sel.className = 'dev-groove-select';
    fillGrooveSelect(sel, song.room?.groove, c.groove || '');
    sel.title = c.warp.on ? 'Groove: from the groove pool, moving this clip\'s transients as it plays' : 'Groove: applies while warp is on';
    sel.onclick = (e) => e.stopPropagation();
    sel.onchange = () => song.command(sel.value ? 'Groove' : 'No groove', { cmd: 'setClipGroove', id: c.id, groove: sel.value });
    box.append(sel);
    const commit = h('button', 'dev-btn', 'Commit');
    commit.title = 'Write the groove into warp markers at the transients and take it off the clip';
    commit.disabled = !c.groove || !c.warp.on;
    commit.onclick = async (e) => {
      e.stopPropagation();
      const { hits } = await audioHits(song, c.media);
      song.command('Commit groove', { cmd: 'commitGroove', id: c.id, hits });
    };
    const poolBtn = h('button', 'dev-btn', 'Pool');
    poolBtn.title = 'The groove pool: Global Amount, the groove\'s Base, Quantize, Timing, Random and Velocity; Extract, Import, Export';
    const panel = createGroovePanel({ song, clip: () => song.audioClips().find((x) => x.id === c.id) || null, run: (label, cmd) => song.command(label, cmd) });
    panel.root.classList.add('dev-groove-pool');
    panel.root.hidden = !ui.groovePool;
    panel.root.onclick = (e) => e.stopPropagation();
    panel.root.addEventListener('pointerdown', (e) => e.stopPropagation());
    if (!panel.root.hidden) panel.sync();
    poolBtn.onclick = (e) => { e.stopPropagation(); ui.groovePool = panel.root.hidden; panel.root.hidden = !ui.groovePool; if (ui.groovePool) panel.sync(); };
    const buttons = h('div', 'dev-buttons');
    buttons.append(commit, poolBtn);
    row.append(box, buttons, panel.root);
    return row;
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
    const reach = L.routeReach(ui.tracks);
    const groups = ui.tracks.filter((g) => g.group && g.lane !== t.lane && reach.fits(t.lane, 'output', g.lane));
    if (t.ret) { /* a return goes to the master */ } else if (groups.length || t.output != null) {
      const to = routeSelect('Audio to', [[null, 'Master'], ...groups.map((g) => [g.lane, g.name])], t.output,
        (v) => song.setTrack('Audio to', t.lane, { output: v }));
      to.classList.add('audio-to');
      name.append(to);
    }
    if (t.ret) { /* pushed above */ } else if (t.group) name.append(h('small', 'dev-note', `Group of ${ui.tracks.filter((x) => x.output === t.lane).length}`));
    else name.append(instrumentPicker(t));
    if (!t.ret) out.push(name);

    padEls = null;
    grMeter = null;
    const kit = chainKit(t);
    // The MIDI effects, before the instrument.
    if (t.instrument && !t.ret && !t.group) {
      // MIDI effects and MIDI Effect Racks, in their order.
      for (const d of t.devices.filter((x) => L.isMidiSide(x.kind))) {
        if (d.kind === 'midiRack') out.push(kit.card(d, null));
        else out.push(...midiCards(t, [d], kit, null));
      }
    }
    const top = t.instrument && !t.group ? L.topInstrument(t.devices) : null;
    if (t.instrument && !t.plugins.some((p) => p.slot === -1)) {
      if (top && L.isChainRack(top.kind)) out.push(kit.card(top, null));
      // A registered instrument (Analog, Drum Synth, Tension, ...) as its device's card:
      // right-click automates a knob.
      else if (L.isSynth3(t.instrumentKind) && top?.kind === t.instrumentKind) out.push(instrumentCard(t, top, t.lane, null, kit));
      else out.push(cardOf(t.instrumentKind)(t));
    }

    // The audio devices, in the order they run: drag a device's title to move it (into a rack's
    // chain too), Ctrl+D duplicates the one clicked, × takes it out. The plug-ins' card sits
    // where the first plug-in runs (at the end while there is none).
    const audio = t.devices.filter((d) => !L.isMidiSide(d.kind) && !L.isInstrumentKind(d.kind));
    const firstPlug = audio.find((d) => d.kind === 'plugin');
    const audioAt = out.length;
    for (const d of audio) {
      if (d.kind === 'plugin') {
        if (d !== firstPlug) continue;
        const el = pluginsDevice(t);
        el.dataset.device = d.id;
        el.dataset.kind = 'plugin';
        kit.controls(el, d, null);
        out.push(el);
      } else out.push(kit.card(d, null));
    }
    if (!firstPlug) out.splice(audioAt, 0, pluginsDevice(t));
    out.push(addDeviceButton(t, null));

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
    fillChoices(sel, choices, (v) => v === value);
    sel.onpointerdown = (e) => e.stopPropagation();
    sel.onkeydown = (e) => e.stopPropagation();
    sel.onchange = () => { onChange(choices[Number(sel.value)][0]); sel.blur(); };
    box.append(sel);
    return box;
  }

  // A compressor's, gate's or Vocoder's own sidechain (its `sidechain` in devices[]): up to
  // L.KEY_SOURCES tracks it listens to, summed, each picked in a select (one more appears while
  // there is room), and whether it listens before their faders. A Vocoder hears it as its
  // carrier (`carrier`: the first select's name and its empty choice).
  function sidechainSelect(t, d, carrier = false, none = null) {
    const sc = d.sidechain || { from: [], pre: false };
    const set = (from) => song.command('Sidechain', { cmd: 'setDevice', lane: t.lane, id: d.id, changes: { sidechain: { ...sc, from } } });
    const wrap = h('div', 'sc-sources' + (carrier ? ' carrier-track' : ''));
    const n = Math.min(sc.from.length + 1, L.KEY_SOURCES);
    for (let i = 0; i < n; i++) {
      const others = sc.from.filter((_, j) => j !== i);
      // One walk of the routes answers every choice (L.routeReach): a source loops when this
      // track already plays into it.
      const reach = L.routeReach(ui.tracks);
      const fits = (lane) => reach.fits(t.lane, 'sidechain', lane);
      const choices = [[null, none || (i === 0 && !carrier ? 'Itself' : 'None')], ...ui.tracks.filter((x) => x.lane !== t.lane && !others.includes(x.lane) && fits(x.lane)).map((x) => [x.lane, `${x.lane + 1} ${x.name}`])];
      const box = routeSelect(i > 0 ? 'And' : carrier ? 'Carrier track' : 'Sidechain', choices, sc.from[i] ?? null, (v) => set(v == null ? others : [...others.slice(0, i), v, ...others.slice(i)]));
      box.title = i > 0 ? 'Another track it listens to, summed with the others'
        : carrier ? 'The tracks whose sound this Vocoder shapes (each Vocoder picks its own)' : 'What it listens to: its own sound, or other tracks’ (ducking under a kick, say)';
      wrap.append(box);
    }
    if (sc.from.length) {
      // Where it listens on those tracks: after their faders (the default), or before the fader
      // and mute, so a muted "ghost" track can still key it.
      const pre = h('button', 'toggle sc-pre' + (sc.pre ? ' on' : ''), 'Pre');
      pre.title = 'Listen before those tracks’ faders and mutes (a muted ghost kick still ducks)';
      pre.onpointerdown = (e) => e.stopPropagation();
      pre.onclick = () => song.command('Sidechain', { cmd: 'setDevice', lane: t.lane, id: d.id, changes: { sidechain: { ...sc, pre: !sc.pre } } });
      wrap.append(pre);
    }
    return wrap;
  }

  // Saves the device's (or instrument's) settings as a preset in the browser (browser.js).
  function saveButton(kind, lane, id = null) {
    const b = h('button', 'dev-btn dev-save', 'Save');
    b.title = 'Save these settings as a preset (in the browser, Ctrl+Alt+B)';
    b.onpointerdown = (e) => e.stopPropagation();
    b.onclick = (e) => { e.stopPropagation(); window.dispatchEvent(new CustomEvent('ripple:save-preset', { detail: { kind, lane, id } })); };
    return b;
  }

  // ---- The chain's devices (core/lite.js devices[]) ----

  // What builds and edits one owner's devices: card(d, into) a device's card (a rack's with its
  // chains), controls(el, d, into) its head's drag, save and remove, live/commit a setting of
  // one device by id, withAuto(d, fn) builds fn's knobs as d's (automation, MIDI mapping).
  function chainKit(t) {
    // Tracks', returns' and the master's devices are automated alike (by instance).
    const auto = true;
    const with_ = (devices) => song.withMidiFx({ ...t, devices });
    const sound = (devices) => (t.master ? engine.devices(L.MASTER_LANE, devices) : engine.fx(t.lane, with_(devices)));
    const kit = {
      live: (id, k, v) => sound(L.mapDevices(t.devices, (d) => (d.id === id ? { ...d, [k]: v } : d))),
      commit: (label, id, k, v) => song.command(label, { cmd: 'setDevice', lane: t.lane, id, changes: { [k]: v } }),
      withAuto: (d, fn) => { const was = autoCtx; autoCtx = { track: t, id: d.id, kind: d.kind, auto }; try { return fn(); } finally { autoCtx = was; } },
      controls: (el, d, into) => chainControls(t, el, d, into),
      card: (d, into) => {
        const lv = (k, v) => kit.live(d.id, k, v), cm = (label, k, v) => kit.commit(label, d.id, k, v);
        if (L.isPlainInstrument(d.kind)) return instrumentCard(t, d, t.lane, into, kit);
        if (d.kind === 'plugin') return pluginCard(t, d, into, kit);
        const el = d.kind === 'rack' ? rackCard(t, d, kit) : L.isChainRack(d.kind) ? racksUi().card(t, d, kit) : kit.withAuto(d, () => {
          switch (d.kind) {
            case 'eq': return eqDevice(d, t.color, lv, cm);
            case 'comp': {
              const comp = compDevice('Compressor', d, lv, cm);
              grMeter ||= comp.gr;
              if (!t.master && !t.ret) comp.el.querySelector('.params').append(sidechainSelect(t, d));
              return comp.el;
            }
            case 'saturator': return saturatorDevice(d, lv, cm);
            case 'gate': {
              const el = gateDevice(d, lv, cm);
              if (!t.master && !t.ret) el.querySelector('.params').append(sidechainSelect(t, d));
              return el;
            }
            case 'utility': return utilityDevice(d, lv, cm);
            default: return EFFECT_CARDS[d.kind] ? EFFECT_CARDS[d.kind](d, lv, cm, t) : genericCard(d, lv, cm);
          }
        });
        const title = el.querySelector('.dev-head .dev-title');
        if (title && !L.isRackKind(d.kind)) title.textContent = L.deviceName(d);
        el.dataset.device = d.id;
        el.dataset.kind = d.kind;
        kit.controls(el, d, into);
        return el;
      },
    };
    return kit;
  }

  // A built-in instrument as a device: the track's own (its card as before) or one in an
  // Instrument or Drum Rack's chain (the same card on a proxy of the track that edits that
  // device and sounds on the chain's engine lane).
  function instrumentCard(t, d, lane, into, kit) {
    let el;
    if (d.kind === 'drumSampler') el = racksUi().drumSampler(t, d, lane);
    else {
      const inst = L.INSTRUMENTS[d.kind];
      const settings = inst.of(d);
      const field = inst.field;
      const p = into ? { ...t, __dev: d.id, engineLane: lane, instrumentKind: d.kind, [field]: settings, instrument: d.kind === 'synth' ? settings : t.instrument } : t;
      // Built as the device's knobs (M19): right-click automates a parameter, a rack's macro
      // maps it, a controller learns it.
      const build = () => cardOf(d.kind)(p);
      el = kit?.withAuto ? kit.withAuto(d, build) : build();
    }
    el.dataset.device = d.id;
    el.dataset.kind = d.kind;
    if (into) kit.controls(el, d, into);
    return el;
  }

  // A plug-in in a rack's chain: its name, and its parameters (a macro can map them).
  function pluginCard(t, d, into, kit) {
    const p = t.plugins.find((x) => x.slot === d.slot);
    const el = device(p?.name || `Plug-in ${d.slot + 1}`, 'plugin-entry');
    el.dataset.device = d.id;
    el.dataset.kind = 'plugin';
    el.dataset.slot = d.slot;
    if (engine.native && p) el.append(paramKnobs(t, d.slot));
    else el.append(h('small', 'dev-note', engine.native ? 'Empty slot' : 'Plug-ins play in the desktop app; they stay in the song here.'));
    kit.controls(el, d, into);
    return el;
  }

  // MIDI effects' cards for `devices` (the top's, or a MIDI Effect Rack chain's).
  function midiCards(t, devices, kit, into) {
    // A MIDI effect in a module of its own (core/devices/) brings its own card.
    const own = (x) => EFFECT_CARDS[x.kind] && ((lv, cm) => EFFECT_CARDS[x.kind](x, lv, cm, t));
    return midiFxCards({ ...t, devices }, { h, param, device, toggle, withAuto: kit.withAuto, controls: (el, d) => kit.controls(el, d, into), own }, kit.live, kit.commit);
  }

  let racks = null;
  const racksUi = () => (racks ||= rackCards({
    h, device, param, toggle, change, engine, song, ui, root, render, addDeviceButton, instrumentCard, midiCards, pluginCard,
    sampleDrop, loadButton, holdNote, waveform, saveButton, setPadEls: (els) => { padEls = els; },
    mapping: { get: () => mapping, set: (v) => { mapping = v; } }, fmt: { db, pct, ms },
  }));

  // A kind without a card of its own (one just registered in core/lite.js DEVICE_KINDS): a knob
  // per parameter it lists.
  function genericCard(d, live, commit) {
    const el = device(L.deviceName(d), `generic ${d.kind}`, d.on, () => commit(`${L.deviceName(d)} on/off`, 'on', !d.on));
    const row = h('div', 'params');
    for (const p of L.kindParams(d.kind)) {
      const span = p.max - p.min;
      row.append(param(p.name.replace(new RegExp(`^${L.DEVICE_KINDS[d.kind].name} `), ''), {
        get: () => d[p.field] ?? p.min, set: (v) => live(p.field, v), commit: (v) => commit(L.deviceName(d), p.field, v),
        min: p.min, max: p.max, step: span / 400, log: !!p.log, reset: d[p.field] ?? p.min, field: p.field,
        show: (v) => `${Math.abs(v) >= 100 ? Math.round(v) : v.toFixed(2)}${p.unit ? ` ${p.unit}` : ''}`,
      }));
    }
    el.append(row);
    return el;
  }

  // The device last clicked (Ctrl+D duplicates it, Delete takes it out): { lane, id }.
  root.addEventListener('pointerdown', (e) => {
    const el = e.target.closest?.('.device[data-device]');
    const lane = ui.master ? L.MASTER_LANE : ui.ret != null ? L.RETURN_LANE + ui.ret : ui.lane;
    ui.device = el && el.dataset.kind !== 'plugin' && !el.classList.contains('plugins') ? { lane, id: el.dataset.device } : null;
    root.querySelectorAll('.device.picked').forEach((x) => x.classList.remove('picked'));
    if (ui.device) el.classList.add('picked');
  }, true);
  eachDoc((doc) => doc.defaultView.addEventListener('pointerdown', (e) => { if (!root.contains(e.target)) { ui.device = null; root.querySelectorAll('.device.picked').forEach((x) => x.classList.remove('picked')); } }, true));

  // A device's place in its chain: its title drags it (along the chain, or into a rack's chain),
  // Save keeps its settings as a preset, × takes it out.
  function chainControls(t, el, d, into) {
    const head = el.querySelector('.dev-head');
    const plug = d.kind === 'plugin';
    if (!plug && !head.querySelector('.dev-save') && d.kind !== 'drumSampler') head.append(saveButton(d.kind, t.lane, d.id));
    const title = head.querySelector('.dev-title');
    title.classList.add('grab');
    // Contextual Browsing (contextual.js): a click (no drag) on the title opens the browser on
    // what fits in this device's place. Not a plug-in's, nor an instrument inside a rack.
    const topInst = L.topInstrument(t.devices)?.id === d.id;
    const browsable = !plug && !(into && L.isPlainInstrument(d.kind)) && d.kind !== 'drumSampler';
    title.title = browsable ? 'Click to browse what fits here (Contextual Browsing); drag to move this device along the chain (or into a rack’s chain)' : 'Drag to move this device along the chain (or into a rack’s chain)';
    if (browsable) title.classList.add('ctx-able');
    title.onpointerdown = (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      const x0 = e.clientX, y0 = e.clientY;
      let moved = false;
      el.classList.add('moving');
      const mark = h('div', 'chain-mark');
      let drop = null; // { list: the container, before: the device element or null (the end) }
      const place = (x, y) => {
        // The chain under the pointer (a rack's, or the top), and the gap in it nearest x.
        const under = document.elementFromPoint(x, y);
        const box = under?.closest?.('.rack-chain-devices') || root;
        // MIDI effects go into MIDI Effect Racks' chains only; plug-ins and instruments into
        // Instrument and Drum Racks' chains only; nothing into itself.
        const host = box !== root ? L.findDevice(t.devices, box.dataset.rack) : null;
        const fits = !host || (host.kind === 'midiRack' ? L.isMidiKind(d.kind) : !L.isMidiSide(d.kind) && !L.isChainRack(d.kind) && (host.kind !== 'rack' || (!plug && !L.isPlainInstrument(d.kind))));
        if (box !== root && (el.contains(box) || !fits)) { mark.remove(); drop = null; return; }
        const devs = [...box.children].filter((c) => c.matches('.device[data-device]') && L.isMidiKind(c.dataset.kind) === L.isMidiKind(d.kind));
        if (!devs.length) { drop = { box, before: null }; mark.remove(); return; }
        let best = 0, bestD = Infinity;
        devs.forEach((c, i) => {
          const r = c.getBoundingClientRect();
          for (const [gap, gx] of [[i, r.left], [i + 1, r.right]]) {
            const dist = Math.abs(x - gx);
            if (dist < bestD) { bestD = dist; best = gap; }
          }
        });
        drop = { box, before: devs[best] || null, after: devs[devs.length - 1] };
        const ref = devs[best] || devs[devs.length - 1];
        const r = ref.getBoundingClientRect(), pr = root.getBoundingClientRect();
        mark.style.left = `${(best < devs.length ? r.left - 4 : r.right + 2) - pr.left + root.scrollLeft}px`;
        if (!mark.isConnected) root.append(mark);
      };
      const win = el.ownerDocument.defaultView; // this window, or the panel's own (detach.js)
      const move = (ev) => { if (Math.abs(ev.clientX - x0) + Math.abs(ev.clientY - y0) > 4) moved = true; if (moved) place(ev.clientX, ev.clientY); };
      const up = () => {
        win.removeEventListener('pointermove', move);
        win.removeEventListener('pointerup', up);
        mark.remove();
        el.classList.remove('moving');
        if (!moved) {
          if (browsable) openContextual({ lane: t.lane, id: topInst && !into ? null : d.id, kind: d.kind, inst: topInst && !into, name: L.deviceName(d) });
          return;
        }
        if (!drop || drop.before === el) return;
        const target = drop.box === root ? null : { rack: drop.box.dataset.rack, chain: Number(drop.box.dataset.chain) };
        const list = target ? L.subChains(L.findDevice(t.devices, target.rack))[target.chain].devices : t.devices;
        let index = drop.before ? list.findIndex((x) => x.id === drop.before.dataset.device) : drop.after ? list.findIndex((x) => x.id === drop.after.dataset.device) + 1 : list.length;
        const from = list.findIndex((x) => x.id === d.id);
        if (from >= 0 && from < index) index--;
        if (from === index && (target?.rack ?? null) === (into?.rack ?? null) && (target?.chain ?? 0) === (into?.chain ?? 0)) return;
        song.command('Move device', { cmd: 'placeDevice', lane: t.lane, id: d.id, index, into: target });
      };
      win.addEventListener('pointermove', move);
      win.addEventListener('pointerup', up);
    };
    if (!plug && L.topInstrument(t.devices)?.id !== d.id) {
      const x = h('button', 'dev-btn dev-remove', '×');
      x.title = `Remove the ${L.deviceName(d).toLowerCase()} from this ${t.master ? 'master' : t.ret ? 'return' : 'track'}`;
      x.onclick = (e) => { e.stopPropagation(); song.command('Remove device', { cmd: 'deleteDevice', lane: t.lane, id: d.id }); };
      head.append(x);
    }
  }

  // The browser on what fits at the end of `t`'s chain (contextual.js), from the "+" or a
  // double-click on the empty space after the chain.
  const browseEnd = (t) => { const x = chainEndTarget(t, t.lane); if (x) openContextual(x); };
  function chainEnd(t) {
    const s = h('div', 'spacer');
    if (t && !t.group) {
      s.title = 'Double-click to browse for what fits at the end of the chain';
      s.ondblclick = (e) => { e.stopPropagation(); browseEnd(t); };
    }
    return s;
  }

  // "+": any device, any number of times (into a rack's chain: `into`), or an Audio Effect Rack,
  // from a popover over the page that filters as you type (addmenu.js).
  let adding = null; // the "+" whose menu is open: 'top' or `${rack}:${chain}`
  let addState = { query: '', category: '' }; // kept while the panel redraws under it
  let addPop = null; // the open popover
  const closeAdd = () => {
    adding = null;
    addState = { query: '', category: '' };
    addPop?.detach();
    addPop?.element.remove();
    addPop = null;
  };
  function addDeviceButton(t, into) {
    const box = h('div', 'add-device');
    const here = into ? `${into.rack}:${into.chain}` : 'top';
    const b = h('button', 'dev-btn add-device-btn', '+');
    b.title = into ? 'Add a device to this chain' : `Add a device to this ${t.master ? 'master' : t.ret ? 'return' : 'track'}`;
    b.setAttribute('aria-haspopup', 'dialog');
    b.onclick = (e) => {
      e.stopPropagation();
      if (!into && e.altKey) { browseEnd(t); return; }
      if (adding === here) { closeAdd(); render(); return; }
      closeAdd();
      adding = here;
      render();
    };
    // Contextual Browsing into the chain's end (right-click or Alt-click the "+").
    if (!into) {
      b.title += '; right-click or Alt-click to browse for what fits at the end';
      b.oncontextmenu = (e) => { e.preventDefault(); e.stopPropagation(); browseEnd(t); };
    }
    box.append(b);
    if (adding !== here) return box;
    b.classList.add('on');
    b.setAttribute('aria-expanded', 'true');
    const entries = [];
    const add = (kind, name, data, category) => {
      // In the browser build, what needs the desktop app is greyed, with the reason
      // (desktop-only.js); it can still be added, for a song played there later.
      const why = desktopReason(kind, engine.native);
      entries.push({ key: kind, name, data, category, why, pick: () => song.command(`Add ${name}`, { cmd: 'insertDevice', lane: t.lane, kind, into }) });
    };
    const host = into ? L.findDevice(t.devices, into.rack) : null;
    const chain = host ? L.subChains(host)[into.chain] : null;
    if (host?.kind === 'midiRack') {
      for (const k of L.MIDI_KINDS) add(k, L.DEVICE_KINDS[k].name, { addMidi: k }, 'MIDI effects');
    } else {
      // An Instrument or Drum Rack's chain takes an instrument first (a return takes none).
      const isReturn = host?.kind === 'drumRack' && into.chain >= host.chains.length;
      if (host && L.isChainRack(host.kind) && !isReturn && !L.chainInstrument(chain)) {
        for (const k of L.INSTRUMENT_DEVICES) if (k !== 'drumSampler' || host.kind === 'drumRack') add(k, L.DEVICE_KINDS[k].name, { addInst: k }, 'Instruments');
      }
      for (const k of L.AUDIO_KINDS) add(k, L.DEVICE_KINDS[k].name, { add: k }, audioCategory(k));
      add('rack', 'Audio Effect Rack', { add: 'rack' }, audioCategory('rack'));
      // The track's plug-ins can go into an Instrument or Drum Rack's chain (a macro can then move them).
      if (host && L.isChainRack(host.kind)) {
        for (const p of L.allPlugins(t.devices)) {
          if (L.placeOf(t.devices, p.id)?.rack != null) continue;
          const name = t.plugins.find((x) => x.slot === p.slot)?.name || `Plug-in ${p.slot + 1}`;
          entries.push({ key: `plug:${p.slot}`, name, data: { addPlug: p.slot }, category: 'Plug-ins', recent: false, pick: () => song.command('Move plug-in', { cmd: 'placeDevice', lane: t.lane, id: p.id, index: chain.devices.length, into }) });
        }
      }
    }
    // An instrument track takes MIDI effects too (they go before its instrument).
    if (!into && t.instrument && !t.ret && !t.group && !t.master) {
      for (const k of L.MIDI_KINDS) add(k, L.DEVICE_KINDS[k].name, { addMidi: k }, 'MIDI effects');
      add('midiRack', 'MIDI Effect Rack', { addMidi: 'midiRack' }, 'MIDI effects');
    }
    addPop?.detach();
    addPop = buildPopover({ h, entries, state: addState, anchor: b, close: () => { b.classList.remove('on'); b.removeAttribute('aria-expanded'); closeAdd(); } });
    box.append(addPop.element);
    const pop = addPop;
    // Placed and focused once the panel is in the page.
    queueMicrotask(() => {
      if (addPop !== pop) return;
      if (pop.element.isConnected) pop.attach();
      else closeAdd();
    });
    return box;
  }

  // An Audio Effect Rack: its chains side by side in parallel (each with volume, pan, mute, solo
  // and its own devices), summed; up to 32 macros, each moving any parameters inside between a
  // min and a max on a curve (Map: click the macro's Map, then the knobs it should move).
  let mapping = null; // { lane, rack, macro } while a macro's Map is on
  function rackCard(t, r, kit) {
    const el = device(r.name, 'rack', r.on, () => song.command('Rack on/off', { cmd: 'setDevice', lane: t.lane, id: r.id, changes: { on: !r.on } }));
    // Macros (macros-ui.js): up to 32, reordered by dragging, with curves and modulation.
    el.append(macroPanel({ h, param, command: song.command.bind(song) }, kit, { get: () => mapping, set: (v) => { mapping = v; } }, t, r, { render }));
    // Its layout: parallel chains, or a Multiband or Mid-Side Rack (a band a chain).
    el.append(splitStrip({ h, param, command: song.command.bind(song), kit }, t, r));
    const fed = r.split ? L.splitBranches(r.split) : L.RACK_CHAINS;
    // Chains, side by side.
    const chains = h('div', 'rack-chains');
    r.chains.forEach((c, ci) => {
      const row = h('div', `rack-chain${ci >= fed ? ' unfed' : ''}`);
      row.dataset.chain = ci;
      if (ci >= fed) row.title = 'The split has no band for this chain: it is silent until it has';
      const head = h('div', 'rack-chain-head');
      const set = (changes) => song.command('Rack chain', { cmd: 'setRackChain', lane: t.lane, rack: r.id, index: ci, changes });
      const chainsWith = (changes) => r.chains.map((x, j) => (j === ci ? { ...x, ...changes } : x));
      head.append(h('span', 'rack-chain-name', c.name));
      head.append(param('Vol', {
        get: () => L.toDb(Math.max(1e-4, c.volume)), set: (v) => kit.live(r.id, 'chains', chainsWith({ volume: L.fromDb(v) })), commit: (v) => set({ volume: L.fromDb(v) }),
        min: -70, max: 6, step: 0.1, reset: 0, show: (v) => (v <= -70 ? '-inf' : db(v)),
      }));
      head.append(param('Pan', {
        get: () => c.pan, set: (v) => kit.live(r.id, 'chains', chainsWith({ pan: v })), commit: (v) => set({ pan: v }),
        min: -1, max: 1, step: 0.01, reset: 0, show: (v) => (Math.abs(v) < 0.005 ? 'C' : `${Math.round(Math.abs(v) * 50)}${v < 0 ? 'L' : 'R'}`),
      }));
      const mute = toggle('M', !c.mute, c.mute ? 'This chain is muted: click to hear it' : 'Mute this chain', () => set({ mute: !c.mute }));
      mute.classList.add('text', 'rack-mute');
      const solo = toggle('S', c.solo, 'Solo this chain (only soloed chains are heard)', () => set({ solo: !c.solo }));
      solo.classList.add('text', 'rack-solo');
      head.append(mute, solo);
      if (r.chains.length > 1 && !(r.split && ci < fed)) {
        const x = h('button', 'dev-btn rack-chain-remove', '×');
        x.title = `Remove ${c.name} and its devices`;
        x.onclick = (e) => { e.stopPropagation(); song.command('Remove chain', { cmd: 'removeRackChain', lane: t.lane, rack: r.id, index: ci }); };
        head.append(x);
      }
      const devs = h('div', 'rack-chain-devices');
      devs.dataset.rack = r.id;
      devs.dataset.chain = ci;
      for (const d of c.devices) devs.append(kit.card(d, { rack: r.id, chain: ci }));
      devs.append(addDeviceButton(t, { rack: r.id, chain: ci }));
      row.append(head, devs);
      chains.append(row);
    });
    if (r.chains.length < L.RACK_CHAINS && !r.split) {
      const add = h('button', 'dev-btn rack-add-chain', '+ Chain');
      add.title = 'Add a chain that runs beside the others (up to eight)';
      add.onclick = (e) => { e.stopPropagation(); song.command('Add chain', { cmd: 'addRackChain', lane: t.lane, rack: r.id }); };
      chains.append(add);
    }
    el.append(chains);
    // While mapping: a click on a knob inside maps it to the macro (again: unmaps it).
    if (mapping?.rack === r.id) {
      el.classList.add('mapping');
      chains.addEventListener('pointerdown', (e) => {
        const k = e.target.closest?.('.knob[data-field][data-dev]');
        if (!k) return;
        e.preventDefault();
        e.stopPropagation();
        const m = r.macros[mapping.macro];
        const has = m.maps.some((p) => p.device === k.dataset.dev && p.field === k.dataset.field);
        const macro = mapping.macro;
        song.command(has ? 'Unmap macro' : 'Map macro', { cmd: has ? 'unmapMacro' : 'mapMacro', lane: t.lane, rack: r.id, macro, device: k.dataset.dev, field: k.dataset.field });
      }, true);
    }
    // Parameters a macro moves show it.
    for (const [mi, m] of r.macros.entries()) {
      for (const p of m.maps) {
        const k = chains.querySelector(`.device[data-device="${CSS.escape(p.device)}"] .knob[data-field="${CSS.escape(p.field)}"]`);
        if (k) { k.classList.add('macro-mapped'); k.title = `${m.name} moves this (${p.min} to ${p.max})`; k.dataset.mappedBy = mi; }
      }
    }
    return el;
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
    cb.title = 'Curve: warm (smooth, analogue), soft (gentle, then flat), hard (clipping), tape (soft knee, keeps rising), fold (folds back past full level). Click for the next';
    cb.dataset.choice = 'curve';
    cb.onclick = (e) => { e.stopPropagation(); commit('Saturator curve', 'curve', L.CURVES[(L.CURVES.indexOf(x.curve) + 1) % L.CURVES.length]); };
    curve.append(cb);
    const hq = h('label', 'param');
    hq.append(h('small', null, 'Quality'));
    const ob = h('button', 'wave', `${x.oversample}x`);
    ob.dataset.choice = 'oversample';
    ob.title = 'Oversampling: 1x (anti-aliased), 2x or 4x the rate (cleaner highs when driven hard; a little latency, compensated). Click for the next';
    ob.onclick = (e) => { e.stopPropagation(); commit('Saturator quality', 'oversample', L.OVERSAMPLE[(L.OVERSAMPLE.indexOf(x.oversample) + 1) % L.OVERSAMPLE.length]); };
    hq.append(ob);
    row.append(
      curve,
      hq,
      sp('Drive', 'drive', { min: 0, max: 36, step: 0.1, reset: 6, show: db }),
      sp('Tone', 'tone', { min: -12, max: 12, step: 0.1, reset: 0, show: db }),
      sp('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      sp('Output', 'output', { min: -24, max: 12, step: 0.1, reset: 0, show: db }),
    );
    const body = h('div', 'plug-body');
    body.append(canvas, row);
    d.append(body);
    // The curve at this drive, levelled as the engine levels it (a -12 dB peak stays put).
    const shape = {
      warm: Math.tanh, soft: (v) => (Math.abs(v) >= 1 ? Math.sign(v) : 1.5 * (v - v ** 3 / 3)), hard: (v) => Math.max(-1, Math.min(1, v)),
      tape: (v) => (2 / Math.PI) * Math.atan((v * Math.PI) / 2), fold: (v) => Math.sin((v * Math.PI) / 2),
    };
    const draw = (s) => {
      const g = canvas.getContext('2d');
      const W = canvas.width, H = canvas.height;
      const f = shape[s.curve] || Math.tanh, drive = 10 ** (s.drive / 20);
      const makeup = 0.25 / Math.max(0.0625, Math.abs(f(0.25 * drive)));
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
      flag('DC', 'dc', 'Take out DC (a 5 Hz high-pass)'),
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

  // An instrument card edits the track's own instrument, or (a proxy track from racks-ui.js,
  // with __dev and engineLane) one in a rack's chain: changes go to that device, and what you
  // hear while dragging to the chain's engine lane.
  // (Inside a change: the Rust command runs in its step.)
  const setInst = (w, r, t, changes) => song.rust(t.__dev ? { cmd: 'setInstrumentDevice', lane: t.lane, id: t.__dev, changes } : { cmd: 'setTrackInstrument', lane: t.lane, changes });
  const laneOf = (t) => t.engineLane ?? t.lane;
  // Round two's cards (devices2.js), from this panel's pieces.
  const kit2 = () => ({ h, device, fxKit, param, scope, grid, line, sidechainSelect, xOfFreq, engine, change, saveButton, setInst, laneOf, song });
  // What a device module's card is made from (core/devices/*.js card(kit)): kit2's pieces and
  // the layout helpers every effect card uses.
  const cardKit = () => {
    const group = (title, ...els) => {
      const g = h('div', 'params');
      if (title) g.append(h('small', 'dev-group', title));
      g.append(...els.filter(Boolean));
      return g;
    };
    const buttons = (...els) => { const b = h('div', 'dev-buttons'); b.append(...els); return b; };
    // The card's body: its pictures (pic and the first group side by side), then the rest.
    const card = (d, pic, first, ...rest) => {
      const pics = h('div', 'fx-pics');
      pics.append(pic, first);
      const body = h('div', 'plug-body');
      body.append(pics, ...rest);
      d.append(body);
      return d;
    };
    const on = (s, a, b = '#5b6070') => (s.on ? a : b);
    // A modulator's Map list (devices4.js), for a module that is one (core/devices/midi-shaper.js).
    const mapList = mapLister({ h, param, song });
    // The notes a device follows (Auto Shift's MIDI sidechain, M22): its track's MIDI From, one
    // of the instrument tracks that can play into it (null on a return or the master).
    const midiFromSelect = (t, label = 'Notes from') => {
      if (!t || t.master || t.ret || t.group || !ui.tracks[t.lane]) return null;
      const reach = L.routeReach(ui.tracks);
      const choices = [[null, 'None'], ...ui.tracks.filter((x) => x.lane !== t.lane && x.instrument && reach.fits(t.lane, 'midiFrom', x.lane)).map((x) => [x.lane, `${x.lane + 1} ${x.name}`])];
      const box = routeSelect(label, choices, ui.tracks[t.lane].midiFrom ?? null, (v) => song.setTrack('MIDI From', t.lane, { midiFrom: v }));
      box.dataset.midiFrom = '';
      box.title = 'The instrument track whose notes it follows (this track’s MIDI From)';
      return box;
    };
    return { ...kit2(), group, buttons, card, on, L, mapList, midiFromSelect };
  };
  let synths4 = null;
  const synth4 = () => (synths4 ||= instrumentCards4(kit2()));
  let grainCards = null;
  const grains = () => (grainCards ||= granulatorCards(kit2()));
  let dsc = null;
  const dsCards = () => (dsc ||= drumSynthCards(kit2()));
  let tensionCards = null;
  const tension = () => (tensionCards ||= tensionCard(synth4(), kit2()));
  // Each instrument's card maker by its key: (t) => element, t the track or a rack chain's
  // proxy of it. A module's own card (core/devices/<name>.js `card(kit)`) comes first.
  const INSTRUMENT_CARDS = {
    synth: (p) => synthDevice(p), sampler: (p) => samplerDevice(p), drums: (p) => drumDevice(p), wavetable: (p) => wavetableDevice(p),
    drift: (p) => synth2().driftDevice(p), fm: (p) => synth2().fmDevice(p), analog: (p) => synth4().analogDevice(p), electric: (p) => synth4().electricDevice(p),
    drumSynth: (p) => dsCards().drumSynthDevice(p), mallet: (p) => dsCards().malletDevice(p), granulator: (p) => grains().granulatorDevice(p), tension: (p) => tension()(p),
  };
  const moduleCards = {};
  function cardOf(kind) {
    const card = L.INSTRUMENTS[kind]?.card;
    if (card) return (moduleCards[kind] ||= card({ ...cardKit(), kitFor: synth4().kitFor, head: synth4().head }));
    return INSTRUMENT_CARDS[kind] || INSTRUMENT_CARDS.synth;
  }
  let synths2 = null;
  const synth2 = () => (synths2 ||= synthCards(kit2()));
  const EFFECT_CARDS = {
    ...soundCards(kit2()),
    ...soundCards3(kit2()),
    ...soundCards4(kit2()),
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
      mode.append(flag('Ensemble', 'ensemble', 'Three voices a side, 120° apart: thicker, like a string ensemble'),
        flag('Vibrato', 'vibrato', 'One voice a side, both in step and no feedback: the pitch wobbles'));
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
      const { num, flag, rate, choice } = fxKit(x, live, commit, 'Phaser');
      const row = h('div', 'params');
      const delayed = x.mode !== 'phaser';
      const sync = h('div', 'dev-buttons');
      sync.append(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value'));
      row.append(...[
        choice('Mode', 'mode', L.PHASER_MODES, { phaser: 'Phaser', flanger: 'Flanger', doubler: 'Doubler' },
          'Phaser: all-pass stages; Flanger: a short swept delay with feedback; Doubler: a longer swept delay, like a second take'),
        delayed && num('Time', 'time', { min: 0.1, max: 40, step: 0.02, reset: 2.5, show: (v) => `${v.toFixed(1)} ms`, log: true }),
        !delayed && param('Poles', {
          get: () => x.poles, set: (v) => live('poles', 2 * Math.round(v / 2)), commit: (v) => commit('Phaser', 'poles', 2 * Math.round(v / 2)),
          min: 2, max: 12, step: 0.05, reset: 4, show: (v) => String(2 * Math.round(v / 2)),
        }),
        !delayed && num('Freq', 'freq', { min: 20, max: 18000, step: 0.02, reset: 800, show: hz, log: true }),
        rate('Rate', 'rate', 'beats', x.sync, { reset: 0.5 }),
        sync,
        num('Depth', 'depth', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
        num('Feedback', 'feedback', { min: -0.95, max: 0.95, step: 0.005, reset: 0.3, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      ].filter(Boolean));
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
    glue(x, live, commit) {
      const d = device('Glue Compressor', 'glue', x.on, () => commit('Glue Compressor on/off', 'on', !x.on));
      const { num, choice, flag } = fxKit(x, live, commit, 'Glue Compressor');
      const row = h('div', 'params');
      const flags = h('div', 'dev-buttons');
      flags.append(flag('Soft clip', 'clip', 'Round off what would go over 0 dBFS'));
      row.append(
        num('Threshold', 'threshold', { min: -40, max: 0, step: 0.1, reset: -12, show: db }),
        choice('Ratio', 'ratio', L.GLUE_RATIOS, { 2: '2:1', 4: '4:1', 10: '10:1' }, 'The ratio: 2, 4 or 10 to 1'),
        num('Attack', 'attack', { min: 0.01, max: 30, step: 0.03, reset: 3, show: ms, log: true }),
        num('Release', 'release', { min: 0, max: 1200, step: 2, reset: 0, show: (v) => (v <= 0 ? 'Auto' : ms(v)) }),
        num('Makeup', 'makeup', { min: 0, max: 24, step: 0.1, reset: 0, show: db }),
        num('Range', 'range', { min: -70, max: 0, step: 0.2, reset: -40, show: db }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        flags,
      );
      d.append(row);
      return d;
    },
    limiter(x, live, commit) {
      const d = device('Limiter', 'limiter', x.on, () => commit('Limiter on/off', 'on', !x.on));
      const { num } = fxKit(x, live, commit, 'Limiter');
      const row = h('div', 'params');
      row.append(
        num('Gain', 'gain', { min: 0, max: 24, step: 0.1, reset: 0, show: db }),
        num('Ceiling', 'ceiling', { min: -24, max: 0, step: 0.1, reset: -0.3, show: db }),
        num('Release', 'release', { min: 1, max: 1000, step: 0.03, reset: 100, show: ms, log: true }),
      );
      d.append(row, h('small', 'dev-note', 'Brickwall; looks ahead 1.3 ms in the desktop app'));
      return d;
    },
    eq8(x, live, commit, t) {
      const d = device('EQ Eight', 'eq8', x.on, () => commit('EQ Eight on/off', 'on', !x.on));
      const sel = Math.min(eq8Sel.get(t?.lane) ?? 1, L.EQ8_BANDS - 1);
      const canvas = scope('eq8-curve', 260, 96);
      canvas.title = 'The EQ’s curve over the song’s output spectrum (while it plays). Drag a band’s dot: left/right is its frequency, up/down its gain';
      const colors = ['#ff6b6b', '#ffb547', '#f5e663', '#5ee3a1', '#46d1e0', '#7d8cff', '#b77dff', '#ff7ac6'];
      const Y = 15;
      let spec = null, shown = x;
      const draw = (s = shown) => {
        shown = s;
        const g = canvas.getContext('2d');
        const W = canvas.width, H = canvas.height;
        grid(g, W, H);
        const y = (v) => H / 2 - (v / Y) * (H / 2 - 4);
        if (spec) {
          // The output spectrum, -90..0 dB, faint behind the curve.
          g.beginPath();
          g.moveTo(0, H);
          for (let i = 0; i < spec.length; i++) g.lineTo(((i + 0.5) / spec.length) * W, H - (Math.max(0, spec[i] + 90) / 90) * H);
          g.lineTo(W, H);
          g.closePath();
          g.fillStyle = 'rgba(70, 209, 224, 0.12)';
          g.fill();
        }
        line(g, W, (fx) => Math.max(-Y, Math.min(Y, L.eq8Db(s, freqAt(fx)))), y, s.on ? '#e8eaf0' : '#5b6070');
        s.bands.forEach((b, i) => {
          if (!b.on) return;
          const px = xOfFreq(b.freq) * W, py = y(Math.max(-Y, Math.min(Y, /Cut|notch/.test(b.type) ? 0 : b.gain)));
          g.fillStyle = colors[i];
          g.beginPath();
          g.arc(px, py, (i === sel ? 5 : 3.5) * devicePixelRatio, 0, 2 * Math.PI);
          g.fill();
        });
      };
      eq8Spec = { canvas, spectrum: (b) => { spec = b; draw(); } };
      const set = (i, k, v) => x.bands.map((b, j) => (j === i ? { ...b, [k]: v } : b));
      // Drag a dot: its band's frequency and gain.
      canvas.onpointerdown = (e) => {
        e.stopPropagation();
        const r = canvas.getBoundingClientRect();
        const at = (ev) => [Math.max(0, Math.min(1, (ev.clientX - r.left) / r.width)), (ev.clientY - r.top) / r.height];
        const [fx0, fy0] = at(e);
        let best = -1, bestD = 1e9;
        x.bands.forEach((b, i) => {
          if (!b.on) return;
          const dx = xOfFreq(b.freq) - fx0, dy = 0.5 - (/Cut|notch/.test(b.type) ? 0 : b.gain) / Y / 2 - fy0;
          const dd = dx * dx + dy * dy;
          if (dd < bestD) { bestD = dd; best = i; }
        });
        if (best < 0) return;
        eq8Sel.set(t?.lane, best);
        let bands = x.bands;
        canvas.setPointerCapture(e.pointerId);
        canvas.onpointermove = (ev) => {
          const [fx, fy] = at(ev);
          const b = x.bands[best];
          const gain = /Cut|notch/.test(b.type) ? b.gain : Math.round(Math.max(-15, Math.min(15, (0.5 - fy) * 2 * Y)) * 10) / 10;
          bands = x.bands.map((q, j) => (j === best ? { ...q, freq: Math.round(freqAt(fx)), gain } : q));
          live('bands', bands);
          draw({ ...x, bands });
        };
        canvas.onpointerup = () => {
          canvas.onpointermove = canvas.onpointerup = null;
          if (bands !== x.bands) commit('EQ Eight', 'bands', bands);
          else render();
        };
      };
      // The bands: a button each (on/off with a click, chosen with a click on the dot).
      const tabs = h('div', 'eq8-bands');
      x.bands.forEach((b, i) => {
        const btn = h('button', `eq8-band${b.on ? ' on' : ''}${i === sel ? ' sel' : ''}`, String(i + 1));
        btn.dataset.band = i;
        btn.style.setProperty('--c', colors[i]);
        btn.title = `Band ${i + 1}: click to show it, again to switch it ${b.on ? 'off' : 'on'}`;
        btn.onclick = (e) => {
          e.stopPropagation();
          if (i !== sel) { eq8Sel.set(t?.lane, i); render(); } else commit('EQ Eight band', 'bands', set(i, 'on', !b.on));
        };
        tabs.append(btn);
      });
      const b = x.bands[sel];
      const bp = (label, k, o) => param(label, {
        get: () => b[k], set: (v) => { const bands = set(sel, k, v); live('bands', bands); draw({ ...x, bands }); },
        commit: (v) => commit('EQ Eight', 'bands', set(sel, k, v)), ...o,
      });
      const type = h('label', 'param');
      type.append(h('small', null, 'Type'));
      const tb = h('button', 'wave', EQ8_NAMES[b.type]);
      tb.dataset.choice = 'eq8type';
      tb.title = 'The band’s shape: low cut 48 or 12 dB/oct, low shelf, bell, notch, high shelf, high cut 12 or 48. Click for the next';
      tb.onclick = (e) => { e.stopPropagation(); commit('EQ Eight band', 'bands', set(sel, 'type', L.EQ8_TYPES[(L.EQ8_TYPES.indexOf(b.type) + 1) % L.EQ8_TYPES.length])); };
      type.append(tb);
      const row = h('div', 'params');
      row.append(
        type,
        bp('Freq', 'freq', { min: 10, max: 22000, step: 0.02, reset: 1000, show: hz, log: true }),
        bp('Gain', 'gain', { min: -15, max: 15, step: 0.1, reset: 0, show: db }),
        bp('Q', 'q', { min: 0.1, max: 18, step: 0.03, reset: 0.71, show: (v) => v.toFixed(2), log: true }),
        param('Output', { get: () => x.output, set: (v) => { live('output', v); draw({ ...x, output: v }); }, commit: (v) => commit('EQ Eight', 'output', v), min: -24, max: 24, step: 0.1, reset: 0, show: db, field: 'output' }),
      );
      const left = h('div', 'eq8-left');
      left.append(canvas, tabs);
      const body = h('div', 'plug-body');
      body.append(left, row);
      d.append(body);
      draw(x);
      return d;
    },
    redux(x, live, commit) {
      const d = device('Redux', 'redux', x.on, () => commit('Redux on/off', 'on', !x.on));
      const { num } = fxKit(x, live, commit, 'Redux');
      const row = h('div', 'params');
      row.append(
        num('Bits', 'bits', { min: 1, max: 16, step: 0.02, reset: 8, show: (v) => `${v.toFixed(1)} bit` }),
        num('Rate', 'rate', { min: 100, max: 48000, step: 0.02, reset: 8000, show: hz, log: true }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      );
      d.append(row);
      return d;
    },
  };
  // A Hybrid Reverb in space 'User' plays an impulse response of the person's own (devices4.js).
  EFFECT_CARDS.hybrid = withUserIr(EFFECT_CARDS.hybrid, kit2());
  // Devices in modules of their own (core/devices/, docs/devices.md): each module's card(kit).
  for (const [k, m] of Object.entries(L.DEVICE_MODULES)) if (m.card) EFFECT_CARDS[k] = m.card(cardKit());
  const EQ8_NAMES = { lowCut48: 'Cut 48', lowCut12: 'Cut 12', lowShelf: 'Low shelf', bell: 'Bell', notch: 'Notch', highShelf: 'High shelf', highCut12: 'Hi cut 12', highCut48: 'Hi cut 48' };
  const eq8Sel = new Map(); // lane → the band whose knobs show
  let eq8Spec = null; // the EQ Eight card on show: its canvas, and where the spectrum goes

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
    const live = (path, v) => engine.instrument(laneOf(t), L.synthOf(at(path, v)), t.instrumentKind);
    const commit = (path, v) => {
      const [a, b] = path.split('.');
      change('Synth', (w, r) => setInst(w, r, t, { instrument: b ? { [a]: { ...x[a], [b]: v } } : { [a]: v } }));
    };
    const sp = (label, path, o) => param(label, { get: () => get(path), set: (v) => live(path, v), commit: (v) => commit(path, v), field: path, ...o });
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
    d.querySelector('.dev-head').append(saveButton('synth', t.lane, t.__dev ?? null));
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

  // ---- The Wavetable synth (instrument tracks) ----

  const WT_TABLE_NAMES = { basic: 'Basic', pwm: 'PWM', formant: 'Formant', harmonics: 'Harmonics', sync: 'Sync', fold: 'Fold', user: 'WAV' };
  const WT_FILTER_NAMES = { off: 'Off', lowpass: 'Low 12', highpass: 'High 12', bandpass: 'Band', notch: 'Notch', ladder: 'Ladder 24' };
  const WT_SHAPE_NAMES = { sine: 'Sine', triangle: 'Triangle', saw: 'Saw', square: 'Square', random: 'S&H' };
  const MOD_SOURCE_NAMES = { none: '—', env2: 'Env 2', env3: 'Env 3', lfo1: 'LFO 1', lfo2: 'LFO 2', velocity: 'Velocity', key: 'Key', modwheel: 'Mod wheel', pressure: 'Pressure', random: 'Random' };
  const MOD_DEST_NAMES = { none: '—', posA: 'A position', posB: 'B position', pitchA: 'A pitch', pitchB: 'B pitch', pitch: 'Pitch', cutoff1: 'Cutoff 1', cutoff2: 'Cutoff 2', res1: 'Res 1', res2: 'Res 2', levelA: 'A level', levelB: 'B level', volume: 'Volume', pan: 'Pan' };
  const getPath = (o, path) => path.split('.').reduce((a, k) => a[k], o);
  const setPath = (o, path, v) => {
    const c = structuredClone(o);
    const ks = path.split('.');
    ks.slice(0, -1).reduce((a, k) => a[k], c)[ks.at(-1)] = v;
    return c;
  };

  // A wavetable's frames, stacked back to front like Ableton's Wavetable display; the frame at
  // the oscillator's position is drawn bright. `frame(pos)` gives a frame (128 points).
  function drawTable(canvas, frame, frames, pos, on) {
    const g = canvas.getContext('2d');
    const W = canvas.width, H = canvas.height, dpr = devicePixelRatio;
    g.clearRect(0, 0, W, H);
    const rows = Math.min(frames, 16);
    const depthX = W * 0.22, depthY = H * 0.42, w = W - depthX - 4 * dpr, amp = H * 0.2;
    const path = (f, ox, oy) => {
      g.beginPath();
      f.forEach((v, i) => { const px = ox + (i / (f.length - 1)) * w, py = oy - v * amp; if (i === 0) g.moveTo(px, py); else g.lineTo(px, py); });
    };
    for (let r = rows - 1; r >= 0; r--) {
      const p = rows === 1 ? 0 : r / (rows - 1);
      const ox = 2 * dpr + p * depthX, oy = H - amp - 4 * dpr - p * depthY;
      path(frame(p), ox, oy);
      g.strokeStyle = `rgba(70, 209, 224, ${0.12 + 0.18 * (1 - p)})`;
      g.lineWidth = dpr;
      g.stroke();
    }
    const ox = 2 * dpr + pos * depthX, oy = H - amp - 4 * dpr - pos * depthY;
    path(frame(pos), ox, oy);
    g.strokeStyle = on ? '#ffb547' : '#5b6070';
    g.lineWidth = 2 * dpr;
    g.stroke();
  }

  const wtEnvTab = new Map(); // lane → the envelope shown
  function wavetableDevice(t) {
    const x = t.wavetable;
    const ids = async (next) => Promise.all(next.osc.map(async (o) => (o.table === 'user' && o.media ? (await song.wavetableMedia(o.media))?.sample ?? null : null)));
    const live = async (next) => engine.wavetable(laneOf(t), L.wavetableOf(next), await ids(next));
    const commit = (label, next) => change(label, (w, r) => setInst(w, r, t, { wavetable: next }));
    const redraws = [];
    const kp = (label, path, o) => param(label, {
      get: () => getPath(x, path),
      set: (v) => { const next = setPath(x, path, v); live(next); for (const f of redraws) f(next); },
      commit: (v) => commit('Wavetable', setPath(x, path, v)), field: path, ...o,
    });
    const cycle = (label, path, list, names, hint) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const b = h('button', 'wave', names[getPath(x, path)] ?? getPath(x, path));
      b.dataset.choice = path;
      b.title = `${hint}. Click for the next`;
      b.onclick = (e) => { e.stopPropagation(); commit(`Wavetable ${label.toLowerCase()}`, setPath(x, path, list[(list.indexOf(getPath(x, path)) + 1) % list.length])); };
      box.append(b);
      return box;
    };
    const section = (title, cls) => { const el = h('div', `wt-sec ${cls || ''}`); el.append(h('div', 'wt-sec-title', title)); return el; };

    const d = device('Wavetable', 'wavetable');
    d.querySelector('.dev-head').append(saveButton('wavetable', t.lane, t.__dev ?? null));
    const body = h('div', 'wt-body');

    // The two oscillators: the table's picture (drag it to move through the table), the
    // table, and its knobs beside it.
    ['A', 'B'].forEach((name, i) => {
      const o = x.osc[i];
      const sec = section(`Osc ${name}`, `wt-osc${o.on ? '' : ' off'}`);
      const head = sec.firstChild;
      const on = toggle('', o.on, `Oscillator ${name} on or off`, () => commit(`Osc ${name} on/off`, setPath(x, `osc.${i}.on`, !o.on)));
      on.dataset.osc = String(i);
      head.prepend(on);
      const canvas = h('canvas', 'wt-table');
      canvas.width = 150 * devicePixelRatio;
      canvas.height = 92 * devicePixelRatio;
      canvas.dataset.osc = String(i);
      let userData = null;
      const frameOf = (oo) => (p) => (oo.table === 'user'
        ? (userData ? userFrame(userData, Math.round(p * (framesIn(userData.length) - 1))) : new Float32Array(128))
        : builtinFrame(oo.table, p));
      const countOf = (oo) => (oo.table === 'user' ? (userData ? framesIn(userData.length) : 1) : BUILTIN_FRAMES[oo.table] || 4);
      const draw = (next) => { const oo = next.osc[i]; drawTable(canvas, frameOf(oo), countOf(oo), oo.position, oo.on); };
      redraws.push(draw);
      if (o.table === 'user' && o.media) song.wavetableMedia(o.media).then((a) => { userData = a?.data || null; draw(x); });
      draw(x);
      canvas.title = 'Drag up or down to move through the table; drop a wavetable WAV here';
      canvas.onpointerdown = (e) => {
        e.stopPropagation();
        canvas.setPointerCapture(e.pointerId);
        const y0 = e.clientY, p0 = o.position;
        let v = p0;
        canvas.onpointermove = (m) => { v = Math.max(0, Math.min(1, p0 + (y0 - m.clientY) / 120)); const next = setPath(x, `osc.${i}.position`, v); live(next); for (const f of redraws) f(next); };
        canvas.onpointerup = () => { canvas.onpointermove = canvas.onpointerup = null; if (v !== p0) commit('Wavetable position', setPath(x, `osc.${i}.position`, v)); };
      };
      const loadTable = (m) => commit('Load wavetable', setPath(setPath(setPath(x, `osc.${i}.table`, 'user'), `osc.${i}.media`, m.media), `osc.${i}.name`, m.name));
      sampleDrop(canvas, loadTable, { lane: t.lane });
      const pickT = h('button', 'wave', o.table === 'user' ? (o.name || 'WAV') : WT_TABLE_NAMES[o.table]);
      pickT.dataset.table = String(i);
      pickT.title = 'The table: click for the next built-in one';
      pickT.onclick = (e) => {
        e.stopPropagation();
        const k = o.table === 'user' ? -1 : L.WAVETABLES.indexOf(o.table);
        commit('Wavetable table', setPath(x, `osc.${i}.table`, L.WAVETABLES[(k + 1) % L.WAVETABLES.length]));
      };
      head.append(pickT, loadButton('WAV…', 'Load a wavetable WAV (cycles of 2048 samples, as Serum and Vital save them)', loadTable));
      const grid = h('div', 'wt-grid');
      grid.append(
        kp('Position', `osc.${i}.position`, { min: 0, max: 1, step: 0.004, reset: i ? 0.5 : 0, show: pct }),
        kp('Semi', `osc.${i}.semis`, { min: -48, max: 48, step: 0.1, reset: 0, show: semis }),
        kp('Fine', `osc.${i}.cents`, { min: -100, max: 100, step: 0.5, reset: 0, show: cents }),
        kp('Level', `osc.${i}.level`, { min: 0, max: 1, step: 0.005, reset: 0.8, show: pct }),
        kp('Unison', `osc.${i}.unison`, { min: 1, max: L.UNISON, step: 0.05, reset: 1, show: (v) => `${Math.round(v)}` }),
        kp('Detune', `osc.${i}.detune`, { min: 0, max: 1, step: 0.005, reset: 0.25, show: pct }),
        kp('Spread', `osc.${i}.spread`, { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        kp('Pan', `osc.${i}.pan`, { min: -1, max: 1, step: 0.01, reset: 0, show: (v) => panText(v * 50), horizontal: true }),
      );
      const row = h('div', 'wt-osc-row');
      row.append(canvas, grid);
      sec.append(row);
      body.append(sec);
    });

    const mix = section('Mix');
    const mgrid = h('div', 'wt-grid two');
    mgrid.append(
      kp('Sub', 'sub', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      kp('Noise', 'noise', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      kp('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      kp('Volume', 'gain', { min: -48, max: 12, step: 0.2, reset: -12, show: db }),
    );
    mix.append(mgrid);
    body.append(mix);

    // The filters, and how they're wired.
    const filt = section('Filters', 'wt-filters');
    const route = toggle(x.parallel ? 'Parallel' : 'Serial', x.parallel, 'Serial: filter 1 into filter 2. Parallel: side by side', () => commit('Filter routing', { ...x, parallel: !x.parallel }));
    route.classList.add('text');
    route.dataset.flag = 'parallel';
    filt.firstChild.append(route);
    [0, 1].forEach((i) => {
      const row = h('div', 'params wt-row');
      row.append(
        cycle(`Filter ${i + 1}`, `filter.${i}.type`, L.WT_FILTERS, WT_FILTER_NAMES, 'Its kind: 12 dB state-variable low, high, band or notch, or a 24 dB ladder'),
        kp('Cutoff', `filter.${i}.cutoff`, { min: 20, max: 20000, step: 0.02, reset: i ? 200 : 4000, show: hz, log: true }),
        kp('Res', `filter.${i}.resonance`, { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
        kp('Env 2', `filter.${i}.env`, { min: -8, max: 8, step: 0.02, reset: i ? 0 : 2, show: octs }),
        kp('Key', `filter.${i}.key`, { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        kp('Drive', `filter.${i}.drive`, { min: 0, max: 24, step: 0.1, reset: 0, show: db }),
      );
      filt.append(row);
    });
    body.append(filt);

    // The envelopes, one at a time (tabs; 1 is the volume's), and the two LFOs.
    const envs = section('Envelope', 'wt-envs');
    const tab = wtEnvTab.get(t.lane) ?? 0;
    ['1', '2', '3'].forEach((n, i) => {
      const b = h('button', `wt-tab${i === tab ? ' on' : ''}`, n);
      b.dataset.env = String(i);
      b.title = i ? `Envelope ${n}: for the filters (Env 2) and the matrix` : 'Envelope 1: the volume';
      b.onclick = (e) => { e.stopPropagation(); wtEnvTab.set(t.lane, i); render(); };
      envs.firstChild.append(b);
    });
    const erow = h('div', 'params wt-row');
    erow.append(
      kp('Attack', `env.${tab}.attack`, { min: 0.1, max: 10000, step: 0.03, reset: [2, 2, 500][tab], show: ms, log: true }),
      kp('Decay', `env.${tab}.decay`, { min: 1, max: 20000, step: 0.03, reset: [400, 500, 1000][tab], show: ms, log: true }),
      kp('Sustain', `env.${tab}.sustain`, { min: 0, max: 1, step: 0.005, reset: [0.8, 0.3, 0.5][tab], show: pct }),
      kp('Release', `env.${tab}.release`, { min: 1, max: 20000, step: 0.03, reset: [300, 400, 500][tab], show: ms, log: true }),
    );
    const lrow = h('div', 'params wt-row');
    [0, 1].forEach((i) => lrow.append(
      cycle(`LFO ${i + 1}`, `lfo.${i}.shape`, L.WT_LFO_SHAPES, WT_SHAPE_NAMES, 'Its shape'),
      kp('Rate', `lfo.${i}.rate`, { min: 0.01, max: 40, step: 0.02, reset: [2, 0.3][i], show: (v) => `${v < 10 ? v.toFixed(2) : v.toFixed(1)} Hz`, log: true }),
    ));
    envs.append(erow, lrow);
    body.append(envs);

    // The matrix: eight slots of source, destination and amount.
    const modSec = section('Matrix', 'wt-mods');
    const grid = h('div', 'wt-matrix');
    const select = (path, list, names, title) => {
      const sel = h('select', 'wt-select');
      sel.title = title;
      sel.dataset.mod = path;
      for (const k of list) { const opt = new Option(names[k], k); opt.selected = getPath(x, path) === k; sel.append(opt); }
      sel.onpointerdown = (e) => e.stopPropagation();
      sel.onkeydown = (e) => e.stopPropagation();
      sel.onchange = () => { commit('Modulation', setPath(x, path, sel.value)); sel.blur(); };
      return sel;
    };
    x.mods.forEach((m, i) => {
      const amt = h('span', 'knob wt-amt');
      amt.title = 'Amount: drag up or down';
      knob(amt, {
        get: () => m.amount, set: (v) => live(setPath(x, `mods.${i}.amount`, v)), commit: (v) => commit('Modulation', setPath(x, `mods.${i}.amount`, v)),
        min: -1, max: 1, step: 0.005, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`,
      });
      const cell = h('div', `wt-slot${m.source !== 'none' && m.dest !== 'none' && m.amount ? ' on' : ''}`);
      cell.append(select(`mods.${i}.source`, L.MOD_SOURCES, MOD_SOURCE_NAMES, 'What moves it'), select(`mods.${i}.dest`, L.MOD_DESTS, MOD_DEST_NAMES, 'What it moves'), amt);
      grid.append(cell);
    });
    modSec.append(grid);
    body.append(modSec);
    d.append(body);
    return d;
  }

  // ---- What plays the track: audio, the synth, the Sampler, the Drum Rack or a VST3 ----

  function instrumentPicker(t) {
    const box = h('div', 'inst-pick');
    box.setAttribute('role', 'radiogroup');
    box.title = 'What this track plays (Ctrl+Alt+I switches audio and instrument)';
    const vst = t.plugins.find((p) => p.slot === -1);
    const top = t.instrument ? L.topInstrument(t.devices) : null;
    const now = !t.instrument ? 'audio' : vst ? 'vst3' : top?.kind === 'instrumentRack' ? 'instrumentRack' : t.instrumentKind;
    // Every instrument (core/devices/registry.js INSTRUMENTS, in picker order).
    // A list, one row each: the full name where it fits, and always in its title.
    const named = (k) => { const n = L.INSTRUMENTS[k].name; return [n.length <= 16 ? n : L.INSTRUMENTS[k].short || n, n]; };
    const choices = [['audio', 'Audio', 'Audio: the track plays its recordings'], ...L.INSTRUMENT_KINDS.map((k) => [k, ...named(k)]), ['instrumentRack', 'Instrument Rack'], ['vst3', 'VST3 plug-in', 'A VST3 instrument']];
    for (const [k, text, full] of choices) {
      const b = h('button', `inst-choice${now === k ? ' on' : ''}`, text);
      b.title = full || text;
      b.dataset.kind = k;
      b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', String(now === k));
      if (k === 'instrumentRack') b.title = 'Instrument Rack: chains of instruments, split or layered by key, velocity and chain select';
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
          if (!t.instrument) song.command('Instrument track', { cmd: 'setInstrument', lane: t.lane, kind: 'synth' });
          else render();
          return;
        }
        const label = { audio: 'Audio track', instrumentRack: 'Instrument Rack' }[k] || L.INSTRUMENTS[k].name;
        song.command(label, [
          ...(vst ? [{ cmd: 'setPlugin', lane: t.lane, slot: -1, plugin: null }] : []),
          { cmd: 'setInstrument', lane: t.lane, kind: k === 'audio' ? null : k },
        ]);
      };
      box.append(b);
    }
    // The chosen one in view once the list is in the page: read at the next frame, when the
    // page is laid out anyway (in a microtask the read laid out the whole page mid-change,
    // 4-5 ms of every edit in a 500-track song: M25 referee), and only when the list is new
    // for this track or its choice changed (a list made again as it was keeps its scroll).
    const scrollKey = `${t.lane}:${now}`;
    const was = instScroll;
    const kept = (instScroll = { key: scrollKey, top: was?.key === scrollKey ? was.top : 0 });
    box.addEventListener('scroll', () => { kept.top = box.scrollTop; }, { passive: true });
    if (was?.key === scrollKey) {
      if (kept.top) requestAnimationFrame(() => { if (box.isConnected) box.scrollTop = kept.top; });
      return box;
    }
    requestAnimationFrame(() => {
      const on = box.querySelector('.inst-choice.on');
      if (!on || !box.isConnected || box.clientHeight >= box.scrollHeight) return;
      if (on.offsetTop < box.scrollTop || on.offsetTop + on.offsetHeight > box.scrollTop + box.clientHeight) box.scrollTop = on.offsetTop - (box.clientHeight - on.offsetHeight) / 2;
    });
    return box;
  }

  // ---- Samples for the Sampler and the pads ----

  // Where a sample can come from: a dropped audio file, a recording from the bin, or an
  // arrangement clip dragged here (app.js sends 'ripple:clip-drop'). `load` gets
  // { media, name, start?, end? } (start and end: shares of the file, from a clip's trim).
  // `at`: { lane, pad? } the Sampler's or the pad's, for a row dragged from the browser.
  function sampleDrop(el, load, at, many = null) {
    el.dataset.sampleDrop = '';
    el.addEventListener('dragover', (e) => { e.preventDefault(); e.stopPropagation(); e.dataTransfer.dropEffect = 'copy'; el.classList.add('drop-hot'); });
    el.addEventListener('dragleave', () => el.classList.remove('drop-hot'));
    el.addEventListener('drop', async (e) => {
      e.preventDefault();
      e.stopPropagation();
      el.classList.remove('drop-hot');
      const row = e.dataTransfer.getData('text/x-ripple-browser');
      if (row) { window.dispatchEvent(new CustomEvent('ripple:browser-sample', { detail: at ? { id: row, ...at } : { id: row, take: load } })); return; }
      const id = e.dataTransfer.getData('text/x-ripple-item');
      if (id) {
        const item = song.bin().find((i) => i.id === id);
        const take = item ? M.activeTake(item) : null;
        const media = take?.media;
        if (media) load({ media, name: (item.text || take?.name || 'Recording').slice(0, 80) });
        return;
      }
      const files = [...e.dataTransfer.files].filter((f) => /^audio\//.test(f.type) || /\.(wav|aiff?|flac|mp3|ogg|m4a)$/i.test(f.name));
      if (!files.length) return;
      try {
        // Several files at once on a Sampler map one key each (sorted by name, as a folder of
        // numbered samples is meant).
        if (files.length > 1 && many) {
          files.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
          const list = [];
          for (const f of files.slice(0, L.ZONES)) list.push(await song.addSampleFile(f));
          many(list);
        } else load(await song.addSampleFile(files[0]));
      } catch (err) { window.dispatchEvent(new CustomEvent('ripple:toast', { detail: err.message })); }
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
    const live = async (next) => engine.sampler(laneOf(t), await sampleId(), L.samplerOf(next));
    const commit = (label, changes) => change(label, (w, r) => setInst(w, r, t, { sampler: changes }));
    const sp = (label, path, o) => param(label, {
      get: () => get(path), set: (v) => live(withValue(path, v)),
      commit: (v) => { const [a, b] = path.split('.'); commit('Sampler', b ? { [a]: { [b]: v } } : { [a]: v }); }, field: path, ...o,
    });
    const load = (m) => commit('Load sample', { media: m.media, name: m.name, start: m.start ?? 0, end: m.end ?? 1, loopStart: 0, loopEnd: 1 });

    const d = device('Sampler', 'sampler');
    const head = d.querySelector('.dev-head');
    const name = h('span', 'smp-name', x.zones.length ? `${x.zones.length} zone${x.zones.length > 1 ? 's' : ''}` : x.media ? x.name || 'Sample' : 'No sample');
    name.title = x.media ? `${x.name}: drop another file or clip to replace it` : 'Drop an audio file, a recording from the bin, or drag a clip from the arrangement';
    const play = h('button', 'dev-btn smp-play', '▶');
    play.title = 'Hold to hear it at its root note';
    holdNote(play, t.lane, () => x.root);
    head.append(name);
    // Swap to similar (swap.js): ‹ › load the samples most like this one.
    if (!x.zones.length) head.append(swapButtons({ key: `smp:${t.lane}:${t.__dev ?? ''}`, media: x.media, name: x.name }, load));
    head.append(play, loadButton('Load…', 'Load an audio file', load), saveButton('sampler', t.lane, t.__dev ?? null));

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
    sampleDrop(left, load, { lane: t.lane }, (list) => commit('Map samples', { zones: L.chromaticZones(list, Math.round(x.root)) }));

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
    if (x.loop && !x.oneShot) row.append(sp('Crossfade', 'loopXfade', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }));
    if (x.filter !== 'off') {
      row.append(
        sp('Cutoff', 'cutoff', { min: 20, max: 20000, step: 0.02, reset: 8000, show: hz, log: true }),
        sp('Resonance', 'resonance', { min: 0, max: 0.98, step: 0.005, reset: 0.2, show: pct }),
        sp('Filter env', 'filterEnv', { min: -8, max: 8, step: 0.02, reset: 0, show: octs }),
        sp('Env decay', 'filterAmp.decay', { min: 1, max: 20000, step: 0.03, reset: 400, show: ms, log: true }),
      );
    }
    body.append(left, synth4().simplerControls(t, x, commit), zoneStrip(t, commit), row);
    d.append(body);
    return d;
  }

  // The Sampler's zones: a strip of keys with a block per zone (click one to edit it), its
  // knobs, and slicing: by the sample's transients or by beats, the slices as zones a key each
  // from C1; Slice to Drum Rack puts them on the pads.
  const selZones = new Map(); // lane → the zone whose knobs show
  function zoneStrip(t, commit) {
    const x = t.sampler;
    const zones = x.zones;
    const wrap = h('div', 'smp-zones');
    const sel = Math.min(selZones.get(t.lane) ?? 0, Math.max(0, zones.length - 1));
    const bar = h('div', 'zone-bar');
    bar.title = zones.length ? 'Zones: each its own sample over its keys. Click one to edit it' : 'Drop several samples to map them a key each, or slice the sample';
    const lo = zones.length ? Math.min(...zones.map((z) => z.lo)) : 36, hi = zones.length ? Math.max(...zones.map((z) => z.hi)) : 84;
    const from = Math.max(0, Math.min(lo, hi - 11)), span = Math.max(12, hi - from + 1);
    zones.forEach((z, i) => {
      const b = h('button', `zone${i === sel ? ' sel' : ''}`);
      b.dataset.zone = i;
      b.style.left = `${((z.lo - from) / span) * 100}%`;
      b.style.width = `${((z.hi - z.lo + 1) / span) * 100}%`;
      b.title = `${z.name || 'Zone'}: ${L.noteName(z.lo)}–${L.noteName(z.hi)}, root ${L.noteName(z.root)}`;
      b.onclick = (e) => { e.stopPropagation(); selZones.set(t.lane, i); render(); };
      bar.append(b);
    });
    const tools = h('div', 'dev-buttons zone-tools');
    const slice = h('select', 'zone-slice');
    slice.dataset.slice = '';
    slice.title = 'Slice the sample into zones, one key each from C1';
    for (const [v, text] of [['', 'Slice…'], ['transients', 'Transients'], ['4', '1 bar'], ['2', '1/2'], ['1', '1/4'], ['0.5', '1/8'], ['0.25', '1/16']]) {
      const o = h('option', '', text);
      o.value = v;
      slice.append(o);
    }
    slice.disabled = !x.media;
    slice.onchange = async () => {
      const how = slice.value;
      if (!how || !x.media) return;
      const a = await song.media(x.media);
      if (!a) return;
      const cuts = how === 'transients'
        ? L.transientSlices(Array.from(await song.transients(x.media), (f) => f / 48000), a.seconds, x.start, x.end)
        : L.beatSlices(a.seconds, song.tempo().bpm, Number(how), x.start, x.end);
      selZones.set(t.lane, 0);
      commit('Slice', { zones: L.sliceZones(x.media, x.name, cuts) });
    };
    const rack = h('button', 'dev-btn', '→ Drum Rack');
    rack.dataset.zoneRack = '';
    rack.title = 'Slice to Drum Rack: the zones on the pads, one-shot';
    rack.disabled = !zones.length;
    rack.onclick = (e) => { e.stopPropagation(); song.command('Slice to Drum Rack', { cmd: 'slicesToDrumRack', lane: t.lane }); };
    const clear = h('button', 'dev-btn', 'Clear');
    clear.dataset.zoneClear = '';
    clear.title = 'Take the zones away (the Sampler plays its sample again)';
    clear.disabled = !zones.length;
    clear.onclick = (e) => { e.stopPropagation(); commit('Clear zones', { zones: [] }); };
    tools.append(slice, ...(t.__dev ? [] : [rack]), clear);
    wrap.append(bar, tools);
    const z = zones[sel];
    if (z) {
      const set = (k, v) => zones.map((q, i) => (i === sel ? { ...q, [k]: v } : q));
      const zp = (label, k, o) => param(label, {
        get: () => z[k],
        set: async (v) => { const q = L.zoneOf({ ...z, [k]: v }); engine.zone(laneOf(t), sel, (await song.media(q.media))?.sample ?? null, q); },
        commit: (v) => commit('Zone', { zones: set(k, v) }), ...o,
      });
      const knobs = h('div', 'params zone-params');
      const key = (v) => L.noteName(Math.round(v));
      knobs.append(
        zp('Low', 'lo', { min: 0, max: 127, step: 0.15, reset: z.lo, show: key }),
        zp('High', 'hi', { min: 0, max: 127, step: 0.15, reset: z.hi, show: key }),
        zp('Root', 'root', { min: 0, max: 127, step: 0.15, reset: 60, show: key }),
        zp('Vel low', 'vlo', { min: 1, max: 127, step: 0.15, reset: 1, show: (v) => String(Math.round(v)) }),
        zp('Vel high', 'vhi', { min: 1, max: 127, step: 0.15, reset: 127, show: (v) => String(Math.round(v)) }),
        zp('Tune', 'tune', { min: -48, max: 48, step: 0.1, reset: 0, show: semis }),
        zp('Gain', 'gain', { min: -48, max: 12, step: 0.2, reset: 0, show: db }),
      );
      wrap.append(knobs);
    }
    return wrap;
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
      song.command('Load pad', { cmd: 'setPad', lane: t.lane, pad: i, changes: { media: m.media, name: m.name, start: m.start ?? 0, end: m.end ?? 1 } });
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
    const commit = (label, changes) => song.command(label, { cmd: 'setPad', lane: t.lane, pad: sel, changes });
    const pp = (label, path, o) => param(label, {
      get: () => path.split('.').reduce((o2, k) => o2[k], p), set: (v) => live(withValue(path, v)),
      commit: (v) => { const [a, b] = path.split('.'); commit('Pad', b ? { [a]: { [b]: v } } : { [a]: v }); }, ...o,
    });
    const head = h('div', 'pad-head');
    const label = h('span', 'smp-name', p.media ? p.name || 'Sample' : 'Empty pad');
    label.title = p.media ? p.name : 'Drop audio or a clip on a pad to load it';
    head.append(h('b', null, `${L.noteName(L.FIRST_PAD + sel)}`), label);
    if (p.media) head.append(swapButtons({ key: `pad:${t.lane}:${sel}`, media: p.media, name: p.name }, loadPad(sel)));
    const moved = {};
    if (p.media) {
      head.append(waveform(p.media, 150, 26, [{ key: 'start', value: p.start, color: '#e8eaf0' }, { key: 'end', value: p.end, color: '#e8eaf0' }], null,
        (k, v) => { moved[k] = v; live({ ...p, ...moved }); }, (k, v) => commit('Pad start/end', { [k]: v })));
    }
    head.append(loadButton('Load…', 'Load an audio file onto this pad', loadPad(sel)));
    if (p.media) {
      const x = h('button', 'dev-btn', '×');
      x.title = 'Empty this pad';
      x.onclick = (e) => { e.stopPropagation(); commit('Clear pad', { media: null, name: '' }); };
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
    const out = [];
    const name = h('div', 'dev-track master');
    name.append(h('span', 'name', 'Master'));
    name.title = 'The master chain: its devices in order (an EQ, a glue compressor and a limiter to start with), then the master fader (top right). Ctrl+M, or pick a track to go back.';
    out.push(name);
    // The master's devices: any kind, any number of times, in any order (EQ, glue compressor
    // and limiter to start with).
    const kit = chainKit(m);
    grMeter = null;
    for (const d of m.devices) {
      if (d.kind === 'plugin') continue;
      const el = kit.card(d, null);
      if (d.kind === 'comp' && !masterGr) masterGr = el.querySelector('.gr i');
      if (d.kind === 'limiter' && !limiterGr) limiterGr = el.querySelector('.gr i');
      out.push(el);
    }
    grMeter = null;
    out.push(addDeviceButton(m, null));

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
  const shownKey = () => (ui.master ? 'master' : ui.ret != null ? `ret${ui.ret}` : `${ui.lane}|${ui.sel?.size === 1 ? [...ui.sel][0] : ''}|${ui.tracks[ui.lane]?.frozen ? 'frozen' : ''}|${ui.tracks[ui.lane] ? L.frozenGroupAbove(ui.tracks, ui.lane) ?? '' : ''}`);
  function render() {
    cards = null; // the CPU readings' places (cpumeter.js), found again on the next frame
    lateLanes = new Set();
    lateShown = null; // set on the next frame from what this render drew (lateRendered)
    lateRendered = new Set();
    root.replaceChildren();
    root.classList.remove('frozen');
    padEls = null;
    shown = shownKey();
    masterGr = limiterGr = null;
    if (!song.room) return;
    if (ui.master) {
      root.append(...masterDevices(), chainEnd(L.masterOf(song.room)));
      return;
    }
    if (ui.ret != null) {
      const r = L.returnsOf(song.room)[ui.ret];
      if (r) { root.append(...trackFx(r), chainEnd(r)); return; }
      ui.ret = null;
      shown = shownKey();
    }
    const t = ui.tracks[ui.lane];
    if (!t) return;
    const c = selectedClip();
    // A track inside a frozen group rests (the group's recording plays for it), and is shown
    // as the frozen group's own chain is.
    const inside = L.frozenGroupAbove(ui.tracks, t.lane);
    if (t.frozen || inside != null) {
      // Frozen: the chain is bypassed and greyed, as in Live; it can't be changed until
      // Unfreeze (its recording would no longer match it).
      root.classList.add('frozen');
      const banner = h('div', 'frozen-banner');
      const g = inside != null ? ui.tracks[inside] : null;
      banner.append(h('span', 'frozen-text', g
        ? (L.sendsOnly(t)
          ? `❄ ${t.name} is in ${g.name}, which is frozen: the group plays its recording; this track plays its own into its sends.`
          : `❄ ${t.name} is in ${g.name}, which is frozen: the group plays its recording; this track rests.`)
        : `❄ ${t.name} is frozen: it plays its recording; its instrument and devices${t.group ? ' and its tracks' : ''} are bypassed.`));
      const un = h('button', 'frozen-unfreeze', g ? `Unfreeze ${g.name}` : 'Unfreeze');
      un.onclick = () => change('Unfreeze track', (w, r) => L.setFrozen(w, r, g ? inside : t.lane, null));
      banner.append(un);
      root.append(banner);
      const chain = h('div', 'frozen-chain');
      chain.inert = true;
      chain.append(...trackFx(t));
      root.append(chain, h('div', 'spacer'));
      return;
    }
    if (c) root.append(clipDevice(c));
    root.append(...trackFx(t), chainEnd(t));
  }

  // Called every frame: follows the selected track however it was selected, and moves the meters.
  let specIdle = 0;
  let cards = null;
  // The plug-ins' late cards (M26): a new one (or one gone) renders the panel; else their counts.
  function lateCards() {
    const rows = lateRows(lateLanes);
    const now = [...rows.keys()].sort().join(',');
    // What the render drew, not the status now: a plug-in reported late after the render (its
    // status came between) would otherwise be taken as shown, and its card never drawn.
    if (lateShown == null) lateShown = [...lateRendered].sort().join(',');
    if (now !== lateShown) { if (ui.drag?.kind !== 'move') render(); return; }
    if (!now) return;
    for (const card of root.querySelectorAll('.plug-late[data-key]')) {
      const r = rows.get(card.dataset.key);
      const text = r && lateText(r[0], r[1]);
      if (text && card.firstChild.textContent !== text) card.firstChild.textContent = text;
    }
  }

  function cpuCards(status) {
    const lane = ui.master ? L.MASTER_LANE : ui.ret != null ? L.RETURN_LANE + ui.ret : ui.lane;
    engine.cpuWatch?.(lane);
    if (!cards?.live) {
      const slots = engine.slotsOf?.(lane);
      cards = cardMeters(root, {
        slotOf: (id) => slots?.slot(id) ?? null,
        instrument: (k) => L.isInstrumentKind(k),
        midi: (k) => k === 'midiRack' || L.isMidiKind(k),
      });
    }
    cards.update(status.cpu, lane);
  }

  function meter(status) {
    // Not while a clip is dragged: it may be on its way to a Sampler or a pad here.
    if (shown !== shownKey() && ui.drag?.kind !== 'move') render();
    else if (engine.native) lateCards();
    cpuCards(status);
    lightPads(status);
    if (grMeter) grMeter.style.transform = `scaleX(${Math.min(1, (ui.ret != null ? 0 : status.reductions?.[ui.lane] || 0) / 24)})`;
    // Only while there's sound, plus a second to fall to silence: no FFT for a quiet song.
    const sounding = (status.master?.[0] || 0) + (status.master?.[1] || 0) > 0;
    specIdle = sounding ? 0 : specIdle + 1;
    const eq8 = eq8Spec?.canvas.isConnected ? eq8Spec : null;
    const wanted = (!!ui.master || !!eq8) && specIdle < 60;
    engine.showSpectrum?.(wanted);
    if (wanted && (specCanvas || eq8) && !specBusy) {
      specBusy = true;
      engine.spectrum().then((b) => { specBusy = false; if (b) { drawSpectrum(b); eq8?.spectrum(b); } }, () => { specBusy = false; });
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
