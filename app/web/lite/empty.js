// Empty states: what to do on an empty Arrangement, Session, browser list or device chain. Each
// is a quiet note laid over its view (it lets the pointer through but for its buttons), shown
// while the view is empty and gone once it isn't. The views draw themselves; this only watches
// them (the song's changes, and the panels' own re-renders).

import * as L from '../../../core/lite.js';

// Which of the four views are empty, from what they hold (tested in firstrun.test.mjs).
// { clips, slots, chainDevices (null: no chain shown), rows (null: no browser), query, collection }
export function emptyViews({ clips = 0, slots = 0, chainDevices = null, rows = null, query = '', collection = false }) {
  return {
    arrangement: clips === 0,
    session: slots === 0,
    chain: chainDevices === 0,
    browser: rows === 0 ? (query.trim() ? 'search' : collection ? 'collection' : 'list') : null,
  };
}

// The words, by view.
export const WORDS = {
  arrangement: {
    title: 'An empty song',
    lines: ['Drag a sound from the Browser onto a track.', 'Double-click an instrument track for a MIDI clip.', 'Or drop audio files here.'],
  },
  session: {
    title: 'No clips yet',
    lines: ['Drag clips here from the Browser or the Arrangement.', 'Double-click a slot on an instrument track for a MIDI clip.', 'Arm a track and press Session Record to record into a slot.'],
  },
  chain: { title: 'No devices', lines: ['Drag an instrument or effect here from the Browser, or press +.'] },
  browser: {
    search: (q) => ({ title: `Nothing matches “${q.trim()}”`, lines: ['Try fewer letters, or another category.'] }),
    collection: () => ({ title: 'Nothing here yet', lines: ['Select a row and press 1 to 7 to add it to a collection.'] }),
    list: () => ({ title: 'Nothing here yet', lines: [] }),
  },
};

const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};

function note(view, { title, lines }, actions = []) {
  const n = el('div', `empty-state empty-${view}`);
  n.dataset.empty = view;
  n.append(el('b', '', title));
  for (const l of lines) n.append(el('span', '', l));
  if (actions.length) {
    const row = el('div', 'empty-actions');
    for (const [text, fn] of actions) { const b = el('button', 'ghost small', text); b.type = 'button'; b.onclick = fn; row.append(b); }
    n.append(row);
  }
  return n;
}

// { song, commands } and the views' elements: stage, session, devices, browser.
export function createEmptyStates({ song, commands, stage, session, devices, browser }) {
  let asked = false;
  const later = () => { if (asked) return; asked = true; requestAnimationFrame(() => { asked = false; update(); }); };

  // The chain shown in the device panel: its own devices (a track's, a return's or the
  // master's), but not the Plug-ins and Sends cards that every track shows.
  const chainCount = () => {
    const add = devices && [...devices.children].find((c) => c.classList.contains('add-device'));
    if (!add) return null;
    return [...devices.children].filter((c) => c.classList.contains('device') && !c.classList.contains('plugins') && !c.classList.contains('sends')).length;
  };
  const browserRows = () => {
    const list = browser?.querySelector('.br-list');
    if (!list || browser.hidden) return null;
    return list.querySelectorAll('.br-row:not([hidden])').length;
  };

  function put(container, view, words, before = null, actions = []) {
    const had = container && [...container.children].find((c) => c.dataset?.empty === view);
    if (!words) { had?.remove(); return; }
    const key = JSON.stringify(words);
    if (had?.dataset.key === key && (!before || had.nextSibling === before)) return;
    had?.remove();
    const n = note(view, words, actions);
    n.dataset.key = key;
    if (before) container.insertBefore(n, before); else container.append(n);
  }

  function update() {
    if (!song.room) return;
    const sessionSlots = Object.values(L.sessionOf(song.room).slots).reduce((n, row) => n + Object.keys(row).length, 0);
    const query = browser?.querySelector('.br-search')?.value || '';
    const collection = !!browser?.querySelector('.br-cat.br-col.on');
    const e = emptyViews({ clips: song.clips().length, slots: sessionSlots, chainDevices: chainCount(), rows: browserRows(), query, collection });
    // Not over an arrangement squeezed under the Session View: there's no room for words.
    put(stage, 'arrangement', e.arrangement && stage.clientHeight >= 240 ? WORDS.arrangement : null, null, [
      ['Open the Browser', () => commands.run('browser')],
      ['Open a song', () => commands.run('open')],
    ]);
    put(session, 'session', e.session && !session.hidden ? WORDS.session : null);
    const add = devices && [...devices.children].find((c) => c.classList.contains('add-device'));
    put(devices, 'chain', e.chain ? WORDS.chain : null, add);
    const list = browser?.querySelector('.br-list');
    put(list, 'browser', e.browser ? WORDS.browser[e.browser](query) : null);
  }

  song.onChange(later);
  const watch = (node, opts) => node && new MutationObserver((records) => {
    // Its own notes coming and going don't count.
    if (records.every((r) => r.type === 'childList' && [...r.addedNodes, ...r.removedNodes].every((n) => n.dataset?.empty))) return;
    later();
  }).observe(node, opts);
  watch(devices, { childList: true });
  watch(session, { childList: true, attributes: true, attributeFilter: ['hidden'] });
  watch(browser, { childList: true, subtree: true, attributes: true, attributeFilter: ['hidden', 'class'] });
  browser?.addEventListener('input', later);
  window.addEventListener('resize', later);
  later();
  return { update };
}
