import { applyRoute, applySynth2, applySynth3, applyInstrumentSample, applyTrackFx, applyReturns, applyInstrument, applySampler, applyPad, addMidiClip, setAutomation, applyMaster, launchClip, setTempoMap, setSlot, retime, SESSION_FIELDS, clipShape, clipWarp, applyZone, applyWavetable, applyDevices, relane } from './lite/mixwasm.js';
import { wasmEnv } from './lite/wasmenv.js';
import { PdBridge, registerPatch, consoleOf } from './lite/pd-bridge.js';
import { wasiImports } from './lite/wasi-threads.js';
// Ripple's engine on the browser's audio thread. The page passes the WebAssembly module's bytes
// in processorOptions; everything after that arrives as messages on the port. The engine itself
// (ripple-wasm) never allocates while it makes audio; this file only copies its output out.

// Frames of each channel an import copies per block: about 0.2 ms of work.
const CHUNK = 16384;

class RippleEngine extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const { wasm, maxBlock, tracks, clipsPerTrack, threads } = options.processorOptions;
    // Pure Data: a second module, loaded when a song first needs a patch ('pdmodule'). Either
    // build reaches it through the same imports; in the threads build only this thread can
    // (the engine keeps a song with a patch on it: ripple-engine `pd_on_caller`).
    this.pd = new PdBridge();
    this.w = (threads && this.threaded(threads)) || new WebAssembly.Instance(new WebAssembly.Module(wasm), wasmEnv(this.pd)).exports;
    this.pd.attach(this.w);
    // Room for 4096 frames of delay compensation (ripple-wasm BROWSER_LATENCY): the spectral
    // devices are 2048 frames late, and the other tracks wait for them.
    this.w.rl_init(maxBlock, tracks, clipsPerTrack, 4096);
    if (this.w.rl_workers?.() > 0) this.w.rl_anticipative(threads.depth ?? 4);
    this.tracks = tracks;
    this.blocks = 0;
    this.imports = []; // samples being copied in, a slice per block
    this.port.onmessage = (e) => this.message(e.data);
  }

  // Threads (M23): the threads build on the page's shared memory, its worker threads started by
  // the page ('spawn' → lite/threads.js → engine-thread.js). Its exports, or null to stay on
  // one thread (the plain build), saying why.
  threaded({ module, memory, workers }) {
    try {
      this.tid = 0;
      const spawn = (arg) => {
        this.port.postMessage({ type: 'spawn', tid: ++this.tid, arg });
        return this.tid;
      };
      const w = new WebAssembly.Instance(module, wasiImports(memory, spawn, this.pd)).exports;
      w._initialize();
      w.rl_set_workers(workers);
      return w;
    } catch (e) {
      this.port.postMessage({ type: 'threads', error: String(e) });
      return null;
    }
  }

  // A view into the module's memory. Memory can grow, which detaches old views.
  view(ptr, n) {
    return new Float32Array(this.w.memory.buffer, ptr, n);
  }

  // The views process() uses every block, made again only when memory has grown, so the audio
  // thread makes no garbage for the collector in the steady state.
  views(n) {
    const buf = this.w.memory.buffer;
    if (this.cache?.buf !== buf || this.cache.n !== n) {
      const w = this.w;
      this.cache = {
        buf, n,
        out: [this.view(w.rl_out_ptr(0), n), this.view(w.rl_out_ptr(1), n)],
        input: [this.view(w.rl_input_ptr(), n), this.view(w.rl_input_ptr() + n * 4, n)],
      };
    }
    return this.cache;
  }

  // Copies the next slice of the oldest import (CHUNK frames of each channel) and commits it
  // when it is all there: a long file arrives over many blocks instead of stalling one.
  importSlice() {
    const job = this.imports[0];
    if (!job) return;
    const w = this.w;
    const n = job.left.length;
    if (job.id == null) job.id = w.rl_sample_new(n);
    const end = Math.min(n, job.at + CHUNK);
    this.view(w.rl_sample_ptr(job.id, 0) + job.at * 4, end - job.at).set(job.left.subarray(job.at, end));
    this.view(w.rl_sample_ptr(job.id, 1) + job.at * 4, end - job.at).set(job.right.subarray(job.at, end));
    job.at = end;
    if (end === n) {
      w.rl_sample_commit(job.id);
      this.imports.shift();
      this.port.postMessage({ type: 'sample', ref: job.ref, id: job.id });
    }
  }

  message(m) {
    const w = this.w;
    switch (m.type) {
      case 'batch': for (const x of m.json ? JSON.parse(m.json) : m.list) this.message(x); break; // engine.js send(): many at once
      case 'sample':
        this.imports.push({ ref: m.ref, left: m.left, right: m.right, at: 0, id: null });
        // Short ones at once, and everything while nothing plays (a suspended context runs no
        // blocks to copy in).
        if (m.left.length <= CHUNK || m.now) while (this.imports.length) this.importSlice();
        break;
      case 'status-back': if (m.s?.length === statusSize(this.tracks) && (this.statusPool ||= []).length < 4) this.statusPool.push(m.s); break;
      case 'scope': {
        // The page's own buffer comes and goes back, so this makes no garbage.
        m.buf.set(this.view(w.rl_scope_ptr(), m.buf.length));
        this.port.postMessage({ type: 'scope', buf: m.buf }, [m.buf.buffer]);
        break;
      }
      case 'clip': clipShape(w, m); clipWarp(w, m); w.rl_clip_add(m.track, m.clip, m.sample, m.start, m.offset || 0, m.len, m.gain ?? 1, m.fadeIn || 0, m.fadeOut || 0); break;
      case 'free': w.rl_sample_free(m.sample); break;
      case 'remove': w.rl_clip_remove(m.track, m.clip); break;
      case 'move': w.rl_clip_move(m.track, m.clip, m.start); break;
      case 'clear': w.rl_clip_clear(); break;
      case 'play': w.rl_play(); break;
      case 'stop': w.rl_stop(); break;
      case 'seek': w.rl_seek(m.frame); this.seq = m.seq || 0; break;
      case 'master': w.rl_master_gain(m.gain); break;
      case 'masterfx': applyMaster(w, m); break;
      case 'loudreset': w.rl_loudness_reset(); break;
      case 'gain': w.rl_track_gain(m.track, m.gain); break;
      case 'pan': w.rl_track_pan(m.track, m.pan); break;
      case 'mute': w.rl_track_mute(m.track, m.on ? 1 : 0); break;
      case 'sendsOnly': w.rl_track_sends_only(m.track, m.on ? 1 : 0); break;
      case 'trackDelay': w.rl_track_delay(m.track, m.frames | 0); break;
      case 'solo': w.rl_track_solo(m.track, m.on ? 1 : 0); break;
      case 'active': w.rl_track_active(m.track, m.on ? 1 : 0); break;
      case 'input': w.rl_track_input(m.track, m.channel ?? -1, m.stereo ? 1 : 0); break;
      case 'arm': w.rl_track_arm(m.track, m.on ? 1 : 0); break;
      case 'monitor': w.rl_track_monitor(m.track, { auto: 0, in: 1, off: 2 }[m.mode] ?? 0); break;
      case 'record': w.rl_recording(m.on ? 1 : 0); break;
      case 'offset': w.rl_record_offset(m.frames); break;
      case 'loop': w.rl_loop(m.start, m.end); break;
      case 'tempo': w.rl_tempo(m.bpm, m.beats, m.unit || 4, m.offset); break;
      case 'cpuwatch': this.cpuLane = m.lane ?? -1; if (w.rl_cpu_watch) w.rl_cpu_watch(this.cpuLane); break;
      case 'tempomap': setTempoMap(w, m.points, m.meters, m.offset); break;
      // The tempo kept on the beat: the engine moves the playhead, so it counts as a seek.
      case 'timing': retime(w, m); if (m.seq != null) this.seq = m.seq; break;
      case 'slot': setSlot(w, m.track, m.scene, m.clip, m.info); break;
      case 'launchslot': w.rl_launch_slot(m.track, m.scene, m.at, m.origin ?? -1); break;
      case 'repeat': w.rl_repeat(m.track, m.scene ?? -1, m.quant?.[0] || 0, m.quant?.[1] || 0); break;
      case 'sessionseed': w.rl_session_seed(m.seed); break;
      case 'metronome': w.rl_metronome(m.on ? 1 : 0); break;
      case 'countin': w.rl_count_in(m.frames); break;
      case 'nudge': w.rl_nudge_phase(m.frames); break;
      case 'fx': applyTrackFx(w, m.track, m); break;
      case 'devices': applyDevices(w, m.track, m.json ? JSON.parse(m.json) : m); break;
      case 'relane': relane(w, m.to); break;
      case 'returns': applyReturns(w, m.list); break;
      case 'route': applyRoute(w, m.track, m); break;
      case 'crossfader': w.rl_crossfader(m.pos); break;
      case 'punch': w.rl_punch(m.start, m.end); break;
      case 'midi': addMidiClip(w, m.track, m.clip, m.start, m.len, m.notes, m.controls); break;
      case 'midiremove': w.rl_midi_clip_remove(m.track, m.clip); break;
      case 'automation': setAutomation(w, m.track, m.param, m.points); break;
      case 'midimove': w.rl_midi_clip_move(m.track, m.clip, m.start); break;
      case 'launch': launchClip(w, m.track, m.clip, m.at); break;
      case 'arrangement': w.rl_back_to_arrangement(); break;
      case 'instrument': applyInstrument(w, m.track, m.synth, m.kind); break;
      case 'sampler': applySampler(w, m.track, m); break;
      case 'pad': applyPad(w, m.track, m.pad, m); break;
      case 'zone': applyZone(w, m.track, m.zone, m); break;
      case 'wavetable': applyWavetable(w, m.track, m); break;
      case 'synth2': applySynth2(w, m.track, m.kind, m.floats); break;
      case 'synth3': applySynth3(w, m.track, m.kind, m.floats); break;
      case 'instsample': applyInstrumentSample(w, m.track, m.code, m.sample); break;
      // ---- Patch devices: Pure Data (pd-bridge.js) ----
      // The Pd module (a compiled module, or its bytes; once), then each patch's text ahead of
      // the devices that name it, and on request every patch's console.
      case 'pdmodule': {
        let ok = false;
        try { ok = !!m.module && this.pd.load(m.module) && w.rl_pd_ready() === 1; } catch (e) { this.pdError = String(e?.message || e); }
        this.port.postMessage({ type: 'pdready', ok, error: ok ? null : this.pdError || 'not built' });
        break;
      }
      case 'pdpatch': registerPatch(w, m.text); break;
      case 'pdconsole': this.port.postMessage({ type: 'pdconsole', list: consoleOf(w) }); break;
      // ---- end of the Pd block ----
      case 'deviceir': if (w.rl_device_ir) w.rl_device_ir(m.track, m.slot, m.sample); break;
      case 'probe': {
        // A Spectrum's or Tuner's last frames, in the page's own buffer (as 'scope').
        if (w.rl_probe_ptr) m.buf.set(this.view(w.rl_probe_ptr(m.probe), m.buf.length));
        this.port.postMessage({ type: 'probe', buf: m.buf }, [m.buf.buffer]);
        break;
      }
      case 'cvboard': {
        // A CV device's or MIDI Monitor's board slot (core/devices/cv-*.js), as 'probe'.
        if (w.rl_cv_board_ptr) m.buf.set(this.view(w.rl_cv_board_ptr(m.slot), m.buf.length));
        this.port.postMessage({ type: 'cvboard', buf: m.buf }, [m.buf.buffer]);
        break;
      }
      case 'audition': w.rl_audition(m.track, m.pitch, m.velocity); break;
      case 'note':
        if (m.channel > 0) w.rl_played(m.track, 255, m.pitch, m.velocity, m.channel);
        else if (m.velocity > 0) w.rl_note_on(m.track, m.pitch, m.velocity); else w.rl_note_off(m.track, m.pitch);
        break;
      case 'control':
        if (m.channel > 0) w.rl_played(m.track, m.kind, m.number || 0, m.value, m.channel);
        else w.rl_control(m.track, m.kind, m.number || 0, m.value);
        break;
      case 'takes': {
        // Hands the finished recordings to the page (copied out, then freed here).
        const takes = [];
        const transfer = [];
        const count = w.rl_takes();
        for (let i = 0; i < count; i++) {
          const n = w.rl_take_frames(i);
          const left = this.view(w.rl_take_ptr(i, 0), n).slice();
          const right = this.view(w.rl_take_ptr(i, 1), n).slice();
          takes.push({ track: w.rl_take_track(i), start: w.rl_take_start(i), left, right });
          transfer.push(left.buffer, right.buffer);
        }
        w.rl_takes_clear();
        this.port.postMessage({ type: 'takes', ref: m.ref, takes, dropped: w.rl_record_dropped() }, transfer);
        break;
      }
    }
  }

  process(inputs, outputs) {
    const out = outputs[0];
    const n = out[0].length;
    const w = this.w;
    const input = inputs[0];
    if (input && input.length) {
      // The interface's input (up to two channels), planar, for armed and monitoring tracks.
      const ch = Math.min(2, input.length);
      const v = this.views(n);
      for (let c = 0; c < ch; c++) v.input[c].set(input[c]);
      w.rl_process_in(n, ch);
    } else {
      w.rl_process(n);
    }
    const v = this.views(n); // again: processing never grows memory, but be sure
    out[0].set(v.out[0]);
    if (out[1]) out[1].set(v.out[1]);
    if (this.imports.length) this.importSlice();
    // Status for the page about 47 times a second (every 8 blocks of 128 frames).
    if (++this.blocks % 8 === 0) this.postStatus(w);
    return true;
  }
}

// The status, packed in one Float64Array the page hands back ('status-back'), so the audio
// thread makes no arrays: [position, master L, master R, counting, seq, tempo changes landed, CPU load,
// glue reduction, limiter reduction, momentary, short-term, integrated, the RETURNS returns'
// peaks…, peaks…, reductions…, Drum Rack pads hit (bits)…, each track's session (SESSION_FIELDS
// numbers)…, then the CPU meters: each track's Performance Impact…, its instrument's…, each
// return's…, the master's, the watched lane's row (CPU_ROW), the watched lane (-1 none), then
// each return's session (SESSION_FIELDS numbers: its envelope clips)] (engine.js readStatus).
const RETURNS = 8;
const HEAD = 12 + RETURNS;
const CPU_ROW = 70; // ripple_engine::cpu::ROW (cpumeter.js)
const statusSize = (t) => HEAD + (5 + SESSION_FIELDS) * t + RETURNS + 2 + CPU_ROW + RETURNS * SESSION_FIELDS;
RippleEngine.prototype.postStatus = function (w) {
  const t = this.tracks;
  const s = (this.statusPool ||= []).pop() || new Float64Array(statusSize(t));
  s[0] = w.rl_position(); s[1] = w.rl_master_peak(0); s[2] = w.rl_master_peak(1);
  s[3] = w.rl_counting(); s[4] = this.seq || 0; s[5] = w.rl_retimed();
  s[7] = w.rl_master_reduction(0); s[8] = w.rl_master_reduction(1);
  s[9] = w.rl_loudness(0); s[10] = w.rl_loudness(1); s[11] = w.rl_loudness(2);
  for (let r = 0; r < RETURNS; r++) s[12 + r] = w.rl_return_peak(r);
  for (let i = 0; i < t; i++) {
    s[HEAD + i] = w.rl_track_peak(i);
    s[HEAD + t + i] = w.rl_track_reduction(i);
    s[HEAD + 2 * t + i] = w.rl_track_pads(i);
  }
  // Each track's session (mixwasm.js sessionView), copied from the engine's numbers.
  // (The view is made again only when the memory or the pointer moved: no garbage.)
  const ptr = w.rl_session_ptr(t);
  if (this.sesView?.buffer !== w.memory.buffer || this.sesView.byteOffset !== ptr) this.sesView = new Float64Array(w.memory.buffer, ptr, SESSION_FIELDS * t);
  s.set(this.sesView, HEAD + 3 * t);
  // The CPU meters (ripple-wasm cpu.rs), worked out since the last status.
  if (w.rl_cpu_update) {
    w.rl_cpu_update();
    s[6] = w.rl_cpu_load();
    const c = HEAD + (3 + SESSION_FIELDS) * t;
    for (let i = 0; i < t; i++) {
      s[c + i] = w.rl_cpu_track(i);
      s[c + t + i] = w.rl_cpu_instrument(i);
    }
    for (let r = 0; r < RETURNS; r++) s[c + 2 * t + r] = w.rl_cpu_track(0x1000 + r);
    s[c + 2 * t + RETURNS] = w.rl_cpu_track(0xffff);
    const ptr = w.rl_cpu_row_ptr();
    if (this.cpuView?.buffer !== w.memory.buffer || this.cpuView.byteOffset !== ptr) this.cpuView = new Float32Array(w.memory.buffer, ptr, CPU_ROW);
    s.set(this.cpuView, c + 2 * t + RETURNS + 1);
    s[c + 2 * t + RETURNS + 1 + CPU_ROW] = this.cpuLane ?? -1;
  }
  // Each return's session (its envelope clips), at the end.
  if (w.rl_return_session_ptr) {
    const rp = w.rl_return_session_ptr(RETURNS);
    if (this.retView?.buffer !== w.memory.buffer || this.retView.byteOffset !== rp) this.retView = new Float64Array(w.memory.buffer, rp, SESSION_FIELDS * RETURNS);
    s.set(this.retView, statusSize(t) - RETURNS * SESSION_FIELDS);
  }
  this.port.postMessage({ type: 'status', s }, [s.buffer]);
};

registerProcessor('ripple-engine', RippleEngine);
