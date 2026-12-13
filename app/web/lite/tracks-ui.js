// Inserting, moving and deleting tracks, as Live's: Ctrl+T inserts an audio track after the
// selected one, Ctrl+Shift+T a MIDI track (Ctrl+Alt+T a return); Ctrl+Alt+Up/Down move the
// selected tracks;
// Ctrl+Delete deletes them (their recordings go to the bin); a track head dragged up or down
// moves it there. Each is one undo step. The rules are Rust's (ripple-song tracks.rs: insertTrack,
// moveTracks, deleteTracks).

import * as L from '../../../core/lite.js';

// ui: the page's state (tracks, lane, lanes, autoKeys, armed). selectLane(lane, add).
// disarmAll(). toast(text). rows: the head rows' element; laneAtY(clientY)
// → the lane under the pointer (or past the last).
export function createTracks({ ui, song, toast, selectLane, disarmAll, rows, laneAtY }) {
  const picked = () => [...(ui.lanes.size ? ui.lanes : [ui.lane])].filter((l) => ui.tracks[l]).sort((a, b) => a - b);

  // Lane-keyed page state follows its tracks when they are renumbered (`to(old)` → new or null).
  function relane(to) {
    disarmAll(); // the engine's inputs are per lane
    for (const [l, k] of [...ui.autoKeys]) { ui.autoKeys.delete(l); const n = to(l); if (n != null) ui.autoKeys.set(n, k); }
  }

  async function insert(midi = false) {
    const t = ui.tracks[ui.lane];
    // After the selected track; after a group's tracks when a group is selected. A folded group
    // takes nothing in (the new track goes after it, beside it).
    let at = ui.tracks.length;
    let group;
    if (t) {
      const members = L.withMembers(ui.tracks, [t.lane]);
      at = members.at(-1) + 1;
      if (t.group && t.folded) group = t.output ?? null;
    }
    // Selected as it is made, so the page draws the new track's devices once (not the old
    // track's, then the new one's on the next frame).
    const select = (made) => { if (made != null) { ui.lane = made; ui.lanes.clear(); ui.lanes.add(made); } };
    // Rust's insertTrack (ripple-song tracks.rs); a MIDI track then gets the synth, in the
    // same step. (An audio track is the command alone: nothing edited in JS to compare.)
    const cmd = { cmd: 'insertTrack', lane: at, midi, ...(group !== undefined ? { group } : {}) };
    const made = midi
      ? await song.commandAnd('Insert MIDI track', cmd, (w, r, made) => { if (made != null) L.setInstrument(w, r, made, 'synth'); select(made); })
      : await song.command('Insert audio track', cmd, select);
    if (made == null) return toast(`No room for another track (${L.MAX_TRACKS} at most)`);
    relane((l) => (l >= made ? l + 1 : l));
    selectLane(made);
    return made;
  }

  // Moves tracks (with their groups' tracks) to just before the track at `to`.
  async function moveTo(lanes, to) {
    const before = ui.tracks; // as they were: where each lane goes is worked out from them
    let now = null;
    now = await song.command(lanes.length > 1 ? 'Move tracks' : 'Move track', { cmd: 'moveTracks', lanes, to });
    if (!now) return null;
    const block = L.withMembers(before, lanes);
    const inBlock = new Set(block);
    const rest = before.map((t) => t.lane).filter((l) => !inBlock.has(l));
    const k = rest.filter((l) => l < to).length;
    const where = new Map([...rest.slice(0, k), ...block, ...rest.slice(k)].map((l, i) => [l, i]));
    relane((l) => where.get(l) ?? l);
    const sel = lanes.map((l) => where.get(l));
    selectLane(sel[0]);
    for (const l of sel.slice(1)) selectLane(l, true);
    return now;
  }

  async function move(dir) {
    const lanes = picked();
    if (!lanes.length) return;
    const block = L.withMembers(ui.tracks, lanes);
    // One track past the block's neighbour (a group and its tracks count as one).
    const visible = (l) => !ui.tracks[l]?.output || !ui.tracks[ui.tracks[l].output]?.folded;
    let to;
    if (dir < 0) {
      let above = block[0] - 1;
      while (above > 0 && !visible(above)) above--;
      if (above < 0) return;
      to = above;
    } else {
      let below = block.at(-1) + 1;
      if (below >= ui.tracks.length) return;
      below = L.withMembers(ui.tracks, [below]).at(-1);
      to = below + 1;
    }
    await moveTo(lanes, to);
  }

  async function remove() {
    const lanes = picked();
    if (!lanes.length) return;
    const all = L.withMembers(ui.tracks, lanes);
    let n = 0;
    n = await song.command(all.length > 1 ? 'Delete tracks' : 'Delete track', { cmd: 'deleteTracks', lanes });
    if (!n) return;
    const gone = new Set(all);
    const keep = ui.tracks.map((t) => t.lane).filter((l) => !gone.has(l));
    relane((l) => (gone.has(l) ? null : keep.indexOf(l)));
    selectLane(Math.min(all[0], ui.tracks.length - 1));
    toast(`Deleted ${n} track${n === 1 ? '' : 's'}; their recordings are in the bin (Ctrl+Z brings them back)`);
  }

  // A head dragged up or down: a line shows where it goes; let go to move it there.
  function dragHead(e, lane) {
    if (e.button !== 0 || e.shiftKey || e.ctrlKey || e.metaKey) return;
    if (e.target.closest('button, input, select, .knob')) return;
    const y0 = e.clientY;
    const doc = e.target.ownerDocument;
    let mark = null;
    let to = null;
    const move = (m) => {
      if (!mark && Math.abs(m.clientY - y0) < 6) return;
      if (!mark) {
        mark = doc.createElement('div');
        mark.className = 'head-drop';
        rows.append(mark);
        doc.body.classList.add('moving-track');
      }
      to = laneAtY(m.clientY);
      const row = rows.querySelector(`.head[data-lane="${to}"]`) || [...rows.querySelectorAll('.head:not([hidden])')].at(-1);
      const r = row?.getBoundingClientRect(), base = rows.getBoundingClientRect();
      if (r) mark.style.top = `${(rows.querySelector(`.head[data-lane="${to}"]`) ? r.top : r.bottom) - base.top - 1}px`;
    };
    const up = () => {
      doc.defaultView.removeEventListener('pointermove', move);
      doc.defaultView.removeEventListener('pointerup', up);
      if (!mark) return;
      mark.remove();
      doc.body.classList.remove('moving-track');
      const lanes = ui.lanes.has(lane) ? picked() : [lane];
      if (to != null) moveTo(lanes, to);
    };
    doc.defaultView.addEventListener('pointermove', move);
    doc.defaultView.addEventListener('pointerup', up);
  }

  const commands = [
    { id: 'insert-track', name: 'Insert an audio track (after the selected one)', keys: ['Ctrl+T'], run: () => insert(false) },
    { id: 'insert-midi-track', name: 'Insert a MIDI track (after the selected one; plays the synth)', keys: ['Ctrl+Shift+T', 'Ctrl+Alt+Shift+T'], run: () => insert(true) },
    { id: 'track-up', name: 'Move the selected tracks up', keys: ['Ctrl+Alt+ArrowUp'], run: () => move(-1) },
    { id: 'track-down', name: 'Move the selected tracks down', keys: ['Ctrl+Alt+ArrowDown'], run: () => move(1) },
    { id: 'delete-track', name: 'Delete the selected tracks (their recordings go to the bin)', keys: ['Ctrl+Delete', 'Ctrl+Backspace'], run: () => remove() },
  ];

  return { commands, insert, move, moveTo, remove, dragHead };
}
