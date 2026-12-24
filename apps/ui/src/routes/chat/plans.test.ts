import { describe, expect, it } from "vitest";
import type { PlanState } from "../../lib/proto/PlanState";
import type { Item, ToolBlock, Turn } from "../../lib/stores/transcript";
import { cards, planOf, reportOf } from "./plans";

const P = "/p/.veloce/plans/2026-12-18-csv.md";
const plan = (callId: string, title = "CSV", path = P, over: Partial<ToolBlock> = {}): ToolBlock => ({
  kind: "tool",
  callId,
  name: "present_plan",
  args: { title, plan: `# ${title}\n\nsteps` },
  result: {
    content: `Plan saved to ${path} and shown to the user. Stop here and wait for their answer.`,
    isError: false,
  },
  ...over,
});
const report = (callId: string, text = "all done"): ToolBlock => ({
  kind: "tool",
  callId,
  name: "plan_done",
  args: { report: text },
  result: { content: "Report shown to the user. Stop here and wait for their answer.", isError: false },
});
const turn = (...blocks: ToolBlock[]): Turn =>
  ({ kind: "turn", key: `t${blocks[0].callId}`, bot: "b", status: "done", blocks }) as Turn;
const state = (version: number, phase: PlanState["phase"], path = P): PlanState => ({ path, version, phase });

describe("plan cards", () => {
  it("reads the plan and the path from the call", () => {
    expect(planOf(plan("a"))).toEqual({ title: "CSV", text: "# CSV\n\nsteps", path: P });
    expect(reportOf(report("r"))).toBe("all done");
  });

  it("stays a tool card while it runs, when refused, or for another tool", () => {
    expect(planOf(plan("a", "CSV", P, { result: undefined }))).toBeNull();
    expect(planOf(plan("a", "CSV", P, { result: { content: "Refused: x", isError: true } }))).toBeNull();
    expect(planOf({ ...plan("a"), name: "read" })).toBeNull();
    expect(reportOf({ ...report("r"), result: undefined })).toBeNull();
    expect(reportOf({ ...report("r"), result: { content: "no", isError: true } })).toBeNull();
  });

  it("offers approval under the last proposal only, and folds the older ones", () => {
    const items: Item[] = [turn(plan("a")), turn(plan("b", "CSV 2"))];
    const found = cards(items, state(2, "proposed"));
    expect(found.get("a")).toMatchObject({ version: 1, standing: { kind: "replaced", by: 2 } });
    expect(found.get("b")).toMatchObject({ version: 2, standing: { kind: "proposed" } });
  });

  it("takes the last version from the state when older calls were compacted away", () => {
    const found = cards([turn(plan("b"))], state(5, "proposed"));
    expect(found.get("b")).toMatchObject({ version: 5, standing: { kind: "proposed" } });
  });

  it("is approved once the state is, whether reported or not", () => {
    for (const phase of ["approved", "reported"] as const) {
      expect(cards([turn(plan("a"))], state(1, phase)).get("a")).toMatchObject({ standing: { kind: "approved" } });
    }
  });

  it("closes the last report only while the plan is reported", () => {
    const items: Item[] = [turn(plan("a")), turn(report("r1", "half")), turn(report("r2"))];
    const reported = cards(items, state(1, "reported"));
    expect(reported.get("r1")).toMatchObject({ kind: "report", closable: false });
    expect(reported.get("r2")).toMatchObject({ kind: "report", closable: true });
    // The human answered: back to approved, nothing to close.
    expect(cards(items, state(1, "approved")).get("r2")).toMatchObject({ closable: false });
    // A goal carried it out: the card of the goal closes both.
    expect(cards(items, state(1, "reported"), true).get("r2")).toMatchObject({ closable: false });
  });

  it("is done when the state is gone after a report, and plain when no report came", () => {
    const items: Item[] = [turn(plan("a")), turn(report("r"))];
    expect(cards(items, undefined).get("a")).toMatchObject({ standing: { kind: "done" } });
    expect(cards(items, undefined).get("r")).toMatchObject({ closable: false });
    expect(cards([turn(plan("a"))], undefined).get("a")).toMatchObject({ standing: { kind: "plain" } });
  });

  it("keeps the plans of other files apart", () => {
    const other = "/p/.veloce/plans/2026-12-19-x.md";
    const items: Item[] = [turn(plan("a")), turn(report("r")), turn(plan("b", "X", other))];
    const found = cards(items, state(1, "proposed", other));
    expect(found.get("a")).toMatchObject({ standing: { kind: "done" } });
    expect(found.get("b")).toMatchObject({ version: 1, standing: { kind: "proposed" } });
  });
});
