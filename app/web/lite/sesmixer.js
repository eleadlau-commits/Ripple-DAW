// The mixer section under the Session grid, as Live's: under each track's column its sends,
// pan, volume with its meter, and the track activator, solo and arm; under the scene column the
// master's volume and meter. It sits at the bottom of the grid's scroll (sticky), so the clips
// scroll above it, and it shows or hides with the Session's Mixer button (kept on this
// computer). The meters move in the app's one frame, by transform only.

import { knob, dbText, panText } from './knob.js';
import { meterPos } from './fader.js';
import * as L from '../../../core/lite.js';
import { impactMeter } from './cpumeter.js';
import { mixView, sectionShown, openMixMenu, anySolo, unsoloAll } from './mixview.js';
import { sendSlider } from './mixer.js';

export const SES_MIXER_KEY = 'ripple.sessionMixer';

const sendShort = (db) => (db <= -70 ? '-inf' : db.toFixed(1));
const gainOf = (db) => (db <= -70 ? 0 : L.fromDb(db));
const setTransform = (el, t) => { if (el.style.transform !== t) el.style.transform = t; };

function h(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}
const stop = (e) => e.stopPropagation();

// Whether the section shows (on unless turned off on this computer).
export function sessionMixerShown(storage = globalThis.localStorage) {
  try { return storage?.getItem?.(SES_MIXER_KEY) !== '0'; } catch { return true; }
}

// song, engine, change, ui, actions ({ toggleArm(lane), selectLane(lane) }).
export function createSessionMixer({ song, engine, change, ui, actions = {}, storage = globalThis.localStorage }) {
  let shown = sessionMixerShown(storage);
  let meters = []; // { cover(s), peak(status, ch) }
  let arms = []; // { el, lane }: lit from ui.armed each frame
  let impacts = []; // { set(v), cpu(status) }: Performance Impact (cpumeter.js)

  // A volume knob with a meter beside it.
  function volume(get, live, commit, map, stereo = false) {
    const box = h('div', 'sm-vol');
    const meter = h('div', `sm-meter${stereo ? ' stereo' : ''}`);
    const covers = (stereo ? [0, 1] : [0]).map(() => { const bar = h('span'); const c = h('i'); bar.append(c); meter.append(bar); return c; });
    const k = h('span', 'knob sm-gain');
    knob(k, {
      get: () => Math.max(-70, L.toDb(get())), set: (db) => live(L.fromDb(db)), commit: (db) => commit(L.fromDb(db)),
      min: -70, max: 6, step: 0.25, reset: 0, show: dbText, toParam: gainOf,
    });
    k.title = 'Volume: drag up or down, double-click for 0 dB';
    if (map) k.dataset.map = map;
    box.append(meter, k);
    return { el: box, covers };
  }

  // The cell under a track's (or group's, or a return's) column.
  function trackCell(t, returns) {
    const cell = h('div', `ses-mix${t.group ? ' group' : ''}${t.ret ? ' ret' : ''}`);
    cell.style.setProperty('--c', t.color);
    cell.dataset.lane = t.lane;
    cell.onpointerdown = (e) => { if (e.button === 0) { if (t.ret) actions.selectReturn?.(t.index); else actions.selectLane?.(t.lane); } };
    const set = (label, c) => (t.ret ? change(`Return ${label.toLowerCase()}`, (w, r) => L.setReturn(w, r, t.index, c)) : song.setTrack(label, t.lane, c));
    // Sends, a row per return (a return's only to the returns after it).
    const view = mixView();
    const sends = h('div', 'sm-sends');
    sends.dataset.section = 'sends';
    sends.oncontextmenu = (e) => openMixMenu(e, { section: 'sends', sends: true });
    for (const r of sectionShown(view, 'sends') ? returns : []) {
      if (t.ret && r.index <= t.index) continue;
      const k = h('span', 'knob sm-send');
      const i = r.index;
      const value = () => (t.sends[i] > 0 ? Math.max(-70, L.toDb(t.sends[i])) : -70);
      const next = (db) => t.sends.map((v, j) => (j === i ? L.fromDb(db) : v));
      const live = (db) => engine.fx(t.lane, { ...t, sends: next(db) });
      if (view.sendsSliders) sendSlider(k, { get: value, set: live, commit: (db) => set('Send', { sends: next(db) }) });
      else knob(k, { get: value, set: live, commit: (db) => set('Send', { sends: next(db) }), min: -70, max: 0, step: 0.25, reset: -70, show: sendShort, toParam: gainOf });
      k.title = `Send to ${r.key} ${r.name}`;
      const a = L.AUTOMATABLE.find((x) => x.send === i);
      if (a) k.dataset.map = `track:${t.lane}:${a.key}`;
      const row = h('label', 'sm-send-row');
      row.append(h('small', null, r.key), k);
      sends.append(row);
    }
    const pan = h('span', 'knob sm-pan');
    knob(pan, {
      get: () => t.pan * 50, set: (p) => engine.track(t.lane, { ...t, pan: p / 50 }), commit: (p) => set('Pan', { pan: Math.round(p) / 50 }),
      min: -50, max: 50, step: 0.5, reset: 0, show: panText, horizontal: true, toParam: (p) => p / 50,
    });
    pan.title = 'Pan: drag left or right, double-click to centre';
    pan.dataset.map = `track:${t.lane}:pan`;
    const vol = volume(() => t.gain, (g) => engine.track(t.lane, { ...t, gain: g }), (g) => set('Volume', { gain: g }), `track:${t.lane}:gain`);
    meters.push({ covers: vol.covers, peak: t.ret ? (st) => st.returns?.[t.index] || 0 : (st) => st.peaks?.[t.lane] || 0 });
    const btns = h('div', 'sm-btns');
    const act = h('button', `sm-act${t.mute ? '' : ' on'}`, t.ret ? t.key : String(t.lane + 1));
    act.title = t.mute ? 'Track off: click to turn it on' : 'Track on: click to turn it off (mute)';
    act.dataset.map = `track:${t.lane}:mute`;
    act.onpointerdown = stop;
    act.onclick = () => set('Mute', { mute: !t.mute });
    const solo = h('button', `sm-solo${t.solo ? ' on' : ''}`, 'S');
    solo.title = 'Solo';
    solo.dataset.map = `track:${t.lane}:solo`;
    solo.onpointerdown = stop;
    solo.onclick = () => set('Solo', { solo: !t.solo });
    btns.append(act, solo);
    if (!t.group && !t.ret) {
      const arm = h('button', `sm-arm${ui.armed?.has(t.lane) ? ' on' : ''}`, '●');
      arm.title = 'Arm for recording';
      arm.dataset.map = `track:${t.lane}:arm`;
      arm.onpointerdown = stop;
      arm.onclick = () => actions.toggleArm?.(t.lane);
      arms.push({ el: arm, lane: t.lane });
      btns.append(arm);
    }
    const impact = impactMeter();
    impacts.push({ set: impact.set, cpu: t.ret ? (st) => st.cpu?.returns?.[t.index] || 0 : (st) => st.cpu?.tracks?.[t.lane] || 0 });
    cell.oncontextmenu = (e) => openMixMenu(e);
    if (sectionShown(view, 'impact')) impact.el.dataset.section = 'impact';
    cell.append(...[sends, pan, vol.el, sectionShown(view, 'impact') ? impact.el : null, btns].filter(Boolean));
    return cell;
  }

  // The cell under the scene column: the master.
  function masterCell() {
    const cell = h('div', 'ses-mix master');
    const m = L.masterOf(song.room);
    cell.append(h('div', 'sm-name', 'Master'));
    const vol = volume(() => m.gain, (g) => engine.master(g), (g) => change('Master volume', (w, r) => L.setMaster(w, r, { gain: g })), 'master:gain', true);
    meters.push({ covers: vol.covers, peak: (st, ch) => st.master?.[ch] || 0 });
    const impact = impactMeter();
    impacts.push({ set: impact.set, cpu: (st) => st.cpu?.master || 0 });
    // Unsolo all (Live 13's button in the Main track), lit while something is soloed.
    const soloed = anySolo(song.tracks?.() || [], L.returnsOf(song.room));
    const un = h('button', `sm-unsolo${soloed ? ' on' : ''}`, 'Unsolo');
    un.title = soloed ? 'Unsolo all: take every track’s and return’s solo off (one undo step)' : 'Unsolo all: nothing is soloed';
    un.disabled = !soloed;
    un.onpointerdown = stop;
    un.onclick = () => change('Unsolo all', (w, r) => unsoloAll(w, r, (c) => song.rust(c)));
    cell.oncontextmenu = (e) => openMixMenu(e);
    cell.append(...[vol.el, sectionShown(mixView(), 'impact') ? impact.el : null, un].filter(Boolean));
    return cell;
  }

  return {
    get shown() { return shown; },
    setShown(on) {
      shown = on;
      try { storage?.setItem?.(SES_MIXER_KEY, on ? '1' : '0'); } catch { /* private mode */ }
    },
    // The section's cells for the grid's columns `cols`, then the master's (none when hidden).
    cells(cols) {
      meters = [];
      arms = [];
      impacts = [];
      if (!shown || !song.room) return [];
      const returns = L.returnsOf(song.room);
      return [...cols.map((t) => trackCell(t, returns)), masterCell()];
    },
    // Every frame while the Session shows: the meters.
    frame(status = engine.status) {
      if (!shown || !status) return;
      for (const a of arms) { const on = !!ui.armed?.has(a.lane); if (a.el.classList.contains('on') !== on) a.el.classList.toggle('on', on); }
      for (const m of meters) m.covers.forEach((c, ch) => setTransform(c, `scaleY(${(1 - meterPos(m.peak(status, ch))).toFixed(3)})`));
      for (const m of impacts) m.set(m.cpu(status));
    },
  };
}
