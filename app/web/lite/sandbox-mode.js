// Where plug-ins run on the desktop (M26), kept on this computer: in sandboxes (every plug-in,
// the default), in sandboxes except the plug-ins marked stable (those run in the app, where
// they cost nothing to reach), or all in the app. A plug-in's own "In app" (kept in the song)
// wins over all three. Marks are per plug-in (its class id, or its path), for every song.

const MODE = 'ripple-lite:sandbox'; // '1' (or unset): every plug-in; 'stable'; '0': none
const STABLE = 'ripple-lite:stable-plugins'; // JSON: the ids of the plug-ins marked stable

const store = () => (typeof localStorage === 'undefined' ? null : localStorage);

// 'all', 'stable' or 'off'.
export function sandboxMode() {
  const v = store()?.getItem(MODE);
  return v === '0' ? 'off' : v === 'stable' ? 'stable' : 'all';
}

export function setSandboxMode(mode) {
  store()?.setItem(MODE, mode === 'off' ? '0' : mode === 'stable' ? 'stable' : '1');
}

// Whether the engine runs plug-ins in sandboxes at all (the native `sandbox` message).
export const sandboxesOn = () => sandboxMode() !== 'off';

// A plug-in's id for its mark: its class id, or its path for a plug-in that has none.
export const plugId = (p) => p?.cid || p?.path || '';

function marks() {
  try { return new Set(JSON.parse(store()?.getItem(STABLE) || '[]')); } catch { return new Set(); }
}

export function isStable(p) { return marks().has(plugId(p)); }

export function setStable(p, on) {
  const m = marks();
  if (on) m.add(plugId(p)); else m.delete(plugId(p));
  store()?.setItem(STABLE, JSON.stringify([...m]));
}

// Whether `p` (a song's plug-in) runs in the app: its own "In app", or marked stable while
// that mode is on. (With sandboxes off, the engine runs every one in the app anyway.)
export function runsInApp(p) {
  return !!p?.inApp || (sandboxMode() === 'stable' && isStable(p));
}

// The late count a card shows from (M26): fewer is a sandbox starting, or a rare blip.
export const LATE_SHOWN = 16;

// What a plug-in's late card says: [late blocks, of all its blocks] → its text.
export function lateText(late, blocks) {
  const share = blocks > 0 ? (100 * late) / blocks : 0;
  const pct = share >= 10 ? Math.round(share) : share >= 0.1 ? share.toFixed(1) : '<0.1';
  return `Late ${late.toLocaleString('en')} times (${pct}% of blocks), filled in from its own sound.`;
}
