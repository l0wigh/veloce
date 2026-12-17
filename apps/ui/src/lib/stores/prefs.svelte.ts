// Choices made on this device, kept in the browser.
export type Theme = "nocturne" | "daylight" | "system";
export type Locale = "en" | "fr";

function read(name: string): string | null {
  try {
    return localStorage.getItem(`veloce.${name}`);
  } catch {
    return null;
  }
}

function write(name: string, value: string) {
  try {
    localStorage.setItem(`veloce.${name}`, value);
  } catch {
    // Private browsing: the choice lasts as long as the page.
  }
}

const browserLocale = (): Locale =>
  typeof navigator !== "undefined" && navigator.language.toLowerCase().startsWith("fr")
    ? "fr"
    : "en";

class Prefs {
  #locale = $state<Locale>((read("locale") as Locale) || browserLocale());
  #theme = $state<Theme>((read("theme") as Theme) || "nocturne");
  #pack = $state(read("avatar-pack") || "mochi");
  #sidebarOff = $state(read("sidebar-collapsed") === "1");
  #noMotion = $state(read("no-motion") === "1");

  get locale() {
    return this.#locale;
  }
  set locale(value: Locale) {
    write("locale", (this.#locale = value));
  }
  get theme() {
    return this.#theme;
  }
  set theme(value: Theme) {
    write("theme", (this.#theme = value));
  }
  /** "No animation": also applies on top of prefers-reduced-motion. */
  get noMotion() {
    return this.#noMotion;
  }
  set noMotion(value: boolean) {
    write("no-motion", (this.#noMotion = value) ? "1" : "0");
  }
  /** Wide screens: the sidebar folded to a narrow rail. */
  get sidebarCollapsed() {
    return this.#sidebarOff;
  }
  set sidebarCollapsed(value: boolean) {
    write("sidebar-collapsed", (this.#sidebarOff = value) ? "1" : "0");
  }
  get avatarPack() {
    return this.#pack;
  }
  set avatarPack(value: string) {
    write("avatar-pack", (this.#pack = value));
  }
}

export const prefs = new Prefs();
