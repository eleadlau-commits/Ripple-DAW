// The groove pool's controls (Live's Groove Pool), shared by the piano roll and the audio clip's
// card: a clip's groove, Commit, and the pool's Global Amount and the groove's Base, Quantize,
// Timing, Random and Velocity; Extract (from the clip), Import and Export (.agr), Rename and
// Remove. Plain controls (M29: the UI is to be rewritten natively). Every edit is a ripple-song
// command (src/cmd/groove.rs); what the page reads comes from core/groove.js.

import * as G from '../../../core/groove.js';

const RATE = 48000;

const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};

// A clip's transients (seconds of its recording) and how loud each is (0..1), for Extract and
// Commit on audio: found by the song's transient finder, measured over 10 ms from each.
export async function audioHits(song, media) {
  const frames = Array.from(await song.transients(media) || []);
  const a = await song.media(media);
  const ch = a?.buffer ? a.buffer.getChannelData(0) : null;
  const peaks = frames.map((f) => {
    if (!ch) return 1;
    let p = 0;
    for (let i = f, end = Math.min(ch.length, f + RATE / 100); i < end; i++) p = Math.max(p, Math.abs(ch[i]));
    return p;
  });
  const top = Math.max(1e-9, ...peaks);
  return { hits: frames.map((f) => f / RATE), levels: peaks.map((p) => Math.round((p / top) * 1000) / 1000) };
}

// The options of a groove select: none, then the pool (built-in swings first).
export function fillGrooveSelect(sel, pool, value) {
  const list = G.grooveList(pool).grooves;
  const key = list.map((g) => `${g.id}:${g.name}`).join('|');
  if (sel.dataset.pool !== key) {
    sel.replaceChildren(new Option('No groove', ''), ...list.map((g) => new Option(g.name, g.id)));
    sel.dataset.pool = key;
  }
  sel.value = list.some((g) => g.id === value) ? value : '';
}

// The pool's panel for the clip `clip()` returns ({ id, groove, media? }: an audio clip has its
// media). `run(label, cmd)` runs a command (song.command); what goes wrong is said under it.
export function createGroovePanel({ song, clip, run }) {
  const root = el('div', 'groove-pool');
  const said = el('div', 'roll-hint groove-msg');
  const message = (t) => { said.textContent = t || ''; };
  const title = el('div', 'roll-pop-title', 'Groove pool');
  const name = el('input', 'groove-name');
  name.placeholder = 'Groove name';
  name.title = 'This groove\'s name (grooves added to the pool)';
  const slider = (min, max) => { const r = el('input', 'roll-amount'); r.type = 'range'; r.min = String(min); r.max = String(max); r.step = '1'; return r; };
  const amount = slider(0, 130), quantize = slider(0, 100), timing = slider(0, 100), random = slider(0, 100), velocity = slider(-100, 100);
  const base = el('select', 'roll-select groove-base');
  for (const [b, n] of G.GROOVE_BASES) base.append(new Option(n, String(b)));
  base.title = 'Base: the grid the groove is measured against (and Quantize straightens onto)';
  const outs = new Map();
  const row = (label, x, tip) => {
    const r = el('div', 'roll-pop-row');
    r.title = tip;
    const out = el('output', 'roll-out');
    outs.set(x, out);
    r.append(el('span', 'roll-label', label), x, out);
    if (x.type === 'range') x.addEventListener('input', () => { out.textContent = `${x.value}%`; });
    return r;
  };
  const buttons = el('div', 'roll-pop-row groove-buttons');
  const button = (text, tip, fn) => { const b = el('button', 'roll-btn', text); b.title = tip; b.onclick = (e) => { e.stopPropagation(); fn(); }; buttons.append(b); return b; };
  root.append(
    title, name,
    row('Amount', amount, 'Global Amount: how strongly every groove\'s Timing, Random and Velocity apply (up to 130%)'),
    row('Base', base, 'Base: the grid the groove is measured against'),
    row('Quantize', quantize, 'Quantize: how far notes are straightened onto the Base grid before the groove'),
    row('Timing', timing, 'Timing: how far notes move toward the groove'),
    row('Random', random, 'Random: a little timing jitter, different for each voice'),
    row('Velocity', velocity, 'Velocity: how far velocities follow the groove\'s accents (negative: reversed)'),
    buttons, said,
  );
  const pool = () => song.room?.groove;
  const current = () => { const id = clip()?.groove; return id ? G.grooveList(pool()).grooves.find((g) => g.id === id) || null : null; };
  const extract = button('Extract', 'Extract Groove: this clip\'s timing and accents as a new groove in the pool', async () => {
    const c = clip();
    if (!c) return;
    try {
      const extra = c.media ? await audioHits(song, c.media) : {};
      const g = await run('Extract groove', { cmd: 'extractGroove', id: c.id, ...extra });
      if (g?.id) await run('Groove', { cmd: 'setClipGroove', id: c.id, groove: g.id });
    } catch (e) { message(e.message); }
  });
  extract.dataset.grooveExtract = '';
  const importBtn = button('Import…', 'Add a groove file (.agr) to the pool', () => {
    const input = el('input');
    input.type = 'file';
    input.accept = '.agr,application/json';
    input.onchange = async () => {
      const f = input.files?.[0];
      if (!f) return;
      try {
        const g = await run('Add groove', { cmd: 'importGroove', text: await f.text() });
        const c = clip();
        if (c && g?.id) await run('Groove', { cmd: 'setClipGroove', id: c.id, groove: g.id });
      } catch (e) { message(e.message); }
    };
    input.click();
  });
  importBtn.dataset.grooveImport = '';
  const exportBtn = button('Export', 'Save this groove as a file (.agr: Ripple\'s groove format; Live\'s own isn\'t published)', () => {
    const g = current();
    if (!g) return;
    const text = G.grooveFile(pool(), g.id);
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
    a.download = `${g.name.replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'Groove'}.agr`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  });
  exportBtn.dataset.grooveExport = '';
  const removeBtn = button('Remove', 'Take this groove out of the pool (clips using it play straight)', () => {
    const g = current();
    if (g && !g.builtin) run('Remove groove', { cmd: 'removeGroove', groove: g.id }).catch((e) => message(e.message));
  });
  removeBtn.dataset.grooveRemove = '';

  amount.onchange = () => run('Groove amount', { cmd: 'setGroovePool', amount: Number(amount.value) / 100 });
  for (const [x, k, scale] of [[quantize, 'quantize', 100], [timing, 'timing', 100], [random, 'random', 100], [velocity, 'velocity', 100], [base, 'base', 1]]) {
    x.onchange = () => {
      const g = current();
      if (g) run('Groove', { cmd: 'setGroovePool', groove: g.id, changes: { [k]: Number(x.value) / scale } });
    };
  }
  name.onchange = () => {
    const g = current();
    if (g && !g.builtin && name.value.trim()) run('Rename groove', { cmd: 'renameGroove', groove: g.id, name: name.value });
  };
  name.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Enter') name.blur(); });

  function sync() {
    message('');
    const list = G.grooveList(pool());
    const g = current();
    title.textContent = g ? `Groove pool · ${g.name}` : 'Groove pool (pick a groove for this clip)';
    name.value = g?.name || '';
    name.disabled = !g || g.builtin;
    amount.value = String(Math.round(list.amount * 100));
    base.value = String(g?.base ?? 0.25);
    for (const [x, v] of [[quantize, g?.quantize], [timing, g?.timing], [random, g?.random], [velocity, g?.velocity]]) x.value = String(Math.round((v ?? 0) * 100));
    for (const x of [base, quantize, timing, random, velocity]) x.disabled = !g;
    for (const [x, out] of outs) out.textContent = x.type === 'range' ? `${x.value}%` : '';
    extract.disabled = !clip();
    exportBtn.disabled = !g;
    removeBtn.disabled = !g || g.builtin;
  }
  return { root, sync };
}
