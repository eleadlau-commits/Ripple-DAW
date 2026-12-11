// The browser's preview: a small player of its own, straight to the output, beside the engine
// (never through a track or the master chain, so it changes nothing in the song or its meters).
// In the desktop app it plays on the native engine's cue bus (Command::SetCue: after the master,
// through the audio interface, ASIO), as Live's preview goes to its cue output: the sound is
// decoded (and, with Sync, sped up or down) here, handed over as a sample, and played there.
// One sound at a time; a new one stops the last. With Sync on, a loop (a sound longer than a
// second with a tempo found in it) plays at the song's tempo, warped as Live's preview is: its
// length changed by the engine's time-stretch (WSOLA, the Tones mode, in a warp worker) so its
// pitch stays; it starts on the next beat while the song plays.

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
  const warped = new Map(); // key@rate → AudioBuffer warped to that speed (the last few)
  // What the last preview played: { rate (its speed against the recording's tempo), frames,
  // source (frames before warping), playbackRate (1: the pitch is kept) }.
  state.last = null;

  // `buffer` at `rate` times its speed with its pitch kept (the engine's time-stretch), in a
  // context's buffer; cached.
  async function warpTo(key, buffer, rate, make) {
    const k = `${key}@${rate.toFixed(4)}`;
    let out = warped.get(k);
    if (out) return out;
    const l = buffer.getChannelData(0), r = buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : l;
    const st = await engine.stretch(l, r, 1 / rate);
    out = make(st.left.length);
    out.copyToChannel(st.left, 0);
    if (out.numberOfChannels > 1) out.copyToChannel(st.right, 1);
    warped.set(k, out);
    if (warped.size > 12) warped.delete(warped.keys().next().value);
    return out;
  }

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

  // The desktop app: samples handed to the native engine, by key (the last few), and the timer
  // that marks the preview ended.
  const native = !!engine.native;
  const uploaded = new Map(); // key + rate → sample id
  let endTimer = 0, startTimer = 0;
  // A context that only decodes and renders, never opening an output (offline).
  const offline = (frames = 1) => new OfflineAudioContext(2, Math.max(1, frames), RATE);

  function stop() {
    if (native) {
      clearTimeout(endTimer);
      clearTimeout(startTimer);
      if (state.playing) engine.send({ type: 'cue', sample: -1 });
    }
    if (source) { try { source.stop(); } catch { /* not started */ } source.disconnect(); }
    source = null;
    current = null;
    state.playing = false;
    state.name = '';
  }

  // Plays a sound: `key` names it (for the cache), `read()` resolves with its bytes.
  async function play(key, name, read) {
    if (!state.on) return;
    if (native) return playNative(key, name, read);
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
    let delay = 0, rate = 1, play = buffer;
    if (state.sync && buffer.duration >= 1) {
      if (buffer.bpm === undefined) {
        buffer.bpm = null;
        const l = buffer.getChannelData(0);
        buffer.bpm = await engine.detectTempo(l, buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : l).catch(() => null);
        if (ticket !== current) return;
      }
      const t = tempo();
      rate = syncRate(buffer.bpm, t.bpm);
      if (Math.abs(rate - 1) > 1e-4) {
        play = await warpTo(key, buffer, rate, (n) => c.createBuffer(2, Math.max(1, n), buffer.sampleRate)).catch(() => buffer);
        if (ticket !== current) return;
      }
      if (buffer.bpm && playing()) delay = toNextBeat(position(), t.bpm, t.startOffset || 0);
    }
    const s = c.createBufferSource();
    s.buffer = play;
    state.last = { rate, frames: play.length, source: buffer.length, playbackRate: s.playbackRate.value };
    s.connect(out);
    s.onended = () => { if (source === s) { source = null; state.playing = false; state.name = ''; window.dispatchEvent(new CustomEvent('ripple:preview')); } };
    s.start(c.currentTime + delay);
    source = s;
    state.playing = true;
    state.name = name;
    window.dispatchEvent(new CustomEvent('ripple:preview'));
  }

  // The desktop app: decoded offline, warped for Sync (its pitch kept), handed to the engine,
  // played on its cue bus.
  async function playNative(key, name, read) {
    stop();
    const ticket = (current = {});
    let buffer = decoded.get(key);
    if (!buffer) {
      const bytes = await read();
      if (ticket !== current) return;
      buffer = await offline().decodeAudioData(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength));
      decoded.set(key, buffer);
      if (decoded.size > 24) decoded.delete(decoded.keys().next().value);
    }
    if (ticket !== current) return;
    let rate = 1, delay = 0;
    if (state.sync && buffer.duration >= 1) {
      if (buffer.bpm === undefined) {
        buffer.bpm = null;
        const l = buffer.getChannelData(0);
        buffer.bpm = await engine.detectTempo(l, buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : l).catch(() => null);
        if (ticket !== current) return;
      }
      const t = tempo();
      rate = syncRate(buffer.bpm, t.bpm);
      if (buffer.bpm && playing()) delay = toNextBeat(position(), t.bpm, t.startOffset || 0);
    }
    const ukey = `${key}@${rate.toFixed(4)}`;
    let id = uploaded.get(ukey);
    if (id == null) {
      const played = rate === 1 ? buffer : await warpTo(key, buffer, rate, (n) => new AudioBuffer({ numberOfChannels: 2, length: Math.max(1, n), sampleRate: RATE })).catch(() => resample(buffer, rate));
      state.last = { rate, frames: played.length, source: buffer.length, playbackRate: 1 };
      if (ticket !== current) return;
      id = await engine.addSample(played);
      uploaded.set(ukey, id);
      if (uploaded.size > 24) {
        const [k, old] = uploaded.entries().next().value;
        uploaded.delete(k);
        engine.freeSample?.(old);
      }
    }
    if (ticket !== current) return;
    const seconds = buffer.duration / rate;
    const go = () => {
      if (ticket !== current) return;
      engine.send({ type: 'cue', sample: id, gain: state.volume });
      state.playing = true;
      state.name = name;
      window.dispatchEvent(new CustomEvent('ripple:preview'));
      endTimer = setTimeout(() => {
        if (ticket !== current) return;
        state.playing = false;
        state.name = '';
        window.dispatchEvent(new CustomEvent('ripple:preview'));
      }, seconds * 1000 + 50);
    };
    if (delay > 0) startTimer = setTimeout(go, delay * 1000);
    else go();
  }

  // `buffer` played `rate` times as fast (its pitch with it), rendered offline: only if warping
  // fails.
  async function resample(buffer, rate) {
    const c = offline(Math.ceil(buffer.length / rate));
    const s = c.createBufferSource();
    s.buffer = buffer;
    s.playbackRate.value = rate;
    s.connect(c.destination);
    s.start();
    return c.startRendering();
  }

  // The output's level now (0..1), for the meter and the test.
  function level() {
    if (native) return state.playing ? state.volume : 0;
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
    get native() { return native; },
  };
}
