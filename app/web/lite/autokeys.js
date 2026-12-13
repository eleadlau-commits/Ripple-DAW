// Automation from the keyboard, as Live 12.2 edits it: a focused lane (click it in automation
// mode) has an insert marker and at most one selected breakpoint. The rules are automation.js's
// pure functions; this keeps the focus, shows a breakpoint's edit before it is committed (one
// undo step on Enter, nothing on Escape) and gives the keys as commands.
//
// Keys (focused lane): Left/Right the marker along the grid (Shift: a bar), Alt+Left/Right to
// the previous/next breakpoint, Enter selects the breakpoint at the marker or makes one there,
// Tab/Shift+Tab the next/previous breakpoint, Up/Down the lane above/below, Alt+Up/Down the
// track's next/previous automated parameter (Shift+Alt: any parameter), Escape leaves the lane.
// With a breakpoint selected: Left/Right move it along the grid, Up/Down change its value
// (Shift: finer), typing a number sets it, Delete deletes it, Enter commits, Escape cancels.
// Ctrl+Z right after a committed edit undoes it and selects that breakpoint again.

import * as L from '../../../core/lite.js';
import { gridUnit } from './view.js';
import {
  movePoint, pointAt, nextPoint, gridMove, enterAt, stepValue, setValue, VALUE_STEP,
  autoValueText, parseAutoValue, cycleParam,
} from './automation.js';

export const EDIT_LABEL = 'Edit automation point';
export const DELETE_LABEL = 'Delete automation point';

export function createAutoKeys({ ui, song, view, change, toast, autoKey, selectLane, renderHeads, lastKey, dirty, sessionOpen = () => false }) {
  // ui.autoFocus: { lane, key, at (the insert marker, seconds), sel (a breakpoint, or null),
  // base and points (the envelope before and during a pending edit, or null), from (the
  // selected breakpoint's index when the edit began), typed (a value being typed) }.
  let lastCommit = null; // { lane, key, i, label }: Ctrl+Z selects breakpoint i again
  const f = () => ui.autoFocus;
  const track = (lane) => ui.tracks[lane];
  const stored = (x = f()) => track(x.lane)?.automation[x.key] || [];
  const current = (x = f()) => x.points || stored(x);
  const map = () => L.tempoMapOf(song.room);
  const changed = () => { dirty(); };
  // The focus, when the lane is still there and showing what it was focused on. A focus made
  // in a song that has since been replaced (opened, new, a template, a version restored) is
  // dropped, with its pending edit: it belongs to the song that was there.
  function active() {
    const x = f();
    if (x && x.song !== song.replaced) { forget(); return null; }
    if (!x || !ui.auto || !track(x.lane)) return null;
    if (autoKey(x.lane) !== x.key) { // the picker showed another parameter: start again there
      x.key = autoKey(x.lane);
      x.points = x.base = null;
      x.sel = null;
      x.typed = '';
    }
    return x;
  }
  const hasSel = () => active()?.sel != null;

  function focus(lane, t, sel = null) {
    commit();
    ui.autoFocus = { lane, key: autoKey(lane), at: Math.max(0, t), sel: null, base: null, points: null, from: null, typed: '', song: song.replaced };
    if (sel != null) select(sel);
    changed();
  }
  function blur() {
    if (f() && f().song !== song.replaced) return forget();
    commit();
    ui.autoFocus = null;
    changed();
  }
  // Leaves without writing anything: the song the focus was made in is gone.
  function forget() {
    ui.autoFocus = null;
    lastCommit = null;
    changed();
  }

  function select(i) {
    const x = f();
    if (!x.points) { x.base = stored(x); x.points = x.base; x.from = i; }
    x.sel = i;
    x.at = x.points[i][0];
    x.typed = '';
    const t = track(x.lane);
    toast(`${L.autoName(t, x.key)}: ${autoValueText(x.key, x.points[i][1])} at ${x.at.toFixed(3)} s`);
    changed();
  }

  // The pending edit into the song: one undo step (none when it changed nothing).
  function commit(label = EDIT_LABEL) {
    if (f() && f().song !== song.replaced) { forget(); return null; }
    const x = f();
    if (!x?.points) return null;
    const { lane, key, points, base, from } = x;
    x.points = x.base = null;
    x.sel = null;
    x.typed = '';
    changed();
    if (JSON.stringify(points) === JSON.stringify(base)) return null;
    lastCommit = { lane, key, i: from, label };
    return change(label, (w, r) => L.setAutomation(w, r, lane, key, points));
  }
  function cancel() {
    const x = f();
    x.points = x.base = null;
    x.sel = null;
    x.typed = '';
    toast('Automation edit cancelled');
    changed();
  }

  const unit = (t) => (lastKey()?.shiftKey ? { bars: 1 } : gridUnit(song.tempo(), view.pps, t, ui.gridPx));

  function horizontal(dir) {
    const x = active();
    if (x.sel != null) {
      const p = x.points[x.sel];
      x.points = movePoint(x.points, x.sel, gridMove(map(), p[0], dir, unit(p[0])), p[1]);
      x.at = x.points[x.sel][0];
    } else {
      x.at = gridMove(map(), x.at, dir, unit(x.at));
    }
    view.reveal?.(x.at);
    changed();
  }
  function jump(dir) {
    const x = active();
    const i = nextPoint(current(x), x.at, dir, x.sel);
    if (i < 0) return toast(dir > 0 ? 'No breakpoint after the insert marker' : 'No breakpoint before the insert marker');
    if (x.sel != null) return select(i);
    x.at = current(x)[i][0];
    changed();
  }
  function tab(dir) {
    const x = active();
    const i = nextPoint(current(x), x.at, dir, x.sel);
    if (i < 0) return toast(dir > 0 ? 'That was the last breakpoint' : 'That was the first breakpoint');
    select(i);
  }
  function enter() {
    const x = active();
    if (x.sel != null) {
      if (x.typed) applyTyped();
      return commit();
    }
    const t = track(x.lane);
    const [pts, i, added] = enterAt(stored(x), x.at, L.staticValue(t, x.key));
    if (added) { x.base = stored(x); x.points = pts; x.from = i; }
    select(i);
  }
  function escape() {
    const x = active();
    if (x.sel != null) return cancel();
    blur();
    toast('Left the automation lane');
  }
  function vertical(dir) {
    const x = active();
    if (x.sel != null) {
      x.typed = '';
      x.points = stepValue(x.points, x.sel, x.key, dir * VALUE_STEP * (lastKey()?.shiftKey ? 0.1 : 1));
      toast(`${L.autoName(track(x.lane), x.key)}: ${autoValueText(x.key, x.points[x.sel][1])}`);
      return changed();
    }
    // Up is the lane above (a lower number).
    const lane = Math.max(0, Math.min(ui.tracks.length - 1, x.lane - dir));
    if (lane === x.lane) return;
    selectLane(lane);
    focus(lane, x.at);
  }
  function cycle(dir, all) {
    const x = active();
    commit();
    const t = track(x.lane);
    const key = cycleParam(t, x.key, dir, all);
    if (key === x.key) return toast(all ? 'This track has no other parameter' : 'No other automated parameter on this track (Shift+Alt: any parameter)');
    ui.autoKeys.set(x.lane, key);
    x.key = key;
    renderHeads();
    toast(`Automation lane: ${L.autoName(t, key)}`);
    changed();
  }
  function del() {
    const x = active();
    const pts = current(x);
    const i = x.sel ?? pointAt(pts, x.at);
    if (i < 0) return;
    if (!x.points) { x.base = stored(x); x.from = i; }
    x.points = pts.filter((_, k) => k !== i);
    x.at = pts[i][0];
    commit(DELETE_LABEL);
  }
  function type(ch) {
    const x = active();
    x.typed += ch;
    toast(`${L.autoName(track(x.lane), x.key)}: ${x.typed}_ (Enter sets it, Escape cancels)`);
    changed();
  }
  function backspace() {
    const x = active();
    if (!x.typed) return del();
    x.typed = x.typed.slice(0, -1);
    toast(`${L.autoName(track(x.lane), x.key)}: ${x.typed}_`);
  }
  function applyTyped() {
    const x = f();
    const v = parseAutoValue(x.key, x.typed);
    x.typed = '';
    if (v == null) return toast('That isn\'t a value');
    x.points = setValue(x.points, x.sel, x.key, v);
  }
  async function undo() {
    const c = lastCommit;
    lastCommit = null;
    toast(`Undid ${await song.undo()}`);
    const x = f();
    if (!x || x.lane !== c.lane || x.key !== c.key) return;
    const pts = stored(x);
    if (c.i != null && c.i < pts.length) select(c.i);
  }

  const on = () => !!active() && !sessionOpen();
  const DIGITS = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '.', '-', 'L', 'R', 'C', 'I', 'N', 'F', 'K'];
  const commands = [
    { id: 'auto-key-left', name: 'Automation lane: insert marker (or the selected breakpoint) a grid step earlier (Shift: a bar)', keys: ['ArrowLeft', 'Shift+ArrowLeft'], when: on, run: () => horizontal(-1) },
    { id: 'auto-key-right', name: 'Automation lane: insert marker (or the selected breakpoint) a grid step later (Shift: a bar)', keys: ['ArrowRight', 'Shift+ArrowRight'], when: on, run: () => horizontal(1) },
    { id: 'auto-key-prev', name: 'Automation lane: jump to the previous breakpoint', keys: ['Alt+ArrowLeft'], when: on, run: () => jump(-1) },
    { id: 'auto-key-next', name: 'Automation lane: jump to the next breakpoint', keys: ['Alt+ArrowRight'], when: on, run: () => jump(1) },
    { id: 'auto-key-tab', name: 'Automation lane: select the next breakpoint', keys: ['Tab'], when: on, run: () => tab(1) },
    { id: 'auto-key-shift-tab', name: 'Automation lane: select the previous breakpoint', keys: ['Shift+Tab'], when: on, run: () => tab(-1) },
    { id: 'auto-key-enter', name: 'Automation lane: select the breakpoint at the insert marker, or make one; with one selected, commit', keys: ['Enter'], when: on, run: enter },
    { id: 'auto-key-escape', name: 'Automation lane: cancel the breakpoint\'s edit, or leave the lane', keys: ['Escape'], when: on, run: escape },
    { id: 'auto-key-up', name: 'Automation lane: the selected breakpoint up (Shift: finer), or the lane above', keys: ['ArrowUp', 'Shift+ArrowUp'], when: on, run: () => vertical(1) },
    { id: 'auto-key-down', name: 'Automation lane: the selected breakpoint down (Shift: finer), or the lane below', keys: ['ArrowDown', 'Shift+ArrowDown'], when: on, run: () => vertical(-1) },
    { id: 'auto-key-param-up', name: 'Automation lane: the track\'s previous automated parameter', keys: ['Alt+ArrowUp'], when: on, run: () => cycle(-1, false) },
    { id: 'auto-key-param-down', name: 'Automation lane: the track\'s next automated parameter', keys: ['Alt+ArrowDown'], when: on, run: () => cycle(1, false) },
    { id: 'auto-key-any-up', name: 'Automation lane: the track\'s previous parameter', keys: ['Shift+Alt+ArrowUp', 'Alt+Shift+ArrowUp'], when: on, run: () => cycle(-1, true) },
    { id: 'auto-key-any-down', name: 'Automation lane: the track\'s next parameter', keys: ['Shift+Alt+ArrowDown', 'Alt+Shift+ArrowDown'], when: on, run: () => cycle(1, true) },
    { id: 'auto-key-delete', name: 'Automation lane: delete the selected breakpoint (or the one at the insert marker)', keys: ['Delete'], when: () => on() && (hasSel() || pointAt(current(), f().at) >= 0), run: del },
    { id: 'auto-key-backspace', name: 'Automation lane: delete the selected breakpoint, or the last typed character', keys: ['Backspace'], when: () => on() && (hasSel() || pointAt(current(), f().at) >= 0), run: backspace },
    { id: 'auto-key-type', name: 'Automation lane: type the selected breakpoint\'s value', keys: DIGITS, when: hasSel, run: () => type(lastKey()?.key || '') },
    { id: 'auto-key-undo', name: 'Undo the breakpoint\'s edit and select it again', keys: ['Ctrl+Z'], when: () => !!lastCommit && !!active() && !active().points && song.undos.at(-1)?.label === lastCommit.label, run: undo },
  ];

  return {
    commands,
    focus,
    blur,
    forget,
    commit,
    active,
    // A press on the timeline: on an automation lane it focuses that lane, elsewhere it leaves.
    pressed(lane, t, sel = null) { if (lane == null) { if (f()) blur(); return; } focus(lane, t, sel); },
    // The lane's points while a breakpoint's edit is pending (the timeline draws them), or null.
    pending: (lane) => (active()?.lane === lane ? f().points : null),
    // What the timeline draws: { lane, at, sel } or null.
    shown: () => { const x = active(); return x ? { lane: x.lane, at: x.at, sel: x.sel } : null; },
    // For the timeline's redraw check.
    stamp: () => { const x = f(); return x ? `${x.lane}:${x.key}:${x.at}:${x.sel}:${x.points ? JSON.stringify(x.points[x.sel ?? 0] || x.points.length) + x.points.length : ''}` : ''; },
  };
}
