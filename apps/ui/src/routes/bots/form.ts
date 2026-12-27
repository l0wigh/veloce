// What the bot screens know about a bot, apart from how it looks.
import type { Appearance } from "../../lib/proto/Appearance";
import type { BotDetails } from "../../lib/proto/BotDetails";
import type { BotSpec } from "../../lib/proto/BotSpec";
import type { Effort } from "../../lib/proto/Effort";
import type { Profile } from "../../lib/proto/Profile";
import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
import { CONFLICT, RpcError } from "../../lib/rpc/client";

export const TOOLS = [
  "read", "glob", "grep", "write", "edit", "shell",
  "http_fetch", "ask", "subagent", "memory", "skills", "web_search",
] as const;
export type Tool = (typeof TOOLS)[number];

export const PROFILES: readonly Profile[] = ["strict", "auto", "smart", "yolo"];

/** The fields of the editor; numbers are kept as typed. */
export interface Form {
  name: string;
  provider: string;
  model: string;
  persona: string;
  /** What the bot is for, shown after its name; empty for none. */
  role: string;
  /** Voice of the bot during a call; empty for the general one. */
  voice: string;
  reasoning: Effort | undefined;
  tools: string[];
  /** The MCP servers of `config.toml` the bot may use. */
  mcp: string[];
  policy: Profile;
  canCreateBots: boolean;
  maxTokens: string;
  contextWindow: string;
  reflectEvery: string;
  lightModel: string;
  judgeModel: string;
  /** Drawn by the user; absent: the one the name gives. */
  appearance: Appearance | undefined;
}

/** A new bot, as `veloce bot new` makes it: every tool, the `smart` profile. */
export function blankSpec(): BotSpec {
  return {
    name: "",
    provider: "",
    model: "",
    persona: null,
    max_tokens: null,
    tools: [...TOOLS],
    policy: "smart",
    can_create_bots: false,
    parent: null,
    context_window: null,
    light_model: null,
    reflect_every: null,
    judge_model: null,
  };
}

const text = (n: number | null) => (n === null || n === undefined ? "" : String(n));

export function toForm(spec: BotSpec, persona = ""): Form {
  return {
    name: spec.name,
    provider: spec.provider,
    model: spec.model,
    persona,
    role: spec.role ?? "",
    voice: spec.voice ?? "",
    reasoning: spec.reasoning,
    tools: [...spec.tools],
    mcp: [...(spec.mcp ?? [])],
    policy: spec.policy,
    canCreateBots: spec.can_create_bots,
    maxTokens: text(spec.max_tokens),
    contextWindow: text(spec.context_window),
    reflectEvery: text(spec.reflect_every),
    lightModel: spec.light_model ?? "",
    judgeModel: spec.judge_model ?? "",
    appearance: spec.appearance ? { ...spec.appearance, grid: [...spec.appearance.grid] } : undefined,
  };
}

const number = (value: string) => (value.trim() === "" ? null : Number(value.trim()));

/** The definition to send: what the form does not show comes from `base`. */
export function toSpec(form: Form, base: BotSpec): BotSpec {
  // Not kept from `base`: a reset must reach the server.
  const { appearance: _, role: __, voice: ___, ...kept } = base;
  const role = form.role.trim();
  return {
    ...kept,
    ...(role ? { role } : {}),
    ...(form.voice ? { voice: form.voice } : {}),
    ...(form.appearance ? { appearance: form.appearance } : {}),
    name: form.name.trim(),
    provider: form.provider,
    model: form.model.trim(),
    reasoning: form.reasoning,
    tools: [...form.tools],
    // Not added to a bot that has none and wants none.
    ...(base.mcp !== undefined || form.mcp.length ? { mcp: [...form.mcp] } : {}),
    policy: form.policy,
    can_create_bots: form.canCreateBots,
    max_tokens: number(form.maxTokens),
    context_window: number(form.contextWindow),
    reflect_every: number(form.reflectEvery),
    light_model: form.lightModel.trim() || null,
    judge_model: form.judgeModel.trim() || null,
  };
}

/** The settings the server names when two windows changed the same ones. */
export const SETTINGS = [
  "model", "persona", "max_tokens", "policy", "can_create_bots",
  "reflect_every", "reasoning", "role", "voice", "appearance",
] as const;
export type Setting = (typeof SETTINGS)[number];

/** The settings in conflict, if that is why the server refused to save. */
export function conflicts(error: unknown): Setting[] | null {
  if (!(error instanceof RpcError) || error.code !== CONFLICT) return null;
  const { fields } = (error.data ?? {}) as { fields?: unknown };
  const named = Array.isArray(fields) ? SETTINGS.filter((s) => fields.includes(s)) : [];
  return named.length ? named : null;
}

/**
 * `read`, with these settings as they are `now`: sent as the base, it makes the
 * form win for them, and them alone. The rest is still compared with what was
 * read, so that a right removed elsewhere stays removed.
 */
export function rebase(read: BotDetails, now: BotDetails, settings: Setting[]): BotDetails {
  const base: BotDetails = { ...read, spec: { ...read.spec } };
  const take = <K extends keyof BotSpec>(key: K) => {
    base.spec[key] = now.spec[key];
  };
  for (const setting of settings) {
    if (setting === "model") {
      (["provider", "model", "light_model", "judge_model", "context_window"] as const).forEach(take);
    } else {
      take(setting);
      if (setting === "persona") base.persona_text = now.persona_text;
    }
  }
  return base;
}

/** Empty, or a whole number of at least `min` that the server can read. */
export function isCount(value: string, min = 1): boolean {
  const v = value.trim();
  return v === "" || (/^\d+$/.test(v) && Number(v) >= min && Number(v) <= 0xffff_ffff);
}

export type NameProblem = "empty" | "characters" | "reserved" | "taken";

export function nameProblem(name: string, taken: string[]): NameProblem | null {
  const n = name.trim();
  if (!n) return "empty";
  if (!/^[A-Za-z0-9_-]+$/.test(n)) return "characters";
  // `/bots/new` is the page of a new bot.
  if (n === "new") return "reserved";
  return taken.includes(n) ? "taken" : null;
}

export function needsKey(provider: ProviderInfo): boolean {
  return provider.key_env !== null && !provider.has_key;
}

/** The provider offered to a new bot: one that already works if there is one. */
export function defaultProvider(providers: ProviderInfo[]): string {
  const found =
    providers.find((p) => p.key_env !== null && p.has_key) ??
    providers.find((p) => p.name === "anthropic") ??
    providers[0];
  return found?.name ?? "";
}

const PROVIDER_NAMES: Record<string, string> = {
  anthropic: "Anthropic (Claude)",
  gemini: "Google Gemini",
  mistral: "Mistral (API)",
  "mistral-vibe": "Mistral (Vibe)",
  openai: "OpenAI",
  openrouter: "OpenRouter",
  opencode: "OpenCode Zen",
  "opencode-go": "OpenCode Go",
};

/** A well known name; `null` to let the screen word it, or show it as is. */
export function providerName(provider: string): string | null {
  return PROVIDER_NAMES[provider] ?? null;
}
