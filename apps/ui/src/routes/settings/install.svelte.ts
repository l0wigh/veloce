// The browser offers to install only once, often before the settings are open:
// this module is loaded with the routes and keeps the offer.
interface InstallPrompt extends Event {
  prompt(): Promise<unknown>;
}

class Install {
  offer = $state.raw<InstallPrompt | null>(null);
  done = $state(false);

  constructor() {
    if (typeof window === "undefined") return;
    this.done = window.matchMedia?.("(display-mode: standalone)").matches ?? false;
    window.addEventListener("beforeinstallprompt", (e) => {
      e.preventDefault();
      this.offer = e as InstallPrompt;
    });
    window.addEventListener("appinstalled", () => {
      this.offer = null;
      this.done = true;
    });
  }

  async prompt() {
    const offer = this.offer;
    // An offer can only be used once.
    this.offer = null;
    await offer?.prompt();
  }
}

export const install = new Install();
