// Under `require-trusted-types-for 'script'`, even the service worker's address
// must go through a policy.
interface TrustedTypesFactory {
  createPolicy(name: string, rules: { createScriptURL: (url: string) => string }): {
    createScriptURL(url: string): string;
  };
}

export function registerServiceWorker() {
  if (!("serviceWorker" in navigator)) return;
  const trusted = (window as { trustedTypes?: TrustedTypesFactory }).trustedTypes;
  const policy = trusted?.createPolicy("veloce", {
    createScriptURL: (url) => {
      if (url !== "/sw.js") throw new TypeError("unexpected script");
      return url;
    },
  });
  const url = policy ? policy.createScriptURL("/sw.js") : "/sw.js";
  // Without HTTPS (except on localhost) this fails: the page works without it.
  navigator.serviceWorker.register(url).catch(() => {});
}
