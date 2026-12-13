// Clip envelopes, edited in the clip view (the bottom panel, Alt+E on a selected clip), as
// Ableton's Envelopes box: an audio clip's volume and pan, a MIDI clip's device parameters. The
// envelope belongs to the clip and plays with it (core/arrange.js): an audio clip's points sit on
// its recording, so they stay with the sound when it is trimmed or moved; a MIDI clip's on its
// beats. Click to add a point, drag one, double-click one to delete it; Delete clears the
// envelope; Esc closes.
//
// Session slots have them too (id 'slot:<lane>:<scene id>'): they loop with the slot's clip. A
// return's envelope clip (lane RETURN_LANE + r) is nothing but envelopes, on beats.
// Linked/Unlinked, as Live's: an unlinked envelope loops on its own length (in beats) from the
// clip's start, whatever the clip's loop; the editor shows its loop and greys the repeats.

import * as L from '../../../core/lite.js';
import * as A from '../../../core/arrange.js';
import * as M from '../../../core/model.js';

const PAD = 10;
const HIT = 7;

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

// Where a value sits, 0 (bottom) to 1 (top), and back, for each kind of envelope. Volume runs
// from silence to the clip's own level (0 dB) on a dB scale.
export function envY(key, v) {
  if (key === 'gain') return v <= 0 ? 0 : Math.max(0, Math.min(1, (20 * Math.log10(v) + 60) / 60));
  if (key === 'pan') return (Math.max(-1, Math.min(1, v)) + 1) / 2;
  return L.autoY(key, v);
}
export function envValue(key, y) {
  y = Math.max(0, Math.min(1, y));
  if (key === 'gain') return y <= 0.001 ? 0 : Math.round(10 ** ((y * 60 - 60) / 20) * 10000) / 10000;
  if (key === 'pan') return Math.round((y * 2 - 1) * 1000) / 1000;
  return L.autoValue(key, y);
}
export function envText(key, v) {
  if (key === 'gain') return v <= 0 ? '-inf dB' : `${(20 * Math.log10(v)).toFixed(1)} dB`;
  if (key === 'pan') return v === 0 ? 'C' : `${Math.round(Math.abs(v) * 50)}${v < 0 ? 'L' : 'R'}`;
  return L.autoText(key, v);
}

// The envelopes a clip offers: [[key, name]]. A session slot's audio clip offers its track's
// devices and sends too (the engine plays them while it plays).
export function envKeys(c, track) {
  // Each device's parameters, by instance (dev:<id>:<field>).
  const dev = L.flatDevices(track?.devices || []).flatMap((d) => L.deviceParams(d).map((p) => L.devKey(d.id, p.field)).map((k) => [k, L.autoName(track, k)]));
  // A return's envelope clip: its devices, its volume and pan.
  if (c.env) return [...dev, ['gain', 'Return volume'], ['pan', 'Return pan']];
  if (!c.midi) return [['gain', 'Clip volume'], ['pan', 'Clip pan'], ...(c.slot ? dev : [])];
  const plugs = c.slot ? [] : (track?.plugins || []).flatMap((p) => Object.entries(p.names || {}).map(([id, name]) => [L.plugKey(p.slot, Number(id)), `${p.name}: ${name}`]));
  const sends = c.slot ? L.AUTOMATABLE.filter((a) => a.send != null && a.send < (track?.sends?.length ?? 2)).map((a) => [a.key, a.name]) : [];
  return [...dev, ...plugs, ['gain', 'Track volume'], ['pan', 'Track pan'], ...sends];
}

// A session slot as the editor sees a clip: its loop from 0 (seconds at the song's tempo),
// its notes in seconds, `span` the envelope's units across it (beats for MIDI, the recording's
// seconds for audio).
export function slotAsClip(slot, id, lane, tempo) {
  const beat = 60 / tempo.bpm;
  const len = slot.loop * beat;
  const base = { id, lane, at: 0, len, name: slot.name, slot: true, envelopes: slot.envelopes || {}, envLoop: slot.envLoop || null };
  if (slot.kind === 'midi') return { ...base, midi: true, notes: slot.notes.map((n) => ({ ...n, t: n.t * beat, d: n.d * beat })), span: [0, slot.loop] };
  // A return's envelope clip: on beats, as a MIDI clip's, with no notes.
  if (slot.kind === 'env') return { ...base, midi: true, env: true, notes: [], span: [0, slot.loop] };
  const f = slot.warp?.on ? slot.warp.bpm / tempo.bpm : 1;
  return { ...base, media: slot.media, offset: slot.offset, raw: slot.seconds, map: [], span: [slot.offset, slot.offset + len / f], stretch: f };
}

// An unlinked envelope's loop in the envelope's own units (beats for MIDI, the recording's
// seconds for audio), or null when linked.
export function envLoopUnits(c, tempo) {
  if (!(c.envLoop > 0)) return null;
  if (c.midi) return c.envLoop;
  return (c.envLoop * 60) / tempo.bpm / (c.stretch || 1);
}

export function createClipEnv({ root, song, change, ui, onClose }) {
  const bar = el('div', 'roll-bar');
  const name = el('span', 'roll-name', 'Clip');
  const keySel = el('select', 'roll-select');
  keySel.title = 'Which envelope to edit';
  const clear = el('button', 'ghost small', 'Clear');
  clear.title = 'Remove this envelope (Delete)';
  const hint = el('small', 'dev-note', 'Click to add a point, drag to move, double-click to delete');
  const close = el('button', 'ghost small', 'Close');
  close.title = 'Back to the devices (Esc)';
  const linkSel = el('select', 'roll-select env-link');
  linkSel.title = 'Linked: the envelopes loop with the clip. Unlinked: they loop on a length of their own';
  linkSel.innerHTML = '<option value="linked">Linked</option><option value="unlinked">Unlinked</option>';
  const loopIn = el('input', 'env-loop');
  Object.assign(loopIn, { type: 'number', min: 0.25, max: 1024, step: 0.25, title: 'The unlinked envelopes\' length, in beats' });
  const loopLabel = el('label', 'pp-field', null);
  loopLabel.append(loopIn, ' beats');
  bar.append(el('b', null, 'Envelopes'), name, keySel, linkSel, loopLabel, clear, hint, close);
  const body = el('div', 'roll-body');
  const canvas = el('canvas', 'roll-canvas');
  body.append(canvas);
  root.append(bar, body);

  const st = { id: null, key: 'gain', drag: null, points: null, hot: null };
  // A slot's id: 'slot:<lane>:<scene id>'.
  const slotRef = (id) => { const m = /^slot:(\d+):(.+)$/.exec(id || ''); return m ? { lane: Number(m[1]), scene: m[2] } : null; };
  const clip = () => {
    const ref = slotRef(st.id);
    if (!ref) return song.clips().find((c) => c.id === st.id) || null;
    const x = song.room && L.sessionSlot(song.room, ref.lane, ref.scene);
    return x ? slotAsClip(x, st.id, ref.lane, song.tempo()) : null;
  };
  // Writes a change to the clip's envelopes or loop as one undo step.
  const setEnv = (label, key, list) => {
    const ref = slotRef(st.id);
    if (!ref) return song.command(label, { cmd: 'setClipEnvelope', id: st.id, key, points: list ?? null });
    return change(label, (w, r) => {
      const x = L.sessionSlot(M.roomOf(w, r), ref.lane, ref.scene);
      const envelopes = { ...(x?.envelopes || {}) };
      if (list?.length) envelopes[key] = list; else delete envelopes[key];
      return L.updateSlot(w, r, ref.lane, ref.scene, { envelopes });
    });
  };
  const setLoop = (beats) => {
    const ref = slotRef(st.id);
    if (!ref) return song.command(beats ? 'Unlinked envelopes' : 'Linked envelopes', { cmd: 'setClipEnvLoop', id: st.id, beats: beats || 0 });
    return song.command(beats ? 'Unlinked envelopes' : 'Linked envelopes', { cmd: 'updateSlot', lane: ref.lane, scene: ref.scene, changes: { envLoop: beats || 0 } });
  };
  linkSel.onchange = () => {
    const c = clip();
    if (!c) return;
    const unlinked = linkSel.value === 'unlinked';
    // Unlinked starts at the clip's own length (a slot's loop, or the clip in beats).
    const beats = unlinked ? Math.max(0.25, Math.round((c.slot && c.midi ? c.span[1] : c.len / (60 / song.tempo().bpm)) * 4) / 4) : 0;
    if (!Object.keys(c.envelopes || {}).length && unlinked) { toastless(); return; }
    setLoop(beats);
  };
  loopIn.onchange = () => { const v = Number(loopIn.value); if (v > 0) setLoop(v); else showLink(); };
  loopIn.addEventListener('keydown', (e) => e.stopPropagation());
  // Unlinked is kept only with an envelope (core/lite.js): until then the menu says linked.
  function toastless() { linkSel.value = 'linked'; hint.textContent = 'Draw an envelope first, then unlink it'; }
  function showLink() {
    const c = clip();
    linkSel.value = c?.envLoop ? 'unlinked' : 'linked';
    loopLabel.hidden = !c?.envLoop;
    if (c?.envLoop) loopIn.value = String(c.envLoop);
  }
  const track = (c) => (L.isReturnLane(c.lane) ? song.returns()[c.lane - L.RETURN_LANE] : song.tracks()[c.lane]);
  const saved = (c) => c?.envelopes?.[st.key] || [];
  const pts = () => st.points || saved(clip());

  function open(id, key) {
    st.id = id;
    const c = clip();
    if (!c) return;
    const keys = envKeys(c, track(c));
    st.key = key && keys.some(([k]) => k === key) ? key : (keys.find(([k]) => c.envelopes?.[k]?.length) || keys[0])[0];
    keySel.replaceChildren(...keys.map(([k, n]) => { const o = el('option', null, `${n}${c.envelopes?.[k]?.length ? ' •' : ''}`); o.value = k; return o; }));
    keySel.value = st.key;
    name.textContent = c.name;
    showLink();
    resize();
  }
  keySel.onchange = () => { st.key = keySel.value; st.points = null; draw(); };
  clear.onclick = () => clearEnv();
  close.onclick = () => onClose();
  function clearEnv() {
    if (!saved(clip()).length) return;
    setEnv('Clear clip envelope', st.key, []);
  }

  function size() { return { W: canvas.width / devicePixelRatio, H: canvas.height / devicePixelRatio }; }
  function resize() {
    const r = body.getBoundingClientRect();
    const d = devicePixelRatio;
    canvas.width = Math.max(1, Math.round(r.width * d));
    canvas.height = Math.max(1, Math.round(r.height * d));
    canvas.style.width = `${r.width}px`;
    canvas.style.height = `${r.height}px`;
    draw();
  }
  // Point ↔ canvas: x across the clip's length on the time scale, y the value. A slot's
  // envelope units run straight across its loop.
  const xOf = (c, x) => {
    const { W } = size();
    if (c.span) return PAD + ((x - c.span[0]) / (c.span[1] - c.span[0])) * (W - 2 * PAD);
    return PAD + ((A.envSeconds(c, x, song.tempo()) - c.at) / c.len) * (W - 2 * PAD);
  };
  const yOf = (v) => { const { H } = size(); return PAD + (1 - envY(st.key, v)) * (H - 2 * PAD); };
  const atX = (c, px) => {
    const { W } = size();
    const u = (px - PAD) / (W - 2 * PAD);
    const t = c.span ? c.span[0] + u * (c.span[1] - c.span[0]) : A.envTime(c, c.at + u * c.len, song.tempo());
    // Unlinked: a point goes into the envelope's own loop (the repeats show it again).
    const lu = envLoopUnits(c, song.tempo());
    const o = c.midi ? 0 : c.span ? c.span[0] : 0;
    return lu ? o + ((((t - o) % lu) + lu) % lu) : t;
  };
  const atY = (py) => { const { H } = size(); return envValue(st.key, 1 - (py - PAD) / (H - 2 * PAD)); };

  function draw() {
    const g = canvas.getContext('2d');
    const d = devicePixelRatio;
    g.setTransform(d, 0, 0, d, 0, 0);
    const { W, H } = size();
    g.fillStyle = '#16181f';
    g.fillRect(0, 0, W, H);
    const c = clip();
    if (!c) return;
    // The clip's sound underneath, faintly: its waveform or its notes.
    g.fillStyle = 'rgba(255,255,255,0.08)';
    if (c.midi) {
      for (const n of c.notes) g.fillRect(PAD + (n.t / c.len) * (W - 2 * PAD), PAD + ((127 - n.p) / 127) * (H - 2 * PAD), Math.max(2, (n.d / c.len) * (W - 2 * PAD)), 3);
    } else {
      const a = song.audio.get(c.media);
      a?.then?.((x) => { if (x && !st.peaks) { st.peaks = x.peaks; st.peaksFor = c.media; draw(); } });
      if (st.peaks && st.peaksFor === c.media) {
        const n = st.peaks.length, raw = c.raw || 1;
        for (let px = PAD; px < W - PAD; px += 2) {
          const s = L.clipSource(c, c.offset + ((px - PAD) / (W - 2 * PAD)) * c.len);
          const p = st.peaks[Math.min(n - 1, Math.max(0, Math.floor((s / raw) * n)))] || 0;
          const h = p * (H - 2 * PAD) * 0.5;
          g.fillRect(px, H / 2 - h, 2, 2 * h);
        }
      }
    }
    // Lines at 0 dB, -6, -12, -24 (volume), or the middle.
    g.strokeStyle = 'rgba(255,255,255,0.08)';
    g.beginPath();
    for (const v of st.key === 'gain' ? [1, 0.5, 0.25, 0.063] : st.key === 'pan' ? [0] : [L.autoValue(st.key, 0.5)]) { const y = Math.round(yOf(v)) + 0.5; g.moveTo(PAD, y); g.lineTo(W - PAD, y); }
    g.stroke();
    const list = pts();
    g.strokeStyle = '#ffcf5a';
    g.lineWidth = 1.5;
    g.beginPath();
    if (!list.length) {
      const y = yOf(st.key === 'gain' ? 1 : st.key === 'pan' ? 0 : L.staticValue(track(c), st.key) ?? L.autoValue(st.key, 0.5));
      g.setLineDash([4, 4]);
      g.moveTo(PAD, y); g.lineTo(W - PAD, y);
      g.stroke();
      g.setLineDash([]);
    } else {
      const lu = envLoopUnits(c, song.tempo());
      if (lu) {
        // Unlinked: the loop's end, and its repeats across the clip, greyed.
        const o = c.midi ? 0 : c.span ? c.span[0] : 0;
        g.save();
        g.strokeStyle = 'rgba(255,207,90,0.35)';
        g.setLineDash([3, 3]);
        for (let k = 1; k < 64; k++) {
          const x = xOf(c, o + k * lu);
          if (x > W - PAD) break;
          g.beginPath(); g.moveTo(x, PAD); g.lineTo(x, H - PAD); g.stroke();
        }
        g.setLineDash([]);
        const inLoop = list.filter((p) => p[0] < o + lu);
        if (inLoop.length) {
          g.beginPath();
          for (let k = 1; k < 64 && xOf(c, o + k * lu) < W - PAD; k++) {
            inLoop.forEach((p, i) => (i ? g.lineTo : g.moveTo).call(g, xOf(c, p[0] + k * lu), yOf(p[1])));
          }
          g.stroke();
        }
        g.restore();
        g.beginPath();
      }
      g.moveTo(PAD, yOf(list[0][1]));
      for (const p of list) g.lineTo(xOf(c, p[0]), yOf(p[1]));
      g.lineTo(W - PAD, yOf(list[list.length - 1][1]));
      g.stroke();
      g.fillStyle = '#ffcf5a';
      list.forEach((p, i) => { const r = i === st.hot ? 5 : 3.5; g.beginPath(); g.arc(xOf(c, p[0]), yOf(p[1]), r, 0, 7); g.fill(); });
    }
    if (st.hot != null && list[st.hot]) {
      g.fillStyle = '#e8eaf0';
      g.font = '600 11px system-ui, sans-serif';
      g.fillText(envText(st.key, list[st.hot][1]), Math.min(W - 70, xOf(c, list[st.hot][0]) + 8), Math.max(14, yOf(list[st.hot][1]) - 8));
    }
  }

  const local = (e) => { const r = canvas.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
  const hit = (c, x, y) => pts().findIndex((p) => Math.hypot(xOf(c, p[0]) - x, yOf(p[1]) - y) <= HIT);
  const sorted = (list) => list.map((p, i) => [p, i]).sort((a, b) => a[0][0] - b[0][0] || a[1] - b[1]).map(([p]) => p);

  canvas.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    const c = clip();
    if (!c) return;
    const { x, y } = local(e);
    canvas.setPointerCapture(e.pointerId);
    let list = pts().map((p) => p.slice());
    let i = hit(c, x, y);
    if (i < 0) {
      list.push([Math.max(0, atX(c, x)), atY(y)]);
      list = sorted(list);
      i = list.findIndex((p) => p[0] === Math.max(0, atX(c, x)) && p[1] === atY(y));
      st.added = performance.now();
    }
    st.points = list;
    st.drag = { i };
    st.hot = i;
    draw();
  });
  canvas.addEventListener('pointermove', (e) => {
    const c = clip();
    if (!c) return;
    const { x, y } = local(e);
    if (!st.drag) { const h = hit(c, x, y); if (h !== (st.hot ?? -1)) { st.hot = h >= 0 ? h : null; draw(); } canvas.style.cursor = h >= 0 ? 'move' : 'crosshair'; return; }
    const list = st.points;
    const lo = st.drag.i > 0 ? list[st.drag.i - 1][0] : 0, hi = st.drag.i < list.length - 1 ? list[st.drag.i + 1][0] : Infinity;
    list[st.drag.i] = [Math.min(hi, Math.max(lo, atX(c, x))), atY(y), ...list[st.drag.i].slice(2)];
    draw();
  });
  canvas.addEventListener('pointerup', () => {
    if (!st.drag) return;
    st.drag = null;
    const list = st.points;
    st.points = null;
    setEnv('Clip envelope', st.key, list);
  });
  canvas.addEventListener('dblclick', (e) => {
    const c = clip();
    if (!c || performance.now() - (st.added || 0) < 400) return;
    const { x, y } = local(e);
    const i = hit(c, x, y);
    if (i < 0) return;
    const list = pts().filter((_, k) => k !== i);
    st.hot = null;
    setEnv('Delete envelope point', st.key, list);
  });

  function key(e) {
    if (!st.id || root.hidden) return false;
    if (e.key === 'Escape') { onClose(); return true; }
    if ((e.key === 'Delete' || e.key === 'Backspace') && !e.ctrlKey) { clearEnv(); return true; }
    return false;
  }

  return {
    open, resize, key, draw,
    close() { st.id = null; st.points = null; st.drag = null; },
    refresh() { if (st.id && !clip()) onClose(); else if (st.id) { name.textContent = clip().name; showLink(); draw(); } },
    get id() { return st.id; },
    get envKey() { return st.key; },
    // For checks: a point at a fraction of the clip's length and of the panel's height.
    pointAt(fx, fy) { const { W, H } = size(); return { x: PAD + fx * (W - 2 * PAD), y: PAD + (1 - fy) * (H - 2 * PAD) }; },
  };
}
