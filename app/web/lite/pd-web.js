// Patch devices in the browser's engine (Pure Data: pd-bridge.js): what EngineLink (engine.js)
// does for them, kept here.
//
// - sendPatches(texts): each patch's text goes to the engine once, ahead of the devices that
//   name it by number. The first time a song needs a patch the page fetches ripple_pd.wasm,
//   compiles it and hands it to the worklet; until it is there, the messages for the engine wait
//   (in order), so the devices that follow find Pd ready and their patches load.
// - pdStatus(): 'none' (no patch yet), 'loading', 'ready', or 'missing' (not built, or it
//   failed: patches then pass their sound through), and pdError.
// - pdConsole(): every loaded patch's console ([{ hash, errors, text, allocating, dropped }]),
//   asked of the engine.
// - pdJob(texts): what an offline render needs to play the song's patches (render.js).
//
// The desktop's engine (native.js) has Pd inside and keeps its own sendPatches.

import * as L from '../../../core/lite.js';
import { roomOf } from '../../../core/model.js';
import { patchSource } from '../../../core/devices/pd-patch.js';

export { patchSource };

const PATCH_KINDS = ['pdEffect', 'pdMidi', 'pdInstrument'];

// The patches in a chain as the engine is given them (racks' chains included): each one's
// text with the abstractions it carries (patchSource).
export function patchTexts(devices) {
  const out = [];
  for (const d of L.flatDevices(devices || [])) { const s = patchSource(d.patch); if (s) out.push(s); }
  return out;
}

// Every patch in the song: [{ lane, id (the device's), kind, settings }], tracks, returns and
// the master alike, racks' chains included (a track's own instrument is its chain's first
// device, kept as one with the track's settings).
export function songPatches(world, roomId) {
  const room = roomOf(world, roomId);
  if (!room) return [];
  const owners = [
    ...L.tracksOf(world, roomId),
    ...L.returnsOf(room).map((r, i) => ({ ...r, lane: L.RETURN_LANE + i })),
    { ...L.masterTrack(room), lane: L.MASTER_LANE },
  ];
  const out = [];
  for (const t of owners) {
    for (const d of L.flatDevices(t.devices || [])) if (PATCH_KINDS.includes(d.kind)) out.push({ lane: t.lane, id: d.id, kind: d.kind, settings: d });
  }
  return out;
}

// What a render job carries for the song's patches: { wasm (Pd's bytes), texts }, or null when
// the song has none (or Pd isn't built).
export async function pdJobOf(engine, world, roomId) {
  const texts = [...new Set(songPatches(world, roomId).map((e) => patchSource(e.settings.patch)).filter(Boolean))];
  if (!texts.length || !engine?.pdBytes) return null;
  const wasm = await engine.pdBytes();
  return wasm ? { wasm, texts } : null;
}

export function installPd(cls) {
  const p = cls.prototype;

  p.pdBytes = function pdBytes() {
    this.pdFetch ||= fetch(`${this.base ?? ''}ripple_pd.wasm`).then((r) => (r.ok ? r.arrayBuffer() : null)).catch(() => null);
    return this.pdFetch;
  };

  p.pdStatus = function pdStatus() { return this.pdState || 'none'; };

  p.sendPatches = function sendPatches(texts) {
    this.pdSent ||= new Set();
    const fresh = [...new Set(texts)].filter((t) => typeof t === 'string' && t && !this.pdSent.has(t));
    if (!fresh.length) return;
    // Before the engine runs: sent when it starts, ahead of the devices that play them.
    if (!this.node) { for (const t of fresh) (this.pdWaiting ||= new Set()).add(t); return; }
    if (!this.pdState) this.pdLoad();
    for (const text of fresh) {
      this.pdSent.add(text);
      this.send({ type: 'pdpatch', text });
    }
  };

  // Fetches and compiles Pd, hands it to the worklet, then lets the waiting messages go.
  p.pdLoad = function pdLoad() {
    this.pdState = 'loading';
    this.pdHold = true;
    const node = this.node;
    const ready = new Promise((resolve) => { this.pdReady = resolve; });
    this.pdLoading = (async () => {
      const bytes = await this.pdBytes();
      let module = null;
      if (bytes) {
        try { module = await WebAssembly.compile(bytes); } catch (e) { this.pdError = String(e?.message || e); }
      }
      if (module) {
        // A compiled module crosses to the worklet where it can; else its bytes do.
        try { node.port.postMessage({ type: 'pdmodule', module }); } catch { node.port.postMessage({ type: 'pdmodule', module: bytes }); }
        const m = await ready;
        this.pdState = m.ok ? 'ready' : 'missing';
        if (!m.ok) this.pdError = m.error;
      } else {
        this.pdState = 'missing';
        this.pdError ||= 'ripple_pd.wasm is not built (scripts/build-pd-wasm.sh)';
      }
    })().catch((e) => { this.pdState = 'missing'; this.pdError = String(e?.message || e); }).finally(() => {
      this.pdHold = false;
      this.flush();
      if (typeof window !== 'undefined') window.dispatchEvent(new CustomEvent('ripple:pd', { detail: this.pdState }));
    });
    return this.pdLoading;
  };

  p.pdReceive = function pdReceive(m) {
    if (m.type === 'pdready') { this.pdReady?.(m); this.pdReady = null; }
    if (m.type === 'pdconsole') { const w = this.pdConsoleWait; this.pdConsoleWait = null; for (const f of w || []) f(m.list || []); }
  };

  p.pdConsole = function pdConsole() {
    if (!this.node || this.pdState !== 'ready') return Promise.resolve([]);
    return new Promise((resolve) => {
      (this.pdConsoleWait ||= []).push(resolve);
      if (this.pdConsoleWait.length === 1) this.node.port.postMessage({ type: 'pdconsole' });
    });
  };
}
