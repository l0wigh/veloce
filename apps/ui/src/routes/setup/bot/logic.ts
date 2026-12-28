// What the first-bot screen decides, apart from its markup.
import type { Appearance } from "../../../lib/proto/Appearance";
import type { BotDetails } from "../../../lib/proto/BotDetails";
import type { BotSpec } from "../../../lib/proto/BotSpec";
import type { Profile } from "../../../lib/proto/Profile";
import type { Locale } from "../../../lib/stores/prefs.svelte";
import { blankSpec } from "../../bots/form";
import { defaultModel } from "../../settings/helpers";
import type { Draft, Saved } from "../flow.svelte";
import { PERSONALITIES, PROFILE_IDS, type ProfileId } from "./profiles";

/** `wanted`, or the first of `wanted-2`, `wanted-3`… no bot has. */
export function freeName(wanted: string, taken: string[]): string {
  let name = wanted;
  for (let n = 2; taken.includes(name); n++) name = `${wanted}-${n}`;
  return name;
}

/** The ready-made personality shown; `""`: the text is the person's own. */
export function shownProfile(draft: Partial<Draft>): ProfileId | "" {
  const id = draft.profile ?? (draft.persona === undefined ? "general" : "");
  return PROFILE_IDS.find((known) => known === id) ?? "";
}

export function shownPersona(draft: Partial<Draft>, locale: Locale): string {
  const profile = shownProfile(draft);
  return profile ? PERSONALITIES[locale][profile].text : (draft.persona ?? "");
}

/** Picking a personality would lose a text written by hand. */
export function overwrites(draft: Partial<Draft>): boolean {
  return !shownProfile(draft) && !!draft.persona?.trim();
}

/** The model that will be used. `typing`: the person writes its name. */
export function chosenModel(
  provider: string,
  draft: string | undefined,
  models: string[],
  typing: boolean,
): string {
  if (typing) return draft ?? "";
  if (draft && (models.length === 0 || models.includes(draft))) return draft;
  return defaultModel(provider, models);
}

/** The bot of an earlier try exists, but its conversation never did. */
export function isPending(saved: Saved, names: string[]): boolean {
  return saved.bot !== "" && saved.conversation === null && names.includes(saved.bot);
}

export function firstBot(of: {
  name: string;
  provider: string;
  model: string;
  policy: Profile;
  appearance: Appearance | undefined;
  persona: string;
}): BotSpec {
  return {
    ...blankSpec(),
    name: of.name,
    provider: of.provider,
    model: of.model.trim(),
    policy: of.policy,
    persona: of.persona ? of.name : null,
    ...(of.appearance ? { appearance: of.appearance } : {}),
  };
}

export interface Creation {
  get(bot: string): Promise<BotDetails>;
  create(spec: BotSpec, persona: string | undefined): Promise<unknown>;
  update(spec: BotSpec, persona: string | undefined, base: BotDetails): Promise<unknown>;
  conversation(bot: string): Promise<{ id: number }>;
  /** The bot exists: a later try must not create it again. */
  created(bot: string): void;
  /** Still on the screen that asked. */
  alive(): boolean;
}

/** The bot, then its first conversation. `null`: the person left meanwhile. */
export async function createFirst(
  server: Creation,
  spec: BotSpec,
  persona: string,
  pending: boolean,
): Promise<number | null> {
  const text = persona || undefined;
  if (pending) {
    // What was changed since the first try still counts.
    const base = await server.get(spec.name);
    await server.update(spec, text, base);
  } else {
    await server.create(spec, text);
    server.created(spec.name);
  }
  if (!server.alive()) return null;
  const { id } = await server.conversation(spec.name);
  return server.alive() ? id : null;
}

export interface Change {
  get(bot: string): Promise<BotDetails>;
  update(spec: BotSpec, persona: undefined, base: BotDetails): Promise<unknown>;
  /** The conversation runs on a model of its own. */
  hasOwnModel(conversation: number): Promise<boolean>;
  useBotModel(conversation: number): Promise<void>;
}

/** Another AI for a bot that exists; nothing is created. */
export async function changeAi(
  server: Change,
  bot: string,
  conversation: number | null,
  provider: string,
  model: string,
) {
  const base = await server.get(bot);
  const spec: BotSpec = { ...base.spec, provider, model: model.trim() };
  // The other models of a bot are those of its provider.
  if (provider !== base.spec.provider) {
    spec.light_model = null;
    spec.judge_model = null;
  }
  await server.update(spec, undefined, base);
  if (conversation !== null && (await server.hasOwnModel(conversation))) {
    await server.useBotModel(conversation);
  }
}
