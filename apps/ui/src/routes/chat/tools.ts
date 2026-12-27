// Tool calls in plain words.
import type { JsonValue } from "../../lib/proto/serde_json/JsonValue";
import { copyOf, REFUSED, threadOf, type ToolBlock, type Turn, type Awaited } from "../../lib/stores/transcript";
import { t } from "./messages";
import { baseName, externalName } from "./toolkit";

/** The tool, and the argument that says what it works on. */
const TOOLS = {
  read: "path",
  write: "path",
  edit: "path",
  glob: "pattern",
  grep: "pattern",
  shell: "command",
  job: "",
  http_fetch: "url",
  web_search: "query",
  ask: "question",
  subagent: "task",
  doc_read: "name",
  memory_save: "text",
  memory_search: "query",
  memory_forget: "",
  skill_write: "name",
  skill_load: "name",
  send: "to",
  pass: "",
  recall: "",
  bot_create: "name",
  bot_configure: "name",
  bot_list: "",
  bot_retire: "name",
} as const;

export interface Described {
  tool: keyof typeof TOOLS | null;
  name: string;
  /** Untrusted text. */
  target: string;
  /** The consulted bot, for `ask`. */
  bot: string;
  /** The named conversation it is called in, if not the usual one. */
  thread?: string;
  /** The tool of an MCP server of the user, as the server calls it. */
  external: { server: string; tool: string } | null;
}

export function describe(name: string, args: JsonValue): Described {
  // An MCP name (`mcp__veloce__read`) is the same tool.
  const base = baseName(name);
  const tool = Object.hasOwn(TOOLS, base) ? (base as keyof typeof TOOLS) : null;
  const object = args && typeof args === "object" && !Array.isArray(args) ? args : {};
  const string = (key: string) => {
    const value = object[key];
    return typeof value === "string" ? value : "";
  };
  const external = tool ? null : externalName(name);
  // What a tool of a server works on is not known: the first text it was given.
  const first = () => {
    const found = Object.values(object).find((v) => typeof v === "string" && v !== "");
    return typeof found === "string" ? found : "";
  };
  const target = tool ? string(TOOLS[tool]) : external ? first() : "";
  const thread = tool === "ask" ? threadOf(args) : undefined;
  return { tool, name, target, bot: string("bot"), thread, external };
}

/** The name shown for a bot, with the thread it is called in, or for one of its subagents. */
export function botLabel(bot: string, thread?: string): string {
  const copy = copyOf(bot);
  return copy ? t("subagent", { n: copy.n }) : thread ? `${bot} · ${thread}` : bot;
}

export function awaitedLabel(awaited: Awaited): string {
  return typeof awaited === "string"
    ? botLabel(awaited)
    : t("awaited_command", { n: awaited.command });
}

export function title(d: Described): string {
  if (d.external) return externalTitle(d.external);
  if (!d.tool) return t("tool_other", { name: d.name || "?" });
  if (d.tool === "ask") return t("tool_ask", { bot: botLabel(d.bot || "?", d.thread) });
  return t(`tool_${d.tool}`);
}

/** "github › create_issue": the server, then the tool as the server calls it. */
export function externalTitle(external: { server: string; tool: string }): string {
  return `${external.server} \u203a ${external.tool}`;
}

export type ToolStatus =
  | "running"
  | "background"
  | "waiting"
  | "done"
  | "failed"
  | "refused"
  | "stopped";

// What the server writes for a bot it stopped, and a command stopped.
const STOPPED = /^(stopped before answering$|stopped (after|before its end))/;

export function status(block: ToolBlock, turnRunning: boolean): ToolStatus {
  // Its result is only the ticket, and it outlives the part of the turn it is in.
  if (block.background) {
    const { answer, over } = block.background;
    if (!answer) return over ? "stopped" : "background";
    if (!answer.isError) return "done";
    return STOPPED.test(answer.content) ? "stopped" : "failed";
  }
  if (block.result) {
    if (!block.result.isError) return "done";
    return REFUSED.test(block.result.content) ? "refused" : "failed";
  }
  if (block.permission?.waiting) return "waiting";
  // The history keeps no result for a call that never finished.
  return turnRunning ? "running" : "stopped";
}

/**
 * The last file written or edited by a turn, consulted bots included; `null`
 * if the turn changed none. Its call id stays the same after a reload.
 */
export function lastChange(turn: Turn): string | null {
  let found: string | null = null;
  for (const block of turn.blocks) {
    if (block.kind === "delegated") found = lastChange(block.turn) ?? found;
    if (block.kind !== "tool") continue;
    if (block.delegated) found = lastChange(block.delegated) ?? found;
    const base = baseName(block.name);
    if ((base === "write" || base === "edit") && block.result?.isError === false) {
      found = block.callId;
    }
  }
  return found;
}
