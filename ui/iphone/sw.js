// Hält nur die leere Oberfläche bereit, damit Scannen auch geht, wenn der Mac schläft. Dokumente speichert das iPhone nie.
const SHELL = 'oberflaeche-1';
const FILES = ['/', '/iphone/style.css', '/iphone/app.js', '/iphone/scanner.js', '/iphone/scan.js', '/iphone/worker.js', '/iphone/net.js', '/iphone/icon.png', '/js/dom.js', '/vendor/codicon.css', '/vendor/codicon.ttf'];
addEventListener('install', (event) => event.waitUntil(caches.open(SHELL).then((cache) => cache.addAll(FILES)).then(() => skipWaiting())));
addEventListener('activate', (event) => event.waitUntil(caches.keys().then((keys) => Promise.all(keys.filter((key) => key !== SHELL).map((key) => caches.delete(key)))).then(() => clients.claim())));
addEventListener('fetch', (event) => {
  const url = new URL(event.request.url);
  if (event.request.method !== 'GET' || url.origin !== location.origin || !FILES.includes(url.pathname)) return;
  // Der Mac hat immer die aktuelle Fassung. Nur wenn er nicht antwortet, gilt die gespeicherte.
  event.respondWith((async () => {
    const cache = await caches.open(SHELL);
    try {
      const fresh = await fetch(event.request, { signal: AbortSignal.timeout(2500) });
      if (fresh.ok) { await cache.put(url.pathname, fresh.clone()); return fresh; }
    } catch { /* Mac nicht erreichbar */ }
    return (await cache.match(url.pathname)) || Response.error();
  })());
});
