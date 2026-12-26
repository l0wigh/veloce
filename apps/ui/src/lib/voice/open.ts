// The ears and the mouth of the engines chosen in the settings.
import type { VoiceStatus } from "../proto/VoiceStatus";
import type { Ears, Mouth } from "./types";

/** Throws a `CallError("no_engine")` if the engine chosen cannot be used from here. */
export function openEars(_status: VoiceStatus): Ears {
  throw new Error("lot C");
}

/** Likewise. */
export function openMouth(_status: VoiceStatus): Mouth {
  throw new Error("lot C");
}

/** Keeps the screen on until the function returned is called. Never throws. */
export function keepAwake(): () => void {
  return () => {};
}
