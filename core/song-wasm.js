// The song in Rust (engine/crates/ripple-song), as WebAssembly: ripple_song.wasm, its own small
// module apart from the audio engine's. Tested against model.js and lite.js
// (core/tests/song-rs.test.js); since phase 2 (M28) what the page's song is (app/web/lite/
// songstore.js keeps the page's copy in step). docs/song.md says what each command takes.
//
//   const lib = await loadSong(bytesOrResponse);
//   const s = lib.open(text, Date.now());     // or lib.create('Untitled song', Date.now())
//   s.apply({ cmd: 'addClip', lane: 0, at: 2, media: 'm-1', seconds: 3 });
//   s.undo(); s.redo(); s.save(); s.snapshot(); s.read({ target: 'room', path: ['tempo'] });
//   lib.useDevices(deviceSchema(), deviceHook);   // Workspace's device commands (core/song-devices.js)

// A Response is compiled as it downloads (the page waits on this module at startup: M28
// performance referee); served without the wasm MIME type it is read whole first.
async function instantiate(source, imports) {
  if (!(source instanceof Response)) return WebAssembly.instantiate(source, imports);
  if (WebAssembly.instantiateStreaming && /application\/wasm/.test(source.headers.get('content-type') || '')) {
    try {
      return await WebAssembly.instantiateStreaming(source.clone(), imports);
    } catch { /* read whole below */ }
  }
  return WebAssembly.instantiate(await source.arrayBuffer(), imports);
}

export async function loadSong(source) {
  const enc = new TextEncoder(), dec = new TextDecoder();
  // The device registry's answers while a device command runs (useDevices; M29).
  let hook = null;
  let x = null;
  const env = {
    song_device_ask(ptr, len) {
      if (!hook) return 0;
      let a;
      try {
        a = hook(JSON.parse(dec.decode(new Uint8Array(x.memory.buffer, ptr, len))));
      } catch {
        return 0;
      }
      const bytes = enc.encode(JSON.stringify(a ?? null));
      const p = x.song_device_answer(bytes.length);
      new Uint8Array(x.memory.buffer, p, bytes.length).set(bytes);
      return 1;
    },
  };
  const { instance } = await instantiate(source, { env });
  x = instance.exports;
  const put = (text) => {
    const bytes = enc.encode(text);
    const ptr = x.song_alloc(bytes.length);
    new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  };
  const out = () => dec.decode(new Uint8Array(x.memory.buffer, x.song_out_ptr(), x.song_out_len()));
  const json = () => { const t = out(); return t === 'undefined' ? undefined : JSON.parse(t); };
  const seed = () => Math.floor(Math.random() * 4294967296) >>> 0;

  class RustSong {
    constructor(h) { this.h = h; }
    // Every command is stamped with `now` (Date.now() unless the command gives one).
    apply(cmd) { return this.applyText(JSON.stringify(cmd)); }
    // A command already as JSON text.
    applyText(text) {
      x.song_set_now(this.h, Date.now());
      if (!x.song_apply(this.h, ...put(text))) throw new Error(out());
      return json();
    }
    // A command that makes no undo step (a tempo followed from outside).
    applyQuiet(text) {
      x.song_set_now(this.h, Date.now());
      if (!x.song_apply_quiet(this.h, ...put(typeof text === 'string' ? text : JSON.stringify(text)))) throw new Error(out());
      return json();
    }
    // The ops applied since last asked (when logging): [{ op, r, i, path, key, idx, pos, list, value }].
    log(on) { x.song_log(this.h, on ? 1 : 0); }
    changes() { x.song_changes(this.h); return JSON.parse(out()); }
    // The song's files, taken out of it (the page keeps them; saveWith writes them back).
    takeFiles() { x.song_take_files(this.h); return JSON.parse(out()); }
    saveWith(filesJson, saved = Date.now()) { x.song_save_files(this.h, saved, ...put(filesJson || '{}')); return out(); }
    abort() { return !!x.song_abort(this.h); }
    // Where the open step is now, and what it made since taken back (the step kept open): one
    // edit of a live gesture refused (M31).
    mark() { return x.song_mark(this.h); }
    rollback(mark) { return !!x.song_rollback(this.h, mark >>> 0); }
    clearHistory() { x.song_clear_history(this.h); }
    read(query = {}) {
      if (!x.song_read(this.h, ...put(JSON.stringify(query)))) throw new Error(out());
      return json();
    }
    undo() { return x.song_undo(this.h) ? json() : null; }
    redo() { return x.song_redo(this.h) ? json() : null; }
    begin(label) { x.song_begin(this.h, ...put(label)); }
    // Whether the step became an undo step.
    end() { return !!x.song_end(this.h); }
    history() { const n = x.song_history(this.h); return { undo: n >>> 16, redo: n & 0xffff }; }
    save(saved = Date.now()) { x.song_save(this.h, saved); return out(); }
    snapshot() { x.song_snapshot(this.h); return out(); }
    seed(s, counter = 0) { x.song_seed(this.h, s >>> 0, counter); }
    setNow(now) { x.song_set_now(this.h, now); }
    close() { x.song_close(this.h); this.h = 0; }
  }

  return {
    exports: x,
    // The device registry the device commands ask (core/song-devices.js: its deviceSchema()
    // and deviceHook), once: Workspace's page hands in its own.
    useDevices(schema, ask) {
      if (!x.song_devices(...put(JSON.stringify(schema)))) throw new Error(out());
      hook = ask;
    },
    // The device questions a view asks (ripple-song devices/inst.rs query): { what: 'modTargets',
    // devices, id } → [{ device, field, min, max }], what a modulator can move.
    deviceQuery(q) {
      if (!x.song_device_query(...put(JSON.stringify(q)))) throw new Error(out());
      return json();
    },
    // The groove pool's questions (ripple-song cmd/groove.rs query; core/groove.js asks them).
    groove(q) {
      if (!x.song_groove(...put(JSON.stringify(q)))) throw new Error(out());
      return json();
    },
    // A .ripple (or .briktion) file's text; throws an Error with a message for people.
    // `s`, `counter`: new ids' generator (tests keep it in step with model.js newId).
    open(text, now = Date.now(), s = seed(), counter = 0) {
      const h = x.song_open(...put(text), now, s >>> 0, counter);
      if (!h) throw new Error(out());
      return new RustSong(h);
    },
    create(title = 'Untitled song', now = Date.now(), s = seed()) {
      return new RustSong(x.song_new(...put(title), now, s));
    },
  };
}
