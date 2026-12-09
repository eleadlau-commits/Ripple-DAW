import { applyTrackFx, applyReturns, applyInstrument, addMidiClip, setAutomation, applyMaster } from './lite/mixwasm.js';
// Ripple's engine on the browser's audio thread. The page passes the WebAssembly module's bytes
// in processorOptions; everything after that arrives as messages on the port. The engine itself
// (ripple-wasm) never allocates while it makes audio; this file only copies its output out.

class RippleEngine extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const { wasm, maxBlock, tracks, clipsPerTrack } = options.processorOptions;
    this.w = new WebAssembly.Instance(new WebAssembly.Module(wasm), {}).exports;
    this.w.rl_init(maxBlock, tracks, clipsPerTrack);
    this.tracks = tracks;
    this.blocks = 0;
    this.port.onmessage = (e) => this.message(e.data);
  }

  // A view into the module's memory. Made fresh each time: memory can grow, which detaches old views.
  view(ptr, n) {
    return new Float32Array(this.w.memory.buffer, ptr, n);
  }

  message(m) {
    const w = this.w;
    switch (m.type) {
      case 'sample': {
        const n = m.left.length;
        const id = w.rl_sample_new(n);
        this.view(w.rl_sample_ptr(id, 0), n).set(m.left);
        this.view(w.rl_sample_ptr(id, 1), n).set(m.right);
        w.rl_sample_commit(id);
        this.port.postMessage({ type: 'sample', ref: m.ref, id });
        break;
      }
      case 'clip': w.rl_clip_add(m.track, m.clip, m.sample, m.start, m.offset || 0, m.len, m.gain ?? 1, m.fadeIn || 0, m.fadeOut || 0); break;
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
      case 'solo': w.rl_track_solo(m.track, m.on ? 1 : 0); break;
      case 'input': w.rl_track_input(m.track, m.channel ?? -1, m.stereo ? 1 : 0); break;
      case 'arm': w.rl_track_arm(m.track, m.on ? 1 : 0); break;
      case 'monitor': w.rl_track_monitor(m.track, { auto: 0, in: 1, off: 2 }[m.mode] ?? 0); break;
      case 'record': w.rl_recording(m.on ? 1 : 0); break;
      case 'offset': w.rl_record_offset(m.frames); break;
      case 'loop': w.rl_loop(m.start, m.end); break;
      case 'tempo': w.rl_tempo(m.bpm, m.beats, m.offset); break;
      case 'metronome': w.rl_metronome(m.on ? 1 : 0); break;
      case 'countin': w.rl_count_in(m.frames); break;
      case 'fx': applyTrackFx(w, m.track, m); break;
      case 'returns': applyReturns(w, m.list); break;
      case 'midi': addMidiClip(w, m.track, m.clip, m.start, m.len, m.notes); break;
      case 'midiremove': w.rl_midi_clip_remove(m.track, m.clip); break;
      case 'automation': setAutomation(w, m.track, m.param, m.points); break;
      case 'midimove': w.rl_midi_clip_move(m.track, m.clip, m.start); break;
      case 'instrument': applyInstrument(w, m.track, m.synth); break;
      case 'note': if (m.velocity > 0) w.rl_note_on(m.track, m.pitch, m.velocity); else w.rl_note_off(m.track, m.pitch); break;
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
      const dst = this.view(w.rl_input_ptr(), ch * n);
      for (let c = 0; c < ch; c++) dst.set(input[c], c * n);
      w.rl_process_in(n, ch);
    } else {
      w.rl_process(n);
    }
    out[0].set(this.view(w.rl_out_ptr(0), n));
    if (out[1]) out[1].set(this.view(w.rl_out_ptr(1), n));
    // Status for the page about 47 times a second (every 8 blocks of 128 frames).
    if (++this.blocks % 8 === 0) {
      const peaks = new Float32Array(this.tracks);
      const reductions = new Float32Array(this.tracks);
      for (let t = 0; t < this.tracks; t++) {
        peaks[t] = w.rl_track_peak(t);
        reductions[t] = w.rl_track_reduction(t);
      }
      const returns = [w.rl_return_peak(0), w.rl_return_peak(1)];
      const masterReductions = [w.rl_master_reduction(0), w.rl_master_reduction(1)];
      const loudness = [w.rl_loudness(0), w.rl_loudness(1), w.rl_loudness(2)];
      this.port.postMessage({ type: 'status', position: w.rl_position(), master: [w.rl_master_peak(0), w.rl_master_peak(1)], counting: w.rl_counting(), seq: this.seq || 0, peaks, reductions, returns, masterReductions, loudness }, [peaks.buffer, reductions.buffer]);
    }
    return true;
  }
}

registerProcessor('ripple-engine', RippleEngine);
