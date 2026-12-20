// Under `require-trusted-types-for 'script'`, even the service worker's address
// must go through a policy.
interface TrustedTypesFactory {
  createPolicy(name: string, rules: { createScriptURL: (url: string) => string }): {
    createScriptURL(url: string): string;
  };
}

let registration: ServiceWorkerRegistration | null = null;
let reloading = false;
/** A new worker that does not install must not keep the old page. */
const WORKER_TIMEOUT = 10_000;

let policy: ReturnType<TrustedTypesFactory["createPolicy"]> | undefined;

/**
 * Whether Veloce runs as an application on the home screen. Its links to a new
 * tab then open in the browser, which has not been paired.
 */
export function installed(): boolean {
  return (
    (navigator as { standalone?: boolean }).standalone === true ||
    (window.matchMedia?.("(display-mode: standalone)").matches ?? false)
  );
}

/** The address of one of our workers, as `register` accepts it. */
export function workerURL(path: "/sw.js" | "/push-sw.js"): string {
  // Created once: a second policy of the same name is refused.
  policy ??= (window as { trustedTypes?: TrustedTypesFactory }).trustedTypes?.createPolicy("veloce", {
    createScriptURL: (url) => {
      if (url !== "/sw.js" && url !== "/push-sw.js") throw new TypeError("unexpected script");
      return url;
    },
  });
  return (policy ? policy.createScriptURL(path) : path) as string;
}

function reload() {
  if (reloading) return;
  reloading = true;
  location.reload();
}

export function registerServiceWorker() {
  if (!("serviceWorker" in navigator)) return;
  // A new worker took over (`skipWaiting` + `clients.claim`): this page still
  // runs the old JS, so reload it once. Not on the very first install.
  const hadController = !!navigator.serviceWorker.controller;
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (hadController) reload();
  });
  const url = workerURL("/sw.js");
  // Without HTTPS (except on localhost) this fails: the page works without it.
  navigator.serviceWorker
    .register(url)
    .then((r) => {
      registration = r;
    })
    .catch(() => {});
}

/** Ask the browser to check `sw.js` now. Silent, no-op without a worker. */
export function checkForUpdate() {
  if (!("serviceWorker" in navigator)) return;
  const known = registration ?? navigator.serviceWorker.getRegistration?.();
  if (!known) return;
  Promise.resolve(known)
    .then((r) => r?.update())
    .catch(() => {});
}

/** The server changed version: load its interface, once. */
export function reloadForNewVersion() {
  const worker = registration;
  if (!worker || !navigator.serviceWorker.controller) return reload();
  // A new worker reloads the page as it takes over: reloading before would load
  // it twice.
  setTimeout(reload, WORKER_TIMEOUT);
  worker.update().then(() => {
    if (!worker.installing && !worker.waiting) reload();
  }, reload);
}
