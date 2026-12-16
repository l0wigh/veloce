// The order in which the waiting requests are shown.
import type { Turn } from "../../lib/stores/transcript";

interface Waiting {
  conversation: number;
  callId: string;
  expiresAt?: number;
}

export const keyOf = (p: Waiting) => `${p.conversation}/${p.callId}`;

/**
 * The one shown stays as long as it waits, so that nothing changes under the
 * user's finger; else the one that expires first.
 */
export function pick<T extends Waiting>(pending: T[], current?: string): T | undefined {
  const same = pending.find((p) => keyOf(p) === current);
  if (same) return same;
  return [...pending].sort((a, b) => (a.expiresAt ?? Infinity) - (b.expiresAt ?? Infinity))[0];
}

/** `m:ss` before `expiresAt` (Unix seconds); `0:00` once past. */
export function remaining(expiresAt: number, now: number): string {
  const left = Math.max(0, Math.ceil(expiresAt - now / 1000));
  return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
}

/** What the automatic checker said of a call, consulted bots included. */
export function judgeOf(turns: Turn[], callId: string): string | undefined {
  for (const turn of turns) {
    for (const block of turn.blocks) {
      if (block.kind === "tool" && block.callId === callId && block.judged) {
        return block.judged.reason;
      }
      const child =
        block.kind === "delegated" ? block.turn : block.kind === "tool" ? block.delegated : null;
      const found = child && judgeOf([child], callId);
      if (found) return found;
    }
  }
}
