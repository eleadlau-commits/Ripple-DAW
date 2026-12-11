// The browser's preview: a small player of its own, straight to the output, beside the engine
// (never through a track or the master chain, so it changes nothing in the song or its meters).
// One sound at a time; a new one stops the last. With Sync on, a loop (a sound longer than a
// second with a tempo found in it) plays at the song's tempo (its speed changed, as a turntable
// would: simple), starting on the next beat while the song plays.

const RATE = 48000;

// The speed that brings a loop at `bpm` to the song's `songBpm`; 1 if it is too far off to be
// the same groove (or has no tempo), so a one-shot never plays at a silly speed.
export function syncRate(bpm, songBpm) {
  if (!(bpm > 0) || !(songBpm > 0)) return 1;
  let r = songBpm / bpm;
  // Half or double time is the same groove: take whichever is nearest 1.
  while (r > 1.5) r /= 2;
  while (r < 0.75) r *= 2;
  return r;
}

// Seconds from `pos` (seconds on the time scale) to the next beat.
export function toNextBeat(pos, bpm, startOffset = 0) {
  const beat = 60 / bpm;
  const into = (((pos - startOffset) % beat) + beat) % beat;
  return into < 1e-3 ? 0 : beat - into;
}

export function createPreview({ engine, tempo, position, playing }) {
  let ctx = null, out = null, analyser = null, source = null, current = null;
  const state = { on: true, sync: true, volume: 0.7, name: '', playing: false };
  const decoded = new Map(); // key → AudioBuffer (the last few)

  function context() {
    if (!ctx) {
      // The browser engine's own context (its output already open); in the desktop app, whose
      // sound comes from the interface, a small context of its own.
      ctx = typeof AudioContext !== 'undefined' && engine.ctx instanceof AudioContext ? engine.ctx : new AudioContext({ sampleRate: RATE, latencyHint: 'interactive' });
      out = ctx.createGain();
      out.gain.value = state.volume;
      analyser = ctx.createAnalyser();
      analyser.fftSize = 512;
      out.connect(analyser);
      analyser.connect(ctx.destination);
    }
    return ctx;
  }

  function stop() {
    if (source) { try { source.stop(); } catch { /* not started */ } source.disconnect(); }
    source = null;
    current = null;
    state.playing = false;
    state.name = '';
  }

  // Plays a sound: `key` names it (for the cache), `read()` resolves with its bytes.
  async function play(key, name, read) {
    if (!state.on) return;
    stop();
    const ticket = (current = {});
    const c = context();
    if (c.state !== 'running') await c.resume().catch(() => {});
    let buffer = decoded.get(key);
    if (!buffer) {
      const bytes = await read();
      if (ticket !== current) return;
      buffer = await c.decodeAudioData(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength));
      decoded.set(key, buffer);
      if (decoded.size > 24) decoded.delete(decoded.keys().next().value);
    }
    if (ticket !== current) return;
    const s = c.createBufferSource();
    s.buffer = buffer;
    let delay = 0;
    if (state.sync && buffer.duration >= 1) {
      if (buffer.bpm === undefined) {
        buffer.bpm = null;
        const l = buffer.getChannelData(0);
        buffer.bpm = await engine.detectTempo(l, buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : l).catch(() => null);
        if (ticket !== current) return;
      }
      const t = tempo();
      s.playbackRate.value = syncRate(buffer.bpm, t.bpm);
      if (buffer.bpm && playing()) delay = toNextBeat(position(), t.bpm, t.startOffset || 0);
    }
    s.connect(out);
    s.onended = () => { if (source === s) { source = null; state.playing = false; state.name = ''; window.dispatchEvent(new CustomEvent('ripple:preview')); } };
    s.start(c.currentTime + delay);
    source = s;
    state.playing = true;
    state.name = name;
    window.dispatchEvent(new CustomEvent('ripple:preview'));
  }

  // The output's level now (0..1), for the meter and the test.
  function level() {
    if (!analyser || !state.playing) return 0;
    const a = new Float32Array(analyser.fftSize);
    analyser.getFloatTimeDomainData(a);
    let m = 0;
    for (const v of a) m = Math.max(m, Math.abs(v));
    return m;
  }

  return {
    state,
    play,
    stop,
    level,
    setOn(on) { state.on = on; if (!on) stop(); },
    setSync(on) { state.sync = on; },
    setVolume(v) { state.volume = Math.max(0, Math.min(1, v)); if (out) out.gain.value = state.volume; },
  };
}
