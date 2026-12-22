// The first run: a short flow that sets up the audio and MIDI (the ASIO driver and the MIDI
// inputs in the desktop app, the audio output in the browser), then starts a song from a
// template (templates/); a six-step tour of the app that can be skipped and taken again from
// the palette; and What's new, read from the CHANGELOG.
//
// It shows once per computer (the setting `ripple-lite:firstrun`), never when a song is handed
// over (?from=flowstate) or the sample song asked for (?demo), nor with ?nofirstrun; ?firstrun
// shows it anyway. The check scripts open ?demo, so they never meet it.

import { TEMPLATES } from './templates/index.js';
import { audioInUse } from './report.js';

export const KEYS = { done: 'ripple-lite:firstrun', tour: 'ripple-lite:tour', seen: 'ripple-lite:news-seen', sink: 'ripple-lite:sink' };

// ---- Rules (tested in firstrun.test.mjs) ----

// Whether the first-run flow shows for this page's address and this computer's settings.
export function firstRunWanted(search, store) {
  const q = new URLSearchParams(search || '');
  if (q.has('firstrun')) return true;
  if (q.has('demo') || q.has('from') || q.has('nofirstrun')) return false;
  return read(store, KEYS.done) !== 'done';
}

// Whether the page may show things on its own at start (What's new after an update): not for
// a hand-over, the sample song or a check script.
export function quietStart(search) {
  const q = new URLSearchParams(search || '');
  return q.has('demo') || q.has('from') || q.has('nofirstrun');
}

const read = (store, key) => { try { return store?.getItem(key) ?? null; } catch { return null; } };
const write = (store, key, v) => { try { store?.setItem(key, v); } catch { /* private mode */ } };

// The CHANGELOG as [{ title, items: [text] }], newest first: each `## ` heading a release, each
// `- ` line under it a change (a line indented under one continues it). The rest is skipped.
export function parseChangelog(text) {
  const out = [];
  let cur = null;
  for (const raw of String(text || '').split(/\r?\n/)) {
    const line = raw.trimEnd();
    if (line.startsWith('## ')) { cur = { title: line.slice(3).trim(), items: [] }; out.push(cur); continue; }
    if (!cur) continue;
    const item = /^[-*] (.*)$/.exec(line);
    if (item) cur.items.push(item[1].trim());
    else if (/^\s+\S/.test(line) && cur.items.length) cur.items[cur.items.length - 1] += ` ${line.trim()}`;
  }
  return out.filter((e) => e.title);
}

// The releases newer than the one last seen (all of them when none was seen; none when the
// seen one is the newest).
export function unseen(entries, seen) {
  if (!seen) return entries.slice();
  const i = entries.findIndex((e) => e.title === seen);
  return i < 0 ? entries.slice() : entries.slice(0, i);
}

// The tour: what each step points at (a selector, or several: the first showing wins), its
// title and its words.
export const TOUR = [
  { at: '.transport', title: 'Play and record', text: 'Space plays and stops. Arm a track, then R records.' },
  { at: '#stage', title: 'Arrangement', text: 'Your song on a timeline. Drag clips to move them. Double-click an instrument track for a MIDI clip.' },
  { at: '#browser-btn', title: 'Browser', text: 'Sounds, devices and samples. Drag one onto a track.' },
  { at: '#session-btn', title: 'Session View', text: 'Launch loops and scenes to try ideas. Tab switches views.' },
  { at: '#devices', title: 'Devices', text: 'The selected track’s instrument and effects. + adds one.' },
  { at: '#palette-btn', title: 'Every command', text: 'Ctrl+K finds any command, this tour and What’s new too.' },
];

// The desktop app's devices for the picker, [{ key, label, driver }], from what it said as it
// started (or on Refresh): its list with labels, else just the keys (an older app).
export function deviceOptions(info = {}) {
  if (Array.isArray(info.deviceList) && info.deviceList.length) return info.deviceList.map((d) => ({ key: d.key, label: d.label || d.key, driver: d.driver || 'asio' }));
  const keys = Array.isArray(info.devices) ? info.devices : [];
  return keys.map((k) => (k.startsWith('WASAPI: ') ? { key: k, label: `${k.slice(8)} (Windows audio)`, driver: 'wasapi' } : { key: k, label: k, driver: 'asio' }));
}

// The element a tour step points at: the first of its selectors that shows wholly inside the
// window; else the nearest showing ancestor of the first (a control tucked away in a menu or
// past the window's edge: its group, or the bar), when it is small enough to point at; else
// none, and the bubble sits in the middle.
export function tourTarget(at, doc = document, W = innerWidth, H = innerHeight) {
  const list = Array.isArray(at) ? at : [at];
  const inside = (e) => {
    if (!e?.getClientRects().length) return false;
    const r = e.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && r.left >= 0 && r.top >= 0 && r.right <= W + 0.5 && r.bottom <= H + 0.5;
  };
  for (const sel of list) { const e = doc.querySelector(sel); if (inside(e)) return e; }
  for (let e = doc.querySelector(list[0])?.parentElement; e && e !== doc.body; e = e.parentElement) {
    if (!inside(e)) continue;
    const r = e.getBoundingClientRect();
    return r.width * r.height <= W * H * 0.25 ? e : null;
  }
  return null;
}

// ---- The page ----

const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};
const button = (text, cls, fn) => { const b = el('button', cls, text); b.type = 'button'; b.onclick = fn; return b; };

// { engine, midi, openTemplate(id) → Promise, toast, store?, changelog? (its URL) }
export function createFirstRun({ engine, midi, openTemplate, toast, store = globalThis.localStorage, changelog = new URL('../../../CHANGELOG.md', import.meta.url).href }) {
  let flow = null; // the flow's scrim while it shows
  let tour = null; // { i, root } while the tour shows
  let news = null; // What's new's scrim while it shows

  // Keys go to whichever of these shows, not to the song.
  function keys(e) {
    if (tour) {
      e.stopPropagation();
      if (e.key === 'Escape') { e.preventDefault(); endTour(); }
      else if (e.key === 'ArrowRight' || e.key === 'Enter') { e.preventDefault(); stepTour(1); }
      else if (e.key === 'ArrowLeft') { e.preventDefault(); stepTour(-1); }
      return;
    }
    const open = news || flow;
    if (!open) return;
    e.stopPropagation();
    if (e.key === 'Escape') { e.preventDefault(); if (news) closeNews(); else skipFlow(); }
  }
  window.addEventListener('keydown', keys, true);

  // ---- The flow ----

  function scrim(cls) {
    const s = el('div', `fr-scrim ${cls}`);
    s.setAttribute('role', 'dialog');
    s.setAttribute('aria-modal', 'true');
    document.body.append(s);
    return s;
  }

  // Shows the flow from its first step (`only: 'audio'`: just the audio and MIDI step, from
  // the palette).
  // `at: 'start'`: straight to the templates (New song from a template).
  function open({ only = null, at = null } = {}) {
    closeFlow();
    flow = scrim('fr-flow');
    flow.dataset.only = only || '';
    flow.dataset.at = at || '';
    if (at === 'start') startStep(); else audioStep();
    return flow;
  }

  function card(step, title, sub) {
    flow.replaceChildren();
    const c = el('div', 'fr-card');
    c.dataset.step = step;
    const head = el('div', 'fr-head');
    const logo = el('img', 'fr-logo');
    logo.src = 'brand/ripple-workspace-wordmark-light.svg';
    logo.alt = 'Ripple Workspace';
    head.append(logo);
    if (!flow.dataset.only && !flow.dataset.at) {
      const dots = el('div', 'fr-dots');
      for (const s of ['audio', 'start']) dots.append(el('i', s === step ? 'on' : ''));
      head.append(dots);
    }
    c.append(head, el('h2', 'fr-title', title));
    if (sub) c.append(el('p', 'fr-sub', sub));
    flow.append(c);
    return c;
  }

  function audioStep() {
    const native = !!engine.native;
    const c = card('audio', native ? 'Audio and MIDI' : 'Audio', native ? 'Pick your audio interface and the MIDI inputs to play from.' : 'Pick where the sound goes. Ripple plays at 48 kHz.');
    const body = el('div', 'fr-body');
    c.append(body);
    if (native) { driverPicker(body); midiInputs(body); } else { outputPicker(body); webMidi(body); }
    inUse(body);
    const row = el('div', 'fr-row');
    if (flow.dataset.only) row.append(button('Done', 'on fr-next', closeFlow));
    else row.append(button('Skip setup', 'ghost fr-skip', skipFlow), button('Next', 'on fr-next', startStep));
    c.append(row);
    c.querySelector('.fr-next').focus();
  }

  // The desktop app: its audio devices (ASIO drivers first, then Windows audio, WASAPI; the
  // app lists them before it opens one) and the one open now, a Refresh for one plugged in
  // since, and why a pick didn't open. The rules are the app's (ripple-native audio_devices.rs).
  function driverPicker(body) {
    const info = globalThis.__RIPPLE_NATIVE__ || {};
    const field = el('label', 'fr-field');
    field.append(el('span', '', 'Audio device'));
    const line = el('div', 'fr-inline');
    const sel = el('select', 'fr-driver');
    const note = el('small', 'fr-note');
    const fill = () => {
      sel.replaceChildren();
      const list = deviceOptions(info);
      for (const d of list.length ? list : [{ key: info.device || '', label: info.device || 'No audio device found' }]) {
        const o = el('option', '', d.label);
        o.value = d.key;
        o.selected = d.key === info.device;
        sel.append(o);
      }
      sel.disabled = list.length < 2;
      if (!list.length) note.textContent = 'No audio device found. Plug one in and Refresh, or install your interface’s ASIO driver.';
    };
    fill();
    sel.onchange = async () => {
      sel.disabled = true;
      note.classList.remove('bad');
      note.textContent = 'Opening…';
      const r = await engine.ask({ type: 'audiodevice', name: sel.value });
      sel.disabled = false;
      if (r?.route) info.route = r.route;
      if (r?.error) { note.textContent = r.error; note.classList.add('bad'); sel.value = r.name || info.device || sel.value; return; }
      info.device = r?.name || sel.value;
      note.textContent = `${sel.selectedOptions[0]?.textContent || info.device} is open.`;
    };
    const refresh = button('Refresh', 'ghost fr-refresh', async () => {
      refresh.disabled = true;
      const r = await engine.ask({ type: 'audiodevices' });
      refresh.disabled = false;
      if (r?.devices) { info.devices = r.devices; info.deviceList = r.deviceList; }
      if (r?.device) info.device = r.device;
      note.classList.remove('bad');
      note.textContent = '';
      fill();
    });
    line.append(sel, refresh);
    field.append(line, note);
    // Why a device didn't open when the app started (the one asked for, then the next).
    const errors = Array.isArray(info.openErrors) ? info.openErrors : [];
    if (errors.length) { note.textContent = errors.join(' '); note.classList.add('bad'); }
    body.append(field);
    // Where the sound goes: the device, its driver, the outputs (and that ASIO doesn't play
    // through the PC's speakers). The app says it; kept current.
    const route = el('small', 'fr-note fr-route');
    body.append(route);
    const show = () => {
      if (!route.isConnected && route.dataset.filled) return;
      route.dataset.filled = '1';
      route.textContent = engine.status?.audio?.route || info.route || '';
      setTimeout(show, 500);
    };
    show();
  }

  // The line that says what actually plays: the driver and the buffer it runs at (the desktop
  // app measures it), or the browser's output and its latency. Kept current while it shows.
  function inUse(body) {
    const line = el('small', 'fr-note fr-inuse');
    body.prepend(line);
    const fill = () => {
      if (!line.isConnected && line.dataset.filled) return;
      line.dataset.filled = '1';
      const sel = flow?.querySelector('.fr-output');
      const output = sel && sel.value ? sel.selectedOptions[0]?.textContent : '';
      line.textContent = audioInUse({ native: !!engine.native, info: globalThis.__RIPPLE_NATIVE__ || {}, audio: engine.status?.audio, ctx: engine.native ? null : engine.ctx, output });
      setTimeout(fill, 500);
    };
    fill();
  }

  // The desktop app's MIDI inputs, each on or off (the app keeps the choice).
  function midiInputs(body) {
    const box = el('div', 'fr-field fr-midi');
    box.append(el('span', '', 'MIDI inputs'));
    const list = el('div', 'fr-checks');
    box.append(list);
    body.append(box);
    let key = '';
    const fill = () => {
      if (!list.isConnected) return;
      const m = engine.status?.midi || {};
      const inputs = Array.isArray(m.inputs) ? m.inputs : [];
      const off = new Set(Array.isArray(m.off) ? m.off : []);
      const k = JSON.stringify([inputs, [...off]]);
      if (k !== key) {
        key = k;
        list.replaceChildren();
        if (!inputs.length) list.append(el('small', 'fr-note', 'No MIDI inputs found. Plug one in and it shows here.'));
        for (const name of inputs) {
          const l = el('label', 'fr-check');
          const cb = el('input');
          cb.type = 'checkbox';
          cb.checked = !off.has(name);
          cb.dataset.input = name;
          cb.onchange = () => {
            const now = [...list.querySelectorAll('input[data-input]')].filter((x) => !x.checked).map((x) => x.dataset.input);
            engine.send({ type: 'midiinputs', off: now });
          };
          l.append(cb, el('span', '', name));
          list.append(l);
        }
      }
      setTimeout(fill, 500);
    };
    fill();
  }

  // The browser: its audio outputs (named once the page may know them), kept on this computer.
  function outputPicker(body) {
    const field = el('label', 'fr-field');
    field.append(el('span', '', 'Audio output'));
    const sel = el('select', 'fr-output');
    const def = el('option', '', 'System default');
    def.value = '';
    sel.append(def);
    const note = el('small', 'fr-note');
    const canPick = typeof AudioContext !== 'undefined' && 'setSinkId' in AudioContext.prototype;
    if (!canPick) { sel.disabled = true; note.textContent = 'This browser plays through the system’s output.'; }
    navigator.mediaDevices?.enumerateDevices?.().then((list) => {
      let n = 0;
      for (const d of list.filter((x) => x.kind === 'audiooutput' && x.deviceId !== 'default' && x.deviceId !== 'communications')) {
        const o = el('option', '', d.label || `Output ${++n}`);
        o.value = d.deviceId;
        sel.append(o);
      }
      sel.value = read(store, KEYS.sink) || '';
      if (sel.value !== (read(store, KEYS.sink) || '')) sel.value = '';
    }).catch(() => {});
    sel.onchange = async () => {
      write(store, KEYS.sink, sel.value);
      const ok = await applyOutput();
      note.textContent = ok === false ? 'That output can’t be used now.' : '';
    };
    const test = button('Play a test sound', 'ghost fr-test', () => testTone());
    field.append(sel, note);
    body.append(field, test);
  }

  // The browser's MIDI: Web MIDI asks for permission, then every input plays the armed track.
  function webMidi(body) {
    const box = el('div', 'fr-field fr-midi');
    box.append(el('span', '', 'MIDI'));
    const line = el('div', 'fr-inline');
    const note = el('small', 'fr-note', 'Every MIDI input plays the armed track.');
    const show = (access) => {
      const names = access ? [...access.inputs.values()].map((i) => i.name || i.id) : [];
      note.textContent = !access ? 'MIDI isn’t available in this browser.' : names.length ? `Found: ${names.join(', ')}` : 'No MIDI inputs found. Plug one in.';
    };
    if (navigator.requestMIDIAccess) line.append(button('Connect MIDI', 'fr-connect', async () => show(await midi?.connect?.())));
    else note.textContent = 'MIDI isn’t available in this browser. The computer keyboard plays notes (Ctrl+Shift+K).';
    line.append(note);
    box.append(line);
    body.append(box);
  }

  // A short, quiet A440 through the chosen output.
  async function testTone() {
    try {
      await engine.start();
      await applyOutput();
      const ctx = engine.ctx;
      if (!ctx) return;
      await ctx.resume?.();
      const o = ctx.createOscillator(), g = ctx.createGain();
      const t = ctx.currentTime;
      o.frequency.value = 440;
      g.gain.setValueAtTime(0, t);
      g.gain.linearRampToValueAtTime(0.15, t + 0.02);
      g.gain.setValueAtTime(0.15, t + 0.35);
      g.gain.linearRampToValueAtTime(0, t + 0.45);
      o.connect(g).connect(ctx.destination);
      o.start(t);
      o.stop(t + 0.5);
    } catch { /* no output */ }
  }

  // Sends the browser's sound to the output chosen on this computer, once the engine runs.
  async function applyOutput() {
    const id = read(store, KEYS.sink) || '';
    const ctx = engine.native ? null : engine.ctx;
    if (!ctx?.setSinkId || (ctx.sinkId || '') === id) return null;
    try { await ctx.setSinkId(id); return true; } catch { return false; }
  }

  function startStep() {
    const c = card('start', 'Start with', 'Pick a template. You can change everything.');
    const grid = el('div', 'fr-templates');
    for (const t of TEMPLATES) {
      const b = el('button', `fr-template fr-t-${t.id}`);
      b.type = 'button';
      b.dataset.template = t.id;
      b.append(el('span', 'fr-art'), el('b', '', t.name), el('small', '', t.about));
      b.onclick = () => pick(t.id, b);
      grid.append(b);
    }
    c.append(grid);
    const row = el('div', 'fr-row');
    row.append(flow.dataset.at ? button('Cancel', 'ghost fr-back', closeFlow) : button('Back', 'ghost fr-back', audioStep));
    c.append(row);
    grid.querySelector('button').focus();
  }

  async function pick(id, b) {
    for (const x of flow.querySelectorAll('.fr-template')) x.disabled = true;
    b.classList.add('busy');
    try {
      // false: not opened (the open song has unsaved changes the person kept).
      if (await openTemplate(id, true) === false) {
        for (const x of flow?.querySelectorAll('.fr-template') || []) x.disabled = false;
        b.classList.remove('busy');
        return;
      }
    } catch (e) {
      toast?.(e.message);
    }
    write(store, KEYS.done, 'done');
    write(store, KEYS.seen, (await newsEntries())[0]?.title || '');
    closeFlow();
    if (read(store, KEYS.tour) !== 'done') startTour();
  }

  // Skipped: an empty song, and the flow doesn't come back (the tour stays in the palette).
  function skipFlow() {
    if (flow?.dataset.only || flow?.dataset.at) return closeFlow();
    write(store, KEYS.done, 'done');
    newsEntries().then((e) => write(store, KEYS.seen, e[0]?.title || ''));
    closeFlow();
  }
  function closeFlow() { flow?.remove(); flow = null; }

  // ---- The tour ----

  function startTour(at = 0) {
    endTour(false);
    const root = el('div', 'fr-tour');
    root.append(el('div', 'fr-spot'));
    const bubble = el('div', 'fr-bubble');
    bubble.setAttribute('role', 'dialog');
    root.append(bubble);
    document.body.append(root);
    tour = { i: at, root };
    showStep();
    window.addEventListener('resize', place);
  }

  function showStep() {
    const s = TOUR[tour.i];
    const b = tour.root.querySelector('.fr-bubble');
    b.replaceChildren();
    b.append(el('small', 'fr-count', `${tour.i + 1} of ${TOUR.length}`), el('h3', '', s.title), el('p', '', s.text));
    const row = el('div', 'fr-row');
    row.append(button('Skip tour', 'ghost fr-tour-skip', () => endTour()));
    if (tour.i > 0) row.append(button('Back', 'ghost fr-tour-back', () => stepTour(-1)));
    const last = tour.i === TOUR.length - 1;
    row.append(button(last ? 'Done' : 'Next', 'on fr-tour-next', () => stepTour(1)));
    b.append(row);
    tour.root.dataset.step = tour.i;
    place();
    b.querySelector('.fr-tour-next').focus();
  }

  // The spotlight on the step's element (the window's middle when it isn't showing), and the
  // bubble beside it, kept inside the window.
  function place() {
    if (!tour) return;
    const spot = tour.root.querySelector('.fr-spot'), b = tour.root.querySelector('.fr-bubble');
    const W = innerWidth, H = innerHeight, pad = 6;
    const target = tourTarget(TOUR[tour.i].at, document, W, H);
    const r = target ? target.getBoundingClientRect() : null;
    tour.root.dataset.target = target ? (target.id ? `#${target.id}` : target.className || target.tagName) : '';
    if (r && r.width && r.height) {
      const x = Math.max(4, r.left - pad), y = Math.max(4, r.top - pad);
      const w = Math.min(W - 8, r.right + pad) - x, h = Math.min(H - 8, r.bottom + pad) - y;
      Object.assign(spot.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px`, opacity: 1 });
      const bw = 300, bh = b.offsetHeight || 150;
      // Below when there's room, else above, else inside (a big panel).
      let top = y + h + 12 + bh < H ? y + h + 12 : y - 12 - bh > 0 ? y - 12 - bh : y + 16;
      let left = Math.min(Math.max(12, x + w / 2 - bw / 2), W - bw - 12);
      if (top === y + 16) left = Math.min(Math.max(12, x + 16), W - bw - 12);
      Object.assign(b.style, { left: `${left}px`, top: `${top}px` });
    } else {
      Object.assign(spot.style, { left: `${W / 2}px`, top: `${H / 2}px`, width: '0px', height: '0px', opacity: 0 });
      Object.assign(b.style, { left: `${W / 2 - 150}px`, top: `${H / 2 - 80}px` });
    }
  }

  function stepTour(d) {
    if (!tour) return;
    const i = tour.i + d;
    if (i < 0) return;
    if (i >= TOUR.length) return endTour();
    tour.i = i;
    showStep();
  }

  // Ends the tour (skipped or finished): it doesn't start on its own again.
  function endTour(keep = true) {
    if (!tour) return;
    tour.root.remove();
    tour = null;
    window.removeEventListener('resize', place);
    if (keep) write(store, KEYS.tour, 'done');
  }

  // ---- What's new ----

  let entries = null;
  async function newsEntries() {
    if (entries) return entries;
    try {
      const r = await fetch(changelog, { cache: 'no-cache' });
      entries = r.ok ? parseChangelog(await r.text()) : [];
    } catch { entries = []; }
    return entries;
  }

  async function openNews() {
    closeNews();
    news = scrim('fr-news');
    const c = el('div', 'fr-card fr-news-card');
    const head = el('div', 'fr-head');
    head.append(el('h2', 'fr-title', 'What’s new'), button('×', 'ghost fr-close', closeNews));
    c.append(head);
    const list = el('div', 'fr-releases');
    c.append(list);
    news.append(c);
    news.onclick = (e) => { if (e.target === news) closeNews(); };
    const all = await newsEntries();
    if (!news) return;
    const fresh = new Set(unseen(all, read(store, KEYS.seen)).map((e) => e.title));
    if (!all.length) list.append(el('p', 'fr-sub', 'The list of changes can’t be read here.'));
    all.forEach((e, i) => {
      const d = el('details', `fr-release${fresh.has(e.title) ? ' new' : ''}`);
      d.open = i === 0;
      const sum = el('summary', '', e.title);
      if (fresh.has(e.title)) sum.append(el('span', 'fr-badge', 'New'));
      const ul = el('ul');
      for (const it of e.items) ul.append(el('li', '', it));
      d.append(sum, ul);
      list.append(d);
    });
    if (all[0]) write(store, KEYS.seen, all[0].title);
    c.querySelector('.fr-close').focus();
  }
  function closeNews() { news?.remove(); news = null; }

  // After an update (the newest release isn't the one last seen): a note with a button.
  async function offerNews() {
    const all = await newsEntries();
    if (!all.length || read(store, KEYS.seen) === all[0].title) return false;
    if (!read(store, KEYS.seen)) { write(store, KEYS.seen, all[0].title); return false; }
    const t = document.getElementById('toast');
    if (!t) return false;
    t.textContent = `Updated: ${all[0].title}`;
    const b = el('button', 'small toast-action', 'What’s new');
    b.onclick = () => { t.classList.remove('show', 'has-action'); openNews(); };
    t.append(' ', b);
    t.classList.add('show', 'has-action');
    setTimeout(() => t.classList.remove('show', 'has-action'), 8000);
    return true;
  }

  // At start: the flow on a first run, else What's new after an update (never in a check).
  function start(search = location.search) {
    if (firstRunWanted(search, store)) { open(); return 'flow'; }
    if (!quietStart(search)) offerNews();
    return null;
  }

  return {
    start,
    open,
    tour: (at = 0) => startTour(at),
    news: openNews,
    applyOutput,
    get showing() { return flow ? 'flow' : tour ? 'tour' : news ? 'news' : null; },
  };
}
