// Choices made on this device, kept in the browser.
export type Theme = "nocturne" | "daylight" | "system";
export type Locale = "en" | "fr";

/** The microphone settings of this device. */
export const VOICE_THRESHOLD = { min: 0.005, max: 0.1, fallback: 0.012 } as const;
export const VOICE_SILENCE = { min: 500, max: 3000, fallback: 700 } as const;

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

/** A stored number, or the default when missing or unreadable, kept in its bounds. */
function bounded(raw: string | null, bounds: { min: number; max: number; fallback: number }): number {
  if (raw === null || raw.trim() === "") return bounds.fallback;
  const value = Number(raw);
  if (!Number.isFinite(value)) return bounds.fallback;
  return Math.min(bounds.max, Math.max(bounds.min, value));
}

const browserLocale = (): Locale =>
  typeof navigator !== "undefined" && navigator.language.toLowerCase().startsWith("fr")
    ? "fr"
    : "en";

export class Prefs {
  #locale = $state<Locale>((read("locale") as Locale) || browserLocale());
  #theme = $state<Theme>((read("theme") as Theme) || "nocturne");
  #sidebarOff = $state(read("sidebar-collapsed") === "1");
  #noMotion = $state(read("no-motion") === "1");
  #voiceThreshold = $state(bounded(read("voice-threshold"), VOICE_THRESHOLD));
  #voiceSilence = $state(bounded(read("voice-silence"), VOICE_SILENCE));
  #voicePtt = $state(read("voice-ptt") === "1");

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
  /** Minimum loudness that counts as a voice. */
  get voiceThreshold() {
    return this.#voiceThreshold;
  }
  set voiceThreshold(value: number) {
    this.#voiceThreshold = bounded(String(value), VOICE_THRESHOLD);
    write("voice-threshold", String(this.#voiceThreshold));
  }
  /** Silence before a sentence is sent, in ms. */
  get voiceSilence() {
    return this.#voiceSilence;
  }
  set voiceSilence(value: number) {
    this.#voiceSilence = bounded(String(value), VOICE_SILENCE);
    write("voice-silence", String(this.#voiceSilence));
  }
  /** "Hold to talk" rather than automatic listening. */
  get voicePtt() {
    return this.#voicePtt;
  }
  set voicePtt(value: boolean) {
    write("voice-ptt", (this.#voicePtt = value) ? "1" : "0");
  }
}

export const prefs = new Prefs();
