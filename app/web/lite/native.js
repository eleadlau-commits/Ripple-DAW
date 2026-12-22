// The engine in Ripple Lite's desktop app (engine/crates/ripple-desktop): the native engine on
// the audio interface (ASIO) instead of the browser's AudioWorklet. The page sends the same
// messages; they go to the app with window.ipc.postMessage, and answers and status come back
// through window.__ripple. Audio for clips goes up as raw floats (POST /sample) and finished
// takes come down the same way (GET /takes). See engine.js for the shared part.

import { EngineLink, RATE, RETURNS, keepPads } from './engine.js';
import { sessionView, RETURN_LANE } from './mixwasm.js';
import { pdHash } from '../../../core/devices/pd-patch.js';

// True inside the desktop app.
export const isNative = () => typeof window !== 'undefined' && !!window.__RIPPLE_NATIVE__ && !!window.ipc;

// [frames: u32][left: f32 × frames][right: f32 × frames], little-endian.
export function packSample(left, right) {
  const n = left.length;
  const buf = new ArrayBuffer(4 + 8 * n);
  new DataView(buf).setUint32(0, n, true);
  new Float32Array(buf, 4, n).set(left);
  new Float32Array(buf, 4 + 4 * n, n).set(right);
  return buf;
}

// [count: u32] then per take [track: u32][start: f64][frames: u32][left][right].
export function unpackTakes(buf) { return readTakes(buf).takes; }

// The takes, then (the desktop app's GET /takes, gaps-found 5) [length: u32] and JSON of what
// the recording lost and why: { dropped, missed, note }. `about` is {} where there is none.
export function readTakes(buf) {
  const v = new DataView(buf);
  const takes = [];
  let at = 4;
  for (let i = v.getUint32(0, true); i > 0; i--) {
    const track = v.getUint32(at, true);
    const start = v.getFloat64(at + 4, true);
    const n = v.getUint32(at + 12, true);
    at += 16;
    const left = new Float32Array(buf.slice(at, at + 4 * n));
    const right = new Float32Array(buf.slice(at + 4 * n, at + 8 * n));
    at += 8 * n;
    takes.push({ track, start, left, right });
  }
  let about = {};
  if (at + 4 <= buf.byteLength) {
    const n = v.getUint32(at, true);
    try { about = JSON.parse(new TextDecoder().decode(new Uint8Array(buf, at + 4, Math.min(n, buf.byteLength - at - 4)))) || {}; } catch { about = {}; }
  }
  return { takes, about };
}

export class NativeLink extends EngineLink {
  constructor(opts) {
    super(opts);
    this.native = true;
    this.asks = new Map(); // answer type → queue of resolvers
  }

  async start(base = '') {
    if (this.ctx) return;
    // Only for decoding files and making buffers: the sound comes from the native engine, so no
    // live audio device is opened here (it could fight the ASIO driver for the interface).
    this.ctx = new OfflineAudioContext(2, 1, RATE);
    window.__ripple = (m) => this.receive(m);
    this.wasm = await fetch(`${base}ripple_wasm.wasm`).then((r) => r.arrayBuffer()); // exports and warping
  }

  now() { return performance.now() / 1000; }

  // The interface's latency as its driver reports it, and the buffer size.
  latency() {
    const a = this.status.audio;
    const buffer = a?.buffer ?? window.__RIPPLE_NATIVE__?.buffer;
    return { outMs: a?.outMs ?? null, inMs: a?.inMs ?? null, buffer, buffers: window.__RIPPLE_NATIVE__?.buffers || [], late: a?.late || 0, pdc: this.status.pdc || 0 };
  }

  // The interface's output channels (2 and more: the pairs past 1/2 take Ext. Out and Cue Out).
  outputs() { return this.status.audio?.outputs || 2; }
  // Where a track or return plays instead of the master: the interface's pair `pair` (1: outputs
  // 3/4, ...; 0: the master).
  extOut(lane, pair) { this.send({ type: 'extout', track: lane, pair: pair | 0 }); }
  // Where previews and the metronome play (Cue Out): a pair, or 0 for 1/2.
  cueOut(pair) { this.send({ type: 'cueout', pair: pair | 0 }); }

  // The spectrum comes with the status while the analyser shows.
  showSpectrum(on) {
    if (this.spectrumOn === on) return;
    this.spectrumOn = on;
    this.send({ type: 'spectrum', on });
  }
  async spectrum() { return this.status.spectrum ? Float32Array.from(this.status.spectrum) : null; }
  // A Spectrum's or Tuner's probe (1..PROBES) as engine.js probe() gives it: the status carries
  // the probes asked for in the last two seconds (the app reads and analyses them).
  async probe(p) {
    if (!(p > 0)) return null;
    const now = performance.now();
    this.probesAsked ||= new Map();
    this.probesAsked.set(p - 1, now);
    for (const [i, t] of this.probesAsked) if (now - t > 2000) this.probesAsked.delete(i);
    const ids = [...this.probesAsked.keys()].sort((a, b) => a - b);
    if (ids.join(',') !== this.probesKey) { this.probesKey = ids.join(','); this.send({ type: 'probes', ids }); }
    const got = (this.status.probes || []).find((x) => x.id === p - 1);
    return got ? { bands: Float32Array.from(got.bands), pitch: got.pitch || [0, 0] } : null;
  }

  // A CV device's or MIDI Monitor's board slot (1..32) as engine.js cvBoard() gives it: the
  // status carries the slots asked for in the last two seconds.
  async cvBoard(slot) {
    if (!(slot > 0)) return null;
    const now = performance.now();
    this.cvAsked ||= new Map();
    this.cvAsked.set(slot - 1, now);
    for (const [i, t] of this.cvAsked) if (now - t > 2000) this.cvAsked.delete(i);
    const ids = [...this.cvAsked.keys()].sort((a, b) => a - b);
    if (ids.join(',') !== this.cvKey) { this.cvKey = ids.join(','); this.send({ type: 'cvboards', ids }); }
    const got = (this.status.cvBoards || []).find((x) => x.id === slot - 1);
    return got ? Float32Array.from(got.words) : null;
  }

  // Whether the app opens the MIDI keyboards itself (so the page's Web MIDI stays out of it).
  nativeMidi() { return this.status.midi != null; }

  // The tracks the app's MIDI input plays (the armed instrument tracks); sent when it changes.
  midiTargets(tracks) {
    const key = tracks.join(',');
    if (key === this.midiKey) return;
    this.midiKey = key;
    this.send({ type: 'miditargets', tracks });
  }

  // The messages mapped to the page's controls: the app's MIDI input moves those and doesn't
  // play them. `maps`: each one's type, channel and device, so only those are swallowed. Sent
  // when they change.
  midiMapped(ccs, notes, maps = null) {
    const key = JSON.stringify([ccs, notes, maps]);
    if (key === this.mappedKey) return;
    this.mappedKey = key;
    this.send(maps ? { type: 'midimapped', ccs, notes, maps } : { type: 'midimapped', ccs, notes });
  }

  // MPE input on or off for the app's MIDI inputs (ripple-native mpe.rs).
  midiMpe(on) { this.send({ type: 'midimpe', on: !!on }); }

  // One message to the MIDI output named `device` (a grid controller's lights).
  midiOut(device, data) { this.send({ type: 'midiout', device, data: [...data] }); }
  // A grid controller's pads as notes, played by the app itself (ripple-native surface.rs):
  // `pads` [[pad note, note it plays]...] (none: the pads play nothing), on `tracks`.
  surfacePads(device, pads, tracks) { this.send({ type: 'surfacepads', device, pads, tracks }); }
  // A frame for Push 2's display (push-display.js), written over USB by ripple-native push_display.rs.
  pushDisplay(data) { this.send({ type: 'pushdisplay', data }); }
  // Sync: the outputs that get MIDI clock (names; none: off), and Link on or off.
  sync(settings) { this.send({ type: 'sync', ...settings }); }
  // The song's tempo for Link's session.
  linkTempo(bpm) { this.send({ type: 'linktempo', bpm }); }
  // The Tempo Follower listening to input `channel` (0 is input 1), or off (null).
  tempoFollow(channel) { this.send({ type: 'tempofollow', channel: Number.isInteger(channel) ? channel : null }); }

  // Opens the interface again with another buffer size; resolves with { frames, error }.
  setBuffer(frames) { return this.ask({ type: 'buffer', frames }); }
  // Stop all sound: as the browser's, and the app makes every audio effect afresh (ripple-native
  // Backend::stop_all_sound): { renewed }.
  stopAllSound() { super.stopAllSound(); return this.ask({ type: 'panic' }); }
  // Restart audio: the app closes the audio device and opens it again, the song kept:
  // { name, route, error }.
  restartAudio() { return this.ask({ type: 'restartaudio' }); }

  send(m) {
    window.ipc.postMessage(JSON.stringify(m));
  }
  ready() { return true; }
  // The desktop engine's side keeps plug-ins, ARA documents and devices by lane of its own: a
  // renumbering resyncs every renumbered track there (as before M25's referee).
  canRelane() { return false; }
  // Which lane's devices the status's CPU row is for (engine.js cpuWatch).
  cpuWatch(lane) {
    lane = lane ?? null;
    if (this.cpuWatched === lane) return;
    this.cpuWatched = lane;
    this.send({ type: 'cpuwatch', lane });
  }
  sendDevices(lane, m) { this.send({ type: 'devices', track: lane, ...m }); }

  // Patch devices' patches (core/devices/pd-*.js) go ahead of the devices and instruments that
  // name them by number (EngineLink's devices and synth3 call this): the app keeps each by its
  // number (ripple-native Msg::Pdpatch), once. Pd is always inside the app.
  sendPatches(texts) {
    this.pdSent ||= new Set();
    for (const text of texts) {
      if (typeof text !== 'string' || !text) continue;
      const h = pdHash(text);
      if (this.pdSent.has(h)) continue;
      this.pdSent.add(h);
      this.send({ type: 'pdpatch', text });
    }
  }
  pdStatus() { return 'ready'; }
  // Every loaded patch's console (ripple-native Msg::Pdconsole).
  pdConsole() { return this.ask({ type: 'pdconsole' }).then((m) => m?.list || []); }

  // ---- Save, Save As and Open: the app's own file windows and project folders ----
  // (ripple-native project.rs: a song is a folder with its song file and its Media.)

  // Where a save goes: the open project (`asNew` false and the song saved before), else the
  // Save window asks. { path, name, media: [ids the folder has] } or { cancelled } / { error }.
  saveTarget(asNew, title) { return this.ask({ type: 'savetarget', as: !!asNew, title: title || '' }); }
  // Writes the song's text where saveTarget said. { path, name } or { missing: [ids] } (the
  // folder lacks audio the text left out: save again with it); throws when the disk refused.
  async writeSong(text) {
    const r = await fetch('/save', { method: 'POST', body: text });
    if (r.status === 409) return r.json();
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  // The Open window: { path, name, project, missing, text } (the song with its media), or
  // { cancelled } / { error }.
  async openSong() { return this.songText(await this.ask({ type: 'opensong' })); }
  // The text of the song the app just read (GET /song), with its answer.
  async songText(m) {
    if (m.cancelled || m.error) return m;
    const r = await fetch('/song');
    if (!r.ok) return { error: await r.text() };
    return { ...m, text: await r.text() };
  }
  // The title bar (the song's name, marked while unsaved) and which saved song is open; sent
  // when it changes. Closing the window with unsaved changes asks first.
  docState(name, dirty, file) {
    const key = JSON.stringify([name, !!dirty, file]);
    if (key === this.docKey) return;
    this.docKey = key;
    this.send({ type: 'doc', name, dirty: !!dirty, file: file || null });
  }
  // Closes the app (after saving on the way out).
  closeApp() { this.send({ type: 'close' }); }

  // A .ripple file opened from Explorer (the app's command line): its path, and once the same
  // answer as openSong's (GET /launch opens it as the Open window does: a project's media from
  // its Media folder); null when the app started without one.
  get launchPath() { return window.__RIPPLE_NATIVE__?.openPath || null; }
  async launchSong() {
    if (!this.launchPath) return null;
    const name = this.launchPath.split(/[\\/]/).pop();
    const r = await fetch('/launch');
    if (!r.ok) return { error: await r.text(), name };
    return this.songText({ name, ...(await r.json()) });
  }

  // Sends a message and waits for the answer of type `type`.
  ask(m, type = m.type) {
    return new Promise((resolve) => {
      if (!this.asks.has(type)) this.asks.set(type, []);
      this.asks.get(type).push(resolve);
      this.send(m);
    });
  }

  receive(m) {
    if (m.type === 'status') {
      // What plug-ins changed themselves (their windows, their audio halves): every status.
      if (m.edits?.length) this.onPluginEdits?.(m.edits);
      // Sandboxed plug-ins whose process crashed ([[track, slot]]): told when the list changes.
      const crashed = JSON.stringify(m.crashed || []);
      if (crashed !== (this.crashedKey || '[]')) { this.crashedKey = crashed; this.onPluginsCrashed?.(m.crashed || []); }
      // Isolated patches whose process crashed (their numbers, hex): told when the list changes.
      const pdCrashed = JSON.stringify(m.pdCrashed || []);
      if (pdCrashed !== (this.pdCrashedKey || '[]')) { this.pdCrashedKey = pdCrashed; this.onPatchesCrashed?.(m.pdCrashed || []); }
      // Sandboxed plug-ins that came late (M26): [[track, slot, late blocks, blocks]].
      this.pluginLate = m.late || [];
      // ARA plug-ins' edits so far (a count): one made in a plug-in's window changes the song.
      const araEdits = m.ara?.edits ?? 0;
      if (this.araEdits != null && araEdits > this.araEdits) this.onAraEdits?.();
      this.araEdits = araEdits;
      if ((m.seq || 0) !== this.seq) return;
      this.status.position = m.position;
      this.status.at = this.now();
      this.status.peaks = m.peaks;
      this.status.master = m.master;
      this.status.reductions = m.reductions;
      this.status.pads = keepPads(this.status, m.pads || []);
      this.status.returns = m.returns;
      this.status.masterReductions = m.masterReductions || [0, 0];
      this.status.pdc = m.pdc || 0; // frames the plug-ins' compensated delays add
      // Unmeasured loudness: -Infinity from the worklet, null from the desktop app.
      this.status.loudness = (m.loudness || [null, null, null]).map((v) => (v == null ? -Infinity : v));
      this.status.counting = m.counting || 0;
      this.status.retimed = m.retimed || 0;
      // The CPU meters (cpumeter.js): { load, tracks, inst, returns, master, watch, row }.
      this.status.cpu = m.cpu || null;
      // Each track in the session: [lane, then mixwasm.js sessionView's numbers]; the others idle.
      this.status.session = Array.from({ length: this.tracks }, () => null);
      // A return's (its envelope clips) on lane RETURN_LANE + r.
      this.status.returnSession = Array.from({ length: RETURNS }, () => null);
      for (const row of m.session || []) {
        if (row[0] >= RETURN_LANE) this.status.returnSession[row[0] - RETURN_LANE] = sessionView(row, 1);
        else this.status.session[row[0]] = sessionView(row, 1);
      }
      if (m.audio) this.status.audio = m.audio;
      this.status.spectrum = m.spectrum || null;
      this.status.probes = m.probes || [];
      this.status.cvBoards = m.cvBoards || [];
      // Native MIDI input ({ devices }), or null where the app has none (Web MIDI then).
      this.status.midi = m.midi ?? null;
      // MIDI outputs, whether clock goes out, and Link ({ enabled, peers, bpm }).
      this.status.sync = m.sync ?? null;
      // The External devices' meters and pings, and the interface's channels (external.rs).
      this.status.external = m.external ?? null;
      for (const fn of this.listeners) fn(this.status);
      return;
    }
    if (m.type === 'error') { console.error(m.message); return; }
    // A sandboxed plug-in's window didn't open in its sandbox ({ track, slot, message }).
    if (m.type === 'editorfailed') { this.onEditorFailed?.(m); return; }
    if (m.type === 'saveandclose') { this.onSaveAndClose?.(); return; }
    if (m.type === 'renderprogress') { this.onRenderProgress?.(m.p); return; }
    // A note from a MIDI keyboard the app opened itself: already playing; told for recording.
    if (m.type === 'midiin') { this.onMidiIn?.(m); return; }
    // A controller from the app's MIDI input (played already, unless mapped): for mapping.
    if (m.type === 'midicc') { this.onMidiControl?.(m); return; }
    // MIDI clock from the app's inputs ({ device, data, t }), to follow (midiclock.js).
    if (m.type === 'midiclock') { this.onMidiClock?.(m); return; }
    // Link moved the tempo or the transport ({ bpm?, playing? }).
    if (m.type === 'link') { this.onLink?.(m); return; }
    if (m.type === 'tempofollow') { this.onTempoFollow?.(m); return; }
    const q = this.asks.get(m.type);
    if (q?.length) q.shift()(m);
  }

  async addSample(buffer) {
    await this.start();
    const left = buffer.getChannelData(0);
    const right = buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : left;
    const r = await fetch('/sample', { method: 'POST', body: packSample(left, right) });
    return (await r.json()).id;
  }

  async play() {
    await this.start();
    this.status.at = this.now();
    this.status.playing = true;
    this.send({ type: 'play' });
  }

  // The interface is always running: no audio context to wake.
  audition(track, pitch, velocity) { this.send({ type: 'audition', track, pitch, velocity }); }

  // The interface's inputs are open already (ASIO), lined up for its latency by the app.
  async openInput() {
    await this.start();
    this.input ||= { stream: null, channels: 2, latency: 0 };
    return this.input;
  }

  // The finished takes. With `end` recording ends with the hand-out (the app turns the record
  // switch off and waits for the engine to have), so a take is never cut by the `record`
  // message arriving after this request. `note`: why audio was lost, in words, if it was.
  async takes({ end = false } = {}) {
    const r = await fetch(end ? '/takes?end=1' : '/takes');
    const { takes, about } = readTakes(await r.arrayBuffer());
    return { takes, dropped: about.dropped || 0, note: about.note || null };
  }

  // An export through this engine, plug-ins and all: `messages` describe the song from a fresh
  // start (song.offlineMessages), rendered from frame `start` for `frames` frames on the app's
  // own thread and kept there (render.js toTargetNative). Resolves with the frames.
  // With `stems` (tracks; return r as RETURN_LANE + r) each is tapped after its fader in the
  // same pass, to fetch with stem(i). With `realtime` (a song that plays hardware: core/lite.js
  // rendersHardware) it plays through the audio interface in real time instead
  // (ripple_native::export::render_realtime), as long as the song; cancelRender() stops it.
  async renderKeep(messages, start, frames, progress = () => {}, stems = [], { realtime = false } = {}) {
    this.onRenderProgress = progress;
    const done = await this.ask({ type: 'render', messages, start, frames, ...(stems.length ? { stems } : {}), ...(realtime ? { realtime: true } : {}) })
      .finally(() => { this.onRenderProgress = null; });
    if (done.error) throw new Error(done.error);
    return done.frames;
  }
  // Stops a real-time render: its renderKeep fails with "cancelled".
  cancelRender() { this.send({ type: 'rendercancel' }); }

  // A pass over the kept render, run natively: through the master chain `chain` (masterfx and
  // master messages; none: as it is), or normalized to -0.3 dBFS; with `keep` the result
  // replaces the render. Resolves with what it measured: { lufs, truePeak, peak }.
  async masterPass({ chain = [], keep = false, normalize = false } = {}) {
    const m = await this.ask({ type: 'masterpass', chain, keep, normalize });
    if (m.error) throw new Error(m.error);
    // -inf (too quiet or short to measure) travels as null.
    return { lufs: m.lufs ?? -Infinity, truePeak: m.truePeak ?? 0, peak: m.peak ?? 0 };
  }

  // The kept render, fetched once: left and right are views on the one buffer (transfer
  // `buffer` to a worker as it is).
  async rendered() {
    const buffer = await (await fetch('/render')).arrayBuffer();
    const n = new DataView(buffer).getUint32(0, true);
    return { left: new Float32Array(buffer, 4, n), right: new Float32Array(buffer, 4 + 4 * n, n), buffer };
  }

  // Stem i of the kept render (renderKeep's `stems`), fetched once, as rendered() is.
  async stem(i) {
    const buffer = await (await fetch(`/stem?i=${i}`)).arrayBuffer();
    const n = new DataView(buffer).getUint32(0, true);
    return { left: new Float32Array(buffer, 4, n), right: new Float32Array(buffer, 4 + 4 * n, n), buffer };
  }

  // ---- The browser's Places: folders the person added (the app keeps the list) ----

  // The folders, as paths.
  async places() { await this.start(); return (await this.ask({ type: 'places' })).list || []; }
  // The system's folder picker; resolves with { list, path } (path: the folder added, or null).
  async addPlace() { await this.start(); const m = await this.ask({ type: 'addplace' }); return { list: m.list || [], path: m.path || null }; }
  async removePlace(path) { await this.start(); return (await this.ask({ type: 'removeplace', path }, 'places')).list || []; }
  // A folder's sub-folders and audio files: [{ name, dir, size }]. Throws if it can't be read.
  async listDir(path) {
    await this.start();
    const m = await this.ask({ type: 'listdir', path });
    if (m.error) throw new Error(m.error);
    return m.entries || [];
  }
  // An audio file's bytes from a place (to copy into the song, or to preview).
  async readFile(path) {
    const r = await fetch(`/file?path=${encodeURIComponent(path)}`);
    if (!r.ok) throw new Error(`${path.split(/[\\/]/).pop()} could not be read`);
    return new Uint8Array(await r.arrayBuffer());
  }

  // ---- VST3 plug-ins ----

  // [{ path, cid, name, vendor, categories, instrument }]
  async plugins() { await this.start(); return (await this.ask({ type: 'plugins' })).list; }
  // slot: -1 the instrument, 0..3 effects. No path empties it. state: bytes from pluginState.
  // inApp: run in the app even while plug-ins run in sandboxes (the plug-in's own opt-out).
  setPlugin(track, slot, path = null, cid = null, state = null, inApp = false) {
    return this.ask({ type: 'plugin', track, slot, path, cid, state: state ? [...state] : null, ...(inApp ? { inApp: true } : {}) });
  }
  // Whether plug-ins loaded from now on run each in a sandbox of its own (crash isolation).
  sandbox(on) { this.send({ type: 'sandbox', on: !!on }); }
  // Isolate patches: each Pd patch in a process of its own, moved while it plays ({ failed }).
  pdIsolate(on) { return this.ask({ type: 'pdisolate', on: !!on }); }
  // Restarts the crashed copies of a patch (its 16 hex digits): { restarted } or { error }.
  pdRestart(hash) { return this.ask({ type: 'pdrestart', hash }); }
  // Opens the plug-in's own window (the app makes it; nothing comes back).
  editor(track, slot) { this.send({ type: 'editor', track, slot }); }
  async params(track, slot) { return (await this.ask({ type: 'params', track, slot })).list; }
  param(track, slot, id, value) { return this.ask({ type: 'param', track, slot, id, value }); }
  // Automates a plug-in's parameter: points [[frame, 0..1], ...], none to stop.
  pluginAutomation(track, slot, id, points) { this.send({ type: 'pluginauto', track, slot, id, points }); }
  // ---- ARA (ara.js): plug-ins such as Melodyne that play and edit a track's clips ----

  // The tracks whose clips ARA plug-ins play: { tracks: [{ track, slot, name, color, clips }],
  // bpm, beats }.
  ara(m) { this.send({ type: 'ara', ...m }); }
  // Every ARA document's archive (its plug-in's edits): [{ factory, name, archive, data }]
  // (data base64).
  async araArchives() { return (await this.ask({ type: 'araarchive' })).list || []; }
  // An archive from the song (base64), restored once its clips are there.
  araLoad(factory, archive, data) { this.send({ type: 'araload', factory, archive, data }); }
  // Another song: the documents go with their plug-ins.
  araClear() { this.send({ type: 'araclear' }); }

  async pluginState(track, slot) {
    const s = (await this.ask({ type: 'state', track, slot })).state;
    return s ? new Uint8Array(s) : null;
  }
}

// Collects the messages a NativeLink would send, for an offline engine (an export): what
// needs an answer is answered at once with nothing.
export class MessageRecorder extends NativeLink {
  constructor(live) {
    super({});
    this.messages = [];
    this.live = live;
  }
  send(m) { this.messages.push(m); }
  ask(m) { this.messages.push(m); return Promise.resolve({}); }
  // Audio is the live engine's: the offline one shares it.
  addSample(buffer) { return this.live.addSample(buffer); }
  stretch(...a) { return this.live.stretch(...a); }
  warpRender(...a) { return this.live.warpRender(...a); }
  transients(...a) { return this.live.transients(...a); }
  autoWarp(...a) { return this.live.autoWarp(...a); }
  bufferOf(...a) { return this.live.bufferOf(...a); }
  async start() {}
}
