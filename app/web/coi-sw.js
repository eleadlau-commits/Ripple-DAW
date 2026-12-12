// Cross-origin isolation for hosts that can't set headers (GitHub Pages), so the page may share
// memory with the engine's worker threads (M23; lite/threads.js registers it). Every response to
// a page it controls gets Cross-Origin-Opener-Policy and Cross-Origin-Embedder-Policy (and its
// subresources Cross-Origin-Resource-Policy). A page opened by Flowstate (?from=...) is left
// alone: isolation would cut it off from its opener, which hands the song over.
// After coi-serviceworker by Guido Zuidhof (MIT licence, https://github.com/gzuidhof/coi-serviceworker).

self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));

self.addEventListener('fetch', (e) => {
  const r = e.request;
  if (r.cache === 'only-if-cached' && r.mode !== 'same-origin') return;
  if (r.mode === 'navigate' && new URL(r.url).searchParams.has('from')) return;
  e.respondWith(
    fetch(r).then((res) => {
      if (res.status === 0) return res; // opaque: as it is
      const headers = new Headers(res.headers);
      headers.set('Cross-Origin-Embedder-Policy', 'require-corp');
      headers.set('Cross-Origin-Opener-Policy', 'same-origin');
      headers.set('Cross-Origin-Resource-Policy', 'cross-origin');
      return new Response(res.body, { status: res.status, statusText: res.statusText, headers });
    }),
  );
});
