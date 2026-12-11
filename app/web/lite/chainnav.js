// The device chain from the keyboard and the browser, as in Live: each device's ⇄ (hot-swap)
// opens the browser on its presets, where Enter loads one in its place; and with a device
// selected (clicked), ← and → move along the chain, Home and End to its ends. Works on the
// device panel's cards (devices.js) without changing how they are built.

const INSTRUMENT_CARDS = { synth: 'Synth', wavetable: 'Wavetable', sampler: 'Sampler', drums: 'Drum Rack', drift: 'Drift', fm: 'FM', analog: 'Analog', electric: 'Electric', drumSynth: 'Drum Synth', mallet: 'Mallet', granulator: 'Granulator', tension: 'Tension' };

// Which card ← or → (or Home, End) picks from `i` of `n` cards: an index, or -1 for none.
export function stepDevice(i, n, key) {
  if (n <= 0) return -1;
  if (key === 'Home') return 0;
  if (key === 'End') return n - 1;
  if (i < 0) return key === 'ArrowLeft' ? n - 1 : 0;
  if (key === 'ArrowLeft') return Math.max(0, i - 1);
  if (key === 'ArrowRight') return Math.min(n - 1, i + 1);
  return i;
}

export function createChainNav({ root, ui, lane, onSwap }) {
  const cards = () => [...root.querySelectorAll('.device[data-device]')].filter((el) => el.dataset.kind !== 'plugin');

  function swapButton(el, target) {
    const head = el.querySelector(':scope > .dev-head');
    if (!head || head.querySelector('.dev-swap')) return;
    const b = document.createElement('button');
    b.className = 'dev-btn dev-swap';
    b.textContent = '⇄';
    b.title = `Hot-Swap: browse ${target.inst ? 'instruments and presets' : 'presets and devices'} and load one in its place (Enter)`;
    b.onpointerdown = (e) => e.stopPropagation();
    b.onclick = (e) => { e.stopPropagation(); onSwap({ ...target(), at: b }); };
    const save = head.querySelector('.dev-save');
    if (save) save.before(b); else head.append(b);
  }

  // Gives every card that can be swapped its ⇄.
  function decorate() {
    for (const el of root.querySelectorAll('.device')) {
      if (el.dataset.device && el.dataset.kind && el.dataset.kind !== 'plugin') {
        const target = () => ({ lane: lane(), id: el.dataset.device, kind: el.dataset.kind, inst: false, name: el.querySelector('.dev-title')?.textContent || el.dataset.kind });
        target.inst = false;
        swapButton(el, target);
        continue;
      }
      const kind = Object.keys(INSTRUMENT_CARDS).find((k) => el.classList.contains(k));
      if (kind && !el.dataset.device) {
        const target = () => ({ lane: lane(), id: null, kind, inst: true, name: INSTRUMENT_CARDS[kind] });
        target.inst = true;
        swapButton(el, target);
      }
    }
    markHot();
  }
  let hot = null;
  function markHot() {
    for (const el of root.querySelectorAll('.device.hot')) el.classList.remove('hot');
    if (!hot || hot.lane !== lane()) return;
    const el = hot.inst ? root.querySelector(`.device.${hot.kind}:not([data-device])`) : root.querySelector(`.device[data-device="${CSS.escape(hot.id)}"]`);
    el?.classList.add('hot');
  }
  new MutationObserver(() => decorate()).observe(root, { childList: true, subtree: true });
  window.addEventListener('ripple:hotswap', (e) => { hot = e.detail; markHot(); });

  // ← → Home End with a device picked: true if it took the key.
  function key(e) {
    if (!ui.device || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return false;
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) return false;
    const list = cards();
    const i = list.findIndex((el) => el.dataset.device === ui.device.id);
    const j = stepDevice(i, list.length, e.key);
    if (j < 0) return false;
    pick(list[j]);
    return true;
  }
  function pick(el) {
    root.querySelectorAll('.device.picked').forEach((x) => x.classList.remove('picked'));
    el.classList.add('picked');
    ui.device = { lane: lane(), id: el.dataset.device };
    el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  decorate();
  return { key, decorate, pick: (id) => { const el = cards().find((c) => c.dataset.device === id); if (el) pick(el); return !!el; } };
}
