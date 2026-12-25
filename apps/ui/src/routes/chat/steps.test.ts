import { describe, expect, it } from "vitest";
import type { Block, ToolBlock } from "../../lib/stores/transcript";
import { changes, placeOf, segments } from "./steps";

const tool = (over: Partial<ToolBlock> = {}): ToolBlock => ({
  kind: "tool",
  callId: "c1",
  name: "read",
  args: { path: "a.ts" },
  ...over,
});
const none = () => false;
const ok = { content: "ok", isError: false };

describe("placeOf", () => {
  it("groups reflections, ordinary tools and lessons", () => {
    expect(placeOf({ kind: "reasoning", text: "x" }, true, none)).toBe("step");
    expect(placeOf({ kind: "learned", summary: "x" }, false, none)).toBe("step");
    expect(placeOf(tool({ result: ok }), false, none)).toBe("step");
    expect(placeOf(tool(), true, none)).toBe("step");
  });

  it("leaves in the open what is said or needs the human", () => {
    const shown: Block[] = [
      { kind: "text", text: "hi" },
      { kind: "warning", message: "w" },
      { kind: "error", message: "e" },
      { kind: "compacted", messages: 2 },
      tool({ permission: { summary: "", reason: "", waiting: true } }),
      tool({ result: { content: "boom", isError: true } }),
    ];
    for (const block of shown) expect(placeOf(block, true, none)).toBe("shown");
    expect(placeOf(tool({ result: ok }), false, () => true)).toBe("shown");
  });

  it("keeps the work in the background in sight, even before its bot says anything", () => {
    const background = { ticket: 1, over: false } as ToolBlock["background"];
    expect(placeOf(tool({ name: "ask", result: ok, background }), true, none)).toBe("shown");
  });

  it("keeps a call to another bot out of the group", () => {
    const delegated = { kind: "turn" as const, key: "t", bot: "b", status: "done" as const, blocks: [] };
    expect(placeOf(tool({ name: "ask", result: ok, delegated }), false, none)).toBe("shown");
  });
});

describe("segments", () => {
  it("keeps the order between texts and runs of steps", () => {
    expect(segments(["step", "step", "shown", "step", "hidden", "step", "shown"])).toEqual([
      { kind: "group", key: 0, indexes: [0, 1] },
      { kind: "block", key: 2, index: 2 },
      { kind: "group", key: 3, indexes: [3, 5] },
      { kind: "block", key: 6, index: 6 },
    ]);
  });
});

describe("changes", () => {
  it("counts each successfully changed file once", () => {
    const edit = (over: Partial<ToolBlock>) =>
      tool({ name: "edit", args: { path: "a.ts", old: "x", new: "y\nz" }, result: ok, ...over });
    expect(changes([edit({}), edit({ callId: "c2" }), edit({ result: undefined }), tool({ result: ok })])).toEqual([
      { path: "a.ts", added: 4, removed: 2 },
    ]);
  });
});
