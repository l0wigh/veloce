// Under `require-trusted-types-for 'script'`, even the service worker's address
// must go through a policy.
interface TrustedTypesFactory {
  createPolicy(name: string, rules: { createScriptURL: (url: string) => string }): {
    createScriptURL(url: string): string;
  };
}

let registration: ServiceWorkerRegistration | null = null;
let reloading = false;

export function registerServiceWorker() {
  if (!("serviceWorker" in navigator)) return;
  // A new worker took over (`skipWaiting` + `clients.claim`): this page still
  // runs the old JS, so reload it once. Not on the very first install.
  const hadController = !!navigator.serviceWorker.controller;
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (!hadController || reloading) return;
    reloading = true;
    location.reload();
  });
  const trusted = (window as { trustedTypes?: TrustedTypesFactory }).trustedTypes;
  const policy = trusted?.createPolicy("veloce", {
    createScriptURL: (url) => {
      if (url !== "/sw.js") throw new TypeError("unexpected script");
      return url;
    },
  });
  const url = policy ? policy.createScriptURL("/sw.js") : "/sw.js";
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
