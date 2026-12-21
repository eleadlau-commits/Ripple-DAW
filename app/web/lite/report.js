// Report a problem: one zip with what someone helping needs to see. The page's log (errors,
// warnings and the notes it showed), the audio and MIDI settings as they run, the plug-ins with
// their sandboxes and late blocks, the page's settings and the song. The desktop app adds its
// own log and what the driver really does (ripple-desktop/src/report.rs) and saves the zip in
// Documents\Ripple Workspace\Problem reports. The browser downloads it. Nothing is sent
// anywhere: the person attaches the file themselves.
//
// Also the first-run flow's "In use" line: the driver and buffer actually playing.

import { zip } from './zip.js';

// ---- The page's log ----

export const LOG_MAX = 1000;

// A ring of timestamped lines: [{ t (ms since the page opened), level, text }].
export function createLog({ max = LOG_MAX, now = () => (globalThis.performance?.now?.() ?? Date.now()) } = {}) {
  const lines = [];
  return {
    add(level, ...parts) {
      const text = parts.map(show).join(' ').slice(0, 2000);
      lines.push({ t: now(), level, text });
      if (lines.length > max) lines.splice(0, lines.length - max);
    },
    lines: () => lines.slice(),
    text: () => lines.map(logLine).join('\n'),
  };
}

// `[   12.345] error  text`, as the desktop app's log writes its lines.
export const logLine = (l) => `[${(l.t / 1000).toFixed(3).padStart(9)}] ${l.level.padEnd(6)} ${l.text}`;

function show(x) {
  if (x instanceof Error) return x.stack || `${x.name}: ${x.message}`;
  if (typeof x === 'string') return x;
  try { return JSON.stringify(x); } catch { return String(x); }
}

// The page's own log, from the moment app.js starts.
export const log = createLog();

// Console errors and warnings, uncaught errors and rejections go into the log too (still shown
// in the console). Once per window.
export function captureConsole(win = globalThis, into = log) {
  if (!win || win.__rippleLog) return;
  win.__rippleLog = into;
  const c = win.console;
  for (const level of ['error', 'warn']) {
    const was = c?.[level]?.bind(c);
    if (!was) continue;
    c[level] = (...a) => { into.add(level, ...a); was(...a); };
  }
  win.addEventListener?.('error', (e) => into.add('error', e.error || e.message || 'error'));
  win.addEventListener?.('unhandledrejection', (e) => into.add('error', 'unhandled:', e.reason));
}

// ---- What goes in the report (pure, tested in report.test.mjs) ----

// The file's name: "Ripple report 2026-12-13 14.05 My song.zip".
export function reportName(title, date = new Date()) {
  const p = (n) => String(n).padStart(2, '0');
  const when = `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())} ${p(date.getHours())}.${p(date.getMinutes())}`;
  const song = String(title || '').replace(/[<>:"/\\|?*\u0000-\u001f]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 60);
  return `Ripple report ${when}${song ? ` ${song}` : ''}.zip`;
}

// The plug-ins as the page knows them (each track's slots), with what the desktop app says of
// each (`native`: { sandbox, list: [{ track, slot, sandboxed, crashed, late, vendor }] }; none
// in the browser, where plug-ins don't play).
export function pluginRows(tracks, { crashed = new Set(), errors = new Map(), ara = new Map(), sandboxSetting = null, native = null } = {}) {
  const byKey = new Map((native?.list || []).map((r) => [`${r.track}:${r.slot}`, r]));
  const rows = [];
  for (const t of tracks || []) {
    for (const p of t.plugins || []) {
      const key = `${t.lane}:${p.slot}`;
      const n = byKey.get(key);
      byKey.delete(key);
      rows.push({
        track: t.lane,
        trackName: t.name || `Track ${t.lane + 1}`,
        slot: p.slot === -1 ? 'instrument' : p.slot + 1,
        name: p.name,
        vendor: n?.vendor ?? p.vendor ?? null,
        path: p.path || null,
        // Where it runs: as the app loaded it; else what the song and the setting ask for.
        runs: n ? (n.sandboxed ? 'sandbox' : 'app') : ara.has(key) || p.inApp || sandboxSetting === false ? 'app' : native ? 'not loaded' : 'sandbox (desktop app)',
        inApp: !!p.inApp,
        ara: ara.has(key),
        crashed: n?.crashed ?? crashed.has(key),
        late: n ? n.late : null,
        error: errors.get(key) || null,
      });
    }
  }
  // Loaded in the app but not in the song (shouldn't happen: worth seeing if it does).
  for (const n of byKey.values()) rows.push({ track: n.track, trackName: null, slot: n.slot === -1 ? 'instrument' : n.slot + 1, name: n.name, vendor: n.vendor, path: null, runs: n.sandboxed ? 'sandbox' : 'app', inApp: !n.sandboxed, ara: false, crashed: n.crashed, late: n.late, error: 'loaded, but not in the song' });
  return rows;
}

// The plug-in list as text, one line each: what someone reading the report looks at first.
export function pluginTable(rows) {
  if (!rows.length) return 'No plug-ins in this song.\n';
  return rows.map((r) => [
    `${r.trackName ?? `lane ${r.track}`} / ${r.slot === 'instrument' ? 'Inst' : `slot ${r.slot}`}: ${r.name}${r.vendor ? ` (${r.vendor})` : ''}`,
    `runs: ${r.runs}`,
    r.late != null ? `late blocks: ${r.late}` : null,
    r.crashed ? 'CRASHED' : null,
    r.ara ? 'ARA' : null,
    r.error ? `error: ${r.error}` : null,
  ].filter(Boolean).join(' · ')).join('\n') + '\n';
}

// The first-run flow's line: the driver and buffer actually in use (the desktop app), or the
// browser's output and its latency. `info`: window.__RIPPLE_NATIVE__; `audio`: the status's
// audio (desktop); `ctx`: the browser's AudioContext.
export function audioInUse({ native, info = {}, audio = null, ctx = null, output = '' }) {
  if (native) {
    const driver = audio?.device || info.device;
    if (!driver) return 'No audio device is open. Plug one in and Refresh, or install your interface’s ASIO driver.';
    if (audio && audio.running === false) return `${driver} is closed: no sound plays. Restart audio (Ctrl+Alt+Shift+R), or pick another device.`;
    // Windows audio (WASAPI, shared) runs at Windows' own period whatever is asked.
    const wasapi = audio?.driver === 'wasapi' || String(driver).startsWith('WASAPI: ');
    const asked = audio?.buffer ?? info.buffer;
    const runs = audio?.frames || asked;
    const ms = (f) => `${(f / 48).toFixed(1)} ms`;
    let line = `In use: ${driver}, ${runs} frames (${ms(runs)}) at 48 kHz`;
    if (audio?.outMs > 0) line += `, ${audio.outMs.toFixed(1)} ms out`;
    line += '.';
    if (wasapi) line += ' Windows sets the buffer.';
    else if (asked && runs && Math.abs(runs - asked) > Math.max(2, asked * 0.05)) line += ` The driver runs ${runs} frames, not the ${asked} asked for: set the buffer in its control panel.`;
    if (info.wanted && info.wanted !== driver) line = `${info.wanted} didn’t open. ${line}`;
    return line;
  }
  const where = output || 'the system output';
  if (!ctx || ctx.state !== 'running') return `In use: ${where} at 48 kHz, once the sound starts.`;
  const out = ((ctx.baseLatency || 0) + (ctx.outputLatency || 0)) * 1000;
  return `In use: ${where}, ${Math.round(ctx.sampleRate / 1000)} kHz${out > 0 ? `, about ${out.toFixed(0)} ms out` : ''}. The browser sets the buffer.`;
}

// The page's own settings on this computer (small values only: never the autosaved song).
export function settingsOf(store) {
  const out = {};
  try {
    for (let i = 0; i < (store?.length || 0); i++) {
      const k = store.key(i);
      if (!k?.startsWith('ripple-lite:')) continue;
      const v = store.getItem(k);
      if (v != null && v.length <= 4000) out[k] = v;
    }
  } catch { /* private mode */ }
  return out;
}

const README = (native, songName) => `Ripple Workspace problem report

Nothing in this file was sent anywhere. Attach it to your message about the problem.
It holds:
- about.json: the app's version, the build (${native ? 'desktop' : 'browser'}), the system and the screen.
- log.txt: what the page logged: errors, warnings and the notes it showed.
${native ? '- app-log.txt: what the desktop app did with the audio interface, MIDI and plug-ins.\n' : ''}- audio-midi.json: the audio and MIDI settings as they run.
- plugins.txt and plugins.json: each plug-in, where it runs (a sandbox or the app), its late blocks and crashes.
- settings.json: Ripple's settings on this computer.
- ${songName}: the song, with its audio. Remove it before sending if it is private.
`;

// The report's files: [{ name, bytes }].
export function reportFiles({ native, about, pageLog, appLog = null, audioMidi, plugins, settings, song }) {
  const enc = new TextEncoder();
  const text = (name, s) => ({ name, bytes: enc.encode(s) });
  const json = (name, v) => text(name, `${JSON.stringify(v, null, 2)}\n`);
  return [
    text('README.txt', README(native, song.name)),
    json('about.json', about),
    text('log.txt', `${pageLog || '(nothing logged)'}\n`),
    ...(native ? [text('app-log.txt', `${(appLog || []).join('\n') || '(nothing logged)'}\n`)] : []),
    json('audio-midi.json', audioMidi),
    text('plugins.txt', pluginTable(plugins)),
    json('plugins.json', plugins),
    json('settings.json', settings),
    text(song.name, song.text),
  ];
}

// ---- The command ----

export function createReporter({ song, engine, midi = null, toast = () => {}, store = globalThis.localStorage, changelog = new URL('../../../CHANGELOG.md', import.meta.url).href }) {
  // The newest release named in the CHANGELOG: the page's version.
  async function pageVersion() {
    try {
      const t = await (await fetch(changelog)).text();
      return /^## (.+)$/m.exec(t)?.[1].trim() || null;
    } catch { return null; }
  }

  async function make(date = new Date()) {
    const native = !!engine.native;
    // The app's part (desktop): its log, the driver as it runs, the plug-ins' sandboxes.
    const app = native ? await Promise.race([engine.ask({ type: 'report' }), new Promise((r) => setTimeout(() => r(null), 3000))]) : null;
    if (native && !app) log.add('warn', 'report: the desktop app did not answer');
    // The song as Save would write it (plug-in states and ARA edits kept), without marking it saved.
    const dirty = song.dirty;
    try { await song.keepPluginStates?.(); await song.keepAraArchives?.(); } catch (e) { log.add('warn', 'report: plug-in states', e); }
    const saved = song.save();
    if (dirty) { song.dirty = true; song.emit?.(); }
    const nav = globalThis.navigator || {};
    const scr = globalThis.screen || {};
    const about = {
      app: 'Ripple Workspace',
      build: native ? 'desktop' : 'browser',
      page: await pageVersion(),
      desktopApp: app?.version || null,
      made: date.toISOString(),
      userAgent: nav.userAgent || null,
      platform: nav.userAgentData?.platform || nav.platform || null,
      language: nav.language || null,
      cores: nav.hardwareConcurrency || null,
      memoryGB: nav.deviceMemory || null,
      screen: { width: scr.width || null, height: scr.height || null, scale: globalThis.devicePixelRatio || 1 },
      window: { width: globalThis.innerWidth || null, height: globalThis.innerHeight || null },
      song: { title: song.room?.title || null, tracks: song.tracks?.().length ?? null, clips: song.clips?.().length ?? null },
      // Times the undo history was dropped because it no longer applied (song.js historyLost).
      undoHistoryResets: song.historyResets || 0,
    };
    const lat = engine.latency?.() || {};
    const ctx = native ? null : engine.ctx;
    const audioMidi = native
      ? { audio: { ...(app?.audio || {}), page: lat, status: engine.status?.audio || null }, midi: { app: app?.midi ?? null, status: engine.status?.midi ?? null }, sync: app?.sync ?? null, cpu: engine.status?.cpu?.load ?? null }
      : {
          audio: { sampleRate: ctx?.sampleRate ?? null, state: ctx?.state ?? 'not started', baseLatencyMs: ctx ? (ctx.baseLatency || 0) * 1000 : null, outputLatencyMs: ctx ? (ctx.outputLatency || 0) * 1000 : null, output: settingsOf(store)['ripple-lite:sink'] || 'system default', ...lat },
          midi: { connected: midi?.state?.devices ?? null, outputs: midi?.outputs?.() ?? [], mpe: !!midi?.mpe, computerKeys: !!midi?.state?.computer, webMidi: !!nav.requestMIDIAccess },
        };
    const settings = settingsOf(store);
    const plugins = pluginRows(song.tracks?.() || [], {
      crashed: song.pluginCrashed, errors: song.pluginErrors, ara: song.pluginAra,
      sandboxSetting: settings['ripple-lite:sandbox'] === '0' ? false : true,
      native: app?.plugins || null,
    });
    const files = reportFiles({ native, about, pageLog: log.text(), appLog: app?.log, audioMidi, plugins, settings: { page: settings, app: app?.settings ?? null, pluginSandboxes: app?.plugins?.sandbox ?? null }, song: saved });
    const name = reportName(song.room?.title, date);
    return { name, files, bytes: zip(files, date) };
  }

  // Makes the report and saves it: the desktop app into its Problem reports folder (and shows
  // it in Explorer), the browser as a download.
  async function run() {
    toast('Making a problem report…');
    let r;
    try { r = await make(); } catch (e) { log.add('error', 'report:', e); toast(`The report couldn't be made: ${e.message || e}`); return null; }
    let where = null;
    if (engine.native) {
      try {
        const res = await fetch(`/report?name=${encodeURIComponent(r.name)}`, { method: 'POST', body: r.bytes });
        if (res.ok) where = (await res.json()).path;
      } catch { /* falls back to a download */ }
    }
    if (!where) {
      const a = document.createElement('a');
      a.href = URL.createObjectURL(new Blob([r.bytes], { type: 'application/zip' }));
      a.download = r.name;
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 1000);
      where = r.name;
    }
    log.add('info', `report saved: ${where}`);
    toast(`${engine.native ? 'Report saved and shown in Explorer' : 'Report saved to your downloads'}. Nothing was sent: attach it to your message.`);
    globalThis.ripple && (globalThis.ripple.lastReport = { name: r.name, where, files: r.files.map((f) => f.name), bytes: r.bytes.length });
    return { ...r, where };
  }

  return { make, run };
}
