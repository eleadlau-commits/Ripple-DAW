// Ripple Lite: wires the song, the engine, the GPU timeline and the commands together.

import { EngineLink, RATE } from './engine.js';
import { NativeLink, isNative } from './native.js';
import { jsEdit } from './testedit.js';
import { Song } from './song.js';
import { Timeline } from './timeline.js';
import { View, RULER_H, LOOP_H, SECTION_Y, TEMPO_H, WARP_H, snap, barBeat, clock, grab, boxed, gridUnit, gridStep, tempoRange, tempoY, tempoAtY } from './view.js';
import { Commands, keyName } from './commands.js';
import { rankCommands, matchedAt, keyLabel, loadOverrides, loadRecent, saveRecent, pushRecent } from './keymap.js';
import { createKeysEditor } from './keys-ui.js';
import { createTracks } from './tracks-ui.js';
import { createDetach } from './detach.js';
import { knob, setKnobHook, dbText, panText } from './knob.js';
import { createAutoRec } from './autorec.js';
import { createAutoCapture, writePasses, CAPTURE_BARS } from './autocap.js';
import { createDevices } from './devices.js';
import { syncPatchFolder } from './pd-card.js'; // also gives the patch devices their cards
import { createAutoKeys } from './autokeys.js';
import { grabAuto, addPoint, movePoint, moveSegment, valueAtY, band, SHAPES, shapePoints, insertShape, paintStep } from './automation.js';
import { createPianoRoll } from './pianoroll.js';
import { createMidiInput, notesFrom, EXPR_CODE } from './midi-input.js';
import { detectTempo, barsOf, passesOf, takeNotes, quantizeBeats, capturedSpan } from './capture.js';
import { createMidiMap } from './midimap.js';
import { createSurfaces } from './surfaces/index.js';
import { createSurfaceHost } from './surface-app.js';
import { createSurfacePanel } from './surface-ui.js';
import { createSync } from './sync.js';
import { faderPos, faderDb } from './fader.js';
import { createSession } from './session.js';
import { createMixer, createReturnRows, unsoloCommand } from './mixer.js';
import { mixView, setMixView, withSliders, onMixView, openMixMenu } from './mixview.js';
import { cpuMeter } from './cpumeter.js';
import { createSessionMixer } from './sesmixer.js';
import { createBrowser, DRAG_TYPE } from './browser.js';
import { wireTrackHeads } from './contextual.js';
import { createArrange } from './arrange-ui.js';
import { createClipEnv } from './clipenv.js';
import { createExporter } from './exporter.js';
import { importMidi, exportMidi, isMidiFile } from './midifile.js';
import { monitorSwitch, canMonitor } from './monitor.js';
import { createRetLanes } from './retlanes.js';
import { createChainNav } from './chainnav.js';
import { createInfo } from './info.js';
import { createHelp } from './help.js';
import { freezeTrack, unfreezeTrack, flattenTrack } from './freeze.js';
import { bounceInPlace, bounceToNewTrack, newTrackSources, pasteBounced, lostSends } from './bounce.js';
import { createConvert } from './convert.js';
import { synthCommands } from './presets.js';
import { createFirstRun } from './firstrun.js';
import { createReporter, captureConsole, log as pageLog } from './report.js';
import { TEMPLATES, templateOf, buildTemplate } from './templates/index.js';
import { createEmptyStates } from './empty.js';
import * as A from '../../../core/arrange.js';
import { Autosave, idbStore, memoryStore, holdSession, when, projectFolder, recoveryPlan } from './autosave.js';
import { pack } from '../../../core/bundle.js';
import * as handoff from './handoff.js';
import { createLayout } from './layout.js';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';
import * as SB from './sandbox-mode.js';
import { suppressNativeMenus, popMenu, loopMenuItems, loopChange, loopShown, markerMenuItems } from './barmenus.js';
import { installPaneSizes } from './panesize.js';
import * as INS from './inputs.js';

// The interface's inputs as the headers last showed them (JSON of status.audio.inputs).
let inputsKey = null;

const $ = (id) => document.getElementById(id);
// Right-click never shows the web view's own menu (Save image...); text fields keep theirs.
suppressNativeMenus(document);
// The browser's width, by dragging its edge (panesize.js).
installPaneSizes(document);
captureConsole(window); // errors and warnings into the log a problem report keeps
// The browser's AudioWorklet, or the native engine (ASIO, VST3) inside the desktop app.
const engine = isNative() ? new NativeLink({ tracks: L.MAX_TRACKS }) : new EngineLink({ tracks: L.MAX_TRACKS });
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

// sel: the selected clips' ids. drag: what the pointer is doing (move, a trim, a fade, a box,
// the loop brace). Drags change nothing until the pointer is released: one undo step each.
const ui = {
  sel: new Set(), lane: 0, lanes: new Set([0]), drag: null, scrub: false, playing: false, tracks: [], clips: [],
  // overdub: MIDI recorded over a MIDI clip goes into it (Live's MIDI Arrangement Overdub);
  // recQuant: record quantisation (a REC_QUANTS name).
  overdub: false, recQuant: 'none',
  armed: new Set(), recording: null, gridPx: 14, snap: true, metronome: false, countIn: 0, clipboard: null,
  auto: false, autoKeys: new Map(), // automation mode, and which parameter each lane shows
  takeGroups: [], takeLanes: [], // loop recordings' takes; the tracks showing them: [{ lane, groups }]
  takeSel: null, // a range selected on a take lane: { lane, group, take (index), from, to }
  tempoLane: false, tempoSel: null, tempoHot: null, // the tempo lane, its selected and hovered change (index; 0 the first tempo)
  warpSel: null, warpHot: null, // a warp marker selected or under the pointer: { clip, i }
  range: null, // the time selection, dragged across empty space: { start, end, lanes: Set }
};
const selectOnly = (id) => { ui.sel = new Set(id ? [id] : []); };
// Nothing selected in the arrangement: clips, the time selection, take, warp and tempo picks
// (Esc, a click on empty space, a track's or a return's header, after Delete).
function clearSelection() { ui.sel = new Set(); ui.range = null; ui.takeSel = null; ui.warpSel = null; ui.tempoSel = null; }
let midimap = null; // MIDI mapping (made below, once the controls it moves exist)

// ---- Automation recording and overrides (autorec.js) ----

const autorec = createAutoRec({
  song, engine,
  // Live writes automation while the arrangement records (with the Automation Arm on), while
  // the Session is recorded into the Arrangement, and in Session Record (into the clips).
  writing: () => (!!ui.recording || !!session?.arrangementRecording || !!session?.recording) && ui.playing && !(engine.status.counting > 0),
  now: () => engine.position() / RATE,
  // Session Record alone: moves go into the clips that play (nothing else records).
  clipTarget: (lane, key) => (session?.recording && !ui.recording && !session.arrangementRecording ? session.clipTarget(L.isReturnLane(lane) || L.isMasterLane(lane) ? -1 : lane, key) || { local: () => null } : null),
  // Moves not written (no recording): Capture Automation keeps the last bars of them.
  onMove: (lane, key, value) => autocap.record(lane, key, value),
  onChange: (e) => {
    if (e?.wrote) ui.autoKeys.set(e.wrote.lane, e.wrote.key); // the lane shows what was written
    timeline.dirty = true;
    showAutoState();
  },
});
setKnobHook(autorec.knobHook);
// ---- Capture Automation (autocap.js) ----
const autocap = createAutoCapture({
  now: () => engine.position() / RATE,
  wall: () => performance.now(),
  live: () => ui.playing && !(engine.status.counting > 0),
  window: (bars) => bars * L.barLength(L.tempoMapOf(song.room), engine.position() / RATE),
  // A track playing a Session clip: into the clip's envelopes (as Session Record writes them).
  target: (lane, key) => (L.isReturnLane(lane) || L.isMasterLane(lane) ? null : session?.clipTarget(lane, key) || null),
  before: (lane, key) => { const t = ownerOfLane(lane); return t ? L.staticValue(t, key) : null; },
});
try { autocap.bars = Number(localStorage.getItem('ripple-lite:capture-bars')) || 8; } catch { /* private mode */ }
// Capture Automation (Ctrl+Alt+A): the moves of the last bars become automation, or the
// envelopes of the Session clips they were made over; one undo step.
async function captureAutomation() {
  const got = autocap.take().filter((g) => g.passes.length);
  if (!got.length) return toast(`Nothing to capture: move knobs, faders or macros while the song plays (not recording); the last ${autocap.bars} bars are kept`);
  const writes = got.map((g) => {
    if (g.clip) {
      const x = song.room && L.sessionSlot(song.room, g.clip.lane, g.clip.scene);
      return x ? { g, write: g.clip.write(writePasses(x.envelopes?.[g.key] || [], g.passes, g.key, g.before)) } : null;
    }
    const pts = writePasses(ownerOfLane(g.lane)?.automation?.[g.key] || [], g.passes, g.key, g.before);
    return { g, auto: [g.lane, g.key, pts] };
  }).filter(Boolean);
  // Clip envelopes through Rust's setSlotEnvelope, with the automation, as one step.
  const done = await song.writeAutomation('Capture automation', writes.filter((x) => x.auto).map((x) => x.auto), writes.filter((x) => x.write).map((x) => x.write));
  if (done == null) return;
  for (const { g } of writes) if (!g.clip) { autorec.release(g.lane, g.key); ui.autoKeys.set(g.lane, g.key); }
  const clips = writes.filter((x) => x.g.clip).length, lanes = writes.length - clips;
  const what = [lanes ? 'as automation' : '', clips ? `into ${clips === 1 ? 'a Session clip' : `${clips} Session clips`} as envelopes` : ''].filter(Boolean).join(' and ');
  toast(`Captured ${writes.length === 1 ? 'a control' : `${writes.length} controls`} ${what} (the last ${autocap.bars} bars)`);
  timeline.dirty = true;
}
function setCaptureBars() {
  autocap.bars = CAPTURE_BARS[(CAPTURE_BARS.indexOf(autocap.bars) + 1) % CAPTURE_BARS.length];
  try { localStorage.setItem('ripple-lite:capture-bars', String(autocap.bars)); } catch { /* private mode */ }
  toast(`Capture Automation keeps the last ${autocap.bars} bars`);
}
ui.overridden = (lane, key) => autorec.overridden(lane, key); // the mixer's faders stop following
// The bar's Automation Arm and Re-enable Automation buttons, and every overridden control
// greyed as Live greys it.
function showAutoState() {
  $('auto-arm').classList.toggle('on', autorec.armed);
  const re = $('reenable');
  re.classList.toggle('lit', autorec.overrides > 0);
  re.disabled = autorec.overrides === 0;
  for (const el of document.querySelectorAll('[data-map^="track:"]')) {
    const p = L.targetParts(el.dataset.map);
    el.classList.toggle('overridden', !!p?.key && autorec.overridden(p.lane, p.key));
  }
}
$('auto-mode').onchange = () => { autorec.mode = $('auto-mode').value; $('auto-mode').blur(); toast(autorec.mode === 'latch' ? 'Latch: a touched control keeps writing its last value until playback stops' : 'Touch: writing stops when you let go'); };
$('auto-mode').addEventListener('keydown', (e) => e.stopPropagation());
function toggleAutoArm() {
  autorec.armed = !autorec.armed;
  toast(autorec.armed ? 'Automation Arm on: moves you make while recording are written as automation' : 'Automation Arm off');
}
showAutoState();
function reenableAutomation() {
  if (autorec.reenable()) toast('Automation plays again');
}

// ---- Song changes ----

song.onChange(() => {
  autorec.tidy();
  if (autorec.overrides) requestAnimationFrame(showAutoState); // controls drawn again stay greyed
  ui.tracks = song.tracks();
  ui.clips = song.clips();
  view.setHidden(L.hiddenLanes(ui.tracks), ui.tracks.length);
  ui.takeGroups = song.takeGroups();
  const takeRows = new Map();
  for (const g of ui.takeGroups) if (ui.tracks[g.lane]?.takeLanes) takeRows.set(g.lane, Math.max(takeRows.get(g.lane) || 0, g.takes.length));
  view.setTakes(takeRows);
  ui.takeLanes = [...takeRows.keys()].map((lane) => ({ lane, groups: ui.takeGroups.filter((g) => g.lane === lane) }));
  if (ui.takeSel && !ui.takeLanes.some((tl) => tl.groups.some((g) => g.id === ui.takeSel.group))) ui.takeSel = null;
  for (const l of ui.lanes) if (!ui.tracks[l]) ui.lanes.delete(l);
  const ids = new Set(ui.clips.map((c) => c.id));
  for (const id of ui.sel) if (!ids.has(id)) ui.sel.delete(id);
  if (ui.warpSel && !ui.clips.find((c) => c.id === ui.warpSel.clip)?.warp?.markers?.[ui.warpSel.i]) ui.warpSel = null;
  if (ui.tempoSel != null && ui.tempoSel >= L.tempoPoints(song.room).length) ui.tempoSel = null;
  const loop = song.loop();
  $('loop').classList.toggle('on', loop.on);
  showLoopPop(loop);
  if (ui.countIn) engine.countIn(Math.round(ui.countIn * L.barLength(L.tempoMapOf(song.room), engine.position() / RATE) * RATE));
  if (document.activeElement !== $('title')) $('title').value = song.room?.title || '';
  if (document.activeElement !== $('bpm')) $('bpm').value = song.tempo().bpm;
  document.title = `${song.dirty ? '• ' : ''}${song.room?.title || 'Untitled'} · Ripple Workspace`;
  engine.docState?.(song.file?.name || song.room?.title || 'Untitled song', song.dirty, song.file?.path); // the desktop app's title bar
  renderHeads();
  returnRows.render();
  mixer.render();
  devices.render();
  roll.refresh();
  clipenv.refresh();
  if (ui.range && !ui.range.lanes) ui.range = null;
  session.render();
  renderBin();
  $('master-vol').textContent = dbText(Math.max(-70, L.toDb(L.masterOf(song.room).gain)));
  midimap?.refresh();
  loadWaveforms();
});

async function loadWaveforms() {
  for (const c of ui.clips) {
    if (c.midi) continue;
    const a = await song.media(c.media);
    if (a) timeline.setPeaks(c.media, a.peaks);
  }
  for (const g of ui.takeGroups) {
    for (const t of g.takes) {
      const a = await song.media(t.media);
      if (a) timeline.setPeaks(t.media, a.peaks);
    }
  }
}

const change = (label, fn) => song.change(label, fn);
// A Rust command (or a list of them) as one undo step (docs/song.md).
const command = (label, cmd) => song.command(label, cmd);
const devices = createDevices({ root: $('devices'), song, engine, change, ui });
// The return tracks under the arrangement, and the mixer (Ctrl+Alt+M).
const mixActions = {
  selectLane: (lane) => selectLane(lane),
  selectReturn: (i) => selectReturn(i),
  showMaster: () => showMaster(true),
  toggleArm: (lane) => toggleArm(lane),
  setMonitor: (lane, mode) => setMonitor(lane, mode),
  addReturn: () => addReturn(),
  // Hide or show the return tracks (saved with the song: ripple-song setReturnsHidden).
  toggleReturns: () => toggleReturns(),
  // Audio From changed: an armed or monitoring track listens to its new input at once.
  inputChanged: (lane) => { if (ui.armed.has(lane) || ui.tracks[lane]?.monitor === 'in') listenToInput(lane); },
  // The mixer's device slots (mixslots.js): one shown in the devices panel, and the browser
  // opened on one or on an empty strip's slot (browser.js contextual: Contextual Browsing).
  showDevice: (lane, id) => showDevice(lane, id),
  openContextual: (target) => browser.contextual(target),
};
// Shows a device of a track, return or the master in the devices panel, flashed into view.
function showDevice(lane, id) {
  if (L.isMasterLane(lane)) showMaster(true);
  else if (L.isReturnLane(lane)) selectReturn(lane - L.RETURN_LANE);
  else selectLane(lane);
  if (document.body.classList.contains('no-devices')) toggleDevices();
  requestAnimationFrame(() => requestAnimationFrame(() => {
    const el = $('devices').querySelector(`.device[data-device="${CSS.escape(id)}"]`);
    if (!el) return;
    el.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
    el.classList.remove('flash');
    void el.offsetWidth;
    el.classList.add('flash');
  }));
}
// Return and master automation lanes, under their rows (automation mode).
const retLanes = createRetLanes({ view, song, change, ui, autorec, toast: (t) => toast(t) });
const returnRows = createReturnRows({ root: $('returns'), song, engine, change, ui, actions: mixActions, lanes: retLanes });
const mixer = createMixer({ root: $('mixer'), song, engine, change, ui, actions: mixActions });
const roll = createPianoRoll({ root: $('roll'), song, change, ui, onClose: closeRoll });
new ResizeObserver(() => { if (roll.id) roll.resize(); }).observe($('roll'));
// Clip envelopes in the clip view (Alt+E), and the arrangement's editing commands.
const clipenv = createClipEnv({ root: $('clipenv'), song, change, ui, onClose: () => closeClipEnv() });
new ResizeObserver(() => { if (clipenv.id) clipenv.resize(); }).observe($('clipenv'));
const arrange = createArrange({ song, engine, change, ui, toast: (t) => toast(t), now: () => engine.position() / RATE });
// Automation from the keyboard (Live 12.2): the focused lane's insert marker and breakpoint.
const autokeys = createAutoKeys({
  ui, song, view, change, toast: (t) => toast(t), autoKey: (lane) => autoKey(lane), selectLane: (l) => selectLane(l),
  renderHeads: () => renderHeads(), lastKey: () => lastKey, dirty: () => { timeline.dirty = true; }, sessionOpen: () => !!session.open,
});
// Separate to Stems and Convert to MIDI (convert.js): the audio clip's right-click menu.
const convert = createConvert({ song, change, ui, toast: (t) => toast(t), selectLane: (l) => selectLane(l) });
function openClipEnv(id = [...ui.sel][0]) {
  if (!ui.clips.some((c) => c.id === id) && !String(id || '').startsWith('slot:')) return toast('Select a clip to edit its envelopes');
  if (roll.id) closeRoll();
  document.body.classList.add('roll-open');
  $('clipenv').hidden = false;
  clipenv.open(id);
}
function closeClipEnv() {
  clipenv.close();
  $('clipenv').hidden = true;
  if (!roll.id) document.body.classList.remove('roll-open');
}
// The mixer section under the Session grid (sesmixer.js).
const sesMixer = createSessionMixer({ song, engine, change, ui, actions: mixActions });
// The mixers' look on this computer (mixview.js: Configure Mixer, sends as sliders) changed.
onMixView(() => { mixer.render(); session.render(); });
const session = createSession({
  mixer: sesMixer,
  root: $('session'), song, engine, change, ui, toast: (t) => toast(t), openRoll: (id, src) => openRoll(id, src), openEnv: (id) => openClipEnv(id),
  play: async () => { if (!ui.playing) await playStop(); },
  quantEl: $('quant'),
  // Slot recordings use the page's MIDI capture (made just below).
  midiRec: { start: () => midi.startRecording(), recorded: (from, to) => midi.recorded(from, to), stop: () => midi.stopRecording(0, 0) },
  // A track (or return) picked in the grid: its devices show below.
  onLane: (lane) => {
    if (L.isReturnLane(lane)) { if (ui.ret !== lane - L.RETURN_LANE) selectReturn(lane - L.RETURN_LANE); return; }
    if (lane < ui.tracks.length && (lane !== ui.lane || ui.ret != null || ui.master)) selectLane(lane);
  },
});
// While audio records, the tempo stays: an audio take is played to the beat as it is now, and
// a tempo change would move the beats under it. Recording MIDI alone, the tempo may change (as
// in Live): the notes are kept in beats. Session slots recording keep it too.
const recordingAudio = () => !!ui.recording && [...ui.armed].some((l) => ui.tracks[l] && !ui.tracks[l].instrument && !ui.tracks[l].group);
song.tempoLocked = () => recordingAudio() || session.recording;
// Rust couldn't take a step back on the song as it is and dropped the history (M28 referee
// bug 6): said, and counted in Report a problem.
song.onHistoryReset = () => toast('Undo history was reset: the song had changed under it. Nothing in the song was lost');
song.onTempoLocked = () => {
  $('bpm').value = song.tempo().bpm;
  toast(session.recording
    ? 'The tempo waits while Session slots record: stop them to change it'
    : 'The tempo is locked while recording audio: an audio take keeps the tempo it was played to. Recording only MIDI, the tempo can change');
};
// The tempo changed while recording MIDI: the notes played so far, where recording began and
// the punch points move with their beats, as the playhead does in the engine.
song.onTempoMoved = (before, after) => {
  if (!ui.recording) return;
  const a = L.tempoMap(before), b = L.tempoMap(after);
  const move = (t) => (Number.isFinite(t) ? L.timeAt(b, L.beatAt(a, t)) : t);
  midi.retime(move);
  ui.recording.from = move(ui.recording.from);
  ui.recording.punch = ui.recording.punch.map(move);
  if (ui.recording.loop) ui.recording.loop = { start: Math.round(move(ui.recording.loop.start / RATE) * RATE), end: Math.round(move(ui.recording.loop.end / RATE) * RATE) };
};
// The browser (Ctrl+Alt+B): sounds, samples, devices, plug-ins and clips to load.
const browser = createBrowser({
  root: $('browser'), song, engine, change, ui, toast: (t) => toast(t),
  actions: {
    position: () => engine.position() / RATE,
    selectOnly: (id) => selectOnly(id),
    selectedPad: (lane) => devices.selectedPad(lane),
    // The Session View's selected slot, while it shows.
    sessionSlot: () => {
      if (!session.open || session.sel.col !== 'track') return null;
      const sc = L.sessionOf(song.room).scenes[session.sel.scene];
      return sc ? { lane: session.sel.lane, scene: sc.id } : null;
    },
    dropClip: (id, lane, scene) => session.dropClip(id, lane, scene),
  },
});
window.addEventListener('ripple:browser', (e) => $('browser-btn').classList.toggle('on', e.detail));
// The device chain: ⇄ on a device hot-swaps it from the browser; ← → move along the chain.
const chainNav = createChainNav({
  root: $('devices'), ui,
  lane: () => (ui.master ? L.MASTER_LANE : ui.ret != null ? L.RETURN_LANE + ui.ret : ui.lane),
  onSwap: (t) => browser.hotSwap(t),
});
// The Info View (Shift+?): what the thing under the mouse is and does.
const info = createInfo({ root: $('info'), toast: (t) => toast(t) });
window.addEventListener('ripple:save-preset', (e) => browser.savePreset(e.detail.kind, e.detail.lane, e.detail.id));
// Rows dragged from the browser: onto a track's head, a Session slot, or the device chain.
browser.target($('heads'), (e) => {
  const row = e.target.closest?.('.head');
  return row ? { type: 'track', lane: Number(row.dataset.lane) } : null;
});
// Contextual Browsing from a track's header (right-click): its instrument, or its chain's end.
wireTrackHeads($('heads'), (lane) => ui.tracks[lane]);
browser.target($('session'), (e) => {
  const slot = e.target.closest?.('.slot:not(.group)');
  return slot ? { type: 'slot', lane: Number(slot.dataset.lane), scene: slot.dataset.scene } : null;
});
browser.target($('devices'), (e) => {
  if (ui.master) return null;
  // Over a rack's chain (its devices): into that chain.
  const box = e.target.closest?.('.rack-chain-devices[data-rack]');
  const into = box ? { rack: box.dataset.rack, chain: Number(box.dataset.chain) } : null;
  return { type: 'chain', lane: ui.ret != null ? L.RETURN_LANE + ui.ret : ui.lane, ...(into ? { into } : {}) };
});

// Tab switches between the Arrangement and the Session View, as Live's: the grid takes the
// arrangement's place (the devices stay). Ctrl+Shift+F splits it instead (the grid above the
// arrangement, to drag clips between them) and back; the choice is remembered.
const SPLIT_KEY = 'ripple-lite:session-split';
const sessionSplit = () => { try { return localStorage.getItem(SPLIT_KEY) === '1'; } catch { return false; } };
function setSessionFull(on, quiet = false) {
  if (on && !session.open) toggleSession();
  document.body.classList.toggle('session-full', on);
  $('session-full-btn')?.classList.toggle('on', on);
  try { localStorage.setItem(SPLIT_KEY, on ? '0' : '1'); } catch { /* private mode */ }
  if (!quiet) toast(on ? 'Session View fills the window (Ctrl+Shift+F: split with the arrangement)' : 'Session View above the arrangement (Ctrl+Shift+F: the grid alone)');
}
function toggleSession() {
  if (session.open) document.body.classList.remove('session-full');
  else document.body.classList.toggle('session-full', !sessionSplit());
  session.setOpen(!session.open);
  $('session-btn').classList.toggle('on', session.open);
  $('session-full-btn')?.classList.toggle('on', session.open && document.body.classList.contains('session-full'));
  if (session.open) roll.blur();
}
// A press in the arrangement takes the keys back from the grid.
for (const el of [$('stage'), $('heads')]) el.addEventListener('pointerdown', () => session.blur(), true);
// A press on the headers' empty space, below the last track, lets the selection go too.
$('heads').addEventListener('pointerdown', (e) => { if (e.button === 0 && !e.target.closest('.head, .heads-top, button, input, select')) clearSelection(); });
$('roll').addEventListener('pointerdown', () => session.blur(), true);
const midi = createMidiInput({
  engine,
  // Live notes go to the armed instrument tracks, or else the selected one if it is an instrument.
  targets: () => {
    const armed = [...ui.armed].filter((l) => ui.tracks[l]?.instrument);
    return armed.length ? armed : [];
  },
  now: () => engine.position() / RATE,
  playing: () => ui.playing,
  // Every note and CC is first offered to the grid controller, then to MIDI mapping.
  onMessage: (m) => gridCtl?.handle(m) || midimap.handle(m),
  onClock: (data, device, t) => sync.feed(data, t),
  onChange: (m) => {
    const el = $('midi-status');
    el.textContent = m.computer ? `Keys ${L.noteName(m.octave)} · vel ${m.velocity}` : m.devices ? `MIDI ${m.devices}${midi?.mpe ? ' · MPE' : ''}` : '';
    el.classList.toggle('on', m.computer);
  },
});

// MPE input, as last set on this computer.
try { if (localStorage.getItem('ripple-lite:mpe') === '1') midi.setMpe(true); } catch { /* private mode */ }

// Desktop app: its own MIDI input plays the armed instrument tracks; notes come back for recording.
if (engine.native) {
  engine.onMidiIn = (m) => midi.nativeNote(m.pitch, m.velocity, m.t, m.channel ?? -1, m.device);
  engine.onMidiControl = (m) => midi.nativeControl(m);
  // A plug-in's own window (or its audio half) moved a parameter: written while recording,
  // else it overrides that parameter's automation; its value is kept for the song.
  engine.onPluginEdits = (edits) => {
    for (const e of edits) {
      const key = L.plugKey(e.slot, e.id);
      if (e.gesture === 'begin') autorec.begin(e.track, key);
      else if (e.gesture === 'end') autorec.end(e.track, key);
      else if (e.value != null) { autorec.move(e.track, key, e.value, { held: false }); devices.pluginValue?.(e.track, e.slot, e.id, e.value); }
    }
  };
  // A sandboxed plug-in crashed: it is bypassed with a card that offers Restart; the rest plays on.
  engine.onPluginsCrashed = (list) => {
    const before = song.pluginCrashed.size;
    song.setCrashed(list);
    if (song.pluginCrashed.size > before) toast('A plug-in crashed and is bypassed. The song plays on: Restart it from its card');
  };
  // An isolated patch's process crashed: its devices are bypassed with a card that offers Restart.
  engine.onPatchesCrashed = (list) => {
    const before = song.pdCrashed.size;
    song.setPdCrashed(list);
    if (song.pdCrashed.size > before) toast('A patch crashed and is bypassed. The song plays on: Restart it from its card');
  };
  // ARA plug-ins (ara.js): their edits are the song's, kept in its ARA folder when it is saved.
  song.araFolder = () => projectFolder(song.room?.title, 'ARA');
  engine.onAraEdits = () => { song.dirty = true; song.emit(); };
  song.onAraMissing = (a) => toast(a.error ? `${a.name}'s edits could not be written to the song's ARA folder` : `${a.name}'s edits (${a.file}) are missing from the song's ARA folder: it starts afresh`);
  // Plug-in sandboxes (crash isolation): on unless turned off, kept on this computer.
  engine.sandbox(sandboxOn());
  // Isolated patches: opt-in, kept on this computer.
  if (patchesIsolated()) engine.pdIsolate?.(true);
  engine.onStatus(() => midi.syncTargets());
  // The interface's inputs by name (status.audio.inputs): the track headers show them.
  engine.onStatus((st) => {
    const k = JSON.stringify(st.audio?.inputs || null);
    if (k !== inputsKey) { inputsKey = k; renderHeads(); }
  });
}

// Plug-in sandboxes on (the default) or off: every plug-in is loaded again, keeping its settings.
// M26: or on for every plug-in but those marked stable (sandbox-mode.js).
function sandboxOn() { return SB.sandboxesOn(); }
async function togglePluginSandbox() {
  const on = !sandboxOn();
  SB.setSandboxMode(on ? 'all' : 'off');
  engine.sandbox(on);
  await song.reloadPlugins();
  toast(on ? 'Plug-ins run in sandboxes: one that crashes is bypassed and the song plays on' : 'Plug-ins run in the app: a crashing plug-in can close it');
}
// The default for plug-ins marked stable: in a sandbox like every other, or in the app.
async function toggleStableInApp() {
  const stable = SB.sandboxMode() !== 'stable';
  SB.setSandboxMode(stable ? 'stable' : 'all');
  engine.sandbox(true);
  await song.keepPluginStates();
  await song.syncPlugins();
  toast(stable ? 'Plug-ins marked stable run in the app; the rest in sandboxes. Mark one from its card' : 'Every plug-in runs in a sandbox, stable or not');
  devices.render();
}
// Marks a plug-in stable (or not) on this computer: loaded again where that moves it.
song.setPluginStable = async (p, on) => {
  SB.setStable(p, on);
  await song.keepPluginStates();
  await song.syncPlugins();
  devices.render();
};

// Isolated patches on or off (desktop): every patch moves while it plays, at the same latency.
function patchesIsolated() { return localStorage.getItem('ripple-lite:pdisolate') === '1'; }
async function togglePatchIsolation() {
  const on = !patchesIsolated();
  localStorage.setItem('ripple-lite:pdisolate', on ? '1' : '0');
  const r = await engine.pdIsolate(on);
  if (r?.failed?.length) toast(`${r.failed.length} patch${r.failed.length > 1 ? 'es' : ''} couldn't move and play on where they were`);
  else toast(on ? 'Patches run in processes of their own: one that crashes is bypassed and the song plays on' : 'Patches run in the app again');
}

// ---- MIDI mapping (midimap.js): how a mapped control is read, moved and pressed ----

// A track's or a return's settings, by lane.
const ownerOf = (lane) => (L.isReturnLane(lane) ? L.returnsOf(song.room)[lane - L.RETURN_LANE] : ui.tracks[lane]);
// Positions along a control's travel: volumes as the mixer's fader, sends with the same law up
// to 0 dB, the rest as their automation lanes draw them.
function posOf(key, v) {
  if (key === 'gain') return faderPos(L.toDb(v));
  if (/^send[A-H]$/.test(key)) return Math.min(1, Math.max(0, v) ** 0.25);
  return L.targetY(key, v);
}
function valueOf(key, pos) {
  if (key === 'gain') return L.fromDb(faderDb(pos));
  if (/^send[A-H]$/.test(key)) return pos ** 4;
  return L.targetValue(key, pos);
}
// Tells the engine what a live change to a lane changed, cheaply (the full sync follows when it
// settles).
function pushLane(lane) {
  if (L.isReturnLane(lane)) { engine.returns(L.returnsOf(song.room)); return; }
  const t = song.tracks()[lane];
  if (t) { engine.track(lane, t); engine.fx(lane, t); }
}
midimap = createMidiMap({
  song, change, root: $('midimap'), toast: (t) => toast(t),
  onMode: (on) => $('midimap-btn').classList.toggle('on', on),
  control: {
    get(target) {
      const p = L.targetParts(target);
      if (p?.kind !== 'continuous') return null;
      if (p.master && p.key === 'crossfader') return (L.masterOf(song.room).crossfader + 1) / 2;
      if (p.master) return faderPos(L.toDb(L.masterOf(song.room).gain));
      const t = ownerOf(p.lane);
      return t ? posOf(p.key, L.staticValue(t, p.key)) : null;
    },
    // Each frame of a glide: the engine hears every step, the page redraws a few times a
    // second and on the last.
    set(target, pos, last = true) {
      const p = L.targetParts(target);
      if (p?.kind !== 'continuous') return;
      const label = `MIDI: ${L.targetName(target, song.room)}`;
      if (p.master && p.key === 'crossfader') {
        const crossfader = pos * 2 - 1;
        song.live(label, { cmd: 'setMaster', changes: { crossfader } }, () => engine.crossfader(crossfader), !last);
        return;
      }
      if (p.master) {
        const gain = valueOf('gain', pos);
        song.live(label, { cmd: 'setMaster', changes: { gain } }, () => engine.master(gain), !last);
        return;
      }
      const plug = L.plugOfKey(p.key);
      if (plug) { engine.param?.(p.lane, plug.slot, plug.id, pos); autorec.move(p.lane, p.key, pos); return; }
      const v = valueOf(p.key, pos);
      autorec.move(p.lane, p.key, v); // written while recording, else overrides automation
      song.live(label, { cmd: 'setStaticValue', lane: p.lane, key: p.key, value: v }, () => pushLane(p.lane), !last);
    },
    press(target) {
      const p = L.targetParts(target);
      if (!p) return;
      if (p.action === 'play') { if (!ui.playing) playStop(); return; }
      if (p.action === 'stop') { if (ui.playing) playStop(); else seek(0); return; }
      if (p.action) { commands.run(p.action); return; }
      if (p.scene != null && p.lane == null) { session.launchSceneOf(p.scene); return; }
      if (p.scene != null) { session.launchSlotOf(p.lane, p.scene); return; }
      if (p.key === 'arm') { if (!L.isReturnLane(p.lane)) toggleArm(p.lane); return; }
      const t = ownerOf(p.lane);
      if (t) song.setTrack(p.key === 'mute' ? 'Mute' : 'Solo', p.lane, { [p.key]: !t[p.key] });
    },
    settle: () => song.settle(),
    text(target, pos) {
      const p = L.targetParts(target);
      if (p?.master && p.key === 'crossfader') return `${Math.round(pos * 200 - 100)}`;
      if (p?.master || p?.key === 'gain') return dbText(faderDb(pos));
      if (!p?.key) return null;
      if (p.key === 'pan') return panText(valueOf('pan', pos) * 50);
      if (/^send[A-H]$/.test(p.key)) { const g = valueOf(p.key, pos); return g <= 0 ? '-inf' : dbText(L.toDb(g)); }
      return L.autoText(p.key, valueOf(p.key, pos));
    },
    connect: () => midi.connect(),
    mapped: (ccs, notes, maps) => { lastMapped = [ccs, notes, maps]; sendMapped(); },
  },
});
$('midimap-btn').onclick = () => midimap.toggle();

// The grid controller (grid.js): its lights go to its MIDI output (the app's own in the desktop
// app), and in the desktop app its pads and buttons are swallowed like mapped messages.
// Sync (sync.js): following MIDI clock with a phase lock, sending it, and Ableton Link with
// phase. Outside tempos never fill the undo history. Not saved with the song.
// Link Follow Only: the session starts and stops the transport (sync.js).
const FOLLOWING = 'Link Follow Only is on: the Link session starts and stops the transport';
const sync = createSync({ engine, song, ui, playStop: () => playStop(), seek: (t) => seek(t), toast: (t) => toast(t), connect: () => midi.connect() });
sync.mountSettings($('audio-box'));
engine.onMidiClock = (m) => sync.feed(m.data, m.t / 1e9, m.beat ?? null); // the app stamps its own beat
engine.onLink = (m) => sync.link(m);
engine.onTempoFollow = (m) => sync.tempoFollow(m);
// Control surfaces (surfaces/, surface.js): Push 2 and 3 in User mode and the Launchpads (session
// box, note grid in key or chromatic, drum pads, 16-step sequencing, Custom Layouts, Push's
// encoders on the device or the mixer, colour feedback) and knob controllers (the selected
// device's parameters, eight a bank, with LED feedback). What they take, the desktop app doesn't
// play; in the desktop app the pads' notes are played by the app itself (surfacePads).
let lastMapped = [[], [], null];
let gridCtl = null;
let surfacePanel = null;
function sendMapped() {
  const [ccs, notes, maps] = lastMapped;
  const extra = gridCtl?.taken() || [];
  engine.midiMapped(ccs, notes, extra.length ? [...(maps || []), ...extra] : maps);
}
// Note and drum pads play the armed instrument tracks (recorded as a keyboard is), or else the
// selected one if it is an instrument.
const padHeld = new Map();
const padNotes = {
  on(p, v) {
    if ([...ui.armed].some((l) => ui.tracks[l]?.instrument)) { midi.noteOn(p, v); return; }
    if (!ui.tracks[ui.lane]?.instrument) return;
    padHeld.set(p, ui.lane);
    engine.noteOn(ui.lane, p, v / 127);
  },
  // A pad's pressure (Push's polyphonic aftertouch) on the note it holds.
  pressure(p, v) {
    if (padHeld.has(p)) engine.control?.(padHeld.get(p), EXPR_CODE.pressure, p, v);
    else midi.expression('pressure', p, v);
  },
  off(p) {
    if (padHeld.has(p)) { engine.noteOff(padHeld.get(p), p); padHeld.delete(p); } else midi.noteOff(p);
  },
  scale() {
    const sc = song.room ? L.clipScaleOf(song.world, song.roomId, surfaceHost.target() ?? ui.lane) : null;
    return { root: sc?.root ?? 0, steps: (L.SCALES[sc?.mode] || L.SCALES.major).steps };
  },
  color: () => ui.tracks[surfaceHost.target() ?? ui.lane]?.color,
};
const surfaceHost = createSurfaceHost({ song, ui, change, engine, roll, session, commands, selectLane: (lane) => selectLane(lane), toast: (t) => toast(t) });
// The selected device for the knobs: the one picked in the device panel, or the selected track's
// first; its parameters as MIDI-map targets (midimap.js moves them).
function surfaceDevice() {
  const lane = ui.device?.lane ?? ui.lane;
  const owner = ownerOf(lane);
  if (!owner?.devices) return null;
  const d = (ui.device && L.findDevice(owner.devices, ui.device.id)) || L.flatDevices(owner.devices)[0];
  if (!d) return null;
  return { lane, id: `${lane}:${d.id}`, name: d.name || L.DEVICE_KINDS[d.kind]?.name || d.kind, params: L.deviceParams(d).map((p) => ({ name: p.name, target: `track:${lane}:${L.devKey(d.id, p.field)}` })) };
}
gridCtl = createSurfaces({
  session,
  send: (device, data) => (engine.midiOut ? engine.midiOut(device, data) : midi.send(device, data)),
  toast: (t) => { toast(t); sendMapped(); surfacePanel?.render(); },
  notes: padNotes,
  device: surfaceDevice,
  control: midimap.control,
  outputs: () => (engine.native ? engine.status.sync?.outputs || [] : midi.outputs()),
  onTaken: () => sendMapped(),
  steps: surfaceHost.steps,
  layouts: surfaceHost.layouts,
  mixer: surfaceHost.mixer,
  transport: surfaceHost.transport,
  fast: surfaceHost.fast,
  depth: surfaceHost.depth,
});
surfacePanel = createSurfacePanel({ song, change, surfaces: gridCtl, toast: (t) => toast(t) });
window.rippleSurface = { surfaces: gridCtl, panel: surfacePanel, host: surfaceHost }; // for the browser test

// A song that maps controllers opens the MIDI inputs at once where the browser already allows it.
navigator.permissions?.query({ name: 'midi' }).then((p) => { if (p.state === 'granted') midi.connect(); }).catch(() => {});

// With more MIDI clips selected along with it, they open together (multi-clip editing).
function openRoll(id, src) {
  document.body.classList.add('roll-open');
  $('roll').hidden = false;
  session.blur();
  const many = !src && ui.sel.has(id) ? ui.clips.filter((c) => c.midi && ui.sel.has(c.id)).map((c) => c.id) : [];
  roll.open(id, src, many.length > 1 ? many : null);
}

function closeRoll() {
  roll.close();
  document.body.classList.remove('roll-open');
  $('roll').hidden = true;
}

// A new MIDI clip of one bar at `t` on `lane`; the track becomes an instrument track if it isn't.
async function newMidiClip(lane = ui.lane, t = engine.position() / RATE) {
  const tempo = song.tempo();
  const at = snap(t, tempo, view.pps, ui.gridPx);
  const len = L.barLength(L.tempoMap(tempo), Math.max(0, at));
  const made = (await command('New MIDI clip', [...synthCommands(ui.tracks, [lane]), { cmd: 'addMidiClip', lane, at: Math.max(0, at), len }]))?.at(-1);
  if (made) { selectOnly(made.id); openRoll(made.id); }
}

// ---- Freeze and flatten (freeze.js) ----

let freezing = null; // the lane being frozen, one at a time
async function freeze(lane = ui.lane) {
  const t = ui.tracks[lane];
  if (!t) return;
  const inside = L.frozenGroupAbove(ui.tracks, lane);
  if (inside != null) return toast(`${t.name} is inside ${ui.tracks[inside].name}, which is frozen`);
  if (t.frozen) return unfreeze(lane);
  const block = L.freezeRefusal(t, ui.tracks, { desktop: !!engine.native }) || L.groupFreezeBlock(song.world, song.roomId, lane);
  if (block) return toast(block);
  if (freezing != null) return toast('Still freezing another track');
  freezing = lane;
  toast(`Freezing ${t.name}…`);
  try {
    await engine.start();
    const f = await freezeTrack(song, lane);
    const sending = t.group ? L.groupMembers(ui.tracks, lane).filter((l) => L.sendsOnly(song.tracks()[l])).length : 0;
    const how = sending ? `its bus; ${sending === 1 ? 'a track plays into its sends' : `${sending} tracks play into their sends`}, the rest rest` : 'its bus; its tracks rest';
    toast(f ? `Froze ${t.name}${t.group ? ` (${how})` : ''}` : `${t.name} has no clips to freeze`);
  } catch (err) {
    toast(err.message === 'cancelled' ? 'Freeze cancelled' : `Freeze failed: ${err.message}`);
  } finally {
    freezing = null;
  }
}
async function unfreeze(lane = ui.lane) {
  if (await unfreezeTrack(song, lane)) toast(`Unfroze ${ui.tracks[lane]?.name || 'the track'}`);
}
// An edit on a frozen track was refused (song.refuseFrozen): say so, with Unfreeze at hand.
song.onFrozenEdit = (lane) => {
  const name = ui.tracks[lane]?.name || `Track ${lane + 1}`;
  toast(`${name} is frozen: its clips, slots and devices can't be edited`);
  const t = $('toast');
  const b = document.createElement('button');
  b.className = 'small toast-action';
  b.textContent = 'Unfreeze';
  b.onclick = () => { t.classList.remove('show', 'has-action'); unfreeze(lane); };
  t.append(' ', b);
  t.classList.add('has-action');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove('show', 'has-action'), 6000);
};
async function flatten(lane = ui.lane) {
  const t = ui.tracks[lane];
  if (!t) return;
  const block = !t.frozen && (L.freezeRefusal(t, ui.tracks, { desktop: !!engine.native }) || L.groupFreezeBlock(song.world, song.roomId, lane));
  if (block) return toast(block);
  if (freezing != null) return toast('Still freezing another track');
  freezing = lane;
  try {
    await engine.start();
    const made = await flattenTrack(song, lane);
    toast(made ? `Flattened ${t.name}: it plays its recording as a clip${t.group ? '; its tracks are gone (undo brings them back)' : ''}` : `${t.name} has nothing to flatten`);
  } catch (err) {
    toast(err.message === 'cancelled' ? 'Flatten cancelled' : `Flatten failed: ${err.message}`);
  } finally {
    freezing = null;
  }
}

// ---- Bounce (bounce.js: Live 12.2 and 12.3's bounce commands) ----
// One render at a time, as freezes: `freezing` holds the lane being rendered.
async function bouncing(lane, what, run) {
  if (freezing != null) return toast('Still rendering another track');
  freezing = lane;
  toast(`${what}…`);
  try {
    await engine.start();
    return await run();
  } catch (err) {
    toast(err.message === 'cancelled' ? 'Bounce cancelled' : `${what} failed: ${err.message}`);
    return undefined; // (null: there was nothing to bounce)
  } finally {
    freezing = null;
  }
}
async function bounceHere(lane = ui.lane) {
  const t = ui.tracks[lane];
  if (!t) return;
  const lost = lostSends(ui.tracks, lane);
  const made = await bouncing(lane, `Bouncing ${t.name} in place`, () => bounceInPlace(song, lane));
  const sends = lost.length ? `; the sends of ${lost.join(', ')} to the returns went with ${lost.length > 1 ? 'them' : 'it'}` : '';
  if (made) toast(t.group ? `${t.name} is an audio track playing its bus; its tracks are gone${sends} (undo brings them back)` : `${t.name} plays its bounce; its devices are kept, switched off`);
  else if (made === null) toast(`${t.name} has nothing to bounce`);
}
async function bounceNew() {
  const sources = newTrackSources(ui.tracks, { range: ui.range, clips: ui.range ? [] : selected() });
  if (!sources.length) return toast('Select clips or a time selection to bounce');
  const lanes = await bouncing(sources[0].lane, 'Bouncing to a new track', () => bounceToNewTrack(song, sources));
  if (lanes?.length) {
    selectLane(lanes[0]);
    toast(`${lanes.map((l) => ui.tracks[l]?.name).join(', ')}: the original${lanes.length > 1 ? 's are' : ' is'} kept, switched off`);
  }
}
async function pasteBounce() {
  const copied = ui.clipboard ? { ids: ui.clipboard.map((k) => k.id), range: ui.clipboard.range || null } : null;
  if (!copied) return toast('Copy clips first');
  const take = ui.takeSel;
  const made = await bouncing(ui.lane, 'Pasting bounced audio', () => pasteBounced(song, { copied, lane: take ? take.lane : ui.lane, at: take ? take.from : now(), takeGroup: take?.group ?? null }));
  if (made && !take) ui.sel = new Set(made.map((i) => i.id));
  if (made) toast(take ? `${made.name}: a new take` : 'Pasted bounced audio');
}

// Deactivate (Bitwig's, and Live's device switch for a whole track): a track switched off makes
// no sound and costs nothing (the engine skips it whole, its voices let go of); a group takes
// its tracks with it. Its clips, devices and settings stay for when it is switched on.
async function toggleActive(lane = ui.lane) {
  const lanes = ui.lanes.size > 1 && ui.lanes.has(lane) ? [...ui.lanes] : [lane];
  const tracks = lanes.map((l) => ui.tracks[l]).filter(Boolean);
  if (!tracks.length) return;
  const on = !L.isActive(tracks[0]);
  await song.setTracks(on ? 'Activate track' : 'Deactivate track', tracks.map((t) => [t.lane, { active: on }]));
  toast(on ? `${tracks.length > 1 ? `${tracks.length} tracks` : tracks[0].name} switched on` : `${tracks.length > 1 ? `${tracks.length} tracks` : tracks[0].name} switched off: no sound, no cost`);
}

async function toggleInstrument(lane = ui.lane) {
  const t = ui.tracks[lane];
  if (!t) return;
  await song.command(t.instrument ? 'Audio track' : 'Instrument track', { cmd: 'setTrackInstrument', lane, changes: { instrument: t.instrument ? null : L.synthOf(null) } });
}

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
const heads = []; // lane → { vol, pan, t }: knobs that follow automation
// Heads are made as rows at once and filled in (name, buttons, knobs, meter) when they come
// into view: a 500-track song's heads cost what a screenful's do.
const headFill = new Map(); // lane → fills its row in
function fillHeads() {
  if (!headFill.size) return 0;
  const first = Math.max(0, view.lane(view.tracksTop) - 2), last = view.lane(view.height) + 3;
  let n = 0;
  for (let l = first; l <= last; l++) {
    const fill = headFill.get(l);
    if (fill) { headFill.delete(l); fill(); n++; }
  }
  return n;
}
// Each lane's row is kept while what it shows is the same (its kept settings: core/lite.js
// keptOf; its place, group, fold, arm and automation choice): a change to one track of 500
// makes one row again, and the rest stay as they are on the page.
let headRows = new Map(); // lane → { key, els, filled }
const keptIds = new WeakMap();
let keptNext = 1;
const keptId = (t) => { const k = L.keptOf(t); if (!k) return `x${keptNext++}`; if (!keptIds.has(k)) keptIds.set(k, keptNext++); return keptIds.get(k); };
function headKey(t) {
  const depth = L.groupsOf(ui.tracks, t.lane).length;
  const g = ui.takeLanes.find((tl) => tl.lane === t.lane)?.groups[0];
  return [keptId(t), t.lane, t.output, depth, depth ? ui.tracks[t.output].color : '', view.hidden(t.lane), view.takesOf(t.lane), g ? g.takes.map((x) => x.name).join('/') : '',
    ui.armed.has(t.lane), ui.auto, ui.auto ? autoKey(t.lane) : '', t.name, t.color, t.mute, t.solo, t.monitor, !!t.frozen, L.isActive(t), resting(t.lane),
    t.instrument || t.group ? '' : `${JSON.stringify(t.input)}${inputsKey}`].join('|');
}
// The lanes the engine skips (switched off, or inside a group switched off or frozen), worked
// out once per set of tracks.
let restingKept = { tracks: null, set: new Set() };
function resting(lane) {
  if (restingKept.tracks !== ui.tracks) restingKept = { tracks: ui.tracks, set: L.restingLanes(ui.tracks) };
  return restingKept.set.has(lane);
}
function renderHeads() {
  const rows = $('head-rows');
  const next = new Map();
  const list = [];
  headFill.clear();
  meters.length = ui.tracks.length;
  heads.length = ui.tracks.length;
  for (const t of ui.tracks) {
    const key = headKey(t);
    const old = headRows.get(t.lane);
    if (old && old.key === key) {
      next.set(t.lane, old);
      old.els[0].classList.toggle('sel', ui.lanes.has(t.lane) || t.lane === ui.lane);
      if (!old.filled()) headFill.set(t.lane, old.fill);
      list.push(...old.els);
      continue;
    }
    meters[t.lane] = undefined;
    heads[t.lane] = undefined;
    const n = view.takesOf(t.lane);
    // A row never filled in (out of view) and without take lanes holds nothing of its track
    // but its lane: it is kept and set again, so renumbering 500 tracks makes only the rows on
    // screen anew (and the page lays out those alone).
    const bare = old && !old.filled() && old.els.length === 1 && !n;
    const row = bare ? old.els[0] : document.createElement('div');
    row.className = `head${ui.lanes.has(t.lane) || t.lane === ui.lane ? ' sel' : ''}${t.group ? ' group' : ''}`;
    if (bare) { row.style.paddingLeft = ''; row.style.removeProperty('--group'); }
    row.dataset.lane = t.lane;
    // Inside groups: indented, with the group's colour down the left; folded away: no row.
    const depth = L.groupsOf(ui.tracks, t.lane).length;
    if (depth) { row.style.paddingLeft = `${depth * 12}px`; row.style.setProperty('--group', ui.tracks[t.output].color); row.classList.add('in-group'); }
    row.hidden = view.hidden(t.lane);
    row.onpointerdown = (e) => {
      // A plain click on a header picks the track alone: the clips and time selected let go.
      if (!(e.shiftKey || e.ctrlKey || e.metaKey) && e.button === 0) clearSelection();
      selectLane(t.lane, e.shiftKey || e.ctrlKey || e.metaKey);
      tracksUi.dragHead(e, t.lane);
    };
    const els = [row];
    let filled = false;
    const fill = () => { filled = true; fillHead(row, t); };
    headFill.set(t.lane, fill);
    // Its take lanes: a name each; a click selects that whole take (Enter puts it in the comp).
    if (n) {
      const g = ui.takeLanes.find((tl) => tl.lane === t.lane)?.groups[0];
      const box = document.createElement('div');
      box.className = 'take-heads';
      for (let k = 0; k < n; k++) {
        const th = document.createElement('div');
        th.className = 'take-head';
        th.textContent = g?.takes[k]?.name || `Take ${k + 1}`;
        th.title = 'Click to select this take; Enter puts it in the comp, ↑ ↓ pick another';
        th.onpointerdown = (e) => {
          e.stopPropagation();
          selectLane(t.lane);
          if (g?.takes[k]) { ui.sel = new Set(); ui.takeSel = { lane: t.lane, group: g.id, take: k, from: g.origin, to: g.origin + g.length }; }
        };
        box.append(th);
      }
      els.push(box);
    }
    next.set(t.lane, { key, els, fill, filled: () => filled });
    list.push(...els);
  }
  headRows = next;
  // Put on the page only if the rows or their order changed: in place where each row is
  // either where it was or new (an insert or a delete: the rows on screen made again, one more
  // or fewer at the end), otherwise all at once.
  const have = rows.children;
  if (have.length !== list.length || list.some((el, i) => have[i] !== el)) {
    if (list.every((el, i) => el === have[i] || !el.parentNode)) {
      const tail = [];
      list.forEach((el, i) => { if (i >= have.length) tail.push(el); else if (el !== have[i]) rows.replaceChild(el, have[i]); });
      if (tail.length) rows.append(...tail);
      while (have.length > list.length) have[have.length - 1].remove();
    } else rows.replaceChildren(...list);
  }
  fillHeads();
}
// What an audio track records, on its header (gaps-found 7): the interface's input by name
// (Focusrite In 1, In 1+2), to pick another there; or its Audio From (set in the mixer).
function inputMenu(t) {
  const sel = document.createElement('select');
  sel.className = 'rec-in';
  const ins = INS.interfaceInputs(engine);
  const choices = INS.inputChoices(ins);
  const own = t.input?.from == null ? INS.inputKey(L.interfaceInput(t.input)) : 'other';
  if (own === 'other') choices.unshift(['other', INS.recordSourceName(t, ui.tracks, engine, song.returns?.() || [])]);
  else if (!choices.some(([k]) => k === own)) choices.unshift([own, INS.interfaceInputName(t.input, ins)]);
  for (const [k, name] of choices) sel.append(new Option(name, k));
  sel.value = own;
  const missing = own !== 'other' && engine.status?.audio?.inputs && !INS.inputPresent(t.input, ins);
  sel.classList.toggle('missing', !!missing);
  sel.title = own === 'other'
    ? `Records ${choices[0][1]} (Audio From, in the mixer's In/Out). Pick an input to record the audio interface`
    : missing ? 'This input isn’t open on the audio interface: pick another, or the driver again in Audio settings' : 'The audio interface’s input this track records and monitors';
  sel.onpointerdown = (e) => e.stopPropagation();
  sel.onkeydown = (e) => e.stopPropagation();
  sel.onchange = () => {
    const i = INS.parseInputKey(sel.value);
    sel.blur();
    if (i) setInterfaceInput(t.lane, i);
  };
  return sel;
}

function fillHead(row, t) {
  {
    row.innerHTML = '<span class="swatch"></span><span class="name"></span><button class="arm" title="Arm for recording (A)">●</button><button class="mute" title="Mute (M)">M</button><button class="solo" title="Solo (S)">S</button><div class="knobs"><span class="knob vol" title="Volume: drag up or down (Shift: finer), double-click for 0 dB"></span><span class="knob pan" title="Pan: drag left or right, double-click to centre"></span></div><div class="meter"><i></i></div>';
    const vol = row.querySelector('.vol'), pan = row.querySelector('.pan');
    knob(vol, {
      get: () => L.toDb(t.gain), set: (db) => engine.track(t.lane, { ...t, gain: L.fromDb(db) }),
      commit: (db) => song.setTrack('Volume', t.lane, { gain: L.fromDb(db) }),
      min: -70, max: 12, step: 0.25, reset: 0, show: dbText, toParam: L.fromDb,
    });
    knob(pan, {
      get: () => t.pan * 50, set: (p) => engine.track(t.lane, { ...t, pan: p / 50 }),
      commit: (p) => song.setTrack('Pan', t.lane, { pan: Math.round(p) / 50 }),
      min: -50, max: 50, step: 0.5, reset: 0, show: panText, horizontal: true, toParam: (p) => p / 50,
    });
    for (const [el, key, label] of [[vol, 'gain', 'Volume'], [pan, 'pan', 'Pan']]) {
      if (!t.automation[key]) continue;
      // An automated knob shows the envelope's value as it plays; moving it by hand overrides
      // the automation (Live's), until Re-enable Automation.
      el.classList.add('auto');
      el.title = `${label} is automated: moving it overrides the automation (Re-enable Automation plays it again)`;
    }
    heads[t.lane] = { vol, pan, t };
    if (canMonitor(t)) row.querySelector('.knobs').append(monitorSwitch(t.monitor, (m) => setMonitor(t.lane, m)));
    if (!t.instrument && !t.group) row.querySelector('.knobs').append(inputMenu(t));
    vol.dataset.map = `track:${t.lane}:gain`; // MIDI mapping (midimap.js)
    pan.dataset.map = `track:${t.lane}:pan`;
    if (ui.auto) {
      const pick = document.createElement('select');
      pick.className = 'auto-param';
      pick.title = 'The parameter this lane\'s automation shows';
      // The mixer's own first, then each device in the chain (and any automated device that has
      // since left the chain, so its envelope can still be found).
      const groups = [['Mixer', L.AUTOMATABLE.filter((a) => !a.device)]];
      for (const d of L.flatDevices(t.devices)) {
        const list = L.deviceParams(d).map((p) => L.devKey(d.id, p.field)).map((key) => ({ key, name: L.autoName(t, key) }));
        if (list.length) groups.push([L.deviceName(d), list]);
      }
      // Automated devices that have since left the chain, so their envelopes can still be found.
      const gone = Object.keys(t.automation).filter((k) => L.devOfKey(k) && !L.findDevice(t.devices, L.devOfKey(k).id));
      if (gone.length) groups.push(['Removed devices', gone.map((key) => ({ key, name: L.autoName(t, key) }))]);
      // Plug-in parameters that are automated, or picked from a knob (right-click).
      const plugKeys = [...new Set([...Object.keys(t.automation), autoKey(t.lane)])].filter((k) => L.plugOfKey(k));
      if (plugKeys.length) groups.push(['Plug-ins', plugKeys.map((k) => ({ key: k, name: L.autoName(t, k) }))]);
      for (const [label, list] of groups) {
        const og = document.createElement('optgroup');
        og.label = label;
        for (const a of list) og.append(new Option(`${a.name}${t.automation[a.key] ? ' •' : ''}`, a.key));
        pick.append(og);
      }
      pick.value = autoKey(t.lane);
      pick.onpointerdown = (e) => e.stopPropagation();
      pick.onchange = () => { ui.autoKeys.set(t.lane, pick.value); timeline.dirty = true; renderHeads(); pick.blur(); };
      row.append(pick);
    }
    row.querySelector('.swatch').style.background = t.color;
    const name = row.querySelector('.name');
    name.textContent = t.name;
    if (t.instrument) {
      const k = document.createElement('span');
      k.className = 'kind';
      const vst = t.plugins.find((p) => p.slot === -1);
      k.textContent = !vst && t.instrumentKind === 'drums' ? '▦' : '♪';
      k.title = `Instrument track: ${vst ? vst.name : { sampler: 'the Sampler', drums: 'the Drum Rack' }[t.instrumentKind] || 'the built-in synth'}`;
      name.append(k);
    }
    if (t.frozen) {
      // Frozen: its recording plays; its instrument and devices are bypassed (Live's ice blue).
      row.classList.add('frozen');
      const f = document.createElement('button');
      f.className = 'frozen-tag';
      f.textContent = '❄';
      f.title = 'Frozen: its clips, instrument and devices play as a recording. Click to unfreeze.';
      f.onpointerdown = (e) => e.stopPropagation();
      f.onclick = (e) => { e.stopPropagation(); unfreeze(t.lane); };
      name.append(f);
    }
    // Switched off (or resting with its group): dimmed, with the switch at hand.
    row.classList.toggle('inactive', resting(t.lane));
    if (!L.isActive(t)) {
      const off = document.createElement('button');
      off.className = 'inactive-tag';
      off.textContent = '⏻';
      off.title = 'Switched off: it makes no sound and costs nothing. Click to switch it on.';
      off.onpointerdown = (e) => e.stopPropagation();
      off.onclick = (e) => { e.stopPropagation(); toggleActive(t.lane); };
      name.append(off);
    }
    if (t.group) {
      const fold = document.createElement('button');
      fold.className = 'fold';
      fold.textContent = t.folded ? '▸' : '▾';
      fold.title = t.folded ? 'Show the group\'s tracks' : 'Fold the group\'s tracks away';
      fold.onpointerdown = (e) => e.stopPropagation();
      fold.onclick = (e) => { e.stopPropagation(); song.setTrack(t.folded ? 'Unfold group' : 'Fold group', t.lane, { folded: !t.folded }); };
      name.prepend(fold);
    }
    name.title = 'Double-click to rename';
    name.ondblclick = () => rename(t, name);
    const [arm, mute, solo] = row.querySelectorAll('button:not(.fold):not(.frozen-tag):not(.inactive-tag)');
    if (t.group) arm.style.visibility = 'hidden'; // a group records nothing
    else arm.dataset.map = `track:${t.lane}:arm`;
    mute.dataset.map = `track:${t.lane}:mute`;
    solo.dataset.map = `track:${t.lane}:solo`;
    arm.classList.toggle('on', ui.armed.has(t.lane));
    arm.onclick = (e) => { e.stopPropagation(); toggleArm(t.lane); };
    mute.classList.toggle('on', t.mute);
    solo.classList.toggle('on', t.solo);
    mute.onclick = (e) => { e.stopPropagation(); toggle(t.lane, 'mute'); };
    solo.onclick = (e) => { e.stopPropagation(); toggle(t.lane, 'solo'); };
    meters[t.lane] = row.querySelector('.meter i');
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
    if (keep && input.value.trim() !== t.name) song.setTrack('Rename track', t.lane, { name: input.value });
    else { headRows.delete(t.lane); renderHeads(); } // the row the field was in, made again
  };
  input.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') done(true); if (e.key === 'Escape') done(false); };
  input.onblur = () => done(true);
}

function toggle(lane, key) {
  const t = ui.tracks[lane];
  if (t) song.setTrack(key === 'mute' ? 'Mute' : 'Solo', lane, { [key]: !t[key] });
}

// Selects a track; with `add` (Shift or Ctrl) adds it to the tracks selected, or takes it out.
function selectLane(lane, add = false) {
  ui.master = false;
  ui.ret = null;
  document.body.classList.remove('master-shown');
  lane = Math.max(0, Math.min(ui.tracks.length - 1, lane));
  if (add && ui.lanes.has(lane) && ui.lanes.size > 1) {
    ui.lanes.delete(lane);
    if (ui.lane === lane) ui.lane = [...ui.lanes][0];
  } else {
    if (!add) ui.lanes.clear();
    ui.lanes.add(lane);
    ui.lane = lane;
  }
  for (const row of $('head-rows').querySelectorAll('.head')) row.classList.toggle('sel', ui.lanes.has(Number(row.dataset.lane)));
}

// Inserting, moving (and dragging heads) and deleting tracks (tracks-ui.js).
const tracksUi = createTracks({
  ui, song, toast: (t) => toast(t), selectLane: (l, add) => selectLane(l, add), disarmAll: () => disarmAll(), rows: $('head-rows'),
  // The lane a drop at clientY lands before: the first shown head whose middle is below it.
  laneAtY: (y) => {
    for (const row of $('head-rows').querySelectorAll('.head:not([hidden])')) {
      const r = row.getBoundingClientRect();
      if (y < r.top + r.height / 2) return Number(row.dataset.lane);
    }
    return ui.tracks.length;
  },
});

// Ctrl+G: the selected tracks into a new group; Ctrl+Shift+G takes the selected group away.
async function groupSelected() {
  const lanes = ui.lanes.size ? [...ui.lanes] : [ui.lane];
  const made = await song.command('Group tracks', { cmd: 'groupTracks', lanes });
  if (made == null) { toast('No room for another track'); return; }
  // Lanes below the group moved down one: disarm (the engine's inputs are per lane) and keep
  // each lane's automation choice with its track.
  disarmAll();
  const shift = (l) => (l >= made ? l + 1 : l);
  for (const [l, k] of [...ui.autoKeys]) { ui.autoKeys.delete(l); ui.autoKeys.set(shift(l), k); }
  selectLane(made);
  toast(`Grouped ${lanes.length} track${lanes.length === 1 ? '' : 's'} (Ctrl+Shift+G to ungroup)`);
}
async function ungroupSelected() {
  const lane = ui.lane;
  if (!ui.tracks[lane]?.group) { toast('Select a group track to ungroup'); return; }
  await song.command('Ungroup', { cmd: 'ungroup', lane });
  disarmAll();
  const shift = (l) => (l > lane ? l - 1 : l);
  for (const [l, k] of [...ui.autoKeys]) { ui.autoKeys.delete(l); if (l !== lane) ui.autoKeys.set(shift(l), k); }
  selectLane(Math.min(lane, ui.tracks.length - 1));
}

function toggleDevices() {
  document.body.classList.toggle('no-devices');
}

function toggleFx(part, label) {
  const t = ui.tracks[ui.lane];
  if (t) song.setTrack(label, t.lane, { [part]: { on: !t[part].on } });
}

// ---- Master volume and chain ----

// The device panel shows the master chain in place of the selected track's (Ctrl+M).
function showMaster(on = !ui.master) {
  ui.master = on;
  if (on) ui.ret = null;
  document.body.classList.toggle('master-shown', on);
  if (on && document.body.classList.contains('no-devices')) toggleDevices();
}
$('master').onclick = () => showMaster(true);

// ---- Return tracks ----

// Shows a return track's chain in the device panel.
function selectReturn(i) {
  // A return picked: the arrangement's clips let go (Delete would have removed them).
  if (ui.ret !== i) { ui.sel = new Set(); ui.range = null; }
  ui.master = false;
  document.body.classList.remove('master-shown');
  ui.ret = i;
  if (document.body.classList.contains('no-devices')) toggleDevices();
}
async function addReturn(kind = 'reverb') {
  const made = await song.addReturn(kind);
  if (made == null) { toast(`${L.MAX_RETURNS} return tracks is the most`); return; }
  selectReturn(made);
  toast(`Return ${L.RETURN_KEYS[made]} added: turn up its send on a track`);
}
async function toggleReturns(hidden = !L.returnsHidden(song.room)) {
  if (!song.room) return;
  if (hidden && ui.ret != null) { ui.ret = null; devices?.render?.(); }
  await song.command(hidden ? 'Hide return tracks' : 'Show return tracks', { cmd: 'setReturnsHidden', hidden });
  const n = L.returnsOf(song.room).length;
  toast(hidden ? `Return tracks hidden (${n}): they still play. Ctrl+Alt+Shift+H shows them` : 'Return tracks shown');
}
function toggleMixer() {
  mixer.setOpen(!mixer.open);
  $('mixer-btn').classList.toggle('on', mixer.open);
}
$('master').title = 'The master chain: EQ, glue compressor, limiter and loudness (Ctrl+M)';

knob($('master-vol'), {
  get: () => L.toDb(L.masterOf(song.room).gain), set: (db) => engine.master(L.fromDb(db)),
  commit: (db) => song.setMaster('Master volume', { gain: L.fromDb(db) }),
  min: -70, max: 12, step: 0.25, reset: 0, show: dbText,
});

// ---- Bin ----

let barLayout = null; // layout.js: the top bar that fits, and whether the Bin shows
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
  barLayout?.bin(list.children.length);
  if (!list.children.length) list.innerHTML = '<li style="cursor:default;color:#5b6070">Empty</li>';
}

// ---- Frame loop ----

// What the timeline shows, as a string: while it stays the same (nothing playing, nothing
// dragged, nothing changed) the frame skips drawing, so an idle page costs next to nothing and
// leaves the main thread to MIDI and the engine's messages.
let drawn = '';
const setText = (el, text) => { if (el.textContent !== text) el.textContent = text; };
const setTransform = (el, t) => { if (el.style.transform !== t) el.style.transform = t; };
function timelineKey(pos, tempo, loop, sections) {
  return [
    // The position only matters while a take grows behind it; the playhead is its own layer.
    view.scrollX, view.scrollY, view.pps, view.width, view.height, devicePixelRatio, ui.recording ? pos : 0,
    JSON.stringify(tempo), ui.gridPx, ui.lane, ui.recording, ui.auto, ui.tempoLane, ui.tempoSel, ui.tempoHot,
    ui.warpSel ? `${ui.warpSel.clip}:${ui.warpSel.i}` : '', ui.warpHot ? `${ui.warpHot.clip}:${ui.warpHot.i}` : '',
    ui.autoHot?.lane, ui.autoHot?.point, autokeys.stamp(), [...ui.sel].join(), [...ui.armed].join(),
    loop.on, loop.start, loop.end, !!loop.punchIn, !!loop.punchOut, ui.range ? `${ui.range.start}-${ui.range.end}:${[...ui.range.lanes].join()}` : '', sections.map((m) => `${m.id}@${m.t}:${m.name}`).join(),
    ui.takeSel ? JSON.stringify(ui.takeSel) : '', [...song.rendering].join(),
  ].join('|');
}
let lastClips = null, lastTracks = null;

// Where clips crossfade, for the timeline: [{ lane, from, to }].
let xfCache = null;
function crossfadeRegions(clips) {
  if (xfCache?.clips === clips) return xfCache.regions;
  const regions = [];
  if (clips.some((c) => c.xfade > 0)) {
    for (const [id, e] of A.crossfaded(clips)) {
      const c = clips.find((k) => k.id === id);
      if (e.powerIn) regions.push({ lane: c.lane, from: e.at, to: e.at + e.fadeIn, id });
    }
  }
  xfCache = { clips, regions };
  return regions;
}

// The top bar's CPU meter (cpumeter.js).
const cpuTop = cpuMeter($('cpu'));
function frame() {
  const pos = engine.position() / RATE;
  if (ui.playing && !ui.drag) view.follow(pos);
  const d = ui.drag;
  const tempo = d?.kind === 'tempo' && d.moved ? d.tempo : song.tempo();
  const loop = song.loop();
  const sections = L.sectionsOf(song.room);
  const key = timelineKey(pos, tempo, loop, sections);
  const changed = d || timeline.dirty || key !== drawn || ui.clips !== lastClips || ui.tracks !== lastTracks;
  timeline.dirty = false;
  drawn = key;
  lastClips = ui.clips;
  lastTracks = ui.tracks;
  if (changed) timeline.draw({
    view, tempo, tracks: ui.tracks, clips: d?.preview ? d.preview(ui.clips) : ui.clips,
    selected: ui.sel, moving: d?.moved && d.kind === 'move' ? d.ids : null, selectedLane: ui.lane,
    playhead: pos, gridPx: ui.gridPx, audible: (lane) => L.audible(ui.tracks, lane),
    armed: ui.armed, recording: ui.recording, loop: d?.kind === 'loop' ? d.loop : loop,
    box: d?.kind === 'box' && d.moved ? d.box : null,
    range: ui.range,
    crossfades: crossfadeRegions(d?.preview ? d.preview(ui.clips) : ui.clips),
    takes: ui.takeLanes, takeSel: ui.takeSel,
    tempoLane: ui.tempoLane ? { points: L.tempoPoints({ tempo }), sel: ui.tempoSel, hot: ui.tempoHot } : null,
    warp: { hits: (c) => song.hitsNow(c.media), sel: ui.warpSel, hot: ui.warpHot, hitPps: HIT_PPS },
    rendering: song.rendering,
    sections: d?.kind === 'section' && d.moved ? sections.map((m) => (m.id === d.id ? { ...m, t: d.t } : m)).sort((a, b) => a.t - b.t) : sections,
    auto: ui.auto ? {
      key: autoKey,
      points: (t) => (d?.kind === 'auto' && d.lane === t.lane ? d.points : autokeys.pending(t.lane) || autorec.preview(t.lane, autoKey(t.lane)) || t.automation[autoKey(t.lane)] || []),
      focus: autokeys.shown(),
      hot: d?.kind === 'auto' && d.hot != null ? { lane: d.lane, point: d.hot } : ui.autoHot,
      overridden: (lane) => autorec.overridden(lane, autoKey(lane)),
    } : null,
  });
  // Heads scrolled into view are filled in, greyed where overridden and marked where mapped.
  if (fillHeads()) { showAutoState(); midimap?.decorate(); }
  // Knobs follow their automation.
  for (const h of heads) {
    if (!h) continue;
    const g = autorec.overridden(h.t.lane, 'gain') ? null : L.valueAt(h.t.automation.gain, pos);
    const p = autorec.overridden(h.t.lane, 'pan') ? null : L.valueAt(h.t.automation.pan, pos);
    if (g != null) setText(h.vol, dbText(Math.max(-70, L.toDb(g))));
    if (p != null) setText(h.pan, panText(p * 50));
  }
  $('stage').classList.toggle('counting', engine.status.counting > 0);
  const px = Math.round(view.x(pos));
  const ph = $('playhead');
  setTransform(ph, `translateX(${px}px)`);
  const showPh = px >= -2 && px <= view.width + 2;
  if (ph.hidden === showPh) ph.hidden = !showPh;
  setText($('barbeat'), barBeat(pos, tempo));
  setText($('clock'), clock(pos));
  setTransform($('head-rows'), `translateY(${-view.scrollY}px)`);
  const s = engine.status;
  for (let i = 0; i < meters.length; i++) if (meters[i]) setTransform(meters[i], `scaleX(${Math.min(1, (s.peaks[i] || 0) * 1.4)})`);
  devices.meter(s);
  returnRows.frame(s);
  retLanes.draw(pos);
  mixer.frame(s, pos);
  ui.playhead = pos;
  if (roll.id && ui.playing) roll.tick();
  setTransform($('master').firstChild, `scaleX(${Math.min(1, Math.max(s.master[0], s.master[1]))})`);
  cpuTop(s);
  session.frame();
  autorec.tick();
  gridCtl.refresh();
  sync.frame();
  if (engine.native) {
    const lb = $('link-btn');
    lb.hidden = false;
    const peers = engine.status.sync?.link?.peers || 0;
    const text = sync.state.link ? `Link ${peers}` : 'Link';
    if (lb.textContent !== text) lb.textContent = text;
  }
  nextFrame();
}
// One frame asked for at a time (a panel's window runs frame() too while this one is hidden).
let frameAsked = false;
function nextFrame() {
  if (frameAsked) return;
  frameAsked = true;
  requestAnimationFrame(() => { frameAsked = false; frame(); });
}
nextFrame();
// Animation frames stop while the page is hidden (a minimised window, another tab). Follow
// actions, Repeat and scene tempos run in the engine's clock and the session follows its status;
// this keeps slot recordings landing and the rest of the page in step meanwhile.
setInterval(() => { if (document.hidden) session.frame(); }, 250);

// ---- Pointer ----

const ink = $('ink');
// What the Info View says about the timeline under the mouse.
info.provide(ink, (e) => {
  const r = ink.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
  if (y < LOOP_H && loopShown(song.loop())) return 'Loop brace: drag to set the loop, click it to turn it off; right-click for Start loop here, Punch-In and more';
  if (y < LOOP_H) return 'Loop strip (the loop is off): drag to set a loop, click to move the playhead; right-click to start a loop here, Ctrl+L turns it on';
  if (y >= SECTION_Y && y < RULER_H) return 'Sections: click one to jump there, drag its mark to move it, double-click to add or rename one; right-click to add, rename or delete';
  if (y < RULER_H) return 'Ruler: click or drag to move the playhead';
  if (inTempoLane(y)) return 'Tempo lane: double-click for a tempo change, drag one up and down, double-click it (or Alt+R) to ramp to the next';
  const lane = view.lane(y);
  if (ui.auto && autoLane(x, y) != null) return `Automation lane (${L.autoName(ui.tracks[lane], autoKey(lane))}): click to add a point, drag to move it (Shift: only its value), Alt-drag a line to curve it, double-click a point to delete it; B draws steps`;
  const g = grab(ui.clips, view, x, y);
  if (g) {
    const c = g.clip;
    const part = { start: 'drag to trim its start', end: 'drag to trim its end', fadeIn: 'drag to fade it in', fadeOut: 'drag to fade it out' }[g.part];
    return `${c.midi ? 'MIDI clip' : 'Audio clip'} ${c.name}: ${part || `drag to move it (Alt: a copy), ${c.midi ? 'double-click to edit its notes' : 'double-click the waveform for a warp marker'}; Alt+E its envelopes`}`;
  }
  const t = ui.tracks[lane];
  return t ? `${t.name}: drag across it for a time selection${t.instrument ? ', double-click for a new MIDI clip' : '; drop audio files here'}` : null;
});
info.provide($('returns'), (e) => (e.target.closest?.('canvas.ret-auto') ? `Automation lane (${e.target.closest('.ret-row')?.querySelector('.name')?.textContent || 'Master'}): click to add a point, drag to move, Alt-drag to curve, double-click to delete; drag in its top strip for a time selection (Insert Shape)` : null));
const local = (e) => { const r = ink.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
const snapped = (t, e) => (e?.altKey || !ui.snap ? Math.max(0, t) : snap(t, song.tempo(), view.pps, ui.gridPx));
const laneAt = (y) => Math.max(0, Math.min(L.MAX_TRACKS - 1, view.lane(y)));
const CURSORS = { start: 'ew-resize', end: 'ew-resize', fadeIn: 'col-resize', fadeOut: 'col-resize', body: 'grab' };

// The clip whose crossfade a fade handle of `c` drags: c itself at its start when a clip meets
// it there, or at its end the clip it meets; null when nothing meets it there.
function xfadeTarget(c, part) {
  if (c.midi) return null;
  const n = A.crossfadeNeighbours(ui.clips);
  if (part === 'fadeIn') return n.has(c.id) ? c : null;
  return ui.clips.find((k) => n.get(k.id)?.id === c.id && Math.abs(k.at - (c.at + c.len)) < 0.0015 + (k.xfade || 0)) || null;
}

// Each drag kind: how it previews (clips as they'd look) and what it changes on release.
function startDrag(kind, c, x, y, e) {
  const t0 = view.time(x);
  const d = { kind, x0: x, y0: y, moved: false, t: t0 };
  if (kind === 'move') {
    // Alt-drag copies, as in Ableton (Ctrl is taken by the browser on some systems).
    d.copy = e.altKey && e.shiftKey;
    d.ids = new Set(ui.sel);
    d.anchor = c;
    d.dt = 0;
    d.dl = 0;
    d.preview = (clips) => clips.map((k) => (d.ids.has(k.id) ? { ...k, at: Math.max(0, k.at + d.dt), lane: Math.max(0, Math.min(L.MAX_TRACKS - 1, k.lane + d.dl)) } : k));
    d.update = (x2, y2, ev) => {
      d.dt = snapped(c.at + (view.time(x2) - t0), ev) - c.at;
      d.dl = laneAt(y2) - c.lane;
    };
    d.finish = () => {
      if (!d.dt && !d.dl) return selectLane(c.lane);
      const moved = ui.clips.filter((k) => d.ids.has(k.id));
      // Lock Envelopes off (Live's default): the automation under the clips goes with them.
      const autoMoves = ui.lockEnvelopes ? [] : A.movedAutomation(ui.tracks, moved.map((k) => ({ lane: k.lane, at: k.at, len: k.len })), d.dt, d.dl);
      const moves = moved.map((k) => ({ cmd: 'moveClip', id: k.id, at: k.at + d.dt, lane: k.lane + d.dl }));
      song.writeAutomation(d.ids.size > 1 ? 'Move clips' : 'Move clip', autoMoves, moves);
      selectLane(c.lane + d.dl);
    };
  } else if ((kind === 'fadeIn' || kind === 'fadeOut') && xfadeTarget(c, kind)) {
    // Where two audio clips meet, a fade handle drags their crossfade (both sides at once),
    // centred on the edit, as Ableton's arrangement crossfades.
    const b = xfadeTarget(c, kind);
    const most = A.maxCrossfade(ui.clips, b);
    d.value = null;
    d.preview = (clips) => clips.map((k) => (k.id === b.id && d.value != null ? { ...k, xfade: d.value } : k));
    d.update = (x2) => { d.value = Math.max(0, Math.min(most, 2 * Math.abs(view.time(x2) - b.at))); };
    d.finish = () => { if (d.value != null) command('Crossfade', { cmd: 'setCrossfade', id: b.id, seconds: d.value }); };
  } else if (kind === 'start' || kind === 'end' || kind === 'fadeIn' || kind === 'fadeOut') {
    d.clip = c;
    d.value = null;
    d.preview = (clips) => clips.map((k) => (k.id === c.id && d.value != null ? shape(k, kind, d.value) : k));
    d.update = (x2, _y, ev) => { d.value = kind.startsWith('fade') ? view.time(x2) : snapped(view.time(x2), ev); };
    d.finish = () => {
      if (d.value == null) return;
      if (kind === 'start' || kind === 'end') command('Trim clip', { cmd: 'resizeClip', id: c.id, edge: kind, t: d.value });
      else {
        const k = shape(c, kind, d.value);
        command('Fade', { cmd: 'fadeClip', id: c.id, fadeIn: k.fadeIn, fadeOut: k.fadeOut });
      }
    };
  } else if (kind === 'box') {
    d.base = e.shiftKey ? new Set(ui.sel) : new Set();
    d.box = { x0: x, y0: y, x1: x, y1: y };
    d.update = (x2, y2, ev) => {
      d.box.x1 = x2;
      d.box.y1 = y2;
      ui.sel = new Set([...d.base, ...boxed(ui.clips, view, d.box.x0, d.box.y0, x2, y2).map((k) => k.id)]);
      // The time selection it makes (Ableton's): the range across, on the tracks it covers.
      const a = snapped(view.time(Math.min(d.box.x0, x2)), ev), b = snapped(view.time(Math.max(d.box.x0, x2)), ev);
      const l0 = laneAt(Math.min(d.box.y0, y2)), l1 = laneAt(Math.max(d.box.y0, y2));
      ui.range = b > a ? { start: a, end: b, lanes: new Set(Array.from({ length: l1 - l0 + 1 }, (_, i) => l0 + i)) } : null;
    };
    d.finish = () => {};
    d.click = () => {
      // A plain click on empty space: deselect, pick the track, move the playhead there.
      ui.range = null;
      ui.sel = d.base;
      if (view.lane(y) < ui.tracks.length) selectLane(view.lane(y));
      seek(snapped(t0, e));
    };
  } else if (kind === 'loop') {
    const a = snapped(t0, e);
    d.loop = { start: a, end: a, on: true };
    d.update = (x2, _y, ev) => {
      const b = snapped(view.time(x2), ev);
      d.loop = { start: Math.min(a, b), end: Math.max(a, b), on: true };
    };
    d.finish = () => { if (d.loop.end > d.loop.start) command('Set loop', { cmd: 'setLoop', changes: d.loop }); };
    d.click = () => {
      // A click inside the brace switches the loop on or off; with no brace shown (the loop off
      // and no punch on) it isn't clickable: the click moves the playhead, as the ruler's.
      const l = song.loop();
      if (!loopShown(l)) return seek(a);
      if (l.end > l.start && t0 >= l.start && t0 <= l.end) toggleLoop();
    };
  }
  ui.drag = d;
}

// ---- Sections (Flowstate's markers) ----

// The section whose band holds x, or null (before the first).
function sectionAt(x) {
  const t = view.time(x);
  return L.sectionsOf(song.room).filter((m) => m.t <= t).pop() || null;
}
// The section whose mark is under x (within a few pixels), or null.
const sectionMark = (x) => L.sectionsOf(song.room).find((m) => Math.abs(view.x(m.t) - x) <= 5) || null;

// A press on the sections strip: drag a mark, or jump to the section's start.
function startSection(x, y, e) {
  const mark = sectionMark(x);
  const d = { kind: 'section', x0: x, y0: y, moved: false, id: mark?.id, t: mark?.t };
  d.update = (x2, _y, ev) => { if (mark) d.t = snapped(view.time(x2), ev); };
  d.finish = () => { if (mark && d.t !== mark.t) command('Move section', { cmd: 'moveSection', id: mark.id, t: d.t }); };
  d.click = () => { const m = mark || sectionAt(x); if (m) seek(m.t); };
  ui.drag = d;
}

async function addSection(t) {
  const made = await command('Add section', { cmd: 'addSection', t, name: 'Section' });
  if (made) renameSection(made);
}

// Renames a section in place; an empty name removes it.
function renameSection(m) {
  const input = document.createElement('input');
  input.className = 'section-name';
  input.value = m.name;
  input.style.left = `${Math.max(0, view.x(m.t)) + 2}px`;
  input.style.top = `${SECTION_Y + 1}px`;
  input.style.height = `${RULER_H - SECTION_Y - 2}px`;
  $('stage').append(input);
  input.focus();
  input.select();
  const done = (keep) => {
    input.onblur = null;
    input.remove();
    if (keep && input.value !== m.name) command(input.value.trim() ? 'Rename section' : 'Delete section', { cmd: 'renameSection', id: m.id, name: input.value });
  };
  input.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') done(true); if (e.key === 'Escape') done(false); };
  input.onblur = () => done(true);
}

// ---- The ruler's right-click menus (barmenus.js): the loop bar and the sections strip ----

// The selection's span: the time selection, else the selected clips'.
function selectionSpan() {
  if (ui.range && ui.range.end > ui.range.start) return { start: ui.range.start, end: ui.range.end };
  const cs = selected();
  return cs.length ? { start: Math.min(...cs.map((c) => c.at)), end: Math.max(...cs.map((c) => c.at + c.len)) } : null;
}
async function runLoopItem(id, at) {
  const loop = song.loop();
  const len = 4 * L.barLength(L.tempoMapOf(song.room), Math.max(0, at));
  const changes = loopChange(id, { at, playhead: now(), loop, sel: selectionSpan(), len });
  if (!changes) return id === 'loop-toggle' ? toggleLoop() : undefined;
  if (id === 'punch-in' || id === 'punch-out') return togglePunch(id === 'punch-in' ? 'punchIn' : 'punchOut');
  const label = { 'start-here': 'Start loop here', 'start-playhead': 'Start loop at the playhead', 'end-here': 'End loop here', 'end-playhead': 'End loop at the playhead', 'loop-selection': 'Loop the selection' }[id] || (changes.on ? 'Loop on' : 'Loop off');
  await command(label, { cmd: 'setLoop', changes });
}
function rulerMenu(e, x, y) {
  const at = snapped(view.time(x), e);
  if (y >= SECTION_Y) {
    const near = sectionAt(x);
    const mark = sectionMark(x) || (near && x - view.x(near.t) < 90 ? near : null);
    const list = L.sectionsOf(song.room);
    const next = mark ? list.find((m) => m.t > mark.t)?.t ?? null : null;
    return popMenu(e, markerMenuItems({ mark, next }), (id) => {
      if (id === 'add-here') return addSection(at);
      if (id === 'add-playhead') return addSection(now());
      if (id === 'rename') return renameSection(mark);
      if (id === 'delete') return command('Delete section', { cmd: 'renameSection', id: mark.id, name: '' });
      if (id === 'loop-section') {
        const end = next ?? Math.max(L.endOf(ui.clips), mark.t + 4 * L.barLength(L.tempoMapOf(song.room), mark.t));
        return command('Loop this section', { cmd: 'setLoop', changes: { start: mark.t, end, on: true } });
      }
    }, 'marker-menu');
  }
  return popMenu(e, loopMenuItems({ at, playhead: now(), loop: song.loop(), sel: selectionSpan() }), (id) => runLoopItem(id, at), 'loop-menu');
}

// ---- Loop settings (the ▾ by the loop button): Loop, Punch-In and Punch-Out as toggles ----

function showLoopPop(loop = song.loop()) {
  const has = loop.end > loop.start;
  $('loop-on').checked = !!loop.on;
  $('punch-in').checked = !!loop.punchIn;
  $('punch-out').checked = !!loop.punchOut;
  $('punch-in').disabled = $('punch-out').disabled = !has;
  // The loop button says when a punch locator is on (its toggles live in this popover).
  $('loop-more').classList.toggle('punch-on', !!(loop.punchIn || loop.punchOut));
  $('loop-range').textContent = has ? `${barBeat(loop.start, song.tempo())} to ${barBeat(loop.end, song.tempo())}` : 'No loop yet: drag in the ruler\'s top strip, or right-click it';
}
function setLoopPop(on = $('loop-pop').hidden) {
  const pop = $('loop-pop');
  if (on) {
    showLoopPop();
    const r = $('loop').getBoundingClientRect();
    pop.style.left = `${Math.max(4, r.left)}px`;
    pop.style.top = `${r.bottom + 6}px`;
  }
  pop.hidden = !on;
  $('loop-more').setAttribute('aria-expanded', String(on));
  $('loop-more').classList.toggle('on', on);
}
$('loop-more').onclick = (e) => { e.stopPropagation(); setLoopPop(); };
for (const [id, run] of [['loop-on', () => commands.run('loop')], ['punch-in', () => commands.run('punchin')], ['punch-out', () => commands.run('punchout')]]) {
  // A toggle gives the keys back at once (a checkbox with focus would take Space from Play).
  $(id).onchange = (e) => { e.target.checked = !e.target.checked; run(); e.target.blur(); };
}
window.addEventListener('pointerdown', (e) => { if (!$('loop-pop').hidden && !e.target.closest('#loop-pop, #loop-more')) setLoopPop(false); }, true);
$('loop-pop').addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); setLoopPop(false); } });

// ---- The tempo lane: tempo changes (steps and ramps) and time signatures ----

const HIT_PPS = 120; // transients show from this zoom (pixels a second) on
const inTempoLane = (y) => ui.tempoLane && y >= RULER_H && y < RULER_H + TEMPO_H;
function setTempoLane(on) {
  ui.tempoLane = on;
  view.head = on ? TEMPO_H : 0;
  document.querySelector('.heads-top').style.height = `${RULER_H + view.head}px`;
  document.querySelector('.heads-top').classList.toggle('tempo', on);
  $('head-rows').style.top = `${RULER_H + view.head}px`;
  if (!on) ui.tempoSel = null;
  timeline.dirty = true;
}
// The tempo change under (x, y) in the lane (its index), or null.
function tempoPointAt(x, y, pts = L.tempoPoints(song.room)) {
  const r = tempoRange(pts);
  let best = null, bd = 8;
  pts.forEach((p, i) => { const dd = Math.hypot(view.x(p.t) - x, tempoY(p.bpm, r) - y); if (dd < bd) { bd = dd; best = i; } });
  return best;
}
const round16 = (b) => Math.round(b * 16) / 16;
const clampBpm = (v) => Math.max(20, Math.min(999, v));
// A press in the tempo lane: drag a change (up and down its tempo, along its beat), or move
// the playhead.
function startTempo(x, y, e) {
  ui.warpSel = null;
  const tempo = song.tempo();
  const pts = L.tempoPoints({ tempo });
  const i = tempoPointAt(x, y, pts);
  ui.tempoSel = i;
  if (i == null) {
    ui.drag = { kind: 'tempo-click', x0: x, y0: y, moved: false, update: () => {}, finish: () => {}, click: () => seek(snapped(view.time(x), e)) };
    return;
  }
  const r = tempoRange(pts);
  const tm = L.tempoMap(tempo);
  const p = pts[i];
  const lo = i > 1 ? pts[i - 1].b + 1 / 16 : 1 / 16, hi = i + 1 < pts.length ? pts[i + 1].b - 1 / 16 : Infinity;
  const d = { kind: 'tempo', x0: x, y0: y, moved: false, i, b: p.b, bpm: p.bpm, tempo };
  d.update = (x2, y2, ev) => {
    const fine = ev.shiftKey ? 10 : 1;
    d.bpm = clampBpm(Math.round(tempoAtY(y2, r) * fine) / fine);
    if (i > 0) d.b = Math.min(hi, Math.max(lo, round16(L.beatAt(tm, snapped(view.time(x2), ev)))));
    const t = structuredClone(tempo);
    if (i === 0) t.bpm = d.bpm;
    else t.points[i - 1] = { ...t.points[i - 1], b: d.b, bpm: d.bpm };
    d.tempo = L.tempoOf({ tempo: t });
  };
  d.finish = () => command('Move tempo change', { cmd: 'moveTempoPoint', i, b: i > 0 ? d.b : undefined, bpm: d.bpm });
  ui.drag = d;
}
// A double-click in the tempo lane: on a change, it ramps to the next (or steps again); on the
// time signatures' row, a time signature for that bar; elsewhere, a new change there.
function tempoDouble(x, y, e) {
  const pts = L.tempoPoints(song.room);
  const i = tempoPointAt(x, y, pts);
  if (i != null) {
    if (i + 1 >= pts.length) return toast('The last tempo stays: add a change after it to ramp to');
    return command(pts[i].ramp ? 'Tempo step' : 'Tempo ramp', { cmd: 'setTempoRamp', i, ramp: !pts[i].ramp });
  }
  const tm = L.tempoMapOf(song.room);
  const t = snapped(view.time(x), e);
  if (y > RULER_H + TEMPO_H - 16) return editTimeSig(L.barAt(tm, Math.max(0, L.beatAt(tm, t) + 1e-6)).bar);
  const b = round16(Math.max(0, L.beatAt(tm, t)));
  const bpm = clampBpm(Math.round(tempoAtY(y, tempoRange(pts))));
  addTempoChange(b, bpm);
}
async function addTempoChange(b, bpm) {
  await command('Tempo change', { cmd: 'addTempoPoint', b, bpm });
  ui.tempoSel = L.tempoPoints(song.room).findIndex((p) => Math.abs(p.b - b) < 1e-6);
  if (ui.tempoSel < 0) ui.tempoSel = null;
}
// Types a time signature ("7/8", "3/4", or beats a bar in quarters: "5") for bar `bar` (0 is bar
// one); empty removes it.
function editTimeSig(bar) {
  const tm = L.tempoMapOf(song.room);
  const input = document.createElement('input');
  input.className = 'section-name time-sig';
  const was = L.barAt(tm, L.barBeatOf(tm, bar));
  input.value = `${was.num}/${was.unit}`;
  input.title = `Time signature from bar ${bar + 1} (7/8, 3/4…); empty to remove a change`;
  input.style.left = `${Math.max(0, view.x(L.timeAt(tm, L.barBeatOf(tm, bar)))) + 2}px`;
  input.style.top = `${RULER_H + TEMPO_H - 20}px`;
  input.style.height = '18px';
  $('stage').append(input);
  input.focus();
  input.select();
  const done = (keep) => {
    input.onblur = null;
    input.remove();
    if (!keep) return;
    const m = L.parseMeter(input.value);
    if (m) command('Time signature', { cmd: 'setTimeSig', bar: bar + 1, beats: m.beats, unit: m.unit });
    else if (!input.value.trim() && bar > 0) command('Remove time signature', { cmd: 'removeTimeSig', bar: bar + 1 });
    else if (input.value.trim()) toast('A time signature is beats/unit: 7/8, 3/4, 5/16 (1 to 32 over 1, 2, 4, 8 or 16)');
  };
  input.onkeydown = (ev) => { ev.stopPropagation(); if (ev.key === 'Enter') done(true); if (ev.key === 'Escape') done(false); };
  input.onblur = () => done(true);
}

// ---- Warp markers ----

// The warp handle under (x, y): a marker's handle { clip, i } or a transient's tick { clip, s }
// in the strip at the top of an audio clip's waveform, or null.
function warpAt(x, y) {
  const lane = view.lane(y);
  const top = view.y(lane) + 18;
  if (y < top || y > top + WARP_H) return null;
  const c = ui.clips.findLast((k) => !k.midi && k.map && k.lane === lane && x >= view.x(k.at) && x <= view.x(k.at + k.len));
  if (!c) return null;
  const xOf = (src) => view.x(c.at + L.clipOffset(c, src) - c.offset);
  if (c.warp.on) {
    const i = (c.warp.markers || []).findIndex((m) => Math.abs(xOf(m.s) - x) <= 5);
    if (i >= 0) return { clip: c, i };
  }
  if (view.pps < HIT_PPS) return null;
  const hits = song.hitsNow(c.media) || [];
  let best = null, bd = 4;
  for (const s of hits) { const dd = Math.abs(xOf(s) - x); if (dd < bd) { bd = dd; best = s; } }
  return best == null ? null : { clip: c, s: best };
}
// Drags a warp marker (one on a transient is made as the drag starts): the audio between its
// neighbours stretches to where it lands, on the grid.
function startWarp(g, x, y, e) {
  const c = g.clip;
  selectOnly(c.id);
  selectLane(c.lane);
  roll.blur();
  // Worked out by Rust (warpDrag: a marker on a transient, and the clip's first with one on its
  // start, without changing the song), and as the drag moves (warpMove: the clip as letting go
  // there would make it), for the preview.
  const made = g.i == null;
  const drag = song.ask({ ask: 'warpDrag', id: c.id, ...(made ? { s: g.s } : { i: g.i }) });
  if (!drag) return;
  const { i, item: pre } = drag;
  const beat0 = L.clipOf(pre, song.room).beat0;
  const tm = L.tempoMapOf(song.room);
  const lo = drag.lo ?? -Infinity, hi = drag.hi ?? Infinity;
  ui.warpSel = { clip: c.id, i };
  const d = { kind: 'warp', x0: x, y0: y, moved: false, b: drag.b };
  d.update = (x2, _y, ev) => { d.b = Math.min(hi, Math.max(lo, L.beatAt(tm, snapped(view.time(x2), ev)) - beat0)); };
  let shown = null;
  d.preview = (clips) => {
    if (shown?.b !== d.b) shown = { b: d.b, clip: L.clipOf(song.ask({ ask: 'warpMove', item: pre, i, b: d.b }, { fresh: false }), song.room) };
    return clips.map((k) => (k.id === c.id ? shown.clip || k : k));
  };
  d.finish = () => command(made ? 'Add warp marker' : 'Move warp marker', made ? { cmd: 'addWarpMarker', id: c.id, s: g.s, b: d.b } : { cmd: 'moveWarpMarker', id: c.id, i, b: d.b });
  d.click = () => { if (made) addWarpAt(c, x); };
  ui.drag = d;
}
// A warp marker on clip c at pixel x (on the transient there, if one is within a few pixels).
async function addWarpAt(c, x) {
  const near = view.pps >= HIT_PPS ? warpAt(x, view.y(c.lane) + 20) : null;
  const s = near?.s ?? L.clipSource(c, c.offset + (view.time(x) - c.at));
  if (s <= 0 || s >= c.raw) return;
  const i = await command('Add warp marker', { cmd: 'addWarpMarker', id: c.id, s });
  selectOnly(c.id);
  if (i != null) ui.warpSel = { clip: c.id, i };
}
// The selected audio clip (or the one under the playhead on the selected track).
function warpClip() {
  const t = now();
  return ui.clips.find((c) => !c.midi && ui.sel.has(c.id)) || ui.clips.find((c) => !c.midi && c.lane === ui.lane && t > c.at && t < c.at + c.len) || null;
}
// Moves the selected warp marker by `dir` grid steps (beats at this zoom; Shift: a bar).
function nudgeWarp(dir, e) {
  const c = ui.clips.find((k) => k.id === ui.warpSel.clip);
  const m = c?.warp.markers?.[ui.warpSel.i];
  if (!m) return;
  const tm = L.tempoMapOf(song.room);
  const t = c.at + L.clipOffset(c, m.s) - c.offset;
  const unit = gridUnit(song.tempo(), view.pps, t, ui.gridPx);
  const step = e?.shiftKey ? L.barAt(tm, L.beatAt(tm, t)).beats : unit.beats ?? 1;
  const i = ui.warpSel.i;
  command('Move warp marker', { cmd: 'moveWarpMarker', id: c.id, i, b: m.b + dir * step });
}
function selectWarp(dir) {
  const c = warpClip();
  const ms = c?.warp.markers || [];
  if (!ms.length) return toast('No warp markers on this clip: double-click its waveform, or Alt+I');
  const cur = ui.warpSel?.clip === c.id ? ui.warpSel.i : dir > 0 ? -1 : ms.length;
  ui.warpSel = { clip: c.id, i: Math.max(0, Math.min(ms.length - 1, cur + dir)) };
  selectOnly(c.id);
}

// ---- Automation ----

const autoKey = (lane) => ui.autoKeys.get(lane) || 'gain';
const ownerOfLane = (lane) => (L.isMasterLane(lane) ? L.masterTrack(song.room) : L.isReturnLane(lane) ? L.returnsOf(song.room)[lane - L.RETURN_LANE] : ui.tracks[lane]);
// A device knob's right-click: its automation lane, in automation mode.
window.addEventListener('ripple:show-automation', (e) => {
  const { lane, key } = e.detail;
  // Return tracks and the master show theirs under their rows.
  ui.autoKeys.set(lane, key);
  if (L.isReturnLane(lane) || L.isMasterLane(lane)) {
    if (!ui.auto) toggleAutomation();
    else returnRows.render();
    return;
  }
  timeline.dirty = true;
  if (!ui.auto) toggleAutomation();
  else renderHeads();
});

// In automation mode, the lane whose envelope a press at (x, y) edits, or null: anywhere below
// a clip's header band, and on a point or line even inside it (the band itself moves clips).
function autoLane(x, y) {
  const lane = view.lane(y);
  if (!ui.auto || y < view.tracksTop || lane >= ui.tracks.length || view.takeAt(y)) return null;
  if (y - view.y(lane) >= 18) return lane;
  const key = autoKey(lane);
  return grabAuto(ui.tracks[lane].automation[key] || [], view, lane, key, x, y) ? lane : null;
}

// Live 12's Insert Shape over the time selection, on each selected track's shown envelope
// (in automation mode): its repeating shapes once a beat (or the grid, when finer).
function insertAutoShape(kind) {
  const r = ui.range;
  if (!r || !(r.end > r.start)) return toast('Select a time range first (drag across a lane)');
  const lanes = [...(r.lanes || [ui.lane])].filter((l) => ownerOfLane(l));
  const period = Math.min(60 / L.bpmAt(L.tempoMapOf(song.room), r.start), gridStep(song.tempo(), view.pps, ui.gridPx) * 4);
  song.writeAutomation(`Insert ${SHAPES.find((x) => x.id === kind).name.toLowerCase()}`, lanes.map((lane) => {
    const key = autoKey(lane);
    const t = L.ownerOf(song.world, song.roomId, lane);
    return [lane, key, insertShape(t.automation[key] || [], shapePoints(kind, r.start, r.end, key, { period }), r.start, r.end, key)];
  }));
  if (!ui.auto) toggleAutomation();
}

function toggleAutomation() {
  if (ui.auto) autokeys.blur();
  ui.auto = !ui.auto;
  document.body.classList.toggle('automation', ui.auto);
  renderHeads();
  returnRows.render();
  toast(ui.auto ? 'Automation mode: click a lane to add points, drag to move, double-click to delete (Shift+A to leave)' : 'Automation mode off');
}

// A press on a lane's envelope: drags a point, the line between two, or adds a point there.
function startAuto(lane, x, y, e) {
  selectLane(lane);
  roll.blur();
  const key = autoKey(lane);
  const base = ui.tracks[lane].automation[key] || [];
  const g = grabAuto(base, view, lane, key, x, y);
  // The lane takes the keys (autokeys.js): its insert marker where it was pressed; Alt+click on
  // a breakpoint selects it there, as Live's does.
  if (e.altKey && g?.point != null && !ui.drawMode) { autokeys.pressed(lane, base[g.point][0], g.point); return; }
  autokeys.pressed(lane, g?.point != null ? base[g.point][0] : snapped(view.time(x), e));
  const d = { kind: 'auto', lane, key, x0: x, y0: y, moved: false, points: base };
  if (ui.drawMode && g?.point == null) {
    // Draw mode: a step per grid cell under the pointer, at its value (Alt: off the grid,
    // a point where it is).
    const step = gridStep(song.tempo(), view.pps, ui.gridPx);
    const paint = (x2, y2) => { d.points = paintStep(d.points, Math.max(0, view.time(x2)), step, valueAtY(view, lane, key, y2), key); };
    paint(x, y);
    d.update = (x2, y2) => paint(x2, y2);
    const commitDraw = () => song.writeAutomation('Draw automation', [[lane, key, d.points]]);
    d.finish = commitDraw;
    d.click = commitDraw;
    ui.drag = d;
    return;
  }
  if (g?.segment != null && e.altKey) {
    // Alt-drag bends the segment into a curve (Live's curved envelope segments).
    const { top, bottom } = band(view, lane);
    d.update = (_x2, y2) => { d.points = L.bendSegment(base, g.segment, L.curveFor(base, g.segment, key, (y - y2) / (bottom - top))); };
    d.curve = true;
  } else if (g?.segment != null) {
    const { top, bottom } = band(view, lane);
    d.update = (_x2, y2) => { d.points = moveSegment(base, g.segment, key, (y - y2) / (bottom - top)); };
  } else {
    let pts = base, i = g?.point;
    if (i == null) {
      [pts, i] = addPoint(base, snapped(view.time(x), e), valueAtY(view, lane, key, y));
      d.points = pts;
      d.added = true;
    }
    d.hot = i;
    // Shift keeps the point's time and moves only its value.
    d.update = (x2, y2, ev) => { d.points = movePoint(pts, i, ev.shiftKey ? pts[i][0] : snapped(view.time(x2), ev), valueAtY(view, lane, key, y2)); };
  }
  const commit = (label) => song.writeAutomation(label, [[lane, key, d.points]]);
  d.finish = () => commit(d.curve ? 'Curve automation' : 'Automation');
  d.click = () => { if (d.added) { ui.autoAdded = performance.now(); commit('Add automation point'); } };
  ui.drag = d;
}

// ---- Take lanes and comping ----

// A press on a take lane: drag across it to select a range of that take (Enter puts it in the
// comp); a click selects the stretch of the comp under it, on this take.
function startTakeSel(tk, x, y, e) {
  const t0 = view.time(x);
  const groups = ui.takeLanes.find((tl) => tl.lane === tk.lane)?.groups || [];
  const dist = (g) => (t0 < g.origin ? g.origin - t0 : t0 > g.origin + g.length ? t0 - g.origin - g.length : 0);
  const g = groups.slice().sort((a, b) => dist(a) - dist(b))[0];
  selectLane(tk.lane);
  ui.sel = new Set();
  roll.blur();
  if (!g || tk.take >= g.takes.length) { ui.takeSel = null; return; }
  const clampT = (t) => Math.max(g.origin, Math.min(g.origin + g.length, t));
  const a = clampT(snapped(t0, e));
  const d = { kind: 'takesel', x0: x, y0: y, moved: false };
  d.update = (x2, _y, ev) => {
    const b = clampT(snapped(view.time(x2), ev));
    ui.takeSel = { lane: tk.lane, group: g.id, take: tk.take, from: Math.min(a, b), to: Math.max(a, b) };
  };
  d.finish = () => { if (ui.takeSel && ui.takeSel.to - ui.takeSel.from < 0.005) ui.takeSel = null; };
  d.click = () => {
    const r = g.ranges.find((c) => t0 >= c.from && t0 < c.to);
    ui.takeSel = { lane: tk.lane, group: g.id, take: tk.take, from: r ? r.from : g.origin, to: r ? r.to : g.origin + g.length };
  };
  ui.drag = d;
}

// The selected take range goes into the comp (the main lane plays it).
async function promoteTake() {
  const s = ui.takeSel;
  const g = s && ui.takeGroups.find((x) => x.id === s.group);
  const take = g?.takes[s.take];
  if (!take) return;
  await command('Comp', { cmd: 'compRange', group: g.id, take: take.id, from: s.from, to: s.to });
}

// ↑ ↓: the take above or below plays the selected range (a take lane's selection, or the
// selected comp segment's stretch).
function stepTake(dir) {
  let s = ui.takeSel;
  if (!s) {
    const seg = compSegment();
    if (!seg) return;
    const { g, r } = seg;
    s = { lane: g.lane, group: g.id, take: g.takes.findIndex((t) => t.id === r.take), from: r.from, to: r.to };
  }
  const g = ui.takeGroups.find((x) => x.id === s.group);
  if (!g) return;
  const k = Math.max(0, Math.min(g.takes.length - 1, s.take + dir));
  ui.takeSel = { ...s, take: k };
  ui.sel = new Set();
  if (k !== s.take || !ui.takeSel) promoteTake();
  toast(`${g.takes[k].name} plays ${ui.takeSel.to - ui.takeSel.from >= g.length - 1e-3 ? 'the whole loop' : 'the selection'}`);
}

// The one selected clip, when it is a segment of a comp on a track showing its take lanes.
function compSegment() {
  if (ui.sel.size !== 1) return null;
  const id = [...ui.sel][0];
  for (const tl of ui.takeLanes) {
    for (const g of tl.groups) {
      const r = g.ranges.find((x) => x.src === id);
      if (r) return { g, r };
    }
  }
  return null;
}

async function toggleTakeLanes(lane = ui.lane) {
  const t = ui.tracks[lane];
  if (!t) return;
  if (!t.takeLanes && !ui.takeGroups.some((g) => g.lane === lane)) return toast('No takes on this track yet: loop a range (Ctrl+L) and record over it (R) to make some');
  await song.setTrack(t.takeLanes ? 'Hide take lanes' : 'Show take lanes', lane, { takeLanes: !t.takeLanes });
  if (t.takeLanes) ui.takeSel = null;
}

// A clip as it would be with one edge or fade dragged to time t (the same limits core/lite.js uses).
function shape(k, part, t) {
  if (part === 'start') {
    const at = Math.max(k.at - k.offset, Math.min(t, k.at + k.len - 0.01));
    return { ...k, at, offset: k.offset + (at - k.at), len: k.len - (at - k.at), fadeIn: Math.min(k.fadeIn, k.len - (at - k.at)) };
  }
  if (part === 'end') {
    const len = Math.max(0.01, Math.min(t - k.at, k.length - k.offset));
    return { ...k, len, fadeOut: Math.min(k.fadeOut, len) };
  }
  if (part === 'fadeIn') return { ...k, fadeIn: Math.max(0, Math.min(t - k.at, k.len - k.fadeOut)) };
  return { ...k, fadeOut: Math.max(0, Math.min(k.at + k.len - t, k.len - k.fadeIn)) };
}

ink.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return;
  const { x, y } = local(e);
  ink.setPointerCapture(e.pointerId);
  // The loop strip: a drag sets the loop; a click on the brace switches it off (once off and
  // unused, the brace is gone and a click there moves the playhead, as the ruler).
  if (y < LOOP_H) return startDrag('loop', null, x, y, e);
  if (y >= SECTION_Y && y < RULER_H) return startSection(x, y, e);
  if (y < RULER_H) {
    ui.scrub = true;
    seek(snapped(view.time(x), e));
    return;
  }
  if (inTempoLane(y)) return startTempo(x, y, e);
  ui.tempoSel = null;
  // A warp marker's handle, or a transient's tick, at the top of an audio clip's waveform.
  const wg = !ui.auto && warpAt(x, y);
  if (wg) return startWarp(wg, x, y, e);
  ui.warpSel = null;
  // A take lane: select a range on that take.
  const tk = view.takeAt(y);
  if (tk) return startTakeSel(tk, x, y, e);
  // Automation mode: below a clip's header band, presses edit the lane's envelope.
  const lane = autoLane(x, y);
  if (lane != null) return startAuto(lane, x, y, e);
  autokeys.pressed(null);
  const g = grab(ui.clips, view, x, y);
  if (!g) { roll.blur(); return startDrag('box', null, x, y, e); }
  const c = g.clip;
  if (e.shiftKey && g.part === 'body' && !(e.altKey)) {
    // Shift-click adds or removes a clip from the selection.
    if (ui.sel.has(c.id)) ui.sel.delete(c.id);
    else ui.sel.add(c.id);
    return;
  }
  // A clip not yet selected: it alone, and the time selection lets go (it stayed, lit).
  if (!ui.sel.has(c.id)) { selectOnly(c.id); ui.range = null; ui.takeSel = null; }
  // MIDI clips have no fades: their fade handles move the clip.
  const part = c.midi && (g.part === 'fadeIn' || g.part === 'fadeOut') ? 'body' : g.part;
  // A clip that's moved picks its track when it lands (or on a click): so the device panel
  // stays put while it's dragged, onto a Sampler or a pad say.
  if (part !== 'body') selectLane(c.lane);
  roll.blur();
  startDrag(part === 'body' ? 'move' : part, c, x, y, e);
});

// Double-click: a MIDI clip opens in the piano roll; empty space on an instrument track makes one.
ink.addEventListener('dblclick', (e) => {
  const { x, y } = local(e);
  if (y >= SECTION_Y && y < RULER_H) {
    // On a section's name: rename it. Elsewhere on the strip: a new section there.
    const m = sectionAt(x);
    if (m && x - view.x(m.t) < 90) return renameSection(m);
    return addSection(snapped(view.time(x), e));
  }
  if (y < RULER_H) return;
  if (inTempoLane(y)) return tempoDouble(x, y, e);
  if (autoLane(x, y) != null) {
    // Double-click on a point removes it (not one the double-click's own first click just added).
    if (performance.now() - (ui.autoAdded || -1e9) < 700) return;
    const lane = view.lane(y), key = autoKey(lane), pts = ui.tracks[lane].automation[key] || [];
    const g = grabAuto(pts, view, lane, key, x, y);
    if (g?.point != null) song.writeAutomation('Delete automation point', [[lane, key, pts.filter((_, i) => i !== g.point)]]);
    return;
  }
  const g = grab(ui.clips, view, x, y);
  if (g?.clip.midi) return openRoll(g.clip.id);
  // On an audio clip's waveform: a warp marker there (on a transient, when one is close).
  if (g && g.part === 'body' && y - view.y(g.clip.lane) > 18) return addWarpAt(g.clip, x);
  if (g) return;
  const lane = view.lane(y);
  if (ui.tracks[lane]?.instrument) newMidiClip(lane, view.time(x));
});

ink.addEventListener('pointermove', (e) => {
  const { x, y } = local(e);
  if (ui.scrub) return seek(snapped(view.time(x), e));
  const d = ui.drag;
  if (!d && y >= RULER_H && autoLane(x, y) != null) {
    const lane = view.lane(y), key = autoKey(lane);
    const g = grabAuto(ui.tracks[lane].automation[key] || [], view, lane, key, x, y);
    ui.autoHot = g?.point != null ? { lane, point: g.point } : null;
    ink.style.cursor = g?.point != null ? 'move' : g ? 'ns-resize' : 'crosshair';
    return;
  }
  ui.autoHot = null;
  if (!d && inTempoLane(y)) {
    ui.tempoHot = tempoPointAt(x, y);
    ink.style.cursor = ui.tempoHot != null ? 'move' : 'crosshair';
    return;
  }
  ui.tempoHot = null;
  if (!d) {
    const wg = !ui.auto && warpAt(x, y);
    ui.warpHot = wg && wg.i != null ? { clip: wg.clip.id, i: wg.i } : null;
    if (wg) { ink.style.cursor = 'ew-resize'; return; }
  }
  if (!d) {
    // Show what a press would grab.
    const g = y >= view.tracksTop ? grab(ui.clips, view, x, y) : null;
    ink.style.cursor = y < LOOP_H && loopShown(song.loop()) ? 'ew-resize' : y >= SECTION_Y && y < RULER_H ? (sectionMark(x) ? 'ew-resize' : 'pointer') : g ? CURSORS[g.part] : 'default';
    return;
  }
  if (!d.moved && Math.hypot(x - d.x0, y - d.y0) < 3) return;
  d.moved = true;
  if (d.kind === 'move') $('stage').classList.add('dragging');
  // Over the Session View's grid: the clip would be copied into the slot under the pointer.
  if (d.kind === 'move') d.slot = session.open ? session.hover(e.clientX, e.clientY) : null;
  d.update(x, y, e);
  if (d.kind === 'move') hotDrop(sampleTarget(d, e));
});

// An audio clip dragged out of the arrangement onto a Sampler or a Drum Rack pad loads there
// (devices.js listens for 'ripple:clip-drop'); the clip itself stays where it was.
let hot = null;
const sampleTarget = (d, e) => (d.kind === 'move' && d.anchor && !d.anchor.midi && !d.copy ? document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-sample-drop]') || null : null);
function hotDrop(el) {
  if (hot === el) return;
  hot?.classList.remove('drop-hot');
  hot = el;
  hot?.classList.add('drop-hot');
}

ink.addEventListener('pointerup', async (e) => {
  ui.scrub = false;
  const d = ui.drag;
  ui.drag = null;
  $('stage').classList.remove('dragging');
  hotDrop(null);
  if (!d) return;
  if (!d.moved) {
    if (d.kind === 'move') selectLane(d.anchor.lane);
    return d.click?.();
  }
  if (d.kind === 'move' && d.slot) {
    // Dropped on a slot of the Session View: a copy of the clip goes in; the clip stays put.
    session.hover(null);
    if (await session.dropClip(d.anchor.id, d.slot.lane, d.slot.scene)) session.focus();
    return;
  }
  const target = sampleTarget(d, e);
  if (target) {
    timeline.dirty = true;
    target.dispatchEvent(new CustomEvent('ripple:clip-drop', { detail: { clip: d.anchor } }));
    return;
  }
  if (d.kind === 'move' && d.copy) {
    // Alt+Shift-drag: copies land where the drag ended; the originals stay.
    const src = ui.clips.filter((k) => d.ids.has(k.id));
    const made = await command(src.length > 1 ? 'Copy clips' : 'Copy clip', src.map((k) => ({ cmd: 'copyClip', id: k.id, at: k.at + d.dt, lane: k.lane + d.dl })));
    ui.sel = new Set((made || []).map((i) => i.id));
    return;
  }
  d.finish();
});

// Right-click on an audio clip: its menu (Separate to Stems, Convert to MIDI), for the clips
// selected, the one clicked among them.
ink.addEventListener('contextmenu', (e) => {
  const { x, y } = local(e);
  if (y < RULER_H) { e.preventDefault(); return rulerMenu(e, x, y); }
  const g = y >= RULER_H && !inTempoLane(y) ? grab(ui.clips, view, x, y) : null;
  if (!g || g.clip.midi || g.clip.frozen) return;
  e.preventDefault();
  if (!ui.sel.has(g.clip.id)) selectOnly(g.clip.id);
  convert.openMenu(e);
});

ink.addEventListener('wheel', (e) => {
  e.preventDefault();
  const { x } = local(e);
  if (e.ctrlKey || e.metaKey) view.zoom(Math.exp(-e.deltaY * 0.002), x);
  else if (e.shiftKey) view.scrollBy(e.deltaY, 0, view.rows(ui.tracks.length));
  else view.scrollBy(e.deltaX, e.deltaY, view.rows(ui.tracks.length));
}, { passive: false });

// ---- Dropping files and bin recordings ----

const stage = $('stage');
stage.addEventListener('dragover', (e) => { e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; });
stage.addEventListener('drop', async (e) => {
  e.preventDefault();
  const { x, y } = local(e);
  const at = snapped(view.time(x), e);
  const lane = Math.max(0, Math.min(L.MAX_TRACKS - 1, view.lane(y)));
  // A row from the browser: a sample or clip lands here; a preset, instrument, device or
  // plug-in goes on this track.
  const row = e.dataTransfer.getData(DRAG_TYPE);
  if (row) { selectLane(Math.min(lane, ui.tracks.length - 1)); return browser.load(row, { type: 'track', lane, at }); }
  const id = e.dataTransfer.getData('text/x-ripple-item');
  if (id) return command('Place recording', { cmd: 'moveClip', id, at, lane });
  const files = [...e.dataTransfer.files];
  const songFile = files.find((f) => /\.(ripple|briktion)$/i.test(f.name));
  if (songFile) return openText(await songFile.text(), songFile.name);
  await addFiles(files, lane, at);
});

async function addFiles(files, lane, at) {
  for (const f of files) {
    try {
      if (isMidiFile(f)) { await addMidiFile(f, lane); continue; }
      const item = await song.importFile(f, lane, at);
      const c = ui.clips.find((x) => x.id === item?.id);
      if (item?.id) selectOnly(item.id);
      if (c) at = c.at + c.len;
    } catch (err) {
      toast(err.message);
    }
  }
}

// A MIDI file: its parts as MIDI tracks from `lane` on, with its tempo map (midifile.js).
async function addMidiFile(f, lane = ui.lane) {
  const r = await importMidi(song, new Uint8Array(await f.arrayBuffer()), f.name, lane);
  toast(`Imported ${f.name}: ${r.tracks} MIDI track${r.tracks === 1 ? '' : 's'}, ${r.notes} notes${r.tempo ? ', its tempo map and time signatures' : ''}${r.warnings.length ? ` (${r.warnings.join('; ')})` : ''}`);
  window.ripple.lastMidiImport = r;
}

// Writes the selected MIDI clip, the selected track or the song as a MIDI file (type 1, with
// the tempo map): a download, or the song's Exports folder in the desktop app.
async function saveMidi(kind) {
  const clip = kind === 'clip' ? ui.clips.find((c) => c.midi && ui.sel.has(c.id)) : null;
  const what = kind === 'clip' ? { kind, id: clip?.id } : kind === 'track' ? { kind, lane: ui.lane } : { kind };
  const out = kind === 'clip' && !clip ? null : exportMidi(song, ui.tracks, what);
  if (!out) return toast(kind === 'clip' ? 'Select a MIDI clip first' : kind === 'track' ? 'The selected track has no MIDI clips' : 'The song has no MIDI clips');
  const where = await exporter.deliver(out.name, out.bytes, 'audio/midi');
  window.ripple.lastMidiExport = { name: out.name, path: where, bytes: out.bytes.byteLength, tracks: out.tracks };
  toast(`Exported ${where}`);
}

// ---- Transport ----

function seek(t) {
  engine.seek(Math.round(Math.max(0, t) * RATE));
  session.seeked();
}

async function playStop() {
  if (ui.playing) {
    autorec.stopAll();
    engine.stop();
    ui.playing = false;
    session.stopped();
    if (ui.recording) await endRecording();
  } else {
    try { await engine.play(); } catch (e) { return toast(e.message); }
    ui.playing = true;
  }
  $('play').classList.toggle('on', ui.playing);
  $('play').textContent = ui.playing ? '■' : '▶';
}

// ---- Recording ----

// The input a track records and monitors: the interface's input it names (input 1 mono unless
// it names another, or a pair: core/lite.js interfaceInput), or Link Audio's two channels,
// stereo, past the interface's (sync.js).
function listenToInput(lane) {
  const t = ui.tracks[lane];
  if (t?.input?.from === 'link') return engine.trackInput(lane, sync.audioChannel(), true);
  const i = L.interfaceInput(t?.input);
  engine.trackInput(lane, i.channel, i.stereo);
}

// A track's interface input chosen on its header (or the mixer's Audio From): one undo step;
// heard at once if it is armed or monitoring.
async function setInterfaceInput(lane, i) {
  await song.setTrack('Audio From', lane, { input: { from: null, out: null, channel: i.channel, stereo: i.stereo } });
  if (ui.armed.has(lane) || ui.tracks[lane]?.monitor === 'in') listenToInput(lane);
}

// Arms or disarms a track. The first arm asks the browser for the audio input.
function disarmAll() {
  for (const l of ui.armed) engine.arm(l, false);
  ui.armed.clear();
}

// Live's Monitor switch: In on an audio track listening to the interface opens the input
// (Audio From needs none); the engine hears it from the song (song.js).
async function setMonitor(lane, mode) {
  const t = ui.tracks[lane];
  if (!t || !L.MONITOR_MODES.includes(mode)) return;
  if (mode === 'in' && !t.instrument && (t.input.from == null || t.input.from === 'link')) {
    try {
      await engine.openInput();
      listenToInput(lane);
    } catch (e) {
      toast(`No audio input: ${e.message}`);
    }
  }
  await song.setTrack(`Monitor ${L.MONITOR_NAMES[mode]}`, lane, { monitor: mode });
}

async function toggleArm(lane) {
  if (ui.tracks[lane]?.group && !ui.armed.has(lane)) return toast('A group track records nothing: arm one of its tracks');
  // A frozen track records nothing (a take would be refused): as Live, it can't be armed.
  if (ui.tracks[lane]?.frozen && !ui.armed.has(lane)) return song.onFrozenEdit(lane);
  if (ui.armed.has(lane)) {
    ui.armed.delete(lane);
    engine.arm(lane, false);
  } else if (ui.tracks[lane]?.instrument) {
    // An instrument track listens to the MIDI keyboard (and the computer keyboard, K).
    await midi.connect();
    engine.arm(lane, true);
    ui.armed.add(lane);
    if (!midi.state.devices && !midi.state.computer) toast('No MIDI keyboard found: Ctrl+Shift+K plays notes on the computer keyboard');
  } else if (ui.tracks[lane]?.input?.from != null && ui.tracks[lane].input.from !== 'link') {
    // Audio From another track, a return or the master: no audio input needed.
    engine.arm(lane, true);
    ui.armed.add(lane);
  } else {
    try {
      await engine.openInput();
    } catch (e) {
      return toast(`No audio input: ${e.message}`);
    }
    listenToInput(lane);
    engine.arm(lane, true);
    ui.armed.add(lane);
    const t = ui.tracks[lane];
    const ins = INS.interfaceInputs(engine);
    if (engine.native && t?.input?.from == null && engine.status.audio?.inputs && !INS.inputPresent(t.input, ins)) {
      toast(ins.channels ? `${INS.interfaceInputName(t.input, ins)}: pick another input on the track to record` : 'The audio interface is open without its inputs: pick it again in Audio settings to record');
    }
  }
  renderHeads();
}

async function record() {
  if (session.recording && !ui.recording) return toast('Slots are recording: Session Record stops them');
  if (ui.recording) {
    // Punch out: playback carries on, the takes so far become clips.
    await endRecording();
    return;
  }
  if (!ui.playing && sync.following()) return toast(FOLLOWING);
  // With the Automation Arm on, Live records automation even with no track armed.
  if (!ui.armed.size && !autorec.armed) await toggleArm(ui.lane);
  if (!ui.armed.size && !autorec.armed) return;
  const lp = song.loop();
  ui.recording = {
    from: engine.position() / RATE, loop: lp.on ? { start: Math.round(lp.start * RATE), end: Math.round(lp.end * RATE) } : null,
    punch: [lp.punchIn ? lp.start : -Infinity, lp.punchOut ? lp.end : Infinity],
  };
  midi.startRecording();
  engine.record(true);
  $('rec').classList.add('on');
  if (!ui.playing) await playStop();
}

async function endRecording() {
  autorec.stopAll();
  engine.record(false);
  const from = ui.recording?.from ?? 0;
  const loop = ui.recording?.loop ?? null;
  const punch = ui.recording?.punch ?? [-Infinity, Infinity];
  ui.recording = null;
  // Notes played on armed instrument tracks become a MIDI clip on each, or go into the clip
  // under them with overdub on; loop passes all go into one clip over the loop.
  const to = engine.position() / RATE;
  midi.stopRecording(from, to);
  await recordMidi(from, to, loop, punch);
  $('rec').classList.remove('on');
  // `end`: the desktop app ends recording with the hand-out, so a take is never cut by the
  // record message arriving after it; and says why one came back empty (gaps-found 5).
  const { takes, dropped, note } = await engine.takes({ end: true });
  if (note) toast(note);
  else if (dropped) toast(`${dropped} blocks of the recording were lost`);
  const items = await song.addRecordings(takes, loop);
  if (items?.length) {
    ui.sel = new Set(items.map((i) => i.id));
    const passes = items.filter((i) => i.takeGroup).reduce((n, i) => Math.max(n, i.takes.length), 0);
    toast(passes ? `Recorded ${passes} takes: they show under the track (Ctrl+Alt+U). Drag across a take and press Enter to comp it` : items.length > 1 ? `Recorded ${items.length} takes` : 'Recorded a take');
  }
}

// MIDI recorded from `from` to `to` (song seconds; with `loop` in frames, the playhead
// jumped back at each wrap) into clips on the armed instrument tracks.
async function recordMidi(from, to, loop, punch = [-Infinity, Infinity]) {
  const events = midi.recordedEvents();
  const lanes = [...ui.armed].filter((l) => ui.tracks[l]?.instrument);
  if (!lanes.length || !events.length) return;
  const tm = L.tempoMapOf(song.room);
  const grid = recGrid();
  const S = loop ? loop.start / RATE : 0, E = loop ? loop.end / RATE : 0;
  // The punch locators keep only what was played between them. Each note keeps its own
  // expression (MPE, poly aftertouch) played while it was held: two fingers on one pitch are
  // two notes, each with its own (capture.js takeNotes).
  const { passes, notes } = takeNotes(events, midi.recordedExpression(), { loopEnd: loop ? E : to, to, loopLen: loop ? E - S : 0, punch });
  const looped = !!loop && passes.length > 1;
  let range = looped ? [Math.min(from, S), E] : [from, to];
  range = [Math.max(range[0], punch[0]), Math.min(range[1], punch[1])];
  // Controllers, unless the loop wrapped (their times would fold).
  const b0 = L.beatAt(tm, range[0]);
  const cc = looped ? {} : midi.recordedLanes(range[0], (t) => L.beatAt(tm, t) - b0);
  if (!notes.length && !Object.keys(cc).length) return;
  if (!(range[1] > range[0])) return;
  // Rust's recordMidi (ripple-song cmd/rec.rs): the notes in beats on the grid, into a clip on
  // each lane or (overdub, or loop passes) into the clip under them; one undo step.
  const made = await command(looped ? 'Loop record MIDI' : 'Record MIDI', {
    cmd: 'recordMidi', lanes, from: range[0], to: range[1], notes, grid, merge: ui.overdub || looped, name: 'Recorded', cc,
  });
  if (made?.length) {
    ui.sel = new Set(made.filter(Boolean).map((c) => c.id));
    toast(looped ? `Recorded ${passes.length} passes, ${notes.length} notes, into one clip` : ui.overdub && made.some((c) => c && c.name !== 'Recorded') ? `Overdubbed ${notes.length} notes` : `Recorded ${notes.length} notes`);
  }
}

// The record quantisation's grid in beats (0: as played).
const recGrid = () => L.REC_QUANTS.find(([n]) => n === ui.recQuant)?.[1] || 0;

// A step that gives the lanes without an instrument the synth (ripple-song's setTrackInstrument)
// and then runs Rust's `cmd`: one undo step. Resolves with what `cmd` returns.
function withInstruments(label, lanes, cmd) {
  const bare = lanes.filter((l) => !ui.tracks[l]?.instrument);
  if (!bare.length) return command(label, cmd);
  return command(label, [...synthCommands(ui.tracks, bare), cmd]).then((out) => out?.at(-1));
}

// Capture MIDI (Ctrl+Shift+C): what was just played on the armed tracks becomes a clip, without
// having recorded it. Played with the transport running, the clip goes where it was played
// (over the loop, if it wrapped); played while stopped, it becomes a new loop at the playhead
// with its own tempo, found from the playing (set as the song's when the song has no clips).
async function captureMidi() {
  const got = midi.capture();
  if (!got) return toast('Nothing to capture: play some notes on an armed instrument track first (Ctrl+Shift+K plays the computer keyboard)');
  let lanes = [...new Set(got.events.flatMap((e) => e.lanes || []))].filter((l) => ui.tracks[l]?.instrument);
  if (!lanes.length) lanes = [ui.lane];
  const tempo = song.tempo();
  let made;
  if (got.playing) {
    const tm = L.tempoMapOf(song.room);
    const lp = song.loop();
    const last = got.events[got.events.length - 1].t;
    const passes = passesOf(got.events, lp.on ? lp.end : last, last, lp.on ? lp.end - lp.start : 0);
    const notes = passes.flat();
    if (!notes.length) return toast('Nothing to capture');
    let range;
    if (lp.on && passes.length > 1) range = [lp.start, lp.end];
    else {
      const beats = notes.map((n) => ({ t: L.beatAt(tm, n.t), d: L.beatAt(tm, n.t + n.d) - L.beatAt(tm, n.t) }));
      const span = capturedSpan(beats, (b) => { const x = L.barAt(tm, b); return [x.b0, x.beats]; });
      range = [L.timeAt(tm, span.from), L.timeAt(tm, span.to)];
    }
    const grid = recGrid();
    // Session View: into the armed tracks' selected slots (Live's Capture there), launched.
    if (session.open) {
      const slots = await session.captureInto(lanes, { notes, at: range[0], to: range[1], grid });
      if (slots.length) toast(`Captured ${notes.length} notes into ${slots.length === 1 ? 'a slot' : `${slots.length} slots`}`);
      else toast('Capture into a slot needs an instrument track');
      return;
    }
    made = await withInstruments('Capture MIDI', lanes, { cmd: 'recordMidi', lanes, from: range[0], to: range[1], notes, grid, merge: ui.overdub, name: 'Captured' });
    if (made?.length) toast(`Captured ${notes.length} notes`);
  } else {
    // Stopped: the phrase's own timing (a steady clock), its tempo found from it.
    const ons = got.events.filter((e) => e.v > 0).map((e) => e.w);
    const w0 = Math.min(...ons);
    const wEnd = Math.max(...got.events.map((e) => e.w));
    const played = notesFrom(got.events.map((e) => ({ p: e.p, v: e.v, t: e.w })), w0, wEnd);
    const found = detectTempo(ons, { beats: L.barQuarters(tempo) });
    const empty = !song.clips().length;
    const bpm = empty && found ? found.bpm : L.bpmAt(L.tempoMapOf(song.room), engine.position() / RATE);
    const beat = 60 / bpm;
    const notes = quantizeBeats(played.map((n) => ({ p: n.p, t: n.t / beat, d: Math.max(1 / 64, n.d / beat), v: n.v })), recGrid());
    const lastOn = (Math.max(...ons) - w0) / beat;
    const iois = onsetsGap(ons) / beat;
    const bars = found && empty ? found.bars : barsOf((lastOn + iois) * beat, bpm, L.barQuarters(tempo));
    if (session.open) {
      if (empty && found) await command('Capture tempo', { cmd: 'setTempo', changes: { bpm } });
      const slots = await session.captureInto(lanes, { notes, beats: bars * L.barQuarters(tempo) });
      if (slots.length) toast(`Captured ${notes.length} notes into ${slots.length === 1 ? 'a slot' : `${slots.length} slots`}, ${bars} bar${bars > 1 ? 's' : ''}`);
      return;
    }
    // Rust's captureLoop: the tempo (when found), a clip of `bars` bars from the bar the
    // playhead is in on each lane, and a new loop over it, as Live makes one.
    made = await withInstruments('Capture MIDI', lanes, { cmd: 'captureLoop', lanes, at: engine.position() / RATE, bars, notes, ...(empty && found ? { bpm } : {}) });
    if (made?.length) toast(empty && found ? `Captured ${notes.length} notes at ${bpm} bpm, ${bars} bar${bars > 1 ? 's' : ''}` : `Captured ${notes.length} notes, ${bars} bar${bars > 1 ? 's' : ''}`);
  }
  if (made?.length) ui.sel = new Set(made.filter(Boolean).map((c) => c.id));
}

// The middle gap between onsets (seconds): how far after its last note a phrase's loop ends.
function onsetsGap(ons) {
  const s = [...ons].sort((a, b) => a - b);
  const gaps = s.slice(1).map((t, i) => t - s[i]).filter((g) => g > 0.03).sort((a, b) => a - b);
  return gaps.length ? gaps[Math.floor(gaps.length / 2)] : 0.5;
}

// ---- Export (exporter.js) ----

const exporter = createExporter({ $, song, engine, ui, toast: (t) => toast(t), range: () => arrange.range(), makeDraft: (...a) => makeDraft(...a) });
const openExport = () => exporter.open();

// The export becomes the song's draft: Flowstate's "finished track", played from its pane on Home.
async function makeDraft(bytes, mime, name, seconds) {
  const media = await song.addFile(bytes, mime);
  await song.command('Make the draft', { cmd: 'setDraft', media, mime, seconds, name });
}


// ---- Open and save ----

async function openText(text, name = '') {
  try {
    await engine.start();
    await song.open(text);
    ui.sel = new Set();
    view.fit(L.endOf(song.clips()));
    view.scrollY = 0;
    toast(`Opened ${song.room.title}${name ? ` (${name})` : ''}`);
    return true;
  } catch (e) {
    toast(e.message);
    return false;
  }
}

// Open (Ctrl+O). In the desktop app the app's Open window: a song saved as a project folder
// opens with its media from the folder (and saves back there); a .ripple from anywhere opens as
// it is (its first save asks where its project folder goes). In the browser, a file picker.
async function openSong() {
  if (!engine.native) return $('open-file').click();
  if (song.dirty && !confirm('Open another song? Unsaved changes to this one will be lost.')) return;
  await openedSong(await engine.openSong());
}

// A song the desktop app read (its Open window, or a .ripple opened from Explorer): opened, and
// kept as the saved song when it is in a project folder, so Save writes back there.
async function openedSong(m) {
  if (m.cancelled) return;
  if (m.error) return toast(`Couldn't open the song${m.name ? ` ${m.name}` : ''}: ${m.error}`);
  if (!(await openText(m.text, m.name))) return;
  if (m.project) song.file = { path: m.path, name: m.name };
  autosave.saved();
  song.emit();
  if (m.missing?.length) toast(`${m.missing.length} media file${m.missing.length > 1 ? 's are' : ' is'} missing from the project's Media folder`);
}

// Save (Ctrl+S) and Save As (Ctrl+Shift+S). The desktop app keeps each song in a project
// folder (the standard setup: one folder per project): the first save asks for its name and
// place (the app's Save window), makes the folder and writes the song and its media there
// (ripple-native project.rs); later saves write in place, sending only audio the folder
// lacks; Save As copies the whole project to a new folder. In the browser, a download.
// Resolves true once saved.
async function saveSong({ as = false } = {}) {
  await song.keepPluginStates();
  await song.keepAraArchives();
  await syncPatchFolder(song).catch((e) => console.warn('patches:', e)); // the song's Patches folder
  if (!engine.native) {
    const { name, text } = song.save();
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
    toast(`Saved ${name}: it opens in Flowstate too`);
    autosave.saved();
    return true;
  }
  const target = await engine.saveTarget(as, song.room?.title);
  if (target.cancelled) return false;
  if (target.error) { toast(`Couldn't save: ${target.error}`); return false; }
  const wasDirty = song.dirty;
  try {
    let done = await engine.writeSong(song.save({ kept: new Set(target.media || []) }).text);
    // The folder lacked audio the song left out: once more with all of it.
    if (done.missing) done = await engine.writeSong(song.save().text);
    if (done.missing) throw new Error(`${done.missing.length} media files are missing`);
    song.file = { path: done.path, name: done.name };
    song.emit();
    autosave.saved();
    window.ripple.lastSave = done;
    toast(`Saved ${done.name}`);
    return true;
  } catch (e) {
    song.dirty = wasDirty;
    song.emit();
    toast(`Couldn't save: ${e.message}`);
    return false;
  }
}
// Closing the desktop app with unsaved changes, answered Save: closes once saved.
engine.onSaveAndClose = async () => { if (await saveSong()) engine.closeApp(); };

$('open-file').onchange = async (e) => { const f = e.target.files[0]; if (f) await openText(await f.text(), f.name); e.target.value = ''; };
$('add-file').onchange = async (e) => { await addFiles([...e.target.files], ui.lane, engine.position() / RATE); e.target.value = ''; };
$('midi-file').onchange = async (e) => { const f = e.target.files[0]; if (f) { try { await addMidiFile(f); } catch (err) { toast(err.message); } } e.target.value = ''; };
$('title').onchange = (e) => song.command('Rename song', { cmd: 'updateRoom', changes: { title: e.target.value } });
$('bpm').onchange = (e) => { const bpm = Number(e.target.value); if (Number.isFinite(bpm)) command('Tempo', { cmd: 'setTempo', changes: { bpm } }); };
for (const el of [$('title'), $('bpm')]) el.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === 'Escape') el.blur(); e.stopPropagation(); });

// ---- Commands ----

const selected = () => ui.clips.filter((c) => ui.sel.has(c.id));
const hasSel = () => ui.sel.size > 0;
const now = () => engine.position() / RATE;
function nudge(dir, e) {
  const tm = L.tempoMapOf(song.room);
  const step = e?.shiftKey ? L.barLength(tm, now()) : L.beatLength(tm, now());
  const cs = selected();
  if (cs.length) {
    const dt = Math.max(dir * step, -Math.min(...cs.map((c) => c.at)));
    return command('Nudge', cs.map((c) => ({ cmd: 'moveClip', id: c.id, at: c.at + dt })));
  }
  seek(Math.max(0, now() + dir * step));
}
function shiftLane(dir) {
  const cs = selected();
  if (cs.length) {
    const dl = Math.max(dir, -Math.min(...cs.map((c) => c.lane)));
    selectLane(ui.lane + dl);
    return command('Move to track', cs.map((c) => ({ cmd: 'moveClip', id: c.id, lane: c.lane + dl })));
  }
  selectLane(ui.lane + dir);
}

// Splits the selected clips at the playhead (or, with none selected, the clip under the
// playhead on the selected track). Ableton's Ctrl+E.
function split() {
  const t = now();
  let cs = selected().filter((c) => t > c.at && t < c.at + c.len);
  if (!cs.length) cs = ui.clips.filter((c) => c.lane === ui.lane && t > c.at && t < c.at + c.len);
  if (!cs.length) return toast('Nothing under the playhead to split');
  command('Split', cs.map((c) => ({ cmd: 'splitClip', id: c.id, t }))).then((right) => {
    if (right) ui.sel = new Set(right.filter(Boolean).map((i) => i.id));
  });
}

// Duplicates the selection right after itself, as a block (Ctrl+D).
async function duplicate() {
  const cs = selected();
  if (!cs.length) return;
  const from = Math.min(...cs.map((c) => c.at));
  const span = Math.max(...cs.map((c) => c.at + c.len)) - from;
  const made = await command('Duplicate', cs.map((c) => ({ cmd: 'copyClip', id: c.id, at: c.at + span })));
  ui.sel = new Set((made || []).filter(Boolean).map((i) => i.id));
}

function copy() {
  const cs = selected();
  if (!cs.length) return;
  const from = Math.min(...cs.map((c) => c.at));
  const top = Math.min(...cs.map((c) => c.lane));
  ui.clipboard = cs.map((c) => ({ id: c.id, dt: c.at - from, dl: c.lane - top }));
  // The time selection it was copied with, for Paste Bounced Audio (bounce.js).
  ui.clipboard.range = ui.range ? { start: ui.range.start, end: ui.range.end, lanes: new Set(ui.range.lanes) } : null;
  toast(cs.length > 1 ? `Copied ${cs.length} clips` : 'Copied a clip');
}

// Pastes at the playhead, the top clip on the selected track.
async function paste() {
  const clip = ui.clipboard?.filter((k) => ui.clips.some((c) => c.id === k.id) || song.world.items.some((i) => i.id === k.id));
  if (!clip?.length) return;
  const t = now();
  const made = await command('Paste', clip.map((k) => ({ cmd: 'copyClip', id: k.id, at: t + k.dt, lane: ui.lane + k.dl })));
  ui.sel = new Set((made || []).filter(Boolean).map((i) => i.id));
}

function toggleLoop() {
  const l = song.loop();
  if (l.end > l.start) return command(l.on ? 'Loop off' : 'Loop on', { cmd: 'setLoop', changes: { on: !l.on } });
  loopSelection();
}

// Sets the loop around the selected clips, or the 4 bars from the playhead.
function loopSelection() {
  const cs = selected();
  const tm = L.tempoMapOf(song.room);
  const bar = L.barAt(tm, Math.max(0, L.beatAt(tm, now())));
  const start = cs.length ? Math.min(...cs.map((c) => c.at)) : Math.max(0, L.timeAt(tm, bar.b0));
  const end = cs.length ? Math.max(...cs.map((c) => c.at + c.len)) : L.timeAt(tm, L.barBeatOf(tm, bar.bar + 4));
  command('Set loop', { cmd: 'setLoop', changes: { start, end, on: true } });
}

function setMetronome(on) {
  ui.metronome = on;
  engine.metronome(on);
  $('metro').classList.toggle('on', on);
}

function setCountIn(bars) {
  ui.countIn = bars;
  engine.countIn(Math.round(bars * L.barLength(L.tempoMapOf(song.room), now()) * RATE));
  $('countin').textContent = bars ? `${bars} bar${bars > 1 ? 's' : ''}` : 'Count-in';
  $('countin').classList.toggle('on', bars > 0);
}

function grid(factor) {
  ui.gridPx = Math.max(3.5, Math.min(112, ui.gridPx * factor));
  toast(`Grid ${factor < 1 ? 'narrower' : 'wider'}`);
}

let lastKey = null;
const add = (c) => commands.add(c);
add({ id: 'play', name: 'Play or stop', keys: ['Space'], run: () => playOrScene() });
add({ id: 'home', name: 'Back to the start', keys: ['Home', 'Enter'], run: () => { seek(0); view.scrollX = 0; } });
add({ id: 'end', name: 'Go to the end of the song', keys: ['End'], run: () => seek(L.endOf(ui.clips)) });
add({ id: 'open', name: 'Open a song…', keys: ['Ctrl+O'], run: openSong });
add({ id: 'save', name: 'Save the song', keys: ['Ctrl+S'], run: () => saveSong() });
add({ id: 'save-as', name: 'Save the song as… (a copy of its project folder)', keys: ['Ctrl+Shift+S'], run: () => saveSong({ as: true }) });
add({ id: 'add-audio', name: 'Add audio files at the playhead…', keys: ['Ctrl+I'], run: () => $('add-file').click() });
add({ id: 'new', name: 'New song', keys: ['Ctrl+N', 'Alt+N'], run: () => { if (!song.dirty || confirm('Start a new song? Unsaved changes will be lost.')) { autosave.saved(); song.newSong(); view.fit(0); } } });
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
add({ id: 'capture-automation', name: 'Capture Automation: the knob, fader and macro moves of the last bars become automation', keys: ['Ctrl+Alt+A'], run: () => captureAutomation() });
add({ id: 'capture-automation-bars', name: 'Capture Automation: how many bars it keeps (2, 4, 8, 16, 32)', run: setCaptureBars });
add({ id: 'capture-midi', name: 'Capture MIDI: what you just played becomes a clip', keys: ['Ctrl+Shift+C'], run: () => captureMidi() });
add({ id: 'midi-overdub', name: 'MIDI Arrangement Overdub on or off (record into the clip underneath)', run: () => setOverdub(!ui.overdub) });
add({ id: 'arm', name: 'Arm the selected track for recording', keys: ['A'], run: () => toggleArm(ui.lane) });
add({ id: 'add-section', name: 'Add a section at the playhead (Flowstate\'s sections; double-click the strip under the bar numbers)', run: () => addSection(snap(engine.position() / RATE, song.tempo(), view.pps, ui.gridPx)) });
add({ id: 'master', name: 'Show the master chain (EQ, glue compressor, limiter, loudness)', keys: ['Ctrl+M'], run: () => showMaster() });
add({ id: 'mixer', name: 'Mixer: every track, group, return and the master as channel strips', keys: ['Q', 'Ctrl+Alt+M', 'Alt+M'], run: () => detach.focus('mixer') || toggleMixer() });
add({ id: 'unsolo-all', name: 'Unsolo all: every track\'s and return\'s solo off (the master strip\'s Unsolo)', when: () => !!song.room, run: () => { if (!unsoloCommand(song, change)) toast('Nothing is soloed'); } });
add({ id: 'configure-mixer', name: 'Configure Mixer: show or hide the mixer\'s sections (Device Slots, Performance Impact, In/Out, Sends, Returns, Crossfader)', run: () => openMixMenu({ preventDefault() {}, stopPropagation() {}, clientX: innerWidth / 2 - 100, clientY: 120 }) });
add({ id: 'mixer-sends-sliders', name: 'Show the mixer\'s sends as sliders or as dials', run: () => setMixView(withSliders(mixView())) });
add({ id: 'add-return', name: 'Insert a return track (reverb)', keys: ['Ctrl+Alt+T'], when: () => L.returnsOf(song.room).length < L.MAX_RETURNS, run: () => addReturn('reverb') });
add({ id: 'add-return-delay', name: 'Insert a return track (delay)', when: () => L.returnsOf(song.room).length < L.MAX_RETURNS, run: () => addReturn('delay') });
add({ id: 'remove-return', name: 'Delete the selected return track', when: () => ui.ret != null && !ui.master, run: () => { const i = ui.ret; ui.ret = null; song.removeReturn(i); } });
add({ id: 'automation', name: 'Automation mode: draw volume, pan, sends and device settings (right-click a device knob to automate it)', keys: ['Shift+A'], run: toggleAutomation });
// The lane the automation commands act on: the master or the return shown, else the selected
// track.
const autoTarget = () => (ui.master ? L.MASTER_LANE : ui.ret != null ? L.RETURN_LANE + ui.ret : ui.lane);
const autoOwner = () => ownerOfLane(autoTarget());
const ownerName = () => (ui.master ? 'the master' : ui.ret != null ? 'the return' : 'the selected track');
add({
  id: 'clear-automation', name: 'Clear the selected track\'s automation (the parameter its lane shows; the master or a return when shown)',
  when: () => !!autoOwner()?.automation[autoKey(autoTarget())],
  run: () => { const lane = autoTarget(); song.writeAutomation('Clear automation', [[lane, autoKey(lane), []]]); },
});
for (const sh of SHAPES) add({ id: `shape-${sh.id}`, name: `Insert shape: ${sh.name} over the time selection (automation)`, when: () => !!ui.range, run: () => insertAutoShape(sh.id) });
add({ id: 'draw-mode', name: 'Draw Mode: drag across an automation lane to draw steps on the grid', keys: ['B'], run: () => { ui.drawMode = !ui.drawMode; document.body.classList.toggle('draw-mode', ui.drawMode); toast(ui.drawMode ? 'Draw Mode on: drag across a lane to draw steps on the grid (B)' : 'Draw Mode off'); } });
add({ id: 'lock-envelopes', name: 'Lock Envelopes: automation stays put when clips move (off: it moves with them)', run: () => { ui.lockEnvelopes = !ui.lockEnvelopes; toast(ui.lockEnvelopes ? 'Lock Envelopes on: automation stays where it is when clips move' : 'Lock Envelopes off: automation moves with its clips'); } });
add({ id: 'automation-arm', name: 'Automation Arm: write automation from moves made while recording', keys: ['Alt+A'], run: toggleAutoArm });
add({ id: 'reenable-automation', name: 'Re-enable Automation: play the envelopes overridden by hand again', keys: ['Alt+Shift+A'], when: () => autorec.overrides > 0, run: reenableAutomation });
add({
  id: 'simplify-automation', name: 'Simplify the selected track\'s envelope (the parameter its lane shows; the master or a return when shown)',
  when: () => (autoOwner()?.automation[autoKey(autoTarget())]?.length || 0) > 2,
  run: () => {
    const lane = autoTarget(), key = autoKey(lane), pts = autoOwner().automation[key];
    const next = L.simplifyPoints(pts, key);
    song.writeAutomation('Simplify envelope', [[lane, key, next]]);
    toast(`Envelope simplified: ${pts.length} points to ${next.length}`);
  },
});
add({
  id: 'clear-all-automation', name: 'Clear all of the selected track\'s automation (the master or a return when shown)',
  when: () => Object.keys(autoOwner()?.automation || {}).length > 0,
  run: () => { const lane = autoTarget(), keys = Object.keys(autoOwner().automation); song.writeAutomation('Clear all automation', keys.map((k) => [lane, k, []])); toast(`Cleared ${ownerName()}'s automation`); },
});
add({ id: 'mute', name: 'Mute the selected track', keys: ['M'], run: () => toggle(ui.lane, 'mute') });
add({ id: 'solo', name: 'Solo the selected track', keys: ['S'], run: () => toggle(ui.lane, 'solo') });
add({ id: 'bin', name: 'Delete the selected clips (recordings go to the bin)', keys: ['Delete', 'Backspace'], when: hasSel, run: () => { const ids = [...ui.sel]; clearSelection(); command('Delete clips', ids.map((id) => ({ cmd: 'removeClip', id }))); } });
add({ id: 'deselect', name: 'Deselect', keys: ['Escape'], run: () => { clearSelection(); setLoopPop(false); } });
add({ id: 'select-all', name: 'Select every clip', keys: ['Ctrl+A'], run: () => { ui.sel = new Set(ui.clips.map((c) => c.id)); } });
for (const c of tracksUi.commands) add(c);
add({ id: 'group', name: 'Group the selected tracks', keys: ['Ctrl+G'], run: groupSelected });
add({ id: 'ungroup', name: 'Ungroup', keys: ['Ctrl+Shift+G'], run: ungroupSelected });
add({ id: 'fold', name: 'Fold or unfold the selected group', keys: ['Alt+Enter'], run: () => {
  const t = ui.tracks[ui.lane];
  if (t?.group) song.setTrack(t.folded ? 'Unfold group' : 'Fold group', t.lane, { folded: !t.folded });
} });
add({ id: 'split', name: 'Split at the playhead', keys: ['Ctrl+E'], run: split });
add({ id: 'duplicate', name: 'Duplicate', keys: ['Ctrl+D'], when: hasSel, run: duplicate });
add({ id: 'copy', name: 'Copy', keys: ['Ctrl+C'], when: hasSel, run: copy });
add({ id: 'cut', name: 'Cut (copy, then send to the bin)', keys: ['Ctrl+X'], when: hasSel, run: () => { copy(); commands.run('bin'); } });
add({ id: 'paste', name: 'Paste at the playhead', keys: ['Ctrl+V'], when: () => !!ui.clipboard, run: paste });
add({ id: 'loop', name: 'Loop on or off', keys: ['Ctrl+L'], run: toggleLoop });
// Punch-In and Punch-Out, as Live's: the loop brace's ends limit arrangement recording.
function togglePunch(key) {
  const l = song.loop();
  if (!(l.end > l.start)) return toast('Set the loop brace first: its ends are the punch locators');
  const name = key === 'punchIn' ? 'Punch-In' : 'Punch-Out';
  command(`${name} ${l[key] ? 'off' : 'on'}`, { cmd: 'setLoop', changes: { [key]: !l[key] } });
}
for (const dir of ['up', 'down', 'left', 'right']) {
  add({ id: `box${dir}`, name: `Session box ${dir} (grid controller)`, run: () => gridCtl.move(dir) });
}
add({ id: 'control-surface', name: 'Control surface: Push or Launchpad modes and Custom Layouts…', run: () => surfacePanel.toggle() });
add({ id: 'grid-controller', name: 'Grid controller on or off', run: () => { gridCtl.setOn(!gridCtl.state.on); toast(gridCtl.state.on ? 'Grid controller on: press a pad on a Launchpad-style controller' : 'Grid controller off'); } });
add({ id: 'midi-clock-in', name: 'Follow MIDI clock (tempo, start, stop and position from a MIDI input)', run: async () => {
  await sync.setClockIn(!sync.state.clockIn);
  toast(sync.state.clockIn ? 'Following MIDI clock: the tempo, phase and transport follow the clock coming in' : 'Not following MIDI clock');
} });
add({ id: 'midi-clock-out', name: 'Send MIDI clock to every MIDI output (desktop app)', run: () => {
  if (!engine.native) return toast('Sending MIDI clock needs the desktop app');
  sync.setClockOut(!sync.state.clockOut);
  toast(sync.state.clockOut ? 'Sending MIDI clock, with song position, to every MIDI output' : 'MIDI clock off');
} });
add({ id: 'link', name: 'Ableton Link on or off (desktop app)', run: () => {
  if (!engine.native) return toast('Link needs the desktop app');
  sync.setLink(!sync.state.link);
  toast(sync.state.link ? `Link on: tempo, ${sync.state.startStop || sync.state.arrange ? 'start/stop ' : ''}and the beat (a quantum of ${sync.state.quantum}) shared with the apps on this network${sync.state.followOnly ? ', following only' : ''}` : 'Link off');
} });
add({ id: 'link-follow-only', name: 'Link Follow Only on or off: follow the session, never change it (desktop app)', run: () => {
  if (!engine.native) return toast('Link needs the desktop app');
  sync.setFollowOnly(!sync.state.followOnly);
  toast(sync.state.followOnly ? 'Link Follow Only: the session sets the tempo and the transport' : 'Link Follow Only off');
} });
add({ id: 'punchin', name: 'Punch-In on or off (record from the loop start)', run: () => togglePunch('punchIn') });
add({ id: 'punchout', name: 'Punch-Out on or off (stop recording at the loop end)', run: () => togglePunch('punchOut') });
add({ id: 'loop-sel', name: 'Loop the selection (or 4 bars)', keys: ['Ctrl+Shift+L'], run: loopSelection });
add({ id: 'metronome', name: 'Metronome on or off', keys: ['C'], run: () => setMetronome(!ui.metronome) });
add({ id: 'countin', name: 'Count-in: none, 1 bar, 2 bars', keys: ['Shift+C'], run: () => setCountIn((ui.countIn + 1) % 3) });
add({ id: 'grid-narrow', name: 'Narrower grid', keys: ['Ctrl+1', 'Alt+1'], run: () => grid(0.5) });
add({ id: 'grid-wide', name: 'Wider grid', keys: ['Ctrl+2', 'Alt+2'], run: () => grid(2) });
add({ id: 'snap', name: 'Snap to grid on or off', keys: ['Ctrl+4', 'Alt+4'], run: () => { ui.snap = !ui.snap; toast(ui.snap ? 'Snap on' : 'Snap off'); } });
add({ id: 'palette', name: 'Show all commands (the command palette)', keys: ['Ctrl+K', 'Ctrl+Shift+P'], run: () => openPalette() });
add({ id: 'keys', name: 'Keyboard shortcuts: change any command\'s keys…', keys: ['Ctrl+,'], run: () => keysEditor.setOpen(true) });
add({ id: 'export', name: 'Export audio…', keys: ['Ctrl+Shift+R'], run: openExport });
add({ id: 'import-midi', name: 'Import a MIDI file…', run: () => $('midi-file').click() });
add({ id: 'export-midi-clip', name: 'Export the selected MIDI clip as a MIDI file', run: () => saveMidi('clip') });
add({ id: 'export-midi-track', name: 'Export the selected track as a MIDI file', run: () => saveMidi('track') });
add({ id: 'export-midi-song', name: 'Export the song as a MIDI file', keys: ['Ctrl+Alt+Shift+M'], run: () => saveMidi('song') });
add({ id: 'save-version', name: 'Save a version of the project (a named snapshot you can go back to)', keys: ['Ctrl+Alt+S'], run: () => saveVersion('') });
add({ id: 'versions', name: 'Project versions: save, list and restore named snapshots…', keys: ['Ctrl+Alt+V'], run: () => openVersions() });
add({ id: 'devices', name: 'Show or hide the devices', keys: ['Shift+Tab'], run: () => detach.focus('devices') || toggleDevices() });
add({ id: 'session', name: 'Session View: the clip-launch grid, or back to the arrangement', keys: ['Tab'], run: toggleSession });
add({ id: 'session-full', name: 'Session View: the clip grid alone, or split above the arrangement (remembered)', keys: ['Ctrl+Shift+F'], run: () => setSessionFull(!(session.open && document.body.classList.contains('session-full'))) });
add({ id: 'info', name: 'Info View: what the control under the mouse does', keys: ['?'], run: () => info.setOpen() });
// The Help panel (help.js): the manual, the device reference and the shortcuts. F1 opens on the
// device under the mouse or the one last clicked, else on the view in front.
const help = createHelp({
  commands, params: (k) => L.kindParams(k), toast: (t) => toast(t),
  context: () => {
    const p = ui.device && ownerOfLane(ui.device.lane);
    const d = p && L.findDevice(p.devices, ui.device.id);
    if (d) return { device: d.kind };
    if (roll.id) return { page: 'arrangement', anchor: 'midi-clips-and-the-piano-roll' };
    if (mixer.open) return { page: 'mixer' };
    if (session.open) return { page: 'session' };
    return null;
  },
});
add({ id: 'help', name: 'Help: the manual, every device and the keyboard shortcuts', keys: ['F1'], run: () => help.toggle() });
add({ id: 'record-session', name: 'Record the Session into the Arrangement (again to stop)', keys: ['Shift+F9'], run: () => session.toggleArrangementRecord() });
add({ id: 'session-record', name: 'Session Record: armed tracks record into the selected scene\'s slots', when: () => session.open, run: () => session.sessionRecord() });
add({ id: 'stop-all', name: 'Stop all clips (Session View)', run: () => session.stopAllClips() });
add({ id: 'back-to-arrangement', name: 'Back to Arrangement: every track plays the arrangement again', run: () => session.backToArrangement() });
add({ id: 'launch-scene', name: 'Launch the selected scene (Session View)', when: () => session.open, run: () => session.launchScene() });
add({ id: 'insert-scene', name: 'Insert a scene (Session View)', when: () => session.open, run: () => session.insertScene() });
add({ id: 'midi-clip', name: 'New MIDI clip at the playhead (one bar)', keys: ['Ctrl+Shift+M'], run: () => newMidiClip() });
add({ id: 'instrument', name: 'Instrument track or audio track (selected track)', keys: ['Ctrl+Alt+I'], run: () => toggleInstrument() });
add({ id: 'freeze', name: 'Freeze or unfreeze the selected track or group (its sound as a recording; its instrument, devices and a group\'s tracks bypassed)', keys: ['Ctrl+Alt+Shift+F'], run: () => freeze() });
add({ id: 'plugin-sandbox', name: 'Run plug-ins in sandboxes on or off (on: a crashing plug-in is bypassed instead of closing the app)', when: () => !!engine.native, run: () => togglePluginSandbox() });
add({ id: 'plugin-stable-in-app', name: 'Run plug-ins marked stable in the app, or sandbox every plug-in', when: () => !!engine.native, run: () => toggleStableInApp() });
add({ id: 'pd-isolate', name: 'Isolate patches on or off (each Pd patch in a process of its own: a crashing patch is bypassed)', when: () => !!engine.native, run: () => togglePatchIsolation() });
add({ id: 'flatten', name: 'Flatten the selected track (freeze it, then make the recording its clip; a group becomes one audio track)', run: () => flatten() });
add({ id: 'bounce-in-place', name: 'Bounce Track in Place: the selected track (or group) becomes an audio track playing its sound; its devices kept, switched off', run: () => bounceHere() });
add({ id: 'bounce-new', name: 'Bounce to New Track: the selected clips or time selection (a group\'s too) to a new audio track; the original kept, switched off', keys: ['Ctrl+B'], when: () => hasSel() || !!ui.range, run: bounceNew });
add({ id: 'paste-bounced', name: 'Paste Bounced Audio: what was copied, as it sounds now, as audio at the playhead (or as a new take of the selected take lane)', keys: ['Ctrl+Alt+Shift+V'], when: () => !!ui.clipboard, run: pasteBounce });
add({ id: 'deactivate', name: 'Switch the selected tracks off or on (off: no sound and no cost, its voices let go; a group takes its tracks with it)', keys: ['Ctrl+Alt+0'], run: () => toggleActive() });
add({ id: 'take-lanes', name: 'Show or hide the take lanes (selected track)', keys: ['Ctrl+Alt+U'], run: () => toggleTakeLanes() });
add({ id: 'take-promote', name: 'Comp: the selected take range plays in the main lane', keys: ['Enter'], when: () => !!ui.takeSel, run: promoteTake });
add({ id: 'take-up', name: 'Comp: the take above plays the selected range', keys: ['ArrowUp'], when: () => !!ui.takeSel || !!compSegment(), run: () => stepTake(-1) });
add({ id: 'take-down', name: 'Comp: the take below plays the selected range', keys: ['ArrowDown'], when: () => !!ui.takeSel || !!compSegment(), run: () => stepTake(1) });
add({ id: 'sampler', name: 'Play the selected track with the Sampler', keys: [], run: () => song.command('Sampler', { cmd: 'setInstrument', lane: ui.lane, kind: 'sampler' }) });
add({ id: 'drum-rack', name: 'Play the selected track with a Drum Rack', keys: [], run: () => song.command('Drum Rack', { cmd: 'setInstrument', lane: ui.lane, kind: 'drums' }) });
add({ id: 'mpe-input', name: 'MPE input on or off (MIDI keyboards play each note\'s own bend, slide and pressure)', run: () => {
  const on = !midi.state.mpe;
  try { localStorage.setItem('ripple-lite:mpe', on ? '1' : '0'); } catch { /* private mode */ }
  midi.setMpe(on);
  toast(on ? 'MPE input on: each note\'s channel bends, slides (CC 74) and presses that note only, and is recorded into it. A controller that sends its MPE configuration is MPE anyway' : 'MPE input off: a channel\'s bend and pressure play the whole track (an MPE controller that sends its configuration stays MPE)');
} });
add({ id: 'computer-midi', name: 'Computer MIDI keyboard on or off', keys: ['Ctrl+Shift+K'], run: () => { midi.setComputer(!midi.state.computer); toast(midi.state.computer ? 'The computer keyboard plays notes: A W S E D F T G Y H U J K O L P, Z X octave, C V velocity. Ctrl+Shift+K turns it off' : 'Computer keyboard off'); } });
add({ id: 'piano-roll', name: 'Open the selected MIDI clips in the piano roll (several: edited together)', keys: ['Ctrl+Shift+E'], when: () => ui.clips.some((c) => c.midi && ui.sel.has(c.id)), run: () => openRoll(ui.clips.find((c) => c.midi && ui.sel.has(c.id)).id) });
add({ id: 'eq', name: 'EQ on or off (selected track)', keys: ['Ctrl+Alt+E'], run: () => toggleFx('eq', 'EQ on/off') });
add({ id: 'warp', name: 'Warp on or off (selected audio clips)', keys: ['Ctrl+Alt+W'], when: () => ui.clips.some((c) => !c.midi && ui.sel.has(c.id)), run: () => {
  const cs = ui.clips.filter((c) => !c.midi && ui.sel.has(c.id));
  const on = !cs.every((c) => c.warp.on);
  command(on ? 'Warp on' : 'Warp off', cs.map((c) => ({ cmd: 'setWarp', id: c.id, changes: { on } })));
  toast(on ? 'Warp on: follows the song tempo' : 'Warp off');
} });
add({ id: 'midi-map', name: 'MIDI map mode: map a controller to any control', keys: ['Ctrl+Alt+K'], run: () => midimap.toggle() });
add({ id: 'browser', name: 'Browser: sounds, samples, devices, plug-ins and clips', keys: ['Ctrl+Alt+B'], run: () => detach.focus('browser') || browser.toggle() });
add({ id: 'browser-search', name: 'Search the browser', keys: ['Ctrl+F'], run: () => browser.focusSearch() });
add({
  id: 'save-preset', name: 'Save the selected track\'s instrument as a preset (synth, Sampler or Drum Rack)',
  when: () => !!ui.tracks[ui.lane]?.instrument, run: () => browser.savePreset(ui.tracks[ui.lane].instrumentKind || 'synth', ui.lane),
});
add({
  id: 'save-clip', name: 'Save the selected clip to the browser (User Clips)', when: () => ui.sel.size === 1,
  run: () => browser.saveClip([...ui.sel][0]),
});
add({
  id: 'show-similar', name: 'Show similar sounds: the selected clip\'s (or the browser\'s selected row\'s)',
  when: () => ui.sel.size === 1 || !!browser.selected,
  run: () => browser.showSimilar(ui.sel.size === 1 ? `sc-${[...ui.sel][0]}` : browser.selected.id),
});
add({ id: 'comp', name: 'Compressor on or off (selected track)', keys: ['Ctrl+Alt+C'], run: () => toggleFx('comp', 'Compressor on/off') });
// Tempo map and warping.
add({ id: 'tempo-lane', name: 'Tempo lane: show or hide the song\'s tempo changes and time signatures', keys: ['Alt+T'], run: () => setTempoLane(!ui.tempoLane) });
add({
  id: 'tempo-change', name: 'Tempo: add a change at the playhead (double-click the tempo lane)', keys: ['Alt+Shift+T'],
  run: () => {
    const tm = L.tempoMapOf(song.room);
    const b = round16(Math.max(0, L.beatAt(tm, snap(now(), song.tempo(), view.pps, ui.gridPx))));
    if (!ui.tempoLane) setTempoLane(true);
    addTempoChange(b, Math.round(L.bpmAt(tm, L.timeAt(tm, b)) * 100) / 100);
  },
});
add({
  id: 'tempo-ramp', name: 'Tempo: ramp from the selected change to the next, or step (double-click a change)', keys: ['Alt+R'],
  when: () => ui.tempoSel != null,
  run: () => { const p = L.tempoPoints(song.room)[ui.tempoSel], i = ui.tempoSel; if (p) command(p.ramp ? 'Tempo step' : 'Tempo ramp', { cmd: 'setTempoRamp', i, ramp: !p.ramp }); },
});
add({
  id: 'time-sig', name: 'Time signature from the playhead\'s bar…',
  run: () => { const tm = L.tempoMapOf(song.room); if (!ui.tempoLane) setTempoLane(true); editTimeSig(L.barAt(tm, Math.max(0, L.beatAt(tm, now()) + 1e-6)).bar); },
});
add({ id: 'tempo-up', name: 'Tempo: the selected change up 1 bpm (Shift: 0.1)', keys: ['ArrowUp', 'Shift+ArrowUp'], when: () => ui.tempoSel != null, run: () => stepTempo(lastKey?.shiftKey ? 0.1 : 1) });
add({ id: 'tempo-down', name: 'Tempo: the selected change down 1 bpm (Shift: 0.1)', keys: ['ArrowDown', 'Shift+ArrowDown'], when: () => ui.tempoSel != null, run: () => stepTempo(lastKey?.shiftKey ? -0.1 : -1) });
add({ id: 'tempo-left', name: 'Tempo: the selected change a beat earlier', keys: ['ArrowLeft'], when: () => ui.tempoSel > 0, run: () => moveTempoSel(-1) });
add({ id: 'tempo-right', name: 'Tempo: the selected change a beat later', keys: ['ArrowRight'], when: () => ui.tempoSel > 0, run: () => moveTempoSel(1) });
add({ id: 'tempo-delete', name: 'Tempo: delete the selected change', keys: ['Delete', 'Backspace'], when: () => ui.tempoSel > 0, run: () => { const i = ui.tempoSel; ui.tempoSel = null; command('Delete tempo change', { cmd: 'removeTempoPoint', i }); } });
add({
  id: 'warp-marker', name: 'Warp marker at the playhead (selected audio clip)', keys: ['Alt+I'], when: () => !!warpClip(),
  run: async () => {
    const c = warpClip();
    const t = now();
    if (t <= c.at || t >= c.at + c.len) return toast('Put the playhead inside the clip to add a warp marker there');
    const s = L.clipSource(c, c.offset + (t - c.at));
    const i = await command('Add warp marker', { cmd: 'addWarpMarker', id: c.id, s });
    selectOnly(c.id);
    if (i != null) ui.warpSel = { clip: c.id, i };
  },
});
add({ id: 'warp-prev', name: 'Select the previous warp marker', keys: ['Alt+ArrowLeft'], when: () => !!warpClip(), run: () => selectWarp(-1) });
add({ id: 'warp-next', name: 'Select the next warp marker', keys: ['Alt+ArrowRight'], when: () => !!warpClip(), run: () => selectWarp(1) });
add({ id: 'warp-left', name: 'Move the selected warp marker a grid step earlier (Shift: a bar)', keys: ['ArrowLeft', 'Shift+ArrowLeft'], when: () => !!ui.warpSel, run: () => nudgeWarp(-1, lastKey) });
add({ id: 'warp-right', name: 'Move the selected warp marker a grid step later (Shift: a bar)', keys: ['ArrowRight', 'Shift+ArrowRight'], when: () => !!ui.warpSel, run: () => nudgeWarp(1, lastKey) });
add({ id: 'warp-delete', name: 'Delete the selected warp marker', keys: ['Delete', 'Backspace'], when: () => !!ui.warpSel, run: () => { const { clip, i } = ui.warpSel; ui.warpSel = null; command('Delete warp marker', { cmd: 'removeWarpMarker', id: clip, i }); } });
add({
  id: 'warp-mode', name: 'Warp mode: Beats, Tones, Complex or Re-Pitch (selected audio clips, the next one)',
  when: () => ui.clips.some((c) => !c.midi && ui.sel.has(c.id)),
  run: () => {
    const cs = ui.clips.filter((c) => !c.midi && ui.sel.has(c.id));
    const next = L.WARP_MODES[(L.WARP_MODES.indexOf(L.warpMode(cs[0].warp)) + 1) % L.WARP_MODES.length];
    command('Warp mode', cs.map((c) => ({ cmd: 'setWarp', id: c.id, changes: { mode: next } })));
    toast(`Warp mode: ${next}`);
  },
});
function stepTempo(dbpm) {
  const p = L.tempoPoints(song.room)[ui.tempoSel], i = ui.tempoSel;
  if (p) command('Tempo', { cmd: 'moveTempoPoint', i, bpm: clampBpm(Math.round((p.bpm + dbpm) * 100) / 100) });
}
function moveTempoSel(dir) {
  const p = L.tempoPoints(song.room)[ui.tempoSel], i = ui.tempoSel;
  if (p) command('Move tempo change', { cmd: 'moveTempoPoint', i, b: p.b + dir });
}

// Arrangement editing (arrange-ui.js): time edits, consolidate, crossfades, reverse, crop.
for (const c of convert.commands) add(c);
for (const c of arrange.commands) add({ ...c, when: c.id === 'insert-time' ? () => !!ui.range && !session.open : c.when });
// The device last clicked in the device panel (devices.js ui.device): Ctrl+D duplicates it,
// Delete takes it out (added after the clips' commands, so they win while a device is picked).
const pickedDevice = () => {
  const p = ui.device;
  if (!p) return null;
  const owner = ownerOfLane(p.lane);
  return owner && L.findDevice(owner.devices, p.id) ? p : null;
};
add({ id: 'device-duplicate', name: 'Duplicate the picked device', keys: ['Ctrl+D'], when: () => !!pickedDevice(), run: async () => { const p = pickedDevice(); const made = await song.command('Duplicate device', { cmd: 'duplicateDevice', lane: p.lane, id: p.id }); if (made) ui.device = null; } });
add({ id: 'device-delete', name: 'Delete the picked device', keys: ['Delete', 'Backspace'], when: () => !!pickedDevice(), run: () => { const p = pickedDevice(); ui.device = null; song.command('Remove device', { cmd: 'deleteDevice', lane: p.lane, id: p.id }); } });
const selectedSlotId = () => { const id = session.open && session.sel.col === 'track' ? L.sessionOf(song.room).scenes[session.sel.scene]?.id : null; return id && L.sessionSlot(song.room, session.sel.lane, id) ? `slot:${session.sel.lane}:${id}` : null; };
add({ id: 'clip-envelopes', name: 'Clip envelopes: volume and pan (audio) or device parameters (MIDI) of the selected clip or slot', keys: ['Alt+E'], when: () => hasSel() || !!selectedSlotId(), run: () => openClipEnv(selectedSlotId() || undefined) });

// Automation lanes from the keyboard (autokeys.js): added late, so they win while a lane is focused.
for (const c of autokeys.commands) add(c);

// The piano roll's own commands, in the palette while it is open (its keys work while it has focus).
for (const c of roll.commands) add({ id: `roll-${c.id}`, name: `Piano roll: ${c.name}`, ref: { commands: roll.registry, id: c.id }, when: () => !!roll.id && (!c.when || c.when()), run: () => roll.run(c.id) });

// ---- Keyboard shortcuts you choose (keymap.js, keys-ui.js) ----

const keysEditor = createKeysEditor({ commands, scopeOf: (c) => (c.ref ? 'Piano roll' : ''), toast: (t) => toast(t) });
// Buttons whose titles name their command's key follow it when it moves.
const keyTitles = [['play', 'play'], ['home', 'home'], ['rec', 'record'], ['loop', 'loop'], ['metro', 'metronome'], ['countin', 'countin'], ['auto-arm', 'automation-arm'], ['reenable', 'reenable-automation'], ['capture', 'capture-midi'], ['open', 'open'], ['save', 'save'], ['add', 'add-audio'], ['export', 'export'], ['palette-btn', 'palette'], ['session-btn', 'session'], ['mixer-btn', 'mixer'], ['browser-btn', 'browser'], ['midimap-btn', 'midi-map'], ['tempo-lane-btn', 'tempo-lane']]
  .map(([el, id]) => ({ el: $(el), c: commands.get(id) })).filter((x) => x.el && x.c).map((x) => ({ ...x, title: x.el.title, was: x.c.defaults[0] }));
function showKeyTitles() {
  for (const { el, c, title, was } of keyTitles) {
    const now = c.keys[0];
    el.title = !was ? title : now ? title.replace(was, now) : title.replace(` (${was})`, '').replace(was, '');
  }
  $('palette-btn').textContent = keyLabel(commands.get('palette').keys[0] || 'Commands');
}
commands.onKeys(showKeyTitles);

function onKey(e) {
  if (e.target.closest?.('input') && e.target !== $('palette-input')) return;
  if (!$('palette').hidden || !$('export-box').hidden || !$('audio-box').hidden || keysEditor.open) return;
  lastKey = e;
  if (midimap.key(e)) { e.preventDefault(); return; }
  if (browser.key(e)) { e.preventDefault(); return; }
  if (chainNav.key(e)) { e.preventDefault(); return; }
  if (roll.key(e)) { e.preventDefault(); return; }
  if (clipenv.key(e)) { e.preventDefault(); return; }
  if (session.key(e)) { e.preventDefault(); return; }
  if (midi.key(e, true)) { e.preventDefault(); return; }
  // A breakpoint's pending keyboard edit goes into the song before any other command runs.
  if (ui.autoFocus?.points) {
    const next = (commands.allByKey.get(keyName(e)) || []).findLast((c) => commands.available(c));
    if (next && !next.id.startsWith('auto-key-')) autokeys.commit();
  }
  if (commands.key(e)) e.preventDefault();
}
function onKeyUp(e) {
  if (session.keyUp(e)) { e.preventDefault(); return; }
  if (midi.key(e, false)) e.preventDefault();
}
document.addEventListener('keydown', onKey);
document.addEventListener('keyup', onKeyUp);

// ---- Panels in their own windows (detach.js): the mixer, devices and browser ----

const detach = createDetach({
  panels: {
    mixer: { el: () => $('mixer'), title: 'Mixer', size: { width: 1280, height: 640 }, shown: () => { if (!mixer.open) toggleMixer(); }, back: () => { if (mixer.open) toggleMixer(); }, resized: () => mixer.render() },
    devices: { el: () => $('devices'), title: 'Devices', size: { width: 1280, height: 360 }, shown: () => document.body.classList.remove('no-devices'), back: () => devices.render() },
    browser: { el: () => $('browser'), title: 'Browser', size: { width: 420, height: 820 }, shown: () => browser.setOpen?.(true), back: () => browser.setOpen?.(false) },
  },
  onKey, onKeyUp, onFrame: () => frame(), toast: (t) => toast(t),
});
const panelNames = { mixer: 'the mixer', devices: 'the devices', browser: 'the browser' };
for (const [name, key] of [['mixer', 'M'], ['devices', 'D'], ['browser', 'B']]) {
  add({ id: `window-${name}`, name: `Open ${panelNames[name]} in its own window (again: back into this one)`, keys: [`Ctrl+Alt+Shift+${key}`], run: () => detach.toggle(name) });
}

$('play').onclick = () => playOrScene();
$('tempo-lane-btn').onclick = () => commands.run('tempo-lane');
$('rec').onclick = () => commands.run('record');
$('capture').onclick = () => commands.run('capture-midi');
$('capture-auto').onclick = () => commands.run('capture-automation');
function setOverdub(on) {
  ui.overdub = on;
  $('overdub').classList.toggle('on', on);
  toast(on ? 'MIDI overdub on: recording over a MIDI clip adds to it' : 'MIDI overdub off: recording makes new clips');
}
$('overdub').onclick = () => setOverdub(!ui.overdub);
for (const [name] of L.REC_QUANTS) $('rec-quant').append(new Option(name === 'none' ? 'Rec Q off' : `Rec ${name}`, name));
$('rec-quant').onchange = () => { ui.recQuant = $('rec-quant').value; $('rec-quant').blur(); };
$('loop').onclick = () => commands.run('loop');
$('link-btn').onclick = () => commands.run('link');
$('metro').onclick = () => commands.run('metronome');
$('countin').onclick = () => commands.run('countin');
$('auto-arm').onclick = () => commands.run('automation-arm');
$('reenable').onclick = () => commands.run('reenable-automation');
$('home').onclick = () => commands.run('home');
$('open').onclick = () => commands.run('open');
$('save').onclick = () => commands.run('save');
$('add').onclick = () => commands.run('add-audio');
$('palette-btn').onclick = () => commands.run('palette');
$('export').onclick = () => commands.run('export');
$('session-btn').onclick = () => commands.run('session');
$('mixer-btn').onclick = () => commands.run('mixer');
$('browser-btn').onclick = () => commands.run('browser');

// ---- Audio: latency, and the buffer size in the desktop app ----

const msText = (v) => (v == null ? '…' : `${v.toFixed(1)} ms`);
function audioText() {
  const l = engine.latency();
  const own = l.buffer ? (l.buffer / RATE) * 1000 : 0;
  // What you hear a key or a knob after: the buffer plus what the output adds.
  return l.outMs == null && !own ? 'Audio' : msText((l.outMs || 0) + own);
}
function showAudio() {
  const l = engine.latency();
  const row = $('audio-buffer-row'), sel = $('audio-buffer');
  row.hidden = !l.buffers.length;
  if (l.buffers.length) {
    sel.replaceChildren(...l.buffers.map((b) => {
      const o = document.createElement('option');
      o.value = b;
      o.textContent = `${b} frames (${((b / RATE) * 1000).toFixed(2)} ms)`;
      o.selected = b === l.buffer;
      return o;
    }));
  }
  const parts = [];
  if (l.outMs != null) parts.push(`Output ${msText(l.outMs)}`);
  if (l.inMs != null) parts.push(`input ${msText(l.inMs)}`);
  if (l.pdc) parts.push(`plug-in delay compensation ${msText((l.pdc / RATE) * 1000)}`);
  if (l.late) parts.push(`${l.late} dropout${l.late === 1 ? '' : 's'} so far`);
  $('audio-info').textContent = parts.length ? `${parts.join(', ')}, as the ${engine.native ? 'driver' : 'browser'} reports it.` : 'Play something to measure the latency.';
  $('audio-note').textContent = engine.native
    ? 'Smaller buffers answer sooner but need more of the computer: if you hear crackles, pick a bigger one.'
    : 'The browser and the system set this latency. For the lowest, use Ripple Workspace for Windows with your interface’s ASIO driver.';
}
// Settings (the logo, the Audio button, or the palette): the audio, links to Audio and MIDI
// setup and the keyboard shortcuts, and sync.
function openSettings() { setLoopPop(false); showAudio(); $('audio-box').hidden = false; $('audio-close').focus(); }
$('audio').onclick = openSettings;
$('logo').onclick = () => commands.run('settings');
$('logo').addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.stopPropagation(); commands.run('settings'); } });
$('settings-audio-setup').onclick = () => { $('audio-box').hidden = true; commands.run('audio-setup'); };
$('settings-keys').onclick = () => { $('audio-box').hidden = true; commands.run('keys'); };
add({ id: 'returns-shown', name: 'Hide or show the return tracks (arrangement and mixer; saved with the song)', keys: ['Ctrl+Alt+Shift+H'], run: () => toggleReturns() });
add({ id: 'settings', name: 'Settings: audio, MIDI, keyboard shortcuts and sync (or click the logo)', run: openSettings });
$('audio-close').onclick = () => { $('audio-box').hidden = true; };
$('audio-box').addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Escape') $('audio-box').hidden = true; });
$('audio-buffer').onchange = async (e) => {
  const frames = Number(e.target.value);
  const r = await engine.setBuffer(frames);
  if (r?.error) toast(`The driver refused ${frames} frames: ${r.error}`);
  else toast(`Buffer: ${r?.frames ?? frames} frames`);
  showAudio();
};
setInterval(() => { const t = audioText(); if ($('audio').textContent !== t) $('audio').textContent = t; }, 1000);

// ---- Command palette ----

let paletteItems = [];
let paletteIndex = 0;
let recent = loadRecent();
function openPalette() {
  $('palette').hidden = false;
  $('palette-input').value = '';
  paletteIndex = 0;
  fillPalette();
  $('palette-input').focus();
}
// Closed, and the keys go back to the song (a hidden input keeping focus would eat them).
function closePalette() {
  $('palette').hidden = true;
  if (document.activeElement === $('palette-input')) $('palette-input').blur();
}
// Runs a command picked in the palette; it goes to the top of the recent ones.
function runPicked(c) {
  closePalette();
  if (!c) return;
  recent = pushRecent(recent, c.id);
  saveRecent(recent);
  commands.run(c.id);
}
// A name with the letters typed shown bold.
function markedName(name, q) {
  const at = new Set(q.trim() ? q.trim().split(/\s+/).flatMap((w) => matchedAt(w, name)) : []);
  const span = document.createElement('span');
  let run = '', bold = false;
  const flush = () => { if (!run) return; const n = bold ? document.createElement('b') : document.createTextNode(run); if (bold) n.textContent = run; span.append(n); run = ''; };
  [...name].forEach((ch, i) => { if (at.has(i) !== bold) { flush(); bold = at.has(i); } run += ch; });
  flush();
  return span;
}
function fillPalette() {
  const q = $('palette-input').value;
  // One entry per id (a command added twice, as Delete is for clips and devices, shows once).
  const seen = new Set();
  paletteItems = rankCommands(commands.list, q, { recent, available: (c) => commands.available(c) }).filter((c) => !seen.has(c.id) && seen.add(c.id));
  paletteIndex = Math.min(paletteIndex, Math.max(0, paletteItems.length - 1));
  const list = $('palette-list');
  const rec = new Set(recent);
  list.replaceChildren(...paletteItems.slice(0, 200).map((c, i) => {
    const li = document.createElement('li');
    li.className = `${i === paletteIndex ? 'on' : ''} ${commands.available(c) ? '' : 'off'} ${!q.trim() && rec.has(c.id) ? 'recent' : ''}`;
    li.dataset.id = c.id;
    li.append(markedName(c.name, q));
    const kbd = document.createElement('kbd');
    kbd.textContent = c.keys.map(keyLabel).join('  ');
    li.append(kbd);
    li.onpointerdown = (e) => { e.preventDefault(); runPicked(c); };
    return li;
  }));
  list.children[paletteIndex]?.scrollIntoView({ block: 'nearest' });
}
$('palette-input').oninput = () => { paletteIndex = 0; fillPalette(); };
$('palette-input').onkeydown = (e) => {
  if (e.key === 'Escape') { closePalette(); e.preventDefault(); }
  else if (e.key === 'ArrowDown') { paletteIndex = Math.min(paletteItems.length - 1, paletteIndex + 1); fillPalette(); e.preventDefault(); }
  else if (e.key === 'ArrowUp') { paletteIndex = Math.max(0, paletteIndex - 1); fillPalette(); e.preventDefault(); }
  else if (e.key === 'Enter') { runPicked(paletteItems[paletteIndex]); e.preventDefault(); }
  else if (e.key === 'PageDown' || e.key === 'PageUp') { paletteIndex = Math.max(0, Math.min(paletteItems.length - 1, paletteIndex + (e.key === 'PageDown' ? 10 : -10))); fillPalette(); e.preventDefault(); }
  e.stopPropagation();
};
$('palette-input').onblur = closePalette;

// ---- Messages ----

let toastTimer;
window.addEventListener('ripple:toast', (e) => toast(e.detail));
function toast(text) {
  pageLog.add('note', text); // what the person saw, for a problem report
  const t = $('toast');
  t.classList.remove('has-action');
  t.textContent = text;
  t.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove('show'), 2600);
}

window.addEventListener('beforeunload', (e) => { if (song.dirty) e.preventDefault(); });

// ---- Autosave and recovery (autosave.js) ----

// In the desktop app versions are files in the song's own folder (Versions/).
const autosave = new Autosave({ store: typeof indexedDB !== 'undefined' ? idbStore() : memoryStore(), session: M.newId('s'), song, folder: () => (engine.native ? projectFolder(song.room?.title) : null) });
holdSession(autosave.session);
song.onChange(() => autosave.changed());
// Hidden (another tab, minimised, closing): keep it now, while the page can still write.
document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') autosave.flush(); });
window.addEventListener('pagehide', () => autosave.flush());

// What a crashed, killed or closed page kept, the newest first, one at a time. Opened empty,
// the page brings it back at once with a "Recovered" note (Discard goes back to an empty
// song); opened with a song of its own (?demo, Flowstate's), it offers it instead.
const startQuery = new URLSearchParams(location.search);
let recoveryAsked = false;
async function offerRecovery() {
  const [r] = await autosave.pending().catch(() => []);
  const box = $('recover');
  const first = !recoveryAsked;
  recoveryAsked = true;
  const plan = recoveryPlan({
    pending: r ? [r] : [],
    opening: startQuery.has('demo') || startQuery.get('from') === 'flowstate' || !!engine.launchPath,
    untouched: first && !song.dirty && !song.undos.length && !song.clips().length,
  });
  if (plan === 'none') { box.hidden = true; return; }
  // Opens the record's song as this page's: unsaved, kept by this page before the old copy goes.
  const recover = async () => {
    const b = await autosave.load(r);
    await openText(pack({ room: b.room, items: b.items, links: b.links, comments: b.comments }, b.files), `recovered from ${when(r.savedAt)}`);
    if (!song.roomId || song.room?.id !== b.room?.id) return false;
    song.dirty = true;
    song.emit();
    await autosave.flush();
    await autosave.discard(r);
    return true;
  };
  if (plan === 'restore') {
    box.hidden = true;
    if (!(await recover())) return offerRecovery();
    box.classList.add('recovered');
    $('recover-text').textContent = `Recovered “${song.room.title}” from ${when(r.savedAt)}. It isn't saved yet.`;
    $('recover-go').textContent = 'OK';
    $('recover-discard').textContent = 'Discard';
    box.hidden = false;
    $('recover-go').onclick = () => { box.hidden = true; box.classList.remove('recovered'); offerRecovery(); };
    $('recover-discard').onclick = async () => {
      if (!confirm(`Discard the recovered “${song.room.title}”? It can't be recovered after this.`)) return;
      box.hidden = true;
      box.classList.remove('recovered');
      await autosave.saved();
      song.newSong();
      view.fit(0);
      offerRecovery();
    };
    return 'restore';
  }
  $('recover-text').textContent = `Recover unsaved changes to “${r.title}” from ${when(r.savedAt)}?`;
  $('recover-go').textContent = 'Recover';
  $('recover-discard').textContent = 'Discard';
  box.hidden = false;
  $('recover-go').onclick = async () => {
    if (song.dirty && !confirm('Recovering replaces the open song, which has unsaved changes. Recover anyway?')) return;
    box.hidden = true;
    await recover();
    offerRecovery();
  };
  $('recover-discard').onclick = async () => {
    if (!confirm(`Discard the unsaved changes to “${r.title}” from ${when(r.savedAt)}? They can't be recovered after this.`)) return;
    box.hidden = true;
    await autosave.discard(r);
    offerRecovery();
  };
}

// ---- Project versions (autosave.js) ----

async function fillVersions() {
  const list = $('versions-list');
  const vs = await autosave.versions().catch(() => []);
  list.replaceChildren();
  if (!vs.length) {
    const li = document.createElement('li');
    li.className = 'empty';
    li.textContent = 'No versions yet: name one and save it.';
    list.append(li);
  }
  for (const v of vs) {
    const li = document.createElement('li');
    li.dataset.id = v.id;
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = v.name;
    const at = document.createElement('span');
    at.className = 'when';
    at.textContent = when(v.savedAt);
    const restore = document.createElement('button');
    restore.className = 'restore';
    restore.textContent = 'Restore';
    restore.onclick = () => restoreVersion(v.id);
    const del = document.createElement('button');
    del.className = 'ghost delete';
    del.textContent = '✕';
    del.title = 'Delete this version';
    del.onclick = async () => { if (confirm(`Delete the version “${v.name}”?`)) { await autosave.deleteVersion(v.id); fillVersions(); } };
    li.append(name, at, restore, del);
    list.append(li);
  }
  $('version-name').placeholder = `Version ${vs.length + 1}`;
}
async function openVersions() {
  $('versions-box').hidden = false;
  await fillVersions();
  $('version-name').focus();
}
async function saveVersion(name = $('version-name').value) {
  await song.keepPluginStates();
  await song.keepAraArchives();
  const v = await autosave.saveVersion(name);
  if (!v) return toast('Nothing to keep yet');
  $('version-name').value = '';
  toast(`Saved version “${v.name}”`);
  if (!$('versions-box').hidden) fillVersions();
  return v;
}
async function restoreVersion(id) {
  const v = await autosave.loadVersion(id);
  if (!v) return toast('That version is gone');
  if (await song.restoreVersion(v)) toast(`Restored “${v.name}” (Undo brings back what was there)`);
}
$('version-save').onclick = () => saveVersion();
$('versions-close').onclick = () => { $('versions-box').hidden = true; };
$('versions-box').addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Escape') $('versions-box').hidden = true; if (e.key === 'Enter' && e.target.id === 'version-name') saveVersion(); });

// ---- Start ----

// The first run (firstrun.js): audio and MIDI, then a template (templates/); the tour and
// What's new, also from the palette. Empty views say what to do (empty.js).
async function openTemplate(id, ask = false) {
  const tpl = templateOf(id);
  if (!tpl) return false;
  if (ask && song.dirty && !confirm('Start a new song? Unsaved changes will be lost.')) return false;
  autosave.saved();
  await engine.start();
  if (tpl.build) await song.open(buildTemplate(id));
  else { song.newSong(); await song.sync(); }
  ui.sel = new Set();
  view.fit(L.endOf(song.clips()));
  view.scrollY = 0;
  if (!!tpl.session !== session.open) toggleSession();
  // A Live set is all Session: it opens full, every scene and the mixer in view, and its first
  // Space (or ▶) launches the first scene.
  if (tpl.session) { document.body.classList.add('session-full'); $('session-full-btn')?.classList.add('on'); }
  const first = tpl.session && L.sessionOf(song.room).scenes[0];
  sceneOnPlay = first ? { room: song.room.id, scene: first.id } : null;
  toast(tpl.hint || tpl.name);
  return true;
}
// { room, scene } while a template's first Space should launch a scene rather than play the
// Arrangement; anything played or launched first takes its place.
let sceneOnPlay = null;
function playOrScene() {
  if (sync.following()) return toast(FOLLOWING);
  const s = sceneOnPlay;
  sceneOnPlay = null;
  if (s && !ui.playing && song.room?.id === s.room && L.sessionOf(song.room).scenes.some((x) => x.id === s.scene)) return session.launchSceneOf(s.scene);
  return playStop();
}
const firstRun = createFirstRun({ engine, midi, toast: (t) => toast(t), openTemplate });
// The browser's chosen output, once its engine runs.
const startEngine = engine.start.bind(engine);
engine.start = async (...a) => { await startEngine(...a); await firstRun.applyOutput(); };
add({ id: 'tour', name: 'Take the tour', run: () => firstRun.tour() });
add({ id: 'whats-new', name: 'What’s new', run: () => firstRun.news() });
add({ id: 'audio-setup', name: engine.native ? 'Audio and MIDI setup…' : 'Audio output and MIDI…', run: () => firstRun.open({ only: 'audio' }) });
// Stop all sound (panic) and Restart audio: the ways back when the sound sticks, without
// closing the app. The engine does the work (ripple-native: notes released, effects' tails
// cleared; the device closed and opened again, the song carrying on).
async function stopAllSound() {
  if (ui.playing) await playStop(); // a recording ends as with Stop
  const r = await engine.stopAllSound();
  toast(engine.native ? `Stopped all sound${r?.renewed ? `: ${r.renewed} effect${r.renewed === 1 ? '' : 's'} cleared` : ''}` : 'Stopped all sound');
}
add({ id: 'stop-all-sound', name: 'Stop all sound (panic): stop, release every note, clear the effects’ tails', keys: ['Ctrl+.'], run: stopAllSound });
add({
  id: 'restart-audio', name: 'Restart audio: close the audio device and open it again (the song stays)', keys: ['Ctrl+Alt+Shift+R'], when: () => !!engine.native,
  run: async () => {
    toast('Restarting audio…');
    const r = await engine.restartAudio();
    toast(r?.error ? `Audio didn’t restart: ${r.error}` : `Audio restarted: ${r?.name || 'the device'} is open`);
  },
});
// Report a problem (report.js): a zip of the logs, settings, plug-ins and song, saved here.
const reporter = createReporter({ song, engine, midi, toast: (t) => toast(t) });
add({ id: 'report-problem', name: 'Report a problem: save a zip of the logs, settings, plug-ins and song', run: () => reporter.run() });
add({ id: 'new-from-template', name: 'New song from a template…', run: () => firstRun.open({ at: 'start' }) });
for (const t of TEMPLATES) add({ id: `template-${t.id}`, name: `New song: ${t.name}`, run: () => openTemplate(t.id, true) });
const emptyStates = createEmptyStates({ song, commands, stage: $('stage'), session: $('session'), devices: $('devices'), browser: $('browser') });

// The top bar fits the window (the "⋯" menu takes what has no room); the Bin shows when it has
// something to show.
barLayout = createLayout();
add({ id: 'show-bin', name: 'Show or hide the Bin (recordings from Flowstate)', run: () => toast(barLayout.toggleBin() ? 'The Bin shows' : 'The Bin is hidden') });

// The keys chosen on this computer, now that every command is in (keymap.js).
commands.applyOverrides(loadOverrides());

song.newSong();
view.fit(0);
// ?demo opens the sample song from core/samples.
if (new URLSearchParams(location.search).has('demo')) {
  fetch('../../core/samples/demo.briktion').then((r) => r.text()).then((t) => openText(t, 'demo.briktion'));
}
// ?from=flowstate: Flowstate opened this window and hands its song over.
handoff.listen(window, ({ text }) => { barLayout.handoff(); openText(text, 'from Flowstate'); });
// A .ripple file opened from Explorer (the desktop app's command line): opened at once.
engine.launchSong?.().then((m) => m && openedSong(m));
// A song brought back after a crash comes first: the first-run flow waits for another start.
offerRecovery().then((plan) => { if (plan !== 'restore') firstRun.start(); }, () => firstRun.start());
window.ripple = { testEdit: (label, fn) => jsEdit(song, label, fn), song, engine, view, commands, keysEditor, tracks: tracksUi, detach, ui, roll, session, mixer, autosave, versions: { save: saveVersion, restore: restoreVersion, open: openVersions }, freezing: { freeze, unfreeze, flatten }, midi, midimap, browser, autorec, timeline, L, clipenv, arrange, autokeys, convert, info, help, retLanes, chainNav, firstRun, emptyStates, reporter }; // for the console and the browser test
window.ripple.layout = barLayout;
