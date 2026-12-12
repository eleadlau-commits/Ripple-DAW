// Swap to similar (Live 12's): ‹ › on the Sampler, the Drum Sampler and each Drum Rack pad load
// the sample before or after in the list of sounds most like the one the swapping began from
// (similar.js, over every sound the browser has analysed: the factory's, the packs', the User
// Library's, your Places'). Each swap is one undo step; after an undo the next › goes on from
// the sample now loaded, so ‹ › and Ctrl+Z walk the same list.
//
// The rules are plain (createSwaps, swapOrder) and tested: node --test app/web/lite/swap.test.mjs.
// swapButtons() is the card's ‹ ›; browser.js answers its event (SWAP_EVENT) and loads the
// sample through the card's own `take`.

export const SWAP_EVENT = 'ripple:swap-similar';

// Two sounds closer than this (cosine) are the same sound (one file under two names, a factory
// sound and the copy the song keeps): never a step.
export const SAME = 0.9995;

// The keys of `index` (similar.js createIndex) nearest to vector `vec`, best first, without the
// sound itself (`self`, and whatever is the same sound) and only those `keep(key)` takes.
export function swapOrder(index, vec, { self = null, keep = null, k = 200 } = {}) {
  if (!index?.size || !vec) return [];
  return index.nearest(vec, Math.min(index.size, k + 4), keep)
    .filter((r) => r.key !== self && r.score < SAME)
    .slice(0, k)
    .map((r) => r.key);
}

// Where each target's swapping stands: target key (a card's sample: the Sampler on a track, a
// pad) → { origin, name, at: Map media → step }. Step -1 is the sound swapping began from; 0 the
// nearest, 1 the next, and so on.
export function createSwaps() {
  const sessions = new Map();
  return {
    // The step the sample `media` loaded at `key` is at: a new swapping (from it) when it isn't
    // one this swapping loaded (another sample was dropped there, say).
    at(key, media, name = null) {
      let s = sessions.get(key);
      if (!s || !s.at.has(media)) {
        s = { origin: media, name, at: new Map([[media, -1]]) };
        sessions.set(key, s);
      }
      return s.at.get(media);
    },
    origin: (key) => sessions.get(key)?.origin ?? null,
    originName: (key) => sessions.get(key)?.name ?? null,
    // The step ‹ (dir -1) or › (dir 1) goes to from `at`, with `count` neighbours known; null
    // at either end (‹ on the sound it began from, › past the last).
    step(at, dir, count) {
      const n = at + Math.sign(dir);
      return n < -1 || n >= count ? null : n;
    },
    // `media` is now loaded at `key` as step `n`.
    loaded(key, media, n) { sessions.get(key)?.at.set(media, n); },
    end(key) { sessions.delete(key); },
  };
}

// The card's ‹ ›: `target` { key, media, name } says what is loaded where, `take(m)` loads a
// sample there (m: { media, name }) as one undo step.
export function swapButtons(target, take) {
  const box = document.createElement('span');
  box.className = 'swap-sim';
  const send = (dir) => (e) => {
    e.stopPropagation();
    window.dispatchEvent(new CustomEvent(SWAP_EVENT, { detail: { ...target, dir, take } }));
  };
  for (const [dir, text, title] of [[-1, '‹', 'Swap to the previous similar sample'], [1, '›', 'Swap to the next similar sample (Live 12\'s Similar Sample Swap)']]) {
    const b = document.createElement('button');
    b.className = `dev-btn swap-${dir < 0 ? 'prev' : 'next'}`;
    b.textContent = text;
    b.title = target.media ? title : 'Load a sample first: then ‹ › swap it for the ones most like it';
    b.disabled = !target.media;
    b.onpointerdown = (e) => e.stopPropagation();
    b.onclick = send(dir);
    box.append(b);
  }
  return box;
}
