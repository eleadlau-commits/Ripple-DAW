// Ripple Lite: wires the song, the engine, the GPU timeline and the commands together.

import { EngineLink, RATE } from './engine.js';
import { Song } from './song.js';
import { Timeline } from './timeline.js';
import { View, RULER_H, snap, barBeat, clock, hit, beatSeconds, barSeconds } from './view.js';
import { Commands } from './commands.js';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';

const $ = (id) => document.getElementById(id);
const engine = new EngineLink({ tracks: L.MAX_TRACKS });
const song = new Song(engine);
const view = new View();
const commands = new Commands();
let timeline;
try {
  timeline = new Timeline($('gl'), $('ink'));
} catch (e) {
  document.body.innerHTML = `<p style="padding:40px;font:15px system-ui;color:#e8eaf0">${e.message}</p>`;
  throw e;
}

const ui = { selected: null, lane: 0, drag: null, scrub: false, playing: false, tracks: [], clips: [], armed: new Set(), recording: null };

// ---- Song changes ----

song.onChange(() => {
  ui.tracks = song.tracks();
  ui.clips = song.clips();
  if (ui.selected && !ui.clips.some((c) => c.id === ui.selected)) ui.selected = null;
  if (document.activeElement !== $('title')) $('title').value = song.room?.title || '';
  if (document.activeElement !== $('bpm')) $('bpm').value = song.tempo().bpm;
  document.title = `${song.dirty ? '• ' : ''}${song.room?.title || 'Untitled'} · Ripple Lite`;
  renderHeads();
  renderBin();
  loadWaveforms();
});

async function loadWaveforms() {
  for (const c of ui.clips) {
    const a = await song.media(c.media);
    if (a) timeline.setPeaks(c.media, a.peaks);
  }
}

const change = (label, fn) => song.change(label, fn);

// ---- Layout ----

function layout() {
  const r = $('stage').getBoundingClientRect();
  view.width = r.width;
  view.height = r.height;
  timeline.resize(r.width, r.height);
}
new ResizeObserver(layout).observe($('stage'));
layout();

// ---- Track heads ----

const meters = [];
function renderHeads() {
  const rows = $('head-rows');
  rows.replaceChildren();
  meters.length = 0;
  for (const t of ui.tracks) {
    const row = document.createElement('div');
    row.className = `head${t.lane === ui.lane ? ' sel' : ''}`;
    row.innerHTML = '<span class="swatch"></span><span class="name"></span><button class="arm" title="Arm for recording (A)">●</button><button class="mute" title="Mute (M)">M</button><button class="solo" title="Solo (S)">S</button><div class="meter"><i></i></div>';
    row.querySelector('.swatch').style.background = t.color;
    const name = row.querySelector('.name');
    name.textContent = t.name;
    name.title = 'Double-click to rename';
    name.ondblclick = () => rename(t, name);
    const [arm, mute, solo] = row.querySelectorAll('button');
    arm.classList.toggle('on', ui.armed.has(t.lane));
    arm.onclick = (e) => { e.stopPropagation(); toggleArm(t.lane); };
    mute.classList.toggle('on', t.mute);
    solo.classList.toggle('on', t.solo);
    mute.onclick = (e) => { e.stopPropagation(); toggle(t.lane, 'mute'); };
    solo.onclick = (e) => { e.stopPropagation(); toggle(t.lane, 'solo'); };
    row.onpointerdown = () => selectLane(t.lane);
    meters[t.lane] = row.querySelector('.meter i');
    rows.append(row);
  }
}

function rename(t, el) {
  const input = document.createElement('input');
  input.value = t.name;
  el.replaceChildren(input);
  input.focus();
  input.select();
  const done = (keep) => {
    input.onblur = null;
    if (keep && input.value.trim() !== t.name) change('Rename track', (w, r) => L.setTrack(w, r, t.lane, { name: input.value }));
    else renderHeads();
  };
  input.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') done(true); if (e.key === 'Escape') done(false); };
  input.onblur = () => done(true);
}

function toggle(lane, key) {
  const t = ui.tracks[lane];
  if (t) change(key === 'mute' ? 'Mute' : 'Solo', (w, r) => L.setTrack(w, r, lane, { [key]: !t[key] }));
}

function selectLane(lane) {
  ui.lane = Math.max(0, Math.min(ui.tracks.length - 1, lane));
  [...$('head-rows').children].forEach((row, i) => row.classList.toggle('sel', i === ui.lane));
}

// ---- Bin ----

function renderBin() {
  const list = $('bin');
  list.replaceChildren();
  for (const item of song.bin()) {
    const li = document.createElement('li');
    li.draggable = true;
    const take = M.activeTake(item);
    li.innerHTML = '<span></span><small></small>';
    li.firstChild.textContent = item.text || take?.name || 'Recording';
    li.lastChild.textContent = `${M.seconds(take?.seconds || 0)} · ${item.takes.length} take${item.takes.length === 1 ? '' : 's'}`;
    li.ondragstart = (e) => e.dataTransfer.setData('text/x-ripple-item', item.id);
    list.append(li);
  }
  if (!list.children.length) list.innerHTML = '<li style="cursor:default;color:#5b6070">Empty</li>';
}

// ---- Frame loop ----

function frame() {
  const pos = engine.position() / RATE;
  if (ui.playing && !ui.drag) view.follow(pos);
  const tempo = song.tempo();
  timeline.draw({
    view, tempo, tracks: ui.tracks, clips: ui.clips, selected: ui.selected, selectedLane: ui.lane,
    playhead: pos, drag: ui.drag, audible: (lane) => L.audible(ui.tracks, lane),
    armed: ui.armed, recording: ui.recording,
  });
  $('barbeat').textContent = barBeat(pos, tempo);
  $('clock').textContent = clock(pos);
  $('head-rows').style.transform = `translateY(${-view.scrollY}px)`;
  const s = engine.status;
  for (let i = 0; i < meters.length; i++) if (meters[i]) meters[i].style.transform = `scaleX(${Math.min(1, (s.peaks[i] || 0) * 1.4)})`;
  $('master').firstChild.style.transform = `scaleX(${Math.min(1, Math.max(s.master[0], s.master[1]))})`;
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);

// ---- Pointer ----

const ink = $('ink');
const local = (e) => { const r = ink.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
const snapped = (t, e) => (e?.altKey ? Math.max(0, t) : snap(t, song.tempo(), view.pps));

ink.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  const { x, y } = local(e);
  ink.setPointerCapture(e.pointerId);
  if (y < RULER_H) {
    ui.scrub = true;
    seek(snapped(view.time(x), e));
    return;
  }
  const c = hit(ui.clips, view, x, y);
  if (c) {
    ui.selected = c.id;
    selectLane(c.lane);
    ui.drag = { id: c.id, at: c.at, lane: c.lane, grab: view.time(x) - c.at, x0: x, y0: y, moved: false };
  } else {
    ui.selected = null;
    const lane = view.lane(y);
    if (lane >= 0 && lane < ui.tracks.length) selectLane(lane);
    seek(snapped(view.time(x), e));
  }
});

ink.addEventListener('pointermove', (e) => {
  const { x, y } = local(e);
  if (ui.scrub) return seek(snapped(view.time(x), e));
  const d = ui.drag;
  if (!d) return;
  if (!d.moved && Math.hypot(x - d.x0, y - d.y0) < 3) return;
  d.moved = true;
  $('stage').classList.add('dragging');
  d.at = snapped(view.time(x) - d.grab, e);
  d.lane = Math.max(0, Math.min(L.MAX_TRACKS - 1, view.lane(y)));
});

ink.addEventListener('pointerup', () => {
  ui.scrub = false;
  const d = ui.drag;
  ui.drag = null;
  $('stage').classList.remove('dragging');
  if (d?.moved) {
    selectLane(d.lane);
    change('Move clip', (w) => L.moveClip(w, d.id, { at: d.at, lane: d.lane }));
  }
});

ink.addEventListener('wheel', (e) => {
  e.preventDefault();
  const { x } = local(e);
  if (e.ctrlKey || e.metaKey) view.zoom(Math.exp(-e.deltaY * 0.002), x);
  else if (e.shiftKey) view.scrollBy(e.deltaY, 0, ui.tracks.length);
  else view.scrollBy(e.deltaX, e.deltaY, ui.tracks.length);
}, { passive: false });

// ---- Dropping files and bin recordings ----

const stage = $('stage');
stage.addEventListener('dragover', (e) => { e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; });
stage.addEventListener('drop', async (e) => {
  e.preventDefault();
  const { x, y } = local(e);
  const at = snapped(view.time(x), e);
  const lane = Math.max(0, Math.min(L.MAX_TRACKS - 1, view.lane(y)));
  const id = e.dataTransfer.getData('text/x-ripple-item');
  if (id) return change('Place recording', (w) => L.moveClip(w, id, { at, lane }));
  const files = [...e.dataTransfer.files];
  const songFile = files.find((f) => /\.briktion$/i.test(f.name));
  if (songFile) return openText(await songFile.text(), songFile.name);
  await addFiles(files, lane, at);
});

async function addFiles(files, lane, at) {
  for (const f of files) {
    try {
      const item = await song.importFile(f, lane, at);
      const c = ui.clips.find((x) => x.id === item?.id);
      ui.selected = item?.id || ui.selected;
      if (c) at = c.at + c.len;
    } catch (err) {
      toast(err.message);
    }
  }
}

// ---- Transport ----

function seek(t) {
  engine.seek(Math.round(Math.max(0, t) * RATE));
}

async function playStop() {
  if (ui.playing) {
    engine.stop();
    ui.playing = false;
    if (ui.recording) await endRecording();
  } else {
    try { await engine.play(); } catch (e) { return toast(e.message); }
    ui.playing = true;
  }
  $('play').classList.toggle('on', ui.playing);
  $('play').textContent = ui.playing ? '■' : '▶';
}

// ---- Recording ----

// Arms or disarms a track. The first arm asks the browser for the audio input.
async function toggleArm(lane) {
  if (ui.armed.has(lane)) {
    ui.armed.delete(lane);
    engine.arm(lane, false);
  } else {
    try {
      await engine.openInput();
    } catch (e) {
      return toast(`No audio input: ${e.message}`);
    }
    engine.trackInput(lane, 0, false); // input 1, mono: a mic or instrument
    engine.arm(lane, true);
    ui.armed.add(lane);
  }
  renderHeads();
}

async function record() {
  if (ui.recording) {
    // Punch out: playback carries on, the takes so far become clips.
    await endRecording();
    return;
  }
  if (!ui.armed.size) await toggleArm(ui.lane);
  if (!ui.armed.size) return;
  ui.recording = { from: engine.position() / RATE };
  engine.record(true);
  $('rec').classList.add('on');
  if (!ui.playing) await playStop();
}

async function endRecording() {
  engine.record(false);
  ui.recording = null;
  $('rec').classList.remove('on');
  const { takes, dropped } = await engine.takes();
  if (dropped) toast(`${dropped} blocks of the recording were lost`);
  const items = await song.addRecordings(takes);
  if (items?.length) {
    ui.selected = items[items.length - 1].id;
    toast(items.length > 1 ? `Recorded ${items.length} takes` : 'Recorded a take');
  }
}

// ---- Open and save ----

async function openText(text, name = '') {
  try {
    await engine.start();
    await song.open(text);
    ui.selected = null;
    view.fit(L.endOf(song.clips()));
    view.scrollY = 0;
    toast(`Opened ${song.room.title}${name ? ` (${name})` : ''}`);
  } catch (e) {
    toast(e.message);
  }
}

function saveFile() {
  const { name, text } = song.save();
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  toast(`Saved ${name}: it opens in Flowstate too`);
}

$('open-file').onchange = async (e) => { const f = e.target.files[0]; if (f) await openText(await f.text(), f.name); e.target.value = ''; };
$('add-file').onchange = async (e) => { await addFiles([...e.target.files], ui.lane, engine.position() / RATE); e.target.value = ''; };
$('title').onchange = (e) => change('Rename song', (w, r) => M.updateRoom(w, r, { title: e.target.value }));
$('bpm').onchange = (e) => change('Tempo', (w, r) => L.setTempo(w, r, { bpm: Number(e.target.value) }));
for (const el of [$('title'), $('bpm')]) el.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === 'Escape') el.blur(); e.stopPropagation(); });

// ---- Commands ----

const sel = () => ui.clips.find((c) => c.id === ui.selected) || null;
const hasSel = () => !!sel();
function nudge(dir, e) {
  const tempo = song.tempo();
  const step = e?.shiftKey ? barSeconds(tempo) : beatSeconds(tempo);
  const c = sel();
  if (c) return change('Nudge clip', (w) => L.moveClip(w, c.id, { at: Math.max(0, c.at + dir * step) }));
  seek(Math.max(0, engine.position() / RATE + dir * step));
}
function shiftLane(dir) {
  const c = sel();
  if (c) {
    const lane = Math.max(0, Math.min(L.MAX_TRACKS - 1, c.lane + dir));
    selectLane(lane);
    return change('Move clip to track', (w) => L.moveClip(w, c.id, { lane }));
  }
  selectLane(ui.lane + dir);
}

let lastKey = null;
const add = (c) => commands.add(c);
add({ id: 'play', name: 'Play or stop', keys: ['Space'], run: playStop });
add({ id: 'home', name: 'Back to the start', keys: ['Home', 'Enter'], run: () => { seek(0); view.scrollX = 0; } });
add({ id: 'end', name: 'Go to the end of the song', keys: ['End'], run: () => seek(L.endOf(ui.clips)) });
add({ id: 'open', name: 'Open a song…', keys: ['Ctrl+O'], run: () => $('open-file').click() });
add({ id: 'save', name: 'Save the song', keys: ['Ctrl+S'], run: saveFile });
add({ id: 'add-audio', name: 'Add audio files at the playhead…', keys: ['Ctrl+I'], run: () => $('add-file').click() });
add({ id: 'new', name: 'New song', keys: ['Alt+N'], run: () => { if (!song.dirty || confirm('Start a new song? Unsaved changes will be lost.')) { song.newSong(); view.fit(0); } } });
add({ id: 'undo', name: 'Undo', keys: ['Ctrl+Z'], when: () => song.undos.length > 0, run: async () => toast(`Undid ${await song.undo()}`) });
add({ id: 'redo', name: 'Redo', keys: ['Ctrl+Shift+Z', 'Ctrl+Y'], when: () => song.redos.length > 0, run: async () => toast(`Redid ${await song.redo()}`) });
add({ id: 'zoom-in', name: 'Zoom in', keys: ['='], run: () => view.zoom(1.5, view.x(engine.position() / RATE)) });
add({ id: 'zoom-out', name: 'Zoom out', keys: ['-'], run: () => view.zoom(1 / 1.5, view.x(engine.position() / RATE)) });
add({ id: 'fit', name: 'Zoom to fit the song', keys: ['0'], run: () => view.fit(L.endOf(ui.clips)) });
add({ id: 'left', name: 'Nudge left a beat (Shift: a bar)', keys: ['ArrowLeft', 'Shift+ArrowLeft'], run: () => nudge(-1, lastKey) });
add({ id: 'right', name: 'Nudge right a beat (Shift: a bar)', keys: ['ArrowRight', 'Shift+ArrowRight'], run: () => nudge(1, lastKey) });
add({ id: 'up', name: 'Track above', keys: ['ArrowUp'], run: () => shiftLane(-1) });
add({ id: 'down', name: 'Track below', keys: ['ArrowDown'], run: () => shiftLane(1) });
add({ id: 'record', name: 'Record (again to punch out)', keys: ['R', 'F9'], run: record });
add({ id: 'arm', name: 'Arm the selected track for recording', keys: ['A'], run: () => toggleArm(ui.lane) });
add({ id: 'mute', name: 'Mute the selected track', keys: ['M'], run: () => toggle(ui.lane, 'mute') });
add({ id: 'solo', name: 'Solo the selected track', keys: ['S'], run: () => toggle(ui.lane, 'solo') });
add({ id: 'bin', name: 'Send the clip to the bin', keys: ['Delete', 'Backspace'], when: hasSel, run: () => change('Send to bin', (w) => M.updateItem(w, ui.selected, { at: null })) });
add({ id: 'deselect', name: 'Deselect', keys: ['Escape'], run: () => { ui.selected = null; } });
add({ id: 'palette', name: 'Show all commands', keys: ['Ctrl+K'], run: () => openPalette() });

document.addEventListener('keydown', (e) => {
  if (e.target.closest?.('input') && e.target !== $('palette-input')) return;
  if (!$('palette').hidden) return;
  lastKey = e;
  if (commands.key(e)) e.preventDefault();
});

$('play').onclick = playStop;
$('rec').onclick = () => commands.run('record');
$('home').onclick = () => commands.run('home');
$('open').onclick = () => commands.run('open');
$('save').onclick = () => commands.run('save');
$('add').onclick = () => commands.run('add-audio');
$('palette-btn').onclick = () => commands.run('palette');

// ---- Command palette ----

let paletteItems = [];
let paletteIndex = 0;
function openPalette() {
  $('palette').hidden = false;
  $('palette-input').value = '';
  fillPalette();
  $('palette-input').focus();
}
function closePalette() { $('palette').hidden = true; }
function fillPalette() {
  paletteItems = commands.search($('palette-input').value);
  paletteIndex = Math.min(paletteIndex, Math.max(0, paletteItems.length - 1));
  const list = $('palette-list');
  list.replaceChildren(...paletteItems.map((c, i) => {
    const li = document.createElement('li');
    li.className = `${i === paletteIndex ? 'on' : ''} ${commands.available(c) ? '' : 'off'}`;
    li.innerHTML = '<span></span><kbd></kbd>';
    li.firstChild.textContent = c.name;
    li.lastChild.textContent = (c.keys || [])[0] || '';
    li.onpointerdown = (e) => { e.preventDefault(); closePalette(); commands.run(c.id); };
    return li;
  }));
}
$('palette-input').oninput = () => { paletteIndex = 0; fillPalette(); };
$('palette-input').onkeydown = (e) => {
  if (e.key === 'Escape') { closePalette(); e.preventDefault(); }
  else if (e.key === 'ArrowDown') { paletteIndex = Math.min(paletteItems.length - 1, paletteIndex + 1); fillPalette(); e.preventDefault(); }
  else if (e.key === 'ArrowUp') { paletteIndex = Math.max(0, paletteIndex - 1); fillPalette(); e.preventDefault(); }
  else if (e.key === 'Enter') { const c = paletteItems[paletteIndex]; closePalette(); if (c) commands.run(c.id); e.preventDefault(); }
  e.stopPropagation();
};
$('palette-input').onblur = closePalette;

// ---- Messages ----

let toastTimer;
function toast(text) {
  const t = $('toast');
  t.textContent = text;
  t.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove('show'), 2600);
}

window.addEventListener('beforeunload', (e) => { if (song.dirty) e.preventDefault(); });

// ---- Start ----

song.newSong();
view.fit(0);
// ?demo opens the sample song from core/samples.
if (new URLSearchParams(location.search).has('demo')) {
  fetch('../../core/samples/demo.briktion').then((r) => r.text()).then((t) => openText(t, 'demo.briktion'));
}
window.ripple = { song, engine, view, commands }; // for the console and the browser test
