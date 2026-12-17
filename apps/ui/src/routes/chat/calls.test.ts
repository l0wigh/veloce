import { describe, expect, it } from "vitest";
import { prefs } from "../../lib/stores/prefs.svelte";
import type { Block, Item, ToolBlock, Turn } from "../../lib/stores/transcript";
import { activeCalls, asks, barOf, barText, delegatedTurns, ended, lastAction } from "./calls";

let n = 0;
const turn = (bot: string, blocks: Block[] = [], status: Turn["status"] = "running"): Turn => ({
  kind: "turn",
  key: `k${n++}`,
  bot,
  status,
  blocks,
});
const tool = (name: string, args: ToolBlock["args"], extra: Partial<ToolBlock> = {}): ToolBlock => ({
  kind: "tool",
  callId: `c${n++}`,
  name,
  args,
  ...extra,
});
const waits = (): ToolBlock["permission"] => ({ summary: "write x", reason: "", waiting: true });
const ask = (child: Turn) => tool("ask", { bot: child.bot }, { delegated: child });

describe("calls", () => {
  prefs.locale = "en";

  it("finds delegated turns at any depth, with or without their call", () => {
    const deep = turn("deep");
    const mid = turn("mid", [ask(deep)]);
    const loose = turn("loose");
    const lead = turn("lead", [ask(mid), { kind: "delegated", turn: loose }]);
    const items: Item[] = [{ kind: "user", key: "u", text: "hi" }, lead];
    expect(delegatedTurns(items).map((x) => x.bot)).toEqual(["mid", "deep", "loose"]);
  });

  it("keeps only what runs, requests first", () => {
    const a = turn("a");
    const b = turn("b", [tool("write", { path: "x" }, { permission: waits() })]);
    const c = turn("c", [], "done");
    const d = turn("d");
    const lead = turn("lead", [ask(a), ask(b), ask(c), ask(d)]);
    const calls = activeCalls([lead]);
    expect(calls.map((x) => x.bot)).toEqual(["b", "a", "d"]);
    expect(calls.map((x) => x.waiting)).toEqual([true, false, false]);
  });

  it("does not count an answered request", () => {
    const answered = tool("write", {}, { permission: { ...waits()!, waiting: false } });
    expect(asks(turn("x", [answered]))).toBe(false);
  });

  it("says the last action on one line", () => {
    expect(lastAction(turn("x"))).toBe("Starting…");
    expect(lastAction(turn("x", [{ kind: "reasoning", text: "hmm" }]))).toBe("Thinking");
    expect(lastAction(turn("x", [{ kind: "text", text: "Line one\n\n  line   two " }]))).toBe(
      "Line one line two",
    );
    expect(
      lastAction(turn("x", [{ kind: "text", text: "ok" }, tool("read", { path: "a.txt" })])),
    ).toBe("Read a file · a.txt");
    // Notices are skipped.
    expect(
      lastAction(turn("x", [{ kind: "text", text: "ok" }, { kind: "warning", message: "w" }])),
    ).toBe("ok");
  });

  it("builds the bar for one call, several, a request, and the end", () => {
    const one = activeCalls([turn("lead", [ask(turn("a"))])]);
    expect(barOf([])).toBeNull();
    expect(barOf(one)).toMatchObject({ kind: "one", total: 1 });
    expect(barText(barOf(one)!)).toBe("a");

    const two = activeCalls([turn("lead", [ask(turn("a")), ask(turn("b"))])]);
    const many = barOf(two)!;
    expect(many.kind).toBe("many");
    expect(barText(many)).toBe("2 running");

    const asking = tool("write", {}, { permission: waits() });
    const three = activeCalls([
      turn("lead", [ask(turn("a")), ask(turn("b", [asking])), ask(turn("c"))]),
    ]);
    const bar = barOf(three)!;
    expect(bar.kind).toBe("waiting");
    expect(bar.lead.bot).toBe("b");
    expect(bar.stack).toHaveLength(3);
    expect(barText(bar)).toBe("1 approval · 2 running");

    const only = activeCalls([turn("lead", [ask(turn("b", [asking]))])]);
    expect(barText(barOf(only)!)).toBe("1 approval");

    const gone = ended(three, three.slice(0, 1));
    expect(gone).toHaveLength(2);
    const done = barOf([], gone)!;
    expect(done.kind).toBe("done");
    expect(barText(done)).toBe("Done · archived in the thread");
  });

  it("speaks French", () => {
    prefs.locale = "fr";
    const asking = tool("write", {}, { permission: waits() });
    const bar = barOf(
      activeCalls([turn("lead", [ask(turn("a", [asking])), ask(turn("b")), ask(turn("c"))])]),
    )!;
    expect(barText(bar)).toBe("1 accord · 2 en cours");
    prefs.locale = "en";
  });
});
