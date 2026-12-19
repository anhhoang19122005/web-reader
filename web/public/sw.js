const SHELL = 'gac-sach-shell-v2';
const CONTENT = 'gac-sach-content-v1';
const contentFor = (username) => username === 'reader' ? CONTENT : `${CONTENT}:${username}`;
let authChange = 0;
const savedShell = async () => (await caches.open(SHELL)).match('/offline');
const isContent = (path) => /^\/api\/books(?:\/[^/]+(?:\/chapters\/[^/]+|\/cover)?)?$/.test(path);
const trim = async (cache, limit) => { const keys = await cache.keys(); for (const key of keys.slice(0, Math.max(0, keys.length - limit))) await cache.delete(key); };
const warmShell = async (expected) => {
  const revision = authChange;
  const cache = await caches.open(SHELL);
  const response = await fetch('/offline', { cache: 'no-store' });
  if (!response.ok || response.redirected) throw new Error('Offline shell requires login');
  const username = response.headers.get('X-Reader-Account') || 'reader';
  if (expected && username !== expected) return;
  const saved = response.clone();
  const html = await response.text();
  const assets = [...new Set([...html.matchAll(/(?:src|href)="([^"<>]+)"/g)].map((m) => m[1].replaceAll('&amp;', '&')).filter((url) => url.startsWith('/_next/static/')))];
  await cache.addAll(assets);
  if (revision === authChange) await cache.put('/offline', saved);
};
self.addEventListener('install', (event) => event.waitUntil((async () => { await warmShell(); await self.skipWaiting(); })()));
self.addEventListener('activate', (event) => event.waitUntil((async () => {
  for (const name of await caches.keys()) if (name.startsWith('gac-sach-shell-') && name !== SHELL) await caches.delete(name);
  await self.clients.claim();
})()));
self.addEventListener('message', (event) => event.waitUntil((async () => {
  const data = event.data;
  if (data?.type === 'REFRESH_SHELL') { try { await warmShell(data.username); } catch { /* Keep the previous complete shell while offline. */ } return; }
  const shell = await savedShell();
  if (!shell) return;
  const name = contentFor(shell.headers.get('X-Reader-Account') || 'reader');
  if (data?.type === 'CLEAR_OFFLINE') { await caches.delete(name); return; }
  if (data?.type !== 'REMOVE_BOOK' || typeof data.bookId !== 'string') return;
  const cache = await caches.open(name);
  for (const request of await cache.keys()) {
    if (new URL(request.url).pathname.startsWith(`/api/books/${encodeURIComponent(data.bookId)}`)) await cache.delete(request);
  }
  await cache.delete('/api/books');
})()));
self.addEventListener('fetch', (event) => {
  const request = event.request;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (request.method === 'POST' && ['/account/signout', '/login/session'].includes(url.pathname)) {
    authChange++;
    event.waitUntil((async () => (await caches.open(SHELL)).delete('/offline'))());
    return;
  }
  if (request.method !== 'GET') return;
  if (request.mode === 'navigate') {
    if (url.pathname === '/login') return;
    event.respondWith(fetch(request).catch(async () => (await savedShell()) || Response.error()));
  } else if (url.pathname.startsWith('/_next/static/')) {
    event.respondWith((async () => {
      const cache = await caches.open(SHELL);
      const saved = await cache.match(request);
      if (saved) return saved;
      const response = await fetch(request);
      if (response.ok) await cache.put(request, response.clone());
      return response;
    })());
  } else if (isContent(url.pathname)) {
    event.respondWith((async () => {
      const shell = await savedShell();
      const active = shell && (shell.headers.get('X-Reader-Account') || 'reader');
      const client = request.headers.get('X-Reader-Client');
      const fallback = async () => active && (!client || client === active)
        && (await caches.open(contentFor(active))).match(request);
      try {
        const response = await fetch(request);
        if (response.ok) {
          const username = response.headers.get('X-Reader-Account') || 'reader';
          if (!client || client === username) {
            const cache = await caches.open(contentFor(username));
            await cache.delete(request); await cache.put(request, response.clone()); await trim(cache, 40);
          }
        }
        // Never bypass an authentication failure or a deleted-book response.
        if (response.status < 500) return response;
        return (await fallback()) || response;
      } catch { return (await fallback()) || Response.json({ message: 'Chương này chưa được lưu offline.' }, { status: 503 }); }
    })());
  }
});
