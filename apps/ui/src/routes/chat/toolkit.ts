// The look of each tool in the thread: its family (a colour), its pixel icon,
// and whether a call that went through is worth a small celebration live.
import type { PixelIconName } from "../../lib/ui/PixelIcon.svelte";

export type Family = "files" | "exec" | "web" | "memory" | "skill" | "collab" | "bots" | "other";
/** `danger`: forgetting, deleting (coral, never celebrated). `quiet`: `pass`, faded. */
export type Variant = "normal" | "danger" | "quiet";

export interface ToolLook {
  family: Family;
  variant: Variant;
  icon: PixelIconName;
  /** Played once, live only, when the call went through. */
  celebrate: boolean;
}

const look = (family: Family, icon: PixelIconName, variant: Variant = "normal", celebrate = false): ToolLook => ({
  family,
  variant,
  icon,
  celebrate,
});

const LOOKS: Record<string, ToolLook> = {
  read: look("files", "tool-read"),
  write: look("files", "tool-write"),
  edit: look("files", "tool-edit"),
  glob: look("files", "tool-glob"),
  grep: look("files", "tool-grep"),
  doc_read: look("files", "tool-doc"),
  shell: look("exec", "tool-shell"),
  job: look("exec", "tool-job"),
  http_fetch: look("web", "tool-web"),
  ask: look("collab", "tool-ask"),
  subagent: look("collab", "tool-subagent"),
  send: look("collab", "tool-send"),
  recall: look("collab", "tool-recall"),
  pass: look("other", "tool-pass", "quiet"),
  memory_save: look("memory", "tool-memory-save", "normal", true),
  memory_search: look("memory", "tool-memory-search"),
  memory_forget: look("memory", "tool-memory-forget", "danger"),
  skill_write: look("skill", "tool-skill-write", "normal", true),
  skill_load: look("skill", "tool-skill-load"),
  bot_create: look("bots", "tool-bot-create", "normal", true),
  bot_configure: look("bots", "tool-bot-configure", "normal", true),
  bot_list: look("bots", "tool-bot-list"),
  bot_retire: look("bots", "tool-bot-retire", "danger"),
};

const OTHER = look("other", "tool-other");

/** Any tool, MCP ones included; an unknown one falls back to "other". */
export function lookOf(name: string): ToolLook {
  return Object.hasOwn(LOOKS, name) ? LOOKS[name] : OTHER;
}

/** Folds MCP names (`mcp__server__tool`) to the tool, so `mcp__veloce__read` looks like `read`. */
export function baseName(name: string): string {
  const m = /^mcp__[^_]+(?:_[^_]+)*__(.+)$/.exec(name);
  return m ? m[1] : name;
}

/**
 * Strips a raw tool name an older history put in front of a text
 * ("memory_save Veloce, …" → "Veloce, …"). Never shows `snake_case` ids.
 */
export function cleanText(text: string): string {
  const m = /^([a-z]+(?:_[a-z]+)+)\s+(.*)$/s.exec(text.trim());
  return m && Object.hasOwn(LOOKS, m[1]) ? m[2] : text;
}
