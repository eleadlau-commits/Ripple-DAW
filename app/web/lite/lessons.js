// Lessons (Help → Lessons): six short hands-on lessons, each on a template song (or Empty). A lesson opens
// its template, then shows one step at a time on a small card with a ring round the part of the
// window the step is about. The app is not blocked: the person does the step themselves (keys,
// clicks, drags), and the lesson watches the song's state and moves on when the step is done.
// "Show me" does the step for them (the step's command, or a small action of its own).
//
// The words live in docs/manual/lessons/<id>.md: the title (#), one line about the lesson, then
// one ## heading and paragraph per step. What each step points at, runs and waits for lives
// here, in LESSONS, step by step in the same order (lessons.test.mjs checks the two agree, and
// that every target and command exists).

import { parseBlocks, inline, plain } from './manual.js';
import { keyLabel } from './keymap.js';

export const KEY = 'ripple-lite:lessons'; // the lessons finished on this computer: [id]

// ---- What the lessons watch ----

// The song and the window as the lessons see them: plain values, compared between ticks. `r` is
// the app (window.ripple), `doc` the page.
export function snapshot(r, doc = globalThis.document) {
  const ui = r?.ui || {};
  const song = r?.song;
  let clips = [], tracks = [], loop = null;
  try { clips = song?.clips?.() || []; } catch { /* no song yet */ }
  try { tracks = song?.tracks?.() || []; } catch { /* no song yet */ }
  try { loop = song?.loop?.() || null; } catch { /* no song yet */ }
  const scenes = new Set();
  for (const s of r?.session?.state?.values?.() || []) if (s?.playing?.scene != null) scenes.add(s.playing.scene);
  const box = doc?.getElementById?.('export-box');
  return {
    playing: !!ui.playing,
    recording: !!ui.recording,
    armed: ui.armed?.size || 0,
    metronome: !!ui.metronome,
    loop: !!loop?.on,
    clips: clips.length,
    notes: clips.reduce((n, c) => n + (Array.isArray(c.notes) ? c.notes.length : 0), 0),
    roll: !!r?.roll?.id,
    session: !!r?.session?.open,
    scenes: [...scenes].sort(),
    mixer: !!r?.mixer?.open,
    gains: tracks.map((t) => Math.round((t.gain ?? 1) * 1000)).join(','),
    mutes: tracks.map((t) => (t.mute ? 1 : 0)).join(''),
    solos: tracks.map((t) => (t.solo ? 1 : 0)).join(''),
    computer: !!r?.midi?.state?.computer,
    exporting: !!box && !box.hidden,
    drums: tracks.filter((t) => t.instrumentKind === 'drums').length,
    pads: tracks.reduce((n, t) => n + (t.instrumentKind === 'drums' ? (t.drums?.pads || []).filter((p) => p?.media).length : 0), 0),
  };
}

// The lane of the first track named `name` (else the first instrument track, else 0).
export function laneNamed(r, name) {
  let tracks = [];
  try { tracks = r?.song?.tracks?.() || []; } catch { /* no song */ }
  const t = tracks.find((x) => x.name === name) || tracks.find((x) => x.instrument) || tracks[0];
  return t?.lane ?? 0;
}

// The lane of the first Drum Rack track (else the selected track's).
export function drumLane(r) {
  let tracks = [];
  try { tracks = r?.song?.tracks?.() || []; } catch { /* no song */ }
  return tracks.find((t) => t.instrumentKind === 'drums')?.lane ?? r?.ui?.lane ?? 0;
}

// ---- The lessons ----

// Each step: `id` (its heading's slug in the lesson's Markdown), `at` (where it points: CSS
// selectors, the first one showing wins; `sel@n` is the nth match), `cmd` (the command that does
// it; its keys in the text follow the person's own), `done(now, atStart, atLessonStart)`, and
// `show(r, commands)` when Show me needs more than the command (false: no Show me).
const changed = (k) => (s, a) => s[k] !== a[k];

export const LESSONS = [
  {
    id: 'play-and-loop', template: 'beat',
    steps: [
      { id: 'play', at: ['#play'], cmd: 'play', done: (s) => s.playing },
      { id: 'turn-on-the-metronome', at: ['#metro'], cmd: 'metronome', done: changed('metronome') },
      { id: 'let-it-run-on', at: ['#loop'], cmd: 'loop', done: (s) => !s.loop },
      { id: 'loop-again', at: ['#loop'], cmd: 'loop', done: (s) => s.loop },
      { id: 'stop', at: ['#play'], cmd: 'play', done: (s) => !s.playing },
    ],
  },
  {
    id: 'make-a-beat', template: 'beat',
    steps: [
      {
        id: 'open-the-drum-clip', at: ['#stage'], cmd: 'piano-roll', done: (s) => s.roll,
        show: (r, cmds) => {
          const lane = laneNamed(r, 'Drums');
          const c = r.song.midiClips().find((x) => x.lane === lane) || r.song.midiClips()[0];
          if (!c) return;
          r.ui.lane = c.lane;
          r.ui.sel = new Set([c.id]);
          cmds.run('piano-roll');
        },
      },
      { id: 'add-hits', at: ['#roll canvas', '#roll'], cmd: 'roll-gen-euclid', done: (s, a) => s.notes > a.notes },
      { id: 'hear-it', at: ['#play'], cmd: 'play', done: (s) => s.playing },
      {
        id: 'solo-the-drums', at: ['#heads'], cmd: 'solo', done: changed('solos'),
        show: (r, cmds) => { r.ui.lane = laneNamed(r, 'Drums'); cmds.run('solo'); },
      },
      { id: 'stop', at: ['#play'], cmd: 'play', done: (s) => !s.playing },
    ],
  },
  {
    id: 'beat-from-empty', template: 'empty',
    steps: [
      {
        id: 'add-a-drum-rack', at: ['#heads'], cmd: 'drum-rack', done: (s) => s.drums > 0,
        show: (r, cmds) => { r.ui.lane = r.ui.lane ?? r.song.tracks()[0]?.lane ?? 0; cmds.run('drum-rack'); },
      },
      {
        id: 'load-a-kit', at: ['#devices .drum-load-kit@0', '#devices'], cmd: 'browser', done: (s) => s.pads > 0,
        show: (r) => { const lane = drumLane(r); r.ui.lane = lane; return r.browser.load('fp-kit', { type: 'track', lane }); },
      },
      {
        id: 'make-a-clip', at: ['#stage'], cmd: 'midi-clip', done: (s, a) => s.roll && s.clips > a.clips,
        show: (r, cmds) => { r.ui.lane = drumLane(r); cmds.run('midi-clip'); },
      },
      { id: 'add-hits', at: ['#roll canvas', '#roll'], cmd: 'roll-gen-euclid', done: (s, a) => s.notes > a.notes },
      { id: 'hear-it', at: ['#play'], cmd: 'play', done: (s) => s.playing },
      { id: 'stop', at: ['#play'], cmd: 'play', done: (s) => !s.playing },
    ],
  },
  {
    id: 'record-a-take', template: 'song',
    steps: [
      {
        id: 'arm-the-lead', at: ['#heads'], cmd: 'arm', done: (s) => s.armed > 0,
        show: (r, cmds) => { r.ui.lane = laneNamed(r, 'Lead'); cmds.run('arm'); },
      },
      { id: 'play-from-the-keyboard', at: ['#midi-status', '#more-btn', '#heads'], cmd: 'computer-midi', done: (s) => s.computer },
      { id: 'record', at: ['#rec'], cmd: 'record', done: (s) => s.recording },
      { id: 'play-then-stop', at: ['#play'], cmd: 'play', done: (s, a, first) => !s.recording && s.clips > first.clips, show: false },
      { id: 'keyboard-off', at: ['#midi-status', '#more-btn', '#heads'], cmd: 'computer-midi', done: (s) => !s.computer },
    ],
  },
  {
    id: 'launch-scenes', template: 'live',
    steps: [
      {
        id: 'launch-a-scene', at: ['#session .scene .go@0', '#session'], cmd: 'launch-scene', done: (s) => s.scenes.length > 0,
        show: (r) => { const ids = r.L.sessionOf(r.song.room).scenes.map((x) => x.id); r.session.launchSceneOf(ids[0]); },
      },
      {
        id: 'change-scenes', at: ['#session .scene .go@1', '#session'], cmd: 'launch-scene',
        done: (s, a) => s.scenes.some((x) => !a.scenes.includes(x)),
        show: (r) => {
          const ids = r.L.sessionOf(r.song.room).scenes.map((x) => x.id);
          const now = snapshot(r).scenes;
          r.session.launchSceneOf(ids.find((x) => !now.includes(x)) ?? ids[0]);
        },
      },
      { id: 'stop-the-clips', at: ['#session .ses-stop-all', '#session'], cmd: 'stop-all', done: (s) => !s.scenes.length },
      { id: 'stop-the-transport', at: ['#play'], cmd: 'play', done: (s) => !s.playing && !s.scenes.length },
      { id: 'see-the-arrangement', at: ['#session-btn'], cmd: 'session', done: (s) => !s.session },
    ],
  },
  {
    id: 'mix-and-export', template: 'beat',
    steps: [
      { id: 'open-the-mixer', at: ['#mixer-btn'], cmd: 'mixer', done: (s) => s.mixer },
      {
        id: 'set-a-level', at: ['#mixer .fader@2', '#mixer'], cmd: 'mixer', done: changed('gains'),
        show: (r) => {
          const lane = laneNamed(r, 'Chords');
          const t = r.song.tracks().find((x) => x.lane === lane);
          r.song.change('Volume', (w, room) => r.L.setTrack(w, room, lane, { gain: (t?.gain ?? 1) * 0.7 }));
        },
      },
      {
        id: 'mute-a-track', at: ['#mixer'], cmd: 'mute', done: changed('mutes'),
        show: (r, cmds) => { r.ui.lane = laneNamed(r, 'Bass'); cmds.run('mute'); },
      },
      { id: 'export', at: ['#export'], cmd: 'export', done: (s) => s.exporting },
      { id: 'choose-and-save', at: ['#export-go', '#export-box'], cmd: 'export', done: (s) => !s.exporting, show: false },
    ],
  },
];

export const lessonOf = (id) => LESSONS.find((l) => l.id === id) || null;

// A lesson's Markdown as { title, about, steps: [{ id, title, text }] }.
export function parseLesson(md) {
  const blocks = parseBlocks(md);
  const out = { title: '', about: '', steps: [] };
  let step = null;
  for (const b of blocks) {
    if (b.type === 'h' && b.level === 1) out.title = b.text;
    else if (b.type === 'h') { step = { id: b.id, title: b.text, text: '' }; out.steps.push(step); } else if (b.type === 'p') {
      if (step) step.text += (step.text ? '\n\n' : '') + b.text;
      else out.about += (out.about ? ' ' : '') + b.text;
    }
  }
  return out;
}

// A step's text with its command's default keys (bold, as written) shown as the keys it is on
// now, so a lesson stays right after the person changes a shortcut.
export function withKeys(text, cmd) {
  if (!cmd) return text;
  const keys = cmd.keys || [];
  const defaults = new Set(cmd.defaults || []);
  const shown = (k) => (keys.includes(k) ? keyLabel(k) : keys.length ? keyLabel(keys[0]) : 'its command in Ctrl+K');
  return inline(text).map((r) => {
    if (r.b != null) return `**${defaults.has(r.b) ? shown(r.b) : r.b}**`;
    if (r.code != null) return `\`${r.code}\``;
    if (r.link != null) return `[${r.link}](${r.href})`;
    return r.text;
  }).join('');
}

// A parsed lesson as Markdown again (for Help's search): its title, about and steps.
export function lessonMarkdown(t) {
  return [`# ${t.title}`, t.about, ...t.steps.flatMap((s) => [`## ${s.title}`, s.text])].filter(Boolean).join('\n\n');
}

// The `sel@n` target syntax: [selector, n].
export function splitTarget(t) {
  const m = /^(.*)@(\d+)$/.exec(t);
  return m ? [m[1], Number(m[2])] : [t, 0];
}

// The lessons finished, kept on this computer.
export function finished(store) {
  try { const v = JSON.parse(store?.getItem(KEY) || '[]'); return new Set(Array.isArray(v) ? v : []); } catch { return new Set(); }
}
function markFinished(store, id) {
  const s = finished(store);
  s.add(id);
  try { store?.setItem(KEY, JSON.stringify([...s])); } catch { /* private mode */ }
}

// ---- The page ----

const CSS = `
.ls-ring { position: fixed; z-index: 30; pointer-events: none; border-radius: 9px; box-shadow: 0 0 0 2px var(--accent), 0 0 18px rgba(70, 209, 224, 0.45); animation: ls-pulse 1.6s ease-in-out infinite; transition: left 0.25s cubic-bezier(0.2, 0.9, 0.3, 1), top 0.25s cubic-bezier(0.2, 0.9, 0.3, 1), width 0.25s cubic-bezier(0.2, 0.9, 0.3, 1), height 0.25s cubic-bezier(0.2, 0.9, 0.3, 1); }
.ls-ring[hidden] { display: none; }
@keyframes ls-pulse { 50% { box-shadow: 0 0 0 3px var(--accent), 0 0 28px rgba(70, 209, 224, 0.6); } }
.ls-card { position: fixed; z-index: 31; right: 12px; width: 300px; padding: 12px 14px 10px; display: grid; gap: 6px; background: linear-gradient(180deg, rgba(30, 34, 44, 0.96), rgba(18, 20, 26, 0.97)); border: 1px solid #333949; border-radius: 12px; box-shadow: 0 20px 60px rgba(0, 0, 0, 0.6); user-select: text; transition: top 0.25s cubic-bezier(0.2, 0.9, 0.3, 1); }
.ls-card header { display: flex; align-items: center; gap: 8px; }
.ls-card header small { flex: 1; color: var(--accent); font-size: 11px; font-weight: 600; letter-spacing: 0.04em; }
.ls-card h3 { margin: 0; font-size: 15px; }
.ls-card p { margin: 0; color: #c3c8d4; font-size: 13px; line-height: 1.45; }
.ls-card p strong { color: var(--text); }
.ls-card .ls-close { width: 24px; height: 24px; padding: 0; line-height: 1; font-size: 15px; }
.ls-bar { height: 3px; border-radius: 2px; background: #262b36; overflow: hidden; }
.ls-bar i { display: block; height: 100%; background: var(--accent); transition: width 0.3s ease-out; }
.ls-row { display: flex; gap: 8px; justify-content: flex-end; margin-top: 4px; }
.ls-row .ghost:first-child { margin-right: auto; }
.ls-row button { padding: 4px 10px; }
.ls-card.ls-tick h3::after { content: ' ✓'; color: var(--accent); }
.ls-list { display: grid; gap: 8px; margin: 10px 0; }
.ls-item { display: grid; grid-template-columns: 1fr auto; align-items: center; gap: 2px 12px; padding: 10px 12px; border: 1px solid var(--line); border-radius: 10px; background: rgba(255, 255, 255, 0.02); }
.ls-item b { font-size: 13px; }
.ls-item small { grid-column: 1; color: var(--muted); font-size: 12px; }
.ls-item button { grid-row: 1 / 3; grid-column: 2; }
.ls-item.done b::after { content: ' ✓'; color: var(--accent); }
`;

// { commands, probe() → the app (window.ripple), base (where docs/manual/lessons is), store,
// draw(md) → a fragment (Help's Markdown drawing), before() (closes Help) }
export function createLessons({ commands, probe = () => globalThis.ripple, base = new URL('../../../docs/manual/lessons/', import.meta.url), store = globalThis.localStorage, draw = null, before = () => {} }) {
  const doc = document;
  if (!doc.getElementById('lessons-css')) {
    const style = doc.createElement('style');
    style.id = 'lessons-css';
    style.textContent = CSS;
    doc.head.append(style);
  }
  const h = (tag, cls, text) => {
    const e = doc.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };
  // Buttons that never take the keyboard's focus: Space still plays the song.
  const button = (text, cls, fn) => {
    const b = h('button', cls, text);
    b.type = 'button';
    b.tabIndex = -1;
    b.onmousedown = (e) => e.preventDefault();
    b.onclick = fn;
    return b;
  };

  const texts = new Map(); // id → parsed Markdown
  async function textOf(id) {
    if (!texts.has(id)) {
      const r = await fetch(new URL(`${id}.md`, base));
      if (!r.ok) throw new Error(`${id}.md: ${r.status}`);
      texts.set(id, parseLesson(await r.text()));
    }
    return texts.get(id);
  }

  let run = null; // { lesson, text, i, at, first, card, ring, timer, ticking }

  // ---- The list, in Help ----

  async function list(into) {
    const done = finished(store);
    const box = h('div', 'ls-list');
    for (const l of LESSONS) {
      let t;
      try { t = await textOf(l.id); } catch { continue; }
      const item = h('div', `ls-item${done.has(l.id) ? ' done' : ''}`);
      item.dataset.lesson = l.id;
      item.append(h('b', '', t.title), h('small', '', `${t.about} ${l.steps.length} steps.`));
      item.append(button(done.has(l.id) ? 'Again' : 'Start', done.has(l.id) ? 'ghost small ls-start' : 'on small ls-start', () => start(l.id)));
      box.append(item);
    }
    into.append(box);
    return box;
  }

  // ---- A lesson ----

  // Opens the lesson's template (asks first when the song has unsaved changes) and shows its
  // first step. false: not started.
  async function start(id) {
    const lesson = lessonOf(id);
    if (!lesson) return false;
    const text = await textOf(id);
    const tpl = commands.get(`template-${lesson.template}`);
    before();
    stop();
    if (!tpl || (await tpl.run()) === false) return false;
    const card = h('aside', 'ls-card');
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-label', `Lesson: ${text.title}`);
    card.dataset.lesson = id;
    const ring = h('div', 'ls-ring');
    ring.hidden = true;
    doc.body.append(ring, card);
    const first = snapshot(probe(), doc);
    run = { lesson, text, i: 0, at: first, first, card, ring, timer: 0, ticking: false };
    showStep();
    run.timer = setInterval(tick, 150);
    window.addEventListener('resize', place);
    return true;
  }

  function stop() {
    if (!run) return;
    clearInterval(run.timer);
    run.card.remove();
    run.ring.remove();
    run = null;
    window.removeEventListener('resize', place);
  }

  function showStep() {
    const { lesson, text, i, card } = run;
    const step = lesson.steps[i];
    const words = text.steps[i];
    const cmd = commands.get(step.cmd);
    card.classList.remove('ls-tick');
    card.dataset.step = i;
    card.replaceChildren();
    const head = h('header');
    head.append(h('small', 'ls-count', `${text.title} · ${i + 1} of ${lesson.steps.length}`), button('×', 'ghost ls-close', stop));
    head.querySelector('.ls-close').title = 'End the lesson';
    const bar = h('div', 'ls-bar');
    const fill = h('i');
    fill.style.width = `${(i / lesson.steps.length) * 100}%`;
    bar.append(fill);
    card.append(head, bar, h('h3', '', words.title));
    const body = words.text ? withKeys(words.text, cmd) : '';
    for (const p of body.split('\n\n').filter(Boolean)) {
      const el = h('p');
      if (draw) {
        // Help's drawing: bold keys and code; links stay text here.
        for (const r of inline(p)) el.append(r.b != null ? h('strong', '', r.b) : r.code != null ? h('code', '', r.code) : (r.text ?? r.link));
      } else el.textContent = plain(p);
      card.append(el);
    }
    const row = h('div', 'ls-row');
    row.append(button('Skip', 'ghost small ls-skip', () => next()));
    if (step.show !== false) row.append(button('Show me', 'small ls-show', () => showMe()));
    card.append(row);
    run.at = snapshot(probe(), doc);
    place();
  }

  // Does the step for the person: its own action, or its command.
  function showMe() {
    if (!run) return;
    const step = run.lesson.steps[run.i];
    try {
      if (typeof step.show === 'function') step.show(probe(), commands);
      else commands.run(step.cmd);
    } catch (e) { console.warn('lesson: show me', e); }
  }

  function next() {
    if (!run) return;
    if (run.i + 1 >= run.lesson.steps.length) return finish();
    run.i++;
    showStep();
  }

  function finish() {
    const { lesson, text, card, ring } = run;
    markFinished(store, lesson.id);
    clearInterval(run.timer);
    run.timer = 0;
    ring.hidden = true;
    card.dataset.step = 'done';
    card.classList.remove('ls-tick');
    card.replaceChildren();
    const head = h('header');
    head.append(h('small', 'ls-count', `${text.title} · done`), button('×', 'ghost ls-close', stop));
    const bar = h('div', 'ls-bar');
    const fill = h('i');
    fill.style.width = '100%';
    bar.append(fill);
    card.append(head, bar, h('h3', '', 'Well done'), h('p', '', 'The song stays open: carry on with it, or save it with Ctrl+S.'));
    const row = h('div', 'ls-row');
    const after = LESSONS[LESSONS.indexOf(lesson) + 1];
    row.append(button('Close', 'ghost small ls-done', stop));
    if (after) {
      const b = button('Next lesson', 'on small ls-next', () => start(after.id));
      textOf(after.id).then((t) => { b.title = t.title; }, () => {});
      row.append(b);
    }
    card.append(row);
    place();
  }

  // Watches for the step being done; a tick shows before the next step.
  function tick() {
    if (!run || run.ticking || run.card.dataset.step === 'done') return;
    place();
    const step = run.lesson.steps[run.i];
    let done = false;
    try { done = !!step.done(snapshot(probe(), doc), run.at, run.first); } catch { /* the song is changing */ }
    if (!done) return;
    run.ticking = true;
    run.card.classList.add('ls-tick');
    const mine = run;
    setTimeout(() => { if (run === mine) { run.ticking = false; next(); } }, 450);
  }

  // The step's element: the first of its targets that shows in the window.
  function target() {
    for (const t of run.lesson.steps[run.i]?.at || []) {
      const [sel, n] = splitTarget(t);
      const el = doc.querySelectorAll(sel)[n];
      if (el && visible(el)) return el;
    }
    return null;
  }
  function visible(el) {
    if (el.closest('[hidden]')) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight;
  }

  // The ring round the target, and the card at the top right, or the bottom right when it
  // would cover the target.
  function place() {
    if (!run) return;
    const { card, ring } = run;
    const el = run.card.dataset.step === 'done' ? null : target();
    const top = (parseFloat(getComputedStyle(doc.documentElement).getPropertyValue('--bar-h')) || 52) + 10;
    let y = top;
    if (el) {
      const r = el.getBoundingClientRect();
      const pad = 4;
      const x0 = Math.max(2, r.left - pad), y0 = Math.max(2, r.top - pad);
      const x1 = Math.min(innerWidth - 2, r.right + pad), y1 = Math.min(innerHeight - 2, r.bottom + pad);
      Object.assign(ring.style, { left: `${x0}px`, top: `${y0}px`, width: `${x1 - x0}px`, height: `${y1 - y0}px` });
      ring.hidden = false;
      run.card.dataset.target = el.id || el.className || el.tagName;
      const ch = card.offsetHeight || 160;
      const cx0 = innerWidth - 12 - 300;
      const covers = (yy) => x1 > cx0 && y1 > yy && y0 < yy + ch;
      if (covers(y)) y = Math.max(top, innerHeight - ch - 12);
      if (covers(y)) y = top; // a target as tall as the window: back to the top
    } else {
      ring.hidden = true;
      delete run.card.dataset.target;
    }
    card.style.top = `${y}px`;
  }

  // Every lesson as a page for Help's search: [{ id, title, md }] (ids `lesson-<id>`).
  async function pages() {
    const out = [];
    for (const l of LESSONS) {
      try { const t = await textOf(l.id); out.push({ id: `lesson-${l.id}`, title: `Lesson: ${t.title}`, md: lessonMarkdown(t) }); } catch { /* left out */ }
    }
    return out;
  }

  return {
    list,
    pages,
    start,
    stop,
    showMe,
    get active() { return run ? { id: run.lesson.id, step: run.card.dataset.step === 'done' ? 'done' : run.i } : null; },
  };
}
