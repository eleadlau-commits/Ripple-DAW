// MPE input (MIDI Polyphonic Expression, the MMA's RP-053) and polyphonic aftertouch: turns a
// controller's channel messages into notes and each note's own expression (core/lite.js
// NOTE_EXPR: bend in semitones, slide 0..1, pressure 0..1), as Live does since 11.
//
// An MPE controller plays each note on a channel of its own (a member channel) and bends,
// slides (CC 74) and presses (channel pressure) that channel, so every finger moves only its
// own note. A zone's master channel (channel 1 for the lower zone, 16 for the upper) carries
// what is for every note (the sustain pedal, a bend of the whole zone). The controller says how
// it is set up with the MPE Configuration Message (RPN 6 on a master channel: how many member
// channels), and a member channel's bend range with RPN 0 (48 semitones unless it says).
//
// MPE is on for a device when the setting says so (`on`, from the MIDI settings: off by
// default, since a plain keyboard set to channel 2 would otherwise bend ±48 semitones) or when
// that device has sent an MPE Configuration Message. Without it every message is as before:
// one channel's bend, CCs and pressure go to the whole track. Polyphonic aftertouch (0xA0) is a
// note's pressure either way.
//
// The desktop app does the same in engine/crates/ripple-native/src/mpe.rs; keep the two alike.

// A 14-bit pitch bend as -1..1 (midi-input.js bendValue; here too, so neither imports the other).
const bendValue = (lsb, msb) => ((((msb & 127) << 7) | (lsb & 127)) - 8192) / 8192;

// A member channel's bend range unless the controller says otherwise (RPN 0), semitones.
export const MEMBER_BEND = 48;
// The CC that carries MPE's third dimension ("timbre", Live's slide).
export const SLIDE_CC = 74;

// One device's MPE state.
function device() {
  return {
    mcm: false, // it sent an MPE Configuration Message: MPE whatever the setting
    lower: 15, // member channels of the lower zone (2.. up), 0 for none
    upper: 0, // member channels of the upper zone (15.. down)
    range: new Float32Array(16).fill(MEMBER_BEND),
    // Per channel: the notes held on it, and where its bend, slide and pressure stand.
    chan: Array.from({ length: 16 }, () => ({ notes: new Set(), bend: 0, slide: 0, pressure: 0 })),
    rpn: Array.from({ length: 16 }, () => [127, 127]), // the RPN each channel has selected [msb, lsb]
  };
}

// Whether `ch` (0..15) is a member channel of one of the device's zones.
export function isMember(d, ch) {
  if (d.lower > 0 && ch >= 1 && ch <= d.lower) return true;
  return d.upper > 0 && ch <= 14 && ch >= 15 - d.upper;
}

// The tracker. feed(device, bytes, on) → the actions it makes, in order:
//   { type: 'note', p, v (0..127, 0 an off), channel, id }
//   { type: 'control', kind (0 a CC, 1 bend, 2 channel pressure), number, value, channel }
//   { type: 'expr', key ('bend' | 'slide' | 'pressure'), p, value, channel, id }
// `id`: the note's MPE channel plus one where MPE plays it (0: not MPE). A note is (id, p) from
// here to the engine's voice, so two fingers on one pitch sound, bend and end apart (M21
// referee bug 3).
// (clock and system messages make none: the caller handles them first).
export function createMpe() {
  const devices = new Map();
  const of = (name) => {
    let d = devices.get(name);
    if (!d) devices.set(name, (d = device()));
    return d;
  };

  // A note's expression from where its channel stands: sent as it starts, so a bend or press
  // made before the note-on (as MPE controllers do) is heard on it.
  function initial(d, ch, p, out) {
    const c = d.chan[ch];
    const id = ch + 1;
    if (c.bend) out.push({ type: 'expr', key: 'bend', p, value: c.bend, channel: ch, id });
    if (c.slide) out.push({ type: 'expr', key: 'slide', p, value: c.slide, channel: ch, id });
    if (c.pressure) out.push({ type: 'expr', key: 'pressure', p, value: c.pressure, channel: ch, id });
  }
  function each(d, ch, key, value, out) {
    for (const p of d.chan[ch].notes) out.push({ type: 'expr', key, p, value, channel: ch, id: ch + 1 });
  }

  // RPN data entry: the bend range (RPN 0) and the MPE Configuration Message (RPN 6).
  function dataEntry(d, ch, value) {
    const [msb, lsb] = d.rpn[ch];
    if (msb !== 0) return false;
    if (lsb === 6 && (ch === 0 || ch === 15)) {
      const n = Math.max(0, Math.min(15, value));
      if (ch === 0) { d.lower = n; if (n + d.upper > 14) d.upper = Math.max(0, 14 - n); } else { d.upper = n; if (n + d.lower > 14) d.lower = Math.max(0, 14 - n); }
      d.mcm = d.lower > 0 || d.upper > 0;
      return true;
    }
    if (lsb === 0 && isMember(d, ch)) {
      // A member channel's range is the whole zone's (RP-053 3.3.2).
      const lowerZone = d.lower > 0 && ch <= d.lower;
      for (let c = 0; c < 16; c++) if (isMember(d, c) && (c <= d.lower) === lowerZone) d.range[c] = Math.max(0, Math.min(96, value));
      return true;
    }
    return false;
  }

  function feed(name, data, on = false) {
    const [status, d1 = 0, d2 = 0] = data;
    if (status >= 0xf0 || status < 0x80) return [];
    const d = of(name);
    const kind = status & 0xf0, ch = status & 0x0f;
    const mpe = (on || d.mcm) && isMember(d, ch);
    const id = mpe ? ch + 1 : 0;
    const out = [];
    if (kind === 0x90 || kind === 0x80) {
      const v = kind === 0x90 ? d2 : 0;
      out.push({ type: 'note', p: d1, v, channel: ch, id });
      // Held notes are kept on every member channel, so MPE turned on mid-note reaches them.
      if (isMember(d, ch)) {
        if (v > 0) { d.chan[ch].notes.add(d1); if (mpe) initial(d, ch, d1, out); } else d.chan[ch].notes.delete(d1);
      }
    } else if (kind === 0xa0) {
      out.push({ type: 'expr', key: 'pressure', p: d1, value: d2 / 127, channel: ch, id });
    } else if (kind === 0xb0) {
      // An RPN's selectors are kept here, not played or recorded as lanes of their own.
      if (d1 === 101 || d1 === 100) { d.rpn[ch][d1 === 101 ? 0 : 1] = d2; return out; }
      if (d1 === 6 && dataEntry(d, ch, d2)) return out;
      if (mpe && d1 === SLIDE_CC) { d.chan[ch].slide = d2 / 127; each(d, ch, 'slide', d2 / 127, out); } else out.push({ type: 'control', kind: 0, number: d1, value: d2 / 127, channel: ch });
    } else if (kind === 0xe0) {
      const v = bendValue(d1, d2);
      if (mpe) { const st = v * d.range[ch]; d.chan[ch].bend = st; each(d, ch, 'bend', st, out); } else out.push({ type: 'control', kind: 1, number: 0, value: v, channel: ch });
    } else if (kind === 0xd0) {
      if (mpe) { d.chan[ch].pressure = d1 / 127; each(d, ch, 'pressure', d1 / 127, out); } else out.push({ type: 'control', kind: 2, number: 0, value: d1 / 127, channel: ch });
    }
    return out;
  }

  return {
    feed,
    // Whether a device plays MPE (the setting, or its own configuration message).
    active: (name, on = false) => on || !!devices.get(name)?.mcm,
    // The devices that have said they are MPE controllers.
    configured: () => [...devices].filter(([, d]) => d.mcm).map(([n]) => n),
    // Forgets the held notes (their channels' expression stays, as the controller's does).
    reset() { for (const d of devices.values()) for (const c of d.chan) c.notes.clear(); },
  };
}

// ---- Recording ----

// The most points a note keeps of each kind (core/lite.js keeps 512).
const KEEP = 512;

// A recorded note's expression from the expression events played while it was held:
// events [{ key, p, value, t (song seconds) }]; notes [{ p, t, d }] (song seconds). Each note
// gets `x`: { bend|slide|pressure: [[seconds from its start, value]] } from the events of its
// pitch inside it, starting with where it stood at the note's start; equal neighbours dropped,
// thinned to KEEP points. Returns new notes.
export function attachExpression(notes, events) {
  if (!events?.length) return notes;
  const byPitch = new Map();
  for (const e of events) {
    let l = byPitch.get(e.p);
    if (!l) byPitch.set(e.p, (l = []));
    l.push(e);
  }
  for (const l of byPitch.values()) l.sort((a, b) => a.t - b.t);
  return notes.map((n) => {
    // A note that knows its MPE id (channel plus one) takes only its own channel's: two
    // fingers on one pitch keep their own. One without takes its pitch's, as before.
    const all = byPitch.get(n.p);
    const list = all && n.id ? all.filter((e) => (e.id || 0) === n.id) : all;
    if (!list) return n;
    const x = {};
    const eps = 1e-6;
    for (const e of list) {
      if (e.t < n.t - eps || e.t > n.t + n.d + eps) continue;
      const pts = (x[e.key] ||= []);
      const at = Math.max(0, e.t - n.t);
      const last = pts[pts.length - 1];
      if (last && Math.abs(last[0] - at) < eps) last[1] = e.value;
      else pts.push([at, e.value]);
    }
    const keys = Object.keys(x);
    if (!keys.length) return n;
    const out = {};
    for (const k of keys) {
      const pts = thin(x[k]);
      if (pts.length) out[k] = pts;
    }
    return Object.keys(out).length ? { ...n, x: out } : n;
  });
}

// Points with equal neighbours dropped (a run keeps its ends) and at most KEEP of them, spread
// evenly in time (the first and last kept).
export function thin(pts, keep = KEEP) {
  const out = pts.filter((p, i) => i === 0 || i === pts.length - 1 || !(pts[i - 1][1] === p[1] && pts[i + 1][1] === p[1]));
  if (out.length <= keep) return out;
  const t0 = out[0][0], t1 = out[out.length - 1][0];
  const step = (t1 - t0) / (keep - 1);
  const kept = [];
  let next = t0;
  for (const p of out) {
    if (p[0] + 1e-12 >= next || p === out[out.length - 1]) { kept.push(p); next = p[0] + step; }
    if (kept.length === keep - 1) break;
  }
  kept.push(out[out.length - 1]);
  return kept;
}

// A recorded note's expression (`x`, seconds from its start) as the song keeps it: beats from
// its start (`beats(s)`: seconds from the note's start to beats from it), each kind kept to its
// range by core/lite.js noteExpr. {} when it has none.
export function exprInBeats(n, beats) {
  if (!n.x) return {};
  const out = {};
  for (const [k, pts] of Object.entries(n.x)) out[k] = pts.map(([s, v]) => [Math.max(0, beats(s)), v]);
  return out;
}
