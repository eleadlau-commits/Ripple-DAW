// The Push-class controller surface: a grid controller (Push 2 or 3 in User mode, a Launchpad in
// programmer mode, or any grid) plays Ripple as Push plays Live. The models are data
// (surface-push.js, surfaces/launchpad.js); the hardware layer (surface-hw.js) says where the
// pads and buttons are and turns colours into LED messages.
//
// The pads, by mode:
// - **Session**: an 8 × 8 box of Session View (outlined there); a pad launches its slot (or
//   records into an empty one on an armed track), the scene buttons launch scenes, the arrows
//   move the box. Each pad lights in its track's colour, pulsing green while it plays, flashing
//   while it waits, pulsing red while it records.
// - **Note**: the target track (armed, else selected) in the clip's scale, Push's 4ths layout: in
//   key (each column a step of the scale, a row three steps up) or chromatic (a semitone a column,
//   a fourth a row, notes outside the scale dark). The root is the track's colour.
// - **Drum**: four 4 × 4 blocks of a Drum Rack's pads (Novation's drum layout).
// - **Steps**: the 16-step drum sequencer (surface-steps.js): steps above, drums lower left,
//   velocity lower right. Steps write into the target track's clip (app: surface-app.js).
// - **Custom**: one of the song's Custom Layouts (core/surface.js), pads to notes as saved.
//
// The eight encoders (Push): **Device** mode moves the selected device's parameters, eight a
// bank (the display's upper buttons pick the bank, Page ‹ › steps it); **Mix** mode moves the
// box's eight tracks' volume, pan or a send (the upper buttons pick which; Mix again steps it).
// The display's lower buttons select the box's tracks. Play, Record, Undo and Metronome are the
// app's commands. Push 2's display stays dark (the page shows what changed).
//
// Buttons: Launchpad top row 91..94 arrows, 95 Session, 96 Note (again: in key / chromatic), 97
// Drum (again: drum pads / steps), 98 Custom (again: the next layout). Push: Session, Note (back
// to the last pad mode), Layout (the next pad mode), Scale (in key / chromatic), Octave ‹ ›
// (octave, or drum bank), Page ‹ › (steps page, or encoder bank), Device, Mix, the arrows (the
// box in Session, the selected track otherwise). Push's track buttons, as on Live's Push: Mute
// and Solo the selected track (held, with the lower buttons: those tracks; in Session, with a
// pad: its track), Stop Clip stops the selected track's clip (with Shift: all; held: a lower
// button's or a pad's track), Delete deletes the selected device (held: a Session pad's clip, a
// step), Select held picks a Session pad's slot without launching it, Master selects the master.
// A held one acts on what is pressed with it; tapped, it acts on the selected track. Pad
// pressure (Push's polyphonic aftertouch) presses the note its pad holds.
//
// In the desktop app the pads' notes are played by the app itself, as a keyboard is
// (ripple-native surface.rs): the page sends the pad → note table whenever it changes
// (`fast.set`), so a pad sounds on its own frame, with no trip through the page.

import { SIZE, layoutOf, pressOf, createDriver, dimmed } from './surface-hw.js';
import { notePad, noteRole, drumPad, drumBlock, moveBox } from './grid.js';
import { bankOf } from './surfaces/devices.js';
import { stepPad, velocityLevel, levelOf, drumOf, stepNow, PAGE } from './surface-steps.js';

export const PAD_MODES = ['note', 'drum', 'steps', 'custom'];
export const MODES = ['session', ...PAD_MODES];
// Push's track buttons that act on what is pressed while they are held (or, tapped, on the
// selected track).
export const HOLDS = ['mute', 'solo', 'stopClip', 'delete', 'select'];
export const MIX_PAGES = [['gain', 'Volume'], ['pan', 'Pan'], ...'ABCDEF'.split('').map((k) => [`send${k}`, `Send ${k}`])];

// Colours of the lights.
export const C = { off: null, green: '#00ff00', red: '#ff0000', white: '#ffffff', dim: '#262626', mid: '#707070', amber: '#ff8000', blue: '#2060ff' };
const DRUM_BLOCKS = ['#2060ff', '#ff8000', '#ff40c0', '#00e0e0'];
const FALLBACK = '#46d1e0';

// One encoder step's travel (Push: about 210 steps a turn): 1/128, finer with Shift.
export const encoderDelta = (raw, fine = false) => {
  const r = Math.max(0, Math.min(127, Math.round(raw)));
  return (r < 64 ? r : r - 128) / (fine ? 512 : 128);
};

// host: session (session.js: gridCells, launchSlotOf, launchSceneOf, setBox), send(device,
// bytes), toast(text), notes ({ on(pitch, v), off(pitch), scale() → { root, steps }, color() }),
// steps ({ view(pitch) → { steps, hits: Map, rate, beat }, press(pitch, s, v) }), layouts() → the
// song's Custom Layouts, mixer ({ lanes() → lanes in box order, color(lane), selected(),
// select(lane) }), device() and control (devices.js), transport ({ run(id), playing(),
// recording(), metronome() }), fast ({ active(), tracks(), set(device, pairs, tracks) }) for the
// desktop app. The track buttons use session's stopTrackOf(lane), stopAllClips(),
// clearSlotOf(lane, scene) and selectSlotOf(lane, scene), mixer's toggle(lane, 'mute' | 'solo')
// and master(), notes' pressure(pitch, value), and transport's run('device-delete').
export function createSurface({ session, send, toast = () => {}, notes = null, steps = null, layouts = () => [], mixer = null, device = () => null, control = null, transport = null, fast = null }) {
  const st = {
    device: null, surface: null, on: true,
    box: { track: 0, scene: 0 },
    mode: 'session', padMode: 'note',
    octave: 4, inKey: true, drum: 0,
    seq: { offset: 0, pad: 0, page: 0, level: 12 },
    custom: 0,
    enc: 'device', bank: 0, devId: null, mix: 0,
    shift: false,
    // Track buttons held down (HOLDS), and those that acted on something pressed with them.
    hold: new Set(), used: new Set(),
  };
  let layout = layoutOf(null), driver = createDriver(null);
  const shown = new Map();
  const held = new Map(); // pad note → { pitch, native }
  let fastKey = '';
  let settleTimer = 0;

  const scale = () => notes?.scale?.() || { root: 0, steps: [0, 2, 4, 5, 7, 9, 11] };
  const color = () => notes?.color?.() || FALLBACK;
  const customLayout = () => { const l = layouts() || []; return l.length ? l[Math.min(st.custom, l.length - 1)] : null; };

  // The pitch a pad plays in the mode the surface is in (null: none).
  function pitchOf(col, row) {
    if (st.mode === 'note') return notePad(col, row, { ...scale(), octave: st.octave, inKey: st.inKey });
    if (st.mode === 'drum') return drumPad(col, row, st.drum);
    if (st.mode === 'steps') { const p = stepPad(col, row); return p.kind === 'drum' ? drumOf(p.i, st.seq.offset) : null; }
    if (st.mode === 'custom') return customLayout()?.pads[row * SIZE + col] ?? null;
    return null;
  }

  function endHeld() {
    for (const h of held.values()) if (!h.native) notes?.off(h.pitch);
    held.clear();
  }

  function setMode(mode) {
    if (!MODES.includes(mode)) return;
    if (mode === 'custom' && !(layouts() || []).length) { toast('No Custom Layouts yet: make one in the Control Surface panel (Ctrl+K: Control surface)'); return; }
    endHeld();
    st.mode = mode;
    if (mode !== 'session') st.padMode = mode;
    session.setBox?.(st.device && mode === 'session' ? st.box : null);
    toast(modeName());
    refresh();
  }

  function modeName() {
    if (st.mode === 'session') return 'Surface: Session';
    if (st.mode === 'note') return `Surface: Note (${st.inKey ? 'in key' : 'chromatic'})`;
    if (st.mode === 'drum') return 'Surface: Drum pads';
    if (st.mode === 'steps') return 'Surface: Steps (16-step drum sequencer)';
    return `Surface: Custom (${customLayout()?.name || ''})`;
  }

  function nextPadMode() {
    const i = PAD_MODES.indexOf(st.mode);
    let next = PAD_MODES[(i + 1) % PAD_MODES.length];
    if (next === 'custom' && !(layouts() || []).length) next = 'note';
    setMode(next);
  }

  // ---- Pads ----

  // A Session pad pressed with a track button held: what that button does to its slot or track.
  function heldOnSlot(lane, id) {
    const name = ['delete', 'select', 'stopClip', 'mute', 'solo'].find((n) => st.hold.has(n));
    if (!name) return false;
    st.used.add(name);
    if (name === 'delete') { session.clearSlotOf?.(lane, id); toast('Surface: clip deleted'); }
    else if (name === 'select') session.selectSlotOf?.(lane, id);
    else if (name === 'stopClip') session.stopTrackOf?.(lane);
    else trackButton(name, lane);
    refresh();
    return true;
  }

  function pad(p, m) {
    const key = layout.pad(p.col, p.row);
    if (st.mode === 'session') {
      if (!(m.value > 0)) return;
      const g = session.gridCells?.();
      if (!g) return;
      const lane = g.cols[st.box.track + p.col], id = g.scenes[st.box.scene + p.row];
      if (lane != null && id && !heldOnSlot(lane, id)) session.launchSlotOf(lane, id);
      return;
    }
    if (st.mode === 'steps') {
      const sp = stepPad(p.col, p.row);
      if (sp.kind === 'velocity') {
        if (m.value > 0) { st.seq.level = sp.i; toast(`Steps: velocity ${velocityLevel(sp.i)}`); refresh(); }
        return;
      }
      if (sp.kind === 'step') {
        if (!(m.value > 0)) return;
        const pitch = drumOf(st.seq.pad, st.seq.offset);
        const s = st.seq.page * PAGE + sp.s;
        // With Delete held, a step that is on goes off (and one that is off stays off).
        if (st.hold.has('delete')) {
          st.used.add('delete');
          if (pitch != null && steps?.view(pitch)?.hits.has(s)) steps.press(pitch, s, velocityLevel(st.seq.level));
        } else if (pitch != null) steps?.press(pitch, s, velocityLevel(st.seq.level));
        refresh();
        return;
      }
      if (m.value > 0) st.seq.pad = sp.i; // a drum pad also picks the drum the steps show
    }
    if (m.value > 0) {
      const pitch = pitchOf(p.col, p.row);
      if (pitch == null) return;
      const native = !!fast?.active();
      if (held.has(key) && !held.get(key).native) notes?.off(held.get(key).pitch);
      held.set(key, { pitch, native });
      if (!native) notes?.on(pitch, Math.max(1, Math.round(m.value * 127)));
    } else if (held.has(key)) {
      const h = held.get(key);
      held.delete(key);
      if (!h.native) notes?.off(h.pitch);
    }
    refresh();
  }

  // A pad's pressure (polyphonic aftertouch): to the note it holds (the desktop app's own pads
  // are pressed there, ripple-native midi.rs).
  function pressure(p, value) {
    const h = held.get(layout.pad(p.col, p.row));
    if (h && !h.native) notes?.pressure?.(h.pitch, Math.max(0, Math.min(1, value)));
  }

  function scene(row) {
    if (st.mode !== 'session') return;
    const g = session.gridCells?.();
    const id = g?.scenes[st.box.scene + row];
    if (id) session.launchSceneOf(id);
  }

  function move(dir, page = false) {
    const g = session.gridCells?.();
    st.box = moveBox(st.box, dir, g?.cols.length || 0, g?.scenes.length || 0, page);
    session.setBox?.(st.device && st.mode === 'session' ? st.box : null);
    refresh();
  }

  function octave(by) {
    if (st.mode === 'note') { st.octave = Math.max(0, Math.min(9, st.octave + by)); toast(`Surface: octave ${st.octave - 1}`); }
    else if (st.mode === 'drum') st.drum = Math.max(-32, Math.min(64, st.drum + 16 * by));
    else if (st.mode === 'steps') { st.seq.offset = Math.max(-36, Math.min(76, st.seq.offset + 16 * by)); }
    refresh();
  }

  function stepPage(by) {
    const v = steps?.view(drumOf(st.seq.pad, st.seq.offset));
    const pages = Math.max(1, Math.ceil((v?.steps || 16) / PAGE));
    st.seq.page = Math.max(0, Math.min(pages - 1, st.seq.page + by));
    toast(`Steps: ${st.seq.page * PAGE + 1} to ${Math.min(v?.steps || 16, (st.seq.page + 1) * PAGE)}`);
    refresh();
  }

  // ---- Encoders ----

  function encTargets() {
    if (st.enc === 'mix') {
      const lanes = (mixer?.lanes() || []).slice(st.box.track, st.box.track + SIZE);
      const [key, name] = MIX_PAGES[st.mix];
      return { title: `Mixer: ${name}`, params: lanes.map((lane) => ({ name: `${lane + 1}`, target: `track:${lane}:${key}` })) };
    }
    const d = device();
    if (!d) return null;
    if (d.id !== st.devId) { st.devId = d.id; st.bank = 0; }
    const b = bankOf(d.params, st.bank);
    st.bank = b.bank;
    return { title: `${d.name} (bank ${b.bank + 1} of ${b.banks})`, params: b.params, banks: b.banks };
  }

  function encoder(i, raw) {
    if (!control) return;
    const t = encTargets();
    const p = t?.params[i];
    if (!p) { if (!t) toast('Select a device to control it from the encoders'); return; }
    const cur = control.get(p.target) ?? 0;
    const pos = Math.max(0, Math.min(1, cur + encoderDelta(raw, st.shift)));
    control.set(p.target, pos, true);
    clearTimeout(settleTimer);
    settleTimer = setTimeout(() => control.settle?.(), 500);
  }

  function setEnc(mode) {
    if (mode === 'mix' && st.enc === 'mix') st.mix = (st.mix + 1) % Math.min(MIX_PAGES.length, 2 + (mixer?.sends?.() ?? 2));
    st.enc = mode;
    const t = encTargets();
    toast(t ? t.title : 'Device: select a device to control it from the encoders');
    refresh();
  }

  function bank(by, to = null) {
    if (st.enc === 'mix') {
      const n = Math.min(MIX_PAGES.length, 2 + (mixer?.sends?.() ?? 2));
      st.mix = to != null ? Math.min(n - 1, to) : Math.max(0, Math.min(n - 1, st.mix + by));
    } else {
      const d = device();
      if (!d) return;
      st.bank = bankOf(d.params, to != null ? to : st.bank + by).bank;
    }
    const t = encTargets();
    if (t) toast(`${t.title}: ${t.params.map((p) => p.name).join(', ')}`);
    refresh();
  }

  // ---- Buttons ----

  // Mute or Solo on `lane`.
  function trackButton(name, lane) {
    if (lane == null || !mixer?.toggle) return;
    mixer.toggle(lane, name);
    toast(`Surface: ${name === 'mute' ? 'mute' : 'solo'} track ${lane + 1}`);
  }

  // A track button tapped (let go without anything pressed with it): on the selected track.
  function tap(name) {
    const lane = mixer?.selected?.();
    if (name === 'mute' || name === 'solo') trackButton(name, lane);
    else if (name === 'stopClip') {
      if (st.shift) { session.stopAllClips?.(); toast('Surface: stop all clips'); }
      else if (lane != null) session.stopTrackOf?.(lane);
    } else if (name === 'delete') {
      toast(transport?.run('device-delete') ? 'Surface: device deleted' : 'Surface: select a device to delete it, or hold Delete and press a clip');
    }
    refresh();
  }

  function button(name, m) {
    const down = m.value > 0;
    if (name === 'shift') { st.shift = down; return; }
    if (HOLDS.includes(name)) {
      if (down) { st.hold.add(name); st.used.delete(name); refresh(); return; }
      if (!st.hold.delete(name)) return;
      if (!st.used.has(name)) tap(name); else refresh();
      return;
    }
    if (!down) return;
    const upper = /^upper(\d)$/.exec(name), lower = /^lower(\d)$/.exec(name);
    if (upper) { bank(0, Number(upper[1])); return; }
    if (lower) {
      const lane = (mixer?.lanes() || [])[st.box.track + Number(lower[1])];
      if (lane == null) return;
      // With Mute, Solo or Stop Clip held: that track's; else it is selected.
      const holding = ['mute', 'solo', 'stopClip'].find((n) => st.hold.has(n));
      if (holding) { st.used.add(holding); if (holding === 'stopClip') session.stopTrackOf?.(lane); else trackButton(holding, lane); refresh(); return; }
      mixer.select(lane); refresh();
      return;
    }
    if (name === 'master') { mixer?.master?.(); toast('Surface: master'); refresh(); return; }
    const nav = ['up', 'down', 'left', 'right'].includes(name);
    switch (name) {
      case 'session': setMode('session'); return;
      case 'note':
        if (layout.id === 'programmer' && st.mode === 'note') { st.inKey = !st.inKey; toast(modeName()); refresh(); return; }
        setMode(layout.id === 'programmer' ? 'note' : st.mode === 'session' ? st.padMode : 'note');
        return;
      case 'drum': setMode(st.mode === 'drum' ? 'steps' : 'drum'); return;
      case 'custom': {
        const n = (layouts() || []).length;
        if (st.mode === 'custom' && n) st.custom = (st.custom + 1) % n;
        endHeld();
        setMode('custom');
        return;
      }
      case 'layout': nextPadMode(); return;
      case 'scale': st.inKey = !st.inKey; toast(st.inKey ? 'Surface: in key' : 'Surface: chromatic'); refresh(); return;
      case 'octaveUp': octave(1); return;
      case 'octaveDown': octave(-1); return;
      case 'pageLeft': case 'pageRight': {
        const by = name === 'pageLeft' ? -1 : 1;
        if (st.mode === 'steps') stepPage(by); else bank(by);
        return;
      }
      case 'device': setEnc('device'); return;
      case 'mix': setEnc('mix'); return;
      case 'play': transport?.run('play'); return;
      case 'record': transport?.run('record'); return;
      case 'undo': transport?.run(st.shift ? 'redo' : 'undo'); return;
      case 'metronome': transport?.run('metronome'); return;
      default: break;
    }
    if (!nav) return;
    if (st.mode === 'session') { move(name, st.shift); return; }
    // Launchpad: up and down move by octaves (or drum banks), left and right turn the steps'
    // pages (or, in note mode, in key / chromatic). Push: up and down too; left and right select
    // the next track.
    if (name === 'up' || name === 'down') { octave(name === 'up' ? 1 : -1); return; }
    const by = name === 'left' ? -1 : 1;
    if (st.mode === 'steps') { stepPage(by); return; }
    if (layout.id === 'programmer' && st.mode === 'note') { st.inKey = !st.inKey; toast(modeName()); refresh(); return; }
    const lanes = mixer?.lanes() || [];
    const at = lanes.indexOf(mixer?.selected());
    const lane = lanes[Math.max(0, Math.min(lanes.length - 1, (at < 0 ? 0 : at) + by))];
    if (lane != null) { mixer.select(lane); refresh(); }
  }

  // A message from a controller ({ type, number, value, device }): true if the surface took it.
  function handle(m) {
    if (!st.on || !m.device) return false;
    if (m.device !== st.device) return false;
    const p = pressOf(layout, m.type, m.number);
    if (!p) return false;
    if (p.kind === 'pad') pad(p, m);
    else if (p.kind === 'scene') { if (m.value > 0) scene(p.row); }
    else if (p.kind === 'pressure') pressure(p, m.value);
    else if (p.kind === 'button') button(p.name, m);
    else if (p.kind === 'encoder') encoder(p.i, m.value * 127);
    return true;
  }

  // ---- Lights ----

  function padLight(col, row, g, heldPitches) {
    if (st.mode === 'session') {
      const lane = g?.cols[st.box.track + col], id = g?.scenes[st.box.scene + row];
      const c = lane != null && id ? g.cell(lane, id) : null;
      if (!c || c.state === 'empty') return [C.off];
      if (c.state === 'playing') return [C.green, 2];
      if (c.state === 'queued') return [C.green, 1];
      if (c.state === 'recording') return [C.red, 2];
      if (c.state === 'armed') return [dimmed(C.red, 0.3)];
      return [c.color || FALLBACK];
    }
    if (st.mode === 'steps') {
      const sp = stepPad(col, row);
      const pitch = drumOf(st.seq.pad, st.seq.offset);
      if (sp.kind === 'velocity') return [sp.i === st.seq.level ? C.white : dimmed(color(), 0.12 + (0.5 * sp.i) / 15)];
      if (sp.kind === 'drum') {
        const p = drumOf(sp.i, st.seq.offset);
        if (p == null) return [C.off];
        if (heldPitches.has(p)) return [C.green];
        if (sp.i === st.seq.pad) return [color()];
        return [steps?.view(p)?.hits.size ? dimmed(color(), 0.45) : dimmed(color(), 0.15)];
      }
      const v = stepView ?? (stepView = steps?.view(pitch));
      const s = st.seq.page * PAGE + sp.s;
      if (!v || s >= v.steps) return [C.off];
      const now = stepNow(v.beat, v.steps, v.rate);
      if (now === s) return [C.white];
      const hit = v.hits.get(s);
      if (hit != null) return [dimmed(color(), 0.35 + (0.65 * levelOf(hit)) / 15)];
      return [(s % 4 === 0) ? '#303030' : '#141414'];
    }
    const p = pitchOf(col, row);
    if (p == null) return [C.off];
    if (heldPitches.has(p)) return [C.green];
    if (st.mode === 'drum') return [DRUM_BLOCKS[drumBlock(col, row)]];
    const role = noteRole(p, scale());
    if (role === 'root') return [color()];
    if (role === 'scale') return [st.mode === 'custom' ? C.mid : '#a0a0a0'];
    return [st.mode === 'custom' ? '#1c1c1c' : C.off];
  }

  let stepView = null;
  function lights() {
    const out = new Map();
    const g = st.mode === 'session' ? session.gridCells?.() : null;
    const heldPitches = new Set([...held.values()].map((h) => h.pitch));
    stepView = null;
    for (let row = 0; row < SIZE; row++) {
      for (let col = 0; col < SIZE; col++) out.set(`n${layout.pad(col, row)}`, padLight(col, row, g, heldPitches));
      let sc = [C.off];
      if (st.mode === 'session') {
        const id = g?.scenes[st.box.scene + row];
        const s = id ? g.scene(id) : 'none';
        sc = s === 'playing' ? [C.green, 2] : s === 'queued' ? [C.green, 1] : s === 'none' ? [C.off] : [C.dim];
      }
      out.set(`c${layout.scene(row)}`, sc);
    }
    const b = layout.buttons;
    const lit = (name, on, hex = C.white) => { if (b[name] != null) out.set(`c${b[name]}`, [on ? hex : C.dim]); };
    if (layout.id === 'programmer') {
      for (const name of ['up', 'down', 'left', 'right']) lit(name, false);
      lit('session', st.mode === 'session', C.green);
      lit('note', st.mode === 'note', C.green);
      lit('drum', st.mode === 'drum' || st.mode === 'steps', st.mode === 'steps' ? C.amber : C.green);
      lit('custom', st.mode === 'custom', C.green);
    } else {
      lit('session', st.mode === 'session');
      lit('note', st.mode !== 'session');
      lit('layout', false); lit('scale', st.mode === 'note' && st.inKey);
      lit('octaveUp', st.mode !== 'session'); lit('octaveDown', st.mode !== 'session');
      lit('pageLeft', true); lit('pageRight', true);
      lit('device', st.enc === 'device'); lit('mix', st.enc === 'mix');
      for (const name of ['up', 'down', 'left', 'right']) lit(name, true);
      lit('play', !!transport?.playing?.(), C.green);
      lit('record', !!transport?.recording?.(), C.red);
      lit('metronome', !!transport?.metronome?.());
      lit('undo', true);
      // The track buttons: lit while held.
      for (const name of HOLDS) lit(name, st.hold.has(name));
      lit('master', false);
      // The upper row: the banks (Device) or the mixer's pages (Mix); the lower: the tracks.
      const t = encTargets();
      const pages = st.enc === 'mix' ? Math.min(MIX_PAGES.length, 2 + (mixer?.sends?.() ?? 2)) : t?.banks || 0;
      const sel = st.enc === 'mix' ? st.mix : st.bank;
      for (let i = 0; i < SIZE; i++) out.set(`c${b[`upper${i}`]}`, [i >= pages ? C.off : i === sel ? C.white : C.dim]);
      const lanes = (mixer?.lanes() || []).slice(st.box.track, st.box.track + SIZE);
      for (let i = 0; i < SIZE; i++) {
        const lane = lanes[i];
        out.set(`c${b[`lower${i}`]}`, [lane == null ? C.off : lane === mixer.selected() ? C.white : dimmed(mixer.color(lane) || FALLBACK, 0.5)]);
      }
    }
    return out;
  }

  // The pad → note table the desktop app plays (pads that play nothing are left out).
  function padTable() {
    if (st.mode === 'session') return [];
    const out = [];
    for (let row = 0; row < SIZE; row++) for (let col = 0; col < SIZE; col++) {
      const p = pitchOf(col, row);
      if (p != null) out.push([layout.pad(col, row), p]);
    }
    return out;
  }

  // Sends the lights that changed (and the desktop app's pad table); call it every frame or so.
  function refresh() {
    if (!st.device) return;
    if (fast?.active()) {
      const table = padTable();
      const tracks = fast.tracks?.() || [];
      const key = `${st.device}|${JSON.stringify(table)}|${tracks.join(',')}`;
      if (key !== fastKey) { fastKey = key; fast.set(st.device, table, tracks); }
    }
    for (const msg of driver.diff(lights(), shown)) send(st.device, msg);
  }

  // The surface on `name` (its output, which takes the lights), as model `surface`.
  function setDevice(name, surface = null) {
    if (st.device && fast?.active()) fast.set(st.device, []);
    endHeld();
    st.device = name;
    st.surface = surface;
    layout = layoutOf(surface);
    driver = createDriver(surface);
    shown.clear();
    fastKey = '';
    session.setBox?.(name && st.mode === 'session' ? st.box : null);
    refresh();
  }

  return {
    state: st,
    handle,
    refresh,
    move,
    setMode,
    pitchOf,
    lights,
    padTable,
    get layout() { return layout; },
    setDevice,
    setOn(on) {
      st.on = on;
      if (!on) { if (st.device && fast?.active()) fast.set(st.device, []); endHeld(); st.device = null; session.setBox?.(null); }
    },
  };
}
