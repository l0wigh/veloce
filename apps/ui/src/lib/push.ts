// Web Push on this device: whether it can, turning it on and off, and what the
// page owes the notifications once they are on.
import { workerURL } from "./pwa";
import type { RpcClient } from "./rpc/client";

const SCOPE = "/push/";

export type Support = "ok" | "insecure" | "ios" | "unsupported" | "denied";

export function support(): Support {
  if (!window.isSecureContext) return "insecure";
  const apple =
    /iPad|iPhone|iPod/.test(navigator.userAgent) ||
    (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const installed =
    (navigator as { standalone?: boolean }).standalone === true ||
    window.matchMedia?.("(display-mode: standalone)").matches;
  // On an iPhone or iPad, only an application on the home screen has push.
  if (apple && !installed) return "ios";
  if (!("serviceWorker" in navigator) || !("PushManager" in window) || !("Notification" in window)) {
    return "unsupported";
  }
  return Notification.permission === "denied" ? "denied" : "ok";
}

async function registration(): Promise<ServiceWorkerRegistration | null> {
  const found = await navigator.serviceWorker.getRegistration(SCOPE);
  // Without its own, the application's worker answers: not ours.
  return found?.scope.endsWith(SCOPE) ? found : null;
}

/** The subscription of this browser, if any. */
export async function subscription(): Promise<PushSubscription | null> {
  return (await (await registration())?.pushManager.getSubscription()) ?? null;
}

function activated(r: ServiceWorkerRegistration): Promise<void> {
  const worker = r.installing ?? r.waiting;
  if (r.active || !worker) return Promise.resolve();
  return new Promise((resolve, reject) => {
    worker.addEventListener("statechange", () => {
      if (worker.state === "activated") resolve();
      else if (worker.state === "redundant") reject(new Error("service worker not installed"));
    });
  });
}

function bytes(base64url: string): Uint8Array<ArrayBuffer> {
  const text = atob(base64url.replace(/-/g, "+").replace(/_/g, "/"));
  return Uint8Array.from(text, (c) => c.charCodeAt(0));
}

/** To be called from a click. `false` if the user refused. */
export async function enable(client: RpcClient, key: string, lang: string): Promise<boolean> {
  // First, while the browser still sees the click.
  if ((await Notification.requestPermission()) !== "granted") return false;
  const r = await navigator.serviceWorker.register(workerURL("/push-sw.js"), { scope: SCOPE });
  await activated(r);
  // One made with another server key would be refused.
  await (await r.pushManager.getSubscription())?.unsubscribe();
  const made = await r.pushManager.subscribe({
    userVisibleOnly: true,
    applicationServerKey: bytes(key),
  });
  const { endpoint, keys } = made.toJSON();
  try {
    await client.call("push.subscribe", {
      endpoint: endpoint!,
      p256dh: keys!.p256dh,
      auth: keys!.auth,
      lang,
    });
  } catch (e) {
    await made.unsubscribe();
    throw e;
  }
  return true;
}

export async function disable(client: RpcClient) {
  await client.call("push.unsubscribe", {});
  await (await subscription())?.unsubscribe();
}

/** A window left longer than this no longer counts as looked at. */
const IDLE = 2 * 60 * 1000;

/** When the user last did something in this window, loading it included. */
function lastUse(): () => number {
  let used = Date.now();
  const note = () => {
    if (document.visibilityState === "visible") used = Date.now();
  };
  // Not `scroll`: a conversation scrolls by itself as an answer arrives.
  const events = ["pointerdown", "pointermove", "keydown", "wheel", "touchmove", "visibilitychange"];
  for (const name of events) document.addEventListener(name, note, { capture: true, passive: true });
  // Without capture: the window itself, not the focus of a field.
  window.addEventListener("focus", note, { passive: true });
  return () => used;
}

/** Tells the server what this window shows when it asks, and follows clicks. */
export function watchPush(client: RpcClient, path: () => string, open: (path: string) => void) {
  const used = lastUse();
  client.onNotification((n) => {
    if (n.method !== "presence_asked") return;
    // Asked at each event: a hidden or suspended page stays silent.
    if (document.visibilityState !== "visible" || path() !== `/c/${n.params.conversation}`) return;
    // A screen left on must not keep the phone silent.
    if (Date.now() - used() >= IDLE) return;
    client.call("push.seen", { ask: n.params.ask }).catch(() => {});
  });
  if (typeof navigator === "undefined" || !navigator.serviceWorker) return;
  navigator.serviceWorker.addEventListener("message", (event) => {
    const { type, path: to } = event.data ?? {};
    if (type === "veloce-open" && /^\/(c\/\d+)?$/.test(to)) open(to);
  });
  navigator.serviceWorker.startMessages?.();
}
