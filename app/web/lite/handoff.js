// Songs handed over from Flowstate. Flowstate opens Lite with ?from=flowstate; Lite tells its
// opener it is ready, and the opener answers with the song as .briktion text.
//   Lite -> Flowstate  { type: 'ripple-lite:ready' }
//   Flowstate -> Lite  { type: 'ripple-lite:song', text, name }
// Only the window that opened Lite, on Flowstate's site or this machine, may hand a song over.

export const READY = 'ripple-lite:ready';
export const SONG = 'ripple-lite:song';

const SITES = new Set(['https://eleadlau-commits.github.io']);

export function trusted(origin, own) {
  if (origin === own || SITES.has(origin)) return true;
  try {
    const { protocol, hostname } = new URL(origin);
    return protocol === 'http:' && (hostname === 'localhost' || hostname === '127.0.0.1');
  } catch {
    return false;
  }
}

export function songOf(data) {
  if (!data || data.type !== SONG || typeof data.text !== 'string') return null;
  return { text: data.text, name: typeof data.name === 'string' ? data.name : '' };
}

// Calls open({ text, name }) once, when the opener hands a song over.
export function listen(win, open) {
  if (!new URLSearchParams(win.location.search).has('from') || !win.opener) return false;
  const onMessage = (e) => {
    if (e.source !== win.opener || !trusted(e.origin, win.location.origin)) return;
    const song = songOf(e.data);
    if (!song) return;
    win.removeEventListener('message', onMessage);
    open(song);
  };
  win.addEventListener('message', onMessage);
  win.opener.postMessage({ type: READY }, '*');
  return true;
}
