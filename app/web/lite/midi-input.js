// Notes played live: a MIDI keyboard (Web MIDI) or the computer keyboard (Ctrl+Shift+K turns it
// on; laid out like Ableton's: A W S E D F T G Y H U J K O L P are the keys from C, Z and X shift the octave, C and V
// the velocity). Notes go to every armed instrument track, and are written down while recording.
// In the desktop app the app opens MIDI keyboards itself and plays them straight into the engine
// on their frames (engine.nativeMidi()): the page then only says which tracks hear them
// (syncTargets) and writes down the notes it is told of (nativeNote); Web MIDI stays out of it.

export const COMPUTER_KEYS = 'AWSEDFTGYHUJKOLP';

// The note a computer key plays in an octave starting at `base` (C), or null.
export function keyNote(key, base) {
  const i = COMPUTER_KEYS.indexOf(key.toUpperCase());
  return i < 0 ? null : base + i;
}

// Turns note-on/off events with times (seconds on the time scale) into notes: [{ p, t, d, v }],
// t from `from`, held notes ending at `to`.
export function notesFrom(events, from, to) {
  const open = new Map();
  const out = [];
  const close = (p, at) => {
    const n = open.get(p);
    if (!n) return;
    open.delete(p);
    out.push({ p, t: n.t - from, d: Math.max(0.01, at - n.t), v: n.v });
  };
  for (const e of events) {
    if (e.v > 0) {
      close(e.p, e.t);
      open.set(e.p, { t: e.t, v: e.v });
    } else close(e.p, e.t);
  }
  for (const p of [...open.keys()]) close(p, to);
  return out.filter((n) => n.t + n.d > 0).map((n) => (n.t < 0 ? { ...n, d: n.d + n.t, t: 0 } : n)).sort((a, b) => a.t - b.t || a.p - b.p);
}

export function createMidiInput({ engine, targets, now, onChange = () => {} }) {
  const state = { computer: false, octave: 60, velocity: 100, devices: 0 };
  const held = new Map(); // pitch → lanes it was sent to
  let recording = null; // { events: [] }
  const nativeMidi = () => !!engine.nativeMidi?.();

  function on(p, v) {
    if (held.has(p)) off(p);
    const lanes = targets();
    held.set(p, lanes);
    for (const lane of lanes) engine.noteOn(lane, p, v / 127);
    recording?.events.push({ p, v, t: now() });
  }

  function off(p) {
    const lanes = held.get(p);
    if (!lanes) return;
    held.delete(p);
    for (const lane of lanes) engine.noteOff(lane, p);
    recording?.events.push({ p, v: 0, t: now() });
  }

  let access = null;
  async function connect() {
    if (nativeMidi()) { syncTargets(); return null; }
    if (access || !navigator.requestMIDIAccess) return access;
    try {
      access = await navigator.requestMIDIAccess();
    } catch {
      return null;
    }
    const listen = () => {
      let n = 0;
      for (const input of access.inputs.values()) {
        n++;
        input.onmidimessage = (m) => {
          if (nativeMidi()) return; // the app plays the keyboard itself: don't double it
          const [status, d1, d2] = m.data;
          const kind = status & 0xf0;
          if (kind === 0x90 && d2 > 0) on(d1, d2);
          else if (kind === 0x80 || (kind === 0x90 && d2 === 0)) off(d1);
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

  // A note the app played from its own MIDI input (velocity 0..127, 0 an off; t: seconds on
  // the time scale where it landed): written down while recording.
  function nativeNote(p, v, t) {
    recording?.events.push({ p, v, t });
  }

  return {
    state,
    connect,
    syncTargets,
    nativeNote,
    key,
    noteOn: on,
    noteOff: off,
    setComputer(v) {
      state.computer = v;
      if (!v) for (const p of [...held.keys()]) off(p);
      onChange(state);
    },
    startRecording() { recording = { events: [] }; },
    // The notes played since startRecording, [{ p, t, d, v }] with t from `from` (seconds).
    stopRecording(from, to) {
      const events = recording?.events || [];
      recording = null;
      return notesFrom(events, from, to);
    },
  };
}
