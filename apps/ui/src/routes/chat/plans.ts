// What `present_plan` and `plan_done` leave in the history, and where each card
// stands. The text of the plan or report is in the call; the result is a line
// for the model that carries the path. The conversation's `plan_state` says what
// is current: it is the only authority for the buttons.
import type { PlanState } from "../../lib/proto/PlanState";
import type { Block, Item, ToolBlock } from "../../lib/stores/transcript";

const SAVED = /^Plan saved to (.*) and shown to the user\./s;
const REPORTED = /^Report shown to the user\./;

/** Where a plan card stands. `proposed`: the one that can be approved. */
export type Standing =
  | { kind: "proposed" }
  | { kind: "replaced"; by: number }
  | { kind: "approved" }
  | { kind: "done" }
  /** Closed some other way (the mode was turned on again): nothing to say. */
  | { kind: "plain" };

export type Card =
  | { kind: "plan"; callId: string; title: string; text: string; path: string; version: number; standing: Standing }
  | {
      kind: "report";
      callId: string;
      text: string;
      /** The last report, while the plan waits for the human to close it. */
      closable: boolean;
    };

function args(block: ToolBlock): Record<string, unknown> {
  const a = block.args;
  return a && typeof a === "object" && !Array.isArray(a) ? a : {};
}

const str = (v: unknown) => (typeof v === "string" ? v : "");

/** The call is over and worked: a refused or failed one stays a plain tool card. */
function worked(block: ToolBlock): string | null {
  return block.result && !block.result.isError ? block.result.content.trim() : null;
}

export function planOf(block: ToolBlock): { title: string; text: string; path: string } | null {
  if (block.name !== "present_plan") return null;
  const found = SAVED.exec(worked(block) ?? "");
  const text = str(args(block).plan);
  if (!found || !text) return null;
  return { title: str(args(block).title).trim(), text, path: found[1] };
}

export function reportOf(block: ToolBlock): string | null {
  if (block.name !== "plan_done" || !REPORTED.test(worked(block) ?? "")) return null;
  return str(args(block).report) || null;
}

/**
 * The cards of the thread, by call id. The version of a card is counted among
 * the proposals of the same file; the last one is the state's own, so that a
 * compaction that dropped older calls cannot change it. `byGoal`: the card of
 * the goal closes the plan, not its report.
 */
export function cards(items: Item[], state: PlanState | undefined, byGoal = false): Map<string, Card> {
  type Plan = { callId: string; title: string; text: string; path: string; at: number };
  const plans: Plan[] = [];
  const reports: { callId: string; text: string; at: number }[] = [];
  let at = 0;
  for (const item of items) {
    if (item.kind !== "turn") continue;
    for (const block of item.blocks as Block[]) {
      if (block.kind !== "tool") continue;
      at++;
      const plan = planOf(block);
      if (plan) plans.push({ callId: block.callId, ...plan, at });
      const report = reportOf(block);
      if (report !== null) reports.push({ callId: block.callId, text: report, at });
    }
  }
  const out = new Map<string, Card>();
  const paths = [...new Set(plans.map((p) => p.path))];
  for (const path of paths) {
    const group = plans.filter((p) => p.path === path);
    const current = state?.path === path ? state : undefined;
    const last = current ? current.version : group.length;
    group.forEach((p, i) => {
      const version = Math.max(1, last - (group.length - 1 - i));
      let standing: Standing;
      if (i < group.length - 1) standing = { kind: "replaced", by: version + 1 };
      else if (current?.phase === "proposed") standing = { kind: "proposed" };
      else if (current) standing = { kind: "approved" };
      // Closed by the human: a report came after it, and the state is gone.
      else if (reports.some((r) => r.at > p.at)) standing = { kind: "done" };
      else standing = { kind: "plain" };
      out.set(p.callId, { kind: "plan", ...p, version, standing });
    });
  }
  const last = reports.at(-1);
  for (const r of reports) {
    out.set(r.callId, {
      kind: "report",
      callId: r.callId,
      text: r.text,
      closable: r === last && state?.phase === "reported" && !byGoal,
    });
  }
  return out;
}
