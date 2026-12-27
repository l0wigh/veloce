// Calls from one bot to another, as the floating bar and its popup show them.
// Everything is derived from the transcript: nothing here is stored.
import type { JsonValue } from "../../lib/proto/serde_json/JsonValue";
import type { Item, Turn } from "../../lib/stores/transcript";
import { visible } from "../permissions/visible";
import { t } from "./messages";
import { describe, title } from "./tools";

export interface Call {
  /** The key of its turn: stable while it runs and after. */
  key: string;
  bot: string;
  /** The named conversation it was called in. */
  thread?: string;
  turn: Turn;
  /** One of its calls waits for the user's answer. */
  waiting: boolean;
}

/** The turns a turn handed to other bots, directly. */
function children(turn: Turn): Turn[] {
  return turn.blocks.flatMap((b) =>
    b.kind === "delegated" ? [b.turn] : b.kind === "tool" && b.delegated ? [b.delegated] : [],
  );
}

/** Every delegated turn of the thread, those of consulted bots included. */
export function delegatedTurns(items: Item[]): Turn[] {
  const found: Turn[] = [];
  const visit = (turn: Turn) => {
    for (const child of children(turn)) {
      found.push(child);
      visit(child);
    }
  };
  for (const item of items) if (item.kind === "turn") visit(item);
  return found;
}

/** A request of its own is still unanswered. */
export const asks = (turn: Turn) =>
  turn.blocks.some((b) => b.kind === "tool" && b.permission?.waiting === true);

const toCall = (turn: Turn): Call => ({
  key: turn.key,
  bot: turn.bot,
  thread: turn.thread,
  turn,
  waiting: asks(turn),
});

/** The calls under way, the ones that wait for an answer first, then in order of start. */
export function activeCalls(items: Item[]): Call[] {
  const calls = delegatedTurns(items)
    .filter((turn) => turn.status === "running")
    .map(toCall);
  return [...calls.filter((c) => c.waiting), ...calls.filter((c) => !c.waiting)];
}

/** What a turn did last, on one line: a tool, else the end of its text. */
export function lastAction(turn: Turn): string {
  for (const block of turn.blocks.toReversed()) {
    if (block.kind === "tool") {
      const d = describe(block.name, block.args);
      return visible(d.target ? `${title(d)} · ${d.target}` : title(d)).replace(/\s+/g, " ");
    }
    if (block.kind === "text" && block.text.trim()) {
      return visible(block.text).replace(/\s+/g, " ").trim();
    }
    if (block.kind === "reasoning") return t("thinking");
  }
  return t("call_start");
}

export interface Bar {
  kind: "one" | "many" | "waiting" | "done";
  /** The call whose line is shown: the one that needs the user, else the first. */
  lead: Call;
  /** At most three, for the stacked avatars. */
  stack: Call[];
  total: number;
  approvals: number;
}

/**
 * What the bar shows. `finished`: calls that ended a moment ago and are about
 * to leave it; they only count when nothing else runs.
 */
export function barOf(active: Call[], finished: Call[] = []): Bar | null {
  if (active.length === 0) {
    return finished.length
      ? { kind: "done", lead: finished[0], stack: finished.slice(0, 3), total: 0, approvals: 0 }
      : null;
  }
  const approvals = active.filter((c) => c.waiting).length;
  return {
    kind: approvals ? "waiting" : active.length > 1 ? "many" : "one",
    lead: active[0],
    stack: active.slice(0, 3),
    total: active.length,
    approvals,
  };
}

/** "1 approval". */
export const approvals = (bar: Bar) =>
  t(bar.approvals > 1 ? "calls_approval_many" : "calls_approval", { n: bar.approvals });

/** "2 running": the calls that do not wait for the user. */
export const running = (bar: Bar) => t("calls_running", { n: bar.total - bar.approvals });

/** The words of the bar when several calls or an approval make it a counter. */
export function barText(bar: Bar): string {
  if (bar.kind === "done") return t("calls_done");
  if (bar.kind === "one") return bar.lead.bot;
  if (bar.kind === "many") return t("calls_running", { n: bar.total });
  return bar.total > bar.approvals ? `${approvals(bar)} · ${running(bar)}` : approvals(bar);
}

/** The calls of `before` that are not active in `now` (they just ended). */
export function ended(before: Call[], now: Call[]): Call[] {
  const keys = new Set(now.map((c) => c.key));
  return before.filter((c) => !keys.has(c.key));
}

/** Who asked a delegated turn, and what: the `ask` call that holds it. */
export interface Asked {
  from: string;
  question?: string;
}

/** The question of an `ask` call, when the arguments hold one. */
export function questionOf(args: JsonValue): string | undefined {
  if (args === null || typeof args !== "object" || Array.isArray(args)) return undefined;
  const q = args.question;
  return typeof q === "string" && q.trim() ? q : undefined;
}

/** Who asked `key`, searched through the whole thread. */
export function askedOf(items: Item[], key: string): Asked | undefined {
  let found: Asked | undefined;
  const visit = (turn: Turn) => {
    for (const block of turn.blocks) {
      if (block.kind === "tool" && block.delegated) {
        if (block.delegated.key === key) found = { from: turn.bot, question: questionOf(block.args) };
        visit(block.delegated);
      } else if (block.kind === "delegated") {
        if (block.turn.key === key) found = { from: turn.bot };
        visit(block.turn);
      }
    }
  };
  for (const item of items) if (item.kind === "turn") visit(item);
  return found;
}
