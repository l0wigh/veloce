// Caches the application's own files only, so that it opens at once. Nothing
// from /api, /ws or /health ever goes into the cache. The build fills in the
// two constants below (see vite.config.ts).
const VERSION = "__VERSION__";
const FILES = __PRECACHE__;
const CACHE = `veloce-${VERSION}`;

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(CACHE)
      .then((cache) => cache.addAll(FILES))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin) return;
  if (request.mode === "navigate") {
    if (/^\/(api|ws|health)(\/|$)/.test(url.pathname)) return;
    // The server first, so that an update shows at once.
    event.respondWith(fetch(request).catch(() => caches.match("/index.html")));
  } else if (FILES.includes(url.pathname)) {
    event.respondWith(caches.match(url.pathname).then((hit) => hit ?? fetch(request)));
  }
});
