// Notifications only: this worker handles no request and keeps no cache. Its
// scope (/push/) holds no page, so it controls none; the application's own
// worker is sw.js.

self.addEventListener("install", () => self.skipWaiting());

/** A conversation number, or null: nothing else of a message is ever followed. */
const conversation = (value) => (Number.isSafeInteger(value) && value > 0 ? value : null);

self.addEventListener("push", (event) => {
  let data = {};
  try {
    data = event.data.json() ?? {};
  } catch {
    // A browser wants a notification for every push, even an unreadable one.
  }
  const id = conversation(data.conversation);
  event.waitUntil(
    self.registration.showNotification(String(data.title || "Veloce"), {
      body: String(data.body || ""),
      icon: "/icons/icon-192.png",
      // One per conversation, the next one replacing it.
      tag: id ? `veloce-${id}` : "veloce",
      renotify: true,
      data: { conversation: id },
    }),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const id = conversation(event.notification.data?.conversation);
  const path = id ? `/c/${id}` : "/";
  event.waitUntil(open(path));
});

async function open(path) {
  const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const shown = windows.find((w) => new URL(w.url).pathname === path) ?? windows[0];
  if (!shown) return self.clients.openWindow(path);
  try {
    await shown.focus();
  } catch {
    return self.clients.openWindow(path);
  }
  // The page goes there itself: this worker does not control it.
  shown.postMessage({ type: "veloce-open", path });
}
