// What the settings screens compute, apart from their markup.
import type { UsageKey } from "../../lib/rpc/methods";
import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
import type { Allowance } from "../../lib/proto/Allowance";
import type { ProviderState } from "../../lib/proto/ProviderState";

/** Offered in this order, the easiest to get started with first. */
export const KNOWN = [
  "anthropic",
  "claude-code",
  "openai",
  "gemini",
  "mistral",
  "mistral-vibe",
  "openrouter",
  "ollama",
  "opencode-go",
  "opencode",
] as const;
export type Known = (typeof KNOWN)[number];

const LABELS: Record<Known, string> = {
  anthropic: "Anthropic (Claude)",
  "claude-code": "Claude Code",
  openai: "OpenAI",
  gemini: "Google Gemini",
  mistral: "Mistral (API)",
  "mistral-vibe": "Mistral (Vibe)",
  openrouter: "OpenRouter",
  ollama: "Ollama",
  "opencode-go": "OpenCode Go",
  opencode: "OpenCode Zen",
};

/** As `veloce init` suggests them. */
const DEFAULT_MODELS: Record<Known, string> = {
  anthropic: "claude-sonnet-5-5",
  "claude-code": "claude-sonnet-5-5",
  openai: "gpt-6.1-sol",
  gemini: "",
  mistral: "mistral-small-latest",
  "mistral-vibe": "mistral-5-0-flash",
  openrouter: "anthropic/claude-sonnet-5.5",
  ollama: "qwen3",
  "opencode-go": "deepseek-v4.1-flash",
  opencode: "deepseek-v4.1-flash",
};

export const isKnown = (name: string): name is Known => (KNOWN as readonly string[]).includes(name);

export const label = (name: string) => (isKnown(name) ? LABELS[name] : name);

/** Without the trial provider; the known ones first. */
export function sortProviders(providers: ProviderInfo[]): ProviderInfo[] {
  const rank = (p: ProviderInfo) => (isKnown(p.name) ? KNOWN.indexOf(p.name) : KNOWN.length);
  return providers
    .filter((p) => p.kind !== "mock")
    .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
}

export type KeyState = "saved" | "missing" | "subscription" | "none";

/** Providers that run a program signed in with a subscription: no key. */
export const isSubscription = (kind: string) => kind === "claude-code" || kind === "mistral-vibe";

export function keyState(provider: ProviderInfo): KeyState {
  if (isSubscription(provider.kind)) return "subscription";
  if (!provider.key_env) return "none";
  return provider.has_key ? "saved" : "missing";
}

/** The model to preselect among those the provider lists. */
export function defaultModel(provider: string, models: string[]): string {
  const suggested = isKnown(provider) ? DEFAULT_MODELS[provider] : "";
  if (models.length === 0) return suggested;
  if (models.includes(suggested)) return suggested;
  // Ollama names its models with a tag: `qwen3:8b`.
  return models.find((m) => suggested && m.startsWith(`${suggested}:`)) ?? models[0];
}

/** Names of bots and providers: letters, digits, `-`, `_`. */
export function toName(text: string): string {
  return text
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .trim()
    .replace(/\s+/g, "-")
    .replace(/[^A-Za-z0-9_-]/g, "");
}

/** The variable that will hold the key of a custom provider. */
export function keyVariable(name: string): string {
  const base = name.toUpperCase().replace(/[^A-Z0-9]/g, "_");
  return `${/^[0-9]/.test(base) ? "_" : ""}${base}_API_KEY`;
}

export function money(usd: number, locale: string): string {
  return new Intl.NumberFormat(locale, {
    style: "currency",
    currency: "USD",
    currencyDisplay: "narrowSymbol",
    maximumFractionDigits: usd !== 0 && Math.abs(usd) < 1 ? 4 : 2,
  }).format(usd);
}

export function count(value: number, locale: string): string {
  return new Intl.NumberFormat(locale, { notation: "compact", maximumFractionDigits: 1 }).format(
    value,
  );
}

/** A limit as typed: `null` when left empty, `undefined` when it is no amount. */
export function parseAmount(text: string): number | null | undefined {
  const typed = text.trim().replace(",", ".");
  if (!typed) return null;
  if (!/^(\d+(\.\d*)?|\.\d+)(e-\d+)?$/i.test(typed)) return undefined;
  const value = Number(typed);
  return value <= 1e12 ? value : undefined;
}

/** The tool steps of a turn as typed; `undefined` outside 1 to 1000. */
export function parseSteps(text: string): number | undefined {
  const typed = text.trim();
  const value = /^\d+$/.test(typed) ? Number(typed) : 0;
  return value >= 1 && value <= 1000 ? value : undefined;
}

/** The color of the badge of a provider. */
export function stateTone(state: ProviderState): "ok" | "neutral" | "danger" {
  if (state === "connected") return "ok";
  return state === "not_connected" ? "neutral" : "danger";
}

/** The lines of an installation, the last ones only: the first lines scroll away. */
export function keepLines(lines: readonly string[], line: string, max = 200): string[] {
  return [...lines, line].slice(-max);
}

/**
 * What to warn about in a Vibe allowance: usage past 100 % is billed (pay-as-you-go),
 * or it is used up and Vibe pauses until the reset.
 */
export function allowanceNotice(a: Allowance): "billed" | "empty" | null {
  if (a.pay_as_you_go) return "billed";
  return a.used_percent >= 100 ? "empty" : null;
}

/** How the usage groups are labeled: bot and model together, or one key. */
export type UsageGroupBy = "bot_model" | UsageKey;

/** The name of a usage group; `none` for a key no call has (outside a room, …). */
export function usageGroupLabel(
  group: Partial<Record<UsageKey, string | number | null>>,
  by: UsageGroupBy,
  none: string,
): string {
  if (by === "bot_model") {
    return [group.bot, group.model]
      .filter((value) => value !== null && value !== undefined)
      .join(" ");
  }
  const value = group[by];
  return value === null || value === undefined ? none : String(value);
}

/** Room ceilings as typed: `null` when no row, `undefined` when a row is incomplete. */
export function parseRoomCaps(
  rows: { name: string; amount: string }[],
): Record<string, number> | null | undefined {
  if (rows.length === 0) return null;
  const caps: Record<string, number> = {};
  for (const row of rows) {
    const name = row.name.trim();
    const amount = parseAmount(row.amount);
    if (!name || amount === null || amount === undefined) return undefined;
    caps[name] = amount;
  }
  return caps;
}
