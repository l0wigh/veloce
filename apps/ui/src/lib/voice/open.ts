// The ears and the mouth of the engines chosen in the settings.
import type { VoicePackage } from "../proto/VoicePackage";
import type { VoiceSide } from "../proto/VoiceSide";
import type { VoiceStatus } from "../proto/VoiceStatus";
import { prefs } from "../stores/prefs.svelte";
import { speak, type Speaking, transcribe } from "./api";
import { BrowserEars, BrowserMouth, canListen, canSpeak } from "./browser";
import { ServerEars } from "./ears";
import { openMic } from "./mic";
import { ServerMouth } from "./mouth";
import { openPlayer } from "./player";
import { CallError, type Ears, type Mouth } from "./types";

/** As the browser wants it: `fr-FR`. */
function tag(side: VoiceSide): string {
  const language = side.language || prefs.locale;
  return language === "fr" ? "fr-FR" : language === "en" ? "en-US" : language;
}

/** One of these packages is enough. */
function installed(status: VoiceStatus, ...ids: VoicePackage[]) {
  if (!status.packages.some((p) => ids.includes(p.package) && p.install.state === "installed")) {
    throw new CallError("no_engine");
  }
}

/** Throws a `CallError("no_engine")` if the engine chosen cannot be used from here. */
export function openEars(status: VoiceStatus): Ears {
  if (status.input.engine === "browser") {
    if (!canListen()) throw new CallError("no_engine");
    return new BrowserEars(tag(status.input));
  }
  if (status.input.engine === "local") installed(status, "tinyasr", "whisper");
  const language = tag(status.input).split("-")[0];
  // Read at the start of each call: the settings apply from the next one.
  const threshold = prefs.voiceThreshold;
  const silence = prefs.voiceSilence;
  return new ServerEars(
    { open: openMic, transcribe: (wav, signal) => transcribe(wav, language, signal) },
    { threshold, silence },
  );
}

/** Likewise. `who`: only the engines of the server have the voices of the bots. */
export function openMouth(status: VoiceStatus, who: Speaking = {}): Mouth {
  if (status.output.engine === "browser") {
    if (!canSpeak()) throw new CallError("no_engine");
    return new BrowserMouth(tag(status.output), status.output.voice);
  }
  if (status.output.engine === "local") installed(status, "pocket", "pocket_english");
  return new ServerMouth({ player: openPlayer, speak: (text, signal) => speak(text, signal, who) });
}

/**
 * On a phone, leaving the application hides its page without closing it: tells
 * so, until the function returned is called. A tab hidden on a computer is often
 * a call that goes on beside other work.
 */
export function watchAway(fn: (away: boolean) => void): () => void {
  if (typeof document === "undefined" || typeof matchMedia !== "function") return () => {};
  if (!matchMedia("(pointer: coarse)").matches) return () => {};
  const changed = () => fn(document.visibilityState === "hidden");
  document.addEventListener("visibilitychange", changed);
  return () => document.removeEventListener("visibilitychange", changed);
}

/** Keeps the screen on until the function returned is called. Never throws. */
export function keepAwake(): () => void {
  if (typeof document === "undefined") return () => {};
  let done = false;
  let lock: WakeLockSentinel | undefined;
  const release = (held: WakeLockSentinel) => void held.release().catch(() => {});
  const take = async () => {
    try {
      const taken = await navigator.wakeLock?.request("screen");
      if (!taken) return;
      if (done) release(taken);
      else lock = taken;
    } catch {
      // Refused (battery, hidden page): the call goes on.
    }
  };
  // The system takes the lock back when the page is hidden.
  const visible = () => {
    if (document.visibilityState !== "hidden") void take();
  };
  document.addEventListener("visibilitychange", visible);
  void take();
  return () => {
    done = true;
    document.removeEventListener("visibilitychange", visible);
    if (lock) release(lock);
    lock = undefined;
  };
}
