// Push depth: what Push's own buttons and touch strip add to the controller surface (surface.js),
// from Ableton's published "Ableton Push 2 MIDI and Display Interface Manual" (the buttons' CCs
// and the touch strip's messages; see surface-push.js). It sits in front of surface.js in the
// hub (surfaces/index.js): it sees each message first and takes only its own.
//
// - **Touch strip**: pitch bend (springs back to the centre) or modulation (stays where it was
//   left); Shift + touch switches, as does the Control Surface panel. Push 2 is told which by its
//   strip configuration SysEx (17h), so its LEDs show a point or a bar. On armed tracks the
//   strip's messages play (and record) as a keyboard's do; on a selected track that isn't armed
//   it plays that track, as the pads do.
// - **Repeat**: held pads retrigger on the song's grid at the rate the scene buttons pick (1/4
//   at the bottom to 1/32t at the top), each hit as long as half a step. A press turns it on or
//   off; held longer than half a second it is on only while held. The desktop app's own pad path
//   steps aside while it is on, so the repeats come from one place.
// - **Duplicate**: pressed alone, the target track's clip (the one playing in Session, else the
//   arrangement clip under the playhead) is copied into the next empty slot below, and plays if
//   the original did (or, in the arrangement, right after itself). Held in Session: press a clip,
//   then the slot it goes to; or a scene button to copy the scene.
// - **Quantize**: pressed alone, the target track's clip is quantised with the piano roll's
//   Quantise settings; held in Session, a pad quantises that slot's clip.
// - **Fixed Length**: pressed alone, Session recording's fixed length on (the last length) or
//   off; held, the display's lower buttons pick 1, 2, 4, 8 or 16 bars.
//
// Every edit is one undo step (the host's `change`). The lights of these buttons and of the
// scene buttons in the pad modes (the rates) are this module's; it lights them through Push's
// documented default palette entries so it never takes a palette entry surface.js has written.

import { PUSH_BUTTONS, REPEAT_RATES, TOUCH_STRIP_NOTE, pushStripConfig } from './surface-push.js';
import { createDriver } from './surface-hw.js';

export const FIXED_BARS = [1, 2, 4, 8, 16];
export const GATE = 0.5; // a repeated note's length, in steps
export const HOLD = 0.5; // seconds: Repeat held longer is on only while held
const OWN = ['repeat', 'duplicate', 'quantize', 'fixedLength'];
const NAME_OF = new Map(OWN.map((n) => [PUSH_BUTTONS[n], n]));
const DEFAULT_RATE = REPEAT_RATES.findIndex((r) => r.name === '1/16');

// The first grid line of `rate` beats after `beat`.
export const nextHit = (beat, rate) => (Math.floor(beat / rate + 1e-9) + 1) * rate;

// A strip value as the other kind: bend (-1..1, 0 the centre) as modulation (0..1) and back.
export const bendToMod = (v) => Math.max(0, Math.min(1, (v + 1) / 2));

const defaultTimers = {
  every: (fn, ms) => setInterval(fn, ms),
  stop: (id) => clearInterval(id),
};

// grid (surface.js), session (session.js: gridCells), send(device, bytes), toast(text), notes
// and fast as surface.js takes them (this wraps both), actions (surface-app.js's `depth`):
// { strip(kind, value, all), beat(), duplicate(), copySlot(from, to), duplicateScene(id),
//   quantize(), quantizeSlot(lane, scene), recLength(), setRecLength(bars) }; now() in seconds;
// timers { every(fn, ms), stop(id) }.
export function createPushDepth({ grid, session = null, send = () => {}, toast = () => {}, notes = null, fast = null, actions = {}, now = () => performance.now() / 1000, timers = defaultTimers }) {
  const st = { repeat: false, rate: DEFAULT_RATE, strip: 'bend', held: new Set(), used: false, dupFrom: null, bars: 1, repeatAt: 0, repeatPress: false };
  const reps = new Map(); // pitch → { v, next (beat), off (beat), sounding }
  let timer = null;

  const dev = () => grid.state.device;
  const surface = () => grid.state.surface;
  const isPush = () => !!dev() && grid.layout?.id === 'push';
  const padMode = () => grid.state.mode !== 'session';
  const repeating = () => st.repeat && padMode();
  const rate = () => REPEAT_RATES[st.rate].beats;
  const beat = () => actions.beat?.() ?? now() * 2;

  // ---- Repeat ----

  function tick() {
    const b = beat();
    const r = rate();
    for (const [p, x] of reps) {
      // The song jumped back (a loop, a seek): pick the grid up again from here.
      if (x.next - b > r + 1e-6) { x.next = nextHit(b, r); x.off = Math.min(x.off, b); }
      if (x.sounding && b >= x.off) { notes?.off(p); x.sounding = false; }
      if (b >= x.next - 1e-9) {
        if (x.sounding) notes?.off(p);
        notes?.on(p, x.v);
        x.sounding = true;
        x.off = x.next + r * GATE;
        x.next = nextHit(b, r);
      }
    }
  }

  function startRepeat(p, v) {
    if (reps.has(p)) stopRepeat(p);
    notes?.on(p, v);
    const b = beat();
    reps.set(p, { v, next: nextHit(b, rate()), off: b + rate() * GATE, sounding: true });
    if (timer == null) timer = timers.every(tick, 2);
  }

  function stopRepeat(p) {
    const x = reps.get(p);
    if (!x) return;
    reps.delete(p);
    if (x.sounding) notes?.off(p);
    if (!reps.size && timer != null) { timers.stop(timer); timer = null; }
  }

  function stopAll() { for (const p of [...reps.keys()]) stopRepeat(p); }

  const wrappedNotes = notes && {
    ...notes,
    on: (p, v) => (repeating() ? startRepeat(p, v) : notes.on(p, v)),
    off: (p) => (reps.has(p) ? stopRepeat(p) : notes.off(p)),
  };

  // The desktop app plays pads itself unless Repeat is on (then the page does, to repeat them).
  const wrappedFast = fast && { ...fast, active: () => !repeating() && !!fast.active() };

  function setRepeat(on) {
    if (st.repeat === on) return;
    st.repeat = on;
    if (!on) stopAll();
    if (fast?.active() && dev()) {
      if (repeating()) fast.set(dev(), [], []);
      else fast.set(dev(), grid.padTable(), fast.tracks?.() || []);
    }
    toast(on ? `Repeat ${REPEAT_RATES[st.rate].name}` : 'Repeat off');
  }

  function setRate(i) {
    st.rate = Math.max(0, Math.min(REPEAT_RATES.length - 1, i));
    const b = beat();
    for (const x of reps.values()) x.next = nextHit(b, rate());
    toast(`Repeat ${REPEAT_RATES[st.rate].name}${st.repeat ? '' : ' (Repeat is off)'}`);
  }

  // ---- Touch strip ----

  function setStrip(mode) {
    st.strip = mode === 'mod' ? 'mod' : 'bend';
    if (dev() && surface()?.id === 'push-2') send(dev(), pushStripConfig(st.strip));
    toast(st.strip === 'mod' ? 'Touch strip: modulation' : 'Touch strip: pitch bend');
  }

  function strip(kind, value) {
    // A strip that only sends pitch bend (Push 3: no configuration is documented) as modulation.
    if (kind === 'bend' && st.strip === 'mod') return actions.strip?.('mod', bendToMod(value), true) ?? true;
    return !!actions.strip?.(kind, value, false);
  }

  // ---- Buttons ----

  function press(name, down) {
    if (name === 'repeat') {
      if (down) {
        st.repeatPress = !st.repeat;
        st.repeatAt = now();
        setRepeat(!st.repeat);
      } else if (st.repeatPress && now() - st.repeatAt > HOLD) setRepeat(false);
      return;
    }
    if (down) {
      st.held.add(name);
      st.used = false;
      st.dupFrom = null;
      if (name === 'fixedLength') toast(`Fixed Length: lower buttons pick ${FIXED_BARS.join(', ')} bars`);
      return;
    }
    if (!st.held.delete(name)) return;
    if (st.used) return;
    if (name === 'duplicate') actions.duplicate?.();
    else if (name === 'quantize') actions.quantize?.();
    else if (name === 'fixedLength') {
      const on = (actions.recLength?.() || 0) > 0;
      actions.setRecLength?.(on ? 0 : st.bars);
    }
  }

  function cellAt(col, row) {
    const g = session?.gridCells?.();
    if (!g) return null;
    const lane = g.cols[grid.state.box.track + col], scene = g.scenes[grid.state.box.scene + row];
    return lane != null && scene ? { lane, scene, cell: g.cell(lane, scene) } : null;
  }

  function sessionPad(p) {
    const at = cellAt(p.col, p.row);
    if (!at) return;
    st.used = true;
    const filled = at.cell && !['empty', 'armed'].includes(at.cell.state);
    if (st.held.has('duplicate')) {
      if (!st.dupFrom) {
        if (!filled) { toast('Duplicate: press a clip first'); return; }
        st.dupFrom = { lane: at.lane, scene: at.scene };
        toast('Duplicate: now press where it goes');
        return;
      }
      actions.copySlot?.(st.dupFrom, { lane: at.lane, scene: at.scene });
      st.dupFrom = null;
    } else if (st.held.has('quantize')) {
      if (filled) actions.quantizeSlot?.(at.lane, at.scene);
    }
  }

  // A message from a controller: true if it is this module's (surface.js never sees it).
  function handle(m) {
    if (!isPush() || m.device !== dev()) return false;
    if (m.type === 'note' && m.number === TOUCH_STRIP_NOTE) {
      if (m.value > 0 && grid.state.shift) setStrip(st.strip === 'bend' ? 'mod' : 'bend');
      return true;
    }
    if (m.type === 'bend') return strip('bend', m.value);
    if (m.type === 'cc' && m.number === 1) return strip('mod', m.value);
    if (m.type === 'cc') {
      const name = NAME_OF.get(m.number);
      if (name) { press(name, m.value > 0); return true; }
      const r = REPEAT_RATES.findIndex((x) => x.cc === m.number);
      if (r >= 0) {
        if (!padMode() && st.held.has('duplicate')) {
          if (m.value > 0) {
            st.used = true;
            const g = session?.gridCells?.();
            const id = g?.scenes[grid.state.box.scene + grid.layout.sceneAt(m.number)];
            if (id) actions.duplicateScene?.(id);
          }
          return true;
        }
        if (!padMode()) return false;
        if (m.value > 0) setRate(r);
        return true;
      }
      const lower = m.number - PUSH_BUTTONS.lower0;
      if (st.held.has('fixedLength') && lower >= 0 && lower < 8) {
        if (m.value > 0 && lower < FIXED_BARS.length) {
          st.used = true;
          st.bars = FIXED_BARS[lower];
          actions.setRecLength?.(st.bars);
        }
        return true;
      }
      return false;
    }
    if (m.type === 'note' && !padMode() && (st.held.has('duplicate') || st.held.has('quantize'))) {
      const p = grid.layout.padAt(m.number);
      if (!p) return false;
      if (m.value > 0) sessionPad(p);
      return true;
    }
    return false;
  }

  // ---- Lights ----

  const shown = new Map();
  let driver = null, lastKey = '', lastDev = null, wasPad = false;

  function lights() {
    const out = new Map();
    const lit = (name, on) => out.set(`c${PUSH_BUTTONS[name]}`, [on ? '#ffffff' : '#262626']);
    lit('repeat', st.repeat);
    lit('duplicate', st.held.has('duplicate'));
    lit('quantize', st.held.has('quantize'));
    lit('fixedLength', (actions.recLength?.() || 0) > 0);
    if (padMode()) {
      REPEAT_RATES.forEach((r, i) => out.set(`c${r.cc}`, [i === st.rate ? (st.repeat ? '#00ff00' : '#404040') : '#141414']));
    }
    return out;
  }

  // Sends the lights that changed; the hub calls it after surface.js's refresh.
  function refresh() {
    if (!isPush()) { lastKey = ''; return; }
    const device = dev();
    if (device !== lastDev) {
      lastDev = device;
      driver = createDriver({ ...surface(), rgb: { kind: 'push-default' } });
      // Push 2's init set the strip to pitch bend: set it again if it was modulation.
      if (st.strip === 'mod' && surface()?.id === 'push-2') send(device, pushStripConfig('mod'));
    }
    const key = `${device}|${grid.state.mode}`;
    if (key !== lastKey) {
      lastKey = key;
      shown.clear();
      // Back in Session: the scene buttons surface.js leaves dark were lit as rates here.
      if (wasPad && !padMode()) {
        const theirs = grid.lights();
        for (const r of REPEAT_RATES) if (!theirs.get(`c${r.cc}`)?.[0]) send(device, [0xb0, r.cc, 0]);
      }
      wasPad = padMode();
    }
    for (const msg of driver.diff(lights(), shown)) send(device, msg);
  }

  // The messages this module takes (so the desktop app doesn't play them): the strip's touch,
  // and its bend where it is turned into modulation here.
  function taken() {
    if (!isPush()) return [];
    const out = [{ type: 'note', number: TOUCH_STRIP_NOTE }];
    if (st.strip === 'mod' && surface()?.id !== 'push-2') out.push({ type: 'bend', number: 0 });
    return out;
  }

  function reset() {
    stopAll();
    st.held.clear();
    st.dupFrom = null;
    lastKey = '';
    lastDev = null;
  }

  return { state: st, handle, notes: wrappedNotes, fast: wrappedFast, refresh, taken, setStrip, setRepeat, setRate, tick, reset, lights, get repeating() { return repeating(); }, held: reps };
}
