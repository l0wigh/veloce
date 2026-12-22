// What the overview page lists, as plain data.
import type { Conversation } from "../../lib/proto/Conversation";
import type { Pulse } from "../../lib/proto/Pulse";
import type { TaskInfo } from "../../lib/proto/TaskInfo";
import type { TaskState } from "../../lib/proto/TaskState";

export type AskKind =
  | "permission"
  | "questions"
  | "plan_proposed"
  | "plan_reported"
  | "goal_reported"
  | "goal_paused"
  | "unread";

/** One thing that waits for the human; it opens the conversation. */
export interface Ask {
  key: string;
  kind: AskKind;
  conversation: number;
  bot: string;
  /** Permission: the request, as one line. */
  detail?: string;
  /** Permission: the call to answer. */
  callId?: string;
  /** Questions: how many, when the server knows. */
  count?: number;
}

const rank: AskKind[] = [
  "permission",
  "questions",
  "plan_proposed",
  "plan_reported",
  "goal_reported",
  "goal_paused",
  "unread",
];

/** Everything that waits for the human, the most pressing first (stable within a kind). */
export function asks(pulses: Pulse[], conversations: Conversation[]): Ask[] {
  const out: Ask[] = [];
  const add = (p: Pulse, kind: AskKind, more: Partial<Ask> = {}) =>
    out.push({ key: `${p.conversation}:${kind}`, kind, conversation: p.conversation, bot: p.bot, ...more });
  const seen = new Set<number>();
  for (const p of pulses) {
    if (p.permission) {
      add(p, "permission", { detail: p.permission.summary, callId: p.permission.call_id });
    }
    if (p.awaiting_answer) add(p, "questions", { count: p.questions });
    if (p.plan === "proposed") add(p, "plan_proposed");
    if (p.plan === "reported") add(p, "plan_reported");
    if (p.goal === "reported") add(p, "goal_reported");
    if (p.goal === "paused") add(p, "goal_paused");
    seen.add(p.conversation);
  }
  for (const c of conversations) {
    if (!c.unread) continue;
    // A conversation already asking is read about above; the dot stays in the list.
    if (out.some((a) => a.conversation === c.id)) continue;
    out.push({ key: `${c.id}:unread`, kind: "unread", conversation: c.id, bot: c.bot });
  }
  return out
    .map((a, i) => ({ a, i }))
    .sort((x, y) => rank.indexOf(x.a.kind) - rank.indexOf(y.a.kind) || x.i - y.i)
    .map(({ a }) => a);
}

/** `42s`, `3m 05s`, `1h 02m`; never negative (the clocks of two machines differ). */
export function elapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}h ${String(m).padStart(2, "0")}m`;
  if (m > 0) return `${m}m ${String(s).padStart(2, "0")}s`;
  return `${s}s`;
}

/** How long a ticket has run (or ran), in the same shape as elapsed(). */
export function taskDuration(task: TaskInfo, now: number): string {
  const end = task.ended ?? now;
  return elapsed(end - task.created);
}

/** The result of a ticket, truncated to one line. */
export function taskResult(task: TaskInfo, max = 120): string {
  if (!task.result) return "";
  const oneLine = task.result.replace(/\s+/g, " ").trim();
  return oneLine.length > max ? oneLine.slice(0, max - 1) + "…" : oneLine;
}

/** Whether a ticket can be stopped (only running ones). */
export function canStop(task: TaskInfo): boolean {
  return task.state === "running";
}

/** Whether a ticket can be restarted (finished ones: done, stopped, interrupted). */
export function canRestart(task: TaskInfo): boolean {
  return task.state !== "running";
}
