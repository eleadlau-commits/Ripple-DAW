// Session View: Ableton's clip-launch grid. Columns are the tracks in arrangement order, rows
// are scenes (core/lite.js sessionOf), with a scene launch column on the right. A launched clip
// loops on its track from the next bar (or at once when the transport is stopped, which starts
// it); the engine does the playing (Command::Launch), this page only keeps the frames it asked
// for, so it can show what plays, what waits and how far round each loop is.
//
// Keys while the grid has focus: arrows move the selection, Enter launches (the slot, or the
// scene in the scene column; Shift+Enter the selected row's scene), 0 stops the track, Delete
// clears the slot (an empty one stops the track), Ctrl+D duplicates the scene, Ctrl+I inserts
// one, F2 renames it, Ctrl+C / Ctrl+V copy and paste a slot. Tab goes back to the arrangement.

import * as L from '../../../core/lite.js';
import { RATE } from './engine.js';

// ---- Pure timing, tested on its own (session.test.mjs) ----

// The first bar line at or after `frame` (frames), for tempo { bpm, beats, startOffset (s) }.
// Under a tempo map (points, ramps, time signatures) the bars are the map's.
export function nextBar(frame, tempo) {
  const map = L.tempoMap(tempo);
  if (map.steady) {
    const bar = (60 / tempo.bpm) * tempo.beats * RATE;
    const off = tempo.startOffset * RATE;
    const k = Math.ceil((frame - off) / bar - 1e-9);
    return Math.max(0, Math.round(off + k * bar));
  }
  const bar = L.barAt(map, L.beatAt(map, frame / RATE));
  const at = (b) => Math.max(0, Math.round(L.timeAt(map, b) * RATE));
  return frame <= at(bar.b0) ? at(bar.b0) : at(bar.b0 + bar.beats);
}

// Where a launch (or a stop) asked for at playhead `pos` happens: the next bar while the
// transport rolls, now when it is stopped. A bar past the loop's end is never reached (the
// playhead wraps first), so it happens on the loop's last frame: as the loop comes round.
export function launchAt(pos, { playing, tempo, loop }) {
  if (!playing) return Math.max(0, Math.round(pos));
  const at = nextBar(pos, tempo);
  if (loop && loop.end > loop.start && pos < loop.end && at >= loop.end) return Math.max(0, loop.end - 1);
  return at;
}

// How far round its loop a clip launched on frame `at` is at `pos` (0..1), or null before it.
export function phaseOf(at, len, pos) {
  if (pos < at || !(len > 0)) return null;
  return ((pos - at) % len) / len;
}

// The first loop boundary after `pos` of a clip launched on `at` (a change to it takes over
// there, so the loop never jumps).
export function nextLoop(at, len, pos) {
  if (pos <= at || !(len > 0)) return at;
  return at + Math.ceil((pos - at) / len) * len;
}

// The tracks' session states: lane → { playing: { scene, at, len, sig } | null, queued:
// { scene (null: a stop), at, len, sig } | null, active (left the arrangement) }.
export function emptyState() { return new Map(); }
const laneOf = (st, lane) => { if (!st.has(lane)) st.set(lane, { playing: null, queued: null, active: false }); return st.get(lane); };

// Asks for a clip (or a stop: scene null) on frame `at`; one request waits per track, as in
// the engine. `clip` is the engine's clip, kept to send again after a seek.
export function request(st, lane, scene, at, len = 0, sig = '', clip = null) {
  const s = laneOf(st, lane);
  s.queued = { scene, at, len, sig, clip };
  return s;
}

// Where a loop of `len` frames launched on `at` is counted from with the playhead at `pos`:
// `at`, or moved back by whole loops to at or before `pos` (after a jump back before it), as
// the engine counts it (session.rs, loop_base).
export function loopStart(at, len, pos) {
  if (pos >= at || !(len > 0)) return at;
  return at - Math.ceil((at - pos) / len) * len;
}

// Per-track request numbers: launching takes a number for each track before it waits for its
// clips to be ready; only the latest number of a track may still send, so a slow clip clicked
// first never wins over a quicker one clicked after it.
export function tickets() {
  const last = new Map();
  return {
    take(lane) { const n = (last.get(lane) || 0) + 1; last.set(lane, n); return n; },
    peek: (lane) => last.get(lane) || 0, // the latest number, to see whether another comes
    current: (lane, n) => (last.get(lane) || 0) === n,
    cancelAll() { for (const l of last.keys()) last.set(l, last.get(l) + 1); },
  };
}

// The playhead reached `pos`: requests due take over. Returns whether anything changed.
export function tick(st, pos) {
  let changed = false;
  for (const s of st.values()) {
    if (s.queued && pos >= s.queued.at) {
      const q = s.queued;
      s.queued = null;
      s.active = true;
      s.playing = q.scene == null ? null : q;
      changed = true;
    }
  }
  return changed;
}

// The playhead jumped by `d` frames to `pos` (the loop coming round, or a jump seen only
// from the playhead), as the engine follows it (session.rs): loops stay on the song's bars,
// counted from the frame they were launched on; a waiting request keeps its distance from the
// playhead.
export function jump(st, d, pos) {
  for (const s of st.values()) {
    if (s.playing && pos != null) {
      const at = loopStart(s.playing.at, s.playing.len, pos);
      if (at !== s.playing.at) s.playing = { ...s.playing, at };
    }
    if (s.queued) s.queued = { ...s.queued, at: Math.max(0, s.queued.at + d) };
  }
}

// A seek to `pos` with the transport in `opts` (as launchAt takes it): loops follow as on any
// jump, and each waiting request is quantised again, to the next bar from `pos`. Returns the
// requests to send the engine again: [{ lane, clip (null: a stop), at }].
export function seekTo(st, pos, opts) {
  jump(st, 0, pos);
  const out = [];
  for (const [lane, s] of st) {
    if (!s.queued) continue;
    const at = launchAt(pos, opts);
    s.queued = { ...s.queued, at };
    out.push({ lane, clip: s.queued.scene == null ? null : s.queued.clip, at });
  }
  return out;
}

// The transport stopped: playing clips stop (the tracks stay out of the arrangement). Returns
// the lanes the engine must stop.
export function stopAll(st) {
  const out = [];
  for (const [lane, s] of st) {
    if (s.playing || (s.queued && s.active)) { out.push(lane); s.playing = null; s.queued = null; s.active = true; }
  }
  return out;
}

export const anyActive = (st) => [...st.values()].some((s) => s.active || s.playing || s.queued);

// ---- The grid ----

export function createSession({ root, song, engine, change, ui, toast, play, openRoll }) {
  const st = emptyState();
  const sel = { lane: 0, scene: 0, col: 'track' }; // col: 'track' or 'scene'
  let open = false;
  let focused = false;
  let room = null; // the room the state belongs to
  let clipboard = null;
  let last = null; // { pos, time } of the last frame, to see jumps
  const asked = tickets(); // per-track request numbers: the latest click wins
  const cells = new Map(); // `${lane}:${sceneId}` → { el, bar }
  const byLane = new Map(); // lane → its column's cells, so a frame touches each cell once
  let heads = new Map(); // lane → header element
  let stops = new Map(); // lane → stop button
  let sceneButtons = new Map(); // scene id → launch button

  root.innerHTML = `
    <div class="ses-top">
      <span class="ses-title">Session</span>
      <button class="ses-stop-all" title="Stop all clips (at the next bar)">■ Stop all clips</button>
      <button class="ses-back" title="Back to Arrangement: every track plays the arrangement again">Back to Arrangement</button>
      <span class="ses-hint">Drag a clip from the arrangement onto a slot · Enter launches · 0 stops · Tab: arrangement</span>
      <span class="spacer"></span>
      <button class="ghost small ses-add" title="Insert a scene below the selected one (Ctrl+I)">+ Scene</button>
    </div>
    <div class="ses-scroll"><div class="ses-grid"></div></div>`;
  const grid = root.querySelector('.ses-grid');
  const backBtn = root.querySelector('.ses-back');
  root.querySelector('.ses-stop-all').onclick = () => stopAllClips();
  backBtn.onclick = () => backToArrangement();
  root.querySelector('.ses-add').onclick = () => insertScene();
  root.addEventListener('pointerdown', () => { focused = true; }, true);

  const session = () => L.sessionOf(song.room);
  const tempo = () => song.tempo();
  const pos = () => engine.position();
  const columns = () => ui.tracks.filter((t) => !L.hiddenLanes(ui.tracks).has(t.lane));
  const sceneId = (i) => session().scenes[i]?.id;
  const children = (lane) => ui.tracks.filter((t) => !t.group && L.groupsOf(ui.tracks, t.lane).includes(lane)).map((t) => t.lane);

  // ---- Launching ----

  // The engine's clip for a slot, and its signature (what it plays), or null.
  async function clipFor(slot) {
    const c = await song.sessionClip(slot);
    return c ? { clip: c, sig: JSON.stringify(c), len: c.len } : null;
  }

  // Launches (or stops) a set of lanes together: [{ lane, scene (id or null to stop) }].
  async function launch(list) {
    const ses = session();
    const made = (await Promise.all(list.map(async ({ lane, scene }) => {
      const n = asked.take(lane);
      const slot = scene != null ? ses.slots[lane]?.[scene] : null;
      if (!slot) return { lane, scene: null, n };
      if (!L.fitsTrack(ui.tracks[lane], slot)) return { lane, scene: null, skip: true, n };
      const c = await clipFor(slot);
      return c ? { lane, scene, n, ...c } : { lane, scene: null, skip: true, n };
    }))).filter((m) => asked.current(m.lane, m.n)); // a later request for the track won
    if (!made.length) return;
    const playing = ui.playing;
    const at = launchAt(pos(), { playing, tempo: tempo(), loop: loopFrames() });
    for (const m of made) {
      if (m.skip) continue;
      const s = st.get(m.lane);
      if (m.scene == null) {
        // A stop: only for a track that is in the session or would be playing the arrangement.
        if (!playing && !s?.playing) { laneOf(st, m.lane).active = true; engine.launch(m.lane, null, 0); continue; }
        engine.launch(m.lane, null, at);
        request(st, m.lane, null, at);
      } else {
        engine.launch(m.lane, m.clip, at);
        request(st, m.lane, m.scene, at, m.len, m.sig, m.clip);
      }
    }
    if (!playing && made.some((m) => m.scene != null && !m.skip)) await play();
    if (!playing) tick(st, at);
    paint();
  }

  const launchSlot = (lane, scene) => {
    if (ui.tracks[lane]?.group) return launch(children(lane).map((l) => ({ lane: l, scene })));
    return launch([{ lane, scene }]);
  };
  // A scene: every track follows it; empty slots stop their track, as in Ableton (a track
  // with nothing to stop, in the session or the arrangement, is left as it is).
  const launchScene = (scene) => {
    const ses = session();
    const busy = new Set(ui.clips.map((c) => c.lane));
    return launch(ui.tracks.filter((t) => !t.group && (ses.slots[t.lane]?.[scene] || busy.has(t.lane) || st.get(t.lane))).map((t) => ({ lane: t.lane, scene })));
  };
  const stopTrack = (lane) => launch((ui.tracks[lane]?.group ? children(lane) : [lane]).map((l) => ({ lane: l, scene: null })));

  function stopAllClips() {
    const lanes = [...st].filter(([, s]) => s.playing || s.queued).map(([l]) => l);
    if (lanes.length) launch(lanes.map((lane) => ({ lane, scene: null })));
  }

  function backToArrangement() {
    asked.cancelAll(); // clips still being prepared are not launched after it
    engine.backToArrangement();
    st.clear();
    paint();
  }

  // The transport stopped: so do the clips.
  function stopped() {
    asked.cancelAll();
    for (const lane of stopAll(st)) engine.launch(lane, null, 0);
    paint();
  }

  const loopFrames = () => {
    const l = song.loop();
    return l.on ? { start: Math.round(l.start * RATE), end: Math.round(l.end * RATE) } : null;
  };

  // After a change to the song: a playing slot that changed takes the change over at its next
  // loop (its notes, a new tempo); one that was emptied stops at the next bar.
  async function follow() {
    const ses = session();
    for (const [lane, s] of st) {
      const p = s.playing;
      if (!p || s.queued) continue;
      const slot = ses.slots[lane]?.[p.scene];
      if (!slot || !L.fitsTrack(ui.tracks[lane], slot)) { launch([{ lane, scene: null }]); continue; }
      const n = asked.peek(lane); // a click while it waits wins over this
      const c = await clipFor(slot);
      if (!c || c.sig === p.sig || !asked.current(lane, n)) continue;
      const now = st.get(lane);
      if (now?.queued || now?.playing?.scene !== p.scene || now.playing.sig !== p.sig) continue;
      const at = ui.playing ? nextLoop(now.playing.at, p.len, pos()) : now.playing.at;
      engine.launch(lane, c.clip, at);
      request(st, lane, p.scene, at, c.len, c.sig, c.clip);
    }
  }

  // ---- Editing ----

  function selectedSlot() {
    const id = sceneId(sel.scene);
    return sel.col === 'track' && id ? { lane: sel.lane, scene: id, slot: session().slots[sel.lane]?.[id] || null } : null;
  }

  async function insertScene() {
    const made = await change('Insert scene', (w, r) => L.addScene(w, r, { index: sel.scene + 1 }));
    if (made) { sel.scene += 1; paint(); }
  }

  async function duplicateScene() {
    const id = sceneId(sel.scene);
    if (!id) return;
    const made = await change('Duplicate scene', (w, r) => L.duplicateScene(w, r, id));
    if (made) { sel.scene += 1; paint(); toast('Duplicated the scene'); }
  }

  function deleteScene() {
    const id = sceneId(sel.scene);
    if (!id || session().scenes.length <= 1) return toast('A song keeps at least one scene');
    change('Delete scene', (w, r) => L.deleteScene(w, r, id));
    sel.scene = Math.max(0, Math.min(sel.scene, session().scenes.length - 1));
  }

  function clear(lane, scene) {
    change('Clear slot', (w, r) => L.clearSlot(w, r, lane, scene));
  }

  // A new empty MIDI clip of one bar in an empty slot of an instrument track; it opens in the
  // piano roll.
  async function newMidi(lane, scene) {
    if (!ui.tracks[lane]?.instrument) return toast('MIDI clips go on instrument tracks (Ctrl+Alt+I makes one)');
    await change('New MIDI clip', (w, r) => L.setSlot(w, r, lane, scene, L.emptyMidiSlot(song.room)));
    editMidi(lane, scene);
  }

  function editMidi(lane, scene) {
    const id = `slot:${lane}:${scene}`;
    openRoll(id, {
      clip: () => {
        const x = song.room && L.sessionSlot(song.room, lane, scene);
        if (!x || x.kind !== 'midi') return null;
        return { id, lane, at: 0, offset: 0, len: x.loop * (60 / tempo().bpm), name: x.name, notes: x.notes, cc: x.cc };
      },
      commit: (label, notes, cc) => change(label, (w, r) => L.updateSlot(w, r, lane, scene, { notes, cc })),
      // Where its loop is, in beats, while it plays.
      beat: () => {
        const p = st.get(lane)?.playing;
        if (!p || p.scene !== scene) return null;
        const ph = phaseOf(p.at, p.len, pos());
        return ph == null ? null : ph * (p.len / RATE) / (60 / tempo().bpm);
      },
    });
  }

  // Copies an arrangement clip into a slot (a drag from the timeline).
  async function dropClip(clipId, lane, scene) {
    const made = await change('Copy clip to slot', (w, r) => L.clipToSlot(w, r, clipId, lane, scene));
    if (!made) {
      const t = ui.tracks[lane];
      toast(t?.group ? 'Group tracks hold no clips' : t?.instrument ? 'An instrument track takes MIDI clips' : 'An audio track takes audio clips');
      return false;
    }
    select(lane, session().scenes.findIndex((s) => s.id === scene));
    return true;
  }

  function renameScene(i = sel.scene) {
    const sc = session().scenes[i];
    const btn = sceneButtons.get(sc?.id);
    if (!btn) return;
    const label = btn.parentElement.querySelector('.scene-name');
    const input = document.createElement('input');
    input.value = sc.name;
    input.placeholder = String(i + 1);
    label.replaceChildren(input);
    input.focus();
    input.select();
    const done = (keep) => {
      input.onblur = null;
      if (keep && input.value.trim() !== sc.name) change('Rename scene', (w, r) => L.renameScene(w, r, sc.id, input.value));
      else render();
    };
    input.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') done(true); if (e.key === 'Escape') done(false); };
    input.onblur = () => done(true);
  }

  // ---- Drawing ----

  function select(lane, scene, col = 'track') {
    sel.lane = lane;
    sel.scene = Math.max(0, scene);
    sel.col = col;
    paintSelection();
    const cell = col === 'scene' ? sceneButtons.get(sceneId(sel.scene))?.parentElement : cells.get(`${lane}:${sceneId(sel.scene)}`)?.el;
    cell?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  }

  function render() {
    if (!open) return;
    const ses = session();
    const cols = columns();
    cells.clear();
    byLane.clear();
    heads = new Map();
    stops = new Map();
    sceneButtons = new Map();
    grid.style.gridTemplateColumns = `repeat(${cols.length}, minmax(112px, 1fr)) 150px`;
    const frag = document.createDocumentFragment();
    const cell = (cls, html = '') => { const d = document.createElement('div'); d.className = cls; d.innerHTML = html; frag.append(d); return d; };
    // Track names.
    for (const t of cols) {
      const h = cell(`ses-head${t.group ? ' group' : ''}`, '<i class="sw"></i><span class="n"></span><b class="state"></b>');
      h.style.setProperty('--c', t.color);
      h.querySelector('.n').textContent = t.name;
      h.title = t.group ? `${t.name}: a group (its slots launch its tracks' clips)` : t.name;
      h.onpointerdown = () => select(t.lane, sel.scene);
      heads.set(t.lane, h);
    }
    cell('ses-head scenes', '<span class="n">Scenes</span>');
    // Slots, scene by scene.
    ses.scenes.forEach((sc, i) => {
      for (const t of cols) {
        const kids = t.group ? children(t.lane) : null;
        const slot = t.group ? null : ses.slots[t.lane]?.[sc.id];
        const filled = slot || (kids && kids.some((l) => ses.slots[l]?.[sc.id]));
        const el = cell(`slot${filled ? ' full' : ' empty'}${t.group ? ' group' : ''}${slot?.kind === 'midi' ? ' midi' : ''}`,
          `<button class="go" tabindex="-1" title="${filled ? 'Launch (Enter)' : 'Stop the track (0)'}">${filled ? '▶' : '■'}</button><span class="clip-name"></span><i class="bar"></i>`);
        el.style.setProperty('--c', t.color);
        el.dataset.lane = t.lane;
        el.dataset.scene = sc.id;
        if (!t.group) el.dataset.map = `slot:${t.lane}:${sc.id}`; // MIDI mapping (midimap.js)
        el.querySelector('.clip-name').textContent = slot ? slot.name : filled ? '…' : '';
        if (slot) el.title = `${slot.name} · ${fmtBeats(slot.loop, tempo())}${slot.kind === 'midi' ? ` · ${slot.notes.length} notes · double-click to edit` : ''}`;
        el.querySelector('.go').onclick = (e) => { e.stopPropagation(); select(t.lane, i); if (filled) launchSlot(t.lane, sc.id); else stopTrack(t.lane); };
        el.onpointerdown = (e) => startSlotDrag(e, t.lane, i, sc.id, slot);
        el.ondblclick = (e) => {
          if (e.target.closest('.go')) return;
          if (slot?.kind === 'midi') editMidi(t.lane, sc.id);
          else if (!filled && !t.group) newMidi(t.lane, sc.id);
        };
        const c = { el, bar: el.querySelector('.bar'), lane: t.lane, scene: sc.id };
        cells.set(`${t.lane}:${sc.id}`, c);
        if (!byLane.has(t.lane)) byLane.set(t.lane, []);
        byLane.get(t.lane).push(c);
      }
      const s = cell('scene', '<span class="scene-name"></span><button class="go" tabindex="-1" title="Launch the scene (Enter): every track plays its slot; empty slots stop their track">▶</button>');
      s.querySelector('.scene-name').textContent = sc.name || String(i + 1);
      s.querySelector('.scene-name').ondblclick = () => renameScene(i);
      s.title = 'Double-click the name to rename · Ctrl+D duplicates';
      s.onpointerdown = (e) => { if (!e.target.closest('input')) select(sel.lane, i, 'scene'); };
      s.querySelector('.go').onclick = (e) => { e.stopPropagation(); launchScene(sc.id); };
      s.dataset.map = `scene:${sc.id}`;
      sceneButtons.set(sc.id, s.querySelector('.go'));
    });
    // Each track's stop button.
    for (const t of cols) {
      const b = document.createElement('button');
      b.className = 'ses-stop';
      b.title = `Stop ${t.name}'s clip (0)`;
      b.textContent = '■';
      b.onclick = () => stopTrack(t.lane);
      const d = cell('ses-foot');
      d.append(b);
      stops.set(t.lane, b);
    }
    const all = cell('ses-foot scenes');
    const b = document.createElement('button');
    b.className = 'ses-stop';
    b.textContent = '■ All';
    b.title = 'Stop all clips';
    b.onclick = stopAllClips;
    all.append(b);
    grid.replaceChildren(frag);
    sel.scene = Math.min(sel.scene, ses.scenes.length - 1);
    if (!cols.some((t) => t.lane === sel.lane)) sel.lane = cols[0]?.lane ?? 0;
    paintSelection();
    paint(true);
  }

  function paintSelection() {
    const id = sceneId(sel.scene);
    for (const c of cells.values()) c.el.classList.toggle('sel', sel.col === 'track' && c.lane === sel.lane && c.scene === id);
    for (const [sid, b] of sceneButtons) b.parentElement.classList.toggle('sel', sel.col === 'scene' && sid === id);
  }

  // What plays, waits and is stopped, each frame (only what changed is touched).
  const shown = new Map(); // element → its class state, to touch the DOM only on change
  const setClass = (el, cls, on) => { const k = `${cls}`; const m = shown.get(el) || {}; if (m[k] !== on) { m[k] = on; shown.set(el, m); el.classList.toggle(cls, on); } };
  function paint(force = false) {
    if (force) shown.clear();
    backBtn.classList.toggle('lit', anyActive(st));
    if (!open) return;
    const p = pos();
    const playingScenes = new Set(), queuedScenes = new Set();
    for (const c of cells.values()) {
      const s = st.get(c.lane);
      const isPlaying = s?.playing?.scene === c.scene;
      const isQueued = s?.queued?.scene === c.scene;
      setClass(c.el, 'playing', !!isPlaying);
      setClass(c.el, 'queued', !!isQueued);
      if (isPlaying) {
        playingScenes.add(c.scene);
        const ph = ui.playing ? phaseOf(s.playing.at, s.playing.len, p) : 0;
        const t = `scaleX(${(ph ?? 0).toFixed(4)})`;
        if (c.bar.style.transform !== t) c.bar.style.transform = t;
      }
      if (isQueued) queuedScenes.add(c.scene);
    }
    // Groups light with their tracks.
    for (const t of columns()) {
      if (!t.group) continue;
      for (const l of children(t.lane)) {
        const s = st.get(l);
        for (const c of byLane.get(t.lane) || []) {
          if (s?.playing?.scene === c.scene) setClass(c.el, 'playing', true);
          if (s?.queued?.scene === c.scene) setClass(c.el, 'queued', true);
        }
      }
    }
    for (const [lane, h] of heads) {
      const lanes = ui.tracks[lane]?.group ? children(lane) : [lane];
      const ss = lanes.map((l) => st.get(l)).filter(Boolean);
      const inSession = ss.some((s) => s.active || s.playing);
      const stoppedNow = inSession && !ss.some((s) => s.playing);
      setClass(h, 'in-session', inSession);
      setClass(h, 'stopped', stoppedNow);
      const text = stoppedNow ? 'Stopped' : ss.some((s) => s.playing) ? 'Session' : '';
      const b = h.querySelector('.state');
      if (b.textContent !== text) b.textContent = text;
      const stop = stops.get(lane);
      if (stop) {
        setClass(stop, 'queued', ss.some((s) => s.queued && s.queued.scene == null));
        setClass(stop, 'live', ss.some((s) => s.playing || s.queued));
      }
      for (const c of byLane.get(lane) || []) setClass(c.el, 'stopped', stoppedNow);
    }
    for (const [sid, b] of sceneButtons) {
      setClass(b, 'playing', playingScenes.has(sid));
      setClass(b, 'queued', queuedScenes.has(sid));
    }
  }

  // Each frame: requests due take over, jumps of the playhead are followed, and it is drawn.
  function frame() {
    const p = pos();
    const now = performance.now();
    if (ui.playing && last) {
      const expect = last.pos + ((now - last.time) / 1000) * RATE;
      if (Math.abs(p - expect) > 0.05 * RATE) jump(st, p - expect, p);
    }
    last = ui.playing ? { pos: p, time: now } : null;
    if (song.roomId !== room) { room = song.roomId; st.clear(); }
    tick(st, p);
    paint();
  }

  // The playhead was moved (a seek): waiting launches are quantised again from there and sent
  // again (the engine moved them with the playhead in the meantime; see session.rs).
  function seeked() {
    const p = pos();
    for (const r of seekTo(st, p, { playing: ui.playing, tempo: tempo(), loop: loopFrames() })) engine.launch(r.lane, r.clip, r.at);
    last = ui.playing ? { pos: p, time: performance.now() } : null; // not a jump to follow again
    paint();
  }

  // ---- Pointer: drag a slot to another (Ctrl or Alt: a copy) ----

  function startSlotDrag(e, lane, i, scene, slot) {
    if (e.button !== 0 || e.target.closest('.go')) return;
    select(lane, i);
    if (!slot) return;
    const x0 = e.clientX, y0 = e.clientY;
    let over = null;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    el.onpointermove = (ev) => {
      if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < 4) return;
      root.classList.add('dragging');
      over = hover(ev.clientX, ev.clientY);
    };
    el.onpointerup = (ev) => {
      el.onpointermove = el.onpointerup = null;
      root.classList.remove('dragging');
      hover(null);
      if (!over || (over.lane === lane && over.scene === scene)) return;
      const copy = ev.ctrlKey || ev.metaKey || ev.altKey;
      const to = over;
      change(copy ? 'Copy slot' : 'Move slot', (w, r) => L.copySlot(w, r, { lane, scene }, to, !copy)).then((made) => {
        if (!made) toast('That track takes the other kind of clip');
        else select(to.lane, session().scenes.findIndex((s) => s.id === to.scene));
      });
    };
  }

  // The slot under a point (highlighted), or null; hover(null) clears it.
  let hot = null;
  function hover(x, y) {
    const el = x == null || !open ? null : document.elementFromPoint(x, y)?.closest?.('.slot:not(.group)');
    if (hot && hot !== el) hot.classList.remove('drop');
    hot = el && root.contains(el) ? el : null;
    hot?.classList.add('drop');
    return hot ? { lane: Number(hot.dataset.lane), scene: hot.dataset.scene } : null;
  }

  // ---- Keys ----

  function key(e) {
    if (!open || !focused) return false;
    const k = e.key;
    const ctrl = e.ctrlKey || e.metaKey;
    const cols = columns();
    const ci = Math.max(0, cols.findIndex((t) => t.lane === sel.lane));
    const scenes = session().scenes;
    if (!ctrl && !e.altKey && k.startsWith('Arrow')) {
      if (k === 'ArrowUp') select(sel.lane, Math.max(0, sel.scene - 1), sel.col);
      else if (k === 'ArrowDown') select(sel.lane, Math.min(scenes.length - 1, sel.scene + 1), sel.col);
      else if (k === 'ArrowLeft') select(sel.col === 'scene' ? cols.at(-1)?.lane ?? 0 : cols[Math.max(0, ci - 1)].lane, sel.scene);
      else if (k === 'ArrowRight') {
        if (sel.col === 'scene') return true;
        if (ci >= cols.length - 1) select(sel.lane, sel.scene, 'scene');
        else select(cols[ci + 1].lane, sel.scene);
      }
      return true;
    }
    if (k === 'Enter' && !ctrl && !e.altKey) {
      const id = sceneId(sel.scene);
      if (sel.col === 'scene' || e.shiftKey) launchScene(id);
      else launchSlot(sel.lane, id);
      return true;
    }
    if (k === '0' && !ctrl && !e.altKey) {
      if (sel.col === 'scene') stopAllClips();
      else stopTrack(sel.lane);
      return true;
    }
    if ((k === 'Delete' || k === 'Backspace') && !ctrl) {
      if (sel.col === 'scene') { deleteScene(); return true; }
      const s = selectedSlot();
      if (s?.slot) clear(s.lane, s.scene);
      else stopTrack(sel.lane);
      return true;
    }
    if (ctrl && !e.shiftKey && k.toLowerCase() === 'd') { duplicateScene(); return true; }
    if (ctrl && !e.shiftKey && k.toLowerCase() === 'i') { insertScene(); return true; }
    if (k === 'F2' || (ctrl && !e.shiftKey && k.toLowerCase() === 'r')) { renameScene(); return true; }
    if (ctrl && !e.shiftKey && k.toLowerCase() === 'c') {
      const s = selectedSlot();
      if (!s?.slot) return false;
      clipboard = { lane: s.lane, scene: s.scene };
      toast('Copied the clip');
      return true;
    }
    if (ctrl && !e.shiftKey && k.toLowerCase() === 'v' && clipboard) {
      const s = selectedSlot();
      if (!s) return false;
      change('Paste slot', (w, r) => L.copySlot(w, r, clipboard, { lane: s.lane, scene: s.scene })).then((made) => { if (!made) toast('That track takes the other kind of clip'); });
      return true;
    }
    return false;
  }

  function setOpen(on = !open) {
    open = on;
    focused = on;
    root.hidden = !on;
    document.body.classList.toggle('session-open', on);
    if (on) render();
  }

  return {
    get open() { return open; },
    get focused() { return focused; },
    blur() { focused = false; },
    focus() { focused = true; },
    setOpen,
    render: () => { render(); follow(); },
    frame,
    key,
    stopped,
    seeked,
    hover,
    dropClip,
    launchScene: () => launchScene(sceneId(sel.scene)),
    // A slot or a scene by id (MIDI mapping): as clicking its ▶.
    launchSlotOf: (lane, scene) => (session().slots[lane]?.[scene] || ui.tracks[lane]?.group ? launchSlot(lane, scene) : stopTrack(lane)),
    launchSceneOf: (scene) => launchScene(scene),
    insertScene,
    stopAllClips,
    backToArrangement,
    state: st,
    sel,
  };
}

const fmtBeats = (b, tempo) => {
  const bars = Math.floor(b / tempo.beats), rest = b - bars * tempo.beats;
  return `${bars ? `${bars} bar${bars === 1 ? '' : 's'}` : ''}${bars && rest ? ' ' : ''}${rest ? `${+rest.toFixed(2)} beat${rest === 1 ? '' : 's'}` : ''}` || '0 beats';
};
