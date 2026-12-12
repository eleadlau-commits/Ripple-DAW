// External Instrument (engine src/kinds/external_instrument.rs, instrument code 18; its
// parameters' holder 112): the track's notes and controllers go out to a hardware instrument
// over USB MIDI (an output and a channel), and its sound comes back through the audio
// interface's inputs, as Live's device of the same name. The card's Ping plays a note and
// times the attack that comes back; that is saved as the latency delay compensation counts on.
// The desktop app only: in the browser it is silent.
//
//   externalInstrument { midiTo: an output's name | null, channel: 1..16, audioFrom: '3/4' |
//                        '3' | null, gain (dB), latency (frames), latencyUnit }
//
// Its meter in the desktop app's status is found by its device's id, which its parameters'
// holder gives the engine (the holder's numbers are laid over the instrument's).

import { registerInstrument, kp, num, clamp, pick } from './registry.js';
import {
  GAIN_MIN, GAIN_MAX, LATENCY_UNITS, askPing, choiceOf, channelFloats, channelSelect, keyOf, keyFloats,
  latencyOf, latencyRow, nextPing, peakBar, watchMeter,
} from './external-fx.js';
import { db } from './kit6.js';

const FIELD = 'externalInstrument';

export function externalInstrumentOf(x) {
  const name = typeof x?.midiTo === 'string' && x.midiTo.length && x.midiTo.length <= 200 ? x.midiTo : null;
  return {
    midiTo: name,
    channel: clamp(Math.round(num(x?.channel, 1)), 1, 16),
    audioFrom: choiceOf(x?.audioFrom ?? null),
    gain: clamp(num(x?.gain, 0), GAIN_MIN, GAIN_MAX),
    latency: latencyOf(x?.latency),
    latencyUnit: pick(LATENCY_UNITS, x?.latencyUnit, 'ms'),
  };
}

// ExternalInstrumentSettings::from_floats order; the key (its meter's) from the device's id.
export const EXTERNAL_INSTRUMENT_LAYOUT = ['midiTo', 'midiTo', 'channel', 'audioFrom', 'audioFrom', 'gain', 'latency', 'id', 'id'];
export function externalInstrumentFloats(s, id = null) {
  return [
    ...(s.midiTo ? keyFloats(keyOf(s.midiTo)) : [0, 0]), s.channel - 1, ...channelFloats(s.audioFrom),
    s.gain, s.latency, ...(id ? keyFloats(keyOf(id)) : [0, 0]),
  ];
}

// A chooser of the MIDI outputs (`names`), keeping a saved one that isn't plugged in.
function portSelect(h, value, names, onPick) {
  const box = h('label', 'param ext-route');
  box.append(h('small', null, 'MIDI To'));
  const sel = h('select', 'ext-select');
  sel.title = 'The MIDI output the hardware instrument listens on';
  const list = [...names];
  if (value && !list.includes(value)) list.push(value);
  for (const v of [null, ...list]) {
    const o = h('option', null, v == null ? 'None' : names.includes(v) ? v : `${v} (not connected)`);
    o.value = v ?? '';
    if (v === value) o.selected = true;
    sel.append(o);
  }
  sel.onchange = (e) => { e.stopPropagation(); onPick(sel.value || null); };
  box.append(sel);
  return box;
}

function card(kit) {
  const { h, device, group, engine, change, setInst, kitFor, head, L } = kit;
  return function externalInstrumentDevice(t) {
    const d = device('External Instrument', 'external-instrument');
    head(d, t, FIELD);
    const { x, num: knob } = kitFor(t, FIELD, externalInstrumentOf, 'External Instrument');
    const native = !!engine?.native;
    const commit = (label, next) => change(label, (w, r) => setInst(w, r, t, { [FIELD]: externalInstrumentOf(next) }));
    // Its device (a rack chain's proxy names it), whose song-unique key (its uid) finds its meter.
    const id = t.__dev ?? L?.topInstrument?.(t.devices || [])?.id ?? null;
    const dev = id ? L?.findDevice?.(t.devices || [], id) : null;
    const key = id ? keyOf(dev?.uid || id) : 0;
    const ins = engine?.status?.external?.ins || engine?.status?.audio?.inputs || 2;
    const names = engine?.status?.sync?.outputs || [];
    const port = portSelect(h, x.midiTo, names, (v) => commit('External Instrument: MIDI To', { ...x, midiTo: v }));
    port.dataset.route = 'midiTo';
    const ch = h('label', 'param ext-route');
    ch.append(h('small', null, 'Channel'));
    const chSel = h('select', 'ext-select');
    chSel.title = 'The MIDI channel it plays on';
    for (let c = 1; c <= 16; c++) {
      const o = h('option', null, String(c));
      o.value = String(c);
      if (c === x.channel) o.selected = true;
      chSel.append(o);
    }
    chSel.onchange = (e) => { e.stopPropagation(); commit('External Instrument: channel', { ...x, channel: Number(chSel.value) }); };
    ch.append(chSel);
    const from = channelSelect(h, 'Audio From', x.audioFrom, ins, (v) => commit('External Instrument: Audio From', { ...x, audioFrom: v }),
      'The interface’s inputs the instrument’s sound comes back on');
    from.dataset.route = 'audioFrom';
    const inPeak = peakBar(h, 'In');
    const row = latencyRow(kit, x, knob, {
      unit: (u) => commit('External Instrument: latency unit', { ...x, latencyUnit: u }),
      ready: () => !!x.midiTo && x.audioFrom != null && !!key,
      notReady: 'Choose MIDI To and Audio From first',
      key,
      ping: () => { const p = nextPing(); askPing(engine, key, p); return p; },
      measured: (f) => commit('External Instrument: Ping', { ...x, latency: f }),
    });
    const routes = group('MIDI', port, ch);
    const audio = group('Audio', from, inPeak.el, knob('Gain', 'gain', { min: GAIN_MIN, max: GAIN_MAX, step: 0.1, reset: 0, show: db }));
    const lat = group('Latency', ...row.els);
    const body = h('div', 'plug-body');
    body.append(routes, audio, lat);
    if (!native) body.append(h('small', 'dev-note ext-desktop', 'External devices need the desktop app (USB MIDI and the audio interface). Here the instrument is silent.'));
    d.append(body);
    if (native) {
      queueMicrotask(() => watchMeter(engine, d, key, (m) => {
        inPeak.set(m?.in ?? 0);
        row.meter(m);
      }));
    }
    return d;
  };
}

export default registerInstrument({
  key: FIELD, name: 'External Instrument', short: 'External', code: 18, order: 40,
  about: 'Plays a hardware synth from the track: notes and controllers go out over USB MIDI, and its sound comes back through the audio interface’s inputs. Ping times a note’s round trip so delay compensation keeps it in time. It plays in the desktop app only.',
  of: (x) => externalInstrumentOf(x),
  // (With a device's id, the key its holder gives: instruments.test.mjs compares the two.)
  floats: (s, id) => externalInstrumentFloats(s, id),
  device: {
    code: 112, layout: EXTERNAL_INSTRUMENT_LAYOUT,
    params: [kp('gain', 'External Instrument gain', GAIN_MIN, GAIN_MAX, 'dB')],
    // The holder's numbers are the instrument's, with the key of the device's id.
    floats: (dv) => externalInstrumentFloats(externalInstrumentOf(dv), dv.uid || dv.id),
  },
  card,
  desktop: true,
  tags: 'instrument external hardware synth midi out outboard', presetId: 'fpei', presetTags: 'external instrument preset',
  presets: [['Hardware Synth (3/4, channel 1)', { audioFrom: '3/4', channel: 1 }]],
});
