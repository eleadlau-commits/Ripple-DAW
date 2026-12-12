// Notes played live: a MIDI keyboard (Web MIDI) or the computer keyboard (Ctrl+Shift+K turns it
// on; laid out like Ableton's: A W S E D F T G Y H U J K O L P are the keys from C, Z and X shift the octave, C and V
// the velocity). Notes go to every armed instrument track, and are written down while recording.
// In the desktop app the app opens MIDI keyboards itself and plays them straight into the engine
// on their frames (engine.nativeMidi()): the page then only says which tracks hear them
// (syncTargets) and writes down the notes it is told of (nativeNote); Web MIDI stays out of it.
//
// Controllers (pitch bend, the mod wheel, the sustain pedal, any CC, channel pressure) go to the
// same tracks and are written down into the recorded clip's lanes. Every note and CC is first
// offered to MIDI mapping (onMessage): one it takes moves a control and is not played.
//
// MPE (mpe.js): with MPE on for a device (the setting, or the controller's own MPE
// Configuration Message), each note's channel bends, slides and presses that note only: they
// are played as its own expression (the engine's per-note events) and recorded into the note
// (core/lite.js NOTE_EXPR). Polyphonic aftertouch is a note's pressure, MPE or not. A note
// played by MPE is (its channel, its pitch) all the way to the engine's voice, so two fingers
// on one pitch sound, bend and end apart (M21 referee bug 3).

import { createMpe, attachExpression } from './mpe.js';

// The engine's codes for a note's own expression (core/lite.js NOTE_EXPR, engine EventKind).
export const EXPR_CODE = { bend: 3, slide: 4, pressure: 5 };
const EXPR_KEY = { 3: 'bend', 4: 'slide', 5: 'pressure' };

export const COMPUTER_KEYS = 'AWSEDFTGYHUJKOLP';

// The note a computer key plays in an octave starting at `base` (C), or null.
export function keyNote(key, base) {
  const i = COMPUTER_KEYS.indexOf(key.toUpperCase());
  return i < 0 ? null : base + i;
}

// Turns note-on/off events with times (seconds on the time scale) into notes: [{ p, t, d, v }],
// t from `from`, held notes ending at `to`. `exprs`: the notes' own expression played
// meanwhile ({ key, p, value, t }), kept on each note as `x` (mpe.js attachExpression). An
// event's `id` (an MPE note's channel plus one) keeps two fingers on one pitch two notes, each
// with its own expression.
export function notesFrom(events, from, to, exprs = []) {
  const open = new Map();
  const out = [];
  const close = (k, at) => {
    const n = open.get(k);
    if (!n) return;
    open.delete(k);
    out.push({ p: n.p, t: n.t - from, d: Math.max(0.01, at - n.t), v: n.v, ...(n.id ? { id: n.id } : {}) });
  };
  for (const e of events) {
    const k = noteKey(e.p, e.id);
    if (e.v > 0) {
      close(k, e.t);
      open.set(k, { p: e.p, t: e.t, v: e.v, id: e.id || 0 });
    } else close(k, e.t);
  }
  for (const k of [...open.keys()]) close(k, to);
  const kept = out.filter((n) => n.t + n.d > 0).map((n) => (n.t < 0 ? { ...n, d: n.d + n.t, t: 0 } : n)).sort((a, b) => a.t - b.t || a.p - b.p);
  const done = exprs.length ? attachExpression(kept, exprs.map((e) => ({ ...e, t: e.t - from }))) : kept;
  // The id is the input's: the song's notes don't keep it.
  return done.map((n) => { if (!('id' in n)) return n; const { id: _id, ...rest } = n; return rest; });
}

// A held note's key: its pitch, and its MPE channel plus one (`id`, 0: none) above it.
export const noteKey = (p, id = 0) => (id || 0) * 128 + p;

// A 14-bit pitch bend (two 7-bit halves) as -1..1, 0 the centre.
export const bendValue = (lsb, msb) => ((((msb & 127) << 7) | (lsb & 127)) - 8192) / 8192;

// The kinds of controller the engine takes (engine.js control): 0 a CC, 1 pitch bend, 2 pressure.
const LANE_OF = (kind, number) => (kind === 1 ? 'bend' : kind === 2 ? 'press' : `cc${number}`);
// Switch pedals (sustain, portamento, sostenuto, soft, legato, hold 2) are written as steps.
const SWITCH = new Set([64, 65, 66, 67, 68, 69]);

// Turns controller events with times (seconds on the time scale) into a clip's lanes (core/lite.js
// cc): { [lane]: [[beats from `from`, value]] }, CCs and pressure 0..127, a bend -8192..8191.
// A switch pedal's changes are steps.
export function lanesFrom(events, from, beat) {
  const out = {};
  const last = new Map();
  for (const e of events) {
    const key = LANE_OF(e.kind, e.number);
    const v = e.kind === 1 ? Math.max(-8192, Math.min(8191, Math.round(e.value * 8192))) : Math.round(Math.max(0, Math.min(1, e.value)) * 127);
    // beat: seconds per beat, or a function from song seconds to beats from the clip's start.
    const t = Math.max(0, typeof beat === 'function' ? beat(e.t) : (e.t - from) / beat);
    const list = (out[key] ||= []);
    const prev = last.get(key);
    if (prev === v) continue;
    if (e.kind === 0 && SWITCH.has(e.number) && prev != null) list.push([t, prev]);
    list.push([t, v]);
    last.set(key, v);
  }
  return out;
}

// Capture MIDI's memory: the notes played lately, recording or not.
const HISTORY = 4096; // note events
const HISTORY_S = 600; // seconds

// playing(): whether the transport runs; clock(): seconds on a steady clock (the phrase's own
// timing when the transport is stopped).
export function createMidiInput({ engine, targets, now, playing = () => false, clock = () => performance.now() / 1000, onChange = () => {}, onMessage = () => false, onClock = () => {} }) {
  const state = { computer: false, octave: 60, velocity: 100, devices: 0, mpe: false };
  const mpe = createMpe();
  const held = new Map(); // note key (noteKey: pitch and MPE id) → { p, id, lanes } it was sent to
  let pedal = new Set(); // the lanes the sustain pedal went down on
  let recording = null; // { events: [], controls: [], exprs: [] }
  let recorded = []; // the last recording's controller events
  let lastExprs = []; // and its notes' own expression
  let lastEvents = []; // and its note events
  // Every note event lately: { p, v, t (song seconds), w (clock seconds), playing, lanes }.
  let history = [];
  const remember = (p, v, lanes, t = now()) => {
    const w = clock();
    history.push({ p, v, t, w, playing: !!playing(), lanes });
    if (history.length > HISTORY || w - history[0].w > HISTORY_S) {
      // Trimmed a quarter at a time when full (one at a time copied all 4,096 every other note).
      let from = history.length > HISTORY ? history.length - (HISTORY * 3) / 4 : 0;
      while (from < history.length && w - history[from].w > HISTORY_S) from++;
      history = history.slice(from);
    }
  };
  const nativeMidi = () => !!engine.nativeMidi?.();

  // A controller to the target tracks (the pedal coming up also where it went down).
  function control(kind, number, value, ago = 0) {
    const lanes = new Set(targets());
    if (kind === 0 && number === 64) {
      if (value >= 0.5) for (const l of lanes) pedal.add(l);
      else { for (const l of pedal) lanes.add(l); pedal = new Set(); }
    }
    for (const lane of lanes) engine.control?.(lane, kind, number, value);
    recording?.controls.push({ kind, number, value, t: now() - ago });
  }

  // A note's own expression (key: bend in semitones, slide or pressure 0..1) to the tracks the
  // note went to; written down while recording.
  function expr(key, p, value, ago = 0, id = 0) {
    // The note on that channel; or one played before MPE was on (it reaches those too).
    const h = held.get(noteKey(p, id)) || held.get(noteKey(p, 0));
    for (const lane of h?.lanes || []) engine.control?.(lane, EXPR_CODE[key], p, value, h.id);
    recording?.exprs.push({ key, p, value, t: now() - ago, ...(id ? { id } : {}) });
  }

  // One Web MIDI message: [status, data1, data2], from the input named `device`, played at
  // `stamp` (ms, performance.now()'s clock, as Web MIDI stamps it; left out: now). A message
  // that arrives late is recorded where it was played (`ago`: how long ago, while playing).
  function message(data, device, stamp) {
    const status = data[0];
    // MIDI clock (ticks, start, stop, song position): to follow, not to play.
    if (status >= 0xf0) { onClock(data, device, (stamp ?? performance.now()) / 1000); return; }
    const ago = stamp == null || !playing() ? 0 : Math.max(0, Math.min(0.25, clock() - stamp / 1000));
    const was = mpe.active(device, state.mpe);
    for (const a of mpe.feed(device, data, state.mpe)) {
      const channel = a.channel;
      if (a.type === 'note') {
        if (onMessage({ type: 'note', channel, number: a.p, value: a.v / 127, device })) { if (!a.v) off(a.p, ago, a.id); continue; }
        if (a.v > 0) on(a.p, a.v, ago, a.id);
        else off(a.p, ago, a.id);
      } else if (a.type === 'expr') {
        // A note's pressure (polyphonic aftertouch) is offered first: a grid controller's pad
        // (Push) presses the note it plays, not its own number.
        if (a.key === 'pressure' && onMessage({ type: 'pressure', channel, number: a.p, value: a.value, device })) continue;
        expr(a.key, a.p, a.value, ago, a.id);
      }
      else if (a.kind === 0) {
        if (onMessage({ type: 'cc', channel, number: a.number, value: a.value, device })) continue;
        control(0, a.number, a.value, ago);
      } else if (a.kind === 1) {
        if (onMessage({ type: 'bend', channel, number: 0, value: a.value, device })) continue;
        control(1, 0, a.value, ago);
      } else control(2, 0, a.value, ago);
    }
    // A controller that just said it is an MPE controller.
    if (!was && mpe.active(device, state.mpe)) onChange(state);
  }

  // A note on or off; `id`: its MPE channel plus one (0: none), so two fingers on one pitch
  // are two notes.
  function on(p, v, ago = 0, id = 0) {
    const k = noteKey(p, id);
    if (held.has(k)) off(p, ago, id);
    const lanes = targets();
    held.set(k, { p, id, lanes });
    for (const lane of lanes) engine.noteOn(lane, p, v / 127, id);
    recording?.events.push({ p, v, t: now() - ago, w: clock() - ago, ...(id ? { id } : {}) });
    remember(p, v, lanes, now() - ago);
  }

  function off(p, ago = 0, id = 0) {
    const k = noteKey(p, id);
    const h = held.get(k);
    if (!h) return;
    held.delete(k);
    for (const lane of h.lanes) engine.noteOff(lane, p, id);
    recording?.events.push({ p, v: 0, t: now() - ago, w: clock() - ago, ...(id ? { id } : {}) });
    remember(p, 0, h.lanes, now() - ago);
  }

  let access = null;
  async function connect() {
    if (nativeMidi()) { syncTargets(); return null; }
    if (access || !navigator.requestMIDIAccess) return access;
    // With SysEx where allowed (a Launchpad is put into programmer mode by SysEx), else without.
    try {
      access = await navigator.requestMIDIAccess({ sysex: true });
    } catch {
      try { access = await navigator.requestMIDIAccess(); } catch { return null; }
    }
    const listen = () => {
      let n = 0;
      for (const input of access.inputs.values()) {
        n++;
        input.onmidimessage = (m) => {
          if (nativeMidi()) return; // the app plays the keyboard itself: don't double it
          message(m.data, input.name || input.id, m.timeStamp || performance.now());
        };
      }
      state.devices = n;
      onChange(state);
    };
    access.onstatechange = listen;
    listen();
    return access;
  }

  // The computer keyboard: returns true if it used the key.
  function key(e, down) {
    if (!state.computer || e.ctrlKey || e.metaKey || e.altKey) return false;
    const k = e.key.toUpperCase();
    if (down && !e.repeat) {
      if (k === 'Z') { state.octave = Math.max(0, state.octave - 12); onChange(state); return true; }
      if (k === 'X') { state.octave = Math.min(108, state.octave + 12); onChange(state); return true; }
      if (k === 'C') { state.velocity = Math.max(1, state.velocity - 20); onChange(state); return true; }
      if (k === 'V') { state.velocity = Math.min(127, state.velocity + 20); onChange(state); return true; }
    }
    const p = keyNote(k, state.octave);
    if (p == null) return false;
    if (down) { if (!e.repeat) on(p, state.velocity); } else off(p);
    return true;
  }

  // Desktop app: tells it which tracks its MIDI input plays, and shows its keyboards. Cheap;
  // call it with each status.
  function syncTargets() {
    if (!nativeMidi()) return;
    engine.midiTargets(targets());
    const n = engine.status?.midi?.devices || 0;
    if (n !== state.devices) { state.devices = n; onChange(state); }
  }

  // The MPE id of a note the app's own input played on `channel` (0..15; -1 not known): its
  // channel plus one while MPE is on (the setting, or a controller that configured itself, as
  // ripple-native mpe.rs plays it), else 0. Its note-on, note-off and expression all get the
  // same one, so two fingers on one pitch are recorded as two notes, each with its own bends.
  const nativeId = (channel) => (channel >= 0 && channel < 16 && (state.mpe || engine.status?.midi?.mpe) ? channel + 1 : 0);

  // A note the app played from its own MIDI input (velocity 0..127, 0 an off; t: seconds on
  // the time scale where it landed; its channel, if known): written down while recording,
  // unless mapping takes it (then the app didn't play it either, or it was learning).
  function nativeNote(p, v, t, channel = -1, device) {
    if (onMessage({ type: 'note', channel, number: p, value: v / 127, native: true, device })) return;
    const id = nativeId(channel);
    recording?.events.push({ p, v, t, w: clock(), ...(id ? { id } : {}) });
    remember(p, v, targets(), t);
  }

  // A controller from the app's MIDI input ({ channel, kind, number, value }): played already
  // unless it is mapped; offered to mapping, and written down while recording. A note's own
  // expression (kind 3 bend, 4 slide, 5 pressure; number its pitch) is only written down, with
  // its note's MPE id.
  function nativeControl(m) {
    if (EXPR_KEY[m.kind]) {
      const id = nativeId(m.channel ?? -1);
      recording?.exprs.push({ key: EXPR_KEY[m.kind], p: m.number, value: m.value, t: m.t ?? now(), ...(id ? { id } : {}) });
      return;
    }
    const type = m.kind === 0 ? 'cc' : m.kind === 1 ? 'bend' : null;
    if (type && onMessage({ type, channel: m.channel ?? -1, number: m.number || 0, value: m.value, native: true, device: m.device })) return;
    recording?.controls.push({ kind: m.kind, number: m.number || 0, value: m.value, t: now() });
  }

  // Sends one message to the Web MIDI output named `device` (a grid controller's lights, MIDI
  // clock): false if there is none.
  function send(device, data) {
    if (!access) return false;
    for (const out of access.outputs.values()) {
      if ((out.name || out.id) === device) {
        try { out.send(data); } catch { return false; } // SysEx without the permission
        return true;
      }
    }
    return false;
  }

  return {
    state,
    connect,
    send,
    outputs: () => (access ? [...access.outputs.values()].map((o) => o.name || o.id) : []),
    syncTargets,
    nativeNote,
    nativeControl,
    message, // one Web MIDI message (for tests and the check scripts)
    control,
    key,
    noteOn: on,
    noteOff: off,
    // A held note's own expression ('bend', 'slide', 'pressure'), as its controller would send.
    expression: (key, p, value) => expr(key, p, value),
    setComputer(v) {
      state.computer = v;
      if (!v) for (const h of [...held.values()]) off(h.p, 0, h.id);
      onChange(state);
    },
    startRecording() { recording = { events: [], controls: [], exprs: [] }; },
    // MPE on or off for every device (a controller that sends its MPE Configuration Message
    // is MPE either way).
    setMpe(on) {
      state.mpe = !!on;
      engine.midiMpe?.(state.mpe);
      onChange(state);
    },
    // Whether any device plays MPE now (the setting, or one configured itself).
    get mpe() { return state.mpe || mpe.configured().length > 0 || !!engine.status?.midi?.mpe; },
    // The tempo changed while recording: every time so far goes through `move` (seconds to
    // seconds, keeping each one's beat).
    retime(move) {
      if (!recording) return;
      for (const e of recording.events) e.t = move(e.t);
      for (const e of recording.controls) e.t = move(e.t);
      for (const e of recording.exprs) e.t = move(e.t);
    },
    // Capture MIDI: the last stretch played with the transport the same way (running or
    // stopped) that has notes in it, since the last capture: { playing, events } (events as
    // history keeps them), or null. Taken: it isn't captured twice.
    capture() {
      let end = history.length - 1;
      while (end >= 0 && !(history[end].v > 0)) end--;
      if (end < 0) return null;
      const mode = history[end].playing;
      let start = end;
      while (start > 0 && history[start - 1].playing === mode) start--;
      // Note-offs after the last note-on (in the same stretch) belong to it.
      let stop = end;
      while (stop + 1 < history.length && history[stop + 1].playing === mode) stop++;
      const events = history.slice(start, stop + 1);
      history = history.slice(stop + 1);
      return { playing: mode, events };
    },
    get history() { return history; },
    // The last recording's note events ({ p, v, t }: the playhead's song second; it jumps back
    // where a loop wrapped).
    recordedEvents() { return lastEvents; },
    get recording() { return !!recording; },
    // The notes played between `from` and `to` (seconds) so far, recording on (a Session slot
    // recording ends while others go on).
    recorded(from, to) { return notesFrom(recording?.events || [], from, to, recording?.exprs || []); },
    // The last recording's notes' own expression: [{ key, p, value, t (song seconds) }].
    recordedExpression() { return lastExprs; },
    // The notes played since startRecording, [{ p, t, d, v }] with t from `from` (seconds).
    stopRecording(from, to) {
      const events = recording?.events || [];
      lastEvents = events;
      lastExprs = recording?.exprs || [];
      history = []; // what was recorded isn't captured again
      recorded = (recording?.controls || []).filter((e) => e.t < to);
      recording = null;
      return notesFrom(events, from, to, lastExprs);
    },
    // The controllers moved in the last recording, as a clip's lanes from `from` (seconds),
    // `beat` seconds a beat.
    recordedLanes(from, beat) { return lanesFrom(recorded, from, beat); },
  };
}
