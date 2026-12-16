// What the pairing screens decide, apart from how they look.
import { HttpError } from "../../lib/rpc/http";

/** The secret of a pairing link (`#c=…`), or `null`. */
export function secretOf(hash: string): string | null {
  return new URLSearchParams(hash.slice(1)).get("c") || null;
}

/** Reads the secret of the current address and removes it from the address bar. */
export function takeSecret(
  location: Pick<Location, "hash" | "pathname" | "search">,
  history: Pick<History, "replaceState" | "state">,
): string | null {
  const secret = secretOf(location.hash);
  if (secret) history.replaceState(history.state, "", location.pathname + location.search);
  return secret;
}

const isLink = (text: string) => text.includes("#");

/** `abcd2` becomes `ABCD-2` while typing. A pasted link is left as it is. */
export function formatCode(typed: string): string {
  if (isLink(typed)) return typed;
  const code = typed.replace(/[^a-z0-9]/gi, "").toUpperCase().slice(0, 8);
  return code.length > 4 ? `${code.slice(0, 4)}-${code.slice(4)}` : code;
}

/**
 * What to send for what was typed or pasted: a whole code or the secret of a
 * link. `null` when it is incomplete, so that it does not count as an attempt.
 */
export function secretFromInput(typed: string): string | null {
  const text = typed.trim();
  if (isLink(text)) return secretOf(text.slice(text.indexOf("#")));
  const code = formatCode(text);
  return code.length === 9 ? code : null;
}

export type PairFailure = "refused" | "too_many" | "offline" | "failed";

export function pairFailure(error: unknown): PairFailure {
  if (error instanceof HttpError) {
    if (error.status === 403) return "refused";
    if (error.status === 429) return "too_many";
    return "failed";
  }
  // `fetch` rejects with a TypeError when the server cannot be reached.
  return error instanceof TypeError ? "offline" : "failed";
}

/** How long a pairing lasts, in seconds (docs/PROTOCOL.md). */
export const PAIRING_SECONDS = 300;

/**
 * When a pairing just received expires, in ms of this device's clock. The clock
 * may be off from the server's: never trust more than the lifetime of a pairing.
 */
export function deadline(expiresAt: number, now: number): number {
  const left = expiresAt - now / 1000;
  return now + (left > 0 && left <= PAIRING_SECONDS ? left : PAIRING_SECONDS) * 1000;
}

/** `4:05` */
export function countdown(ms: number): string {
  const seconds = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** A link that only the computer running veloce can open. */
export function isLocalLink(url: string): boolean {
  try {
    return ["127.0.0.1", "localhost", "[::1]"].includes(new URL(url).hostname);
  } catch {
    return false;
  }
}

/** Where "Add to home screen" applies: a phone or tablet, not installed yet. */
export function installPlatform(
  userAgent: string,
  touchPoints: number,
  installed: boolean,
): "ios" | "android" | null {
  if (installed) return null;
  if (/android/i.test(userAgent)) return "android";
  // An iPad calls itself a Mac, but a Mac has no touch screen.
  if (/iphone|ipad|ipod/i.test(userAgent) || (/macintosh/i.test(userAgent) && touchPoints > 1)) {
    return "ios";
  }
  return null;
}
