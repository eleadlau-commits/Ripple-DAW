// The "+" popover: every device that fits where it was opened, floating over the page beside the
// "+", in categories, with the devices added lately first. Typing filters (a name that starts
// with what you type comes first), the arrow keys move, Enter adds, Esc closes. The rules are
// pure functions here (tested in addmenu.test.mjs); devices.js says what each entry does.

// Audio effects by what they do, as Live's browser groups them. A kind that isn't listed
// (a new one) shows under Other until it is (addmenu.test.mjs checks every one is).
export const AUDIO_CATEGORIES = [
  ['Dynamics', ['comp', 'glue', 'limiter', 'gate', 'multiband', 'colorLimiter', 'transientShaper', 'clipper', 'fetComp', 'optoComp', 'busComp', 'drumBuss', 'reEnveloper']],
  ['EQ & Filters', ['eq', 'eq8', 'channelEq', 'eqThree', 'consoleEq', 'programEq', 'autoFilter']],
  ['Distortion', ['saturator', 'overdrive', 'pedal', 'amp', 'cabinet', 'roar', 'redux', 'erosion', 'vinyl', 'dynamicTube', 'tape']],
  ['Delay & Loop', ['delay', 'echo', 'filterDelay', 'grainDelay', 'gatedDelay', 'pitchLoop89', 'beatRepeat', 'looper']],
  ['Reverb & Resonance', ['reverb', 'hybrid', 'corpus', 'resonators', 'modalFx']],
  ['Pitch & Modulation', ['chorus', 'phaser', 'autoPan', 'shifter', 'autoShift', 'pitchHack']],
  ['Spectral', ['spectralTime', 'spectralBlur', 'spectralResonator', 'vocoder']],
  ['Modulators', ['lfo', 'envFollower', 'shaper']],
  ['Utilities', ['utility', 'spectrum', 'tuner', 'alignDelay', 'externalFx']],
  ['CV', ['cvUtility', 'cvLfo', 'cvShaper', 'cvEnvFollower', 'cvIn', 'cvClockIn', 'cvClockOut']],
  ['Patches', ['pdEffect']],
  ['Racks', ['rack']],
];
const AUDIO_CAT = new Map(AUDIO_CATEGORIES.flatMap(([c, ks]) => ks.map((k) => [k, c])));
export const audioCategory = (kind) => AUDIO_CAT.get(kind) || 'Other';
// The order categories are listed in (an instrument chain's instruments first).
export const CATEGORY_ORDER = ['Instruments', ...AUDIO_CATEGORIES.map(([c]) => c), 'Other', 'Plug-ins', 'MIDI effects'];
// The categories of `entries`, in CATEGORY_ORDER (any other after, as met).
export function categoriesOf(entries) {
  const at = (c) => { const i = CATEGORY_ORDER.indexOf(c); return i < 0 ? CATEGORY_ORDER.length : i; };
  return [...new Set(entries.map((e) => e.category))].sort((a, b) => at(a) - at(b));
}
// A category's entries, by name.
export const inCategory = (entries, c) => entries.filter((e) => e.category === c).sort((a, b) => a.name.localeCompare(b.name));

// Entries: { key, name, category, ... }. The ones matching `query`, best first: a name that
// starts with it, then a word in the name that starts with it, then the name containing it,
// then the category's name; ties keep their order. No query: all, in order.
export function filterEntries(entries, query) {
  const q = String(query || '').trim().toLowerCase();
  if (!q) return entries.slice();
  const score = (e) => {
    const n = e.name.toLowerCase();
    if (n.startsWith(q)) return 0;
    if (n.split(/[\s\-&]+/).some((w) => w.startsWith(q))) return 1;
    if (n.includes(q)) return 2;
    if (String(e.category || '').toLowerCase().includes(q) || String(e.tags || '').toLowerCase().includes(q)) return 3;
    return -1;
  };
  return entries.map((e, i) => ({ e, i, s: score(e) })).filter((x) => x.s >= 0).sort((a, b) => a.s - b.s || a.i - b.i).map((x) => x.e);
}

export const RECENT_STORE = 'ripple-lite:recent-devices';
export const RECENT_MAX = 6;
// The recent list after `key` was added: it first, no repeats, at most RECENT_MAX.
export const pushRecent = (list, key) => [key, ...(list || []).filter((k) => k !== key)].slice(0, RECENT_MAX);
export function readRecents(text) {
  try {
    const a = JSON.parse(text || '[]');
    return Array.isArray(a) ? a.filter((k) => typeof k === 'string').slice(0, RECENT_MAX) : [];
  } catch { return []; }
}

// The next highlighted index from `i` after a key (ArrowDown/ArrowUp/Home/End), over `n` entries.
export function moveIndex(i, key, n) {
  if (n <= 0) return -1;
  if (key === 'Home') return 0;
  if (key === 'End') return n - 1;
  if (key === 'ArrowDown') return i < 0 ? 0 : (i + 1) % n;
  if (key === 'ArrowUp') return i <= 0 ? n - 1 : i - 1;
  return i;
}

// Where the popover goes beside the "+" (`r` its rect) in a window `vw` × `vh`: above it when
// there is more room there (the panel is at the bottom), never off screen.
// Returns { left, top, maxHeight }.
export function placePopover(r, w, h, vw, vh, margin = 8) {
  const left = Math.max(margin, Math.min(vw - w - margin, r.left));
  const above = r.top - margin, below = vh - r.bottom - margin;
  if (above >= below) {
    const maxHeight = Math.max(160, Math.min(h, above - 4));
    return { left, top: Math.max(margin, r.top - 4 - maxHeight), maxHeight };
  }
  const maxHeight = Math.max(160, Math.min(h, below - 4));
  return { left, top: r.bottom + 4, maxHeight };
}

// ---- The popover (in the page) ----

const recentsOf = (win) => { try { return readRecents(win.localStorage.getItem(RECENT_STORE)); } catch { return []; } };
const remember = (win, key) => { try { win.localStorage.setItem(RECENT_STORE, JSON.stringify(pushRecent(recentsOf(win), key))); } catch { /* private mode */ } };

// Builds the popover. `entries`: [{ key, name, category, data (dataset for its button),
// why? (a desktop-only reason), recent? (false: never listed under Recent), pick() }];
// `state`: { query, category } kept across the panel's redraws; `close()` closes it.
// `anchor` the "+" button, to place it beside.
export function buildPopover({ h, entries, state, close, anchor }) {
  const doc = anchor.ownerDocument, win = doc.defaultView;
  const pop = h('div', 'add-device-menu');
  pop.setAttribute('role', 'dialog');
  pop.setAttribute('aria-label', 'Add a device');
  const input = h('input', 'add-filter');
  input.type = 'search';
  input.placeholder = 'Type to find a device';
  input.setAttribute('aria-label', 'Find a device');
  input.spellcheck = false;
  input.autocomplete = 'off';
  input.value = state.query || '';
  const rail = h('div', 'add-cats');
  const list = h('div', 'add-list');
  list.setAttribute('role', 'listbox');
  const body = h('div', 'add-body');
  body.append(rail, list);
  pop.append(input, body);

  const cats = categoriesOf(entries);
  const recentKeys = recentsOf(win).filter((k) => entries.some((e) => e.key === k && e.recent !== false));
  let hi = -1; // the highlighted entry in `shown`
  let shown = [];

  const button = (e, recent) => {
    const c = h('button', `plug-choice add-entry${e.why ? ' desktop-only' : ''}`, e.name);
    c.setAttribute('role', 'option');
    c.tabIndex = -1;
    if (e.why) { c.title = `${e.why}. You can add it here; it plays in the desktop app.`; c.append(h('small', 'why', e.why)); }
    if (recent) c.dataset.recent = e.key;
    else Object.assign(c.dataset, e.data);
    c.onpointerdown = (ev) => ev.stopPropagation();
    c.onclick = (ev) => { ev.stopPropagation(); choose(e); };
    return c;
  };
  const choose = (e) => {
    if (e.recent !== false) remember(win, e.key);
    close();
    e.pick();
  };
  const light = () => {
    shown.forEach((x, i) => {
      x.el.classList.toggle('hi', i === hi);
      x.el.setAttribute('aria-selected', String(i === hi));
    });
    shown[hi]?.el.scrollIntoView?.({ block: 'nearest' });
  };
  function fill() {
    list.replaceChildren();
    shown = [];
    const q = input.value.trim();
    for (const b of rail.children) b.classList.toggle('on', !q && b.dataset.cat === (state.category || ''));
    const head = (text) => list.append(h('small', 'dev-note add-head', text));
    if (q) {
      // A search looks through every category.
      for (const e of filterEntries(entries, q)) { const el = button(e); list.append(el); shown.push({ e, el }); }
      if (!shown.length) list.append(h('small', 'dev-note add-none', 'Nothing matches'));
      hi = shown.length ? 0 : -1;
    } else {
      const only = state.category || '';
      if ((!only || only === 'Recent') && recentKeys.length) {
        head('Recent');
        for (const k of recentKeys) { const e = entries.find((x) => x.key === k); const el = button(e, true); list.append(el); shown.push({ e, el }); }
      }
      for (const c of cats) {
        if (only && only !== c) continue;
        head(c);
        for (const e of inCategory(entries, c)) { const el = button(e); list.append(el); shown.push({ e, el }); }
      }
      hi = -1;
    }
    light();
  }
  const cat = (label, key) => {
    const b = h('button', 'add-cat', label);
    b.dataset.cat = key;
    b.tabIndex = -1;
    b.onpointerdown = (ev) => ev.stopPropagation();
    b.onclick = (ev) => { ev.stopPropagation(); state.category = key; state.query = input.value = ''; fill(); list.scrollTop = 0; input.focus(); };
    rail.append(b);
  };
  cat('All', '');
  if (recentKeys.length) cat('Recent', 'Recent');
  for (const c of cats) cat(c, c);

  input.oninput = () => { state.query = input.value; fill(); list.scrollTop = 0; };
  input.onpointerdown = (ev) => ev.stopPropagation();
  input.onkeydown = (ev) => {
    // The page's shortcuts (Space plays, Delete removes) stay out while typing here.
    ev.stopPropagation();
    if (ev.key === 'Escape') { ev.preventDefault(); close(); anchor.focus?.(); return; }
    if (ev.key === 'Enter') {
      ev.preventDefault();
      const x = shown[hi >= 0 ? hi : 0];
      if (x) choose(x.e);
      return;
    }
    if (['ArrowDown', 'ArrowUp'].includes(ev.key) || (['Home', 'End'].includes(ev.key) && !input.value)) {
      ev.preventDefault();
      hi = moveIndex(hi, ev.key, shown.length);
      light();
    }
  };
  pop.onpointerdown = (ev) => ev.stopPropagation();
  pop.onkeydown = (ev) => ev.stopPropagation();
  pop.onclick = (ev) => ev.stopPropagation();
  fill();

  // Placed beside the "+" once it is in the page; kept there as the panel scrolls.
  const place = () => {
    if (!anchor.isConnected) return;
    const r = anchor.getBoundingClientRect();
    const w = Math.min(460, win.innerWidth - 16);
    const p = placePopover(r, w, 460, win.innerWidth, win.innerHeight);
    Object.assign(pop.style, { left: `${p.left}px`, top: `${p.top}px`, width: `${w}px`, maxHeight: `${p.maxHeight}px` });
  };
  const outside = (ev) => { if (!pop.contains(ev.target) && !anchor.contains(ev.target)) close(); };
  const onScroll = (ev) => { if (!pop.contains(ev.target)) place(); };
  const attach = () => {
    place();
    doc.addEventListener('pointerdown', outside, true);
    doc.addEventListener('scroll', onScroll, true);
    win.addEventListener('resize', place);
    input.focus({ preventScroll: true });
    const at = input.value.length;
    input.setSelectionRange?.(at, at);
  };
  const detach = () => {
    doc.removeEventListener('pointerdown', outside, true);
    doc.removeEventListener('scroll', onScroll, true);
    win.removeEventListener('resize', place);
  };
  return { element: pop, attach, detach };
}
