// The tabs of the bot editor: which field is where, and which one to open on an error.
import { isCount, nameProblem, type Form, type NameProblem } from "./form";

export const TABS = ["identity", "ai", "rights", "caution"] as const;
export type TabId = (typeof TABS)[number];

/** Every field of the form has its tab: one added to `Form` does not compile without. */
export const TAB_OF: Record<keyof Form, TabId> = {
  name: "identity",
  role: "identity",
  voice: "identity",
  persona: "identity",
  appearance: "identity",
  provider: "ai",
  model: "ai",
  reasoning: "ai",
  tools: "rights",
  mcp: "rights",
  policy: "caution",
  canCreateBots: "caution",
  lightModel: "caution",
  judgeModel: "caution",
  maxTokens: "caution",
  contextWindow: "caution",
  reflectEvery: "caution",
};

export interface Problem {
  field: keyof Form;
  why: NameProblem | "number";
}

/**
 * What to correct, in the order of the tabs. What is only left empty is not
 * said before the first try to save.
 */
export function problems(
  form: Form,
  { editing, names, tried }: { editing: boolean; names: string[]; tried: boolean },
): Problem[] {
  const found: Problem[] = [];
  const name = editing ? null : nameProblem(form.name, names);
  if (name) found.push({ field: "name", why: name });
  if (!form.provider.trim()) found.push({ field: "provider", why: "empty" });
  if (!form.model.trim()) found.push({ field: "model", why: "empty" });
  if (!isCount(form.maxTokens)) found.push({ field: "maxTokens", why: "number" });
  if (!isCount(form.contextWindow)) found.push({ field: "contextWindow", why: "number" });
  if (!isCount(form.reflectEvery, 0)) found.push({ field: "reflectEvery", why: "number" });
  return tried ? found : found.filter((p) => p.why !== "empty");
}

/** How many problems each tab holds. */
export function countByTab(list: readonly Problem[]): Record<TabId, number> {
  const counts: Record<TabId, number> = { identity: 0, ai: 0, rights: 0, caution: 0 };
  for (const { field } of list) counts[TAB_OF[field]]++;
  return counts;
}

/** The tab to show: the one in view if it has a problem, else the first that has one. */
export function tabToFix(list: readonly Problem[], current: TabId): TabId {
  const counts = countByTab(list);
  return counts[current] ? current : (TABS.find((tab) => counts[tab]) ?? current);
}

/** Where a key leads from `current`, going round; `null`: not a key of the tabs. */
export function tabForKey(key: string, current: TabId): TabId | null {
  const at = TABS.indexOf(current);
  const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: TABS.length - 1 }[key];
  return to === undefined ? null : TABS[(to + TABS.length) % TABS.length];
}
