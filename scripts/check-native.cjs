// Opens Ripple Workspace as the desktop app would (window.__RIPPLE_NATIVE__ and window.ipc), with a
// stand-in for the native engine, and checks the page drives it: the sample song's audio goes
// up as raw samples, clips and play go out as messages, status comes back and moves the
// playhead, takes come down, plug-in requests get their answers, and the app's own MIDI input
// is told which tracks to play and its notes are recorded (Web MIDI staying out of it).
// Usage: serve the repo root on :8765, then node scripts/check-native.cjs [url]
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const { barClick, barSelect } = require('./bar.cjs');

const url = process.argv[2] || 'http://localhost:8765/app/web/';

(async () => {
  const browser = await chromium.launch({ args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
  require('./strict-song.cjs')(browser);
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(m.text()); });
  let samples = 0;
  await page.route('**/sample', async (route) => {
    const body = route.request().postDataBuffer();
    const frames = body.readUInt32LE(0);
    assert.equal(body.length, 4 + 8 * frames, 'frames, left, right');
    samples += 1;
    await route.fulfill({ contentType: 'application/json', body: JSON.stringify({ id: samples }) });
  });
  // An export rendered by the stand-in engine: a quiet tone of the frames asked for, silent for
  // its last 200 ms as a song that has rung out is (a freeze renders again, with a longer tail,
  // while its render still sounds at the end: freeze.js ringsOut).
  await page.route('**/render', async (route) => {
    const n = await page.evaluate(() => window.__render.frames);
    const b = Buffer.alloc(4 + 8 * n);
    b.writeUInt32LE(n, 0);
    const quiet = n > 48000 ? n - 9600 : n;
    for (let i = 0; i < 2 * n; i++) b.writeFloatLE((i % n) < quiet ? 0.1 * Math.sin(((i % n) * 2 * Math.PI * 440) / 48000) : 0, 4 + 4 * i);
    return route.fulfill({ contentType: 'application/octet-stream', body: b });
  });
  // A stem of the kept render (stems in one pass): stem i a tone at 0.1 * (i + 1), silent for
  // its last 200 ms too (a freeze's render is its track's stem).
  await page.route('**/stem?*', async (route) => {
    const i = Number(new URL(route.request().url()).searchParams.get('i'));
    const n = await page.evaluate(() => window.__render.frames);
    const b = Buffer.alloc(4 + 8 * n);
    b.writeUInt32LE(n, 0);
    const quiet = n > 48000 ? n - 9600 : n;
    for (let k = 0; k < 2 * n; k++) b.writeFloatLE((k % n) < quiet ? 0.1 * (i + 1) * Math.sin(((k % n) * 2 * Math.PI * 220) / 48000) : 0, 4 + 4 * k);
    return route.fulfill({ contentType: 'application/octet-stream', body: b });
  });
  // An export's file, written by the app into the song's Exports folder.
  const written = [];
  await page.route('**/export?*', async (route) => {
    const q = new URL(route.request().url()).searchParams;
    const body = route.request().postDataBuffer();
    written.push({ song: q.get('song'), name: q.get('name'), folder: q.get('folder') || 'Exports', bytes: body });
    return route.fulfill({ contentType: 'application/json', body: JSON.stringify({ path: `C:\\Users\\me\\Documents\\Ripple Workspace\\${q.get('song')}\\Exports\\${q.get('name')}` }) });
  });
  // A file from a place: a WAV the page asks for by its path (half a second of 440 Hz).
  const read = [];
  // The song's own folder (versions): GET lists or reads, PUT writes, DELETE removes.
  const projectFiles = new Map();
  await page.route('**/project?*', async (route) => {
    const u = new URL(route.request().url());
    const key = `${u.searchParams.get('song')}/${u.searchParams.get('folder')}`;
    const name = u.searchParams.get('name');
    const m = route.request().method();
    if (m === 'GET' && name == null) return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify([...projectFiles.keys()].filter((k) => k.startsWith(`${key}/`)).map((k) => k.slice(key.length + 1)).sort()) });
    if (m === 'GET') return projectFiles.has(`${key}/${name}`) ? route.fulfill({ status: 200, body: projectFiles.get(`${key}/${name}`) }) : route.fulfill({ status: 404, body: 'no' });
    if (m === 'PUT') { projectFiles.set(`${key}/${name}`, route.request().postDataBuffer() || Buffer.alloc(0)); return route.fulfill({ status: 200, body: '' }); }
    if (m === 'DELETE') { projectFiles.delete(`${key}/${name}`); return route.fulfill({ status: 200, body: '' }); }
    return route.fulfill({ status: 400, body: 'no' });
  });
  await page.route('**/file?*', (route) => {
    const path = new URL(route.request().url()).searchParams.get('path');
    read.push(path);
    if (!path.startsWith('C:\\Samples')) return route.fulfill({ status: 403, body: 'not in a place' });
    const n = 24000;
    const b = Buffer.alloc(44 + 4 * n);
    b.write('RIFF', 0); b.writeUInt32LE(36 + 4 * n, 4); b.write('WAVEfmt ', 8); b.writeUInt32LE(16, 16);
    b.writeUInt16LE(3, 20); b.writeUInt16LE(1, 22); b.writeUInt32LE(48000, 24); b.writeUInt32LE(4 * 48000, 28); b.writeUInt16LE(4, 32); b.writeUInt16LE(32, 34);
    b.write('data', 36); b.writeUInt32LE(4 * n, 40);
    for (let i = 0; i < n; i++) b.writeFloatLE(0.5 * Math.sin((2 * Math.PI * 440 * i) / 48000), 44 + 4 * i);
    return route.fulfill({ contentType: 'application/octet-stream', body: b });
  });
  // Separate to Stems, done by the app (ripple-plugin-stems's jobs): the model is not here
  // yet (the app downloads it), the job goes download, run, done, and its stems are a quarter
  // of the recording each.
  const stemCalls = [];
  let stemJob = null;
  await page.route(/\/stems(\/model|\/result)?(\?.*)?$/, async (route) => {
    const u = new URL(route.request().url());
    const m = route.request().method();
    stemCalls.push(`${m} ${u.pathname}${u.search}`);
    const json = (v) => route.fulfill({ contentType: 'application/json', body: JSON.stringify(v) });
    if (u.pathname === '/stems/model') return json({ present: false, size: 174264731, name: 'htdemucs-v1.onnx' });
    if (u.pathname === '/stems' && m === 'POST') {
      const body = route.request().postDataBuffer();
      const frames = body.readUInt32LE(0);
      assert.equal(body.length, 4 + 8 * frames, 'the recording goes up as frames, left, right');
      // from/to (frames): only that part of the stems comes back (the rest was context).
      const from = Number(u.searchParams.get('from') ?? 0), to = Number(u.searchParams.get('to') ?? frames);
      stemJob = { frames, body, polls: 0, from, to };
      return json({ job: 3 });
    }
    if (u.pathname === '/stems' && m === 'DELETE') return json({});
    if (u.pathname === '/stems') {
      const k = ++stemJob.polls;
      return json(k === 1 ? { phase: 'download', share: 0.5 } : k === 2 ? { phase: 'run', share: 0.5 } : { phase: 'done', share: 1 });
    }
    if (u.pathname === '/stems/result') {
      const { frames: all, body, from, to } = stemJob;
      const frames = to - from;
      const b = Buffer.alloc(8 + 4 * 8 * frames);
      b.writeUInt32LE(frames, 0); b.writeUInt32LE(4, 4);
      // Left, then right, each cut to [from, to).
      for (let s = 0; s < 4; s++) for (let c = 0; c < 2; c++) for (let i = 0; i < frames; i++) b.writeFloatLE(body.readFloatLE(4 + 4 * (c * all + from + i)) / 4, 8 + 4 * (2 * frames * s + c * frames + i));
      return route.fulfill({ contentType: 'application/octet-stream', body: b });
    }
    return route.fulfill({ status: 404, body: 'no' });
  });
  const webModels = [];
  page.on('request', (r) => { if (/htdemucs-v1\.onnx|ort\.webgpu|ort-wasm/.test(r.url())) webModels.push(r.url()); });
  // Takes: one on track 1 at 1 s; or (`?end=1`, a recording that ended: gaps-found 5) the take
  // the stand-in recorded (window.__recTake), with what it lost and why (window.__takeNote).
  const takeAsks = [];
  await page.route((u) => u.pathname === '/takes', async (route) => {
    const end = new URL(route.request().url()).searchParams.get('end') === '1';
    takeAsks.push(end);
    const note = end ? await page.evaluate(() => window.__takeNote || null) : null;
    const recorded = end ? await page.evaluate(() => { const t = window.__recTake; window.__recTake = null; return t; }) : null;
    // (Recording with nothing armed the stand-in hands out its usual take, unless it has a note.)
    const rec = recorded || (note ? null : { track: 1, start: 48000, n: 4800 });
    const n = rec?.n || 0;
    const about = Buffer.from(JSON.stringify({ dropped: 0, missed: note ? 12 : 0, note }));
    const b = Buffer.alloc(4 + (n ? 16 + 8 * n : 0) + 4 + about.length);
    b.writeUInt32LE(n ? 1 : 0, 0);
    if (n) {
      b.writeUInt32LE(rec.track, 4);
      b.writeDoubleLE(rec.start, 8);
      b.writeUInt32LE(n, 16);
      for (let i = 0; i < 2 * n; i++) b.writeFloatLE(0.1 * Math.sin(i / 10), 20 + 4 * i);
    }
    const at = 4 + (n ? 16 + 8 * n : 0);
    b.writeUInt32LE(about.length, at);
    about.copy(b, at + 4);
    return route.fulfill({ contentType: 'application/octet-stream', body: b });
  });
  // A problem report, saved by the app in its Problem reports folder (Report a problem).
  // Save and Open (ripple-native project.rs): the song's text written where the app's Save
  // window said; the Open window's song read back once.
  const saves = [];
  await page.route('**/save', async (route) => {
    const text = route.request().postDataBuffer().toString('utf8');
    saves.push(JSON.parse(text));
    const t = await page.evaluate(() => window.__target);
    return route.fulfill({ contentType: 'application/json', body: JSON.stringify({ path: t.path, name: t.name, dir: t.path.replace(/\\[^\\]*$/, ''), written: 1, kept: 0, copied: 0 }) });
  });
  let opened = null;
  await page.route('**/song', (route) => route.fulfill({ contentType: 'application/json', body: opened }));
  const reports = [];
  await page.route('**/report?*', async (route) => {
    const name = new URL(route.request().url()).searchParams.get('name');
    reports.push({ name, bytes: route.request().postDataBuffer() });
    return route.fulfill({ contentType: 'application/json', body: JSON.stringify({ path: `C:\\Users\\me\\Documents\\Ripple Workspace\\Problem reports\\${name}` }) });
  });
  await page.addInitScript(() => {
    window.__RIPPLE_NATIVE__ = { buffer: 128, buffers: [32, 64, 128, 256, 512], devices: ['Focusrite USB ASIO', 'ASIO4ALL v2'], device: 'Focusrite USB ASIO' };
    let buffer = 128;
    window.__sent = [];
    let position = 0;
    let playing = false;
    // The stand-in engine: remembers messages, answers plug-in requests, sends status.
    window.ipc = {
      postMessage(text) {
        const m = JSON.parse(text);
        window.__sent.push(m);
        if (m.type === 'play') playing = true;
        if (m.type === 'stop') playing = false;
        if (m.type === 'seek') position = m.frame;
        // Recording (gaps-found 5): what the armed track would have recorded, handed out by
        // GET /takes?end=1 (the app ends recording with the hand-out).
        if (m.type === 'arm') { window.__armed ||= new Set(); if (m.on) window.__armed.add(m.track); else window.__armed.delete(m.track); }
        if (m.type === 'record' && m.on) window.__recFrom = position;
        if (m.type === 'record' && !m.on && window.__recFrom != null) {
          const track = [...(window.__armed || [])][0];
          if (track != null && position > window.__recFrom) window.__recTake = { track, start: window.__recFrom, n: Math.min(48000, position - window.__recFrom) };
          window.__recFrom = null;
        }
        if (m.type === 'plugin') { window.__crashed = []; window.__late = []; } // a plug-in loaded again runs again
        if (m.type === 'midiinputs') window.__midiOff = m.off; // the first-run flow's MIDI inputs
        if (m.type === 'sandbox') (window.__sandboxSaid ||= []).push(m.on);
        if (m.type === 'pdrestart') window.__pdCrashed = (window.__pdCrashed || []).filter((h) => h !== m.hash);
        if (m.type === 'cpuwatch') window.__cpuWatch = m.lane; // the lane whose devices' loads come back
        // A seek, or a tempo change that moves the playhead: statuses from before are skipped.
        if (m.seq != null) window.__seq = m.seq;
        const answer = {
          plugins: { type: 'plugins', list: [{ path: 'C:/x/Verb.vst3', cid: '00'.repeat(16), name: 'Verb', vendor: 'V', categories: 'Fx|Reverb', instrument: false }, { path: 'C:/x/Organ.vst3', cid: '11'.repeat(16), name: 'Organ', vendor: 'O', categories: 'Instrument|Synth', instrument: true }, { path: 'C:/x/Tune.vst3', cid: '22'.repeat(16), name: 'Tune', vendor: 'T', categories: 'Fx', instrument: false }] },
          // An ARA plug-in (Tune) joins its factory's document when it loads.
          plugin: m.path === 'C:/x/Tune.vst3' ? { type: 'plugin', track: m.track, slot: m.slot, name: 'Tune', editor: true, ara: 'org.example.tune' }
            // W1: Organ has outs 3-4 and 5 (a multi-output instrument); Verb a sidechain input.
            : m.path === 'C:/x/Organ.vst3' ? { type: 'plugin', track: m.track, slot: m.slot, name: 'Organ', instrument: true, editor: false, sandboxed: !m.inApp, key: null, outs: [{ name: 'Drums', label: '3-4', first: 3, channels: 2 }, { name: 'Click', label: '5', first: 5, channels: 1 }] }
            : { type: 'plugin', track: m.track, slot: m.slot, name: 'Verb', editor: true, sandboxed: !m.inApp, key: 'Sidechain', outs: [] },
          araarchive: { type: 'araarchive', list: window.__araList || [] },
          params: { type: 'params', track: m.track, slot: m.slot, list: [{ id: 1, name: 'Mix', value: 0.5, text: '50%' }] },
          param: { type: 'param', track: m.track, slot: m.slot, id: m.id, text: `${Math.round(m.value * 100)}%` },
          state: { type: 'state', track: m.track, slot: m.slot, state: [1, 2, 3] },
          // Another ASIO driver (the first-run flow): one that won't open keeps the old one.
          audiodevice: m.type === 'audiodevice' ? (m.name === 'ASIO4ALL v2' ? { type: 'audiodevice', name: (window.__device = m.name), error: null } : { type: 'audiodevice', name: 'Focusrite USB ASIO', error: 'no such driver' }) : null,
          // Refresh: the devices listed again (Windows audio among them, the labels the app gives).
          audiodevices: { type: 'audiodevices', devices: ['Focusrite USB ASIO', 'ASIO4ALL v2', 'WASAPI: Speakers'], deviceList: [{ key: 'Focusrite USB ASIO', label: 'Focusrite USB ASIO (ASIO)', driver: 'asio' }, { key: 'ASIO4ALL v2', label: 'ASIO4ALL v2 (ASIO)', driver: 'asio' }, { key: 'WASAPI: Speakers', label: 'Speakers (Windows audio)', driver: 'wasapi' }], device: window.__device || 'Focusrite USB ASIO' },
          restartaudio: { type: 'restartaudio', name: window.__device || 'Focusrite USB ASIO', route: 'Sound goes to Focusrite USB ASIO through ASIO.', error: null },
          panic: { type: 'panic', renewed: 2 },
          pdisolate: { type: 'pdisolate', on: m.on, failed: [] },
          pdrestart: { type: 'pdrestart', hash: m.hash, restarted: 1 },
          buffer: m.type === 'buffer' ? { type: 'buffer', frames: (buffer = m.frames), error: null } : null,
          // Report a problem: the app's log, the driver as it runs, and each plug-in in the song
          // with its sandbox and late blocks (ripple-native report.rs).
          report: m.type === 'report' ? { type: 'report', version: '0.1.0', log: ['[    0.010] audio: opened Focusrite USB ASIO at 128 frames, with inputs'], audio: { driver: 'Focusrite USB ASIO', drivers: ['Focusrite USB ASIO', 'ASIO4ALL v2'], rate: 48000, buffer, measuredFrames: buffer, dropouts: 3, resets: 0 }, midi: { inputs: ['Keys'], off: [], mpe: false, listed: true }, sync: null, settings: { buffer }, plugins: { sandbox: true, list: window.ripple.song.tracks().flatMap((t) => t.plugins.map((p) => ({ track: t.lane, slot: p.slot, name: p.name, vendor: 'V', sandboxed: !p.inApp, crashed: false, late: 5 }))) } } : null,
          // A real-time render (hardware) plays on until cancelled, or __rtAuto finishes it.
          render: m.realtime && !window.__rtAuto ? null : { type: 'render', frames: m.frames },
          // Edit in Pd: the app opens the patch from the song's Patches folder.
          pdopen: m.type === 'pdopen' ? { type: 'pdopen', path: `C:\\Users\\me\\Documents\\Ripple Workspace\\${m.song}\\Patches\\${m.name}` } : null,
          // Save: the open project, or the Save window's choice (null: cancelled).
          savetarget: m.type === 'savetarget' ? (window.__target = window.__chosen?.(m) ?? { type: 'savetarget', cancelled: true }) : null,
          opensong: { type: 'opensong', path: 'C:\\Songs\\Old\\Old.ripple', name: 'Old', project: true, missing: ['gone'] },
          // The browser's Places: one folder added by the picker, with a sub-folder and a file.
          places: { type: 'places', list: window.__places || [] },
          addplace: m.type === 'addplace' ? { type: 'addplace', list: (window.__places = ['C:\\Samples']), path: 'C:\\Samples' } : null,
          removeplace: m.type === 'removeplace' ? { type: 'places', list: (window.__places = (window.__places || []).filter((x) => x !== m.path)) } : null,
          listdir: m.type === 'listdir' ? { type: 'listdir', path: m.path, entries: m.path === 'C:\\Samples' ? [{ name: 'Drums', dir: true, size: 0 }, { name: 'tone 440.wav', dir: false, size: 96044 }] : m.path === 'C:\\Samples\\Drums' ? [{ name: 'deep kick.wav', dir: false, size: 96044 }] : [], ...(m.path.startsWith('C:\\Samples') ? {} : { error: 'not in a place' }) } : null,
        }[m.type];
        // A master pass over the kept render: the stand-in's loudness follows the limiter's
        // drive, so the page's search settles in a few passes.
        if (m.type === 'masterpass') {
          (window.__passes ||= []).push(m);
          const drive = m.chain.find((x) => x.type === 'masterfx')?.limiter?.gain ?? 0;
          setTimeout(() => window.__ripple({ type: 'masterpass', lufs: m.chain.length ? -20 + drive * 0.8 : null, truePeak: 0.5, peak: 0.45 }), 3);
        }
        if (m.type === 'rendercancel') { window.__rtCancels = (window.__rtCancels || 0) + 1; setTimeout(() => window.__ripple({ type: 'render', error: 'cancelled' }), 5); }
        if (m.type === 'render') { window.__render = { ...m, renders: (window.__render?.renders || 0) + 1 }; setTimeout(() => window.__ripple({ type: 'renderprogress', p: 0.5 }), 2); }
        if (answer) setTimeout(() => window.__ripple(answer), 5);
      },
    };
    // The CPU meters as the desktop app's status carries them (ripple-native cpu_status): the
    // watched lane's row has its plug-in in insert slot 1 at 7%.
    const cpuOf = (watch) => ({ load: 0.42, tracks: new Array(64).fill(0.03), inst: new Array(64).fill(0), returns: new Array(8).fill(0.01), master: 0.02, watch, row: watch == null ? null : Object.assign(new Array(70).fill(0), { 0: 0.03, [2 + 64 + 1]: 0.07 }) });
    setInterval(() => {
      if (playing) position += 1600;
      window.__ripple?.({ type: 'status', position, playing, counting: 0, seq: window.__seq || 0, master: [0.3, 0.3], peaks: new Array(64).fill(0.2), reductions: new Array(64).fill(0), pads: Object.assign(new Array(64).fill(0), { 6: window.__padBits || 0 }), returns: [0, 0], crashed: window.__crashed || [], late: window.__late || [], pdCrashed: window.__pdCrashed || [], audio: { buffer, frames: buffer, device: window.__device || 'Focusrite USB ASIO', route: `Sound goes to ${window.__device || 'Focusrite USB ASIO'} through ASIO, on outputs 1/2. ASIO plays only through this device: the PC's own speakers and other programs' sound stay separate.`, inMs: 2.1, outMs: 3.4, late: 0, outputs: window.__outputs || 2, inputs: window.__inputs || { device: 'Focusrite', channels: 2, list: [{ channel: 0, stereo: false, name: 'Focusrite In 1' }, { channel: 1, stereo: false, name: 'Focusrite In 2' }, { channel: 0, stereo: true, name: 'Focusrite In 1+2' }] } }, midi: { devices: 1, inputs: ['Keys', 'MIDIIN2 (Ableton Push 2)'], off: window.__midiOff || [] }, probes: window.__probes || [], sync: { outputs: window.__midiOuts || ['Synth'], clock: false, link: { enabled: false, peers: window.__linkPeers || 0, bpm: 120, audio: window.__linkAudio || null }, follow: window.__follow || null }, external: window.__external || null, cpu: cpuOf(window.__cpuWatch ?? null) });
    }, 33);
  });
  try {
    await page.goto(`${url}?demo`);
    await page.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    assert.equal(samples, 3, 'three recordings went up');
    const sent = () => page.evaluate(() => window.__sent.map((m) => m.type));
    assert.equal((await sent()).filter((t) => t === 'clip').length, 3);
    assert.ok(await page.evaluate(() => ripple.engine.native), 'the native engine is in use');

    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.engine.position() > 48000, null, { timeout: 5000 });
    await page.keyboard.press('Space');
    assert.ok((await sent()).includes('play') && (await sent()).includes('stop'));

    const takes = await page.evaluate(() => ripple.engine.takes());
    assert.equal(takes.takes[0].track, 1);
    assert.equal(takes.takes[0].left.length, 4800);

    // gaps-found 5: two recordings in a row, and one after a click elsewhere, each comes back
    // and lands in the song; the app is asked to end recording with each hand-out.
    {
      const clips = () => page.evaluate(() => ripple.song.audioClips().length);
      const before = await clips();
      await page.evaluate(() => { ripple.ui.lane = 1; ripple.ui.sel = new Set(); });
      takeAsks.length = 0;
      for (let k = 0; k < 3; k++) {
        if (k === 2) await page.evaluate(() => ripple.engine.seek(4800));
        await page.evaluate(() => ripple.commands.run('record'));
        await page.waitForFunction(() => ripple.engine.position() > (window.__recFrom ?? 0) + 4800, null, { timeout: 5000 });
        await page.keyboard.press('Space');
        await page.waitForFunction((n) => ripple.song.audioClips().length === n, before + k + 1, { timeout: 5000 });
      }
      assert.deepEqual(takeAsks, [true, true, true], 'each recording ended with its hand-out');
      const recs = await page.evaluate(() => ripple.song.audioClips().filter((c) => c.lane === 1 && /^Recording/.test(c.text || c.name || '')).length);
      assert.ok(recs >= 3, `three recordings on track 2 (${recs})`);
      // A take that came back empty says why (the app's note), instead of vanishing silently.
      await page.evaluate(() => { window.__takeNote = 'Nothing was recorded: Focusrite USB ASIO is open without its inputs.'; });
      await page.evaluate(() => ripple.commands.run('record'));
      await page.waitForTimeout(150);
      await page.evaluate(() => { window.__recFrom = window.ripple.engine.position() + 1e9; }); // records nothing
      await page.keyboard.press('Space');
      await page.waitForFunction(() => /open without its inputs/.test(document.querySelector('#toast.show')?.textContent || ''), null, { timeout: 5000 });
      await page.evaluate(() => { window.__takeNote = null; });
    }

    // gaps-found 7: the track header shows the interface input it records, by name, and
    // picking another there is saved in the song and heard by the engine at once (armed).
    {
      await page.waitForSelector('#head-rows .head[data-lane="1"] select.rec-in');
      const head = '#head-rows .head[data-lane="1"] select.rec-in';
      assert.equal(await page.evaluate((q) => document.querySelector(q).selectedOptions[0].textContent, head), 'Focusrite In 1');
      await page.evaluate(() => { window.__sent.length = 0; });
      await page.selectOption(head, 'in:0:2');
      await page.waitForFunction(() => ripple.song.tracks()[1].input.stereo === true && ripple.song.tracks()[1].input.channel === 0);
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'input' && m.track === 1 && m.channel === 0 && m.stereo === true));
      await page.waitForFunction((q) => document.querySelector(q)?.selectedOptions[0]?.textContent === 'Focusrite In 1+2', head);
      // An input the interface hasn't got (opened with fewer) is marked on the header.
      await page.evaluate(() => { window.__inputs = { device: 'Focusrite', channels: 1, list: [{ channel: 0, stereo: false, name: 'Focusrite In 1' }] }; });
      await page.waitForFunction((q) => document.querySelector(q)?.classList.contains('missing') && /not on the interface/.test(document.querySelector(q).selectedOptions[0].textContent), head, { timeout: 5000 });
      await page.evaluate(() => { window.__inputs = null; });
      await page.selectOption(head, 'in:1');
      await page.waitForFunction(() => ripple.song.tracks()[1].input.channel === 1 && !ripple.song.tracks()[1].input.stereo);
      // Undo takes it back.
      await page.keyboard.press('Control+z');
      await page.waitForFunction(() => ripple.song.tracks()[1].input.stereo === true);
      await page.evaluate(() => { ripple.ui.lane = 1; if (ripple.ui.armed.has(1)) ripple.commands.run('arm'); });
    }

    const list = await page.evaluate(() => ripple.engine.plugins());
    assert.equal(list[0].name, 'Verb');
    const set = await page.evaluate(() => ripple.engine.setPlugin(0, 0, 'C:/x/Verb.vst3'));
    assert.equal(set.name, 'Verb');
    const params = await page.evaluate(() => ripple.engine.params(0, 0));
    assert.equal(params[0].name, 'Mix');

    // The Plug-ins device: add an effect from the list, see its parameters, save keeps its state.
    await page.evaluate(() => { ripple.ui.lane = 0; ripple.ui.sel = new Set(); });
    await page.waitForSelector('#devices .device.plugins');
    if (await page.evaluate(() => document.body.classList.contains('devices-hidden'))) await page.keyboard.press('Shift+Tab');
    await page.click('#devices .plug-slot[data-slot="1"] .plug-add');
    await page.click('#devices .plug-choice >> text=Verb');
    await page.waitForFunction(() => ripple.song.tracks()[0].plugins.some((p) => p.slot === 1 && p.name === 'Verb'));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && m.path === 'C:/x/Verb.vst3'));
    await page.waitForSelector('#devices .plug-params .param >> text=Mix');
    // The CPU meters: the top bar's reads the app's load, and the plug-in's slot its own.
    await page.waitForFunction(() => document.querySelector('#cpu .cpu-text')?.textContent === '42%', null, { timeout: 5000 });
    await page.waitForFunction(() => window.__cpuWatch === 0, null, { timeout: 5000 });
    await page.waitForFunction(() => document.querySelector('#devices .plug-slot[data-slot="1"] .dev-cpu')?.textContent === '7%', null, { timeout: 5000 });
    // Right-click the plug-in's knob: its automation lane, named after it; a point there goes to
    // the engine as plug-in automation.
    await page.click('#devices .plug-params .param:has-text("Mix") .knob', { button: 'right' });
    await page.waitForFunction(() => ripple.ui.auto && ripple.ui.autoKeys.get(0) === 'plug:1:1');
    await page.waitForFunction(() => ripple.song.tracks()[0].plugins.find((p) => p.slot === 1).names['1'] === 'Mix');
    await page.evaluate(() => { ripple.view.scrollX = 0; ripple.view.scrollY = 0; });
    const lanePt = await page.evaluate(() => { const r = document.getElementById('ink').getBoundingClientRect(), v = ripple.view; return { x: r.left + v.x(1), y: r.top + v.y(0) + 30 }; });
    await page.waitForTimeout(600);
    await page.mouse.click(lanePt.x, lanePt.y);
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pluginauto' && m.track === 0 && m.slot === 1 && m.id === 1 && m.points.length === 1));
    // The plug-in's own window turns Mix (the app reports it with the status): not recording,
    // so it overrides the automation (the engine stops playing it) until Re-enable Automation.
    await page.evaluate(() => { window.__sent.length = 0; window.__ripple({ type: 'status', seq: -1, edits: [{ track: 0, slot: 1, id: 1, value: null, gesture: 'begin' }, { track: 0, slot: 1, id: 1, value: 0.8, gesture: 'move' }, { track: 0, slot: 1, id: 1, value: null, gesture: 'end' }] }); });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pluginauto' && m.slot === 1 && m.id === 1 && m.points.length === 0));
    assert.ok(await page.evaluate(() => !document.getElementById('reenable').disabled), 'Re-enable Automation lights');
    await barClick(page, '#reenable');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pluginauto' && m.slot === 1 && m.id === 1 && m.points.length === 1));
    // While recording with the Automation Arm on, the window's moves are written.
    await barClick(page, '#auto-arm');
    await page.keyboard.press('r');
    await page.waitForFunction(() => ripple.ui.playing && ripple.ui.recording && ripple.engine.position() > 4800, null, { timeout: 5000 });
    await page.evaluate(async () => {
      window.__ripple({ type: 'status', seq: -1, edits: [{ track: 0, slot: 1, id: 1, value: null, gesture: 'begin' }] });
      for (const v of [0.2, 0.4, 0.6, 0.8]) { window.__ripple({ type: 'status', seq: -1, edits: [{ track: 0, slot: 1, id: 1, value: v, gesture: 'move' }] }); await new Promise((r) => setTimeout(r, 60)); }
      window.__ripple({ type: 'status', seq: -1, edits: [{ track: 0, slot: 1, id: 1, value: null, gesture: 'end' }] });
    });
    await page.waitForFunction(() => ripple.song.undos.at(-1)?.label === 'Record automation', null, { timeout: 3000 });
    assert.ok(await page.evaluate(() => ripple.song.tracks()[0].automation['plug:1:1'].some((p) => Math.abs(p[1] - 0.8) < 1e-9)), 'the window\'s move was written');
    await page.keyboard.press('Space');
    await barClick(page, '#auto-arm');
    await page.waitForFunction(() => !ripple.ui.playing);
    await page.waitForFunction(() => ripple.song.undos.at(-1)?.label === 'Record'); // the recording's take
    await page.keyboard.press('Control+Z'); // the take
    await page.keyboard.press('Control+Z'); // the written pass
    await page.waitForFunction(() => ripple.song.undos.at(-1)?.label === 'Add automation point');
    await page.keyboard.press('Control+Z'); // the point
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pluginauto' && m.slot === 1 && m.points.length === 0));
    await page.keyboard.press('Control+Z'); // the name
    await page.keyboard.press('Shift+A');
    await page.click('#devices .plug-slot[data-slot="1"] .plug-edit');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'editor' && m.track === 0 && m.slot === 1));
    await page.evaluate(() => ripple.song.keepPluginStates());
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].plugins.find((p) => p.slot === 1).state), 'AQID', 'bytes 1 2 3');

    // Plug-in sandboxes (crash isolation): on by default, so the app says so at the start;
    // turning them off tells the engine and loads every plug-in again with its settings. A crash
    // the status reports shows a card with Restart under the slot, which loads it again with
    // its last state. A plug-in's own "In app" opt-out is one undo step and reloads it so.
    assert.equal(await page.evaluate(() => window.__sandboxSaid?.[0]), true, 'sandboxes on at the start');
    await page.evaluate(() => { localStorage.removeItem('ripple-lite:sandbox'); window.__sent.length = 0; window.__crashed = [[0, 1]]; });
    await page.waitForSelector('#devices .plug-slot.crashed[data-slot="1"]');
    await page.waitForSelector('#devices .plug-crash[data-slot="1"] .plug-restart >> text=Restart');
    assert.match(await page.locator('#devices .plug-crash[data-slot="1"]').innerText(), /crashed\. It is bypassed; the song plays on\./);
    assert.ok(await page.evaluate(() => ripple.song.pluginCrashed.has('0:1')));
    await page.click('#devices .plug-crash[data-slot="1"] .plug-restart');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'state' && m.slot === 1));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && m.path === 'C:/x/Verb.vst3' && m.state?.join() === '1,2,3'));
    await page.waitForFunction(() => !document.querySelector('#devices .plug-slot.crashed, #devices .plug-crash'));
    // In app: the song keeps it, the engine is told, undo takes it back.
    const inAppMark = await page.evaluate(() => ripple.song.undos.length);
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.click('#devices .plug-slot[data-slot="1"] .plug-inapp');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && m.path === 'C:/x/Verb.vst3' && m.inApp === true));
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].plugins.find((p) => p.slot === 1).inApp), true, 'kept in the song');
    await page.waitForSelector('#devices .plug-slot[data-slot="1"] .plug-inapp.on');
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, inAppMark);
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && m.path === 'C:/x/Verb.vst3' && !m.inApp));
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].plugins.find((p) => p.slot === 1).inApp), undefined, 'undone');
    // M26: a sandboxed plug-in that comes late often (the status's [track, slot, late, blocks])
    // shows how often on a card under its slot, which offers Run in the app (one undo step); a
    // few late blocks (a sandbox starting) show nothing, and the count updates in place. With
    // "plug-ins marked stable run in the app" on, the card and the row offer the mark instead:
    // kept on this computer, not in the song, it loads the plug-in in the app and back.
    await page.evaluate(() => { window.__late = [[0, 1, 5, 900]]; });
    await page.waitForTimeout(300);
    assert.equal(await page.locator('#devices .plug-late').count(), 0, 'a few late blocks show nothing');
    await page.evaluate(() => { window.__late = [[0, 1, 40, 4000]]; });
    await page.waitForSelector('#devices .plug-late[data-slot="1"] .plug-late-go >> text=Run in the app');
    assert.match(await page.locator('#devices .plug-late').innerText(), /^Late 40× \(1\.0%\)/);
    await page.evaluate(() => { window.__late = [[0, 1, 80, 9000]]; });
    await page.waitForFunction(() => /Late 80× \(0\.9%\)/.test(document.querySelector('#devices .plug-late')?.textContent));
    const lateMark = await page.evaluate(() => ripple.song.undos.length);
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.click('#devices .plug-late[data-slot="1"] .plug-late-go');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && m.inApp === true));
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Run plug-in in the app');
    await page.waitForFunction(() => !document.querySelector('#devices .plug-late'));
    await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, lateMark);
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && !m.inApp));
    await page.evaluate(() => { window.__late = [[0, 1, 40, 4000]]; window.__sent.length = 0; });
    await page.evaluate(() => ripple.commands.run('plugin-stable-in-app'));
    assert.equal(await page.evaluate(() => localStorage.getItem('ripple-lite:sandbox')), 'stable');
    await page.waitForSelector('#devices .plug-late[data-slot="1"] .plug-late-go >> text=Mark stable');
    await page.waitForSelector('#devices .plug-slot[data-slot="1"] .plug-stable:not(.on)');
    assert.equal(await page.locator('#devices .plug-slot[data-slot="1"] .plug-inapp').count(), 0, 'the mark in place of In app');
    await page.click('#devices .plug-late[data-slot="1"] .plug-late-go');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && m.inApp === true));
    await page.waitForSelector('#devices .plug-slot[data-slot="1"] .plug-stable.on');
    assert.equal(await page.locator('#devices .plug-late').count(), 0, 'in the app: no card');
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].plugins.find((p) => p.slot === 1).inApp), undefined, 'not in the song');
    assert.equal(await page.evaluate(() => JSON.parse(localStorage.getItem('ripple-lite:stable-plugins')).length), 1, 'kept on this computer');
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.click('#devices .plug-slot[data-slot="1"] .plug-stable.on');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && !m.inApp));
    await page.waitForSelector('#devices .plug-slot[data-slot="1"] .plug-stable:not(.on)');
    await page.evaluate(() => ripple.commands.run('plugin-stable-in-app'));
    assert.equal(await page.evaluate(() => localStorage.getItem('ripple-lite:sandbox')), '1', 'every plug-in sandboxed again');
    await page.waitForSelector('#devices .plug-slot[data-slot="1"] .plug-inapp');
    // Plug-in windows in the sandbox (M25): Edit shows on the sandboxed plug-in and asks the
    // engine for its window. If that window can't open in its sandbox, a card offers to run it
    // in the app: one undo step, and its window opens once it has loaded there.
    await page.waitForSelector('#devices .plug-slot[data-slot="1"] .plug-edit');
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].plugins.find((p) => p.slot === 1).inApp), undefined, 'sandboxed');
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.click('#devices .plug-slot[data-slot="1"] .plug-edit');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'editor' && m.track === 0 && m.slot === 1));
    await page.evaluate(() => window.__ripple({ type: 'editorfailed', track: 0, slot: 1, message: "Verb's window didn't open in its sandbox: no" }));
    await page.waitForSelector('#devices .plug-nowindow[data-slot="1"] .plug-runapp >> text=Run in the app');
    const runMark = await page.evaluate(() => ripple.song.undos.length);
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.click('#devices .plug-nowindow[data-slot="1"] .plug-runapp');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && m.inApp === true));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'editor' && m.track === 0 && m.slot === 1));
    assert.equal(await page.evaluate(() => ripple.song.undos.length), runMark + 1, 'one undo step');
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Run plug-in in the app');
    assert.equal(await page.locator('#devices .plug-nowindow').count(), 0, 'the card goes');
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, runMark);
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && m.path === 'C:/x/Verb.vst3' && !m.inApp));
    // Off, then on again (the default), each loading the plug-ins again.
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.evaluate(() => ripple.commands.run('plugin-sandbox'));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sandbox' && m.on === false));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.track === 0 && m.slot === 1 && m.path === 'C:/x/Verb.vst3' && m.state?.join() === '1,2,3'));
    assert.equal(await page.evaluate(() => localStorage.getItem('ripple-lite:sandbox')), '0', 'kept on this computer');
    await page.evaluate(() => ripple.commands.run('plugin-sandbox'));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sandbox' && m.on === true));
    await page.keyboard.press('Control+Z');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.slot === 1 && !m.path), null, { timeout: 5000 });

    // ARA: an ARA plug-in on track 1 plays its clips. They leave the engine and go to the
    // plug-in in the `ara` message (seconds, with their audio); the slot says ARA.
    const lane0 = await page.evaluate(() => ripple.song.audioClips().filter((c) => c.lane === 0).map((c) => c.id));
    assert.ok(lane0.length > 0, 'the demo has clips on track 1');
    await page.evaluate(() => { window.__sent.length = 0; ripple.ui.lane = 0; });
    await page.click('#devices .plug-slot[data-slot="0"] .plug-add');
    await page.click('#devices .plug-choice >> text=Tune');
    await page.waitForFunction((n) => window.__sent.some((m) => m.type === 'ara' && m.tracks.length === 1 && m.tracks[0].track === 0 && m.tracks[0].slot === 0 && m.tracks[0].clips.length === n && m.tracks[0].clips.every((c) => c.sample > 0 && c.len > 0 && c.sourceLen > 0) && m.bpm > 0), lane0.length, { timeout: 5000 });
    await page.waitForFunction(() => ![...ripple.song.placed.values()].some((p) => p.lane === 0), null, { timeout: 5000 });
    assert.ok(await page.evaluate((ids) => ids.every((id) => window.__sent.some((m) => m.type === 'remove' && m.track === 0)), lane0), 'the engine lets go of them');
    await page.waitForSelector('#devices .plug-slot[data-slot="0"] .plug-ara.plays');
    // An edit in its window marks the song changed.
    await page.evaluate(() => { ripple.song.dirty = false; window.__ripple({ type: 'status', seq: -1, ara: { edits: 0, analysed: 1 } }); window.__ripple({ type: 'status', seq: -1, ara: { edits: 1, analysed: 1 } }); });
    assert.ok(await page.evaluate(() => ripple.song.dirty), 'an ARA edit is a change to the song');
    // Saving keeps its archive in the song's ARA folder, referenced from the song.
    await page.evaluate(() => { window.__araList = [{ factory: 'org.example.tune', name: 'Tune', archive: 'org.example.tune.1', data: btoa('EDITS') }]; });
    await page.evaluate(() => ripple.song.keepAraArchives());
    const araRef = await page.evaluate(() => ripple.L.araArchivesOf(ripple.song.room));
    assert.equal(araRef.length, 1);
    assert.match(araRef[0].file, /^org\.example\.tune-[0-9a-f]{8}\.araarchive$/);
    assert.equal(araRef[0].archive, 'org.example.tune.1');
    const title = await page.evaluate(() => ripple.song.room.title);
    assert.equal(projectFiles.get(`${title}/ARA/${araRef[0].file}`)?.toString(), 'EDITS', 'written to the ARA folder');
    // Opened again: the archive goes to the engine before the plug-in loads.
    await page.evaluate(async () => { window.__sent.length = 0; const { text } = ripple.song.save(); await ripple.song.open(text); });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'ara' && m.tracks.length === 1), null, { timeout: 5000 });
    const order = await page.evaluate(() => window.__sent.map((m) => (m.type === 'plugin' ? `plugin:${m.path}` : m.type)).filter((t) => ['araclear', 'araload', 'plugin:C:/x/Tune.vst3', 'ara'].includes(t)));
    assert.deepEqual(order.slice(0, 3), ['araclear', 'araload', 'plugin:C:/x/Tune.vst3'], order.join());
    assert.equal(await page.evaluate(() => atob(window.__sent.find((m) => m.type === 'araload').data)), 'EDITS');
    assert.equal(await page.evaluate(() => window.__sent.find((m) => m.type === 'araload').factory), 'org.example.tune');
    // Taken off: the clips go back to the engine, and no track is ARA's.
    await page.evaluate(() => { window.__sent.length = 0; ripple.ui.lane = 0; ripple.ui.sel = new Set(); });
    await page.waitForSelector('#devices .plug-slot[data-slot="0"] .plug-remove');
    await page.click('#devices .plug-slot[data-slot="0"] .plug-remove');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'ara' && m.tracks.length === 0), null, { timeout: 5000 });
    await page.waitForFunction((n) => [...ripple.song.placed.values()].filter((p) => p.lane === 0).length === n, lane0.length, { timeout: 5000 });
    assert.ok(await page.evaluate(() => !document.querySelector('#devices .plug-ara')));

    // Devices go to the native engine as the free chain (core/lite.js devicesMessage): an Auto
    // Filter (kind 8) and a Delay (7) added from "+", in slots the order names, a knob moved.
    await page.evaluate(() => { window.__sent.length = 0; });
    for (const key of ['autoFilter', 'delay']) {
      await page.click('#devices .add-device-btn');
      await page.click(`#devices .add-device-menu [data-add="${key}"]`);
    }
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'devices' && m.track === 0 && [8, 7].every((code) => m.units.some((u) => u.code === code && u.on && m.order.includes(u.slot)))));
    await page.locator('#devices .device.autofilter .knob').first().scrollIntoViewIfNeeded(); // the card may have scrolled inside the panel
    const fk = await page.locator('#devices .device.autofilter .knob').first().boundingBox();
    await page.mouse.move(fk.x + fk.width / 2, fk.y + fk.height / 2);
    await page.mouse.down();
    await page.mouse.move(fk.x + fk.width / 2, fk.y - 30, { steps: 4 });
    await page.mouse.up();
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'devices' && m.track === 0 && m.units.find((u) => u.code === 8)?.floats[2] > 2000), null, { timeout: 5000 });
    assert.equal((await page.evaluate(() => window.__sent.findLast((m) => m.type === 'devices' && m.track === 0)?.units.find((u) => u.code === 8).floats.length)), 15, 'every setting\'s number, in the engine\'s order');

    // Round four: a Tuner gets a probe; its card asks the app for it ('probes') and shows the
    // note the status brings. Track 2 plays Analog: its numbers go as 'synth3' (kind 6).
    await page.click('#devices .add-device-btn');
    await page.click('#devices .add-device-menu [data-add="tuner"]');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'devices' && m.track === 0 && m.units.some((u) => u.code === 83 && u.floats[1] >= 1)), null, { timeout: 5000 });
    const probe = await page.evaluate(() => window.__sent.findLast((m) => m.type === 'devices' && m.track === 0).units.find((u) => u.code === 83).floats[1]);
    await page.waitForFunction((p) => window.__sent.some((m) => m.type === 'probes' && m.ids.includes(p - 1)), probe, { timeout: 5000 });
    await page.evaluate((p) => { window.__probes = [{ id: p - 1, bands: new Array(96).fill(-40), pitch: [440, 0.95] }]; }, probe);
    await page.waitForFunction(() => document.querySelector('#devices .device.tuner [data-tuner]')?.textContent.startsWith('A3 0c'), null, { timeout: 5000 });
    await page.evaluate(() => { window.__probes = []; });
    await page.click('#devices .device.tuner .dev-remove');
    // The External Audio Effect on the interface (4 in, 4 out): Audio To and From, then Ping
    // asks the app ('externalping', by the key of its uid); the round trip the status brings is
    // saved as its latency (one undo step), and its number reaches the engine.
    {
      await page.evaluate(() => { window.__external = { open: true, ins: 4, outs: 4, meters: [] }; });
      await new Promise((r) => setTimeout(r, 300));
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="externalFx"]');
      await page.waitForSelector('#devices .device.external-fx [data-route="audioTo"] select');
      const outs = await page.$$eval('#devices .device.external-fx [data-route="audioTo"] option', (o) => o.map((x) => x.value));
      assert.ok(outs.includes('3/4') && outs.includes('4'), outs.join());
      await page.selectOption('#devices .device.external-fx [data-route="audioTo"] select', '3/4');
      await page.waitForSelector('#devices .device.external-fx [data-route="audioFrom"] select');
      await page.selectOption('#devices .device.external-fx [data-route="audioFrom"] select', '3/4');
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'externalFx')?.audioFrom === '3/4');
      assert.ok(!(await page.locator('#devices .device.external-fx .ext-ping').isDisabled()), 'Ping works in the desktop app');
      await page.click('#devices .device.external-fx .ext-ping');
      const ask = await page.waitForFunction(() => window.__sent.findLast((m) => m.type === 'externalping'), null, { timeout: 5000 }).then((h) => h.jsonValue());
      const want = await page.evaluate(async () => {
        const { keyOf } = await import('/core/devices/external-fx.js');
        const d = ripple.song.tracks()[0].devices.find((x) => x.kind === 'externalFx');
        return d.uid && keyOf(d.uid);
      });
      assert.equal(ask.key, want, 'the ping names the device by its key (of its song-unique uid)');
      // The engine's meter is found by the same key (the last two of its numbers).
      const keyFloats = await page.evaluate(() => window.__sent.findLast((m) => m.type === 'devices' && m.track === 0).units.find((u) => u.code === 69).floats.slice(-2));
      assert.equal(keyFloats[0] * 65536 + keyFloats[1], want, 'the engine\'s meter has the same key');
      await page.evaluate((m) => { window.__external.meters = [{ key: m.key, out: 0.5, in: 0.25, ping: m.ping, result: 854 }]; }, ask);
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'externalFx')?.latency === 854, null, { timeout: 5000 });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'devices' && m.track === 0 && m.units.some((u) => u.code === 69 && u.floats[9] === 854)), null, { timeout: 5000 });
      assert.match(await page.textContent('#devices .device.external-fx .ext-ping-note'), /Round trip 17\.79 ms/);
      await page.click('#devices .device.external-fx .dev-remove');
      await page.evaluate(() => { window.__external = null; });
    }
    await page.click('.head >> nth=1 >> .name');
    await page.waitForFunction(() => ripple.ui.lane === 1);
    await page.click('#devices .inst-choice[data-kind="analog"]');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'synth3' && m.track === 1 && m.kind === 6 && m.floats.length === 49), null, { timeout: 5000 });
    await page.keyboard.press('Control+Z');
    await page.waitForFunction(() => !ripple.song.tracks()[1].instrument, null, { timeout: 5000 });
    // The Granulator: named to the native engine, its numbers (code 10) and its (empty) sample.
    await page.click('#devices .inst-choice[data-kind="granulator"]');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'instrument' && m.track === 1 && m.kind === 'granulator'), null, { timeout: 5000 });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'synth3' && m.track === 1 && m.kind === 10 && m.floats.length === 19), null, { timeout: 5000 });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'instsample' && m.track === 1 && m.code === 10 && m.sample === -1), null, { timeout: 5000 });
    await page.keyboard.press('Control+Z');
    await page.waitForFunction(() => !ripple.song.tracks()[1].instrument, null, { timeout: 5000 });
    await page.click('.head >> nth=0 >> .name');
    await page.waitForFunction(() => ripple.ui.lane === 0);

    // A Drum Rack on track 7: the pick (the rack a device of the track), a pad loaded from a
    // dropped file (its chain's Drum Sampler on the chain's lane, its audio up as a raw sample), a
    // click auditions it, and the status lights the pad (its chain's bit).
    await page.click('.head >> nth=6 >> .name');
    await page.waitForFunction(() => ripple.ui.lane === 6);
    await page.click('#devices .inst-choice[data-kind="drums"]');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'devices' && m.track === 6 && m.units.some((u) => u.code === 66) && m.chains?.length === 1));
    const padLane = 0x10000 + 6 * 128; // CHAIN_LANE + track * CHAINS_PER_TRACK
    const before = samples;
    await page.evaluate(() => {
      const n = 4800, buf = new ArrayBuffer(44 + 2 * n), v = new DataView(buf);
      const str = (o, t) => [...t].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
      str(0, 'RIFF'); v.setUint32(4, 36 + 2 * n, true); str(8, 'WAVEfmt '); v.setUint32(16, 16, true);
      v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, 48000, true); v.setUint32(28, 96000, true);
      v.setUint16(32, 2, true); v.setUint16(34, 16, true); str(36, 'data'); v.setUint32(40, 2 * n, true);
      for (let i = 0; i < n; i++) v.setInt16(44 + 2 * i, Math.round(Math.sin(i / 20) * 20000), true);
      const dt = new DataTransfer();
      dt.items.add(new File([buf], 'Snare.wav', { type: 'audio/wav' }));
      document.querySelector('#devices .pad[data-note="38"]').dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }));
    });
    await page.waitForFunction((lane) => window.__sent.some((m) => m.type === 'instrument' && m.track === lane && m.kind === 'drums' && m.synth)
      && window.__sent.some((m) => m.type === 'pad' && m.track === lane && m.pad === 0 && m.sample > 0 && m.settings?.oneShot === true && m.settings.choke === 0), padLane, { timeout: 10000 });
    assert.equal(samples, before + 1, 'the pad\'s audio went up');
    await page.click('#devices .pad[data-note="38"]');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'audition' && m.track === 6 && m.pitch === 38 && m.velocity > 0) && window.__sent.some((m) => m.type === 'audition' && m.pitch === 38 && m.velocity === 0));
    await page.evaluate(() => { window.__padBits = 1; });
    await page.waitForSelector('#devices .pad[data-note="38"].hit', { timeout: 5000 });
    await page.evaluate(() => { window.__padBits = 0; });
    // A VST3 instrument plays the pad's chain (M19): picked from the chain's VST3 button, it
    // loads on the chain's lane (the instrument slot) in place of the Drum Sampler, and goes.
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.click('#devices .drum-rack .chain-plugin .chain-plug-add');
    await page.click('#devices .drum-rack .chain-plugin .plug-choice >> text=Organ');
    await page.waitForFunction((lane) => window.__sent.some((m) => m.type === 'plugin' && m.track === lane && m.slot === -1 && m.path === 'C:/x/Organ.vst3'), padLane, { timeout: 5000 });
    await page.waitForSelector('#devices .drum-rack .chain-plugin .plug-name >> text=Organ');
    assert.ok(await page.evaluate(() => ripple.L.topInstrument(ripple.song.tracks()[6].devices).chains.some((c) => c.plugin?.name === 'Organ' && c.plugin.slot === -1)), 'saved with the chain');
    await page.click('#devices .drum-rack .chain-plugin .plug-remove');
    await page.waitForFunction((lane) => window.__sent.some((m) => m.type === 'plugin' && m.track === lane && m.slot === -1 && !m.path), padLane, { timeout: 5000 });
    // Undone twice: the pad's Drum Sampler is back.
    await page.evaluate(async () => { await ripple.song.undo(); await ripple.song.undo(); });
    await page.waitForFunction(() => ripple.L.topInstrument(ripple.song.tracks()[6].devices).chains.some((c) => !c.plugin && ripple.L.chainInstrument(c)?.kind === 'drumSampler'));
    // The Sampler's settings go out when a knob moves.
    await page.click('#devices .inst-choice[data-kind="sampler"]');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'instrument' && m.track === 6 && m.kind === 'sampler') && window.__sent.some((m) => m.type === 'sampler' && m.track === 6 && m.settings?.root === 60));
    await page.click('#devices .inst-choice[data-kind="drums"]');
    await page.waitForFunction(() => ripple.song.tracks()[6].instrumentKind === 'drums');

    // Export: rendered by the desktop engine from the song's messages (no loop, plug-ins with
    // their states), passes for the loudness target, then encoded on the page.
    await page.keyboard.press('Control+Shift+R');
    await page.selectOption('#export-format', 'wav-16');
    await page.selectOption('#export-loudness', '-14');
    await page.click('#export-go');
    await page.waitForFunction(() => window.ripple.lastExport?.path);
    // Written into the song's Exports folder by the app, not downloaded.
    assert.equal(written.length, 1);
    assert.equal(written[0].name, 'Demo song.wav');
    assert.equal(written[0].bytes.toString('latin1', 0, 4), 'RIFF');
    assert.match(await page.evaluate(() => ripple.lastExport.path), /Ripple Workspace\\Demo song\\Exports\\Demo song\.wav$/);
    const r = await page.evaluate(() => window.__render);
    assert.ok(r.frames > 48000 && r.start === 0, `frames ${r.frames}`);
    assert.ok(r.messages.some((m) => m.type === 'clip') && r.messages.some((m) => m.type === 'timing'), 'the song goes with it');
    assert.ok(!r.messages.some((m) => m.type === 'loop' || m.type === 'play'), 'nothing live');
    assert.ok(r.messages.some((m) => m.type === 'pad' && m.track === padLane && m.pad === 0 && m.sample > 0), 'the Drum Rack goes with it');
    assert.ok(r.messages.some((m) => m.type === 'instrument' && m.track === padLane && m.kind === 'drums'));
    assert.ok(!r.messages.some((m) => m.type === 'audition'), 'auditions are live only');
    assert.ok(r.messages.some((m) => m.type === 'devices' && m.track === 6 && m.chains?.[0]?.chains === 1), 'the Drum Rack\'s pad chains go with it');
    assert.ok(r.messages.some((m) => m.type === 'devices' && m.track === 0 && m.units.some((u) => u.code === 7 && u.on)), 'the Delay insert goes with it');
    // A loudness target renders the song once before the master (chain off, fader at 1); the
    // limiter passes run in the app on the render it keeps, and only the last is kept.
    assert.deepEqual(r.messages.slice(-3).map((m) => m.type), ['masterfx', 'devices', 'master']);
    assert.ok(!r.messages.at(-3).limiter.on && r.messages.at(-1).gain === 1, 'rendered before the master');
    assert.ok(r.messages.at(-2).track === 0xffff && r.messages.at(-2).units.every((u) => !u.on), 'every master device off');
    assert.equal(r.renders, 1, 'rendered once');
    const passes = await page.evaluate(() => window.__passes);
    assert.ok(passes.length >= 3, `passes: ${passes.length}`);
    assert.ok(passes.slice(0, -1).every((m) => !m.keep) && passes.at(-1).keep, 'only the chosen pass is kept');
    assert.deepEqual(passes.at(-1).chain, passes.at(-2).chain, 'and it is the one that measured right');
    assert.ok(passes.every((m) => m.chain[0].limiter.on && m.chain[1].units.some((u) => u.code === 13 && u.on) && m.chain[2].type === 'master'), 'each with the limiter on');
    const ex = await page.evaluate(() => ripple.lastExport);
    assert.ok(ex.bytes > 48000 * 4, JSON.stringify(ex));
    assert.ok(Math.abs(ex.lufs + 14) < 0.3, `the measure comes from the app: ${JSON.stringify(ex)}`);

    // Stems: every track with clips, in one pass of the app's engine tapped after the faders;
    // each fetched, encoded on the page and written into the Exports folder by the pattern.
    written.length = 0;
    await page.keyboard.press('Control+Shift+R');
    await page.selectOption('#export-format', 'wav-24');
    await page.selectOption('#export-track', 'all');
    await page.fill('#export-name', '{n} {track}');
    await page.click('#export-go');
    await page.waitForFunction(() => window.ripple.lastExport?.files);
    const stemRender = await page.evaluate(() => window.__render);
    const want = await page.evaluate(() => [...new Set(ripple.ui.clips.map((c) => c.lane))].sort((a, b) => a - b));
    assert.deepEqual(stemRender.stems, want, 'the tracks tapped in the one render');
    assert.ok(!stemRender.messages.some((m) => m.type === 'solo' && m.on), 'nothing soloed');
    assert.equal(written.length, want.length, 'a file a stem');
    const names = await page.evaluate(() => ripple.ui.tracks.map((t) => t.name));
    assert.deepEqual(written.map((w) => w.name), want.map((l, i) => `${String(i + 1).padStart(2, '0')} ${names[l]}.wav`));
    const peaks = await page.evaluate(() => ripple.lastExport.files.map((f) => f.peak));
    assert.ok(peaks.every((p, i) => Math.abs(p - 0.1 * (i + 1)) < 0.01), `each stem its own: ${peaks}`);
    // With the return and master effects: one soloed render each.
    written.length = 0;
    const rendersBefore = stemRender.renders;
    await page.keyboard.press('Control+Shift+R');
    await page.selectOption('#export-track', `track:${want[0]}`);
    await page.check('#export-fx');
    await page.click('#export-go');
    await page.waitForFunction((n) => window.__render.renders === n + 1 && window.ripple.lastExport?.files?.length === 1, rendersBefore);
    const solo = await page.evaluate(() => window.__render);
    assert.ok(!solo.stems, 'no taps');
    assert.deepEqual(solo.messages.filter((m) => m.type === 'solo'), [{ type: 'solo', track: want[0], on: true }]);
    assert.equal(written.length, 1);
    await page.keyboard.press('Control+Shift+R');
    await page.uncheck('#export-fx');
    await page.selectOption('#export-track', 'master');
    await page.keyboard.press('Escape');

    // The render matrix through the app's engine: two ranges × the master and a track, each
    // range in one render (the track tapped while the master renders), every file into the
    // Exports folder by the pattern.
    {
      written.length = 0;
      const before = await page.evaluate(() => window.__render.renders);
      await page.evaluate(() => ripple.commands.run('export'));
      await page.check('#export-matrix');
      await page.evaluate(() => document.querySelectorAll('#export-mx input').forEach((i) => { i.checked = false; }));
      const intro = await page.evaluate(() => ripple.L.sectionsOf(ripple.song.room).find((x) => x.name === 'Intro'));
      await page.check('#export-mx-ranges input[data-key="song"]');
      await page.check(`#export-mx-ranges input[data-key="section:${intro.id}"]`);
      await page.check('#export-mx-sources input[data-key="master"]');
      await page.check(`#export-mx-sources input[data-key="track:${want[0]}"]`);
      await page.selectOption('#export-loudness', 'none');
      await page.fill('#export-name', '{range} {track}');
      await page.click('#export-go');
      // Four files of the whole song encoded in the page, and the stand-in's renders made in Node:
      // CPU work that takes 10 s and more on a busy machine (not a wait on an event), so a long timeout.
      await page.waitForFunction(() => window.ripple.lastExport?.matrix && window.ripple.lastExport.paths?.length === 4, null, { timeout: 60000 });
      const mr = await page.evaluate(() => window.__render);
      assert.equal(mr.renders, before + 2, 'one render a range');
      assert.deepEqual(mr.stems, [want[0]], 'the track tapped while the master renders');
      assert.ok(mr.start === Math.round(intro.t * 48000) && Math.abs(mr.frames - 30 * 48000) <= 1, `the section: ${mr.start} + ${mr.frames}`);
      assert.deepEqual(written.map((w) => w.name), ['Song Master.wav', `Song ${names[want[0]]}.wav`, 'Intro Master.wav', `Intro ${names[want[0]]}.wav`]);
      await page.evaluate(() => { ripple.song.quiet({ cmd: 'setRenderMatrix', matrix: { on: false } }); });
    }

    // MIDI files in the desktop app: the song's MIDI goes into its Exports folder.
    {
      written.length = 0;
      await page.evaluate(() => ripple.testEdit('MIDI clip', (w, r) => ripple.L.addMidiClip(w, r, { lane: 6, at: 0, len: 2, notes: [{ p: 36, t: 0, d: 0.5, v: 100 }] })));
      await page.evaluate(() => ripple.commands.run('export-midi-song'));
      await page.waitForFunction(() => window.ripple.lastMidiExport);
      assert.equal(written.length, 1);
      assert.equal(written[0].name, 'Demo song.mid');
      assert.equal(written[0].bytes.toString('latin1', 0, 4), 'MThd');
      await page.evaluate(() => ripple.song.undo());
    }

    // Freeze: the app's engine renders the song with the track at unity, tapped after its fader
    // (with its plug-ins); the recording goes into the song's Frozen folder and plays in place
    // of the track's clips. Unfreeze brings them back.
    {
      written.length = 0;
      const lane = want[0];
      const before = await page.evaluate(() => window.__render.renders);
      await page.evaluate((l) => { ripple.ui.lane = l; ripple.commands.run('freeze'); }, lane);
      await page.waitForFunction((l) => !!ripple.song.tracks()[l].frozen, lane, { timeout: 15000 });
      const fr = await page.evaluate(() => window.__render);
      assert.equal(fr.renders, before + 1, 'one render');
      assert.deepEqual(fr.stems, [lane], 'the track tapped');
      const gain = fr.messages.filter((m) => m.type === 'gain' && m.track === lane).at(-1);
      const pan = fr.messages.filter((m) => m.type === 'pan' && m.track === lane).at(-1);
      assert.ok(Math.abs(gain.gain - Math.SQRT2) < 1e-9 && pan.pan === 0, `rendered at unity (${gain.gain}, ${pan.pan})`);
      assert.ok(!fr.messages.some((m) => m.type === 'solo' && m.on), 'nothing soloed');
      assert.equal(written.length, 1);
      assert.equal(written[0].folder, 'Frozen');
      assert.match(written[0].name, /\(frozen\)\.wav$/);
      assert.equal(written[0].bytes.toString('ascii', 0, 4), 'RIFF');
      await page.waitForFunction((l) => ripple.song.placed.has(`frozen-${l}`), lane, { timeout: 10000 });
      await page.evaluate((l) => ripple.freezing.unfreeze(l), lane);
      await page.waitForFunction((l) => !ripple.song.tracks()[l].frozen && !ripple.song.placed.has(`frozen-${l}`), lane, { timeout: 10000 });
    }

    // Hardware in renders (M23 bug 2): with an External Audio Effect on the track, Freeze and
    // Export play through the interface in real time (the app's render asked with realtime), a
    // panel showing how far it is with Cancel; Cancel stops it and freezes nothing.
    {
      const lane = want[0];
      await page.evaluate((l) => ripple.testEdit('Add device', (w, r) => ripple.L.insertDevice(w, r, l, 'externalFx')), lane);
      await page.evaluate((l) => { ripple.ui.lane = l; ripple.commands.run('freeze'); }, lane);
      await page.waitForSelector('.hw-render', { timeout: 10000 });
      assert.equal(await page.evaluate(() => window.__render.realtime), true, 'rendered in real time');
      await page.waitForFunction(() => /Playing through the audio interface/.test(document.querySelector('.hw-render .hint')?.textContent || ''));
      await page.click('.hw-render button');
      await page.waitForFunction(() => !document.querySelector('.hw-render') && /Freeze cancelled/.test(document.querySelector('#toast.show')?.textContent || ''), null, { timeout: 5000 });
      assert.equal(await page.evaluate(() => window.__rtCancels), 1);
      assert.ok(await page.evaluate((l) => !ripple.song.tracks()[l].frozen, lane), 'nothing frozen');
      // To its end, it freezes.
      await page.evaluate(() => { window.__rtAuto = true; });
      await page.evaluate((l) => { ripple.ui.lane = l; ripple.commands.run('freeze'); }, lane);
      await page.waitForFunction((l) => !!ripple.song.tracks()[l].frozen, lane, { timeout: 15000 });
      assert.equal(await page.evaluate(() => window.__render.realtime), true);
      assert.ok(await page.evaluate(() => !document.querySelector('.hw-render')), 'the panel goes');
      await page.evaluate((l) => ripple.freezing.unfreeze(l), lane);
      await page.waitForFunction((l) => !ripple.song.tracks()[l].frozen, lane, { timeout: 10000 });
      // Export says so before it starts, and renders in real time; Cancel there stops it too.
      await page.evaluate(() => { window.__rtAuto = false; });
      await page.keyboard.press('Control+Shift+R');
      await page.waitForSelector('#export-box:not([hidden]) .export-hw:not([hidden])', { timeout: 5000 });
      assert.match(await page.evaluate(() => document.querySelector('.export-hw').textContent), /exports in real time/);
      const renders = await page.evaluate(() => window.__render.renders);
      await page.click('#export-go');
      await page.waitForFunction((n) => window.__render.renders === n + 1, renders);
      assert.equal(await page.evaluate(() => window.__render.realtime), true);
      await page.click('#export-cancel');
      await page.waitForFunction(() => window.__rtCancels === 2, null, { timeout: 5000 });
      await page.evaluate(() => { window.__rtAuto = true; });
      await page.evaluate((l) => ripple.testEdit('Remove device', (w, r) => ripple.L.removeDevice(w, r, l, 'externalFx')), lane);
      await page.waitForFunction((l) => !ripple.L.flatDevices(ripple.song.tracks()[l].devices).some((d) => d.kind === 'externalFx'), lane);
    }

    // Separate to Stems (the network mocked): the stems also go into the song's Stems folder.
    {
      written.length = 0;
      await page.evaluate(() => { window.__rippleMlMock = true; });
      const n = await page.evaluate(() => ripple.song.clips().length);
      const src = await page.evaluate(() => { const c = ripple.song.clips().find((x) => !x.midi && !x.frozen); ripple.ui.sel = new Set([c.id]); return c.name; });
      await page.evaluate(() => { ripple.convert.separateClips(); });
      await page.click('.ml-box .ml-go');
      await page.waitForFunction((k) => ripple.song.clips().length === k + 4, n, { timeout: 60000 });
      assert.deepEqual(written.map((w) => [w.folder, w.name]), ['Vocals', 'Drums', 'Bass', 'Other'].map((s) => ['Stems', `${src} (${s}).wav`]));
      assert.ok(written.every((w) => w.bytes.toString('ascii', 0, 4) === 'RIFF'));
      await page.evaluate(() => ripple.song.undo());
      assert.equal(await page.evaluate(() => ripple.song.clips().length), n);
    }

    // Project versions in the desktop app are files in the song's own folder (Versions/), so
    // copying the folder takes them along: save, change, restore.
    {
      const v = await page.evaluate(() => ripple.versions.save('Desktop version'));
      assert.equal(v.name, 'Desktop version');
      assert.ok(v.id.startsWith('file:'), `kept in the song folder (${v.id})`);
      const files = [...projectFiles.keys()];
      assert.ok(files.some((k) => /\/Versions\/.* Desktop version .*\.version\.json$/.test(k)), files.join(', '));
      const was = await page.evaluate(() => ripple.song.tracks()[0].gain);
      await page.evaluate(() => ripple.testEdit('Volume', (w, r) => ripple.L.setTrack(w, r, 0, { gain: 0.25 })));
      await page.evaluate((id) => ripple.versions.restore(id), v.id);
      assert.equal(await page.evaluate(() => ripple.song.tracks()[0].gain), was);
    }

    // MIDI: the app opens the keyboards itself. Arming an instrument track tells it which
    // tracks they play (Web MIDI is never asked for); notes it played come back and recording
    // writes them into a clip where they landed.
    await page.evaluate(() => { window.__midiAsked = 0; navigator.requestMIDIAccess = async () => { window.__midiAsked++; throw new Error('no'); }; });
    await page.keyboard.press('Escape');
    await page.click('.head >> nth=4 >> .name');
    await page.keyboard.press('Control+Shift+M');
    await page.waitForFunction(() => !!ripple.song.tracks()[4].instrument);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Home');
    await page.keyboard.press('a');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'miditargets' && m.tracks.join() === '4'), null, { timeout: 5000 });
    await page.waitForFunction(() => document.querySelector('#midi-status').textContent === 'MIDI 1');
    await page.keyboard.press('r');
    await page.waitForFunction(() => ripple.engine.position() > 24000, null, { timeout: 5000 });
    await page.evaluate(() => {
      const t = ripple.engine.position() / 48000;
      window.__ripple({ type: 'midiin', pitch: 64, velocity: 100, t });
      window.__ripple({ type: 'midiin', pitch: 64, velocity: 0, t: t + 0.25 });
      // The app played a bend itself and tells the page, which writes it down.
      window.__ripple({ type: 'midicc', channel: 0, kind: 1, number: 0, value: 0.5 });
    });
    const clipsBefore = await page.evaluate(() => ripple.song.midiClips().length);
    await page.keyboard.press('Space');
    await page.waitForFunction((n) => ripple.song.midiClips().length === n + 1, clipsBefore, { timeout: 5000 });
    const recorded = await page.evaluate(() => ripple.song.midiClips().find((c) => c.name === 'Recorded').notes);
    assert.equal(recorded.length, 1, 'the note played was recorded');
    assert.equal(recorded[0].p, 64);
    assert.equal(await page.evaluate(() => window.__midiAsked), 0, 'Web MIDI stays out of it');
    assert.ok(!(await page.evaluate(() => window.__sent.some((m) => m.type === 'note' && m.pitch === 64))), 'nothing doubled through the page');
    const bent = await page.evaluate(() => ripple.song.midiClips().find((c) => c.name === 'Recorded').controls);
    assert.ok(bent.some((x) => x[1] === 1 && Math.abs(x[3] - 0.5) < 0.01), `the bend was recorded: ${JSON.stringify(bent)}`);
    assert.ok(!(await page.evaluate(() => window.__sent.some((m) => m.type === 'control'))), 'nor its controllers');

    // MIDI map mode with the app's MIDI: a CC the app forwards maps track 5's volume; the app
    // is told CC 7 is mapped (so it stops playing it); then CC 7 moves the volume.
    await page.keyboard.press('Control+Alt+k');
    await page.click('.head >> nth=4 >> .vol');
    await page.evaluate(() => window.__ripple({ type: 'midicc', device: 'Knobs', channel: 0, kind: 0, number: 7, value: 0.5 }));
    await page.waitForFunction(() => ripple.song.room.midiMap?.length === 1 && ripple.song.room.midiMap[0].target === 'track:4:gain');
    // The app is told exactly which device, channel and CC to swallow: CC 7 on the Knobs'
    // channel 1, so the keyboard's CC 7 (and the Knobs' other channels) still play.
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'midimapped' && m.ccs.join() === '7' && m.notes.length === 0
      && m.maps?.length === 1 && m.maps[0].type === 'cc' && m.maps[0].channel === 0 && m.maps[0].number === 7 && m.maps[0].device === 'Knobs'));
    await page.keyboard.press('Escape');
    // Another device's CC 7, or another channel's, doesn't move it.
    const g4 = await page.evaluate(() => ripple.song.tracks()[4].gain);
    await page.evaluate(() => { window.__ripple({ type: 'midicc', device: 'Keys', channel: 0, kind: 0, number: 7, value: 0 }); window.__ripple({ type: 'midicc', device: 'Knobs', channel: 3, kind: 0, number: 7, value: 0 }); });
    await page.waitForTimeout(150);
    assert.equal(await page.evaluate(() => ripple.song.tracks()[4].gain), g4, 'only the mapped device and channel');
    await page.evaluate(() => window.__ripple({ type: 'midicc', device: 'Knobs', channel: 0, kind: 0, number: 7, value: 0 }));
    await page.waitForFunction(() => ripple.song.tracks()[4].gain === 0, null, { timeout: 3000 });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'gain' && m.track === 4 && m.gain === 0), null, { timeout: 3000 });
    await page.keyboard.press('Control+Alt+k');
    await page.click('.head >> nth=4 >> .vol');
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'midimapped' && m.ccs.length === 0));
    await page.keyboard.press('Escape');
    await page.keyboard.press('a');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'miditargets' && m.tracks.length === 0), null, { timeout: 5000 });

    // Session View: a clip copied into a slot goes to the native engine's slot table (its sample
    // and loop), launching it as a launchslot message (its row and frame), a stop as a launch with
    // no clip, and Back to
    // Arrangement as its own message.
    await page.keyboard.press('Tab');
    await page.waitForSelector('#session:not([hidden]) .slot');
    const c0 = await page.evaluate(() => { const c = ripple.song.clips()[0]; return { id: c.id, lane: c.lane }; });
    assert.ok(await page.evaluate(({ id, lane }) => ripple.session.dropClip(id, lane, 'scene-1'), c0));
    await page.keyboard.press('Enter');
    // The slot goes into the engine's table (the engine runs follow actions and Repeat from
    // it), then launches by its row.
    await page.waitForFunction((lane) => window.__sent.some((m) => m.type === 'slot' && m.track === lane && m.scene === 0 && m.clip?.audio?.sample > 0 && m.clip.len > 0 && m.clip.audio.len > 0), c0.lane, { timeout: 5000 });
    await page.waitForFunction((lane) => window.__sent.some((m) => m.type === 'launchslot' && m.track === lane && m.scene === 0 && m.at >= 0), c0.lane, { timeout: 5000 });
    await page.waitForSelector('.slot.playing');
    await page.keyboard.press('0');
    await page.waitForFunction((lane) => window.__sent.some((m) => m.type === 'launch' && m.track === lane && m.clip === null && m.at > 0), c0.lane);
    await page.click('.ses-back');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'arrangement'));
    await page.keyboard.press('Space');
    await page.keyboard.press('Tab');

    // The browser's Places in the desktop app: a folder added with the picker (the app's), listed
    // through the IPC, its file read through /file, previewed, and copied into the song.
    await page.keyboard.press('Control+Alt+b');
    await page.waitForSelector('#browser:not([hidden]) .br-row');
    await page.click('.br-add');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'addplace'));
    await page.waitForSelector('.br-cat.on >> text=Samples');
    await page.waitForFunction(() => ripple.browser.rows.map((r) => ripple.browser.tree.get(r.id).name).join() === 'Drums,tone 440');
    assert.ok(await page.evaluate(() => window.__sent.some((m) => m.type === 'listdir' && m.path === 'C:\\Samples')));
    // The background scan lists the sub-folder too, so search finds what's in it.
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'listdir' && m.path === 'C:\\Samples\\Drums'));
    await page.fill('.br-search', 'deep kick');
    await page.waitForFunction(() => ripple.browser.rows[0]?.id === 'pn-C:\\Samples\\Drums\\deep kick.wav');
    await page.fill('.br-search', '');
    // Right opens the folder; selecting the file previews it.
    await page.click('.br-row:not([hidden]) >> text=Drums');
    await page.keyboard.press('ArrowRight');
    await page.waitForSelector('.br-row:not([hidden]) >> text=deep kick');
    await page.keyboard.press('ArrowDown');
    await page.waitForFunction(() => ripple.browser.preview.state.name === 'deep kick');
    assert.deepEqual(read, ['C:\\Samples\\Drums\\deep kick.wav']);
    // The preview plays on the native engine's cue bus (through the interface), not the page's.
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'cue' && m.sample > 0 && m.gain > 0), null, { timeout: 5000 });
    // Enter: a clip on the selected track (its audio sent up to the engine), kept in the song.
    await page.evaluate(() => { ripple.ui.lane = 3; });
    const up = samples;
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => ripple.song.clips().some((c) => c.name === 'deep kick' && c.lane === 3));
    assert.ok(samples > up, 'its audio went to the native engine');
    assert.ok(await page.evaluate(() => { const c = ripple.song.clips().find((x) => x.name === 'deep kick'); return !!ripple.song.files[c.media]?.data; }), 'a copy in the song: no outside reference');
    // Plug-ins show under their category.
    await page.click('.br-cat[data-cat="plugins"]');
    await page.waitForFunction(() => [...ripple.browser.tree.nodes.values()].some((n) => n.kind === 'plugin' && n.name === 'Verb'));
    await page.keyboard.press('Control+Alt+b');

    // Ext. Out and Cue Out (M19): an interface with six outputs gives the mixer's Out two more
    // pairs; a track sent to 3/4 tells the engine, kept in the song; the master's Cue picks 5/6.
    await page.evaluate(() => { window.__sent.length = 0; window.__outputs = 6; localStorage.removeItem('ripple.cueOut'); ripple.mixer.setOpen(true); });
    await page.waitForSelector('#mixer .strip.track select[title^="Where its sound goes"] >> nth=0');
    await page.waitForFunction(() => [...document.querySelectorAll('#mixer .strip.track select[title^="Where its sound goes"]')][0]?.options.length >= 3);
    await page.selectOption('#mixer .strip.track select[title^="Where its sound goes"] >> nth=0', { label: 'Ext. Out 3/4' });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'extout' && m.track === 0 && m.pair === 1));
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].extOut), 1, 'kept in the song');
    await page.selectOption('#mixer .strip.master .io-cue select', { label: '5/6' });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'cueout' && m.pair === 2));
    assert.equal(await page.evaluate(() => localStorage.getItem('ripple.cueOut')), '2', 'this computer\'s setting');
    await page.selectOption('#mixer .strip.track select[title^="Where its sound goes"] >> nth=0', { label: 'Master' });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'extout' && m.track === 0 && m.pair === 0));
    await page.evaluate(() => { ripple.mixer.setOpen(false); window.__outputs = 2; localStorage.removeItem('ripple.cueOut'); });

    // W1: a multi-output instrument (Organ: outs 3-4 and 5) on track 6 lists its outputs on its
    // plug-in row; track 7 (an audio track for this) in its Audio From picks track 6, then "Organ 3-4" beside the taps: the
    // route tells the engine (out 0), the song keeps it, the row names the track that plays
    // it. A plug-in with a sidechain input (Verb) on track 2 picks track 1 as its key: the
    // devices message names the sidechain its slot hears, the route its source. Undone, both go.
    {
      const mark = await page.evaluate(() => ripple.song.undos.length);
      await page.evaluate(() => { window.__sent.length = 0; if (ripple.ui.playing) ripple.commands.run('play'); });
      await page.evaluate(() => ripple.testEdit('Organ', (w, r) => { ripple.L.setInstrument(w, r, 5, 'synth'); ripple.L.setInstrument(w, r, 6, null); return ripple.L.setPlugin(w, r, 5, -1, { path: 'C:/x/Organ.vst3', cid: '11'.repeat(16), name: 'Organ', instrument: true }); }));
      await page.waitForFunction(() => ripple.song.pluginBuses.get('5:-1')?.outs.length === 2, null, { timeout: 5000 });
      await page.evaluate(() => { ripple.ui.lane = 5; ripple.ui.sel = new Set(); ripple.ui.master = false; ripple.ui.ret = null; });
      await page.waitForSelector('#devices .plug-outs[data-slot="-1"] .plug-out[data-out="0"]');
      assert.match(await page.locator('#devices .plug-out[data-out="0"]').innerText(), /^Out 3-4 Drums: not used$/);
      await page.evaluate(() => { if (!ripple.mixer.open) ripple.commands.run('mixer'); });
      const from = page.locator('#mixer .strip[data-lane="6"] .io-in select');
      await from.waitFor();
      const six = await from.evaluate((s) => [...s.options].find((o) => o.text.startsWith('6 ')).text);
      await from.selectOption({ label: six });
      await page.waitForFunction(() => ripple.song.tracks()[6].input?.from === 5);
      const tap = page.locator('#mixer .strip[data-lane="6"] .io-tap select');
      await page.waitForFunction(() => [...document.querySelectorAll('#mixer .strip[data-lane="6"] .io-tap select option')].some((o) => o.text === 'Organ 3-4'));
      assert.deepEqual(await tap.evaluate((s) => [...s.options].map((o) => o.text)), ['Pre FX', 'Post FX', 'Post Mixer', 'Organ 3-4', 'Organ 5']);
      await tap.selectOption({ label: 'Organ 3-4' });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'route' && m.track === 6 && m.from === 5 && m.out === 0), null, { timeout: 5000 });
      assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[6].input), { from: 5, tap: 'mixer', out: 0 }, 'kept in the song');
      await page.waitForFunction(() => /^Out 3-4 Drums: 7 /.test(document.querySelector('#devices .plug-out[data-out="0"]')?.textContent || ''));
      // Back to a tap: the track itself again.
      await page.locator('#mixer .strip[data-lane="6"] .io-tap select').selectOption({ label: 'Post FX' });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'route' && m.track === 6 && m.from === 5 && m.out === -1 && m.tap === 1), null, { timeout: 5000 });
      await page.evaluate(() => { if (ripple.mixer.open) ripple.commands.run('mixer'); });
      // The sidechain key of Verb in track 2's first slot.
      await page.evaluate(() => ripple.testEdit('Verb', (w, r) => ripple.L.setPlugin(w, r, 1, 0, { path: 'C:/x/Verb.vst3', cid: '00'.repeat(16), name: 'Verb' })));
      await page.waitForFunction(() => ripple.song.pluginBuses.get('1:0')?.key === 'Sidechain', null, { timeout: 5000 });
      await page.evaluate(() => { ripple.ui.lane = 1; });
      const key = page.locator('#devices .plug-key[data-slot="0"] select');
      await key.waitFor();
      const one = await key.evaluate((s) => [...s.options].find((o) => o.text.startsWith('1 ')).text);
      await key.selectOption({ label: one });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'devices' && m.track === 1 && m.plugKeys?.[0] === 0), null, { timeout: 5000 });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'route' && m.track === 1 && m.keys?.[0]?.[0] === 0), null, { timeout: 5000 });
      assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[1].devices.find((d) => d.kind === 'plugin').sidechain), { from: [0], pre: false });
      await page.evaluate(() => { window.__sent.length = 0; });
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'route' && m.track === 6 && m.from === -1), null, { timeout: 5000 });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'plugin' && m.track === 1 && m.slot === 0 && !m.path), null, { timeout: 5000 });
      assert.ok(await page.evaluate(() => !ripple.song.pluginBuses.has('5:-1') && !ripple.song.pluginBuses.has('1:0')), 'their buses go with them');
    }

    // Sync (M17): MIDI clock out to the app's outputs; MIDI clock in from its inputs moves the
    // tempo and starts the transport; Link sends the song's tempo and follows the session's.
    await page.evaluate(() => { window.__sent.length = 0; if (ripple.ui.playing) ripple.commands.run('play'); });
    await page.evaluate(() => ripple.commands.run('midi-clock-out'));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.clockOut?.join() === 'Synth' && m.link === false));
    const undos0 = await page.evaluate(() => ripple.song.undos.length);
    await page.evaluate(() => ripple.commands.run('midi-clock-in'));
    await page.evaluate(() => {
      const t0 = 5e9;
      const at = (i) => t0 + i * 25e6; // 100 bpm: a tick every 25 ms
      window.__ripple({ type: 'midiclock', device: 'Drum machine', data: [0xF2, 0, 0], t: t0 - 1e6 });
      window.__ripple({ type: 'midiclock', device: 'Drum machine', data: [0xFA], t: t0 - 5e5 });
      for (let i = 0; i < 96; i++) window.__ripple({ type: 'midiclock', device: 'Drum machine', data: [0xF8], t: at(i) });
    });
    await page.waitForFunction(() => Math.abs(ripple.song.tempo().bpm - 100) < 0.5, null, { timeout: 5000 });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'play'), null, { timeout: 5000 });
    // M18: the clock goes on with the engine's heard beat 10 ms behind it: the phase lock nudges
    // the transport forward by about 480 frames, and following has left no undo steps.
    await page.evaluate(() => {
      const t0 = 5e9;
      for (let i = 96; i < 192; i++) window.__ripple({ type: 'midiclock', device: 'Drum machine', data: [0xF8], t: t0 + i * 25e6, beat: i / 24 - 0.01 * (100 / 60) });
    });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'nudge' && Math.abs(m.frames - 480) < 30), null, { timeout: 5000 });
    assert.equal(await page.evaluate(() => ripple.song.undos.length), undos0, 'following MIDI clock adds no undo steps');
    await page.evaluate(() => window.__ripple({ type: 'midiclock', device: 'Drum machine', data: [0xFC], t: 9e9 }));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'stop'), null, { timeout: 5000 });
    await page.evaluate(() => { ripple.commands.run('midi-clock-in'); ripple.commands.run('midi-clock-out'); window.__sent.length = 0; window.__linkPeers = 2; });
    assert.equal(await page.evaluate(() => ripple.song.undos.length), undos0 + 1, 'one step back when following stops');
    assert.match(await page.evaluate(() => ripple.song.undos.at(-1).label), /MIDI clock/);
    await page.evaluate(() => ripple.commands.run('link'));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'linktempo' && Math.abs(m.bpm - 100) < 0.5) && window.__sent.some((m) => m.type === 'sync' && m.link === true));
    await page.waitForFunction(() => document.getElementById('link-btn').textContent === 'Link 2', null, { timeout: 5000 });
    await page.evaluate(() => window.__ripple({ type: 'link', bpm: 133 }));
    await page.waitForFunction(() => ripple.song.tempo().bpm === 133, null, { timeout: 5000 });
    assert.equal(await page.evaluate(() => ripple.song.undos.length), undos0 + 1, 'Link adds no undo steps while on');
    await page.evaluate(() => ripple.commands.run('link'));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.link === false));
    assert.equal(await page.evaluate(() => ripple.song.undos.length), undos0 + 2);

    // Monitor In on a track header goes to the native engine as its monitor message.
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.locator('.head[data-lane="3"] .mon-in').click();
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'monitor' && m.track === 3 && m.mode === 'in'), null, { timeout: 5000 });
    await page.locator('.head[data-lane="3"] .mon-auto').click();
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'monitor' && m.track === 3 && m.mode === 'auto'), null, { timeout: 5000 });

    // Audio: the header shows the latency; the dialog changes the buffer size.
    await page.waitForFunction(() => document.querySelector('#audio').textContent === '6.1 ms');
    await barClick(page, '#audio');
    await page.selectOption('#audio-buffer', '64');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'buffer' && m.frames === 64));
    await page.waitForFunction(() => document.querySelector('#audio').textContent === '4.7 ms');
    // Sync settings in the same box: the clock-out delay and Link's quantum go to the app.
    await page.fill('#sync-delay', '-4.5');
    await page.dispatchEvent('#sync-delay', 'change');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.clockDelay === -4.5));
    await page.selectOption('#link-quantum', '8');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.quantum === 8));
    // Link Arrangement Sync: ticked in the same box, it goes to the app; then, with Link on, a
    // peer at bar 5 positions the song there (a seek to beat 16's frame) before it starts.
    await page.check('#link-arrange');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.arrange === true));
    assert.match(await page.textContent('#link-arrange-note'), /between copies of Ripple Workspace/, 'the Arrangement Sync label');
    // M29: Start Stop Sync shows ticked and fixed under Arrangement Sync; Follow Only goes to the app.
    assert.ok(await page.isChecked('#link-startstop') && await page.isDisabled('#link-startstop'), 'Arrangement Sync includes Start Stop Sync');
    await page.check('#link-follow-only');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.followOnly === true && m.startStop === true));
    // Link Audio: send the master as a named channel; play a peer's channel (listed from the
    // app's status).
    await page.evaluate(() => { window.__linkAudio = { channels: [{ id: '0011223344556677', name: 'Peer Keys', inSession: true }], listeners: 1, channel: 2, lateMs: 12, lost: 0 }; });
    await page.check('#link-audio-send');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.linkAudio?.send === true && m.linkAudio.name === 'Ripple Workspace'));
    await page.waitForFunction(() => [...document.querySelectorAll('#link-audio-from option')].some((o) => o.textContent === 'Peer Keys'), null, { timeout: 5000 });
    await page.selectOption('#link-audio-from', '0011223344556677');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.linkAudio?.from === '0011223344556677'));
    // The Tempo Follower: on, listening to input 2; what it hears moves the song's tempo.
    await page.selectOption('#follow-channel', { value: '1' });
    await page.check('#follow-on');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'tempofollow' && m.channel === 1));
    await page.evaluate(() => window.__ripple({ type: 'tempofollow', bpm: 123, sure: 0.9 }));
    await page.waitForFunction(() => Math.abs(ripple.song.tempo().bpm - 123) < 0.01, null, { timeout: 5000 });
    await page.evaluate(() => { window.__follow = { channel: 1, bpm: 123, sure: 0.9 }; });
    await page.waitForFunction(() => document.getElementById('follow-info').textContent === 'Hearing 123.00 bpm', null, { timeout: 5000 });
    await page.uncheck('#follow-on');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'tempofollow' && m.channel === null));
    await page.click('#audio-close');
    // A track takes Audio From "Link Audio": monitoring it listens to Link Audio's two
    // channels, stereo, past the interface's.
    await page.evaluate(() => { if (!ripple.mixer.open) ripple.commands.run('mixer'); });
    await page.waitForSelector('#mixer .strip');
    const linkFrom = page.locator('#mixer .strip.track').nth(3).locator('.io-in select');
    const linkOption = await linkFrom.evaluate((s) => [...s.options].find((o) => o.text === 'Link Audio').value);
    await linkFrom.selectOption(linkOption);
    await page.waitForFunction(() => ripple.song.tracks()[3].input?.from === 'link');
    await page.evaluate(() => { if (ripple.mixer.open) ripple.commands.run('mixer'); });
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.locator('.head[data-lane="3"] .mon-in').click();
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'input' && m.track === 3 && m.channel === 2 && m.stereo === true), null, { timeout: 5000 });
    await page.locator('.head[data-lane="3"] .mon-auto').click();
    await page.evaluate(() => { window.__sent.length = 0; ripple.commands.run('link'); });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'sync' && m.link === true && m.arrange === true && m.followOnly === true));
    // Follow Only with Link on: the tempo field is held and Space doesn't start the transport;
    // the session's start still does.
    await page.waitForFunction(() => document.getElementById('bpm').disabled, null, { timeout: 5000 });
    await page.evaluate(() => { window.__sent.length = 0; ripple.commands.run('play'); });
    await page.waitForTimeout(200);
    assert.ok(!(await page.evaluate(() => ripple.ui.playing || window.__sent.some((m) => m.type === 'play'))), 'Follow Only: Play waits for the session');
    await page.evaluate(() => window.__ripple({ type: 'link', playing: true }));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'play'), null, { timeout: 5000 });
    await page.evaluate(() => window.__ripple({ type: 'link', playing: false }));
    await page.waitForFunction(() => !ripple.ui.playing, null, { timeout: 5000 });
    await page.evaluate(() => ripple.commands.run('link-follow-only'));
    await page.waitForFunction(() => !document.getElementById('bpm').disabled && window.__sent.some((m) => m.type === 'sync' && m.followOnly === false), null, { timeout: 5000 });
    const bar5 = await page.evaluate(() => Math.round(ripple.L.timeAt(ripple.L.tempoMapOf(ripple.song.room), 16) * 48000));
    await page.evaluate(() => { window.__sent.length = 0; window.__ripple({ type: 'link', locate: 16 }); });
    await page.waitForFunction((f) => window.__sent.some((m) => m.type === 'seek' && m.frame === f), bar5, { timeout: 5000 });
    await page.waitForFunction(() => document.getElementById('barbeat').textContent === '5.1', null, { timeout: 5000 }); // the playhead at bar 5
    await page.evaluate(() => ripple.commands.run('link'));

    // A Patch Effect (Pure Data inside the app): its patch's text goes to the engine before the
    // devices that name it by its hash; the card shows Edit in Pd and Reload (no browser note).
    // Edit in Pd writes the patch into the song's Patches folder and asks the app to open it;
    // the file edited there is read back when the window comes to the front, as one undo step
    // whose new patch goes to the engine again.
    await page.evaluate(() => { window.__sent.length = 0; ripple.ui.lane = 0; ripple.ui.sel = new Set(); });
    const pdMark = await page.evaluate(() => ripple.song.undos.length);
    await page.click('#devices .add-device-btn');
    await page.click('#devices .add-device-menu [data-add="pdEffect"]');
    await page.waitForSelector('#devices .device.pdpatch .pd-edit');
    assert.equal(await page.locator('#devices .device.pdpatch .pd-note').count(), 0, 'no browser note in the app');
    await page.waitForFunction(() => {
      const i = window.__sent.findIndex((m) => m.type === 'pdpatch' && /r param-gain/.test(m.text));
      const j = window.__sent.findIndex((m, k) => k > i && m.type === 'devices' && m.track === 0);
      return i >= 0 && j > i;
    }, null, { timeout: 5000 });
    const songName = await page.evaluate(() => ripple.song.room.title);
    await page.click('#devices .device.pdpatch .pd-edit');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pdopen' && m.name === 'Gain.pd'), null, { timeout: 5000 });
    const patchKey = `${songName}/Patches/Gain.pd`;
    assert.ok(projectFiles.has(patchKey), `the patch is in the song's Patches folder (${[...projectFiles.keys()].filter((k) => k.includes('Patches'))})`);
    const edited = `${projectFiles.get(patchKey).toString('utf8')}#X obj 400 30 r param-mix;\n#X text 400 60 param mix 0 100 50 %;\n`;
    projectFiles.set(patchKey, Buffer.from(edited, 'utf8'));
    await page.evaluate(() => { window.__sent.length = 0; window.dispatchEvent(new Event('focus')); });
    await page.waitForFunction(() => ripple.song.undos.at(-1)?.label === 'Reload patch', null, { timeout: 5000 });
    assert.ok(await page.evaluate(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').patch.text.includes('param-mix')), 'the edit is in the song');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pdpatch' && m.text.includes('param-mix')), null, { timeout: 5000 });
    await page.waitForSelector('#devices .device.pdpatch .param >> text=mix');
    // Isolate patches: the engine is told and the choice is kept on this computer. A patch
    // whose process crashed shows a card with Restart, which asks the engine to restart it.
    await page.evaluate(() => { window.__sent.length = 0; localStorage.removeItem('ripple-lite:pdisolate'); });
    await page.evaluate(() => ripple.commands.run('pd-isolate'));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pdisolate' && m.on === true));
    assert.equal(await page.evaluate(() => localStorage.getItem('ripple-lite:pdisolate')), '1');
    const pdHex = await page.evaluate(async () => {
      const P = await import('/core/devices/pd-patch.js');
      const patch = ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').patch;
      return P.pdHash(P.patchSource(patch)).toString(16).padStart(16, '0');
    });
    await page.evaluate((h) => { window.__pdCrashed = [h]; }, pdHex);
    await page.waitForSelector('#devices .device.pdpatch .pd-crash .pd-restart >> text=Restart', { timeout: 5000 });
    assert.match(await page.locator('#devices .device.pdpatch .pd-crash').innerText(), /crashed\. It is bypassed; the song plays on\./);
    await page.click('#devices .device.pdpatch .pd-restart');
    await page.waitForFunction((h) => window.__sent.some((m) => m.type === 'pdrestart' && m.hash === h), pdHex);
    await page.waitForFunction(() => !document.querySelector('#devices .pd-crash'), null, { timeout: 5000 });
    await page.evaluate(() => ripple.commands.run('pd-isolate'));
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pdisolate' && m.on === false));
    // An abstraction saved in Pd beside the patch, which the patch now uses: read back with it
    // (the song carries it), sent to the engine with the patch, and shown in the patch editor.
    {
      const voice = '#N canvas 0 50 450 300 12;\n#X obj 30 30 inlet~;\n#X obj 30 90 *~ 0.5;\n#X obj 30 150 outlet~;\n#X connect 0 0 1 0;\n#X connect 1 0 2 0;\n';
      projectFiles.set(`${songName}/Patches/voice~.pd`, Buffer.from(voice, 'utf8'));
      projectFiles.set(patchKey, Buffer.from(`${edited}#X obj 400 120 voice~;\n`, 'utf8'));
      await page.evaluate(() => { window.__sent.length = 0; window.dispatchEvent(new Event('focus')); });
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').patch.files?.['voice~.pd'], null, { timeout: 5000 });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pdpatch' && m.text.includes('\0voice~.pd\0#N canvas')), null, { timeout: 5000 });
      await page.click('#devices .device.pdpatch .pd-tab >> text=Patch');
      await page.click('#devices .device.pdpatch .pd-open');
      await page.waitForSelector('.pdv-overlay .pdv-file >> text=voice~.pd');
      await page.click('.pdv-overlay .pdv-file >> text=voice~.pd');
      await page.waitForSelector('.pdv-overlay .pdv-svg text >> text=*~ 0.5');
      await page.keyboard.press('Escape');
      await page.click('#devices .device.pdpatch .pd-tab >> text=Knobs');
    }
    await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, pdMark);
    await page.waitForFunction(() => !ripple.song.tracks()[0].devices.some((d) => d.kind === 'pdEffect'));

    // Separate to Stems in the app: the app's own Demucs, not ONNX Runtime Web. The prompt
    // says what the app downloads; the progress follows the app's job; four stem tracks that
    // add up to the clip, kept in the song's Stems folder; one undo.
    {
      const mark = await page.evaluate(() => ripple.song.undos.length);
      const clips = await page.evaluate(() => ripple.song.clips().length);
      const kept = written.filter((w) => w.folder === 'Stems').length;
      await page.evaluate(() => { const c = ripple.song.clips().find((x) => x.name === 'Bass'); ripple.ui.sel = new Set([c.id]); ripple.convert.separateClips(); });
      await page.waitForSelector('.ml-box .ml-go');
      assert.match(await page.textContent('.ml-box'), /Demucs v4 \(htdemucs\) once \(174 MB\)/, 'the app downloads only the model');
      await page.click('.ml-box .ml-go');
      await page.waitForFunction((n) => ripple.song.clips().length === n + 4, clips, { timeout: 20000 });
      const sep = await page.evaluate(async () => {
        const stems = ripple.song.clips().filter((c) => / \((Vocals|Drums|Bass|Other)\)$/.test(c.name));
        const src = ripple.song.clips().find((c) => c.name === 'Bass');
        const a = (await ripple.song.media(src.media)).buffer.getChannelData(0);
        const sum = new Float32Array(a.length);
        for (const c of stems) { const x = (await ripple.song.media(c.media)).buffer.getChannelData(0); for (let i = 0; i < a.length; i++) sum[i] += x[i]; }
        let worst = 0;
        for (let i = 0; i < a.length; i++) worst = Math.max(worst, Math.abs(sum[i] - a[i]));
        return { names: stems.map((c) => c.name), worst, label: ripple.song.undos.at(-1).label };
      });
      assert.deepEqual(sep.names.sort(), ['Bass (Bass)', 'Bass (Drums)', 'Bass (Other)', 'Bass (Vocals)']);
      assert.ok(sep.worst < 1e-4, `the stems add up to the clip (${sep.worst})`);
      assert.equal(sep.label, 'Separate to stems');
      assert.ok(stemCalls.some((c) => /^POST \/stems\?quality=fast&from=\d+&to=\d+$/.test(c)) && stemCalls.includes('GET /stems/result?job=3'), `the clip's audible part asked for: ${stemCalls.join(', ')}`);
      assert.deepEqual(webModels, [], 'ONNX Runtime Web and the model are not fetched by the page');
      assert.equal(written.filter((w) => w.folder === 'Stems').length - kept, 4, "the stems are in the song's Stems folder");
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      assert.equal(await page.evaluate(() => ripple.song.clips().length), clips);
    }

    // The controller surface in the desktop app: Push 2's User port output appears in the
    // status, it is put in User mode, its pads and buttons are taken (not played as themselves),
    // and in Note mode the page hands the app the pads' notes (surfacepads), so the app plays a
    // pad itself: the page then only lights it and doesn't play it again.
    await page.evaluate(() => { window.__sent.length = 0; window.__midiOuts = ['Synth', 'MIDIOUT2 (Ableton Push 2)']; });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'midiout' && m.device === 'MIDIOUT2 (Ableton Push 2)' && m.data.join() === '240,0,33,29,1,1,10,1,247'), null, { timeout: 5000 });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'midimapped' && m.maps?.some((x) => x.device === 'MIDIIN2 (Ableton Push 2)' && x.type === 'note' && x.number === 36)), null, { timeout: 5000 });
    await page.evaluate(() => {
      window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: 50, value: 1 });
      window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: 50, value: 0 });
    });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'surfacepads' && m.device === 'MIDIOUT2 (Ableton Push 2)' && m.pads.length === 64 && m.pads.some((x) => x[0] === 36 && x[1] === 48)), null, { timeout: 5000 });
    await page.evaluate(() => {
      window.__sent.length = 0;
      window.__ripple({ type: 'midiin', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, pitch: 36, velocity: 100, t: 0 });
      window.__ripple({ type: 'midiin', device: 'MIDIIN2 (Ableton Push 2) (pads)', channel: 0, pitch: 48, velocity: 100, t: 0 });
    });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'midiout' && m.device === 'MIDIOUT2 (Ableton Push 2)' && m.data[0] === 0x90 && m.data[1] === 36), null, { timeout: 5000 });
    assert.ok(await page.evaluate(() => !window.__sent.some((m) => m.type === 'note')), 'the app played the pad: the page doesn\'t');
    await page.evaluate(() => {
      window.__ripple({ type: 'midiin', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, pitch: 36, velocity: 0, t: 0.1 });
      window.__ripple({ type: 'midiin', device: 'MIDIIN2 (Ableton Push 2) (pads)', channel: 0, pitch: 48, velocity: 0, t: 0.1 });
      window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: 51, value: 1 });
    });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'surfacepads' && m.pads.length === 0), null, { timeout: 5000 });

    // Push depth (M24): the page draws Push 2's display and the app writes it over USB
    // (pushdisplay: 16-bit pixels packed as runs, a whole 960 × 160 frame); the strip's touch is
    // taken (not played); Repeat takes the pads back from the app while it is on.
    // (A frame goes out when the picture changes: ask for one now.)
    await page.evaluate(() => { window.rippleSurface.surfaces.display.state.key = ''; });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'pushdisplay' && m.data), null, { timeout: 5000 });
    const px = await page.evaluate(() => {
      const b = atob(window.__sent.filter((m) => m.type === 'pushdisplay' && m.data).at(-1).data);
      let n = 0;
      for (let i = 0; i + 3 < b.length; i += 4) n += b.charCodeAt(i) | (b.charCodeAt(i + 1) << 8);
      return { n, bytes: b.length };
    });
    assert.equal(px.n, 960 * 160, 'one whole frame');
    assert.ok(px.bytes < 200000, `packed (${px.bytes} bytes)`);
    console.log(`  native: Push 2 display frame, ${px.bytes} bytes packed (307,200 raw)`);
    assert.ok(await page.evaluate(() => window.rippleSurface.surfaces.taken().some((x) => x.device === 'MIDIIN2 (Ableton Push 2)' && x.type === 'note' && x.number === 12)), 'the strip\'s touch is mapped away from the app\'s keyboard path');
    await page.evaluate(() => {
      window.__sent.length = 0;
      const cc = (n) => { window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: n, value: 1 }); window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: n, value: 0 }); };
      cc(50); // Note
    });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'surfacepads' && m.pads.length === 64), null, { timeout: 5000 });
    await page.evaluate(() => { window.__sent.length = 0; window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: 56, value: 1 }); window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: 56, value: 0 }); });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'surfacepads' && m.pads.length === 0), null, { timeout: 5000 });
    await page.evaluate(() => { window.__sent.length = 0; window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: 56, value: 1 }); window.__ripple({ type: 'midicc', device: 'MIDIIN2 (Ableton Push 2)', channel: 0, kind: 0, number: 56, value: 0 }); });
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'surfacepads' && m.pads.length === 64), null, { timeout: 5000 });

    // The first-run flow's audio step in the desktop app (palette: Audio and MIDI setup): the
    // ASIO drivers to pick from, a pick that opens, and the MIDI inputs switched on or off.
    await page.evaluate(() => { window.__sent.length = 0; ripple.commands.run('audio-setup'); });
    await page.waitForSelector('.fr-flow .fr-driver');
    // The line that says what actually plays: the driver and the buffer it runs at.
    await page.waitForSelector('.fr-flow .fr-inuse');
    const inUse = await page.evaluate(() => ({ text: document.querySelector('.fr-flow .fr-inuse').textContent, buffer: ripple.engine.status.audio.buffer }));
    assert.equal(inUse.text, `In use: Focusrite USB ASIO, ${inUse.buffer} frames (${(inUse.buffer / 48).toFixed(1)} ms) at 48 kHz, 3.4 ms out.`);
    assert.deepEqual(await page.$$eval('.fr-flow .fr-driver option', (o) => o.map((x) => x.value)), ['Focusrite USB ASIO', 'ASIO4ALL v2']);
    assert.equal(await page.inputValue('.fr-flow .fr-driver'), 'Focusrite USB ASIO', 'the driver open now');
    await page.selectOption('.fr-flow .fr-driver', 'ASIO4ALL v2');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'audiodevice' && m.name === 'ASIO4ALL v2'));
    await page.waitForSelector('.fr-flow .fr-note:has-text("ASIO4ALL v2 is open")');
    await page.waitForSelector(`.fr-flow .fr-inuse:has-text("In use: ASIO4ALL v2, ${inUse.buffer} frames")`);
    assert.equal(await page.locator('.fr-flow .fr-output').count(), 0, 'no browser output picker in the app');
    await page.waitForSelector('.fr-flow input[data-input="Keys"]');
    assert.equal(await page.locator('.fr-flow input[data-input]').count(), 2, 'every MIDI input');
    await page.uncheck('.fr-flow input[data-input="MIDIIN2 (Ableton Push 2)"]');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'midiinputs' && m.off.join() === 'MIDIIN2 (Ableton Push 2)'));
    await page.waitForFunction(() => !document.querySelector('.fr-flow input[data-input="MIDIIN2 (Ableton Push 2)"]').checked);
    // Where the sound goes, as the app says it (and that the PC's speakers stay silent).
    await page.waitForSelector('.fr-flow .fr-route:has-text("PC\'s own speakers")');
    // Refresh lists the devices again: an interface plugged in since, and Windows audio.
    await page.click('.fr-flow .fr-refresh');
    await page.waitForFunction(() => document.querySelectorAll('.fr-flow .fr-driver option').length === 3);
    assert.deepEqual(await page.$$eval('.fr-flow .fr-driver option', (o) => o.map((x) => [x.value, x.textContent])), [['Focusrite USB ASIO', 'Focusrite USB ASIO (ASIO)'], ['ASIO4ALL v2', 'ASIO4ALL v2 (ASIO)'], ['WASAPI: Speakers', 'Speakers (Windows audio)']]);
    assert.equal(await page.inputValue('.fr-flow .fr-driver'), 'ASIO4ALL v2', 'the device open now stays picked');
    // A device that won't open says why, and the one open stays.
    await page.selectOption('.fr-flow .fr-driver', 'WASAPI: Speakers');
    await page.waitForSelector('.fr-flow .fr-note.bad:has-text("no such driver")');
    assert.equal(await page.inputValue('.fr-flow .fr-driver'), 'Focusrite USB ASIO');
    await page.click('.fr-flow .fr-next');
    assert.equal(await page.locator('.fr-flow').count(), 0, 'Done closes it');
    // Stop all sound and Restart audio: palette commands on keys, done by the app.
    await page.evaluate(() => { window.__sent.length = 0; });
    await page.keyboard.press('Control+.');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'panic'));
    await page.waitForSelector('#toast:has-text("Stopped all sound: 2 effects cleared")');
    assert.ok(await page.evaluate(() => window.__sent.some((m) => m.type === 'seek')), 'notes released (a seek where it stands)');
    await page.keyboard.press('Control+Alt+Shift+R');
    await page.waitForFunction(() => window.__sent.some((m) => m.type === 'restartaudio'));
    await page.waitForSelector('#toast:has-text("Audio restarted")');
    // The "+" menu on the desktop: nothing greyed.
    await page.click('#devices .add-device-btn');
    assert.equal(await page.locator('#devices .add-device-menu .desktop-only').count(), 0, 'the desktop app plays every device');
    await page.click('#devices .add-device-btn');

    // Report a problem: the page asks the app for its part, zips it with its own and the song,
    // and the app saves it (nothing is sent anywhere). Its contents are checked file by file.
    await page.evaluate(() => ripple.testEdit('Add plug-in', (w, r) => ripple.L.setPlugin(w, r, 0, 2, { name: 'Verb', path: 'C:/x/Verb.vst3', cid: '00'.repeat(16) })));
    // Save (Ctrl+S): the app's Save window picks the project folder; the song goes there with
    // its media. Cancelled: nothing is written.
    {
      const docs = () => page.evaluate(() => window.__sent.filter((m) => m.type === 'doc'));
      await page.evaluate(() => { ripple.engine.docKey = null; ripple.song.dirty = true; ripple.song.emit(); });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'doc' && m.dirty), null, { timeout: 5000 });
      assert.equal((await docs()).at(-1).file, null, 'not saved anywhere yet');
      await page.keyboard.press('Control+S');
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'savetarget'));
      await page.waitForTimeout(200);
      assert.equal(saves.length, 0, 'cancelled: nothing written');
      assert.ok(await page.evaluate(() => ripple.song.dirty), 'still unsaved');
      const media = await page.evaluate(() => [...ripple.song.usedMedia()].filter((id) => ripple.song.files[id]));
      assert.ok(media.length >= 3, 'the demo has recordings');
      // The first save: every recording goes with its audio.
      await page.evaluate(() => { window.__chosen = (m) => ({ type: 'savetarget', path: 'C:\\Songs\\Demo\\Demo.ripple', name: 'Demo', media: [], as: m.as }); });
      await page.keyboard.press('Control+S');
      await page.waitForFunction(() => window.ripple.lastSave);
      assert.equal(saves.length, 1);
      assert.equal(saves[0].format, 'ripple/2');
      assert.ok(media.every((id) => typeof saves[0].files[id].data === 'string'), 'audio inline on the first save');
      assert.equal(await page.evaluate(() => ripple.song.dirty), false);
      await page.waitForFunction(() => { const d = window.__sent.filter((m) => m.type === 'doc').at(-1); return d.file === 'C:\\Songs\\Demo\\Demo.ripple' && !d.dirty && d.name === 'Demo'; });
      // Saved again in place: the folder has the media, so only the song's text goes.
      await page.evaluate(() => { window.__chosen = (m) => ({ type: 'savetarget', path: 'C:\\Songs\\Demo\\Demo.ripple', name: 'Demo', media: [...ripple.song.usedMedia()], as: m.as }); ripple.lastSave = null; ripple.song.dirty = true; ripple.song.emit(); });
      await page.keyboard.press('Control+S');
      await page.waitForFunction(() => window.ripple.lastSave);
      assert.equal(saves.length, 2);
      assert.ok(media.every((id) => saves[1].files[id] && saves[1].files[id].data === undefined && saves[1].files[id].mime), 'no audio sent again');
      // Save As (Ctrl+Shift+S) asks the app for a new place.
      await page.evaluate(() => { window.__chosen = () => ({ type: 'savetarget', path: 'C:\\Songs\\Demo 2\\Demo 2.ripple', name: 'Demo 2', media: [...ripple.song.usedMedia()] }); ripple.lastSave = null; });
      await page.keyboard.press('Control+Shift+S');
      await page.waitForFunction(() => window.ripple.lastSave);
      assert.equal(await page.evaluate(() => window.__sent.filter((m) => m.type === 'savetarget').at(-1).as), true);
      assert.equal(await page.evaluate(() => ripple.song.file.name), 'Demo 2');
      // Closing with unsaved changes, answered Save: saved, then the app is closed.
      await page.evaluate(() => { ripple.lastSave = null; ripple.song.dirty = true; ripple.song.emit(); window.__ripple({ type: 'saveandclose' }); });
      await page.waitForFunction(() => window.__sent.some((m) => m.type === 'close'));
      assert.equal(saves.length, 4);
      // Open (Ctrl+O): the app's Open window; the song comes from GET /song, saved in its project.
      opened = JSON.stringify(saves[0]);
      const replaced = await page.evaluate(() => ripple.song.replaced);
      await page.keyboard.press('Control+O');
      await page.waitForFunction((n) => ripple.song.replaced > n && ripple.song.file?.name === 'Old', replaced, { timeout: 10000 });
      await page.waitForFunction(() => window.__sent.filter((m) => m.type === 'doc').at(-1).file === 'C:\\Songs\\Old\\Old.ripple');
    }

    await page.evaluate(() => { window.__sent.length = 0; console.warn('a warning for the report'); ripple.commands.run('report-problem'); });
    await page.waitForFunction(() => window.ripple.lastReport, null, { timeout: 10000 });
    assert.ok(await page.evaluate(() => window.__sent.some((m) => m.type === 'report')), 'the app was asked for its part');
    assert.equal(reports.length, 1, 'saved by the app');
    assert.match(reports[0].name, /^Ripple report \d{4}-\d\d-\d\d \d\d\.\d\d .*\.zip$/);
    assert.match(await page.evaluate(() => ripple.lastReport.where), /Problem reports/);
    {
      const { unzip } = await import('../app/web/lite/zip.js');
      const files = unzip(new Uint8Array(reports[0].bytes));
      const text = (n) => { const f = files.find((x) => x.name === n); assert.ok(f, `${n} is in the report (${files.map((x) => x.name)})`); return Buffer.from(f.bytes).toString('utf8'); };
      assert.match(text('README.txt'), /Nothing in this file was sent anywhere/);
      const about = JSON.parse(text('about.json'));
      assert.equal(about.build, 'desktop');
      assert.equal(about.desktopApp, '0.1.0');
      assert.ok(about.page, 'the page\'s version from the CHANGELOG');
      assert.match(text('log.txt'), /warn\s+a warning for the report/);
      assert.match(text('app-log.txt'), /audio: opened Focusrite USB ASIO at 128 frames/);
      const am = JSON.parse(text('audio-midi.json'));
      assert.equal(am.audio.driver, 'Focusrite USB ASIO');
      assert.equal(am.audio.measuredFrames, inUse.buffer, 'the buffer the driver runs');
      assert.equal(am.audio.dropouts, 3);
      assert.deepEqual(am.midi.app.inputs, ['Keys']);
      const plugins = JSON.parse(text('plugins.json'));
      const inSong = await page.evaluate(() => ripple.song.tracks().reduce((n, t) => n + t.plugins.length, 0));
      assert.ok(inSong > 0 && plugins.length === inSong, `every plug-in in the song (${plugins.length} of ${inSong})`);
      assert.ok(plugins.every((p) => p.late === 5 && (p.runs === 'sandbox' || p.runs === 'app')), JSON.stringify(plugins));
      assert.match(text('plugins.txt'), /runs: (sandbox|app) · late blocks: 5/);
      assert.equal(JSON.parse(text('settings.json')).pluginSandboxes, true);
      const songFile = files.find((x) => /\.(ripple|briktion)$/.test(x.name));
      assert.ok(songFile && JSON.parse(Buffer.from(songFile.bytes).toString('utf8')), 'the song, as Save writes it');
    }

    // A .ripple file opened from Explorer: the app starts with it on its command line
    // (`openPath`) and the page opens it at once: GET /launch opens it as the Open window does
    // (ripple_native::project::open, answering as opensong), the text follows from GET /song,
    // and a song in a project folder is the saved song (Save writes back there).
    {
      const fs = require('node:fs');
      const path = require('node:path');
      const demo = fs.readFileSync(path.join(__dirname, '../core/samples/demo.briktion'), 'utf8');
      const launched = await browser.newPage({ viewport: { width: 1600, height: 900 } });
      launched.on('pageerror', (e) => errors.push(`launch: ${e.message}`));
      let asked = 0;
      const songPath = 'C:\\Users\\me\\Songs\\Demo\\Demo.ripple';
      await launched.route('**/launch', (route) => {
        asked += 1;
        return route.fulfill({ contentType: 'application/json', body: JSON.stringify({ type: 'opensong', path: songPath, name: 'Demo', project: true, missing: [] }) });
      });
      await launched.route('**/song', (route) => route.fulfill({ contentType: 'application/json', body: demo }));
      await launched.route('**/sample', (route) => route.fulfill({ contentType: 'application/json', body: JSON.stringify({ id: 1 }) }));
      await launched.addInitScript(() => {
        window.__RIPPLE_NATIVE__ = { buffer: 128, buffers: [128], devices: ['Focusrite USB ASIO'], device: 'Focusrite USB ASIO', openPath: 'C:\\Users\\me\\Songs\\Demo\\Demo.ripple' };
        window.__sent = [];
        window.ipc = { postMessage(t) { window.__sent.push(JSON.parse(t)); } };
      });
      await launched.goto(`${url}?nofirstrun`);
      await launched.waitForFunction(() => window.ripple?.song?.clips().length > 0, null, { timeout: 20000 });
      assert.equal(asked, 1, 'the song is asked for once');
      const title = JSON.parse(demo).room?.title;
      if (title) assert.equal(await launched.evaluate(() => ripple.song.room.title), title);
      await launched.waitForFunction(() => ripple.song.file, null, { timeout: 10000 });
      assert.deepEqual(await launched.evaluate(() => ripple.song.file), { path: songPath, name: 'Demo' }, 'saved in its project');
      await launched.waitForFunction((p) => window.__sent.filter((m) => m.type === 'doc').at(-1)?.file === p, songPath);
      assert.equal(await launched.evaluate(() => ripple.song.dirty), false);
      await launched.close();
    }

    assert.deepEqual(errors, []);
    console.log('native: ok');
  } finally {
    await browser.close();
  }
})().catch((e) => { console.error(e); process.exit(1); });
