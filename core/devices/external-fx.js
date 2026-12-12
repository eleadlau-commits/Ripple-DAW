// External Audio Effect (engine src/kinds/external_fx.rs, code 69): the track's sound goes
// out of the audio interface's outputs to a hardware processor and comes back through its
// inputs, with a gain each way, Dry/Wet and a phase invert, as Live's device of the same name.
// The card's Ping measures the round trip (a 63-frame maximum-length sequence and a
// cross-correlation) and saves it as the device's latency, which delay compensation counts on;
// Hardware Latency sets it by hand, in ms or samples. The desktop app only: in the browser the
// sound passes through (held back by its latency, so the mix stays aligned).
//
//   externalFx { audioTo: '3/4' | '3' | null, audioFrom: same, gainOut, gainIn (dB), mix (0..1),
//                invert, latency (frames), latencyUnit: 'ms' | 'samples' }
//
// Also the helpers the External Instrument shares (external-instrument.js): the interface's
// channel choices, the keys the engine's meters are found by, the ping's round trip.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("External Audio
// Effect", "External Instrument"); m-sequences: Golomb, Shift Register Sequences (1967).

import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { cardOf, db, pct } from './kit6.js';

export const SR = 48000;
export const MAX_LATENCY = 9600; // ripple_engine::external::MAX_LATENCY (200 ms)
export const GAIN_MIN = -70;
export const GAIN_MAX = 24;
export const LATENCY_UNITS = ['ms', 'samples'];

// ---- The interface's channels ----

// A channel choice: '3/4' (a pair from output or input 3) or '3' (one), as { ch (0-based),
// stereo }, or null for none.
export function channelOf(v) {
  if (typeof v !== 'string') return null;
  const m = /^(\d{1,2})(?:\/(\d{1,2}))?$/.exec(v);
  if (!m) return null;
  const a = Number(m[1]);
  if (a < 1 || a > 32) return null;
  if (m[2] != null && (Number(m[2]) !== a + 1 || a % 2 !== 1)) return null;
  return { ch: a - 1, stereo: m[2] != null };
}
// A saved choice held to what it can be (null when it isn't one).
export const choiceOf = (v) => (channelOf(v) ? v : null);
// The choices for an interface with `count` channels: the pairs, then each one alone.
export function channelChoices(count) {
  const n = clamp(Math.floor(num(count, 2)), 0, 32);
  const pairs = [];
  for (let c = 1; c + 1 <= n; c += 2) pairs.push(`${c}/${c + 1}`);
  const ones = [];
  for (let c = 1; c <= n; c++) ones.push(String(c));
  return [...pairs, ...ones];
}
export const channelName = (v) => (v == null ? 'None' : channelOf(v)?.stereo ? v : `${v} (mono)`);
// The engine's two numbers for a choice: first channel (-1 none) and whether it is a pair.
export const channelFloats = (v) => {
  const c = channelOf(v);
  return c ? [c.ch, c.stereo ? 1 : 0] : [-1, 1];
};

// ---- Keys ----

// FNV-1a of a string's UTF-8 bytes, never 0: ripple_engine::external::key_of.
export function keyOf(s) {
  const bytes = new TextEncoder().encode(String(s ?? ''));
  let h = 0x811c9dc5;
  for (const b of bytes) {
    h ^= b;
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return Math.max(1, h >>> 0);
}
// A key as two numbers of 16 bits (ripple_engine::external::key_floats); 0 0 for none.
export const keyFloats = (k) => [Math.floor((k >>> 0) / 65536), (k >>> 0) & 0xffff];

// ---- Latency ----

export const latencyOf = (x) => clamp(Math.round(num(x, 0)), 0, MAX_LATENCY);
export const latencyShow = (frames, unit) => (unit === 'samples' ? `${Math.round(frames)} smp` : `${(frames / (SR / 1000)).toFixed(2)} ms`);
// A new ping's number (a whole number that differs from the last).
let lastPing = 0;
export function nextPing() {
  let p = (Math.floor(Date.now() / 7) % 2000000000) + 1;
  if (p <= lastPing) p = lastPing + 1;
  lastPing = p;
  return p;
}
// Asks the desktop app's device with `key` for ping `p` (external.rs Msg::Externalping).
export function askPing(engine, key, p) {
  engine?.send?.({ type: 'externalping', key, ping: p });
}
// What a meter's ping result says: the round trip in frames, or why there is none.
export function pingReport(result) {
  if (result == null) return null;
  if (result < 0) return { ok: false, text: 'Nothing came back: check the cables and Audio From' };
  return { ok: true, frames: result, text: `Round trip ${latencyShow(result, 'ms')} (${result} samples)` };
}

// The device's meter in the desktop app's status (null in the browser or before one shows).
export const meterOf = (status, key) => status?.external?.meters?.find((m) => m.key === key) ?? null;

export function externalFxOf(x) {
  return {
    on: x?.on !== false,
    audioTo: choiceOf(x?.audioTo ?? null),
    audioFrom: choiceOf(x?.audioFrom ?? null),
    gainOut: clamp(num(x?.gainOut, 0), GAIN_MIN, GAIN_MAX),
    gainIn: clamp(num(x?.gainIn, 0), GAIN_MIN, GAIN_MAX),
    mix: clamp(num(x?.mix, 1), 0, 1),
    invert: !!x?.invert,
    latency: latencyOf(x?.latency),
    latencyUnit: pick(LATENCY_UNITS, x?.latencyUnit, 'ms'),
  };
}

// The engine's numbers (ExternalFxSettings::from_floats), its key from its song-unique key (its
// uid; ids are unique only within a track).
export function externalFxFloats(s, id) {
  return [
    s.on ? 1 : 0, ...channelFloats(s.audioTo), ...channelFloats(s.audioFrom),
    s.gainOut, s.gainIn, s.mix, s.invert ? 1 : 0, s.latency, ...keyFloats(keyOf(id)),
  ];
}

// ---- The card's shared pieces (the instrument's card uses them too) ----

// A chooser of the interface's channels (`count` of them): a <select> that calls `pick(value)`.
export function channelSelect(h, label, value, count, onPick, hint) {
  const box = h('label', 'param ext-route');
  box.append(h('small', null, label));
  const sel = h('select', 'ext-select');
  sel.title = hint;
  const list = channelChoices(count);
  if (value != null && !list.includes(value)) list.push(value);
  for (const v of [null, ...list]) {
    const o = h('option', null, channelName(v));
    o.value = v ?? '';
    if (v === value) o.selected = true;
    sel.append(o);
  }
  sel.onchange = (e) => { e.stopPropagation(); onPick(sel.value || null); };
  box.append(sel);
  return box;
}

// A peak meter (a bar that lights to the level, red at full scale).
export function peakBar(h, label) {
  const box = h('div', 'ext-peak');
  box.append(h('small', null, label));
  const bar = h('div', 'ext-peak-bar');
  const fill = h('div', 'ext-peak-fill');
  bar.append(fill);
  box.append(bar);
  return {
    el: box,
    set(v) {
      const dbv = v > 0 ? 20 * Math.log10(v) : -90;
      fill.style.width = `${clamp((dbv + 60) / 60, 0, 1) * 100}%`;
      fill.style.background = v >= 1 ? '#e0605a' : v >= 0.7 ? '#e0c45a' : '#7ee081';
      box.title = `${label}: ${v > 0 ? `${dbv.toFixed(1)} dB` : '-inf'} peak`;
    },
  };
}

// Watches the desktop app's status for this device's meter while `el` is on the page: `each`
// gets the meter (or null) about 8 times a second.
export function watchMeter(engine, el, key, each) {
  const tick = () => {
    if (!el.isConnected) { clearInterval(timer); return; }
    each(meterOf(engine?.status, key));
  };
  const timer = setInterval(tick, 125);
  queueMicrotask(tick);
  return () => clearInterval(timer);
}

// The last ping's report by device key, so the card (made again when the result is saved)
// still shows it.
const reports = new Map();

// The latency row: the value in ms or samples, the unit's switch, and Ping. `ping()` starts
// one and returns its number; `measured(frames)` saves a result; `key` is the device's.
export function latencyRow(kit, x, knob, opts) {
  const { h, engine } = kit;
  const native = !!engine?.native;
  const lat = knob('Latency', 'latency', {
    min: 0, max: MAX_LATENCY, step: 0.25, reset: 0,
    show: (v) => latencyShow(v, x.latencyUnit),
  });
  lat.title = 'Hardware Latency: the round trip through the interface and the hardware. Ping measures it';
  const unit = h('button', 'dev-on text ext-unit', x.latencyUnit === 'samples' ? 'smp' : 'ms');
  unit.title = 'Show the latency in ms or samples';
  unit.dataset.flag = 'latencyUnit';
  unit.onclick = (e) => { e.stopPropagation(); opts.unit(x.latencyUnit === 'samples' ? 'ms' : 'samples'); };
  const ping = h('button', 'dev-on text ext-ping', 'Ping');
  ping.dataset.ping = '';
  const note = h('small', 'dev-note ext-ping-note', native ? reports.get(opts.key) ?? '' : 'Needs the desktop app');
  ping.disabled = !native;
  ping.title = native
    ? 'Measures the round trip: a short burst goes out of Audio To and the time it takes to come back in is saved as the latency'
    : 'Ping measures the round trip in Ripple Workspace for Windows';
  let waiting = 0;
  ping.onclick = (e) => {
    e.stopPropagation();
    if (!opts.ready()) { note.textContent = opts.notReady; return; }
    waiting = opts.ping();
    note.textContent = 'Listening…';
    ping.classList.add('on');
  };
  return {
    els: [lat, unit, ping, note],
    // A meter from the status: finishes the ping it waits for.
    meter(m) {
      if (!waiting || !m || m.ping !== waiting) return;
      waiting = 0;
      ping.classList.remove('on');
      const r = pingReport(m.result);
      note.textContent = r.text;
      reports.set(opts.key, r.text);
      if (r.ok) opts.measured(r.frames);
    },
  };
}

function card(kit) {
  const { h, engine, group, buttons } = kit;
  return cardOf(kit, 'External Audio Effect', 'external-fx', (x, k, { commit }) => {
    const native = !!engine?.native;
    const ext = engine?.status?.external;
    const outs = ext?.outs || engine?.status?.audio?.outputs || 2;
    const ins = ext?.ins || engine?.status?.audio?.inputs || 2;
    const key = keyOf(x.uid || x.id);
    const to = channelSelect(h, 'Audio To', x.audioTo, outs, (v) => commit('External Audio Effect: Audio To', 'audioTo', v),
      'The interface’s outputs that feed the hardware');
    to.dataset.route = 'audioTo';
    const from = channelSelect(h, 'Audio From', x.audioFrom, ins, (v) => commit('External Audio Effect: Audio From', 'audioFrom', v),
      'The interface’s inputs the hardware comes back on');
    from.dataset.route = 'audioFrom';
    const outPeak = peakBar(h, 'Out'), inPeak = peakBar(h, 'In');
    const row = latencyRow(kit, x, k.num, {
      unit: (u) => commit('External Audio Effect: latency unit', 'latencyUnit', u),
      ready: () => x.on && x.audioTo != null && x.audioFrom != null,
      notReady: 'Choose Audio To and Audio From first',
      key,
      ping: () => { const p = nextPing(); askPing(engine, key, p); return p; },
      measured: (f) => commit('External Audio Effect: Ping', 'latency', f),
    });
    const routes = group('Hardware', to, outPeak.el,
      k.num('Gain', 'gainOut', { min: GAIN_MIN, max: GAIN_MAX, step: 0.1, reset: 0, show: db }),
      from, inPeak.el,
      k.num('Gain', 'gainIn', { min: GAIN_MIN, max: GAIN_MAX, step: 0.1, reset: 0, show: db }));
    const mix = group('Mix', k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      buttons(k.flag('Invert', 'invert', 'Flip the phase of what comes back')));
    const lat = group('Latency', ...row.els);
    const note = native ? null : h('small', 'dev-note ext-desktop', 'External devices need the desktop app (the audio interface). Here the sound passes through.');
    if (native) {
      queueMicrotask(() => watchMeter(engine, routes, key, (m) => {
        outPeak.set(m?.out ?? 0);
        inPeak.set(m?.in ?? 0);
        row.meter(m);
      }));
    }
    return [routes, mix, lat, note];
  });
}

export default registerDevice({
  key: 'externalFx',
  about: 'Sends the track’s sound out of your audio interface to a hardware effect and brings it back through the interface’s inputs. Set the gain each way, Dry/Wet and phase. Ping measures the round trip so delay compensation keeps the hardware in time. It works in the desktop app; in the browser the sound passes through.',
  kind: {
    code: 69, name: 'External Audio Effect', role: 'audio', settings: (x) => externalFxOf(x),
    // ExternalFxSettings::from_floats order (the choices, the ping and the key from `floats`).
    layout: ['on', 'audioTo', 'audioTo', 'audioFrom', 'audioFrom', 'gainOut', 'gainIn', 'mix', 'invert', 'latency', 'id', 'id'],
    params: [
      kp('gainOut', 'External Audio Effect gain out', GAIN_MIN, GAIN_MAX, 'dB'),
      kp('gainIn', 'External Audio Effect gain in', GAIN_MIN, GAIN_MAX, 'dB'),
      kp('mix', 'External Audio Effect dry/wet', 0, 1),
    ],
    floats: (d) => externalFxFloats(externalFxOf(d), d.uid || d.id),
  },
  card,
  // The browser passes the sound through (late by its latency, 0 here), so check-lite only
  // adds it, shows its card and takes it away.
  check: { card: 'external-fx' },
  presets: [
    ['Outboard Compressor (3/4)', { audioTo: '3/4', audioFrom: '3/4' }],
    ['Guitar Pedal (mono 3)', { audioTo: '3', audioFrom: '3', gainOut: -12, gainIn: 6 }],
    ['Spring Reverb Send (50%)', { audioTo: '3/4', audioFrom: '3/4', mix: 0.5 }],
  ],
});
