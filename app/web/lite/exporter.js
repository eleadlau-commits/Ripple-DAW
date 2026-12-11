// The Export Audio dialog (Ctrl+Shift+R), as Ableton's: what to render (the master, every track
// as its own file, the selected tracks, or one track), over the whole song, the loop or the time
// selection; stems with or without the return and master effects; normalised or not; a file name
// pattern; WAV, FLAC or MP3. In the browser several files come as one .zip (or one download
// each); in the desktop app every file goes into the song's Exports folder.

import * as L from '../../../core/lite.js';
import { usesReturns } from './mixwasm.js';
import { toTargetNative } from './render.js';
import { stemList, stemName, soloMessages } from './stems.js';
import { zip } from './zip.js';

const NAME_KEY = 'ripple-lite:export-name';

export function createExporter({ $, song, engine, ui, toast, range, makeDraft }) {
  let exporting = null; // the worker of the export in progress
  let rendering = null; // the desktop engine's render in progress

  const tracksChoice = $('export-track');
  function fillTracks() {
    const was = tracksChoice.value || 'master';
    const opts = [['master', 'Master'], ['all', 'All individual tracks'], ['selected', 'Selected tracks only']];
    for (const t of ui.tracks) opts.push([`track:${t.lane}`, t.name]);
    L.returnsOf(song.room).forEach((r, i) => opts.push([`track:${L.RETURN_LANE + i}`, `${L.RETURN_KEYS[i]} ${r.name}`]));
    tracksChoice.replaceChildren(...opts.map(([v, n]) => { const o = document.createElement('option'); o.value = v; o.textContent = n; return o; }));
    tracksChoice.value = opts.some(([v]) => v === was) ? was : 'master';
  }
  function showOptions() {
    const stems = tracksChoice.value !== 'master';
    $('export-stem-opts').hidden = !stems;
    $('export-loudness').closest('label').hidden = stems;
    $('export-zip').closest('label').hidden = !stems || !!engine.native;
    if (!$('export-name').value) $('export-name').value = localStorage.getItem(NAME_KEY) || '{song} {track}';
  }
  tracksChoice.onchange = showOptions;

  function open() {
    fillTracks();
    const l = song.loop();
    const sel = range();
    $('export-range').querySelector('[value=loop]').disabled = !(l.end > l.start);
    $('export-range').querySelector('[value=selection]').disabled = !sel;
    if ($('export-range').selectedOptions[0]?.disabled) $('export-range').value = 'song';
    if (sel && ui.range) $('export-range').value = 'selection';
    showOptions();
    $('export-box').hidden = false;
    $('export-box').querySelector('.progress').hidden = true;
    // One desktop render at a time: one still running (even after Cancel) holds the button.
    $('export-go').disabled = !!rendering;
    if (rendering) toast('The last export is still rendering');
    $('export-go').focus();
  }
  function close() {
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
    // The whole song keeps 3 s after the last clip when anything is sent to a return, or a
    // reverb, delay or plug-in may ring on; an instrument 1 s.
    const tail = usesReturns(ui.tracks, L.returnsOf(song.room)) || ui.tracks.some((t) => t.plugins.length || L.flatDevices(t.devices).some((d) => d.on && ['reverb', 'delay'].includes(d.kind))) ? 3 : ui.tracks.some((t) => t.instrument) ? 1 : 0;
    return [0, L.endOf(ui.clips) + tail, 'Song'];
  }

  const title = () => (song.room?.title || 'Untitled').replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'Untitled';
  const progressBar = () => $('export-box').querySelector('.progress');
  const setProgress = (p) => { progressBar().firstChild.style.width = `${Math.round(p * 100)}%`; };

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

  // Runs the worker once: resolves with its 'done' message.
  function work(msg, transfer = []) {
    return new Promise((resolve, reject) => {
      const worker = new Worker(new URL('./export-worker.js', import.meta.url), { type: 'module' });
      exporting = worker;
      worker.onmessage = (e) => {
        const m = e.data;
        if (m.type === 'progress') setProgress(m.p);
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
    if (!(end > start)) return toast('Nothing to export yet');
    const choice = tracksChoice.value;
    $('export-go').disabled = true;
    progressBar().hidden = false;
    setProgress(0);
    try {
      if (choice === 'master') await runMaster(format, start, end);
      else await runStems(format, start, end, rangeName, choice);
    } catch (err) {
      if (exporting) toast(`Export failed: ${err.message}`);
    } finally {
      if (!$('export-box').hidden) $('export-go').disabled = !!rendering;
      close();
    }
  }

  async function runMaster(format, start, end) {
    const loudness = $('export-loudness').value;
    const normalise = $('export-normalise').checked;
    const target = loudness === 'none' ? (normalise ? { kind: 'peak' } : { kind: 'none' }) : loudness === 'peak' ? { kind: 'peak' } : { kind: 'lufs', lufs: Number(loudness), truePeak: -1 };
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
      rendering = toTargetNative(engine, messages, job, target, setProgress);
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
    toast(`Exported ${files.length} stem${files.length > 1 ? 's' : ''}${engine.native ? ' into the song\'s Exports folder' : ''}: ${where.join(', ')}`);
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
      rendering = engine.renderKeep(soloMessages(messages), job.start, frames, setProgress, lanes);
      await rendering.finally(() => { rendering = null; });
      for (let i = 0; i < lanes.length; i++) await encode(await engine.stem(i), i);
      return out;
    }
    for (let i = 0; i < lanes.length; i++) {
      rendering = engine.renderKeep(soloMessages(messages, lanes[i]), job.start, frames, (p) => setProgress((i + p) / lanes.length));
      await rendering.finally(() => { rendering = null; });
      await encode(await engine.rendered(), i);
    }
    return out;
  }

  $('export-go').onclick = run;
  $('export-cancel').onclick = close;
  $('export-box').addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Escape') close(); if (e.key === 'Enter' && !$('export-go').disabled && e.target.tagName !== 'INPUT') run(); });
  return { open, close };
}
