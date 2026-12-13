// Arrangement editing commands, as Ableton's: a time selection (drag across empty space), Insert,
// Delete, Duplicate, Cut and Paste Time over it across every track, Consolidate (Ctrl+J), Crossfade,
// Reverse and Crop. The song's side is core/arrange.js; this renders what needs audio.

import * as L from '../../../core/lite.js';
import * as A from '../../../core/arrange.js';
import { render } from './render.js';
import { RATE } from './engine.js';

// The default crossfade a command makes: 10 ms, as long as both clips allow.
export const XFADE = 0.01;

export function createArrange({ song, engine, change, ui, toast, now }) {
  const selected = () => ui.clips.filter((c) => ui.sel.has(c.id));

  // The time selection: the range dragged across (ui.range), else the selected clips' span.
  // { start, end, lanes: Set }, or null.
  function range() {
    if (ui.range && ui.range.end > ui.range.start) return ui.range;
    const cs = selected();
    if (!cs.length) return null;
    return { start: Math.min(...cs.map((c) => c.at)), end: Math.max(...cs.map((c) => c.at + c.len)), lanes: new Set(cs.map((c) => c.lane)), fromClips: true };
  }

  const NAMES = { insert: 'Insert time', delete: 'Delete time', duplicate: 'Duplicate time' };
  async function timeEdit(kind) {
    const r = range();
    if (!r) return toast('Select a time range first: drag across empty space on the tracks');
    const len = r.end - r.start;
    const made = await song.command(NAMES[kind], { cmd: 'editTime', kind, a: r.start, b: r.end });
    if (kind === 'duplicate') {
      ui.range = { ...r, start: r.end, end: r.end + len, fromClips: false };
      ui.sel = new Set((made || []).map((c) => c.id));
    } else if (kind === 'delete') {
      ui.range = null;
      ui.sel = new Set();
    }
    toast(`${NAMES[kind]}: ${len.toFixed(2)} s across every track`);
  }

  let timeClip = null; // what Cut Time took out, for Paste Time
  async function cutTime() {
    const r = range();
    if (!r) return toast('Select a time range first: drag across empty space on the tracks');
    timeClip = await song.command('Cut time', { cmd: 'cutTime', a: r.start, b: r.end });
    ui.range = null;
    ui.sel = new Set();
    toast('Cut time: paste it back with Ctrl+Shift+V');
  }
  async function pasteTime() {
    if (!timeClip) return;
    const at = now();
    const made = await song.command('Paste time', { cmd: 'pasteTime', at, snap: timeClip });
    ui.sel = new Set((made || []).map((c) => c.id));
  }

  // A track's audio clips over a..b, rendered as they play (warp, fades, crossfades and clip
  // envelopes) but without its devices, fader or pan, as Live consolidates.
  async function renderDry(lane, ids, a, b) {
    const job = await song.renderJob(a, b);
    const keep = job.clips.filter((c) => c.lane === lane && ids.has(c.id));
    const used = [...new Set(keep.map((c) => c.sample))];
    const tracks = [{ lane: 0, gain: Math.SQRT2, pan: 0, mute: false, solo: false }]; // unity at the centre
    const out = render(engine.wasm, {
      tracks, samples: used.map((i) => job.samples[i]),
      clips: keep.map((c) => ({ ...c, track: 0, sample: used.indexOf(c.sample) })),
      master: 1, start: job.start, end: job.end,
    });
    return out;
  }

  // Consolidate (Ctrl+J): on each track of the selection, its clips over the range become one
  // clip: audio rendered to a new recording, MIDI merged.
  async function consolidate() {
    const r = range();
    if (!r) return toast('Select clips or a time range to consolidate');
    await engine.start();
    const picked = r.fromClips ? selected() : ui.clips.filter((c) => r.lanes.has(c.lane) && c.at < r.end && c.at + c.len > r.start);
    const lanes = [...new Set(picked.map((c) => c.lane))];
    if (!lanes.length) return toast('Nothing to consolidate there');
    const made = [];
    const audio = [];
    for (const lane of lanes) {
      const cs = picked.filter((c) => c.lane === lane);
      if (cs.some((c) => !c.midi)) {
        const ids = new Set(cs.filter((c) => !c.midi).map((c) => c.id));
        const { left, right } = await renderDry(lane, ids, r.start, r.end);
        audio.push({ lane, ids: [...ids], kept: await song.keepAudio(left, right), name: cs.find((c) => !c.midi).name });
      }
    }
    const cmds = [];
    for (const lane of lanes) {
      const midi = picked.filter((c) => c.lane === lane && c.midi).map((c) => c.id);
      if (midi.length) cmds.push({ cmd: 'consolidateMidi', ids: midi, a: r.start, b: r.end });
    }
    for (const x of audio) cmds.push({ cmd: 'placeConsolidated', ids: x.ids, lane: x.lane, at: r.start, ...x.kept, name: x.name });
    made.push(...((await song.command('Consolidate', cmds)) || []));
    ui.sel = new Set(made.filter(Boolean).map((c) => c.id));
    ui.range = null;
    toast(`Consolidated ${picked.length} clip${picked.length > 1 ? 's' : ''} into ${made.length}`);
  }

  // Crossfade: each selected audio clip that meets (or overlaps) the clip before it on its
  // track crossfades with it (XFADE, or as long as it already is).
  async function crossfade() {
    const cs = selected().filter((c) => !c.midi);
    const n = A.crossfadeNeighbours(ui.clips);
    // A selected clip's neighbour after it counts too: select both sides of a cut.
    const targets = new Set(cs.filter((c) => n.has(c.id)).map((c) => c.id));
    for (const c of ui.clips) if (n.has(c.id) && cs.some((x) => x.id === n.get(c.id).id)) targets.add(c.id);
    if (!targets.size) return toast('Select audio clips that meet on a track to crossfade them');
    await song.command('Crossfade', [...targets].map((id) => { const c = ui.clips.find((x) => x.id === id); return { cmd: 'setCrossfade', id, seconds: c.xfade > 0 ? c.xfade : Math.min(XFADE, A.maxCrossfade(ui.clips, c)) }; }));
    toast(`Crossfaded ${targets.size} edit${targets.size > 1 ? 's' : ''}: drag the crossfade's handle to lengthen it`);
  }

  // Reverse: the selected audio clips play their recordings backwards (a new reversed file kept
  // with the song, as a new take).
  async function reverse() {
    const cs = selected().filter((c) => !c.midi);
    if (!cs.length) return toast('Select audio clips to reverse');
    const done = new Map(); // media → the reversed file
    for (const c of cs) {
      if (done.has(c.media)) continue;
      const a = await song.media(c.media);
      if (!a?.buffer) continue;
      const b = a.buffer;
      const l = A.reversed(b.getChannelData(0)), r = b.numberOfChannels > 1 ? A.reversed(b.getChannelData(1)) : l;
      done.set(c.media, await song.keepAudio(l, r));
    }
    await song.command('Reverse', cs.filter((c) => done.has(c.media)).map((c) => ({ cmd: 'reverseAudio', id: c.id, ...done.get(c.media) })));
    toast(`Reversed ${cs.length} clip${cs.length > 1 ? 's' : ''}`);
  }

  // Crop: the selected clips keep only what they show: audio as a new recording of just that
  // part (a new take), MIDI its notes inside it.
  async function crop() {
    const cs = selected();
    if (!cs.length) return toast('Select clips to crop');
    const kept = new Map();
    for (const c of cs.filter((x) => !x.midi)) {
      const a = await song.media(c.media);
      if (!a?.buffer) continue;
      const b = a.buffer;
      const s0 = Math.round(L.clipSource(c, c.offset) * RATE), s1 = Math.round(L.clipSource(c, c.offset + c.len) * RATE);
      const l = b.getChannelData(0).slice(s0, s1), r = (b.numberOfChannels > 1 ? b.getChannelData(1) : b.getChannelData(0)).slice(s0, s1);
      kept.set(c.id, await song.keepAudio(l, r));
    }
    await song.command('Crop', cs.filter((c) => c.midi || kept.has(c.id)).map((c) => (c.midi ? { cmd: 'cropMidi', id: c.id } : { cmd: 'cropAudio', id: c.id, ...kept.get(c.id) })));
    toast(`Cropped ${cs.length} clip${cs.length > 1 ? 's' : ''}`);
  }

  const hasRange = () => !!range();
  const commands = [
    { id: 'insert-time', name: 'Insert time: the selected range\'s length of silence at its start, across every track', keys: ['Ctrl+I'], when: () => !!ui.range && !ui.sessionOpen?.(), run: () => timeEdit('insert') },
    { id: 'delete-time', name: 'Delete time: take the selected range out of every track', keys: ['Ctrl+Shift+Delete', 'Ctrl+Shift+Backspace'], when: hasRange, run: () => timeEdit('delete') },
    { id: 'duplicate-time', name: 'Duplicate time: the selected range again right after it, on every track', keys: ['Ctrl+Shift+D'], when: hasRange, run: () => timeEdit('duplicate') },
    { id: 'cut-time', name: 'Cut time: take the selected range out, to paste back (Ctrl+Shift+V)', keys: ['Ctrl+Shift+X'], when: hasRange, run: cutTime },
    { id: 'paste-time', name: 'Paste time: put the cut range back in at the playhead', keys: ['Ctrl+Shift+V'], when: () => !!timeClip, run: pasteTime },
    { id: 'consolidate', name: 'Consolidate: the selected clips (or range) on each track become one clip', keys: ['Ctrl+J'], when: hasRange, run: consolidate },
    { id: 'crossfade', name: 'Crossfade the selected clips where they meet', keys: ['Ctrl+Alt+F'], when: () => selected().some((c) => !c.midi), run: crossfade },
    { id: 'reverse-clip', name: 'Reverse the selected audio clips (a reversed copy of the recording)', keys: ['Ctrl+Alt+R'], when: () => selected().some((c) => !c.midi), run: reverse },
    { id: 'crop', name: 'Crop the selected clips to what they show', keys: ['Ctrl+Shift+J'], when: () => selected().length > 0, run: crop },
  ];

  return { range, timeEdit, cutTime, pasteTime, consolidate, crossfade, reverse, crop, commands };
}
