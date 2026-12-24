// Shared quota presentation rules. Missing and non-finite readings stay
// unavailable: they are never presented as a zero percent reading.

import type { Conversation } from "./proto/Conversation";
import type { QuotaStatus } from "./proto/QuotaStatus";

export type QuotaTone = "ok" | "warn" | "danger" | "unavailable";

export function finitePercent(value: number | null | undefined): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** Green below 70, amber from 70 to 89, red from 90, gray when unknown. */
export function quotaTone(value: number | null | undefined): QuotaTone {
  const used = finitePercent(value);
  if (used === null) return "unavailable";
  if (used >= 90) return "danger";
  if (used >= 70) return "warn";
  return "ok";
}

/** Filled cells, or null when there is no finite reading to display. */
export function quotaCells(value: number | null | undefined, cells = 20): number | null {
  const used = finitePercent(value);
  if (used === null || cells <= 0) return null;
  return Math.max(0, Math.min(cells, Math.ceil((used / 100) * cells)));
}

/** The provider that answers in a conversation: its own choice, else the bot's. */
export function conversationProvider(
  conversation: Pick<Conversation, "bot" | "provider" | "model">,
  botProviders: Record<string, string>,
): string | undefined {
  const { bot, provider, model } = conversation;
  return provider && model ? provider : botProviders[bot];
}

/** The most used window of a provider; null without a finite reading. */
export function highestUse(status: QuotaStatus): number | null {
  const values = status.windows
    .map((w) => finitePercent(w.used_percent))
    .filter((value): value is number => value !== null);
  return values.length ? Math.max(...values) : null;
}

/** The provider with the most used window; the first one if nothing is known. */
export function mostUsed(list: QuotaStatus[]): QuotaStatus | undefined {
  let best = list[0];
  for (const q of list) if ((highestUse(q) ?? -1) > (highestUse(best) ?? -1)) best = q;
  return best;
}
