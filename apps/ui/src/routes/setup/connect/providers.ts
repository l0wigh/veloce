// How the providers are sorted and described, apart from the screens.
import type { LocalProvider } from "../../../lib/proto/LocalProvider";
import type { ProviderInfo } from "../../../lib/proto/ProviderInfo";
import type { ProviderStatus } from "../../../lib/proto/ProviderStatus";
import { isSubscription, label } from "../../settings/helpers";

/** Built-in providers offered up front to who has an API key, in this order. */
const KEYED = ["anthropic", "openai", "gemini", "openrouter"];
const OTHERS = ["mistral", "opencode-go", "opencode"];

/** Where the key of a built-in provider is created. */
const KEY_PAGES: Record<string, string> = {
  anthropic: "https://console.anthropic.com/settings/keys",
  openai: "https://platform.openai.com/api-keys",
  gemini: "https://aistudio.google.com/apikey",
  openrouter: "https://openrouter.ai/keys",
  mistral: "https://console.mistral.ai/api-keys",
  opencode: "https://opencode.ai/auth",
  "opencode-go": "https://opencode.ai/auth",
};

export const keyPage = (p: ProviderInfo) => (p.builtin ? KEY_PAGES[p.name] : undefined);

/** The name shown: the program of a subscription goes by the name of its maker. */
export function title(p: ProviderInfo): string {
  if (p.builtin && p.kind === "claude-code") return "Claude";
  if (p.builtin && p.kind === "mistral-vibe") return "Mistral";
  if (p.builtin && p.name === "anthropic") return "Anthropic";
  if (p.builtin && p.name === "mistral") return "Mistral API";
  return label(p.name);
}

export interface Families {
  subscription: ProviderInfo[];
  api: ProviderInfo[];
  local: ProviderInfo[];
  others: ProviderInfo[];
}

/** A built-in provider without key nor subscription only exists when it runs here. */
const localOnly = (p: ProviderInfo) => p.builtin && !p.key_env && !isSubscription(p.kind);

export function families(
  providers: ProviderInfo[],
  statuses: ProviderStatus[],
  local: LocalProvider[],
): Families {
  const found: Families = { subscription: [], api: [], local: [], others: [] };
  const rank = (order: string[], p: ProviderInfo) => {
    const i = order.indexOf(p.name);
    return i < 0 ? order.length : i;
  };
  for (const p of providers) {
    if (p.kind === "mock") continue;
    if (local.some((l) => l.provider === p.name && l.models.length)) found.local.push(p);
    else if (isSubscription(p.kind)) {
      const status = statuses.find((s) => s.name === p.name);
      const refused = status && !status.sign_in && status.state !== "connected";
      if (!(p.kind === "claude-code" && refused)) found.subscription.push(p);
    } else if (p.builtin && KEYED.includes(p.name)) found.api.push(p);
    else if (!localOnly(p)) found.others.push(p);
  }
  // Claude first.
  found.subscription.sort((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name));
  found.api.sort((a, b) => rank(KEYED, a) - rank(KEYED, b));
  found.others.sort((a, b) => rank(OTHERS, a) - rank(OTHERS, b) || a.name.localeCompare(b.name));
  return found;
}

export type State =
  | "connected"
  | "to_connect"
  | "program_missing"
  | "installing"
  | "broken"
  | "detected"
  | "no_key";

/** What is really known of a provider; `null` while the server has not said. */
export function stateOf(
  p: ProviderInfo,
  status: ProviderStatus | undefined,
  local: boolean,
): State | null {
  if (local) return "detected";
  if (status?.installing) return "installing";
  if (status?.state === "program_missing") return "program_missing";
  if (status?.state === "broken") return "broken";
  if (!isSubscription(p.kind)) {
    if (!p.key_env) return "no_key";
    return p.has_key ? "connected" : "to_connect";
  }
  if (!status) return null;
  return status.state === "connected" ? "connected" : "to_connect";
}

export type Cost = "subscription" | "usage" | "local" | "go" | "service";

export function costOf(p: ProviderInfo, local: boolean): Cost {
  if (local) return "local";
  if (isSubscription(p.kind)) return "subscription";
  if (p.builtin && p.name === "opencode-go") return "go";
  return p.builtin ? "usage" : "service";
}
