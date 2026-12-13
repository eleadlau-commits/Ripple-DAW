// How the mixers look on this computer, and the mixer commands Live 13 added (its release notes,
// "Mixer Improvements"): Unsolo all from the master strip, sends shown as dials or as sliders, and
// Configure Mixer, which shows or hides the mixer's sections at once (Hide Section closes one).
// The view is a page setting kept in localStorage, never the song's. The rules are pure functions
// (mixer.test.mjs); the mixers (mixer.js, sesmixer.js) read them.

import * as L from '../../../core/lite.js';

export const MIX_VIEW_KEY = 'ripple.mixerView';

// The sections Configure Mixer toggles, in the strip's order. Volume, pan and the track buttons
// always show (they are the mixer).
export const MIX_SECTIONS = [
  { id: 'slots', name: 'Device Slots' },
  { id: 'impact', name: 'Performance Impact' },
  { id: 'io', name: 'In/Out' },
  { id: 'sends', name: 'Sends' },
  { id: 'returns', name: 'Returns' },
  { id: 'xfade', name: 'Crossfader' },
];

const DEFAULT_VIEW = Object.freeze({ hidden: [], sendsSliders: false });

// A stored view made whole: unknown sections dropped, each once, in MIX_SECTIONS's order.
export function normView(v) {
  const hidden = new Set(Array.isArray(v?.hidden) ? v.hidden : []);
  return { hidden: MIX_SECTIONS.map((s) => s.id).filter((id) => hidden.has(id)), sendsSliders: !!v?.sendsSliders };
}

export function loadMixView(storage = globalThis.localStorage) {
  try { return normView(JSON.parse(storage?.getItem?.(MIX_VIEW_KEY) || 'null') || DEFAULT_VIEW); } catch { return normView(DEFAULT_VIEW); }
}

export function saveMixView(v, storage = globalThis.localStorage) {
  try { storage?.setItem?.(MIX_VIEW_KEY, JSON.stringify(normView(v))); } catch { /* private mode */ }
}

export const sectionShown = (v, id) => !v.hidden.includes(id);
// The view with section `id` shown (`on`) or hidden; with `on` left out, the other way round.
export function withSection(v, id, on = !sectionShown(v, id)) {
  const hidden = new Set(v.hidden);
  if (on) hidden.delete(id);
  else hidden.add(id);
  return normView({ ...v, hidden: [...hidden] });
}
export const withSliders = (v, on = !v.sendsSliders) => normView({ ...v, sendsSliders: on });
// A short key of what the view changes in a strip's layout (the mixer keeps its fader length per key).
export const viewKey = (v) => `${v.hidden.join(',')}|${v.sendsSliders ? 's' : 'd'}`;

// The page's one view, and who re-renders when it changes (the mixer and the Session's).
let view = null;
const listeners = new Set();
export function mixView() { return (view ||= loadMixView()); }
export function setMixView(v, storage = globalThis.localStorage) {
  view = normView(v);
  saveMixView(view, storage);
  for (const f of listeners) f(view);
}
export function onMixView(f) { listeners.add(f); return () => listeners.delete(f); }

// ---- Unsolo all (Live 13's Unsolo button in the Main track) ----

// What is soloed: { lanes: the soloed tracks' lanes, returns: the soloed returns' indices }.
export function unsoloPlan(tracks = [], returns = []) {
  return { lanes: tracks.filter((t) => t.solo).map((t) => t.lane), returns: returns.filter((r) => r.solo).map((r) => r.index) };
}
export const anySolo = (tracks, returns) => { const p = unsoloPlan(tracks, returns); return p.lanes.length + p.returns.length > 0; };

// Takes every solo off in `world` (inside one change, so one undo step). Returns how many.
// `rust`: runs a Rust command in the change (song.rust): the tracks' (Rust's setTrack) and the
// returns' (setReturn, M30).
export function unsoloAll(world, roomId, rust = null) {
  const room = world.rooms.find((r) => r.id === roomId);
  const plan = unsoloPlan(L.tracksOf(world, roomId), L.returnsOf(room));
  for (const lane of plan.lanes) { if (rust) rust({ cmd: 'setTrack', lane, changes: { solo: false } }); else L.setTrack(world, roomId, lane, { solo: false }); }
  for (const i of plan.returns) { if (rust) rust({ cmd: 'setReturn', index: i, changes: { solo: false } }); else L.setReturn(world, roomId, i, { solo: false }); }
  return plan.lanes.length + plan.returns.length;
}

// ---- The mixer's right-click menu: Configure Mixer, Hide Section, Sends as Sliders or Dials ----

let menu = null;
const closeMenu = () => { menu?.remove(); menu = null; };
if (typeof window !== 'undefined') {
  window.addEventListener('pointerdown', (e) => { if (menu && !menu.contains(e.target)) closeMenu(); }, true);
  window.addEventListener('keydown', (e) => { if (menu && e.key === 'Escape') closeMenu(); }, true);
}

// The menu at the pointer of event `e`. `section`: the section right-clicked (offers Hide
// Section), `sends`: on a send (offers the other look).
export function openMixMenu(e, { section = null, sends = false } = {}) {
  e.preventDefault();
  e.stopPropagation();
  closeMenu();
  const v = mixView();
  menu = document.createElement('div');
  menu.className = 'br-menu mix-menu';
  const item = (text, fn, { on = null, act = null } = {}) => {
    const b = document.createElement('button');
    b.className = `br-mi${on ? ' on' : ''}`;
    b.textContent = on == null ? text : `${on ? '✓ ' : ' '}${text}`;
    if (act) b.dataset.act = act;
    b.onclick = () => { closeMenu(); fn(); };
    menu.append(b);
  };
  if (sends) item(v.sendsSliders ? 'Show Sends as Dials' : 'Show Sends as Sliders', () => setMixView(withSliders(v)), { act: 'sliders' });
  const name = MIX_SECTIONS.find((s) => s.id === section)?.name;
  if (name) item(`Hide Section (${name})`, () => setMixView(withSection(v, section, false)), { act: 'hide' });
  const head = document.createElement('div');
  head.className = 'mix-menu-head';
  head.textContent = 'Configure Mixer';
  menu.append(head);
  for (const s of MIX_SECTIONS) item(s.name, () => setMixView(withSection(v, s.id)), { on: sectionShown(v, s.id), act: `section:${s.id}` });
  item('Show All', () => setMixView({ ...v, hidden: [] }), { act: 'all' });
  menu.style.position = 'fixed';
  menu.style.left = `${Math.min(e.clientX, innerWidth - 240)}px`;
  menu.style.top = `${Math.min(e.clientY, innerHeight - 300)}px`;
  document.body.append(menu);
  return menu;
}
