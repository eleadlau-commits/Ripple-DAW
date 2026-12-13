// The Export Audio dialog (Ctrl+Shift+R), as Ableton's: what to render (the master, every track
// as its own file, the selected tracks, or one track), over the whole song, the loop or the time
// selection; stems with or without the return and master effects; normalised or not; a file name
// pattern; WAV, FLAC or MP3. In the browser several files come as one .zip (or one download
// each); in the desktop app every file goes into the song's Exports folder.
//
// The render matrix goes past Live's one range at a time: tick ranges (the song, the loop,
// the time selection, every section) and tracks (the master, all stems, any track, group or
// return) and every range × track file renders in one go, each range in one pass when it can
// (the stems tapped while the master renders). What was ticked is kept with the song.
//
// A render that hears hardware (an External device, CV In: L.rendersHardware) plays through
// the audio interface in real time in the desktop app (hwrender.js), the bar showing the time
// left and Cancel stopping it; the browser refuses it (L.HARDWARE_EXPORT_REFUSAL).

import * as L from '../../../core/lite.js';
import { usesReturns } from './mixwasm.js';
import { toTargetNative } from './render.js';
import { stemList, stemName, soloMessages } from './stems.js';
import { zip } from './zip.js';
import { renderMode, realtimeLink, timeLeft } from './hwrender.js';
import { writeTempoSmf, tempoFileName } from './smf.js';

const NAME_KEY = 'ripple-lite:export-name';
// Export Tempo and Time Signatures (Live 13): on or off, as last used.
const TEMPO_KEY = 'ripple-lite:export-tempo';

export function createExporter({ $, song, engine, ui, toast, range, makeDraft }) {
  let exporting = null; // the worker of the export in progress
  let rendering = null; // the desktop engine's render in progress
  let realtime = false; // this export plays through the interface (it hears hardware)
  let began = 0; // when it started (the time left)
  // The desktop engine's renders, in real time when the export hears hardware.
  const keep = (messages, start, frames, progress, stems = []) => engine.renderKeep(messages, start, frames, progress, stems, { realtime });
  const link = () => (realtime ? realtimeLink(engine) : engine);

  const tracksChoice = $('export-track');
  function fillTracks() {
    const was = tracksChoice.value || 'master';
    const opts = [['master', 'Master'], ['all', 'All individual tracks'], ['selected', 'Selected tracks only']];
    for (const t of ui.tracks) opts.push([`track:${t.lane}`, t.name]);
    L.returnsOf(song.room).forEach((r, i) => opts.push([`track:${L.RETURN_LANE + i}`, `${L.RETURN_KEYS[i]} ${r.name}`]));
    tracksChoice.replaceChildren(...opts.map(([v, n]) => { const o = document.createElement('option'); o.value = v; o.textContent = n; return o; }));
    tracksChoice.value = opts.some(([v]) => v === was) ? was : 'master';
  }
  const matrixOn = () => $('export-matrix').checked;
  function showOptions() {
    const mx = matrixOn();
    $('export-mx').hidden = !mx;
    tracksChoice.closest('label').hidden = mx;
    $('export-range').closest('label').hidden = mx;
    $('export-draft').closest('label').hidden = mx;
    const stems = mx || tracksChoice.value !== 'master';
    $('export-stem-opts').hidden = !stems;
    $('export-loudness').closest('label').hidden = stems && !mx;
    $('export-zip').closest('label').hidden = !stems || !!engine.native;
    if (!$('export-name').value) $('export-name').value = localStorage.getItem(NAME_KEY) || '{song} {track}';
    if (mx) countMatrix();
    hardwareNote();
  }
  tracksChoice.onchange = showOptions;
  $('export-matrix').onchange = () => {
    $('export-name').value = matrixOn() ? L.renderMatrixOf(song.room).pattern : localStorage.getItem(NAME_KEY) || '{song} {track}';
    showOptions();
  };

  // ---- The render matrix ----

  // The whole song's end, seconds: 3 s after the last clip when anything is sent to a return,
  // or a reverb, delay or plug-in may ring on; an instrument 1 s.
  function songEnd() {
    const tail = usesReturns(ui.tracks, L.returnsOf(song.room)) || ui.tracks.some((t) => t.plugins.length || L.flatDevices(t.devices).some((d) => d.on && ['reverb', 'delay'].includes(d.kind))) ? 3 : ui.tracks.some((t) => t.instrument) ? 1 : 0;
    return L.endOf(ui.clips) + tail;
  }
  const rangesNow = () => L.matrixRanges(song.room, { end: songEnd(), loop: song.loop(), selection: range() });
  // What the matrix's tracks can be: [key, name].
  function sourcesNow() {
    const out = [['master', 'Master'], ['stems', 'All individual tracks']];
    for (const t of ui.tracks) out.push([`track:${t.lane}`, t.name]);
    L.returnsOf(song.room).forEach((r, i) => out.push([`track:${L.RETURN_LANE + i}`, `${L.RETURN_KEYS[i]} ${r.name}`]));
    return out;
  }
  function ticks(box, cls, items, on) {
    $(box).replaceChildren(...items.map(([key, name]) => {
      const l = document.createElement('label');
      l.className = 'check';
      const i = document.createElement('input');
      i.type = 'checkbox';
      i.className = cls;
      i.dataset.key = key;
      i.checked = on.includes(key);
      i.onchange = countMatrix;
      l.append(i, ` ${name}`);
      return l;
    }));
  }
  function fillMatrix() {
    const m = L.renderMatrixOf(song.room);
    $('export-matrix').checked = m.on;
    ticks('export-mx-ranges', 'mx-range', rangesNow().map((r) => [r.key, r.name]), m.ranges);
    ticks('export-mx-sources', 'mx-source', sourcesNow(), m.sources);
    if (m.on) $('export-name').value = m.pattern;
  }
  const picked = (cls) => [...$('export-box').querySelectorAll(`input.${cls}:checked`)].map((i) => i.dataset.key);
  // The ticked tracks as files: { master (whether the master is one), list: [{ lane, name, kind }] }.
  function matrixSources(keys) {
    const used = ui.clips.map((c) => c.lane), rets = L.returnsOf(song.room);
    const list = [], seen = new Set();
    for (const k of keys) {
      if (k === 'master') continue;
      for (const s of stemList(ui.tracks, rets, used, k === 'stems' ? 'all' : k)) if (!seen.has(s.lane)) { seen.add(s.lane); list.push(s); }
    }
    return { master: keys.includes('master'), list };
  }
  function countMatrix() {
    const r = picked('mx-range').length, src = matrixSources(picked('mx-source'));
    const n = r * ((src.master ? 1 : 0) + src.list.length);
    $('export-mx-count').textContent = n ? `${n} file${n === 1 ? '' : 's'}: ${r} range${r === 1 ? '' : 's'} × ${n / r} track${n / r === 1 ? '' : 's'}` : 'Tick at least one range and one track';
    hardwareNote();
  }

  // Whether the export as set up hears hardware: the stems' tracks alone when they are rendered
  // without the returns and the master, else the whole mix.
  function hearsHardware() {
    const withFx = $('export-fx').checked;
    let lanes = null;
    if (matrixOn()) {
      const src = matrixSources(picked('mx-source'));
      if (!src.master && !withFx) lanes = src.list.map((s) => s.lane);
    } else if (tracksChoice.value !== 'master' && !withFx) {
      lanes = stemList(ui.tracks, L.returnsOf(song.room), ui.clips.map((c) => c.lane), tracksChoice.value, ui.lanes).map((s) => s.lane);
    }
    return L.rendersHardware(song.room, song.tracks(), lanes);
  }
  // The note under the options: how hardware will be rendered, or that it can't be here.
  function hardwareNote() {
    let note = $('export-box').querySelector('.export-hw');
    if (!note) {
      note = document.createElement('p');
      note.className = 'hint export-hw';
      progressBar().before(note);
    }
    const mode = renderMode(hearsHardware(), !!engine.native);
    note.hidden = mode === 'offline';
    note.textContent = mode === 'refuse' ? L.HARDWARE_EXPORT_REFUSAL : 'This song plays hardware: it exports in real time, through the audio interface';
    return mode;
  }

  function open() {
    fillTracks();
    fillMatrix();
    const l = song.loop();
    const sel = range();
    $('export-range').querySelector('[value=loop]').disabled = !(l.end > l.start);
    $('export-range').querySelector('[value=selection]').disabled = !sel;
    if ($('export-range').selectedOptions[0]?.disabled) $('export-range').value = 'song';
    if (sel && ui.range) $('export-range').value = 'selection';
    showOptions();
    $('export-tempo').checked = localStorage.getItem(TEMPO_KEY) === '1';
    $('export-box').hidden = false;
    $('export-box').querySelector('.progress').hidden = true;
    // One desktop render at a time: one still running (even after Cancel) holds the button.
    $('export-go').disabled = !!rendering;
    if (rendering) toast('The last export is still rendering');
    $('export-go').focus();
  }
  function close() {
    // A real-time render stops at once (an offline one runs to its end, unheard).
    if (rendering && realtime) engine.cancelRender?.();
    exporting?.terminate?.();
    exporting = null;
    $('export-box').hidden = true;
  }

  // The range to render, seconds: [start, end, its name].
  function span() {
    const l = song.loop();
    const kind = $('export-range').value;
    if (kind === 'loop') return [l.start, l.end, 'Loop'];
    const sel = range();
    if (kind === 'selection' && sel) return [sel.start, sel.end, 'Selection'];
    return [0, songEnd(), 'Song'];
  }

  const title = () => (song.room?.title || 'Untitled').replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'Untitled';
  const withTempo = () => $('export-tempo').checked;
  // The tempo map of start..end (seconds) as a MIDI file, for "Export Tempo and Time Signatures".
  const tempoFile = (base, start, end) => ({ name: tempoFileName(base), bytes: writeTempoSmf({ name: song.room?.title || 'Untitled', tempo: L.tempoOf(song.room), start, end }), mime: 'audio/midi' });
  const progressBar = () => $('export-box').querySelector('.progress');
  const setProgress = (p) => {
    progressBar().firstChild.style.width = `${Math.round(p * 100)}%`;
    const note = $('export-box').querySelector('.export-hw');
    if (realtime && note) note.textContent = `Playing through the audio interface · ${timeLeft(p, (performance.now() - began) / 1000)}`;
  };

  // Hands a finished file over: into the song's Exports folder on the desktop (a download if
  // that can't be done), else a download. Resolves with where it went.
  async function deliver(name, bytes, mime) {
    if (engine.native) {
      try {
        const r = await fetch(`/export?song=${encodeURIComponent(title())}&name=${encodeURIComponent(name)}`, { method: 'POST', body: bytes });
        if (r.ok) return (await r.json()).path || name;
      } catch { /* falls back to a download */ }
    }
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([bytes], { type: mime }));
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
    return name;
  }

  // Runs the worker once: resolves with its 'done' message. `scale` maps its progress (0..1)
  // onto the bar (a matrix's range is a part of it).
  let scale = (p) => p;
  function work(msg, transfer = []) {
    return new Promise((resolve, reject) => {
      const worker = new Worker(new URL('./export-worker.js', import.meta.url), { type: 'module' });
      exporting = worker;
      worker.onmessage = (e) => {
        const m = e.data;
        if (m.type === 'progress') setProgress(scale(m.p));
        else if (m.type === 'error') { worker.terminate(); reject(new Error(m.message)); }
        else if (m.type === 'done') { worker.terminate(); resolve(m); }
      };
      worker.postMessage(msg, transfer);
    });
  }

  async function run() {
    await engine.start();
    const [kind, bits] = $('export-format').value.split('-');
    const format = { kind, bits: Number(bits) };
    const [start, end, rangeName] = span();
    if (!(end > start) && !matrixOn()) return toast('Nothing to export yet');
    const choice = tracksChoice.value;
    const mx = matrixOn();
    const mode = hardwareNote();
    if (mode === 'refuse') return toast(L.HARDWARE_EXPORT_REFUSAL);
    realtime = mode === 'realtime';
    began = performance.now();
    localStorage.setItem(TEMPO_KEY, withTempo() ? '1' : '0');
    if (!mx && L.renderMatrixOf(song.room).on) { song.quiet({ cmd: 'setRenderMatrix', matrix: { ...L.renderMatrixOf(song.room), on: false } }); song.dirty = true; }
    $('export-go').disabled = true;
    progressBar().hidden = false;
    setProgress(0);
    scale = (p) => p;
    try {
      if (mx) await runMatrix(format);
      else if (choice === 'master') await runMaster(format, start, end);
      else await runStems(format, start, end, rangeName, choice);
    } catch (err) {
      if (exporting) toast(`Export failed: ${err.message}`);
    } finally {
      if (!$('export-box').hidden) $('export-go').disabled = !!rendering;
      close();
    }
  }

  // The master's loudness target from the dialog.
  function targetOf() {
    const loudness = $('export-loudness').value;
    const normalise = $('export-normalise').checked;
    return loudness === 'none' ? (normalise ? { kind: 'peak' } : { kind: 'none' }) : loudness === 'peak' ? { kind: 'peak' } : { kind: 'lufs', lufs: Number(loudness), truePeak: -1 };
  }

  async function runMaster(format, start, end) {
    const target = targetOf();
    const draft = $('export-draft').checked;
    const job = await song.renderJob(start, end);
    let m;
    if (!engine.native) {
      m = await work({ wasm: engine.wasm, job, format, target }, job.samples.flatMap((x) => [x.left.buffer, x.right.buffer]));
    } else {
      // The desktop app renders through its own engine, with the plug-ins, and runs a loudness
      // target's passes there too; the page only fetches the result, and the worker encodes it.
      const messages = await song.offlineMessages();
      exporting = {};
      rendering = toTargetNative(link(), messages, job, target, setProgress);
      const out = await rendering.finally(() => { rendering = null; });
      if (!exporting) return; // cancelled while it rendered
      m = await work({ format, target, rendered: out }, [out.buffer]);
    }
    const name = `${title()}.${m.ext}`;
    const where = await deliver(name, m.bytes, m.mime);
    const over = m.peak > 1 ? ' (it clipped: turn the master down, or pick a loudness)' : '';
    const loud = Number.isFinite(m.lufs) ? ` · ${m.lufs.toFixed(1)} LUFS, ${(20 * Math.log10(m.truePeak)).toFixed(1)} dBTP` : '';
    toast(`Exported ${where}${loud}${over}`);
    window.ripple.lastExport = { name, path: where, bytes: m.bytes.byteLength, peak: m.peak, lufs: m.lufs, truePeak: m.truePeak };
    if (withTempo()) {
      const tf = tempoFile(title(), start, end);
      window.ripple.lastExport.tempo = { name: tf.name, path: await deliver(tf.name, tf.bytes, tf.mime), bytes: tf.bytes.byteLength };
    }
    if (draft) makeDraft(m.bytes, m.mime, name, end - start);
  }

  async function runStems(format, start, end, rangeName, choice) {
    const list = stemList(ui.tracks, L.returnsOf(song.room), ui.clips.map((c) => c.lane), choice, ui.lanes);
    if (!list.length) throw new Error('no tracks to export: pick tracks with clips on them');
    const withFx = $('export-fx').checked, normalise = $('export-normalise').checked;
    const pattern = $('export-name').value.trim() || '{song} {track}';
    localStorage.setItem(NAME_KEY, pattern);
    const names = list.map((s, i) => stemName(pattern, { song: title(), track: s.name, n: i + 1, range: rangeName }, format.kind === 'mp3' ? 'mp3' : format.kind));
    const job = await song.renderJob(start, end);
    let files;
    if (!engine.native) {
      const m = await work({ wasm: engine.wasm, job, format, stems: { lanes: list.map((s) => s.lane), withFx, normalise } }, job.samples.flatMap((x) => [x.left.buffer, x.right.buffer]));
      files = m.files.map((f, i) => ({ ...f, name: names[i] }));
    } else {
      files = await nativeStems(job, list, format, withFx, normalise, names);
    }
    if (!exporting) return;
    const sizes = files.map((f) => ({ name: f.name, bytes: f.bytes.byteLength, peak: f.peak }));
    // The tempo map goes with them (into the .zip too).
    const tf = withTempo() ? tempoFile(title(), start, end) : null;
    if (tf) files.push(tf);
    let where;
    if (!engine.native && $('export-zip').checked) {
      const z = zip(files.map((f) => ({ name: f.name, bytes: f.bytes })));
      const zipName = stemName(pattern.includes('{track}') ? '{song} stems' : `${pattern} stems`, { song: title(), range: rangeName }, 'zip');
      where = [await deliver(zipName, z, 'application/zip')];
      window.ripple.lastExport = { files: sizes, zip: zipName, bytes: z.byteLength };
    } else {
      where = [];
      for (const f of files) where.push(await deliver(f.name, f.bytes, f.mime));
      window.ripple.lastExport = { files: sizes, paths: where };
    }
    if (tf) window.ripple.lastExport.tempo = { name: tf.name, bytes: tf.bytes.byteLength };
    toast(`Exported ${sizes.length} stem${sizes.length > 1 ? 's' : ''}${engine.native ? ' into the song\'s Exports folder' : ''}: ${where.join(', ')}`);
  }

  // Desktop stems: rendered by the app's engine (with the plug-ins): in one pass tapped after
  // the faders, or one soloed render each through the returns and the master.
  async function nativeStems(job, list, format, withFx, normalise, names) {
    const messages = await song.offlineMessages();
    const frames = job.end - job.start;
    const lanes = list.map((s) => s.lane);
    const out = [];
    exporting = {};
    const encode = async (rendered, i) => {
      const m = await work({ format, target: { kind: normalise ? 'peak' : 'none' }, rendered: { left: rendered.left, right: rendered.right, buffer: rendered.buffer, normalise } }, []);
      out.push({ name: names[i], bytes: m.bytes, mime: m.mime, peak: m.peak });
      exporting = {};
    };
    if (!withFx) {
      rendering = keep(soloMessages(messages), job.start, frames, setProgress, lanes);
      await rendering.finally(() => { rendering = null; });
      for (let i = 0; i < lanes.length; i++) await encode(await engine.stem(i), i);
      return out;
    }
    for (let i = 0; i < lanes.length; i++) {
      rendering = keep(soloMessages(messages, lanes[i]), job.start, frames, (p) => setProgress((i + p) / lanes.length));
      await rendering.finally(() => { rendering = null; });
      await encode(await engine.rendered(), i);
    }
    return out;
  }

  // The matrix: every ticked range × every ticked track, a range at a time (one pass each
  // when it can), then all the files at once.
  async function runMatrix(format) {
    const keys = { ranges: picked('mx-range'), sources: picked('mx-source') };
    let pattern = $('export-name').value.trim() || '{song} {range} {track}';
    song.quiet({ cmd: 'setRenderMatrix', matrix: { on: true, ...keys, pattern } }); // (kept with the song, no undo step)
    song.dirty = true;
    const ranges = rangesNow().filter((r) => keys.ranges.includes(r.key) && r.end > r.start);
    const src = matrixSources(keys.sources);
    const per = (src.master ? 1 : 0) + src.list.length;
    if (!ranges.length || !per) throw new Error('tick at least one range and one track with something on it');
    // Every file its own name: the range and the track join the pattern when it leaves them out.
    if (ranges.length > 1 && !pattern.includes('{range}')) pattern += ' {range}';
    if (per > 1 && !/\{(track|n)\}/.test(pattern)) pattern += ' {track}';
    const ext = format.kind;
    const withFx = $('export-fx').checked, normalise = $('export-normalise').checked, target = targetOf();
    const taken = new Set();
    const unique = (name) => {
      let n = name, k = 2;
      while (taken.has(n.toLowerCase())) n = name.replace(/(\.[a-z0-9]+)$/i, ` ${k++}$1`);
      taken.add(n.toLowerCase());
      return n;
    };
    const files = [];
    exporting = {};
    for (let ri = 0; ri < ranges.length; ri++) {
      const r = ranges[ri];
      scale = (p) => (ri + p) / ranges.length;
      const sources = [...(src.master ? [{ lane: 'master', name: 'Master' }] : []), ...src.list];
      const names = sources.map((s, i) => unique(stemName(pattern, { song: title(), track: s.name, n: i + 1, range: r.name }, ext)));
      const job = await song.renderJob(r.start, r.end);
      const out = engine.native
        ? await nativeRange(job, src, format, { withFx, normalise, target }, names)
        : (await work({ wasm: engine.wasm, job, format, target, stems: { lanes: src.list.map((s) => s.lane), withFx, normalise, master: src.master } }, job.samples.flatMap((x) => [x.left.buffer, x.right.buffer]))).files.map((f, i) => ({ ...f, name: names[i] }));
      if (!exporting) return; // cancelled
      files.push(...out.map((f) => ({ ...f, range: r.name })));
    }
    const sizes = files.map((f) => ({ name: f.name, range: f.range, bytes: f.bytes.byteLength, peak: f.peak }));
    // A tempo map for each range (named by it when there are several), with the audio.
    const tempos = withTempo() ? ranges.map((r) => ({ ...tempoFile(ranges.length > 1 ? `${title()} ${r.name}` : title(), r.start, r.end), range: r.name })) : [];
    for (const tf of tempos) files.push({ ...tf, name: unique(tf.name) });
    let where;
    if (!engine.native && $('export-zip').checked && files.length > 1) {
      const z = zip(files.map((f) => ({ name: f.name, bytes: f.bytes })));
      const zipName = stemName('{song} renders', { song: title() }, 'zip');
      where = [await deliver(zipName, z, 'application/zip')];
      window.ripple.lastExport = { matrix: true, files: sizes, zip: zipName, bytes: z.byteLength };
    } else {
      where = [];
      for (const f of files) where.push(await deliver(f.name, f.bytes, f.mime));
      window.ripple.lastExport = { matrix: true, files: sizes, paths: where };
    }
    if (tempos.length) window.ripple.lastExport.tempo = files.slice(-tempos.length).map((f) => ({ name: f.name, range: f.range, bytes: f.bytes.byteLength }));
    toast(`Exported ${sizes.length} file${sizes.length > 1 ? 's' : ''}${tempos.length ? ` and ${tempos.length} tempo map${tempos.length > 1 ? 's' : ''}` : ''} (${ranges.length} range${ranges.length > 1 ? 's' : ''} × ${per} track${per > 1 ? 's' : ''})${engine.native ? ' into the song\'s Exports folder' : ''}: ${where.join(', ')}`);
  }

  // One range of the matrix through the desktop engine: the master (if ticked) and the stems.
  // Without the return and master effects and without a LUFS target, all in one pass (the
  // stems tapped while the master renders); else the master on its own (its passes run in the
  // app) and the stems as nativeStems does. Files in the order of `names` (the master first).
  async function nativeRange(job, src, format, { withFx, normalise, target }, names) {
    const messages = await song.offlineMessages();
    const frames = job.end - job.start;
    const lanes = src.list.map((s) => s.lane);
    const out = [];
    const encode = async (rendered, name, norm, t = { kind: norm ? 'peak' : 'none' }) => {
      const m = await work({ format, target: t, rendered: { ...rendered, normalise: norm } }, []);
      out.push({ name, bytes: m.bytes, mime: m.mime, peak: m.peak });
      exporting = {};
    };
    let stemNames = names;
    if (src.master) {
      stemNames = names.slice(1);
      if (target.kind === 'lufs' || withFx || !lanes.length) {
        rendering = toTargetNative(link(), messages, job, target, setProgress);
        const r = await rendering.finally(() => { rendering = null; });
        await encode(r, names[0], false, target);
      } else {
        rendering = keep(soloMessages(messages), job.start, frames, setProgress, lanes);
        await rendering.finally(() => { rendering = null; });
        await encode(await engine.rendered(), names[0], target.kind === 'peak' || normalise);
        for (let i = 0; i < lanes.length; i++) await encode(await engine.stem(i), stemNames[i], normalise);
        return out;
      }
    }
    if (lanes.length) out.push(...(await nativeStems(job, src.list, format, withFx, normalise, stemNames)));
    return out;
  }

  $('export-fx').addEventListener('change', () => hardwareNote());
  $('export-go').onclick = run;
  $('export-cancel').onclick = close;
  $('export-box').addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Escape') close(); if (e.key === 'Enter' && !$('export-go').disabled && e.target.tagName !== 'INPUT') run(); });
  return { open, close, deliver: (name, bytes, mime) => deliver(name, bytes, mime) };
}
