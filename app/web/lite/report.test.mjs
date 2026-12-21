// Report a problem (report.js): the log, the file name, the plug-in rows with the desktop
// app's sandbox state and late counts, the first-run "In use" line, and the zip's files.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createLog, logLine, captureConsole, reportName, pluginRows, pluginTable, audioInUse, settingsOf, reportFiles, createReporter } from './report.js';
import { unzip } from './zip.js';

test('the log keeps its newest lines, each with its time and level', () => {
  let t = 0;
  const log = createLog({ max: 3, now: () => (t += 1000) });
  for (const i of [1, 2, 3, 4]) log.add('info', `line ${i}`, { n: i });
  assert.deepEqual(log.lines().map((l) => l.text), ['line 2 {"n":2}', 'line 3 {"n":3}', 'line 4 {"n":4}']);
  assert.equal(logLine({ t: 12345.6, level: 'error', text: 'x' }), '[   12.346] error  x');
  assert.equal(log.text().split('\n').length, 3);
});

test('console errors and warnings, and uncaught errors, go into the log', () => {
  const seen = [];
  const listeners = {};
  const win = { console: { error: (...a) => seen.push(a), warn: (...a) => seen.push(a), log: () => {} }, addEventListener: (k, f) => { listeners[k] = f; } };
  const log = createLog();
  captureConsole(win, log);
  captureConsole(win, log); // once
  win.console.error('bad', 1);
  win.console.warn('careful');
  listeners.error({ message: 'boom' });
  listeners.unhandledrejection({ reason: new Error('lost') });
  assert.equal(seen.length, 2, 'still shown in the console');
  const lines = log.lines();
  assert.deepEqual(lines.map((l) => l.level), ['error', 'warn', 'error', 'error']);
  assert.equal(lines[0].text, 'bad 1');
  assert.match(lines[3].text, /unhandled: Error: lost/);
});

test('the report is named by the date and the song, safe for Windows', () => {
  const d = new Date(2026, 11, 13, 14, 5);
  assert.equal(reportName('My song', d), 'Ripple report 2026-12-13 14.05 My song.zip');
  assert.equal(reportName('a/b:c?', d), 'Ripple report 2026-12-13 14.05 a b c.zip');
  assert.equal(reportName('', d), 'Ripple report 2026-12-13 14.05.zip');
});

test('plug-in rows: where each runs, its late blocks and crashes, from the desktop app', () => {
  const tracks = [
    { lane: 0, name: 'Keys', plugins: [{ slot: -1, name: 'Organ', path: 'C:/x/Organ.vst3' }, { slot: 0, name: 'Verb', path: 'C:/x/Verb.vst3', inApp: true }] },
    { lane: 1, name: 'Vox', plugins: [{ slot: 1, name: 'Tune', path: 'C:/x/Tune.vst3' }] },
    { lane: 2, name: 'Empty', plugins: [] },
  ];
  const native = { sandbox: true, list: [
    { track: 0, slot: -1, name: 'Organ', vendor: 'O', sandboxed: true, crashed: false, late: 7 },
    { track: 0, slot: 0, name: 'Verb', vendor: 'V', sandboxed: false, crashed: false, late: 0 },
    { track: 1, slot: 1, name: 'Tune', vendor: 'T', sandboxed: true, crashed: true, late: 2 },
  ] };
  const rows = pluginRows(tracks, { native, errors: new Map([['1:1', 'no window']]) });
  assert.deepEqual(rows.map((r) => [r.trackName, r.slot, r.name, r.vendor, r.runs, r.late, r.crashed]), [
    ['Keys', 'instrument', 'Organ', 'O', 'sandbox', 7, false],
    ['Keys', 1, 'Verb', 'V', 'app', 0, false],
    ['Vox', 2, 'Tune', 'T', 'sandbox', 2, true],
  ]);
  assert.equal(rows[2].error, 'no window');
  const table = pluginTable(rows);
  assert.match(table, /^Keys \/ Inst: Organ \(O\) · runs: sandbox · late blocks: 7$/m);
  assert.match(table, /Vox \/ slot 2: Tune \(T\) · runs: sandbox · late blocks: 2 · CRASHED · error: no window/);
  // The browser: no app to ask, so where it would run on the desktop and no late counts.
  const web = pluginRows(tracks, { sandboxSetting: true, ara: new Map([['1:1', 'f']]) });
  assert.deepEqual(web.map((r) => [r.runs, r.late]), [['sandbox (desktop app)', null], ['app', null], ['app', null]]);
  assert.equal(pluginTable([]), 'No plug-ins in this song.\n');
});

test('the first-run line names the driver and buffer actually in use', () => {
  const info = { device: 'Focusrite USB ASIO', buffer: 128 };
  assert.equal(audioInUse({ native: true, info }), 'In use: Focusrite USB ASIO, 128 frames (2.7 ms) at 48 kHz.');
  assert.equal(audioInUse({ native: true, info, audio: { device: 'Focusrite USB ASIO', buffer: 64, frames: 64, outMs: 3.4 } }), 'In use: Focusrite USB ASIO, 64 frames (1.3 ms) at 48 kHz, 3.4 ms out.');
  // The driver runs its own size, not the one asked for.
  assert.match(audioInUse({ native: true, info, audio: { device: 'ASIO4ALL v2', buffer: 128, frames: 512 } }), /^In use: ASIO4ALL v2, 512 frames \(10\.7 ms\) at 48 kHz\. The driver runs 512 frames, not the 128 asked for: set the buffer in its control panel\.$/);
  // The driver chosen last time didn't open, so another plays.
  assert.match(audioInUse({ native: true, info: { ...info, wanted: 'RME ASIO' } }), /^RME ASIO didn’t open\. In use: Focusrite USB ASIO/);
  assert.match(audioInUse({ native: true, info: {} }), /No audio device is open/);
  // Windows audio runs at Windows' period: no complaint about the buffer asked for.
  assert.equal(audioInUse({ native: true, info, audio: { device: 'WASAPI: Speakers', driver: 'wasapi', buffer: 128, frames: 480 } }), 'In use: WASAPI: Speakers, 480 frames (10.0 ms) at 48 kHz. Windows sets the buffer.');
  // A device a restart couldn't open again.
  assert.match(audioInUse({ native: true, info, audio: { device: 'Focusrite USB ASIO', running: false } }), /is closed: no sound plays\. Restart audio/);
  assert.equal(audioInUse({ native: false }), 'In use: the system output at 48 kHz, once the sound starts.');
  assert.equal(audioInUse({ native: false, output: 'Speakers', ctx: { state: 'running', sampleRate: 48000, baseLatency: 0.01, outputLatency: 0.02 } }), 'In use: Speakers, 48 kHz, about 30 ms out. The browser sets the buffer.');
});

test('settings: only Ripple\'s small ones', () => {
  const m = new Map([['ripple-lite:sandbox', '0'], ['other', 'x'], ['ripple-lite:big', 'y'.repeat(5000)]]);
  const store = { get length() { return m.size; }, key: (i) => [...m.keys()][i], getItem: (k) => m.get(k) ?? null };
  assert.deepEqual(settingsOf(store), { 'ripple-lite:sandbox': '0' });
  assert.deepEqual(settingsOf(null), {});
});

test('the report holds the logs, settings, plug-ins and song (the app log on the desktop)', () => {
  const parts = { about: { build: 'desktop' }, pageLog: '[ 1.000] error x', appLog: ['[ 0.1] audio: opened'], audioMidi: { audio: { driver: 'F' } }, plugins: [], settings: {}, song: { name: 'Song.briktion', text: '{"room":1}' } };
  const names = (native) => reportFiles({ ...parts, native }).map((f) => f.name);
  assert.deepEqual(names(true), ['README.txt', 'about.json', 'log.txt', 'app-log.txt', 'audio-midi.json', 'plugins.txt', 'plugins.json', 'settings.json', 'Song.briktion']);
  assert.ok(!names(false).includes('app-log.txt'));
  const readme = new TextDecoder().decode(reportFiles({ ...parts, native: true })[0].bytes);
  assert.match(readme, /Nothing in this file was sent anywhere/);
});

test('making a report in the browser: a zip of every file, the song not marked saved', async () => {
  const song = {
    dirty: true, room: { title: 'Demo' }, emitted: 0,
    tracks: () => [{ lane: 0, name: 'A', plugins: [{ slot: 0, name: 'Verb' }] }], clips: () => [],
    pluginCrashed: new Set(), pluginErrors: new Map(), pluginAra: new Map(),
    save() { this.dirty = false; return { name: 'Demo.briktion', text: '{"song":true}' }; },
    emit() { this.emitted++; },
  };
  const engine = { native: false, ctx: null, latency: () => ({ outMs: null, buffer: null }) };
  const r = await createReporter({ song, engine, store: null, changelog: 'data:text/plain,%23 x%0A%0A%23%23 M26%0A' }).make(new Date(2026, 11, 13, 9, 0));
  assert.equal(r.name, 'Ripple report 2026-12-13 09.00 Demo.zip');
  const files = unzip(r.bytes);
  const get = (n) => new TextDecoder().decode(files.find((f) => f.name === n).bytes);
  assert.equal(get('Demo.briktion'), '{"song":true}');
  assert.equal(JSON.parse(get('about.json')).page, 'M26');
  assert.equal(JSON.parse(get('about.json')).build, 'browser');
  assert.equal(JSON.parse(get('plugins.json'))[0].name, 'Verb');
  assert.ok(song.dirty, 'still unsaved');
});
