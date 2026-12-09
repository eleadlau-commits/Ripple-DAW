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
      case 'seek': w.rl_seek(m.frame); break;
      case 'master': w.rl_master_gain(m.gain); break;
      case 'gain': w.rl_track_gain(m.track, m.gain); break;
      case 'pan': w.rl_track_pan(m.track, m.pan); break;
      case 'mute': w.rl_track_mute(m.track, m.on ? 1 : 0); break;
      case 'solo': w.rl_track_solo(m.track, m.on ? 1 : 0); break;
    }
  }

  process(_inputs, outputs) {
    const out = outputs[0];
    const n = out[0].length;
    const w = this.w;
    w.rl_process(n);
    out[0].set(this.view(w.rl_out_ptr(0), n));
    if (out[1]) out[1].set(this.view(w.rl_out_ptr(1), n));
    // Status for the page about 47 times a second (every 8 blocks of 128 frames).
    if (++this.blocks % 8 === 0) {
      const peaks = new Float32Array(this.tracks);
      for (let t = 0; t < this.tracks; t++) peaks[t] = w.rl_track_peak(t);
      this.port.postMessage({ type: 'status', position: w.rl_position(), master: [w.rl_master_peak(0), w.rl_master_peak(1)], peaks }, [peaks.buffer]);
    }
    return true;
  }
}

registerProcessor('ripple-engine', RippleEngine);
