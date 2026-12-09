// The page's handle on Ripple's engine, which runs on the browser's audio thread
// (engine-worklet.js + ripple_wasm.wasm). Everything here is asynchronous messages; the engine
// never waits for the page.

export const RATE = 48000;

export class EngineLink {
  constructor({ tracks = 64, clipsPerTrack = 256 } = {}) {
    this.tracks = tracks;
    this.clipsPerTrack = clipsPerTrack;
    this.ctx = null;
    this.node = null;
    this.refs = 0;
    this.waiting = new Map();
    this.status = { position: 0, at: 0, playing: false, peaks: new Float32Array(tracks), master: [0, 0] };
    this.listeners = new Set();
  }

  async start(base = '') {
    if (this.ctx) return;
    // The context's rate is the standard 48 kHz, so decodeAudioData converts everything to it.
    this.ctx = new AudioContext({ sampleRate: RATE, latencyHint: 'interactive' });
    const [wasm] = await Promise.all([
      fetch(`${base}ripple_wasm.wasm`).then((r) => {
        if (!r.ok) throw new Error('The engine is not built yet: run scripts/build-web.sh');
        return r.arrayBuffer();
      }),
      this.ctx.audioWorklet.addModule(`${base}engine-worklet.js`),
    ]);
    this.node = new AudioWorkletNode(this.ctx, 'ripple-engine', {
      numberOfInputs: 0,
      outputChannelCount: [2],
      processorOptions: { wasm, maxBlock: 1024, tracks: this.tracks, clipsPerTrack: this.clipsPerTrack },
    });
    this.node.connect(this.ctx.destination);
    this.node.port.onmessage = (e) => this.receive(e.data);
  }

  receive(m) {
    if (m.type === 'sample') {
      this.waiting.get(m.ref)?.(m.id);
      this.waiting.delete(m.ref);
    } else if (m.type === 'status') {
      this.status.position = m.position;
      this.status.at = this.ctx.currentTime;
      this.status.peaks = m.peaks;
      this.status.master = m.master;
      for (const fn of this.listeners) fn(this.status);
    }
  }

  send(m, transfer) {
    this.node?.port.postMessage(m, transfer || []);
  }

  // The playhead in frames, smoothed between status messages using the audio clock.
  position() {
    const s = this.status;
    if (!s.playing || !this.ctx) return s.position;
    return s.position + Math.max(0, this.ctx.currentTime - s.at) * RATE;
  }

  async decode(bytes) {
    await this.start();
    return this.ctx.decodeAudioData(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength));
  }

  // Hands decoded audio to the engine; resolves with its sample id.
  addSample(buffer) {
    const left = buffer.getChannelData(0).slice();
    const right = (buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : buffer.getChannelData(0)).slice();
    const ref = ++this.refs;
    return new Promise((resolve) => {
      this.waiting.set(ref, resolve);
      this.send({ type: 'sample', ref, left, right }, [left.buffer, right.buffer]);
    });
  }

  addClip(track, clip, sample, { start, offset, len, gain = 1, fadeIn = 0, fadeOut = 0 }) {
    this.send({ type: 'clip', track, clip, sample, start, offset, len, gain, fadeIn, fadeOut });
  }
  removeClip(track, clip) { this.send({ type: 'remove', track, clip }); }
  moveClip(track, clip, start) { this.send({ type: 'move', track, clip, start }); }
  clear() { this.send({ type: 'clear' }); }

  async play() {
    await this.start();
    await this.ctx.resume();
    this.status.at = this.ctx.currentTime;
    this.status.playing = true;
    this.send({ type: 'play' });
  }
  stop() {
    this.status.position = this.position();
    this.status.playing = false;
    this.send({ type: 'stop' });
  }
  seek(frame) {
    this.status.position = Math.max(0, frame);
    this.status.at = this.ctx?.currentTime || 0;
    this.send({ type: 'seek', frame: Math.max(0, frame) });
  }
  track(lane, { gain, pan, mute, solo }) {
    this.send({ type: 'gain', track: lane, gain });
    this.send({ type: 'pan', track: lane, pan });
    this.send({ type: 'mute', track: lane, on: mute });
    this.send({ type: 'solo', track: lane, on: solo });
  }
  onStatus(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }
}
