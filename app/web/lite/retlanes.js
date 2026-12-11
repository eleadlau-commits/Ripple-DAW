// Automation lanes for the return tracks and the master, as Live shows them under their
// headers in the Arrangement: in automation mode (Shift+A) each return row, and the master's,
// grows a lane on the song's time scale (the same view as the tracks') with the envelope its
// header's picker shows. Points are added, dragged, bent (Alt), deleted (double-click) and drawn
// in Draw Mode as on a track's lane (automation.js); the strip at the lane's top selects a time
// range for Insert Shape. One small 2D canvas per lane, drawn only when what it shows changed.

import { TRACK_H, gridLines, snap, gridStep } from './view.js';
import { grabAuto, addPoint, movePoint, moveSegment, valueAtY, pointY, band, paintStep } from './automation.js';
import * as L from '../../../core/lite.js';

export const RANGE_H = 14; // the strip at the top of a lane that selects time

// The parameters a return's or the master's lane can show: [[group, [{ key, name }]]].
// `returns`: how many return tracks the song has (a return sends only to those after it).
export function laneParams(owner, lane, returns = L.MAX_RETURNS) {
  const groups = [];
  if (L.isMasterLane(lane)) groups.push(['Mixer', [{ key: 'gain', name: 'Volume' }]]);
  else {
    const r = lane - L.RETURN_LANE;
    // A return sends only to the returns after it.
    groups.push(['Mixer', L.AUTOMATABLE.filter((a) => !a.device && (a.send == null || (a.send > r && a.send < Math.min(returns, owner.sends.length)))).map((a) => ({ key: a.key, name: a.name }))]);
  }
  for (const d of L.flatDevices(owner.devices || [])) {
    const list = L.kindParams(d.kind).map((p) => L.devKey(d.id, p.field)).map((key) => ({ key, name: L.autoName(owner, key) }));
    if (list.length) groups.push([L.deviceName(d), list]);
  }
  const gone = Object.keys(owner.automation || {}).filter((k) => L.devOfKey(k) && !L.findDevice(owner.devices || [], L.devOfKey(k).id));
  if (gone.length) groups.push(['Removed devices', gone.map((key) => ({ key, name: L.autoName(owner, key) }))]);
  return groups;
}

// A lane's own coordinates: the song's time scale across, its top at 0.
export const laneView = (view) => ({ x: (t) => view.x(t), time: (x) => view.time(x), y: () => 0, pps: view.pps });

export function createRetLanes({ view, song, change, ui, autorec, toast = () => {} }) {
  const lanes = new Map(); // lane → { canvas, key }
  const keyOf = (lane) => ui.autoKeys.get(lane) || 'gain';
  const ownerOf = (lane) => (song.room ? (L.isMasterLane(lane) ? L.masterTrack(song.room) : L.returnsOf(song.room)[lane - L.RETURN_LANE]) : null);
  const stored = (lane, key) => ownerOf(lane)?.automation?.[key] || [];
  let drag = null; // { lane, key, points, ... } while a press edits a lane
  let hot = null; // { lane, point }

  const snapped = (t, e) => (ui.snap && !e?.altKey ? snap(t, song.tempo(), view.pps, ui.gridPx) : Math.max(0, t));

  function attach(canvas, lane) {
    const was = lanes.get(lane);
    lanes.set(lane, { canvas, drawn: '' });
    if (was?.canvas === canvas) return;
    canvas.className = 'ret-auto';
    canvas.dataset.lane = lane;
    canvas.addEventListener('pointerdown', (e) => down(lane, e));
    canvas.addEventListener('pointermove', (e) => move(lane, e));
    canvas.addEventListener('pointerleave', () => { if (hot?.lane === lane) hot = null; });
    canvas.addEventListener('dblclick', (e) => double(lane, e));
  }
  function detach() { lanes.clear(); }

  const local = (canvas, e) => { const r = canvas.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };

  function down(lane, e) {
    if (e.button !== 0) return;
    const c = lanes.get(lane)?.canvas;
    if (!c) return;
    e.preventDefault();
    const { x, y } = local(c, e);
    const v = laneView(view), key = keyOf(lane), base = stored(lane, key);
    c.setPointerCapture(e.pointerId);
    if (y < RANGE_H) {
      // The strip at the top: a time selection on this lane (Insert Shape goes over it).
      const a = snapped(view.time(x), e);
      ui.range = { start: a, end: a, lanes: new Set([lane]) };
      drag = { lane, range: true, update: (x2, _y, ev) => { const b = snapped(view.time(x2), ev); ui.range = { start: Math.min(a, b), end: Math.max(a, b), lanes: new Set([lane]) }; }, finish: () => { if (!(ui.range.end > ui.range.start)) ui.range = null; } };
      return;
    }
    const g = grabAuto(base, v, lane, key, x, y);
    const d = { lane, key, x0: x, y0: y, points: base, moved: false };
    if (ui.drawMode && g?.point == null) {
      const step = gridStep(song.tempo(), view.pps, ui.gridPx);
      const paint = (x2, y2) => { d.points = paintStep(d.points, Math.max(0, view.time(x2)), step, valueAtY(v, lane, key, y2), key); };
      paint(x, y);
      d.update = (x2, y2) => paint(x2, y2);
      d.finish = () => commit(d, 'Draw automation');
    } else if (g?.segment != null && e.altKey) {
      const { top, bottom } = band(v, lane);
      d.update = (_x2, y2) => { d.points = L.bendSegment(base, g.segment, L.curveFor(base, g.segment, key, (y - y2) / (bottom - top))); };
      d.finish = () => d.moved && commit(d, 'Curve automation');
    } else if (g?.segment != null) {
      const { top, bottom } = band(v, lane);
      d.update = (_x2, y2) => { d.points = moveSegment(base, g.segment, key, (y - y2) / (bottom - top)); };
      d.finish = () => d.moved && commit(d, 'Automation');
    } else {
      let pts = base, i = g?.point;
      if (i == null) {
        [pts, i] = addPoint(base, snapped(view.time(x), e), valueAtY(v, lane, key, y));
        d.points = pts;
        d.added = true;
      }
      d.hot = i;
      d.update = (x2, y2, ev) => { d.points = movePoint(pts, i, ev.shiftKey ? pts[i][0] : snapped(view.time(x2), ev), valueAtY(v, lane, key, y2)); };
      d.finish = () => { if (d.moved || d.added) { if (d.added) d.addedAt = performance.now(); commit(d, d.added && !d.moved ? 'Add automation point' : 'Automation'); } };
    }
    drag = d;
  }

  function commit(d, label) {
    lastAdd = d.addedAt || lastAdd;
    return change(label, (w, r) => L.setAutomation(w, r, d.lane, d.key, d.points));
  }
  let lastAdd = -1e9;

  function move(lane, e) {
    const c = lanes.get(lane)?.canvas;
    if (!c) return;
    const { x, y } = local(c, e);
    if (drag && drag.lane === lane) {
      if (!drag.moved && Math.hypot(x - (drag.x0 ?? x), y - (drag.y0 ?? y)) < 3 && !drag.range && !ui.drawMode) return;
      drag.moved = true;
      drag.update(x, y, e);
      return;
    }
    if (drag) return;
    if (y < RANGE_H) { c.style.cursor = 'text'; hot = null; return; }
    const g = grabAuto(stored(lane, keyOf(lane)), laneView(view), lane, keyOf(lane), x, y);
    hot = g?.point != null ? { lane, point: g.point } : null;
    c.style.cursor = g?.point != null ? 'move' : g ? 'ns-resize' : 'crosshair';
  }

  function up() {
    if (!drag) return;
    const d = drag;
    drag = null;
    d.finish?.();
  }
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', up);

  function double(lane, e) {
    const c = lanes.get(lane)?.canvas;
    if (!c) return;
    if (performance.now() - lastAdd < 700) return; // the double-click's own first click added it
    const { x, y } = local(c, e);
    const key = keyOf(lane), pts = stored(lane, key);
    const g = grabAuto(pts, laneView(view), lane, key, x, y);
    if (g?.point != null) change('Delete automation point', (w, r) => L.setAutomation(w, r, lane, key, pts.filter((_, i) => i !== g.point)));
  }

  // Draws every lane whose picture changed: its grid, the time selection, the envelope and the
  // playhead.
  function draw(playhead) {
    if (!ui.auto) return;
    for (const [lane, l] of lanes) {
      const c = l.canvas;
      if (!c.isConnected) { lanes.delete(lane); continue; }
      const owner = ownerOf(lane);
      if (!owner) continue;
      const key = keyOf(lane);
      const pts = drag?.lane === lane && drag.points ? drag.points : autorec?.preview?.(lane, key) || owner.automation?.[key] || [];
      const w = c.clientWidth, h = c.clientHeight || TRACK_H;
      const ph = ui.playing ? Math.round(view.x(playhead)) : -1;
      const r = ui.range?.lanes?.has(lane) ? [ui.range.start, ui.range.end] : null;
      const sig = JSON.stringify([w, h, view.pps, view.scrollX, pts, key, hot?.lane === lane ? hot.point : -1, ph, r, autorec?.overridden?.(lane, key), song.tempo()]);
      if (sig === l.drawn) continue;
      l.drawn = sig;
      const dpr = window.devicePixelRatio || 1;
      if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) { c.width = Math.round(w * dpr); c.height = Math.round(h * dpr); }
      const g = c.getContext('2d');
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      g.clearRect(0, 0, w, h);
      g.fillStyle = '#0d0f14';
      g.fillRect(0, 0, w, h);
      g.fillStyle = 'rgba(255,255,255,0.035)';
      g.fillRect(0, 0, w, RANGE_H);
      for (const gl of gridLines(song.tempo(), view.time(0), view.time(w), view.pps, ui.gridPx || 14)) {
        g.fillStyle = gl.bar ? 'rgba(255,255,255,0.1)' : 'rgba(255,255,255,0.04)';
        g.fillRect(Math.round(view.x(gl.t)), 0, 1, h);
      }
      if (r) {
        g.fillStyle = 'rgba(255,255,255,0.12)';
        g.fillRect(view.x(r[0]), 0, view.x(r[1]) - view.x(r[0]), h);
      }
      drawEnvelope(g, view, lane, key, pts, owner, { hot: hot?.lane === lane ? hot.point : -1, overridden: autorec?.overridden?.(lane, key), width: w });
      if (ph >= 0) { g.fillStyle = '#46d1e0'; g.fillRect(ph - 1, 0, 2, h); }
    }
  }

  return { attach, detach, draw, keyOf, get dragging() { return !!drag; } };
}

// One envelope on a lane's canvas (its top at 0): the line through its points (curves drawn
// along their shape), the points, or a dashed line at the set value when it has none.
export function drawEnvelope(g, view, lane, key, pts, owner, { hot = -1, overridden = false, width }) {
  const v = laneView(view);
  const Y = (val) => pointY(v, lane, key, val);
  const colour = overridden ? '#6b707c' : '#ff5c6c';
  g.save();
  g.lineWidth = 1.5;
  g.strokeStyle = colour;
  g.beginPath();
  if (!pts.length) {
    g.setLineDash([4, 4]);
    g.globalAlpha = 0.55;
    const yy = Y(L.staticValue(owner, key));
    g.moveTo(0, yy);
    g.lineTo(width, yy);
    g.stroke();
  } else {
    g.moveTo(0, Y(pts[0][1]));
    pts.forEach(([pt, pv, c], i) => {
      const x = v.x(pt);
      g.lineTo(x, Y(pv));
      const nx = pts[i + 1];
      if (!c || !nx) return;
      const x1 = v.x(nx[0]);
      const steps = Math.min(200, Math.max(2, Math.ceil((x1 - x) / 3)));
      for (let k = 1; k < steps; k++) g.lineTo(x + ((x1 - x) * k) / steps, Y(pv + (nx[1] - pv) * L.curveShape(k / steps, c)));
    });
    g.lineTo(width, Y(pts[pts.length - 1][1]));
    g.stroke();
    g.fillStyle = colour;
    pts.forEach(([pt, pv], i) => {
      const x = v.x(pt);
      if (x < -6 || x > width + 6) return;
      g.beginPath();
      g.arc(x, Y(pv), i === hot ? 4.5 : 3, 0, Math.PI * 2);
      g.fill();
    });
  }
  g.restore();
  g.font = '600 10px system-ui, sans-serif';
  g.fillStyle = 'rgba(255,140,150,0.8)';
  g.fillText(L.autoName(owner, key), 6, TRACK_H - 10);
}
